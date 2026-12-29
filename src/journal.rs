//! Journal court (`%APPDATA%\Lueur\journal.txt`) : démarrages, veilles et fermetures.
//! Un démarrage sans « fermeture » juste avant : Lueur a été tué ou Windows s'est arrêté.

use crate::config::Config;
use std::io::Write;

const MAX: u64 = 64 * 1024;

#[link(name = "kernel32")]
extern "system" {
    /// année, mois, jour de la semaine, jour, heure, minute, seconde, ms
    fn GetLocalTime(t: *mut [u16; 8]);
}

pub fn log(text: &str) {
    let path = Config::folder().join("journal.txt");
    let _ = std::fs::create_dir_all(Config::folder());
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX) {
        let _ = std::fs::rename(&path, path.with_extension("ancien.txt"));
    }
    let mut t = [0; 8];
    unsafe { GetLocalTime(&mut t) };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{:04}-{:02}-{:02} {:02}:{:02}:{:02}  {text}", t[0], t[1], t[3], t[4], t[5], t[6]);
    }
}

/// Note aussi les erreurs qui arrêtent le programme.
pub fn watch_panics() {
    std::panic::set_hook(Box::new(|p| log(&format!("ERREUR, arrêt : {p}"))));
}
