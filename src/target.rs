//! Mode « Cible » : cherche la vitesse la plus basse qui garde le liquide et la carte
//! graphique à la température choisie. Les ventilateurs du radiateur suivent le
//! liquide, ceux du boîtier suivent la carte graphique.

use crate::cooling::{loudest, CoolingConfig, Which};

/// Réglage d'une boucle, trouvé par simulation (voir les tests).
struct Tuning {
    /// % de puissance par °C de variation, puis par °C d'écart et par seconde.
    react: f32,
    settle: f32,
    /// Lissage de la mesure, en secondes : les pics brefs ne comptent pas.
    smooth: f32,
    min: f32,
}

const LIQUID: Tuning = Tuning { react: 8.0, settle: 0.04, smooth: 6.0, min: 25.0 };
const CARD: Tuning = Tuning { react: 1.5, settle: 0.03, smooth: 20.0, min: 30.0 };
/// Si près de la cible, on ne touche à rien.
const CLOSE: f32 = 0.3;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Loop {
    pub duty: f32,
    pub temp: f32,
    /// Au plus bas, ou au plus haut permis sans atteindre la cible.
    pub idle: bool,
    pub stuck: bool,
}

fn step(state: &mut Option<Loop>, tune: &Tuning, t: f32, goal: f32, cap: f32, start: f32, dt: f32) {
    let dt = dt.clamp(0.0, 5.0);
    let old = state.unwrap_or(Loop { duty: start, temp: t, ..Default::default() });
    let temp = old.temp + (t - old.temp) * (dt / tune.smooth).min(1.0);
    let gap = temp - goal;
    let push = if gap.abs() < CLOSE { 0.0 } else { tune.settle * gap * dt };
    let duty = (old.duty + tune.react * (temp - old.temp) + push).clamp(tune.min, cap.max(tune.min));
    *state = Some(Loop { duty, temp, idle: duty <= tune.min + 0.5 && gap < 1.0, stuck: duty >= cap - 0.5 && gap > 1.0 });
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Target {
    pub liquid: Option<Loop>,
    pub card: Option<Loop>,
}

impl Target {
    /// `start` : puissances mesurées, pour partir sans à-coup.
    pub fn step(&mut self, cfg: &CoolingConfig, liquid: Option<f32>, gpu: Option<f32>, start: (f32, f32), dt: f32) {
        let goals = cfg.goals();
        match liquid {
            Some(t) => step(&mut self.liquid, &LIQUID, t, goals[0], loudest(Which::Radiator, t), start.0, dt),
            None => self.liquid = None,
        }
        match gpu {
            Some(t) => step(&mut self.card, &CARD, t, goals[1], loudest(Which::Case, t), start.1, dt),
            None => self.card = None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cooling::TARGET;

    /// Liquide simulé : `watts` à évacuer dans une pièce à `room` °C.
    fn run(goal: u8, watts: f32, room: f32, minutes: usize) -> (Vec<f32>, Vec<f32>, Target) {
        let cfg = CoolingConfig { preset: TARGET, goals: [goal, 65], ..Default::default() };
        let (mut target, mut t) = (Target::default(), room + 5.0);
        let (mut temps, mut duties) = (vec![], vec![]);
        for _ in 0..minutes * 60 {
            target.step(&cfg, Some((t * 10.0).round() / 10.0), None, (40.0, 40.0), 1.0);
            let duty = target.liquid.unwrap().duty;
            // l'air emporte d'autant plus de chaleur que les ventilateurs tournent
            t += (watts - (4.0 + 0.16 * duty) * (t - room)) / 2800.0;
            temps.push(t);
            duties.push(duty);
        }
        (temps, duties, target)
    }

    #[test]
    fn the_liquid_settles_on_the_goal() {
        for (watts, room) in [(115.0, 22.0), (125.0, 22.0), (150.0, 24.0), (140.0, 19.0)] {
            let (temps, duties, _) = run(35, watts, room, 60);
            let end = &temps[50 * 60..];
            assert!(end.iter().all(|t| (t - 35.0).abs() < 0.8), "{watts} W : {:?}", end.last());
            let (low, high) = duties[50 * 60..].iter().fold((100.0f32, 0.0f32), |(a, b), d| (a.min(*d), b.max(*d)));
            assert!(high - low < 3.0, "{watts} W : pas de yoyo ({low} à {high})");
            assert!(temps.iter().all(|t| *t < 38.0), "{watts} W : dépassement limité");
        }
    }

    #[test]
    fn it_is_as_quiet_as_possible() {
        let (temps, duties, target) = run(38, 40.0, 21.0, 60);
        assert!(*duties.last().unwrap() == 25.0 && temps.last().unwrap() < &38.0 && target.liquid.unwrap().idle);
        // cible impossible : on ne finit pas à fond pour rien
        let (temps, duties, target) = run(30, 120.0, 27.0, 60);
        assert!(target.liquid.unwrap().stuck && *temps.last().unwrap() > 31.0);
        assert!(*duties.last().unwrap() < 90.0, "{:?}", duties.last());
    }

    #[test]
    fn a_game_does_not_make_the_card_fans_jump() {
        let cfg = CoolingConfig { preset: TARGET, goals: [36, 65], ..Default::default() };
        let (mut target, mut t, mut last) = (Target::default(), 35.0f32, 30.0f32);
        let mut all = vec![];
        for s in 0..90 * 60 {
            let load = if s > 600 { 48.0 } else { 10.0 };
            let duty = target.card.map_or(30.0, |l| l.duty);
            t += (25.0 + load - 0.09 * (duty - 30.0) - t) / 60.0;
            target.step(&cfg, None, Some(t.round()), (30.0, 30.0), 1.0);
            let duty = target.card.unwrap().duty;
            assert!((duty - last).abs() < 3.0, "monte en douceur");
            last = duty;
            all.push(duty);
        }
        assert_eq!(all[500], 30.0);
        let end = &all[80 * 60..];
        assert!((t - 67.0).abs() < 3.0, "{t}");
        assert!(end.iter().all(|d| (d - last).abs() < 6.0), "stable à la fin");
        assert!(target.liquid.is_none());
    }
}
