//! Effets : une fonction pure (position, temps) -> couleur, évaluée par LED.

use crate::lang::pick;
use crate::types::Rgb;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Solid,
    Breathing,
    Cycle,
    Rainbow,
    Wave,
    Comet,
    Aurora,
    Fire,
    Sparkle,
    Temperature,
}

pub struct Meta {
    pub kind: Kind,
    /// En français, puis en anglais.
    names: [&'static str; 2],
    pub colors: u8,
    pub speed: bool,
    pub shape: bool,
}

impl Meta {
    pub fn name(&self) -> &'static str {
        pick(self.names[0], self.names[1])
    }
}

const fn meta(kind: Kind, names: [&'static str; 2], colors: u8, speed: bool, shape: bool) -> Meta {
    Meta { kind, names, colors, speed, shape }
}

pub const ALL: [Meta; 10] = [
    meta(Kind::Solid, ["Couleur fixe", "Solid colour"], 1, false, false),
    meta(Kind::Breathing, ["Respiration", "Breathing"], 1, true, false),
    meta(Kind::Cycle, ["Cycle", "Cycle"], 0, true, false),
    meta(Kind::Rainbow, ["Arc-en-ciel", "Rainbow"], 0, true, true),
    meta(Kind::Wave, ["Vague", "Wave"], 2, true, true),
    meta(Kind::Comet, ["Comète", "Comet"], 2, true, true),
    meta(Kind::Aurora, ["Aurore", "Aurora"], 2, true, true),
    meta(Kind::Fire, ["Feu", "Fire"], 0, true, false),
    meta(Kind::Sparkle, ["Étincelles", "Sparkles"], 2, true, false),
    meta(Kind::Temperature, ["Température", "Temperature"], 0, false, false),
];

pub fn info(kind: Kind) -> &'static Meta {
    ALL.iter().find(|m| m.kind == kind).unwrap_or(&ALL[0])
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectConfig {
    pub kind: Kind,
    /// 0 à 1
    pub speed: f32,
    /// 0 à 1, petit = motif serré
    pub scale: f32,
    /// degrés
    pub angle: f32,
    pub color1: Rgb,
    pub color2: Rgb,
}

impl Default for EffectConfig {
    fn default() -> Self {
        Self { kind: Kind::Aurora, speed: 0.4, scale: 0.5, angle: 20.0, color1: Rgb::new(255, 60, 20), color2: Rgb::new(40, 40, 255) }
    }
}

impl EffectConfig {
    /// Secondes d'animation par seconde réelle.
    pub fn rate(&self) -> f64 {
        0.1 * 30f64.powf(self.speed.clamp(0.0, 1.0) as f64)
    }
}

/// Point du plan, en unités où la largeur vaut 1. `seed` distingue les LED.
#[derive(Clone, Copy)]
pub struct Point {
    pub u: f32,
    pub v: f32,
    pub seed: u32,
}

#[derive(Clone, Copy, Default)]
pub struct Clock {
    pub phase: f64,
    /// 0 = froid, 1 = chaud
    pub heat: f32,
}

fn hash(mut n: u32) -> f32 {
    n = (n ^ (n >> 16)).wrapping_mul(0x45D9_F3B5);
    n = (n ^ (n >> 16)).wrapping_mul(0x45D9_F3B5);
    ((n ^ (n >> 16)) & 0xFF_FFFF) as f32 / 16_777_216.0
}

/// Bruit lisse 2D + temps, entre 0 et 1.
fn noise(x: f32, y: f32, t: f64) -> f32 {
    let (xi, yi, ti) = (x.floor(), y.floor(), t.floor());
    let smooth = |f: f32| f * f * (3.0 - 2.0 * f);
    let (fx, fy, ft) = (smooth(x - xi), smooth(y - yi), smooth((t - ti) as f32));
    let at = |dx: i32, dy: i32, dt: i64| {
        let (a, b, c) = (xi as i32 + dx, yi as i32 + dy, ti as i64 + dt);
        hash((a as u32).wrapping_mul(73_856_093) ^ (b as u32).wrapping_mul(19_349_663) ^ (c as u32).wrapping_mul(83_492_791))
    };
    let lerp = |a: f32, b: f32, k: f32| a + (b - a) * k;
    let plane = |dt| lerp(lerp(at(0, 0, dt), at(1, 0, dt), fx), lerp(at(0, 1, dt), at(1, 1, dt), fx), fy);
    lerp(plane(0), plane(1), ft)
}

pub fn sample(cfg: &EffectConfig, p: Point, clock: Clock) -> Rgb {
    let t = clock.phase;
    let (s, c) = cfg.angle.to_radians().sin_cos();
    // coordonnée le long de la direction choisie
    let along = p.u * c + p.v * s;
    let wavelength = 0.25 + cfg.scale.clamp(0.0, 1.0) * 1.5;
    let cycle = |k: f64| (t * k).rem_euclid(1.0) as f32;
    match cfg.kind {
        Kind::Solid => cfg.color1,
        Kind::Breathing => {
            let x = 0.5 - 0.5 * (cycle(0.25) * std::f32::consts::TAU).cos();
            cfg.color1.scale(0.04 + 0.96 * x * x)
        }
        Kind::Cycle => Rgb::from_hsv(cycle(0.08), 1.0, 1.0),
        Kind::Rainbow => Rgb::from_hsv(along / wavelength - cycle(0.25), 1.0, 1.0),
        Kind::Wave => {
            let x = 0.5 + 0.5 * ((along / wavelength - cycle(0.3)) * std::f32::consts::TAU).sin();
            cfg.color1.mix(cfg.color2, x)
        }
        Kind::Comet => {
            // la traîne s'étire derrière la tête
            let behind = (cycle(0.3) - along / (wavelength * 1.2)).rem_euclid(1.0);
            cfg.color2.scale(0.25).mix(cfg.color1, (1.0 - behind * 2.2).max(0.0).powi(2))
        }
        Kind::Aurora => {
            let k = 1.2 / wavelength;
            let n = noise(p.u * 3.0 * k + 7.0, p.v * 3.0 * k, t * 0.5);
            let m = noise(p.u * 5.0 * k, p.v * 4.0 * k + 31.0, t * 0.35 + 50.0);
            cfg.color1.mix(cfg.color2, (n - 0.2) * 1.7).scale(0.25 + m * 1.1)
        }
        Kind::Fire => {
            let n = noise(p.u * 14.0, p.v * 9.0 + (t * 2.0).rem_euclid(4096.0) as f32, t * 1.5);
            let heat = (n * 1.25 - 0.1).clamp(0.0, 1.0);
            Rgb::from_f(0.25 + heat * 1.1, heat * heat * 0.55, heat.powi(5) * 0.12)
        }
        Kind::Sparkle => {
            let local = t * 0.5 + hash(p.seed) as f64 * 17.0;
            let turn = hash(p.seed ^ (local.floor() as i64 as u32).wrapping_mul(2_654_435_761));
            let f = (local.fract() as f32 * std::f32::consts::PI).sin();
            cfg.color2.scale(0.3).mix(cfg.color1, if turn > 0.6 { f * f * f } else { 0.0 })
        }
        Kind::Temperature => {
            // bleu (froid) -> vert -> rouge (chaud)
            Rgb::from_hsv(0.6 * (1.0 - clock.heat.clamp(0.0, 1.0)), 1.0, 1.0)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(kind: Kind, u: f32, phase: f64) -> Rgb {
        let cfg = EffectConfig { kind, ..Default::default() };
        sample(&cfg, Point { u, v: 0.2, seed: 42 }, Clock { phase, heat: 0.5 })
    }

    #[test]
    fn animations_stay_smooth_even_after_months() {
        // aucune image ne doit sauter, y compris après une très longue exécution
        for m in ALL.iter().filter(|m| m.kind != Kind::Comet) {
            for start in [0.0, 5.0e6] {
                let mut prev = at(m.kind, 0.3, start);
                for i in 1..2000 {
                    let c = at(m.kind, 0.3, start + i as f64 * 0.005);
                    let d = [(c.r, prev.r), (c.g, prev.g), (c.b, prev.b)].iter().map(|(a, b)| (*a as i32 - *b as i32).abs()).max().unwrap();
                    assert!(d <= 40, "{} saute de {d} à {i}", m.name());
                    prev = c;
                }
            }
        }
    }

    #[test]
    fn solid_is_exact_and_temperature_ends() {
        assert_eq!(at(Kind::Solid, 0.9, 123.0), EffectConfig::default().color1);
        let cfg = EffectConfig { kind: Kind::Temperature, ..Default::default() };
        let hot = sample(&cfg, Point { u: 0.0, v: 0.0, seed: 0 }, Clock { phase: 0.0, heat: 3.0 });
        assert_eq!(hot, Rgb::new(255, 0, 0));
    }

    #[test]
    fn speed_range() {
        let r = |s| EffectConfig { speed: s, ..Default::default() }.rate();
        assert!((r(0.0) - 0.1).abs() < 1e-6 && (r(1.0) - 3.0).abs() < 1e-4);
    }
}
