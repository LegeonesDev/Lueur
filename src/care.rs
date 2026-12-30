//! Suivi de l'encrassement : le PC chauffe-t-il plus qu'avant, à effort égal ?
//!
//! La température de la pièce n'est pas mesurée. On compare donc des écarts entre deux
//! sondes, que la saison touche peu, et seulement entre moments semblables : même charge,
//! même pompe, même ventilation, depuis plusieurs minutes. Les deux premières semaines
//! servent de référence ; « J'ai nettoyé » en commence une nouvelle.

use crate::calibrate::{Speeds, FANS};
use crate::config::Config;
use crate::history::{self, SAVE_EVERY};
use crate::lang::pick;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};

const DAY: u64 = 86_400;
const WEEK: u64 = 7 * DAY;
/// Décembre 2026 : une date d'avant est forcément fausse.
const PLAUSIBLE: u64 = 1_796_000_000;
/// Semaines de référence, puis semaines récentes comparées.
const LEARN: u32 = 2;
const RECENT: u32 = 2;
/// Minutes semblables qu'il faut des deux côtés pour comparer, par situation puis en tout.
const ENOUGH: (u32, u32) = (20, 60);
/// Un ventilateur est jugé sur ses dix dernières heures environ.
const FAN_MEMORY: u32 = 600;
const FAN_SLOW: f32 = 0.85;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum What {
    /// Processeur au-dessus du liquide : pâte thermique, pompe.
    Processor,
    /// Carte graphique au-dessus du liquide : poussière, pâte.
    Card,
    /// Liquide au-dessus de la carte graphique au repos : poussière du radiateur.
    Radiator,
}

pub const ALL: [What; 3] = [What::Processor, What::Card, What::Radiator];

impl What {
    /// Hausse qui mérite un avis, en °C.
    fn limit(self) -> f32 {
        match self {
            Self::Processor => 5.0,
            Self::Card => 6.0,
            Self::Radiator => 3.0,
        }
    }

    /// Minutes de stabilité avant de compter une mesure.
    fn settle(self) -> u32 {
        match self {
            Self::Processor => 2,
            Self::Card => 5,
            Self::Radiator => 10,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Processor => pick("Processeur", "Processor"),
            Self::Card => pick("Carte graphique", "Graphics card"),
            Self::Radiator => pick("Radiateur", "Radiator"),
        }
    }

    pub fn advice(self) -> &'static str {
        match self {
            Self::Processor => pick("Pâte thermique à refaire, ou pompe qui faiblit.", "Thermal paste to renew, or a weakening pump."),
            Self::Card => pick("Dépoussière la carte graphique et les filtres du boîtier.", "Clean the graphics card and the case filters."),
            Self::Radiator => pick("Dépoussière le radiateur et ses ventilateurs.", "Clean the radiator and its fans."),
        }
    }
}

/// Une mesure, toutes les deux secondes environ.
#[derive(Clone, Copy, Debug, Default)]
pub struct Reading {
    pub liquid: Option<f32>,
    pub cpu: Option<f32>,
    pub gpu: Option<f32>,
    /// Charge du processeur en %, consommation de la carte graphique en W.
    pub load: Option<f32>,
    pub watts: Option<f32>,
    pub pump: u8,
    /// Un jeu est ouvert : les avis attendent.
    pub playing: bool,
    /// Vitesse et puissance : radiateur, puis SYS_FAN1 à 4.
    pub fans: [Option<(u16, u8)>; FANS],
}

#[derive(Clone, Copy, Debug, Default)]
struct Sum(f32, u32);

impl Sum {
    fn add(&mut self, v: Option<f32>) {
        if let Some(v) = v.filter(|v| v.is_finite()) {
            (self.0, self.1) = (self.0 + v, self.1 + 1);
        }
    }

    /// Moyenne, si la mesure a tenu presque toute la minute.
    fn mean(self, of: u32) -> Option<f32> {
        (self.1 > 0 && self.1 * 10 >= of * 8).then(|| self.0 / self.1 as f32)
    }
}

