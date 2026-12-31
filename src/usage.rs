//! Ce que le PC et le jeu consomment : processeur, mémoire, disque, carte graphique.
//!
//! Tout vient de compteurs que Windows donne à n'importe quel programme. Le jeu n'est
//! jamais ouvert ni lu : les anti-triches n'ont rien à y voir.

use crate::devices::nvml::{Brakes, Card};
use crate::devices::sys::wide;
use crate::system;
use std::collections::HashMap;
use std::ffi::c_void;
use std::time::{Duration, Instant};

const GB: f32 = (1u64 << 30) as f32;
/// Un trou plus long = le PC sort de veille : les compteurs ne veulent plus rien dire.
const GAP: Duration = Duration::from_secs(20);

type Handle = *mut c_void;

#[link(name = "ntdll")]
extern "system" {
    fn NtQuerySystemInformation(class: i32, buf: *mut u8, size: u32, needed: *mut u32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(m: *mut [u64; 8]) -> i32;
    fn CreateFileW(name: *const u16, access: u32, share: u32, attrs: *const c_void, create: u32, flags: u32, template: Handle) -> Handle;
    fn DeviceIoControl(h: Handle, code: u32, input: *const c_void, input_size: u32, out: *mut c_void, out_size: u32, done: *mut u32, overlapped: *mut c_void) -> i32;
    fn CloseHandle(h: Handle) -> i32;
}

/// Un programme, à un instant donné.
#[derive(Clone, Debug, Default, PartialEq)]
struct Process {
    pid: usize,
    name: String,
    /// Temps de processeur depuis son lancement, en 100 ns.
    time: u64,
    /// Mémoire à lui seul, en octets.
    memory: u64,
    /// Fils : numéro et temps de processeur ; seulement pour le jeu.
    threads: Vec<(usize, u64)>,
}

/// Lit une valeur dans la réponse de Windows ; zéro si elle dépasse.
fn field<const N: usize>(buf: &[u8], at: usize) -> [u8; N] {
    buf.get(at..at.saturating_add(N)).and_then(|b| b.try_into().ok()).unwrap_or([0; N])
}

fn long(buf: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(field(buf, at))
}

fn int(buf: &[u8], at: usize) -> usize {
    u32::from_le_bytes(field(buf, at)) as usize
}

/// Découpe la réponse SystemProcessInformation (64 bits) ; `base` : son adresse, car
/// les noms y sont repérés par pointeur.
fn parse(buf: &[u8], base: usize, game: usize) -> Vec<Process> {
    const HEAD: usize = 0x100;
    const THREAD: usize = 0x50;
    let (mut all, mut at) = (vec![], 0);
    while at + HEAD <= buf.len() {
        let pid = long(buf, at + 0x50) as usize;
        let len = u16::from_le_bytes(field(buf, at + 0x38)) as usize;
        let start = (long(buf, at + 0x40) as usize).wrapping_sub(base);
        let name = start.checked_add(len).and_then(|end| buf.get(start..end)).unwrap_or_default();
        let name: Vec<u16> = name.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        // jamais plus de fils que la réponse ne peut en contenir
        let threads = if pid == game && game != 0 { int(buf, at + 4).min(buf.len() / THREAD) } else { 0 };
        let first = at + HEAD;
        all.push(Process {
            pid,
            name: String::from_utf16_lossy(&name).to_lowercase(),
            time: long(buf, at + 0x28).saturating_add(long(buf, at + 0x30)),
            memory: long(buf, at + 8),
            threads: (0..threads).map(|i| first + i * THREAD).map(|t| (long(buf, t + 0x30) as usize, long(buf, t).saturating_add(long(buf, t + 8)))).collect(),
        });
        match int(buf, at) {
            0 => break,
            next => at += next,
        }
    }
    all
}

/// Tous les programmes ; `game` : celui dont il faut aussi les fils.
fn processes(buf: &mut Vec<u8>, game: usize) -> Vec<Process> {
    const TOO_SMALL: u32 = 0xC000_0004;
    for _ in 0..5 {
        let mut needed = 0;
        let r = unsafe { NtQuerySystemInformation(5, buf.as_mut_ptr(), buf.len() as u32, &mut needed) };
        if r == 0 {
            let len = (needed as usize).min(buf.len());
            return parse(&buf[..len], buf.as_ptr() as usize, game);
        }
        if r as u32 != TOO_SMALL {
            break;
        }
        // des programmes peuvent se lancer entre-temps
        buf.resize(needed as usize + (64 << 10), 0);
    }
    vec![]
}

/// Mémoire prise et totale, en Go.
fn memory() -> Option<(f32, f32)> {
    let mut m = [0u64; 8];
    m[0] = 64;
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0 && m[1] > 0).then(|| (m[1].saturating_sub(m[2]) as f32 / GB, m[1] as f32 / GB))
}

