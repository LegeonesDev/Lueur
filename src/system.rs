//! Intégration Windows : démarrage auto, conflits, instance unique.

use crate::devices::sys::wide;
use crate::lang::pick;
use std::ffi::c_void;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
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

/// Processeur et carte graphique, en court : « Ryzen 9 3900X », « RTX 3080 ».
pub fn hardware_names() -> (String, String) {
    let read = |key: &str, value: &str| {
        let name = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(key).and_then(|k| k.get_value::<String, _>(value));
        short_name(&name.unwrap_or_default())
    };
    (
        read(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString"),
        read(r"SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0000", "DriverDesc"),
    )
}

fn short_name(name: &str) -> String {
    const NOISE: [&str; 6] = ["AMD", "NVIDIA", "GeForce", "Intel(R)", "Core(TM)", "Processor"];
    let words = name.split_whitespace().take_while(|w| *w != "CPU" && *w != "@").filter(|w| !NOISE.contains(w) && !w.ends_with("-Core"));
    words.collect::<Vec<_>>().join(" ")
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

/// Installe OpenRGB avec le gestionnaire de paquets de Windows, qui vérifie le fichier ;
/// à défaut, ouvre son site.
pub fn install_openrgb() {
    std::thread::spawn(|| {
        let open = |file: &str, args: &str| unsafe {
            ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(file).as_ptr(), wide(args).as_ptr(), std::ptr::null(), 1) > 32
        };
        if !open("winget.exe", "install --exact --id OpenRGB.OpenRGB --source winget") {
            open("https://openrgb.org/releases.html", "");
        }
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

#[link(name = "user32")]
extern "system" {
    fn SetWindowPos(h: Handle, after: Handle, x: i32, y: i32, w: i32, height: i32, flags: u32) -> i32;
    fn GetWindowRect(h: Handle, r: *mut [i32; 4]) -> i32;
    fn ReleaseCapture() -> i32;
    fn PostMessageW(h: Handle, message: u32, w: usize, l: isize) -> i32;
    fn EnumDisplayMonitors(dc: Handle, clip: *const [i32; 4], each: extern "system" fn(Handle, Handle, *mut [i32; 4], isize) -> i32, data: isize) -> i32;
}

/// Cache cette fenêtre et lui interdit de prendre la main, même si on clique dessus.
pub fn make_quiet(title: &str) {
    const EXSTYLE: i32 = -20;
    const TOOL: isize = 0x80;
    const APP: isize = 0x4_0000;
    const NO_ACTIVATE: isize = 0x0800_0000;
    let h = window(title);
    if h.is_null() {
        return;
    }
    unsafe {
        let round = 2u32;
        DwmSetWindowAttribute(h, 33, &round, 4);
        ShowWindow(h, 0);
        SetWindowLongPtrW(h, EXSTYLE, (GetWindowLongPtrW(h, EXSTYLE) | TOOL | NO_ACTIVATE) & !APP);
    }
}

/// Affiche une fenêtre à cette place, sans rien enlever au programme en cours.
pub fn show_quietly(title: &str, [x, y, w, h]: [i32; 4]) {
    const NO_ACTIVATE: u32 = 0x10;
    const SHOW: u32 = 0x40;
    unsafe { SetWindowPos(window(title), std::ptr::null_mut(), x, y, w, h, NO_ACTIVATE | SHOW) };
}

pub fn hide(title: &str) {
    unsafe { ShowWindow(window(title), 0) };
}

/// Place d'une fenêtre : x, y, largeur, hauteur.
pub fn window_rect(title: &str) -> Option<[i32; 4]> {
    let (h, mut r) = (window(title), [0; 4]);
    (!h.is_null() && unsafe { GetWindowRect(h, &mut r) } != 0).then(|| [r[0], r[1], r[2] - r[0], r[3] - r[1]])
}

/// La fenêtre suit la souris jusqu'au relâchement, comme par sa barre de titre.
pub fn drag(title: &str) {
    const TITLE_BAR_DOWN: u32 = 0xA1;
    const CAPTION: usize = 2;
    unsafe {
        ReleaseCapture();
        PostMessageW(window(title), TITLE_BAR_DOWN, CAPTION, 0);
    }
}

fn monitor(h: Handle) -> MonitorInfo {
    let mut info = MonitorInfo { size: std::mem::size_of::<MonitorInfo>() as u32, monitor: [0; 4], work: [0, 0, 1920, 1040], flags: 0 };
    unsafe { GetMonitorInfoW(h, &mut info) };
    info
}

/// Zone utile du premier écran qui n'est pas le principal.
pub fn other_screen() -> Option<[i32; 4]> {
    extern "system" fn each(h: Handle, _: Handle, _: *mut [i32; 4], found: isize) -> i32 {
        let m = monitor(h);
        if m.flags & 1 != 0 {
            return 1;
        }
        // SAFETY : `found` est l'adresse donnée juste en dessous, encore valable.
        unsafe { *(found as *mut Option<[i32; 4]>) = Some(m.work) };
        0
    }
    let mut found = None::<[i32; 4]>;
    unsafe { EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null(), each, &mut found as *mut _ as isize) };
    found
}

pub fn on_main_screen(x: i32, y: i32) -> bool {
    monitor(unsafe { MonitorFromPoint(Point(x, y), 2) }).flags & 1 != 0
}

/// Ce point est sur un écran branché.
pub fn on_screen(x: i32, y: i32) -> bool {
    !unsafe { MonitorFromPoint(Point(x, y), 0) }.is_null()
}

/// Zone utile (sans la barre des tâches) de l'écran qui contient ce point.
pub fn work_area(x: i32, y: i32) -> [i32; 4] {
    monitor(unsafe { MonitorFromPoint(Point(x, y), 2) }).work
}

#[link(name = "kernel32")]
extern "system" {
    fn QueryInformationJobObject(job: Handle, class: i32, info: *mut u64, size: u32, used: *mut u32) -> i32;
}

/// Un terminal ou un éditeur peut fermer avec lui tout ce qu'il a lancé. Dans ce cas,
/// Lueur se relance à l'extérieur ; vrai si cette copie n'a plus qu'à s'arrêter.
pub fn leave_job() -> bool {
    use std::os::windows::process::CommandExt;
    const DONE: &str = "LUEUR_DETACHE";
    const KILL_ON_CLOSE: u64 = 0x2000;
    const BREAKAWAY: u32 = 0x0100_0000;
    // JOBOBJECT_EXTENDED_LIMIT_INFORMATION ; LimitFlags à l'octet 16
    let mut info = [0u64; 18];
    let known = unsafe { QueryInformationJobObject(std::ptr::null_mut(), 9, info.as_mut_ptr(), 144, std::ptr::null_mut()) } != 0;
    if !known || info[2] & KILL_ON_CLOSE == 0 || std::env::var_os(DONE).is_some() {
        return false;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let null = std::process::Stdio::null;
    let mut again = std::process::Command::new(exe);
    again.args(std::env::args_os().skip(1)).env(DONE, "1").creation_flags(BREAKAWAY);
    again.stdin(null()).stdout(null()).stderr(null()).spawn().is_ok()
}

const RIVALS: [(&str, &str); 6] = [
    ("icue.exe", "iCUE"),
    ("lghub_agent.exe", "Logitech G HUB"),
    ("steelseriesengine.exe", "SteelSeries GG"),
    ("signalrgb.exe", "SignalRGB"),
    ("openrgb.exe", "OpenRGB"),
    ("msi center.exe", "MSI Center"),
];

/// Programmes en cours : numéro et nom en minuscules.
pub fn processes() -> Vec<(u32, String)> {
    let mut found = Vec::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(2, 0);
        if snap as isize == -1 {
            return found;
        }
        let mut e: ProcessEntry = std::mem::zeroed();
        e.size = std::mem::size_of::<ProcessEntry>() as u32;
        let mut ok = Process32FirstW(snap, &mut e);
        while ok != 0 {
            let len = e.name.iter().position(|c| *c == 0).unwrap_or(260);
            found.push((e.pid, String::from_utf16_lossy(&e.name[..len]).to_lowercase()));
            ok = Process32NextW(snap, &mut e);
        }
        CloseHandle(snap);
    }
    found
}

/// `openrgb` : OpenRGB travaille avec Lueur, ce n'est pas un rival.
pub fn conflicts(openrgb: bool) -> String {
    let running = processes();
    let found: Vec<&str> = RIVALS.iter().filter(|r| !(openrgb && r.0 == "openrgb.exe") && running.iter().any(|p| p.1 == r.0)).map(|r| r.1).collect();
    found.join(", ")
}

#[link(name = "user32")]
extern "system" {
    fn GetWindowThreadProcessId(h: Handle, pid: *mut u32) -> u32;
    fn GetLastInputInfo(info: *mut [u32; 2]) -> i32;
}
#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn QueryFullProcessImageNameW(h: Handle, flags: u32, name: *mut u16, size: *mut u32) -> i32;
    fn GetTickCount() -> u32;
}
#[link(name = "shell32")]
extern "system" {
    fn SHQueryUserNotificationState(state: *mut i32) -> i32;
}
#[link(name = "wtsapi32")]
extern "system" {
    fn WTSQuerySessionInformationW(server: Handle, session: u32, class: i32, buf: *mut *mut i32, bytes: *mut u32) -> i32;
    fn WTSFreeMemory(p: *mut i32);
}
#[link(name = "comdlg32")]
extern "system" {
    fn GetSaveFileNameW(o: *mut FileDialog) -> i32;
    fn GetOpenFileNameW(o: *mut FileDialog) -> i32;
}

/// Numéro du programme au premier plan.
pub fn foreground_pid() -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    pid
}

/// Numéro et chemin du programme au premier plan.
pub fn foreground_program() -> Option<(u32, String)> {
    let mut pid = 0;
    let (mut path, mut size) = ([0u16; 1024], 1024);
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        // droit minimal : lire le nom
        let h = if pid == 0 { std::ptr::null_mut() } else { OpenProcess(0x1000, 0, pid) };
        if h.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(h, 0, path.as_mut_ptr(), &mut size);
        CloseHandle(h);
        (ok != 0).then(|| (pid, String::from_utf16_lossy(&path[..size as usize])))
    }
}

