use crate::airflow::Airflow;
use crate::alerts::AlertConfig;
use crate::auto::{AutoConfig, Before};
use crate::cooling::{CoolingConfig, PumpMode};
use crate::devices::{lamparray, Driver};
use crate::effects::{self, EffectConfig, Kind};
use crate::hotkeys::Hotkey;
use crate::keys::KeysConfig;
use crate::lang::{percent, pick, Lang};
use crate::play::PlayConfig;
use crate::t;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DeviceConfig {
    pub enabled: bool,
    pub brightness: f32,
    /// Équilibre rouge, vert, bleu ; absent = celui du pilote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gain: Option<[f32; 3]>,
}

impl Default for DeviceConfig {
    fn default() -> Self {
        Self { enabled: true, brightness: 1.0, gain: None }
    }
}

/// Ambiance complète : lumières et refroidissement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub name: String,
    pub lights_on: bool,
    pub brightness: f32,
    pub effect: EffectConfig,
    #[serde(default)]
    pub keys: KeysConfig,
    pub cooling: CoolingConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<Hotkey>,
    /// Sensibilité de la souris tant que ce profil est le dernier choisi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dpi: Option<u16>,
}

impl Profile {
    fn defaults() -> Vec<Self> {
        let effect = EffectConfig { kind: Kind::Rainbow, ..Default::default() };
        let cooling = |pump, preset| CoolingConfig { pump, preset, ..Default::default() };
        vec![
            Self { name: "Gaming".into(), lights_on: true, brightness: 0.5, effect: effect.clone(), keys: KeysConfig::default(), cooling: cooling(PumpMode::Extreme, 2), hotkey: None, dpi: None },
            Self { name: "Full black".into(), lights_on: false, brightness: 0.5, effect, keys: KeysConfig::default(), cooling: cooling(PumpMode::Quiet, 0), hotkey: None, dpi: None },
        ]
    }

    pub fn summary(&self) -> String {
        let light = if self.lights_on && self.keys.only_keyboard() {
            t!("Clavier seul", "Keyboard only")
        } else if self.lights_on {
            format!("{}, {}", effects::info(self.effect.kind).name(), percent((self.brightness * 100.0).round()))
        } else {
            t!("Lumières éteintes", "Lights off")
        };
        if !self.cooling.enabled {
            return light;
        }
        let pump = match self.cooling.pump {
            PumpMode::Quiet => pick("silencieuse", "quiet"),
            PumpMode::Balanced => pick("équilibrée", "balanced"),
            PumpMode::Extreme => pick("maximale", "maximum"),
        };
        t!("{light}  ·  Ventilateurs : {}  ·  Pompe : {pump}", "{light}  ·  Fans: {}  ·  Pump: {pump}", self.cooling.name())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub lights_on: bool,
    pub brightness: f32,
    pub effect: EffectConfig,
    /// Zones du clavier.
    pub keys: KeysConfig,
    pub devices: BTreeMap<String, DeviceConfig>,
    /// « appareil/zone » -> x, y, largeur, hauteur
    pub layout: BTreeMap<String, [f32; 4]>,
    /// « appareil/zone » -> nom choisi
    pub names: BTreeMap<String, String>,
    /// « appareil/zone » non branchés : éteints et absents du plan
    pub hidden: BTreeSet<String>,
    pub cooling: CoolingConfig,
    /// Ventilateurs du boîtier
    pub airflow: Airflow,
    pub profiles: Vec<Profile>,
    /// Dernier profil activé.
    pub last: String,
    pub auto: AutoConfig,
    pub alerts: AlertConfig,
    pub play: PlayConfig,
    /// Raccourci qui allume ou éteint les lumières.
    pub lights_hotkey: Option<Hotkey>,
    pub lang: Lang,
    /// Chercher les mises à jour chaque jour.
    pub updates: bool,
    /// Piloter les autres appareils avec OpenRGB.
    pub openrgb: bool,
    /// Signaler leurs modèles, et ceux qui le sont déjà.
    pub share: bool,
    pub shared: BTreeSet<String>,
    /// Place de la fenêtre à l'écran : x, y, largeur, hauteur.
    pub window: Option<[i32; 4]>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lights_on: true,
            brightness: 1.0,
            effect: EffectConfig::default(),
            keys: KeysConfig::default(),
            devices: BTreeMap::new(),
            layout: BTreeMap::new(),
            names: BTreeMap::new(),
            hidden: BTreeSet::new(),
            airflow: Airflow::default(),
            profiles: Profile::defaults(),
            last: String::new(),
            auto: AutoConfig::default(),
            alerts: AlertConfig::default(),
            play: PlayConfig::default(),
            lights_hotkey: None,
            lang: Lang::Auto,
            updates: true,
            openrgb: false,
            share: false,
            shared: BTreeSet::new(),
            window: None,
            cooling: CoolingConfig::default(),
        }
    }
}

