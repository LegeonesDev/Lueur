//! Courbes de ventilation et sécurités. La courbe du radiateur est exécutée par le
//! H115i lui-même : il continue de refroidir même si l'app est fermée ou plante.

use serde::{Deserialize, Serialize};

pub const CURVE_POINTS: usize = 7;
/// Au-delà, on force tout au maximum quels que soient les réglages.
pub const EMERGENCY_TEMP: f32 = 55.0;
pub const TRIM_MAX: i8 = 30;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PumpMode {
    Quiet = 0,
    Balanced = 1,
    Extreme = 2,
}

/// Paires (température du liquide en °C, puissance en %).
pub type Curve = [(u8, u8); CURVE_POINTS];

pub const PRESETS: [(&str, Curve); 3] = [
    ("Silencieux", [(20, 25), (32, 28), (36, 36), (40, 50), (45, 72), (50, 100), (60, 100)]),
    ("Équilibré", [(20, 28), (31, 32), (35, 43), (39, 60), (43, 80), (48, 100), (60, 100)]),
    ("Performance", [(20, 45), (26, 55), (31, 68), (36, 84), (40, 100), (50, 100), (60, 100)]),
];
/// Rang du réglage « Perso », après les préréglages.
pub const CUSTOM: usize = PRESETS.len();

pub fn preset_name(i: usize) -> &'static str {
    PRESETS.get(i).map_or("Perso", |p| p.0)
}

/// Ventilateurs du boîtier, selon la carte graphique puis le processeur.
type Small = [(u8, u8); 5];
const GPU_CURVES: [Small; 3] = [
    [(30, 30), (55, 32), (65, 45), (75, 70), (84, 100)],
    [(30, 35), (50, 42), (62, 60), (72, 80), (82, 100)],
    [(30, 55), (45, 65), (60, 80), (70, 100), (80, 100)],
];
const CPU_CURVES: [Small; 3] = [
    [(45, 30), (68, 32), (78, 48), (87, 78), (93, 100)],
    [(45, 35), (62, 42), (72, 58), (82, 82), (89, 100)],
    [(40, 55), (55, 68), (68, 85), (77, 100), (90, 100)],
];

/// Températures des points que l'on déplace dans les courbes « Perso ».
pub const EDIT_POINTS: usize = 6;
pub const RADIATOR_TEMPS: [u8; EDIT_POINTS] = [20, 28, 34, 39, 44, 50];
pub const CASE_TEMPS: [u8; EDIT_POINTS] = [30, 45, 55, 65, 75, 85];
/// Un processeur chauffe normalement plus qu'une carte graphique.
const CPU_OFFSET: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    Radiator,
    Case,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct CoolingConfig {
    pub enabled: bool,
    pub pump: PumpMode,
    /// Rang dans `PRESETS`, ou `CUSTOM`.
    pub preset: usize,
    /// Écart en points de % : radiateur, puis SYS_FAN1 à 4.
    pub trims: [i8; 5],
    /// Courbes « Perso » : puissance à chaque température de `*_TEMPS`.
    pub radiator: [u8; EDIT_POINTS],
    pub case: [u8; EDIT_POINTS],
}

impl Default for CoolingConfig {
    fn default() -> Self {
        Self { enabled: true, pump: PumpMode::Balanced, preset: 1, trims: [0; 5], radiator: [28, 31, 40, 60, 84, 100], case: [35, 40, 50, 66, 86, 100] }
    }
}

/// Les courbes « Perso » ne comptent que si elles servent.
impl PartialEq for CoolingConfig {
    fn eq(&self, o: &Self) -> bool {
        let same = (self.enabled, self.pump, self.preset.min(CUSTOM), self.trims) == (o.enabled, o.pump, o.preset.min(CUSTOM), o.trims);
        same && (self.preset < CUSTOM || (self.radiator, self.case) == (o.radiator, o.case))
    }
}

impl CoolingConfig {
    fn radiator_base(&self) -> Curve {
        if let Some(p) = PRESETS.get(self.preset) {
            return p.1;
        }
        let mut c = [(60, 100); CURVE_POINTS];
        for (i, (t, d)) in RADIATOR_TEMPS.into_iter().zip(self.radiator).enumerate() {
            c[i] = (t, d);
        }
        c[EDIT_POINTS - 1].1 = c[EDIT_POINTS - 1].1.max(floor(Which::Radiator, EDIT_POINTS - 1));
        sanitize(c)
    }