/// Jeux que Windows a déjà reconnus, chemins en minuscules.
pub fn known_games() -> Vec<String> {
    let Ok(root) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"System\GameConfigStore\Children") else { return vec![] };
    let path = |k: String| root.open_subkey(k).ok()?.get_value::<String, _>("MatchedExeFullPath").ok();
    root.enum_keys().flatten().filter_map(path).map(|p| p.to_lowercase()).collect()
}

#[link(name = "kernel32")]
extern "system" {
    fn AttachConsole(pid: u32) -> i32;
    fn GetStdHandle(id: u32) -> Handle;
    fn FileTimeToSystemTime(f: *const u64, s: *mut [u16; 8]) -> i32;
    fn SystemTimeToTzSpecificLocalTime(zone: *const c_void, utc: *const [u16; 8], local: *mut [u16; 8]) -> i32;
}
#[link(name = "winmm")]
extern "system" {
    fn PlaySoundW(name: *const u16, module: Handle, flags: u32) -> i32;
}

/// Écrit dans le terminal qui a lancé Lueur, s'il y en a un.
pub fn console() {
    // une sortie déjà redirigée vers un fichier ou un autre programme reste en place
    const ERROR_OUTPUT: u32 = -12i32 as u32;
    unsafe {
        if GetStdHandle(ERROR_OUTPUT).is_null() {
            AttachConsole(u32::MAX);
        }
    }
}

