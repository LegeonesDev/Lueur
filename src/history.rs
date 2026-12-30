//! Températures gardées sur une heure, un jour et trente jours, même après une
//! fermeture. Chaque durée a 720 cases : 5 secondes, 2 minutes ou 1 heure chacune.

use crate::config::Config;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

pub const POINTS: u64 = 720;
/// Secondes par case, pour chaque durée affichée.
pub const STEPS: [u64; 3] = [5, 120, 3600];
pub const SAVE_EVERY: u64 = 600;

/// Liquide, carte graphique, processeur.
pub type Sample = [Option<f32>; 3];

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Series(f32, u32, f32);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    /// Rang de la case depuis 1970.
    pub at: u64,
    /// Moyenne, nombre de mesures, maximum.
    v: [Series; 3],
}

impl Cell {
    pub fn mean(&self, i: usize) -> Option<f32> {
        (self.v[i].1 > 0).then_some(self.v[i].0)
    }

    pub fn max(&self, i: usize) -> Option<f32> {
        (self.v[i].1 > 0).then_some(self.v[i].2)
    }

    fn add(&mut self, sample: Sample) {
        for (s, t) in self.v.iter_mut().zip(sample) {
            let Some(t) = t.filter(|t| t.is_finite()) else { continue };
            s.2 = if s.1 == 0 { t } else { s.2.max(t) };
            s.1 = s.1.saturating_add(1);
            s.0 += (t - s.0) / s.1 as f32;
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub struct History {
    spans: [VecDeque<Cell>; 3],
    #[serde(skip)]
    saved: u64,
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn path() -> std::path::PathBuf {
    Config::folder().join("historique.json")
}

impl History {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(path()).unwrap_or_default();
        let mut h: Self = serde_json::from_str(&text).unwrap_or_default();
        // un fichier modifié à la main ne doit pas gêner la suite
        for cells in &mut h.spans {
            if !cells.iter().zip(cells.iter().skip(1)).all(|(a, b)| a.at < b.at) {
                cells.clear();
            }
        }
        h.saved = now();
        h
    }

    pub fn add(&mut self, now: u64, sample: Sample) {
        for (cells, step) in self.spans.iter_mut().zip(STEPS) {
            let at = now / step;
            // horloge très en retard (pile de la carte mère) : on ne perd pas tout pour ça
            if cells.back().is_some_and(|c| c.at > at + POINTS) {
                continue;
            }
            while cells.back().is_some_and(|c| c.at > at) {
                cells.pop_back();
            }
            if cells.back().is_none_or(|c| c.at != at) {
                cells.push_back(Cell { at, ..Default::default() });
            }
            if let Some(c) = cells.back_mut() {
                c.add(sample);
            }
            while cells.front().is_some_and(|c| c.at + POINTS <= at) {
                cells.pop_front();
            }
        }
    }

    pub fn span(&self, i: usize) -> Vec<Cell> {
        self.spans[i.min(STEPS.len() - 1)].iter().copied().collect()
    }

    /// Contenu à écrire, si le dernier enregistrement date.
    pub fn due(&mut self, now: u64) -> Option<String> {
        if now.abs_diff(self.saved) < SAVE_EVERY {
            return None;
        }
        self.saved = now;
        self.text()
    }

    pub fn text(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }
}

pub fn write(text: &str) {
    write_to(path(), text)
}

pub fn write_to(path: std::path::PathBuf, text: &str) {
    let tmp = path.with_extension("tmp");
    let _ = std::fs::create_dir_all(Config::folder());
    if std::fs::write(&tmp, text).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000;

    #[test]
    fn cells_average_and_forget() {
        let mut h = History::default();
        for i in 0..2 * 3600 / 5 {
            h.add(T + i * 5, [Some(if i % 24 == 0 { 40.0 } else { 30.0 }), None, Some(f32::NAN)]);
        }
        assert_eq!(h.span(0).len(), POINTS as usize, "une heure, pas plus");
        assert_eq!((h.span(1).len(), h.span(2).len()), (60, 2));
        let c = h.span(1)[5];
        assert!((c.mean(0).unwrap() - 30.4).abs() < 0.05 && c.max(0) == Some(40.0));
        assert_eq!((c.mean(1), c.mean(2)), (None, None));
        let back: History = serde_json::from_str(&h.text().unwrap()).unwrap();
        assert_eq!(back.spans, h.spans);
        assert!(h.text().unwrap().len() < 150_000);
        h.add(T + 40 * 86400, [Some(20.0), None, None]);
        assert_eq!([0, 1, 2].map(|i| h.span(i).len()), [1, 1, 1], "les vieilles mesures s'effacent");
    }

    #[test]
    fn a_wrong_clock_does_not_erase_a_month() {
        let mut h = History::default();
        (0..100).for_each(|i| h.add(T + i * 3600, [Some(30.0), None, None]));
        h.add(1000, [Some(99.0), None, None]);
        assert_eq!(h.span(2).len(), 100);
        h.add(T + 99 * 3600 - 7, [Some(31.0), None, None]);
        assert_eq!(h.span(2).len(), 99, "un petit recalage reprend la case d'avant");
    }

    #[test]
    fn saves_are_rare() {
        let mut h = History { saved: T, ..Default::default() };
        assert!(h.due(T + 10).is_none() && h.due(T + SAVE_EVERY).is_some() && h.due(T + SAVE_EVERY + 5).is_none());
    }
}