/// Disque où se trouve le jeu.
struct Disk {
    handle: Handle,
    letter: char,
    mechanical: bool,
    /// Temps au repos et heure de la mesure.
    last: Option<(i64, i64)>,
}
unsafe impl Send for Disk {}

impl Disk {
    fn open(path: &str) -> Option<Self> {
        const SHARE: u32 = 3;
        const EXISTING: u32 = 3;
        let letter = path.chars().next().filter(|c| c.is_ascii_alphabetic() && path[1..].starts_with(':'))?;
        // sans aucun droit de lecture : seulement ses compteurs
        let handle = unsafe { CreateFileW(wide(&format!(r"\\.\{letter}:")).as_ptr(), 0, SHARE, std::ptr::null(), EXISTING, 0, std::ptr::null_mut()) };
        if handle as isize == -1 {
            return None;
        }
        let mut d = Self { handle, letter, mechanical: false, last: None };
        // StorageDeviceSeekPenaltyProperty : un disque à plateaux met du temps à se placer
        let mut out = [0u32; 3];
        d.mechanical = d.ask(0x2D_1400, &[7, 0, 0], &mut out) && out[2] & 0xFF != 0;
        Some(d)
    }

    fn ask<T>(&self, code: u32, input: &[u32], out: &mut T) -> bool {
        let mut done = 0;
        unsafe { DeviceIoControl(self.handle, code, input.as_ptr().cast(), std::mem::size_of_val(input) as u32, (out as *mut T).cast(), std::mem::size_of::<T>() as u32, &mut done, std::ptr::null_mut()) != 0 }
    }

    /// Part du temps passée à lire ou écrire depuis l'appel d'avant, en %.
    fn busy(&mut self) -> Option<f32> {
        // DISK_PERFORMANCE : repos au rang 4, heure au rang 7
        let mut d = [0i64; 11];
        if !self.ask(0x7_0020, &[], &mut d) {
            return None;
        }
        let (idle, now) = (d[4], d[7]);
        let before = self.last.replace((idle, now))?;
        let all = (now - before.1) as f32;
        (all > 0.0).then(|| (100.0 * (1.0 - (idle - before.0) as f32 / all)).clamp(0.0, 100.0))
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.handle) };
    }
}

/// Part d'un programme autre que le jeu.
#[derive(Clone, Debug, PartialEq)]
pub struct Other {
    pub name: String,
    /// % de tout le processeur.
    pub processor: f32,
    /// Go.
    pub memory: f32,
}

/// Une mesure. Les charges sont en %, les mémoires en Go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    pub card: Option<f32>,
    pub card_memory: Option<(f32, f32)>,
    pub brakes: Brakes,
    pub processor: Option<f32>,
    /// Fil le plus chargé du jeu, en % d'un cœur.
    pub thread: Option<f32>,
    pub memory: Option<(f32, f32)>,
    pub game_memory: Option<f32>,
    pub disk: Option<f32>,
    pub mechanical: bool,
    pub others: Vec<Other>,
}

/// Nom à montrer : « chrome » ; les morceaux de Windows sont réunis.
fn shown(name: &str) -> String {
    const SYSTEM: [&str; 12] = ["", "system", "registry", "memory compression", "secure system", "svchost.exe", "dwm.exe", "csrss.exe", "explorer.exe", "services.exe", "lsass.exe", "audiodg.exe"];
    if SYSTEM.contains(&name) { "Windows".into() } else { name.trim_end_matches(".exe").into() }
}

pub struct Meter {
    buf: Vec<u8>,
    card: Option<Card>,
    times: (u64, u64),
    cores: f32,
    disk: Option<Disk>,
    at: Option<Instant>,
    /// Temps de processeur d'avant : par programme, puis par fil du jeu.
    spent: HashMap<usize, u64>,
    threads: HashMap<usize, u64>,
}

impl Meter {
    pub fn new() -> Self {
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
        Self { buf: vec![], card: Card::open(), times: (0, 0), cores, disk: None, at: None, spent: HashMap::new(), threads: HashMap::new() }
    }

