use crate::airflow::Airflow;
use crate::auto::{AutoConfig, Before};
use crate::cooling::{self, CoolingConfig, PumpMode};
use crate::devices::Driver;
use crate::effects::{self, EffectConfig, Kind};
use crate::hotkeys::Hotkey;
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
    pub cooling: CoolingConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<Hotkey>,
}

impl Profile {
    fn defaults() -> Vec<Self> {
        let effect = EffectConfig { kind: Kind::Rainbow, ..Default::default() };
        let cooling = |pump, preset| CoolingConfig { pump, preset, ..Default::default() };
        vec![
            Self { name: "Gaming".into(), lights_on: true, brightness: 0.5, effect: effect.clone(), cooling: cooling(PumpMode::Extreme, 2), hotkey: None },
            Self { name: "Full black".into(), lights_on: false, brightness: 0.5, effect, cooling: cooling(PumpMode::Quiet, 0), hotkey: None },
        ]
    }

    pub fn summary(&self) -> String {
        let light = if self.lights_on {
            format!("{}, {:.0} %", effects::info(self.effect.kind).name, self.brightness * 100.0)
        } else {
            "Lumières éteintes".into()
        };
        if !self.cooling.enabled {
            return light;
        }
        let pump = match self.cooling.pump {
            PumpMode::Quiet => "silencieuse",
            PumpMode::Balanced => "équilibrée",
            PumpMode::Extreme => "maximale",
        };
        format!("{light}  ·  Ventilateurs : {}  ·  Pompe : {pump}", cooling::preset_name(self.cooling.preset))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub lights_on: bool,
    pub brightness: f32,
    pub effect: EffectConfig,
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
    /// Raccourci qui allume ou éteint les lumières.
    pub lights_hotkey: Option<Hotkey>,
    /// Chercher les mises à jour chaque jour.
    pub updates: bool,
    /// Piloter les autres appareils avec OpenRGB.
    pub openrgb: bool,
    /// Signaler leurs modèles, et ceux qui le sont déjà.
    pub share: bool,
    pub shared: BTreeSet<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            lights_on: true,
            brightness: 1.0,
            effect: EffectConfig::default(),
            devices: BTreeMap::new(),
            layout: BTreeMap::new(),
            names: BTreeMap::new(),
            hidden: BTreeSet::new(),
            airflow: Airflow::default(),
            profiles: Profile::defaults(),
            last: String::new(),
            auto: AutoConfig::default(),
            lights_hotkey: None,
            updates: true,
            openrgb: false,
            share: false,
            shared: BTreeSet::new(),
            cooling: CoolingConfig::default(),
        }
    }
}

