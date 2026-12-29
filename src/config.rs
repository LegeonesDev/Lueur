use crate::airflow::Airflow;
use crate::cooling::{CoolingConfig, PumpMode, PRESETS};
use crate::devices::Driver;
use crate::effects::{self, EffectConfig, Kind};
use anyhow::Result;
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
}

impl Profile {
    fn defaults() -> Vec<Self> {
        let effect = EffectConfig { kind: Kind::Rainbow, ..Default::default() };
        let cooling = |pump, preset| CoolingConfig { enabled: true, pump, preset, trim: 0 };
        vec![
            Self { name: "Gaming".into(), lights_on: true, brightness: 0.5, effect: effect.clone(), cooling: cooling(PumpMode::Extreme, 2) },
            Self { name: "Full black".into(), lights_on: false, brightness: 0.5, effect, cooling: cooling(PumpMode::Quiet, 0) },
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
        format!("{light}  ·  Ventilateurs : {}  ·  Pompe : {pump}", PRESETS[self.cooling.preset.min(PRESETS.len() - 1)].0)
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
            cooling: CoolingConfig::default(),
        }
    }
}

impl Config {
    pub fn device(&self, id: &str) -> DeviceConfig {
        self.devices.get(id).cloned().unwrap_or_default()
    }

    /// Refroidissement du H115i, écart compris.
    pub fn radiator(&self) -> CoolingConfig {
        CoolingConfig { trim: self.airflow.trims[0], ..self.cooling.clone() }
    }

    pub fn gain(&self, driver: &Driver) -> [f32; 3] {
        self.devices.get(driver.id).and_then(|d| d.gain).unwrap_or(driver.gain)
    }

    /// Un profil éteint ne touche pas à l'effet : on le retrouve en rallumant.
    pub fn apply(&mut self, index: usize) {
        let Some(p) = self.profiles.get(index).cloned() else { return };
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
        Profile { name: name.into(), lights_on: self.lights_on, brightness: self.brightness, effect: self.effect.clone(), cooling: self.cooling.clone() }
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
            Some(old) => *old = p,
            None => self.profiles.push(p),
        }
    }

    fn path() -> PathBuf {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
        base.join("Lueur").join("config.json")
    }

    /// Un fichier illisible est mis de côté, jamais écrasé.
    pub fn load() -> Self {
        let path = Self::path();
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_else(|_| {
            let _ = std::fs::rename(&path, path.with_extension("invalide.json"));
            Self::default()
        })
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