/// Minute en cours.
#[derive(Clone, Copy, Debug, Default)]
struct Minute {
    at: u64,
    count: u32,
    /// Liquide, processeur, carte, charge, watts.
    v: [Sum; 5],
    rpm: [Sum; FANS],
    duty: [Sum; FANS],
    pump: u8,
}

/// Moyenne sur une semaine : semaine depuis le début du suivi, minutes, °C.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct Cell(u32, u32, f32);

type Situation = (What, u16);

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Pace(f32, u32);

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Care {
    /// Début du suivi, en secondes depuis 1970.
    pub start: u64,
    /// Un tableau de paires : JSON n'accepte que du texte comme clé.
    cells: Vec<(Situation, VecDeque<Cell>)>,
    /// Situation d'avant le dernier nettoyage, pour montrer le gain.
    before: Vec<(Situation, Cell)>,
    /// Vitesse mesurée / vitesse du calibrage.
    paces: [Pace; FANS],
    /// Déjà annoncés.
    told: Vec<String>,
    #[serde(skip)]
    minute: Minute,
    #[serde(skip)]
    steady: BTreeMap<What, (u16, u32)>,
    #[serde(skip)]
    duties: [(u8, u32); FANS],
    #[serde(skip)]
    saved: u64,
}

fn average(cells: impl Iterator<Item = Cell>) -> Cell {
    cells.fold(Cell(0, 0, 0.0), |a, c| {
        let n = a.1 + c.1;
        Cell(c.0, n, if n == 0 { 0.0 } else { a.2 + (c.2 - a.2) * c.1 as f32 / n as f32 })
    })
}

/// Rang de la tranche : 0 sous la première borne.
fn slice(v: f32, bounds: &[f32]) -> u16 {
    bounds.iter().take_while(|b| v >= **b).count() as u16
}

/// Situations de cette minute, et l'écart mesuré dans chacune.
fn situations(m: &Minute) -> Vec<(What, u16, f32)> {
    let [liquid, cpu, gpu, load, watts] = m.v.map(|s| s.mean(m.count));
    let fans = |from: usize, to: usize| {
        let all: Vec<f32> = m.duty[from..to].iter().filter_map(|d| d.mean(m.count)).collect();
        (!all.is_empty()).then(|| slice(all.iter().sum::<f32>() / all.len() as f32, &[40.0, 55.0, 70.0, 85.0]))
    };
    let busy = load.map(|l| slice(l, &[8.0, 25.0, 50.0, 80.0]));
    let mut out = vec![];
    if let (Some(l), Some(c), Some(b)) = (liquid, cpu, busy) {
        out.push((What::Processor, b * 10 + m.pump as u16, c - l));
    }
    if let (Some(l), Some(g), Some(w), Some(f)) = (liquid, gpu, watts.filter(|w| *w >= 80.0), fans(1, FANS)) {
        out.push((What::Card, (w / 40.0) as u16 * 10 + f, g - l));
    }
    if let (Some(l), Some(g), Some(_), Some(b), Some(f)) = (liquid, gpu, watts.filter(|w| *w < 60.0), busy, fans(0, 1)) {
        out.push((What::Radiator, b * 100 + f * 10 + m.pump as u16, l - g));
    }
    out
}

fn path() -> std::path::PathBuf {
    Config::folder().join("suivi.json")
}

impl Care {
    pub fn load() -> Self {
        let text = std::fs::read_to_string(path()).unwrap_or_default();
        let mut c: Self = serde_json::from_str(&text).unwrap_or_default();
        c.saved = history::now();
        c
    }

    pub fn save(&mut self) {
        self.saved = history::now();
        if let Ok(text) = serde_json::to_string(self) {
            history::write_to(path(), &text);
        }
    }

    fn week(&self, now: u64) -> u32 {
        (now.saturating_sub(self.start) / WEEK) as u32
    }