    /// Mesure depuis l'appel d'avant ; rien au premier appel ou après une veille.
    /// `game` : son numéro et son chemin.
    pub fn read(&mut self, game: Option<(u32, &str)>) -> Option<Usage> {
        let pid = game.map_or(0, |g| g.0 as usize);
        let now = Instant::now();
        let span = self.at.replace(now).map(|t| now - t).filter(|d| *d < GAP);
        match game.map(|g| g.1) {
            Some(path) if self.disk.as_ref().is_none_or(|d| !path.starts_with(d.letter)) => self.disk = Disk::open(path),
            None => self.disk = None,
            _ => {}
        }
        let (processor, disk) = (system::cpu_load(&mut self.times), self.disk.as_mut().and_then(Disk::busy));
        let list = processes(&mut self.buf, pid);
        let (thread, others) = self.shares(&list, pid, span);
        span?;
        let card = self.card.as_ref();
        Some(Usage {
            card: card.and_then(Card::load),
            card_memory: card.and_then(Card::memory).map(|(used, total)| (used as f32 / GB, total as f32 / GB)),
            brakes: card.map(Card::brakes).unwrap_or_default(),
            processor,
            thread,
            memory: memory(),
            game_memory: list.iter().find(|p| p.pid == pid && pid != 0).map(|p| p.memory as f32 / GB),
            disk,
            mechanical: self.disk.as_ref().is_some_and(|d| d.mechanical),
            others,
        })
    }

    /// Fil le plus chargé du jeu, et part des autres programmes.
    fn shares(&mut self, list: &[Process], game: usize, span: Option<Duration>) -> (Option<f32>, Vec<Other>) {
        let ticks = span.map_or(f32::INFINITY, |d| d.as_secs_f32() * 1e7);
        let since = |now: u64, before: Option<&u64>| before.and_then(|b| now.checked_sub(*b)).unwrap_or(0) as f32;
        let mut others: Vec<Other> = vec![];
        // le n° 0 est le temps de repos
        for p in list.iter().filter(|p| p.pid != 0 && p.pid != game) {
            let (name, used) = (shown(&p.name), 100.0 * since(p.time, self.spent.get(&p.pid)) / ticks / self.cores);
            match others.iter_mut().find(|o| o.name == name) {
                Some(o) => {
                    o.processor += used;
                    o.memory += p.memory as f32 / GB;
                }
                None => others.push(Other { name, processor: used, memory: p.memory as f32 / GB }),
            }
        }
        others.retain(|o| o.processor >= 0.5 || o.memory >= 0.3);
        self.spent = list.iter().map(|p| (p.pid, p.time)).collect();
        let threads = list.iter().find(|p| p.pid == game && game != 0).map(|p| p.threads.as_slice()).unwrap_or_default();
        let busiest = threads.iter().map(|(id, t)| since(*t, self.threads.get(id))).fold(0.0, f32::max);
        let known = !self.threads.is_empty() && !threads.is_empty();
        self.threads = threads.iter().copied().collect();
        (known.then(|| (100.0 * busiest / ticks).min(100.0)), others)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mesure ce test lui-même : un fil à fond, sans droit particulier.
    #[test]
    fn a_busy_thread_is_seen() {
        let (pid, path) = (std::process::id(), std::env::current_exe().unwrap().display().to_string());
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker = {
            let stop = stop.clone();
            std::thread::spawn(move || while !stop.load(std::sync::atomic::Ordering::Relaxed) { std::hint::spin_loop() })
        };
        let mut m = Meter::new();
        assert!(m.read(Some((pid, &path))).is_none(), "rien à comparer la première fois");
        std::thread::sleep(Duration::from_millis(400));
        let t = Instant::now();
        let u = m.read(Some((pid, &path))).unwrap();
        println!("mesure en {:?} : {u:?}", t.elapsed());
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        worker.join().unwrap();
        assert!(u.thread.unwrap() > 30.0, "{:?}", u.thread);
        assert!(u.game_memory.unwrap() > 0.0 && u.others.iter().any(|o| o.name == "Windows"));
        let (used, total) = u.memory.unwrap();
        assert!(used > 0.5 && used < total);
        assert!((0.0..=100.0).contains(&u.processor.unwrap()) && u.disk.is_some());
    }

    /// La petite vue ouverte sans jeu.
    #[test]
    fn the_pc_is_measured_without_a_game() {
        let mut m = Meter::new();
        assert!(m.read(None).is_none());
        std::thread::sleep(Duration::from_millis(200));
        let u = m.read(None).unwrap();
        assert!(u.processor.is_some() && u.memory.is_some());
        assert_eq!((u.thread, u.game_memory, u.disk), (None, None, None));
    }

    #[test]
    fn a_strange_answer_does_not_crash() {
        assert!(parse(&[], 0, 1).is_empty() && parse(&[7; 100], 0, 1).is_empty());
        let odd = parse(&[0xFF; 700], 0, usize::MAX);
        assert_eq!(odd.len(), 1, "un seul programme, même illisible");
        assert_eq!((shown("chrome.exe"), shown("svchost.exe"), shown("system")), ("chrome".into(), "Windows".into(), "Windows".into()));
        assert!(Disk::open("").is_none() && Disk::open(r"\\serveur\jeu").is_none() && Disk::open("é:").is_none());
    }
}