/// Heure locale d'un instant (secondes depuis 1970) :
/// année, mois, jour de la semaine, jour, heure, minute, seconde, ms.
pub fn local_time(unix: u64) -> [u16; 8] {
    let (ticks, mut utc, mut local) = ((unix + 11_644_473_600) * 10_000_000, [0; 8], [0; 8]);
    unsafe {
        FileTimeToSystemTime(&ticks, &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local);
    }
    local
}

/// Son d'erreur de Windows : il s'entend même si les notifications sont coupées.
pub fn alarm() {
    const ALIAS_ASYNC: u32 = 0x1_0001;
    unsafe { PlaySoundW(wide("SystemHand").as_ptr(), std::ptr::null_mut(), ALIAS_ASYNC) };
}

/// Temps depuis la dernière action au clavier ou à la souris.
pub fn idle_time() -> std::time::Duration {
    let mut info = [8, 0];
    let ok = unsafe { GetLastInputInfo(&mut info) } != 0;
    let ms = if ok { unsafe { GetTickCount() }.wrapping_sub(info[1]) } else { 0 };
    std::time::Duration::from_millis(ms as u64)
}

/// Film, présentation ou jeu en plein écran.
pub fn fullscreen() -> bool {
    let mut state = 0;
    unsafe { SHQueryUserNotificationState(&mut state) };
    (2..=4).contains(&state)
}

pub fn locked() -> bool {
    let (mut p, mut size) = (std::ptr::null_mut::<i32>(), 0);
    unsafe {
        // WTSSessionInfoEx : niveau, alignement, session, état, puis 0 = verrouillée
        if WTSQuerySessionInformationW(std::ptr::null_mut(), u32::MAX, 25, &mut p, &mut size) == 0 || p.is_null() {
            return false;
        }
        let locked = size >= 20 && *p == 1 && *p.add(4) == 0;
        WTSFreeMemory(p);
        locked
    }
}