impl Config {
    pub fn device(&self, id: &str) -> DeviceConfig {
        self.devices.get(id).cloned().unwrap_or_else(|| Self::fresh(id))
    }

    fn fresh(id: &str) -> DeviceConfig {
        DeviceConfig { enabled: id != lamparray::ID, ..Default::default() }
    }

    pub fn device_mut(&mut self, id: &str) -> &mut DeviceConfig {
        self.devices.entry(id.into()).or_insert_with(|| Self::fresh(id))
    }

    pub fn gain(&self, driver: &Driver) -> [f32; 3] {
        self.devices.get(driver.id).and_then(|d| d.gain).unwrap_or(driver.gain)
    }

    /// Un profil éteint ne touche pas à l'effet : on le retrouve en rallumant.
    pub fn apply(&mut self, index: usize) {
        let Some(p) = self.profiles.get(index).cloned() else { return };
        self.last = p.name;
        self.lights_on = p.lights_on;
        self.cooling = p.cooling;
        if p.lights_on {
            (self.brightness, self.effect, self.keys) = (p.brightness, p.effect, p.keys);
        }
    }

    pub fn matches(&self, p: &Profile) -> bool {
        let same_light = !p.lights_on || (self.effect == p.effect && self.keys.same(&p.keys) && (self.brightness - p.brightness).abs() < 0.005);
        self.lights_on == p.lights_on && self.cooling == p.cooling && same_light
    }

    /// Un seul profil est actif : entre deux profils pareils, le dernier choisi.
    pub fn active(&self, p: &Profile) -> bool {
        let last = self.profiles.iter().any(|x| x.name == self.last && self.matches(x));
        self.matches(p) && (!last || p.name == self.last)
    }

    /// DPI voulu pour la souris ; `None` = celui de l'utilisateur.
    pub fn dpi(&self) -> Option<u16> {
        self.profiles.iter().find(|p| p.name == self.last)?.dpi
    }

    /// Les réglages en cours, sous forme de profil.
    pub fn current(&self, name: &str) -> Profile {
        Profile { name: name.into(), lights_on: self.lights_on, brightness: self.brightness, effect: self.effect.clone(), keys: self.keys.clone(), cooling: self.cooling.clone(), hotkey: None, dpi: None }
    }

    /// Le dernier profil activé, si les réglages en cours s'en sont écartés.
    /// Allumer ou éteindre les lumières ne compte pas ; un profil éteint ne suit que le refroidissement.
    pub fn modified(&self) -> Option<&str> {
        let p = self.profiles.iter().find(|p| p.name == self.last)?;
        let same = self.matches(&Profile { lights_on: self.lights_on, ..p.clone() }) || (!p.lights_on && self.cooling == p.cooling);
        (!same).then_some(p.name.as_str())
    }

    /// Range les changements dans le dernier profil activé.
    pub fn keep(&mut self) {
        let Some(p) = self.profiles.iter_mut().find(|p| p.name == self.last) else { return };
        p.cooling = self.cooling.clone();
        if p.lights_on {
            (p.brightness, p.effect, p.keys) = (self.brightness, self.effect.clone(), self.keys.clone());
        }
    }

    /// Oublie les changements, sans allumer ni éteindre.
    pub fn revert(&mut self) {
        let lights = self.lights_on;
        if let Some(i) = self.profiles.iter().position(|p| p.name == self.last) {
            self.apply(i);
            self.lights_on = lights;
        }
    }

