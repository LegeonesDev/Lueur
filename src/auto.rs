//! Automatismes : profil des jeux et logiciels, horaires, extinction quand le PC est
//! verrouillé ou inactif.

use crate::config::Profile;
use crate::engine::{Engine, Game};
use crate::{history, journal, system};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

/// Programmes récents proposés dans les réglages.
const RECENT: usize = 6;

/// Profil d'un jeu ou d'un logiciel précis.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// Tel que tapé : « jeu », « Jeu.exe »…
    pub program: String,
    pub profile: String,
}

impl Rule {
    fn covers(&self, name: &str) -> bool {
        parse_list(&self.program).iter().any(|p| p == name)
    }
}

/// Profil d'une partie de la journée, en minutes depuis minuit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub from: u16,
    pub to: u16,
    pub profile: String,
}

impl Slot {
    /// Une fin avant le début = le lendemain.
    fn covers(&self, now: u16) -> bool {
        if self.from <= self.to { (self.from..self.to).contains(&now) } else { now >= self.from || now < self.to }
    }
}

/// « 23:30 », « 23h30 », « 8h », « 8 » -> minutes depuis minuit.
pub fn parse_time(text: &str) -> Option<u16> {
    let text = text.trim().to_lowercase().replace('h', ":");
    let (h, m) = text.split_once(':').unwrap_or((&text, ""));
    let number = |s: &str| if s.trim().is_empty() { Some(0) } else { s.trim().parse::<u16>().ok() };
    let (h, m) = (h.trim().parse::<u16>().ok()?, number(m)?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn time_label(t: u16) -> String {
    format!("{:02}:{:02}", t / 60, t % 60)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AutoConfig {
    pub game: bool,
    /// Nom du profil à activer pendant un jeu ; vide = seulement les règles.
    pub profile: String,
    pub rules: Vec<Rule>,
    pub slots: Vec<Slot>,
    /// Programmes à traiter comme des jeux (« jeu.exe »), ou à ignorer.
    pub extra: Vec<String>,
    pub ignored: Vec<String>,
    /// Réglages d'avant le jeu, gardés pour y revenir même après un redémarrage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub before: Option<Before>,
    /// Réglages d'avant l'horaire en cours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub night: Option<Before>,
    pub lock_off: bool,
    /// 0 = jamais.
    pub idle_minutes: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Before {
    pub settings: Profile,
    pub last: String,
    /// Profil emprunté.
    #[serde(default)]
    pub profile: String,
}

impl Default for AutoConfig {
    fn default() -> Self {
        Self { game: true, profile: "Gaming".into(), rules: vec![], slots: vec![], extra: vec![], ignored: vec![], before: None, night: None, lock_off: true, idle_minutes: 15 }
    }
}

impl AutoConfig {
    /// Profil voulu pendant ce programme.
    fn profile_for(&self, p: &Program) -> Option<&str> {
        let rule = self.rules.iter().find(|r| r.covers(&p.name)).map(|r| r.profile.as_str());
        rule.or(p.game.then_some(self.profile.as_str())).filter(|name| self.game && !name.is_empty())
    }

    fn scheduled(&self, now: u16) -> Option<&str> {
        self.slots.iter().find(|s| s.covers(now)).map(|s| s.profile.as_str())
    }
}

/// Jeu ou logiciel suivi, jusqu'à sa fermeture.
struct Program {
    pid: u32,
    path: String,
    name: String,
    game: bool,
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
    // le dernier lancé décide
    let mut open: Vec<Program> = vec![];
    let (mut seen, mut checked) = (String::new(), None::<Instant>);
    // profils demandés au tour précédent : programme, horaire
    let mut asked: Option<(Option<String>, Option<String>)> = None;
    let mut last = Instant::now();
    while !engine.quitting() {
        if last.elapsed() > Duration::from_secs(15) {
            journal::log(&format!("sortie de veille après {} min", last.elapsed().as_secs() / 60));
        }
        last = Instant::now();
        let cfg = engine.config().auto;
        if checked.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            checked = Some(Instant::now());
            if !open.is_empty() {
                let running = system::processes();
                let before = open.len();
                open.retain(|p| !cfg.ignored.contains(&p.name) && running.iter().any(|r| r.0 == p.pid && r.1 == p.name));
                if open.len() < before {
                    seen.clear();
                }
            }
            if let Some((pid, path)) = system::foreground_program().filter(|p| p.1 != seen) {
                let name = file_name(&path);
                engine.remember_program(&name, RECENT);
                let game = is_game(&path, &cfg, &system::known_games());
                if (game || cfg.rules.iter().any(|r| r.covers(&name))) && !open.iter().any(|p| p.pid == pid) {
                    open.push(Program { pid, path: path.clone(), name, game });
                }
                seen = path;
            }
            let t = system::local_time(history::now());
            let want = (
                open.iter().rev().find_map(|p| cfg.profile_for(p)).map(String::from),
                cfg.scheduled(t[4] * 60 + t[5]).map(String::from),
            );
            if asked.as_ref() != Some(&want) {
                let before = engine.config();
                engine.update(|c| {
                    c.follow_schedule(want.1.as_deref());
                    c.follow_program(want.0.as_deref());
                });
                asked = Some(want);
                if engine.config() != before {
                    changed();
                }
            }
            engine.set_playing(open.iter().rev().find(|p| p.game).map(|p| Game { pid: p.pid, path: p.path.clone(), name: p.name.clone() }));
        }
        let playing = open.iter().any(|p| p.game);
        let idle = cfg.idle_minutes > 0 && system::idle_time() >= Duration::from_secs(cfg.idle_minutes as u64 * 60);
        let locked = cfg.lock_off && system::locked();
        let away = locked || (idle && !playing && !system::fullscreen());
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
    fn times_are_read() {
        for (text, want) in [("23:30", 1410), ("23h30", 1410), ("8h", 480), (" 8 ", 480), ("0:05", 5), ("00:00", 0), ("7H15", 435)] {
            assert_eq!(parse_time(text), Some(want), "{text}");
        }
        for bad in ["", "24:00", "12:60", "midi", "12:3a", "-1", ":30"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert_eq!(time_label(485), "08:05");
    }

    #[test]
    fn schedules_cross_midnight() {
        let slot = |from, to, p: &str| Slot { from, to, profile: p.into() };
        let c = AutoConfig { slots: vec![slot(1380, 480, "Nuit"), slot(720, 780, "Midi"), slot(600, 600, "Vide")], ..Default::default() };
        let at = |h: u16, m: u16| c.scheduled(h * 60 + m);
        assert_eq!([at(22, 59), at(23, 0), at(0, 0), at(7, 59), at(8, 0)], [None, Some("Nuit"), Some("Nuit"), Some("Nuit"), None]);
        assert_eq!([at(10, 0), at(12, 30), at(13, 0)], [None, Some("Midi"), None]);
    }

    #[test]
    fn each_program_can_have_its_profile() {
        let rule = |program: &str, profile: &str| Rule { program: program.into(), profile: profile.into() };
        let mut c = AutoConfig { rules: vec![rule("Blender", "Calme"), rule("peak.exe, autre", "Vert"), rule("", "Rien")], ..Default::default() };
        let p = |name: &str, game| Program { pid: 1, path: String::new(), name: name.into(), game };
        assert_eq!(c.profile_for(&p("blender.exe", false)), Some("Calme"));
        assert_eq!(c.profile_for(&p("peak.exe", true)), Some("Vert"));
        assert_eq!((c.profile_for(&p("wow.exe", true)), c.profile_for(&p("word.exe", false))), (Some("Gaming"), None));
        c.profile.clear();
        assert_eq!((c.profile_for(&p("wow.exe", true)), c.profile_for(&p("peak.exe", true))), (None, Some("Vert")));
        c.game = false;
        assert_eq!(c.profile_for(&p("peak.exe", true)), None);
    }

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
