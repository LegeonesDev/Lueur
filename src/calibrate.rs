//! Calibrage : relève la vitesse de chaque ventilateur de 100 à 30 %.

use crate::cooling::interpolate_f;
use crate::fan_link::MIN_DUTY;
use crate::t;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const COUNT: usize = 8;
/// Puissances essayées, de la plus forte à la plus faible.
pub const STEPS: [u8; COUNT] = [100, 90, 80, 70, 60, 50, 40, MIN_DUTY];
/// Radiateur, puis SYS_FAN1 à 4.
pub const FANS: usize = 5;
/// En dessous, on considère qu'il ne tourne pas.
const TURNING: u16 = 200;
const TICK: Duration = Duration::from_millis(900);
const SETTLE: (Duration, Duration) = (Duration::from_secs(8), Duration::from_secs(16));
/// Le H115i met plus de trente secondes à monter à fond.
const FIRST: Duration = Duration::from_secs(60);
const KEPT: usize = 4;
/// Le H115i perd parfois une réponse et revient en quelques secondes.
const PATIENCE: Duration = Duration::from_secs(20);

/// Vitesses mesurées, dans l'ordre de `STEPS`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Speeds(pub [u16; COUNT]);

impl Speeds {
    pub fn present(&self) -> bool {
        self.0[0] >= TURNING
    }

    /// Puissance la plus basse où il tourne encore à coup sûr.
    pub fn floor(&self) -> u8 {
        if !self.present() {
            return MIN_DUTY;
        }
        let ok = self.0.iter().take_while(|r| **r >= TURNING).count();
        STEPS[ok - 1]
    }

    /// Vitesse normale à cette puissance.
    pub fn expected(&self, duty: f32) -> f32 {
        let points: Vec<(f32, f32)> = STEPS.iter().zip(self.0).rev().map(|(d, r)| (*d as f32, r as f32)).collect();
        interpolate_f(&points, duty)
    }

    /// Puissance sous laquelle baisser ne ralentit plus rien.
    fn flat_below(&self) -> Option<u8> {
        let (low, slack) = (self.0[COUNT - 1] as f32, self.0[0] as f32 * 0.03);
        let same = self.0.iter().rev().take_while(|r| **r as f32 - low <= slack).count();
        (same >= 2 && self.floor() == MIN_DUTY).then(|| STEPS[COUNT - same])
    }

    pub fn text(&self) -> String {
        if !self.present() {
            return t!("ne tourne pas, ou ne donne pas sa vitesse", "does not spin, or does not report its speed");
        }
        let floor = self.floor();
        let low = self.0[STEPS.iter().position(|d| *d == floor).unwrap_or(COUNT - 1)];
        let range = t!("{low} à {} tr/min", "{low} to {} rpm", self.0[0]);
        match self.flat_below() {
            _ if floor > MIN_DUTY => t!("{range}, cale sous {floor} %", "{range}, stalls below {floor}%"),
            Some(100) => t!("toujours {} tr/min, ne se règle pas", "always {} rpm, cannot be adjusted", self.0[0]),
            Some(d) => t!("{range}, ne ralentit plus sous {d} %", "{range}, no slower below {d}%"),
            None => range,
        }
    }
}

/// Calibrage en cours : tous les ventilateurs descendent ensemble.
#[derive(Clone, Debug)]
pub struct Sweep {
    step: usize,
    since: Instant,
    last: Instant,
    /// Sonde muette depuis cet instant.
    lost: Option<Instant>,
    recent: VecDeque<[u16; FANS]>,
    found: [[u16; COUNT]; FANS],
}

impl Sweep {
    pub fn new(now: Instant) -> Self {
        Self { step: 0, since: now, last: now, lost: None, recent: VecDeque::new(), found: [[0; COUNT]; FANS] }
    }

    pub fn duty(&self) -> u8 {
        STEPS[self.step.min(COUNT - 1)]
    }

    pub fn progress(&self) -> f32 {
        self.step as f32 / COUNT as f32
    }

    fn steady(&self) -> bool {
        self.recent.len() == KEPT
            && (0..FANS).all(|f| {
                let all = self.recent.iter().map(|r| r[f]);
                let (low, high) = (all.clone().min().unwrap_or(0), all.max().unwrap_or(0));
                high - low <= 15 + high / 50
            })
    }

    /// Une sonde ne répond plus : l'étape recommencera. Faux si ça dure trop.
    pub fn wait(&mut self, now: Instant) -> bool {
        self.recent.clear();
        self.since = now;
        now - *self.lost.get_or_insert(now) < PATIENCE
    }

