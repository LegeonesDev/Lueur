//! Appels Windows minimaux : mutex partagés et chargement de DLL.

use anyhow::{bail, ensure, Context, Result};
use std::ffi::c_void;
use std::os::windows::{io::IntoRawHandle, process::CommandExt};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

type Handle = *mut c_void;

#[link(name = "kernel32")]
extern "system" {
    fn CreateMutexW(attrs: *const c_void, owner: i32, name: *const u16) -> Handle;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
    fn ReleaseMutex(h: Handle) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn GetLastError() -> u32;
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, max: u32, out: u32, input: u32, timeout: u32, attrs: *const c_void) -> Handle;
    fn ConnectNamedPipe(h: Handle, overlapped: *mut c_void) -> i32;
    fn SetNamedPipeHandleState(h: Handle, mode: *const u32, max: *const u32, timeout: *const u32) -> i32;
    fn PeekNamedPipe(h: Handle, buf: *mut c_void, size: u32, read: *mut u32, available: *mut u32, left: *mut u32) -> i32;
    fn ReadFile(h: Handle, buf: *mut u8, size: u32, read: *mut u32, overlapped: *mut c_void) -> i32;
    fn WriteFile(h: Handle, buf: *const u8, size: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
    fn GetProcAddress(module: Handle, name: *const u8) -> *mut c_void;
}

const SYNCHRONIZE: u32 = 0x0010_0000;
const MUTEX_MODIFY_STATE: u32 = 0x0001;
const ERROR_ALREADY_EXISTS: u32 = 183;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x800;
const LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR: u32 = 0x100;
pub const HIDE_CONSOLE: u32 = 0x0800_0000;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Mutex nommé, partagé avec les autres outils matériels (iCUE, HWiNFO...).
pub struct SharedMutex(Handle);
unsafe impl Send for SharedMutex {}

pub struct Guard<'a>(Option<&'a SharedMutex>);

impl SharedMutex {
    pub fn new(name: &str) -> Self {
        let n = wide(name);
        unsafe {
            let mut h = CreateMutexW(std::ptr::null(), 0, n.as_ptr());
            if h.is_null() {
                h = OpenMutexW(SYNCHRONIZE | MUTEX_MODIFY_STATE, 0, n.as_ptr());
            }
            Self(h)
        }
    }

    /// Attend au plus 500 ms ; au-delà on continue sans verrou plutôt que de bloquer.
    pub fn lock(&self) -> Guard<'_> {
        if self.0.is_null() {
            return Guard(None);
        }
        let r = unsafe { WaitForSingleObject(self.0, 500) };
        // 0 = obtenu, 0x80 = abandonné par un processus mort (obtenu aussi)
        Guard((r == 0 || r == 0x80).then_some(self))
    }
}

impl Guard<'_> {
    /// Faux si l'attente a expiré.
    #[allow(dead_code)] // sert à l'assistant RAM
    pub fn held(&self) -> bool {
        self.0.is_some()
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        if let Some(m) = self.0 {
            unsafe { ReleaseMutex(m.0) };
        }
    }
}