    fn case_base(&self) -> Vec<(u8, u8)> {
        match GPU_CURVES.get(self.preset) {
            Some(c) => c.to_vec(),
            None => CASE_TEMPS.into_iter().zip(self.case).chain([(95, 100)]).collect(),
        }
    }

    /// Courbe envoyée au H115i, écart compris.
    pub fn curve(&self) -> Curve {
        sanitize(self.radiator_base().map(|(t, d)| (t, trimmed(d, self.trims[0]))))
    }

    /// Courbe à dessiner, sans les écarts.
    pub fn shown(&self, which: Which) -> Vec<(u8, u8)> {
        match which {
            Which::Radiator => self.radiator_base().to_vec(),
            Which::Case => self.case_base(),
        }
    }

    /// Points à déplacer, sans les écarts.
    pub fn points(&self, which: Which) -> [(u8, u8); EDIT_POINTS] {
        let (temps, base) = match which {
            Which::Radiator => (RADIATOR_TEMPS, self.radiator_base().to_vec()),
            Which::Case => (CASE_TEMPS, self.case_base()),
        };
        temps.map(|t| (t, interpolate(&base, t as f32).round() as u8))
    }

    /// Déplace un point. Partir d'un préréglage le recopie d'abord dans « Perso ».
    pub fn move_point(&mut self, which: Which, i: usize, duty: u8) {
        if i >= EDIT_POINTS {
            return;
        }
        if self.preset < CUSTOM {
            (self.radiator, self.case) = (self.points(Which::Radiator).map(|p| p.1), self.points(Which::Case).map(|p| p.1));
            self.preset = CUSTOM;
        }
        let duty = duty.clamp(floor(which, i), 100);
        let c = if which == Which::Radiator { &mut self.radiator } else { &mut self.case };
        c[i] = duty;
        // une courbe ne redescend jamais : les voisins suivent
        c[..i].iter_mut().for_each(|d| *d = (*d).min(duty));
        c[i + 1..].iter_mut().for_each(|d| *d = (*d).max(duty));
    }

    /// Puissance de base des ventilateurs du boîtier : le composant le plus exigeant décide.
    pub fn case_duty(&self, gpu: f32, liquid: f32, cpu: Option<f32>) -> u8 {
        let heat = match CPU_CURVES.get(self.preset) {
            Some(c) => interpolate(&self.case_base(), gpu).max(cpu.map_or(0.0, |t| interpolate(c, t))),
            None => interpolate(&self.case_base(), cpu.map_or(gpu, |t| gpu.max(t - CPU_OFFSET))),
        };
        // une courbe « Perso » garde au moins la sécurité du mode silencieux
        let by_liquid = PRESETS.get(self.preset).unwrap_or(&PRESETS[0]).1;
        heat.max(interpolate(&by_liquid, liquid)).round() as u8
    }
}

/// Puissance la plus basse permise pour un point.
fn floor(which: Which, i: usize) -> u8 {
    match (which, i) {
        (Which::Radiator, 5) => 70,
        (Which::Radiator, _) => 20,
        (Which::Case, _) => 30,
    }
}

pub fn interpolate(curve: &[(u8, u8)], t: f32) -> f32 {
    let (first, last) = (curve[0], curve[curve.len() - 1]);
    match curve.windows(2).find(|w| t >= w[0].0 as f32 && t < w[1].0 as f32) {
        Some(w) => w[0].1 as f32 + (t - w[0].0 as f32) / (w[1].0 - w[0].0) as f32 * (w[1].1 as f32 - w[0].1 as f32),
        None if t < first.0 as f32 => first.1 as f32,
        None => last.1 as f32,
    }
}

/// Ajoute l'écart choisi. Une baisse s'efface entre 70 et 100 % : quand il faut
/// refroidir à fond, elle ne compte plus.
pub fn trimmed(base: u8, trim: i8) -> u8 {
    let (b, t) = (base as f32, trim.clamp(-TRIM_MAX, TRIM_MAX) as f32);
    let t = if t < 0.0 { t * ((100.0 - b) / 30.0).clamp(0.0, 1.0) } else { t };
    (b + t).round().clamp(0.0, 100.0) as u8
}

