//! Automatismes : profil des jeux, extinction quand le PC est verrouillé ou inactif.

use crate::config::Profile;
use crate::engine::Engine;
use crate::{journal, system};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoConfig {
    pub game: bool,
    /// Nom du profil à activer pendant un jeu.
    pub profile: String,
    /// Programmes à traiter comme des jeux (« jeu.exe »), ou à ignorer.
    pub extra: Vec<String>,
    pub ignored: Vec<String>,
    /// Réglages d'avant le jeu, gardés pour y revenir même après un redémarrage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Before>,
    pub lock_off: bool,
    /// 0 = jamais.
    pub idle_minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Before {
    pub settings: Profile,
    pub last: String,
}

impl Default for AutoConfig {
    fn default() -> Self {
        Self { game: true, profile: "Gaming".into(), extra: vec![], ignored: vec![], before: None, lock_off: true, idle_minutes: 15 }
    }
}

/// « Jeu.exe, autre » -> liste en minuscules, avec « .exe ».
pub fn parse_list(text: &str) -> Vec<String> {
    let clean = |s: &str| {
        let s = s.trim().rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
        if s.is_empty() || s.ends_with(".exe") { s } else { s + ".exe" }
    };
    text.split([',', ';']).map(clean).filter(|s| !s.is_empty()).collect()
}

fn file_name(path: &str) -> String {
    path.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

/// `known` : jeux déjà reconnus par Windows, chemins en minuscules.
fn is_game(path: &str, cfg: &AutoConfig, known: &[String]) -> bool {
    const FOLDERS: [&str; 5] = [r"\steamapps\common\", r"\epic games\", r"\ea games\", r"\xboxgames\", r"\riot games\"];
    const NOT_GAMES: [&str; 10] = ["launcher", "crash", "setup", "install", "updater", "helper", "wallpaper", "easyanticheat", "riotclient", "vcredist"];
    let (path, name) = (path.to_lowercase(), file_name(path));
    if cfg.ignored.contains(&name) {
        return false;
    }
    if cfg.extra.contains(&name) {
        return true;
    }
    !NOT_GAMES.iter().any(|n| name.contains(n)) && (known.contains(&path) || FOLDERS.iter().any(|f| path.contains(f)))
}

/// Tourne jusqu'à l'arrêt ; `changed` prévient l'interface.
pub fn run(engine: &Engine, changed: impl Fn()) {
    let mut playing: Option<(u32, String)> = None;
    let (mut seen, mut checked) = (String::new(), None::<Instant>);
    // un jeu quitté pendant que Lueur était fermé
    if engine.config().auto.before.is_some() {
        engine.update(|c| c.end_game());
        changed();
    }
    let mut last = Instant::now();
    while !engine.quitting() {
        if last.elapsed() > Duration::from_secs(15) {
            journal::log(&format!("sortie de veille après {} min", last.elapsed().as_secs() / 60));
        }
        last = Instant::now();
        let cfg = engine.config().auto;
        if checked.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            checked = Some(Instant::now());
            let ended = playing.as_ref().is_some_and(|(pid, name)| !cfg.game || cfg.ignored.contains(name) || !system::processes().iter().any(|p| p.0 == *pid && p.1 == *name));
            if ended {
                playing = None;
                seen.clear();
                engine.update(|c| c.end_game());
                changed();
            }
            if let Some((pid, path)) = system::foreground_program().filter(|p| cfg.game && playing.is_none() && p.1 != seen) {
                if is_game(&path, &cfg, &system::known_games()) {
                    playing = Some((pid, file_name(&path)));
                    engine.update(|c| c.begin_game());
                    changed();
                }
                seen = path;
            }
            *engine.game.lock().unwrap_or_else(|e| e.into_inner()) = playing.as_ref().map(|p| p.1.clone());
        }
        let idle = cfg.idle_minutes > 0 && system::idle_time() >= Duration::from_secs(cfg.idle_minutes as u64 * 60);
        let locked = cfg.lock_off && system::locked();
        let away = locked || (idle && playing.is_none() && !system::fullscreen());
        if engine.away.swap(away, Relaxed) != away {
            journal::log(if locked { "PC verrouillé, lumières éteintes" } else if away { "PC inactif, lumières éteintes" } else { "PC de nouveau actif" });
            // la souris a pu oublier son image en dormant
            engine.resend();
            engine.refresh();
        }
        std::thread::sleep(Duration::from_millis(if away { 200 } else { 1000 }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_are_recognised() {
        let mut c = AutoConfig::default();
        let known = vec![r"e:\wg\world_of_tanks_eu\win64\worldoftanks.exe".to_string()];
        assert!(is_game(r"E:\WG\World_of_Tanks_EU\win64\WorldOfTanks.exe", &c, &known));
        assert!(is_game(r"E:\SteamLibrary\steamapps\common\PEAK\PEAK.exe", &c, &[]));
        assert!(!is_game(r"C:\Program Files\Epic Games\Launcher\EpicGamesLauncher.exe", &c, &[]));
        assert!(!is_game(r"C:\Windows\explorer.exe", &c, &known));
        c.extra = parse_list(" Explorer , D:\\x\\Autre.EXE;");
        assert_eq!(c.extra, ["explorer.exe", "autre.exe"]);
        assert!(is_game(r"C:\Windows\explorer.exe", &c, &[]));
        c.ignored = parse_list("peak");
        assert!(!is_game(r"E:\SteamLibrary\steamapps\common\PEAK\PEAK.exe", &c, &[]));
    }
}