    /// Ajoute une mesure ; rend les vitesses quand tout est relevé.
    pub fn tick(&mut self, now: Instant, rpm: [u16; FANS]) -> Option<[Speeds; FANS]> {
        if now - self.last < TICK {
            return None;
        }
        (self.last, self.lost) = (now, None);
        self.recent.push_back(rpm);
        if self.recent.len() > KEPT {
            self.recent.pop_front();
        }
        let spent = now - self.since;
        if spent < SETTLE.0 || (spent < if self.step == 0 { FIRST } else { SETTLE.1 } && !self.steady()) {
            return None;
        }
        for (f, found) in self.found.iter_mut().enumerate() {
            found[self.step] = (self.recent.iter().map(|r| r[f] as u32).sum::<u32>() / self.recent.len() as u32) as u16;
        }
        self.recent.clear();
        self.since = now;
        self.step += 1;
        (self.step == COUNT).then(|| self.found.map(Speeds))
    }
}

/// Saute une plage bruyante, toujours vers le haut : jamais moins de refroidissement.
pub fn skip(duty: u8, band: Option<(u8, u8)>) -> u8 {
    match band {
        Some((low, high)) if duty > low && duty < high => high.min(100),
        _ => duty,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sweep(fan: impl Fn(u8) -> u16) -> (Speeds, u64) {
        let start = Instant::now();
        let (mut s, mut speed) = (Sweep::new(start), 700.0f32);
        for i in 1.. {
            let want = fan(s.duty()) as f32;
            speed += (want - speed) * 0.5; // un ventilateur met quelques secondes à changer
            if let Some(all) = s.tick(start + Duration::from_secs(i), [speed.round() as u16, 0, 0, 0, 0]) {
                assert!(!all[1].present());
                return (all[0], i);
            }
            assert!(i < 200);
        }
        unreachable!()
    }

    #[test]
    fn a_normal_fan() {
        let (s, seconds) = sweep(|d| d as u16 * 15);
        assert!(seconds < 80, "{seconds}");
        assert!((s.0[0] as i32 - 1500).abs() < 15 && (s.0[7] as i32 - 450).abs() < 15, "{s:?}");
        assert_eq!((s.floor(), s.flat_below()), (30, None));
        assert!((s.expected(75.0) - 1125.0).abs() < 15.0);
        assert!(s.text().contains(" à ") && !s.text().contains(','), "{}", s.text());
    }

    #[test]
    fn a_slow_radiator_reaches_full_speed_first() {
        let start = Instant::now();
        let (mut s, mut speed, mut shown) = (Sweep::new(start), 580.0f32, 580);
        for i in 1.. {
            // 40 tr/min par seconde au plus, lu une fois sur deux
            speed += (s.duty() as f32 * 19.0 - speed).clamp(-40.0, 40.0);
            shown = if i % 2 == 0 { speed as u16 } else { shown };
            if let Some(all) = s.tick(start + Duration::from_secs(i), [shown, 0, 0, 0, 0]) {
                assert!((all[0].0[0] as i32 - 1900).abs() < 30 && all[0].0.windows(2).all(|w| w[0] > w[1]), "{:?}", all[0]);
                assert!(i < 160, "{i}");
                return;
            }
        }
    }

    #[test]
    fn a_short_silence_only_delays() {
        let (start, mut end) = (Instant::now(), None);
        let mut s = Sweep::new(start);
        for i in 1..200 {
            let now = start + Duration::from_secs(i);
            if (12..16).contains(&i) {
                assert!(s.wait(now));
            } else if let Some(all) = s.tick(now, [s.duty() as u16 * 10; FANS]) {
                end = Some((i, all[0].0[1]));
                break;
            }
        }
        assert!(end.is_some_and(|(i, rpm)| i < 90 && rpm == 900), "{end:?}");
        let mut s = Sweep::new(start);
        assert!(s.wait(start) && !s.wait(start + PATIENCE));
    }

    #[test]
    fn odd_fans_are_understood() {
        let (s, _) = sweep(|d| if d < 50 { 0 } else { d as u16 * 10 });
        assert_eq!(s.floor(), 50);
        assert!(s.text().ends_with("cale sous 50 %"), "{}", s.text());
        let (s, _) = sweep(|d| d.max(60) as u16 * 10);
        assert!(s.text().ends_with("ne ralentit plus sous 60 %"), "{}", s.text());
        assert!(sweep(|_| 1200).0.text().contains("ne se règle pas"));
        assert!(!sweep(|_| 0).0.present() && sweep(|_| 0).0.floor() == MIN_DUTY);
    }

    #[test]
    fn noisy_speeds_are_skipped_upwards() {
        let band = Some((41, 49));
        assert_eq!([40, 41, 42, 48, 49, 100].map(|d| skip(d, band)), [40, 41, 49, 49, 49, 100]);
        assert_eq!((skip(45, None), skip(98, Some((95, 104)))), (45, 100));
        assert!((0..100).all(|d| skip(d, band) <= skip(d + 1, band) && skip(d, band) >= d));
    }
}