/// Garantit une courbe croissante, jamais sous 20 %, à fond avant 60 °C.
pub fn sanitize(mut c: Curve) -> Curve {
    let (mut t, mut d) = (0, 20);
    for p in c.iter_mut() {
        p.0 = p.0.clamp(t, 60);
        p.1 = p.1.clamp(d, 100);
        (t, d) = *p;
    }
    c[CURVE_POINTS - 1] = (60, 100);
    c
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CoolingStatus {
    pub liquid: f32,
    pub fans: [(u16, u8); 2],
    pub pump: (u16, u8),
    pub emergency: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(preset: usize) -> CoolingConfig {
        CoolingConfig { preset, ..Default::default() }
    }

    #[test]
    fn presets_are_already_safe() {
        for (name, c) in PRESETS {
            assert_eq!(sanitize(c), c, "{name}");
            assert!(c.iter().any(|p| p.0 as f32 <= EMERGENCY_TEMP && p.1 == 100), "{name}");
        }
    }

    #[test]
    fn case_fans_follow_the_hottest() {
        assert_eq!(with(0).case_duty(40.0, 25.0, None), 31);
        assert_eq!(with(0).case_duty(90.0, 25.0, None), 100);
        assert_eq!(with(0).case_duty(40.0, 58.0, None), 100);
        assert_eq!(with(0).case_duty(40.0, 25.0, Some(95.0)), 100);
        assert_eq!(with(CUSTOM).case_duty(40.0, 58.0, None), 100, "la sécurité du liquide reste");
        for p in 0..=CUSTOM {
            for run in [|c: &CoolingConfig, t: f32| c.case_duty(t, 25.0, None), |c: &CoolingConfig, t: f32| c.case_duty(30.0, 25.0, Some(t))] {
                let all: Vec<u8> = (20..110).map(|t| run(&with(p), t as f32)).collect();
                assert!(all.windows(2).all(|w| w[0] <= w[1]) && all[0] >= 30 && all[89] == 100, "{p}");
            }
        }
    }

    #[test]
    fn dragging_makes_a_safe_custom_curve() {
        let mut c = with(0);
        c.move_point(Which::Radiator, 2, 80);
        assert_eq!((c.preset, c.radiator[2]), (CUSTOM, 80));
        assert!(c.radiator[3..].iter().all(|d| *d >= 80) && c.radiator[0] == 25);
        c.move_point(Which::Radiator, 5, 0);
        assert_eq!(c.radiator[5], 70, "jamais sous 70 % à 50 °C");
        c.move_point(Which::Case, 0, 0);
        assert_eq!(c.case[0], 30);
        c.move_point(Which::Case, 99, 50);
        let same = CoolingConfig { preset: 1, ..c.clone() };
        assert!(same == with(1) && c != with(CUSTOM), "une courbe Perso inutilisée ne compte pas");
        assert!(c.curve().windows(2).all(|w| w[0].1 <= w[1].1));
        // un fichier modifié à la main ne rend pas la courbe dangereuse
        let bad = CoolingConfig { preset: 9, radiator: [90, 0, 0, 0, 0, 0], case: [0; 6], ..Default::default() };
        assert!(bad.curve().windows(2).all(|w| w[0].1 <= w[1].1) && bad.curve()[5].1 >= 70);
    }

    #[test]
    fn trims_never_block_full_cooling() {
        assert_eq!((trimmed(50, 10), trimmed(50, -10), trimmed(95, 30)), (60, 40, 100));
        for t in [-128, -30, -7, 0, 12, 127] {
            assert_eq!(trimmed(100, t), 100);
            assert!((0..100).all(|b| trimmed(b, t) <= trimmed(b + 1, t)), "{t}");
            let c = CoolingConfig { trims: [t; 5], ..Default::default() }.curve();
            assert_eq!(sanitize(c), c);
        }
    }

    #[test]
    fn hostile_curve_is_repaired() {
        let c = sanitize([(90, 0), (10, 0), (0, 0), (0, 200), (3, 5), (0, 0), (0, 0)]);
        assert!(c.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1));
        assert!(c.iter().all(|p| p.1 >= 20 && p.1 <= 100));
        assert_eq!(c[6], (60, 100));
    }
}
