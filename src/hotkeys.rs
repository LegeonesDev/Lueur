//! Raccourcis clavier globaux.

use crate::lang::pick;
use serde::{Deserialize, Serialize};
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::Mutex;

const ALT: u8 = 1;
const CTRL: u8 = 2;
const SHIFT: u8 = 4;
const WIN: u8 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hotkey {
    pub mods: u8,
    pub vk: u8,
}

#[repr(C)]
struct Msg {
    window: *mut c_void,
    message: u32,
    w: usize,
    l: isize,
    time: u32,
    point: [i32; 2],
    private: u32,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterHotKey(h: *mut c_void, id: i32, mods: u32, vk: u32) -> i32;
    fn UnregisterHotKey(h: *mut c_void, id: i32) -> i32;
    fn GetMessageW(m: *mut Msg, h: *mut c_void, min: u32, max: u32) -> i32;
    fn PeekMessageW(m: *mut Msg, h: *mut c_void, min: u32, max: u32, remove: u32) -> i32;
    fn PostThreadMessageW(thread: u32, m: u32, w: usize, l: isize) -> i32;
    fn GetAsyncKeyState(vk: i32) -> i16;
    fn MapVirtualKeyW(code: u32, kind: u32) -> u32;
    fn GetKeyNameTextW(l: i32, buf: *mut u16, size: i32) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn GetCurrentThreadId() -> u32;
}

const WM_HOTKEY: u32 = 0x0312;
const RELOAD: u32 = 0x8001;
const NO_REPEAT: u32 = 0x4000;

fn function_key(vk: u8) -> bool {
    (0x70..=0x87).contains(&vk)
}

impl Hotkey {
    pub fn label(self) -> String {
        let mut s = String::new();
        for (bit, name) in [(CTRL, "Ctrl + "), (WIN, "Win + "), (ALT, "Alt + "), (SHIFT, pick("Maj + ", "Shift + "))] {
            if self.mods & bit != 0 {
                s += name;
            }
        }
        if function_key(self.vk) {
            return format!("{s}F{}", self.vk - 0x6F);
        }
        let mut buf = [0u16; 40];
        // 0x21 à 0x2E : flèches et bloc du dessus, touches « étendues »
        let extended = if (0x21..=0x2E).contains(&self.vk) { 1 << 24 } else { 0 };
        let n = unsafe { GetKeyNameTextW((MapVirtualKeyW(self.vk as u32, 0) << 16) as i32 | extended, buf.as_mut_ptr(), 40) };
        s + &String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }

    /// Pourquoi cette combinaison gênerait, le cas échéant.
    fn problem(self) -> Option<&'static str> {
        if function_key(self.vk) {
            return (self.mods == 0 && self.vk < 0x7C).then_some(pick("Ajoute Ctrl, Alt ou Maj à cette touche.", "Add Ctrl, Alt or Shift to this key."));
        }
        if self.mods & !SHIFT == 0 {
            return Some(pick("Ajoute Ctrl, Alt ou Win à cette touche.", "Add Ctrl, Alt or Win to this key."));
        }
        (self.mods & (CTRL | ALT) == CTRL | ALT).then_some(pick("Ctrl + Alt sert à AltGr (@, #, €) : prends plutôt une touche F1 à F12.", "Ctrl + Alt acts as AltGr (@, #, €): use a key from F1 to F12 instead."))
    }
}

pub enum Capture {
    Waiting,
    Cancelled,
    Refused(&'static str),
    Done(Hotkey),
}

/// Regarde les touches enfoncées ; à appeler souvent pendant la saisie.
pub fn capture() -> Capture {
    let down = |vk: i32| unsafe { GetAsyncKeyState(vk) } < 0;
    if down(0x1B) {
        return Capture::Cancelled;
    }
    let mods = [(0x12, ALT), (0x11, CTRL), (0x10, SHIFT), (0x5B, WIN), (0x5C, WIN)].iter().filter(|m| down(m.0)).fold(0, |a, m| a | m.1);
    // ni souris, ni touches de modification ou de verrouillage
    let key = (0x08..=0xDFu8).find(|vk| !matches!(vk, 0x10..=0x14 | 0x5B..=0x5D | 0x90 | 0x91 | 0xA0..=0xA5) && down(*vk as i32));
    let Some(vk) = key else { return Capture::Waiting };
    let hotkey = Hotkey { mods, vk };
    hotkey.problem().map_or(Capture::Done(hotkey), Capture::Refused)
}

static WANTED: Mutex<Vec<(i32, Hotkey)>> = Mutex::new(vec![]);
/// Raccourcis refusés par Windows, car déjà pris.
static REFUSED: Mutex<Vec<Hotkey>> = Mutex::new(vec![]);
static THREAD: AtomicU32 = AtomicU32::new(0);

/// `pressed` reçoit le numéro du raccourci, depuis un autre fil.
pub fn start(pressed: impl Fn(i32) + Send + 'static) {
    std::thread::spawn(move || unsafe {
        let mut m: Msg = std::mem::zeroed();
        PeekMessageW(&mut m, std::ptr::null_mut(), 0, 0, 0); // crée la file de messages
        THREAD.store(GetCurrentThreadId(), SeqCst);
        let mut active = register(&[]);
        while GetMessageW(&mut m, std::ptr::null_mut(), 0, 0) > 0 {
            match m.message {
                WM_HOTKEY => pressed(m.w as i32),
                RELOAD => active = register(&active),
                _ => {}
            }
        }
    });
}

pub fn set(list: Vec<(i32, Hotkey)>) {
    let mut wanted = WANTED.lock().unwrap_or_else(|e| e.into_inner());
    if *wanted != list {
        *wanted = list;
        let id = THREAD.load(SeqCst);
        if id != 0 {
            unsafe { PostThreadMessageW(id, RELOAD, 0, 0) };
        }
    }
}

pub fn is_refused(h: Hotkey) -> bool {
    REFUSED.lock().unwrap_or_else(|e| e.into_inner()).contains(&h)
}

/// Un raccourci appartient au fil qui l'enregistre : seul ce fil appelle ceci.
fn register(old: &[i32]) -> Vec<i32> {
    let wanted = WANTED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let none = std::ptr::null_mut();
    for id in old {
        unsafe { UnregisterHotKey(none, *id) };
    }
    let (ok, bad): (Vec<_>, Vec<_>) = wanted.into_iter().partition(|(id, h)| unsafe { RegisterHotKey(none, *id, h.mods as u32 | NO_REPEAT, h.vk as u32) } != 0);
    *REFUSED.lock().unwrap_or_else(|e| e.into_inner()) = bad.into_iter().map(|b| b.1).collect();
    ok.into_iter().map(|o| o.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_and_risky_keys() {
        let f1 = Hotkey { mods: CTRL | ALT, vk: 0x70 };
        assert_eq!((f1.label().as_str(), f1.problem()), ("Ctrl + Alt + F1", None));
        assert!(Hotkey { mods: CTRL | ALT, vk: b'2' }.problem().is_some(), "AltGr + 2");
        assert!(Hotkey { mods: SHIFT, vk: b'A' }.problem().is_some());
        assert!(Hotkey { mods: 0, vk: 0x74 }.problem().is_some(), "F5 seul");
        assert!(Hotkey { mods: 0, vk: 0x87 }.problem().is_none(), "F24 seul");
        assert!(Hotkey { mods: WIN | SHIFT, vk: b'G' }.problem().is_none());
    }
}
