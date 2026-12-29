//! Intégration Windows : démarrage auto, conflits, instance unique.

use crate::devices::sys::wide;
use std::ffi::c_void;
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const LIGHTING: &str = r"Software\Microsoft\Lighting";

pub fn autostart() -> bool {
    RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN).and_then(|k| k.get_value::<String, _>("Lueur")).is_ok()
}

pub fn set_autostart(on: bool) -> std::io::Result<()> {
    let (key, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(RUN)?;
    if on {
        key.set_value("Lueur", &format!("\"{}\" --reduit", std::env::current_exe()?.display()))
    } else {
        key.delete_value("Lueur")
    }
}

pub fn dynamic_lighting() -> bool {
    let v = RegKey::predef(HKEY_CURRENT_USER).open_subkey(LIGHTING).and_then(|k| k.get_value::<u32, _>("AmbientLightingEnabled"));
    matches!(v, Ok(1))
}

pub fn disable_dynamic_lighting() -> std::io::Result<()> {
    RegKey::predef(HKEY_CURRENT_USER).create_subkey(LIGHTING)?.0.set_value("AmbientLightingEnabled", &0u32)
}

#[repr(C)]
struct ProcessEntry {
    size: u32,
    usage: u32,
    pid: u32,
    heap: usize,
    module: u32,
    threads: u32,
    parent: u32,
    priority: i32,
    flags: u32,
    name: [u16; 260],
}

type Handle = *mut c_void;

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Process32FirstW(h: Handle, e: *mut ProcessEntry) -> i32;
    fn Process32NextW(h: Handle, e: *mut ProcessEntry) -> i32;
    fn CloseHandle(h: Handle) -> i32;
    fn CreateEventW(attrs: *const c_void, manual: i32, initial: i32, name: *const u16) -> Handle;
    fn SetEvent(h: Handle) -> i32;
    fn WaitForSingleObject(h: Handle, ms: u32) -> u32;
}

#[repr(C)]
struct MonitorInfo {
    size: u32,
    monitor: [i32; 4],
    work: [i32; 4],
    flags: u32,
}

#[repr(C)]
struct Point(i32, i32);

#[link(name = "user32")]
extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> Handle;
    fn GetForegroundWindow() -> Handle;
    fn SetForegroundWindow(h: Handle) -> i32;
    fn GetWindowLongPtrW(h: Handle, index: i32) -> isize;
    fn SetWindowLongPtrW(h: Handle, index: i32, v: isize) -> isize;
    fn ShowWindow(h: Handle, cmd: i32) -> i32;
    fn MonitorFromPoint(p: Point, flags: u32) -> Handle;
    fn GetMonitorInfoW(h: Handle, info: *mut MonitorInfo) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(h: Handle, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> isize;
}

/// Installe ou met à jour l'assistant administrateur ; Windows demande l'autorisation.
/// Ses fichiers sont dans le dossier « assistant », à côté de l'app.
pub fn install_helper() {
    std::thread::spawn(|| {
        let Some(dir) = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.join("assistant"))) else { return };
        let user = |k| std::env::var(k).unwrap_or_default();
        let args = format!(
            "-NoProfile -ExecutionPolicy Bypass -File \"{0}\\installer-ram.ps1\" -Assistant \"{0}\\lueur-ram.exe\" -Utilisateur \"{1}\\{2}\"",
            dir.display(),
            user("USERDOMAIN"),
            user("USERNAME")
        );
        let shell = r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe";
        unsafe { ShellExecuteW(std::ptr::null_mut(), wide("runas").as_ptr(), wide(shell).as_ptr(), wide(&args).as_ptr(), std::ptr::null(), 0) };
    });
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(h: Handle, attr: u32, v: *const u32, size: u32) -> i32;
}

fn window(title: &str) -> Handle {
    unsafe { FindWindowW(std::ptr::null(), wide(title).as_ptr()) }
}

pub fn is_foreground(title: &str) -> bool {
    let h = window(title);
    !h.is_null() && unsafe { GetForegroundWindow() } == h
}

pub fn focus_window(title: &str) {
    unsafe { SetForegroundWindow(window(title)) };
}

/// Coins arrondis, et pas de bouton dans la barre des tâches.
pub fn style_popup(title: &str) {
    const EXSTYLE: i32 = -20;
    const TOOL: isize = 0x80;
    const APP: isize = 0x4_0000;
    let h = window(title);
    if h.is_null() {
        return;
    }
    unsafe {
        let round = 2u32;
        DwmSetWindowAttribute(h, 33, &round, 4);
        let style = GetWindowLongPtrW(h, EXSTYLE);
        if style & TOOL == 0 || style & APP != 0 {
            ShowWindow(h, 0);
            SetWindowLongPtrW(h, EXSTYLE, (style | TOOL) & !APP);
            ShowWindow(h, 5);
        }
    }
}

/// Zone utile (sans la barre des tâches) de l'écran qui contient ce point.
pub fn work_area(x: i32, y: i32) -> [i32; 4] {
    let mut info = MonitorInfo { size: std::mem::size_of::<MonitorInfo>() as u32, monitor: [0; 4], work: [0, 0, 1920, 1040], flags: 0 };
    unsafe { GetMonitorInfoW(MonitorFromPoint(Point(x, y), 2), &mut info) };
    info.work
}

const RIVALS: [(&str, &str); 6] = [
    ("icue.exe", "iCUE"),
    ("lghub_agent.exe", "Logitech G HUB"),
    ("steelseriesengine.exe", "SteelSeries GG"),
    ("signalrgb.exe", "SignalRGB"),
    ("openrgb.exe", "OpenRGB"),
    ("msi center.exe", "MSI Center"),
];

pub fn conflicts() -> String {
    let mut found = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(2, 0);
        if snap as isize == -1 {
            return String::new();
        }
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.name.iter().position(|c| *c == 0).unwrap_or(260);
            let name = String::from_utf16_lossy(&e.name[..len]).to_lowercase();
            if let Some((_, label)) = RIVALS.iter().find(|r| r.0 == name) {
                if !found.contains(label) {
                    found.push(*label);
                }
            }
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    found.join(", ")
}

/// Signal entre instances : « montre-toi » ou « quitte ».
pub struct Signal(Handle);
unsafe impl Send for Signal {}

impl Signal {
    pub fn new(name: &str) -> Self {
        Self(unsafe { CreateEventW(std::ptr::null(), 0, 0, wide(name).as_ptr()) })
    }

    pub fn raise(&self) {
        unsafe { SetEvent(self.0) };
    }

    pub fn wait(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, u32::MAX) == 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_entry_layout() {
        assert_eq!(std::mem::size_of::<ProcessEntry>(), 568);
    }
}