    /// Ajoute une mesure ; rend ce qu'il faut annoncer (titre, texte).
    pub fn add(&mut self, now: u64, r: &Reading, speeds: &[Option<Speeds>; FANS]) -> Vec<(What, f32)> {
        // horloge fausse (pile de la carte mère) : on attend qu'elle soit remise à l'heure
        if now < PLAUSIBLE {
            return vec![];
        }
        if self.start == 0 || self.start > now + DAY {
            *self = Self { start: now, saved: now, paces: self.paces, ..Self::default() };
        }
        let mut news = vec![];
        if now / 60 != self.minute.at || self.minute.pump != r.pump {
            let done = std::mem::replace(&mut self.minute, Minute { at: now / 60, pump: r.pump, ..Default::default() });
            // une minute à trous (démarrage, veille) ne compte pas
            if done.count >= 20 && now / 60 == done.at + 1 {
                self.close(now, &done, speeds);
                if !r.playing {
                    news = self.news(now);
                }
            } else {
                self.steady.clear();
                self.duties = Default::default();
            }
        }
        let m = &mut self.minute;
        m.count += 1;
        for (s, v) in m.v.iter_mut().zip([r.liquid, r.cpu, r.gpu, r.load, r.watts]) {
            s.add(v);
        }
        for (i, fan) in r.fans.iter().enumerate() {
            m.rpm[i].add(fan.map(|f| f.0 as f32));
            m.duty[i].add(fan.map(|f| f.1 as f32));
        }
        news
    }

    fn close(&mut self, now: u64, m: &Minute, speeds: &[Option<Speeds>; FANS]) {
        let week = self.week(now);
        let found = situations(m);
        self.steady.retain(|w, _| found.iter().any(|f| f.0 == *w));
        for (what, kind, gap) in found {
            let steady = self.steady.entry(what).or_insert((kind, 0));
            *steady = (kind, if steady.0 == kind { steady.1 + 1 } else { 1 });
            if steady.1 > what.settle() {
                self.record((what, kind), week, gap);
            }
        }
        for i in 0..FANS {
            let (Some(rpm), Some(duty)) = (m.rpm[i].mean(m.count), m.duty[i].mean(m.count)) else {
                self.duties[i] = (0, 0);
                continue;
            };
            let d = duty.round() as u8;
            self.duties[i] = (d, if self.duties[i].0 == d { self.duties[i].1 + 1 } else { 0 });
            let normal = speeds[i].filter(|s| s.present()).map_or(0.0, |s| s.expected(duty));
            if self.duties[i].1 >= 2 && normal >= 300.0 {
                let p = &mut self.paces[i];
                p.1 = (p.1 + 1).min(FAN_MEMORY);
                p.0 += (rpm / normal - p.0) / p.1 as f32;
            }
        }
    }

    fn record(&mut self, key: Situation, week: u32, gap: f32) {
        let i = self.cells.iter().position(|c| c.0 == key).unwrap_or_else(|| {
            self.cells.push((key, VecDeque::new()));
            self.cells.len() - 1
        });
        let list = &mut self.cells[i].1;
        if list.back().is_none_or(|c| c.0 != week) {
            list.push_back(Cell(week, 0, 0.0));
            list.retain(|c| c.0 < LEARN || c.0 + RECENT > week);
        }
        if let Some(c) = list.back_mut() {
            c.1 += 1;
            c.2 += (gap - c.2) / c.1 as f32;
        }
    }

    /// Écart moyen entre deux relevés, situation par situation.
    fn compare(&self, what: What, pair: impl Fn(&Situation, &VecDeque<Cell>) -> Option<(Cell, Cell)>) -> Option<f32> {
        let (mut sum, mut total) = (0.0, 0);
        for (key, list) in self.cells.iter().filter(|c| c.0 .0 == what) {
            let Some((old, new)) = pair(key, list).filter(|(a, b)| a.1.min(b.1) >= ENOUGH.0) else { continue };
            let n = old.1.min(new.1);
            sum += (new.2 - old.2) * n as f32;
            total += n;
        }
        (total >= ENOUGH.1).then(|| sum / total as f32)
    }