    /// « Jeux », puis « Jeux 2 »…
    fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.profiles.iter().any(|p| p.name == n);
        std::iter::once(base.to_string()).chain((2..).map(|i| format!("{base} {i}"))).find(|n| !taken(n)).unwrap_or_default()
    }

    /// Nouveau profil avec les réglages en cours ; rend son rang.
    pub fn create_profile(&mut self) -> usize {
        let name = self.free_name(pick("Nouveau profil", "New profile"));
        self.profiles.push(self.current(&name));
        self.last = name;
        self.profiles.len() - 1
    }

    /// Copie placée juste après ; rend son rang. Un raccourci ne sert qu'une fois.
    pub fn duplicate_profile(&mut self, index: usize) -> usize {
        let Some(p) = self.profiles.get(index) else { return index };
        let copy = Profile { name: self.free_name(&p.name), hotkey: None, ..p.clone() };
        self.profiles.insert(index + 1, copy);
        index + 1
    }

    pub fn rename_profile(&mut self, index: usize, name: &str) {
        let Some(p) = self.profiles.get_mut(index) else { return };
        let old = std::mem::replace(&mut p.name, name.into());
        if self.profiles.iter().any(|p| p.name == old) {
            return; // un homonyme garde ses liens
        }
        let a = &mut self.auto;
        let named = [&mut self.last, &mut a.profile].into_iter();
        let named = named.chain(a.rules.iter_mut().map(|r| &mut r.profile)).chain(a.slots.iter_mut().map(|s| &mut s.profile));
        let named = named.chain([&mut a.before, &mut a.night].into_iter().flatten().flat_map(|b| [&mut b.last, &mut b.profile]));
        named.filter(|n| **n == old).for_each(|n| *n = name.into());
    }

    /// Remplace les réglages en cours ; rend les précédents.
    fn swap(&mut self, p: Profile, last: String) -> (Profile, String) {
        let old = (self.current(""), std::mem::replace(&mut self.last, last));
        (self.lights_on, self.brightness, self.effect, self.keys, self.cooling) = (p.lights_on, p.brightness, p.effect, p.keys, p.cooling);
        old
    }

    /// Emprunte un profil, ou rend les réglages d'avant avec `None`. Un autre profil
    /// choisi entre-temps par l'utilisateur reste en place.
    fn borrow(&mut self, place: fn(&mut AutoConfig) -> &mut Option<Before>, want: Option<&str>) {
        if place(&mut self.auto).as_ref().map(|b| b.profile.as_str()) == want {
            return;
        }
        if let Some(b) = place(&mut self.auto).take() {
            if self.last == b.profile {
                self.swap(b.settings, b.last);
            }
        }
        if let Some(i) = want.and_then(|w| self.profiles.iter().position(|p| p.name == w)) {
            let before = Before { settings: self.current(""), last: self.last.clone(), profile: self.profiles[i].name.clone() };
            *place(&mut self.auto) = Some(before);
            self.apply(i);
        }
    }

    /// Profil du jeu ou du logiciel en cours.
    pub fn follow_program(&mut self, want: Option<&str>) {
        self.borrow(|a| &mut a.before, want);
    }

    /// Profil de l'horaire en cours. Pendant un jeu, il change ce que l'on retrouvera ensuite.
    pub fn follow_schedule(&mut self, want: Option<&str>) {
        let playing = self.auto.before.take_if(|b| b.profile == self.last);
        let now = playing.as_ref().map(|b| self.swap(b.settings.clone(), b.last.clone()));
        self.borrow(|a| &mut a.night, want);
        if let (Some(b), Some((settings, last))) = (playing, now) {
            let (settings, last) = self.swap(settings, last);
            self.auto.before = Some(Before { settings, last, ..b });
        }
    }

    /// Modifie un profil ; s'il est actif, les réglages en cours suivent.
    pub fn edit_profile(&mut self, index: usize, change: impl FnOnce(&mut Profile)) {
        let Some(p) = self.profiles.get(index) else { return };
        let active = self.matches(p);
        change(&mut self.profiles[index]);
        if active {
            self.apply(index);
        }
    }

    pub fn folder() -> PathBuf {
        std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("Lueur")
    }

    fn path() -> PathBuf {
        Self::folder().join("config.json")
    }

    /// Un fichier illisible est mis de côté, jamais écrasé.
    pub fn load() -> Self {
        let path = Self::path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        Self::parse(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(&path, path.with_extension("invalide.json"));
            Self::default()
        })
    }

    fn parse(text: &str) -> Result<Self> {
        let mut c: Self = serde_json::from_str(text)?;
        if let Some(trims) = c.airflow.trims.take() {
            c.cooling.trims = trims;
            c.profiles.iter_mut().for_each(|p| p.cooling.trims = trims);
        }
        // gardé par une version d'avant les profils par programme
        let game = c.auto.profile.clone();
        c.auto.before.iter_mut().filter(|b| b.profile.is_empty()).for_each(|b| b.profile = game.clone());
        if c.last.is_empty() {
            c.last = c.profiles.iter().find(|p| c.matches(p)).map_or(String::new(), |p| p.name.clone());
        }
        Ok(c)
    }

    /// Copie des réglages, à garder ou à passer à un autre PC.
    pub fn export(&self, to: &std::path::Path) -> Result<()> {
        let mut c = self.clone();
        // les réglages choisis, pas ceux empruntés par un jeu ou un horaire
        c.follow_program(None);
        c.follow_schedule(None);
        // propres à ce PC
        (c.share, c.shared) = (false, BTreeSet::new());
        let fresh = AlertConfig::default();
        (c.alerts.told, c.alerts.turning) = (fresh.told, fresh.turning);
        Ok(std::fs::write(to, serde_json::to_string_pretty(&c)?)?)
    }

    /// Lit une copie ; les réglages remplacés restent dans « config.avant-import.json ».
    pub fn import(from: &std::path::Path) -> Result<Self> {
        let text = std::fs::read_to_string(from).context("fichier illisible")?;
        let raw: serde_json::Value = serde_json::from_str(&text).context("ce n'est pas une sauvegarde de Lueur")?;
        ensure!(raw.get("profiles").is_some() && raw.get("effect").is_some(), "ce n'est pas une sauvegarde de Lueur");
        let mut c = Self::parse(&text).context("sauvegarde abîmée")?;
        (c.auto.before, c.auto.night) = (None, None);
        let path = Self::path();
        if path.exists() {
            std::fs::copy(&path, path.with_extension("avant-import.json"))?;
        }
        Ok(c)
    }

    pub fn save(&self) -> Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Range les réglages en cours sous ce nom.
    fn save(c: &mut Config, name: &str) {
        let p = c.current(name);
        match c.profiles.iter_mut().find(|x| x.name == name) {
            Some(old) => *old = Profile { hotkey: old.hotkey, dpi: old.dpi, ..p },
            None => c.profiles.push(p),
        }
        c.last = name.into();
    }

    #[test]
    fn changes_are_kept_or_forgotten() {
        let mut c = Config::default();
        c.apply(0);
        (c.brightness, c.lights_on, c.cooling.preset) = (0.2, false, 1);
        let changed = c.clone();
        c.revert();
        assert_eq!((c.brightness, c.lights_on, c.cooling.preset, c.modified()), (0.5, false, 2, None), "les lumières restent éteintes");
        c = changed;
        c.keep();
        assert_eq!((c.modified(), c.profiles[0].brightness, c.profiles[0].lights_on), (None, 0.2, true), "le profil garde ses lumières");
        // rallumer dans un profil éteint n'est pas un changement, le refroidissement si
        c.apply(1);
        (c.lights_on, c.effect.kind) = (true, Kind::Fire);
        assert_eq!(c.modified(), None);
        c.cooling.trims[2] = 5;
        assert_eq!(c.modified(), Some("Full black"));
        c.keep();
        assert!(c.modified().is_none() && !c.profiles[1].lights_on && c.profiles[1].cooling.trims[2] == 5);
    }

    #[test]
    fn new_profiles_have_their_own_name() {
        let mut c = Config::default();
        c.brightness = 0.3;
        c.profiles[0].hotkey = Some(Hotkey { mods: 2, vk: 0x70 });
        assert_eq!(c.duplicate_profile(0), 1);
        assert_eq!((c.profiles[1].name.as_str(), c.profiles[1].hotkey), ("Gaming 2", None));
        assert_eq!((c.create_profile(), c.create_profile()), (3, 4));
        assert_ne!(c.profiles[3].name, c.profiles[4].name);
        assert_eq!((c.last.clone(), c.profiles[4].brightness, c.modified()), (c.profiles[4].name.clone(), 0.3, None));
        let active = |c: &Config| c.profiles.iter().filter(|p| c.active(p)).map(|p| p.name.clone()).collect::<Vec<_>>();
        assert_eq!(active(&c), [c.last.clone()], "deux profils pareils, un seul actif");
        assert_eq!(c.duplicate_profile(99), 99);
        assert_eq!(c.profiles.len(), 5);
    }

    #[test]
    fn games_borrow_a_profile() {
        let mut c = Config::default();
        c.apply(1);
        let calm = c.clone();
        c.follow_program(Some("Gaming"));
        assert!(c.matches(&c.profiles[0]) && c.last == "Gaming");
        c.follow_program(Some("Gaming"));
        c.follow_program(None);
        assert_eq!(c, calm, "tout revient comme avant");
        c.follow_program(None);
        assert_eq!(c, calm);
        c.follow_program(Some("Gaming"));
        c.lights_on = false;
        c.follow_program(None);
        assert_eq!(c, calm, "éteindre pendant le jeu n'empêche pas le retour");
        c.apply(0);
        save(&mut c, "Autre");
        c.apply(1);
        let calm = c.clone();
        c.follow_program(Some("Gaming"));
        c.follow_program(Some("Autre"));
        assert_eq!(c.last, "Autre", "un logiciel lancé pendant un jeu");
        c.follow_program(None);
        assert_eq!(c, calm, "les réglages de départ, pas ceux du jeu");
        c.follow_program(Some("Gaming"));
        c.apply(2);
        c.follow_program(None);
        assert!(c.last == "Autre" && c.auto.before.is_none(), "un profil choisi pendant le jeu reste");
        c.follow_program(Some("Disparu"));
        assert!(c.auto.before.is_none() && c.last == "Autre");
    }

    #[test]
    fn schedules_and_games_mix() {
        let mut start = Config::default();
        start.brightness = 0.7;
        save(&mut start, "Jour");
        // un horaire qui commence et finit pendant un jeu ne le dérange pas
        let mut c = start.clone();
        c.follow_program(Some("Gaming"));
        let gaming = c.current("");
        c.follow_schedule(Some("Full black"));
        assert!(c.current("") == gaming && c.last == "Gaming");
        c.follow_program(None);
        assert!(!c.lights_on && c.last == "Full black", "le jeu fini, c'est la nuit");
        c.follow_program(Some("Gaming"));
        c.follow_schedule(None);
        assert_eq!(c.last, "Gaming");
        c.follow_program(None);
        assert_eq!(c, start);
        // un profil choisi à la main pendant l'horaire reste, même après un jeu
        c.follow_schedule(Some("Full black"));
        c.apply(0);
        c.follow_program(Some("Full black"));
        c.follow_program(None);
        assert_eq!(c.last, "Gaming");
        c.follow_schedule(None);
        assert!(c.last == "Gaming" && c.auto.night.is_none());
        // renommer pendant l'emprunt n'empêche pas le retour
        let mut c = start.clone();
        c.auto.slots.push(crate::auto::Slot { from: 0, to: 60, profile: "Full black".into() });
        c.follow_schedule(Some("Full black"));
        c.rename_profile(1, "Nuit");
        assert_eq!(c.auto.slots[0].profile, "Nuit");
        c.follow_schedule(None);
        assert_eq!((c.last.as_str(), c.brightness), ("Jour", 0.7));
    }

    #[test]
    fn renames_follow_and_changes_show() {
        let mut c = Config::default();
        assert_eq!(c.modified(), None);
        c.apply(0);
        c.rename_profile(0, "Jeux");
        assert_eq!((c.last.as_str(), c.auto.profile.as_str(), c.modified()), ("Jeux", "Jeux", None));
        c.lights_on = false;
        assert_eq!(c.modified(), None);
        c.cooling.trims[1] = 5;
        assert_eq!(c.modified(), Some("Jeux"));
        c.profiles[0].hotkey = Some(Hotkey { mods: 2, vk: 0x70 });
        save(&mut c, "Jeux");
        assert!(c.modified().is_none() && c.profiles[0].hotkey.is_some());
    }

    #[test]
    fn mouse_speed_follows_the_profile() {
        let mut c = Config::default();
        c.profiles[0].dpi = Some(800);
        assert_eq!(c.dpi(), None);
        c.follow_program(Some("Gaming"));
        assert_eq!(c.dpi(), Some(800));
        save(&mut c, "Gaming");
        assert_eq!(c.dpi(), Some(800), "enregistrer par-dessus garde le DPI");
        c.follow_program(None);
        assert_eq!(c.dpi(), None, "rendu à la fin du jeu");
    }

    #[test]
    fn dynamic_lighting_waits_for_the_user() {
        let mut c = Config::default();
        assert!(!c.device(lamparray::ID).enabled && c.device("mouse").enabled);
        c.device_mut(lamparray::ID).brightness = 0.5;
        assert!(!c.device(lamparray::ID).enabled, "changer la luminosité ne l'active pas");
    }

    #[test]
    fn bad_backups_are_refused() {
        let file = std::env::temp_dir().join("lueur-test-import.json");
        for bad in ["", "bonjour", r#"{"a":1}"#, r#"{"profiles":3,"effect":{}}"#] {
            std::fs::write(&file, bad).unwrap();
            assert!(Config::import(&file).is_err(), "{bad}");
        }
        let mut c = Config::default();
        c.follow_program(Some("Full black"));
        c.export(&file).unwrap();
        let back = Config::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(back.auto.before.is_none() && back.profiles == c.profiles && back.lights_on);
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn old_trims_move_into_profiles() {
        let c = Config::parse(r#"{"airflow":{"trims":[0,0,0,10,10]},"cooling":{"enabled":true,"pump":"Quiet","preset":0}}"#).unwrap();
        assert!(c.cooling.trims == [0, 0, 0, 10, 10] && c.profiles.iter().all(|p| p.cooling.trims == c.cooling.trims));
        let back = Config::parse(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }

    #[test]
    fn editing_follows_only_the_active_profile() {
        let mut c = Config::default();
        c.apply(0);
        c.edit_profile(1, |p| p.cooling.preset = 1);
        assert!(c.cooling.preset == 2 && c.matches(&c.profiles[0]), "un autre profil ne change rien");
        c.edit_profile(0, |p| (p.brightness, p.cooling.pump) = (0.8, PumpMode::Balanced));
        assert!(c.brightness == 0.8 && c.cooling.pump == PumpMode::Balanced && c.matches(&c.profiles[0]));
        c.edit_profile(0, |p| p.lights_on = false);
        assert!(!c.lights_on);
        c.edit_profile(9, |p| p.lights_on = true);
    }

    #[test]
    fn profiles_apply_and_match() {
        let mut c: Config = serde_json::from_str("{}").unwrap();
        assert_eq!(c.profiles.len(), 2, "une ancienne config reçoit les deux profils");
        assert!(!c.profiles.iter().any(|p| c.matches(p)));
        c.apply(0);
        assert!(c.lights_on && c.brightness == 0.5 && c.effect.kind == Kind::Rainbow && c.cooling.preset == 2);
        c.apply(1);
        assert!(!c.lights_on && c.effect.kind == Kind::Rainbow && c.cooling.preset == 0);
        assert!(c.matches(&c.profiles[1]) && !c.matches(&c.profiles[0]));
        save(&mut c, "Nuit");
        save(&mut c, "Nuit");
        assert_eq!(c.profiles.len(), 3);
        c.apply(99);
        c.profiles.clear();
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert!(back.profiles.is_empty(), "des profils supprimés ne reviennent pas");
    }

    #[test]
    fn json_round_trip_and_partial_files() {
        let mut c = Config::default();
        c.layout.insert("node/fan1".into(), [1.0, 2.0, 3.0, 4.0]);
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
        let partial: Config = serde_json::from_str(r#"{"brightness":0.5}"#).unwrap();
        assert_eq!(partial.brightness, 0.5);
        assert!(partial.lights_on && partial.cooling.enabled);
    }
}