/// OPENFILENAMEW
#[repr(C)]
struct FileDialog {
    size: u32,
    owner: Handle,
    instance: Handle,
    filter: *const u16,
    custom: *mut u16,
    custom_max: u32,
    filter_index: u32,
    file: *mut u16,
    file_max: u32,
    title_out: *mut u16,
    title_max: u32,
    dir: *const u16,
    title: *const u16,
    flags: u32,
    offsets: [u16; 2],
    extension: *const u16,
    data: isize,
    hook: Handle,
    template: *const u16,
    reserved: Handle,
    reserved2: u32,
    flags_ex: u32,
}

/// Choix d'un programme ; rend le nom de son fichier. Bloque jusqu'à la réponse.
pub fn pick_program() -> Option<String> {
    let path = dialog(false, pick("Programmes (*.exe)\0*.exe\0", "Programs (*.exe)\0*.exe\0"), "exe", pick("Choisir un jeu ou un logiciel", "Choose a game or program"))?;
    Some(path.file_name()?.to_string_lossy().to_lowercase())
}

/// Fenêtre « Enregistrer » ou « Ouvrir » ; bloque jusqu'à la réponse.
pub fn pick_file(save: bool) -> Option<std::path::PathBuf> {
    let title = if save { pick("Enregistrer les réglages de Lueur", "Save Lueur settings") } else { pick("Importer des réglages de Lueur", "Import Lueur settings") };
    dialog(save, pick("Réglages de Lueur (*.json)\0*.json\0", "Lueur settings (*.json)\0*.json\0"), "json", title)
}

fn dialog(save: bool, filter: &str, extension: &str, title: &str) -> Option<std::path::PathBuf> {
    // écraser demande confirmation, le dossier courant ne change pas
    const SAVE: u32 = 0x2 | 0x8 | 0x4 | 0x800;
    const OPEN: u32 = 0x8 | 0x4 | 0x800 | 0x1000;
    let (filter, extension, title) = (wide(filter), wide(extension), wide(title));
    let mut file = [0u16; 1024];
    if save {
        let name = wide("Lueur.json");
        file[..name.len()].copy_from_slice(&name);
    }
    unsafe {
        let mut o: FileDialog = std::mem::zeroed();
        o.size = std::mem::size_of::<FileDialog>() as u32;
        o.owner = window("Lueur");
        (o.filter, o.file, o.file_max) = (filter.as_ptr(), file.as_mut_ptr(), 1024);
        (o.title, o.extension, o.flags) = (title.as_ptr(), extension.as_ptr(), if save { SAVE } else { OPEN });
        if (if save { GetSaveFileNameW(&mut o) } else { GetOpenFileNameW(&mut o) }) == 0 {
            return None;
        }
    }
    let len = file.iter().position(|c| *c == 0)?;
    Some(String::from_utf16_lossy(&file[..len]).into())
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
        assert_eq!(std::mem::size_of::<FileDialog>(), 152);
    }

    #[test]
    fn local_time_reads() {
        let t = local_time(1_798_675_200); // 2026-12-31 00:00 UTC
        assert_eq!((t[0], t[1]), (2026, 12));
        assert!(t[3] >= 30 && t[5] % 15 == 0 && t[6] == 0);
    }

    #[test]
    fn hardware_names_are_short() {
        assert_eq!(short_name("AMD Ryzen 9 3900X 12-Core Processor            "), "Ryzen 9 3900X");
        assert_eq!(short_name("NVIDIA GeForce RTX 3080"), "RTX 3080");
        assert_eq!(short_name("Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz"), "i7-9700K");
    }

    #[test]
    fn session_queries_answer() {
        assert!(!processes().is_empty());
        assert!(idle_time().as_secs() < 60 * 60 * 24 * 50);
        println!("verrouillé {} plein écran {} jeux {}", locked(), fullscreen(), known_games().len());
    }
}

#[link(name = "kernel32")]
extern "system" {
    fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
}

/// Charge du processeur en % depuis l'appel précédent. `last` : temps au repos et total.
pub fn cpu_load(last: &mut (u64, u64)) -> Option<f32> {
    let (mut idle, mut kernel, mut user) = (0, 0, 0);
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }
    // le temps « noyau » de Windows contient déjà le repos
    let before = std::mem::replace(last, (idle, kernel + user));
    let all = last.1.checked_sub(before.1).filter(|t| *t > 0 && before.1 > 0)?;
    Some((100.0 * (1.0 - last.0.saturating_sub(before.0) as f32 / all as f32)).clamp(0.0, 100.0))
}