    /// Hausse depuis la référence, en °C.
    pub fn drift(&self, what: What, now: u64) -> Option<f32> {
        let week = self.week(now);
        if week < LEARN {
            return None;
        }
        self.compare(what, |_, list| {
            let recent = |c: &&Cell| c.0 >= LEARN && c.0 + RECENT > week;
            Some((average(list.iter().filter(|c| c.0 < LEARN).copied()), average(list.iter().filter(recent).copied())))
        })
    }

    /// Baisse obtenue par le dernier nettoyage, en °C (négatif = mieux).
    pub fn gain(&self, what: What) -> Option<f32> {
        self.compare(what, |key, list| {
            let old = self.before.iter().find(|b| b.0 == *key)?.1;
            Some((old, average(list.iter().filter(|c| c.0 < LEARN).copied())))
        })
    }

    /// Jours avant que la référence soit complète.
    pub fn learning(&self, now: u64) -> Option<u64> {
        let end = self.start + LEARN as u64 * WEEK;
        (now < end).then(|| (end - now).div_ceil(DAY))
    }

    /// Vitesse par rapport au calibrage, si on l'a assez observée.
    pub fn pace(&self, fan: usize) -> Option<f32> {
        Some(self.paces[fan]).filter(|p| p.1 >= ENOUGH.1).map(|p| p.0)
    }

    pub fn slow(&self, fan: usize) -> bool {
        self.pace(fan).is_some_and(|p| p < FAN_SLOW)
    }

    fn news(&mut self, now: u64) -> Vec<(What, f32)> {
        ALL.into_iter()
            .filter_map(|w| {
                let (up, name) = (self.drift(w, now)?, w.name().to_string());
                if up < w.limit() / 2.0 {
                    self.told.retain(|t| *t != name);
                }
                if up < w.limit() || self.told.contains(&name) {
                    return None;
                }
                self.told.push(name);
                Some((w, up))
            })
            .collect()
    }

    /// Un ventilateur devenu lent, annoncé une fois.
    pub fn slow_news(&mut self) -> Option<(usize, f32)> {
        (0..FANS).find_map(|i| {
            let name = format!("ventilateur {i}");
            let pace = self.pace(i).filter(|p| *p < FAN_SLOW && !self.told.contains(&name))?;
            self.told.push(name);
            Some((i, pace))
        })
    }

    pub fn high(&self, what: What, up: f32) -> bool {
        up >= what.limit()
    }

    pub fn recalibrated(&mut self) {
        self.paces = Default::default();
        self.told.retain(|t| !t.starts_with("ventilateur"));
    }

    /// PC nettoyé : nouvelle référence, en gardant l'ancienne pour comparer.
    pub fn cleaned(&mut self, now: u64) {
        let week = self.week(now);
        let last = |list: &VecDeque<Cell>| {
            let recent = average(list.iter().filter(|c| c.0 + RECENT > week).copied());
            if recent.1 >= ENOUGH.0 { recent } else { average(list.iter().copied()) }
        };
        let before = self.cells.iter().map(|(k, list)| (*k, last(list))).collect();
        *self = Self { start: now, saved: self.saved, before, paces: self.paces, ..Self::default() };
        self.save();
    }

