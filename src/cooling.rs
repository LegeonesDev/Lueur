//! Courbes de ventilation et sécurités. La courbe est exécutée par le H115i
//! lui-même : il continue de refroidir même si l'app est fermée ou plante.

use serde::{Deserialize, Serialize};

pub const CURVE_POINTS: usize = 7;
/// Au-delà, on force tout au maximum quels que soient les réglages.
pub const EMERGENCY_TEMP: f32 = 55.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PumpMode {
    Quiet = 0,
    Balanced = 1,
    Extreme = 2,
}

/// Paires (température du liquide en °C, puissance en %).
pub type Curve = [(u8, u8); CURVE_POINTS];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoolingConfig {
    pub enabled: bool,
    pub pump: PumpMode,
    pub preset: usize,
    /// Écart des ventilateurs du radiateur, recopié de `Airflow::trims` avant l'envoi.
    #[serde(skip)]
    pub trim: i8,
}

impl Default for CoolingConfig {
    fn default() -> Self {
        Self { enabled: true, pump: PumpMode::Balanced, preset: 1, trim: 0 }
    }
}

pub const PRESETS: [(&str, Curve); 3] = [
    ("Silencieux", [(20, 25), (32, 28), (36, 36), (40, 50), (45, 72), (50, 100), (60, 100)]),
    ("Équilibré", [(20, 28), (31, 32), (35, 43), (39, 60), (43, 80), (48, 100), (60, 100)]),
    ("Performance", [(20, 45), (26, 55), (31, 68), (36, 84), (40, 100), (50, 100), (60, 100)]),
];

/// Ventilateurs du boîtier, selon la température de la carte graphique.
const GPU_CURVES: [[(u8, u8); 5]; 3] = [
    [(30, 30), (55, 32), (65, 45), (75, 70), (84, 100)],
    [(30, 35), (50, 42), (62, 60), (72, 80), (82, 100)],
    [(30, 55), (45, 65), (60, 80), (70, 100), (80, 100)],
];

fn interpolate(curve: &[(u8, u8)], t: f32) -> f32 {
    let (first, last) = (curve[0], curve[curve.len() - 1]);
    let part = curve.windows(2).find(|w| t >= w[0].0 as f32 && t < w[1].0 as f32);
    match part {
        Some(w) => w[0].1 as f32 + (t - w[0].0 as f32) / (w[1].0 - w[0].0) as f32 * (w[1].1 as f32 - w[0].1 as f32),
        None if t < first.0 as f32 => first.1 as f32,
        None => last.1 as f32,
    }
}

/// Puissance des ventilateurs du boîtier : le plus exigeant de la carte graphique et du liquide.
pub fn case_duty(preset: usize, gpu: f32, liquid: f32) -> u8 {
    let i = preset.min(PRESETS.len() - 1);
    interpolate(&GPU_CURVES[i], gpu).max(interpolate(&PRESETS[i].1, liquid)).round() as u8
}

pub const TRIM_MAX: i8 = 30;

/// Ajoute l'écart choisi. Une baisse s'efface entre 70 et 100 % : quand il faut
/// refroidir à fond, elle ne compte plus.
pub fn trimmed(base: u8, trim: i8) -> u8 {
    let (b, t) = (base as f32, trim.clamp(-TRIM_MAX, TRIM_MAX) as f32);
    let t = if t < 0.0 { t * ((100.0 - b) / 30.0).clamp(0.0, 1.0) } else { t };
    (b + t).round().clamp(0.0, 100.0) as u8
}

impl CoolingConfig {
    pub fn curve(&self) -> Curve {
        sanitize(PRESETS[self.preset.min(PRESETS.len() - 1)].1.map(|(t, d)| (t, trimmed(d, self.trim))))
    }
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

    #[test]
    fn presets_are_already_safe() {
        for (name, c) in PRESETS {
            assert_eq!(sanitize(c), c, "{name}");
            assert!(c.iter().any(|p| p.0 as f32 <= EMERGENCY_TEMP && p.1 == 100), "{name}");
        }
    }

    #[test]
    fn case_fans_follow_the_hottest() {
        assert_eq!(case_duty(0, 40.0, 25.0), 31);
        assert_eq!(case_duty(0, 90.0, 25.0), 100);
        assert_eq!(case_duty(0, 40.0, 58.0), 100);
        assert_eq!(case_duty(9, 72.0, 25.0), 100, "préréglage inconnu : le plus fort");
        for p in 0..3 {
            let all: Vec<u8> = (20..100).map(|t| case_duty(p, t as f32, 25.0)).collect();
            assert!(all.windows(2).all(|w| w[0] <= w[1]) && all[0] >= 30);
        }
    }

    #[test]
    fn trims_never_block_full_cooling() {
        assert_eq!((trimmed(50, 10), trimmed(50, -10), trimmed(95, 30)), (60, 40, 100));
        for t in [-128, -30, -7, 0, 12, 127] {
            assert_eq!(trimmed(100, t), 100);
            assert!((0..100).all(|b| trimmed(b, t) <= trimmed(b + 1, t)), "{t}");
            let c = CoolingConfig { trim: t, ..Default::default() }.curve();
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