impl Drop for SharedMutex {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

/// Vrai si cette instance est la première ; le verrou vit jusqu'à la fin du processus.
pub fn first_instance(name: &str) -> bool {
    let n = wide(name);
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, n.as_ptr());
        !h.is_null() && GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// Charge une DLL uniquement depuis System32.
pub fn system_proc(dll: &str, symbol: &std::ffi::CStr) -> Option<*mut c_void> {
    load(dll, symbol, LOAD_LIBRARY_SEARCH_SYSTEM32)
}

/// Charge une DLL par son chemin complet.
#[allow(dead_code)] // sert à l'assistant RAM
pub fn dll_proc(path: &str, symbol: &std::ffi::CStr) -> Option<*mut c_void> {
    load(path, symbol, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
}

fn load(dll: &str, symbol: &std::ffi::CStr, flags: u32) -> Option<*mut c_void> {
    unsafe {
        let m = LoadLibraryExW(wide(dll).as_ptr(), std::ptr::null_mut(), flags);
        if m.is_null() {
            return None;
        }
        let p = GetProcAddress(m, symbol.as_ptr().cast());
        (!p.is_null()).then_some(p)
    }
}

pub const HELPER: &str = r"C:\Program Files\Lueur\lueur-ram.exe";

/// Lance l'assistant administrateur par sa tâche planifiée et attend sa connexion.
pub fn start_helper(pipe: &str, task: &str) -> Result<Pipe> {
    ensure!(std::path::Path::new(HELPER).exists(), "assistant non installé");
    let link = Pipe::new(pipe)?;
    let started = Command::new(r"C:\Windows\System32\schtasks.exe")
        .args(["/run", "/tn", task])
        .creation_flags(HIDE_CONSOLE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    ensure!(started.success(), "la tâche « {task} » ne démarre pas");
    link.accept(Duration::from_secs(5)).context("l'assistant ne répond pas")?;
    Ok(link)
}

/// Canal nommé à un seul client, avec des attentes toujours bornées.
pub struct Pipe(Handle);
unsafe impl Send for Pipe {}

impl Pipe {
    pub fn new(name: &str) -> Result<Self> {
        // duplex + première instance ; non bloquant, clients locaux seulement
        let h = unsafe { CreateNamedPipeW(wide(name).as_ptr(), 0x3 | 0x8_0000, 0x1 | 0x8, 1, 4096, 4096, 0, std::ptr::null()) };
        ensure!(h as isize != -1, "canal {name} indisponible");
        Ok(Self(h))
    }

    /// L'autre bout du canal, ouvert comme un fichier.
    #[allow(dead_code)] // sert à l'assistant
    pub fn client(file: std::fs::File) -> Self {
        Self(file.into_raw_handle().cast())
    }

    pub fn accept(&self, wait: Duration) -> Result<()> {
        const ERROR_PIPE_CONNECTED: u32 = 535;
        let end = Instant::now() + wait;
        loop {
            let ok = unsafe { ConnectNamedPipe(self.0, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED };
            // en mode non bloquant, un premier succès signifie seulement « en écoute »
            if ok && self.available().is_ok() {
                let blocking = 0u32;
                unsafe { SetNamedPipeHandleState(self.0, &blocking, std::ptr::null(), std::ptr::null()) };
                return Ok(());
            }
            ensure!(Instant::now() < end, "délai dépassé");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn available(&self) -> Result<u32> {
        let mut n = 0;
        let ok = unsafe { PeekNamedPipe(self.0, std::ptr::null_mut(), 0, std::ptr::null_mut(), &mut n, std::ptr::null_mut()) };
        ensure!(ok != 0, "canal fermé");
        Ok(n)
    }

    pub fn read_byte(&self, wait: Duration) -> Result<u8> {
        let end = Instant::now() + wait;
        while self.available()? == 0 {
            ensure!(Instant::now() < end, "délai dépassé");
            std::thread::sleep(Duration::from_millis(1));
        }
        let (mut b, mut n) = ([0u8; 1], 0);
        if unsafe { ReadFile(self.0, b.as_mut_ptr(), 1, &mut n, std::ptr::null_mut()) } == 0 || n != 1 {
            bail!("canal fermé");
        }
        Ok(b[0])
    }

    pub fn read_line(&self, wait: Duration) -> Result<String> {
        let mut line = vec![];
        while line.len() < 500 {
            match self.read_byte(wait)? {
                b'\n' => break,
                b => line.push(b),
            }
        }
        Ok(String::from_utf8_lossy(&line).into_owned())
    }

    pub fn write(&self, data: &[u8]) -> Result<()> {
        let mut n = 0;
        let ok = unsafe { WriteFile(self.0, data.as_ptr(), data.len() as u32, &mut n, std::ptr::null_mut()) };
        ensure!(ok != 0 && n as usize == data.len(), "canal fermé");
        Ok(())
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn pipe_round_trip_and_timeouts() {
        let name = format!(r"\\.\pipe\Lueur.Test.{}", std::process::id());
        let server = Pipe::new(&name).unwrap();
        assert!(server.accept(Duration::from_millis(60)).is_err(), "personne n'est connecté");
        let client = std::thread::spawn(move || {
            let mut f = std::fs::OpenOptions::new().read(true).write(true).open(name).unwrap();
            f.write_all("OK;é\n".as_bytes()).unwrap();
            let mut b = [0u8; 3];
            f.read_exact(&mut b).unwrap();
            f.write_all(b".").unwrap();
            b
        });
        let t = Duration::from_secs(2);
        server.accept(t).unwrap();
        assert_eq!(server.read_line(t).unwrap(), "OK;é");
        server.write(&[1, 2, 3]).unwrap();
        assert_eq!(server.read_byte(t).unwrap(), b'.');
        assert_eq!(client.join().unwrap(), [1, 2, 3]);
        assert!(server.read_byte(t).is_err(), "le client est parti");
    }
}