    pub fn save_due(&mut self, now: u64) {
        if now.abs_diff(self.saved) >= SAVE_EVERY {
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: u64 = 1_800_000_000 / WEEK * WEEK;

    /// Deux heures par jour : jeu puis bureau. `dust` : °C de plus sur la carte graphique.
    fn live(c: &mut Care, from: u64, days: u64, dust: f32, room: f32) -> Vec<(What, f32)> {
        let mut news = vec![];
        for d in 0..days {
            for s in (0..7200).step_by(2) {
                let now = from + d * DAY + s;
                let play = s < 3600;
                let liquid = room + if play { 12.0 } else { 7.0 };
                let r = Reading {
                    liquid: Some(liquid),
                    cpu: Some(liquid + if play { 35.0 } else { 19.0 }),
                    gpu: Some(if play { liquid + 30.0 + dust } else { room + 8.0 }),
                    load: Some(if play { 35.0 } else { 3.0 }),
                    watts: Some(if play { 300.0 } else { 28.0 }),
                    pump: 1,
                    playing: false,
                    fans: [Some((600, 30)), Some((900, 50)), None, None, None],
                };
                news.extend(c.add(now, &r, &[None; FANS]));
            }
        }
        news
    }

    #[test]
    fn dust_is_noticed_once_but_summer_is_not() {
        let mut c = Care::default();
        assert!(live(&mut c, T, 14, 0.0, 20.0).is_empty());
        assert_eq!((c.start, c.learning(T + DAY), c.drift(What::Card, T + 13 * DAY)), (T, Some(13), None));
        // l'été : la pièce prend 9 °C
        assert!(live(&mut c, T + 100 * DAY, 14, 1.0, 29.0).is_empty());
        let now = T + 114 * DAY - 1;
        assert!((c.drift(What::Card, now).unwrap() - 1.0).abs() < 0.1);
        assert!(c.drift(What::Processor, now).unwrap().abs() < 0.1 && c.drift(What::Radiator, now).unwrap().abs() < 0.1);
        let news = live(&mut c, T + 200 * DAY, 14, 8.0, 20.0);
        assert_eq!(news.len(), 1, "une seule annonce");
        assert!(news[0].0 == What::Card && news[0].1 >= 6.0);
        // nettoyage
        c.cleaned(T + 214 * DAY);
        assert!(c.gain(What::Card).is_none() && c.learning(T + 214 * DAY) == Some(14));
        live(&mut c, T + 214 * DAY, 3, 0.5, 20.0);
        assert!((c.gain(What::Card).unwrap() + 7.5).abs() < 0.2, "{:?}", c.gain(What::Card));
        let back: Care = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!((back.start, back.cells, back.before), (c.start, c.cells, c.before));
    }

    #[test]
    fn little_data_says_nothing() {
        let mut c = Care::default();
        live(&mut c, T, 14, 0.0, 20.0);
        for s in (0..1800).step_by(2) {
            let r = Reading { liquid: Some(30.0), gpu: Some(90.0), watts: Some(300.0), fans: [None, Some((900, 50)), None, None, None], ..Default::default() };
            assert!(c.add(T + 60 * DAY + s, &r, &[None; FANS]).is_empty());
        }
        assert_eq!(c.drift(What::Card, T + 60 * DAY + 1800), None);
        assert!(c.add(1000, &Reading::default(), &[None; FANS]).is_empty() && c.start == T, "une horloge remise à zéro n'efface rien");
        assert!(serde_json::to_string(&c).unwrap().len() < 5000);
    }

    #[test]
    fn a_worn_fan_is_noticed() {
        let speeds = [None, Some(Speeds([1500, 1350, 1200, 1050, 900, 750, 600, 450])), None, None, None];
        let run = |rpm: u16, start: u64, c: &mut Care| {
            for s in (0..3 * 3600).step_by(2) {
                c.add(T + start + s, &Reading { fans: [None, Some((rpm, 50)), None, None, None], ..Default::default() }, &speeds);
            }
            c.slow_news()
        };
        let mut c = Care::default();
        assert_eq!(run(745, 0, &mut c), None);
        assert!((c.pace(1).unwrap() - 0.99).abs() < 0.01 && c.pace(0).is_none());
        let slow = (1..8).find_map(|d| run(560, d * DAY, &mut c)).unwrap();
        assert!(slow.0 == 1 && c.slow(1) && run(560, 9 * DAY, &mut c).is_none(), "une seule fois");
        c.recalibrated();
        assert!(c.pace(1).is_none());
    }
}