impl Config {
    pub fn device(&self, id: &str) -> DeviceConfig {
        self.devices.get(id).cloned().unwrap_or_default()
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
            (self.brightness, self.effect) = (p.brightness, p.effect);
        }
    }

    pub fn matches(&self, p: &Profile) -> bool {
        let same_light = !p.lights_on || (self.effect == p.effect && (self.brightness - p.brightness).abs() < 0.005);
        self.lights_on == p.lights_on && self.cooling == p.cooling && same_light
    }

    /// Les réglages en cours, sous forme de profil.
    pub fn current(&self, name: &str) -> Profile {
        Profile { name: name.into(), lights_on: self.lights_on, brightness: self.brightness, effect: self.effect.clone(), cooling: self.cooling.clone(), hotkey: None }
    }

    /// Le dernier profil activé, si les réglages en cours s'en sont écartés.
    /// Allumer ou éteindre les lumières ne compte pas.
    pub fn modified(&self) -> Option<&str> {
        let p = self.profiles.iter().find(|p| p.name == self.last)?;
        let same = self.matches(&Profile { lights_on: self.lights_on, ..p.clone() });
        (!same).then_some(p.name.as_str())
    }

    pub fn rename_profile(&mut self, index: usize, name: &str) {
        let Some(p) = self.profiles.get_mut(index) else { return };
        let old = std::mem::replace(&mut p.name, name.into());
        if self.profiles.iter().any(|p| p.name == old) {
            return; // un homonyme garde ses liens
        }
        for linked in [&mut self.last, &mut self.auto.profile] {
            if *linked == old {
                *linked = name.into();
            }
        }
    }

    pub fn begin_game(&mut self) {
        let Some(i) = self.profiles.iter().position(|p| p.name == self.auto.profile) else { return };
        if self.auto.before.is_none() {
            self.auto.before = Some(Before { settings: self.current(""), last: self.last.clone() });
        }
        self.apply(i);
    }

    /// Revient aux réglages d'avant le jeu, sauf si un autre profil a été choisi entre-temps.
    pub fn end_game(&mut self) {
        let Some(b) = self.auto.before.take() else { return };
        if self.last == self.auto.profile {
            let p = b.settings;
            (self.lights_on, self.brightness, self.effect, self.cooling, self.last) = (p.lights_on, p.brightness, p.effect, p.cooling, b.last);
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

    /// Enregistre les réglages actuels ; un nom déjà pris est remplacé.
    pub fn save_profile(&mut self, name: &str) {
        let p = self.current(name);
        match self.profiles.iter_mut().find(|x| x.name == name) {
            Some(old) => *old = Profile { hotkey: old.hotkey, ..p },
            None => self.profiles.push(p),
        }
        self.last = name.into();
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
        if c.last.is_empty() {
            c.last = c.profiles.iter().find(|p| c.matches(p)).map_or(String::new(), |p| p.name.clone());
        }
        Ok(c)
    }

    /// Copie des réglages, à garder ou à passer à un autre PC.
    pub fn export(&self, to: &std::path::Path) -> Result<()> {
        let mut c = self.clone();
        c.auto.before = None;
        // propres à ce PC
        (c.share, c.shared) = (false, BTreeSet::new());
        Ok(std::fs::write(to, serde_json::to_string_pretty(&c)?)?)
    }

    /// Lit une copie ; les réglages remplacés restent dans « config.avant-import.json ».
    pub fn import(from: &std::path::Path) -> Result<Self> {
        let text = std::fs::read_to_string(from).context("fichier illisible")?;
        let raw: serde_json::Value = serde_json::from_str(&text).context("ce n'est pas une sauvegarde de Lueur")?;
        ensure!(raw.get("profiles").is_some() && raw.get("effect").is_some(), "ce n'est pas une sauvegarde de Lueur");
        let mut c = Self::parse(&text).context("sauvegarde abîmée")?;
        c.auto.before = None;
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

    #[test]
    fn games_borrow_a_profile() {
        let mut c = Config::default();
        c.apply(1);
        let calm = c.clone();
        c.begin_game();
        assert!(c.matches(&c.profiles[0]) && c.last == "Gaming");
        c.begin_game();
        c.end_game();
        assert_eq!(c, calm, "tout revient comme avant");
        c.end_game();
        assert_eq!(c, calm);
        c.begin_game();
        c.lights_on = false;
        c.end_game();
        assert_eq!(c, calm, "éteindre pendant le jeu n'empêche pas le retour");
        c.apply(0);
        c.save_profile("Autre");
        c.apply(1);
        c.begin_game();
        c.apply(2);
        c.end_game();
        assert!(c.last == "Autre" && c.auto.before.is_none(), "un profil choisi pendant le jeu reste");
        c.auto.profile = "Disparu".into();
        c.begin_game();
        assert!(c.auto.before.is_none());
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
        c.save_profile("Jeux");
        assert!(c.modified().is_none() && c.profiles[0].hotkey.is_some());
    }

    #[test]
    fn bad_backups_are_refused() {
        let file = std::env::temp_dir().join("lueur-test-import.json");
        for bad in ["", "bonjour", r#"{"a":1}"#, r#"{"profiles":3,"effect":{}}"#] {
            std::fs::write(&file, bad).unwrap();
            assert!(Config::import(&file).is_err(), "{bad}");
        }
        let mut c = Config::default();
        c.begin_game();
        c.export(&file).unwrap();
        let back = Config::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(back.auto.before.is_none() && back.profiles == c.profiles);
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
        c.save_profile("Nuit");
        c.save_profile("Nuit");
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
