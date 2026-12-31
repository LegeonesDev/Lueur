//! Bilan d'une partie : ce que le jeu consomme, ce qui le limite, et les températures.

use crate::config::Config;
use crate::engine::{Engine, Game, Sensors};
use crate::lang::{decimal, percent, pick};
use crate::usage::{Meter, Usage};
use crate::{history, journal, t, tray};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

const PERIOD: Duration = Duration::from_secs(2);
/// Mesures avant de garder un bilan : trois minutes de jeu.
const ENOUGH: u32 = 90;
/// Parties gardées.
const KEEP: usize = 40;
/// Une partie en cours est écrite de temps en temps : si le PC plante, elle reste.
const SAVE_EVERY: u32 = 60;
/// Points de la courbe d'une partie, quelle que soit sa durée.
const POINTS: usize = 240;
/// Parties d'avant prises pour comparer.
const COMPARED: usize = 5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayConfig {
    pub on: bool,
    /// Prévenir quand un bilan est prêt.
    pub notify: bool,
    /// Ouvrir la petite vue avec un jeu, sur l'autre écran.
    pub auto_view: bool,
    /// Place de la petite vue : x, y, largeur, hauteur.
    pub view: Option<[i32; 4]>,
}

impl Default for PlayConfig {
    fn default() -> Self {
        Self { on: true, notify: true, auto_view: false, view: None }
    }
}

/// Ce qui empêche le jeu d'aller plus vite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    Card,
    Processor,
    Disk,
    Memory,
    Nothing,
}

pub const LIMITS: [Limit; 5] = [Limit::Card, Limit::Processor, Limit::Disk, Limit::Memory, Limit::Nothing];

impl Limit {
    pub fn name(self) -> &'static str {
        match self {
            Self::Card => pick("Carte graphique", "Graphics card"),
            Self::Processor => pick("Processeur", "Processor"),
            Self::Disk => pick("Disque", "Disk"),
            Self::Memory => pick("Mémoire", "Memory"),
            Self::Nothing => pick("Rien de saturé", "Nothing maxed out"),
        }
    }
}

fn share((used, total): (f32, f32)) -> f32 {
    (100.0 * used / total).clamp(0.0, 100.0)
}

/// Ce qui sature à cet instant.
pub fn limit(u: &Usage) -> Limit {
    let over = |v: Option<f32>, most: f32| v.is_some_and(|v| v >= most);
    if over(u.memory.map(share), 94.0) {
        Limit::Memory
    } else if over(u.card, 95.0) {
        Limit::Card
    } else if over(u.disk, 90.0) {
        Limit::Disk
    } else if over(u.thread, 90.0) || over(u.processor, 92.0) {
        Limit::Processor
    } else {
        Limit::Nothing
    }
}

/// Moyenne, nombre de mesures, maximum.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Stat(f32, u32, f32);

impl Stat {
    fn add(&mut self, v: Option<f32>) {
        let Some(v) = v.filter(|v| v.is_finite()) else { return };
        self.2 = if self.1 == 0 { v } else { self.2.max(v) };
        self.1 += 1;
        self.0 += (v - self.0) / self.1 as f32;
    }

    pub fn mean(&self) -> Option<f32> {
        (self.1 > 0).then_some(self.0)
    }

    pub fn max(&self) -> Option<f32> {
        (self.1 > 0).then_some(self.2)
    }
}

/// Programme ouvert à côté du jeu.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Beside {
    pub name: String,
    /// Somme des % du processeur, mesure après mesure.
    total: f32,
    /// Go au plus.
    pub memory: f32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Play {
    pub name: String,
    /// « jeu.exe », pour retrouver ses autres parties.
    exe: String,
    pub start: u64,
    /// Mesures prises pendant que le jeu était au premier plan.
    pub count: u32,
    limits: [u32; LIMITS.len()],
    pub card: Stat,
    pub processor: Stat,
    pub thread: Stat,
    pub memory: Stat,
    pub card_memory: Stat,
    pub disk: Stat,
    /// Go pris par le jeu seul.
    pub game_memory: Stat,
    /// Go en tout.
    pub memory_size: f32,
    pub card_memory_size: f32,
    pub mechanical: bool,
    /// Mesures où la carte se freinait : chaleur, puissance.
    heat: u32,
    power: u32,
    pub card_heat: Stat,
    pub processor_heat: Stat,
    pub liquid: Stat,
    /// Puissance du radiateur en %, pour le bruit.
    pub fans: Stat,
    pub beside: Vec<Beside>,
    /// Carte, fil le plus chargé, disque ; chaque case réunit `step` mesures.
    pub curve: Vec<[u8; 3]>,
    step: u32,
    #[serde(skip)]
    pending: ([f32; 3], u32),
}

/// « PEAK » pour « …\steamapps\common\PEAK\PEAK.exe », sinon le nom du fichier.
fn game_name(path: &str) -> String {
    const SHOPS: [&str; 4] = [r"\steamapps\common\", r"\epic games\", r"\ea games\", r"\xboxgames\"];
    // minuscules sans changer la longueur
    let low = path.to_ascii_lowercase();
    let folder = SHOPS.iter().find_map(|s| low.find(s).map(|i| i + s.len())).and_then(|i| path[i..].split_once('\\')).map(|f| f.0);
    let file = path.rsplit('\\').next().unwrap_or_default();
    let stem = file.rsplit_once('.').map_or(file, |f| f.0);
    folder.filter(|f| !f.is_empty()).unwrap_or(stem).replace('_', " ")
}

impl Play {
    pub fn new(path: &str, start: u64) -> Self {
        let exe = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
        Self { name: game_name(path), exe, start, step: 1, ..Default::default() }
    }

    pub fn add(&mut self, u: &Usage, s: &Sensors) {
        self.count += 1;
        let now = limit(u);
        self.limits[LIMITS.iter().position(|l| *l == now).unwrap_or(LIMITS.len() - 1)] += 1;
        self.card.add(u.card);
        self.processor.add(u.processor);
        self.thread.add(u.thread);
        self.memory.add(u.memory.map(share));
        self.card_memory.add(u.card_memory.map(share));
        self.disk.add(u.disk);
        self.game_memory.add(u.game_memory);
        self.memory_size = u.memory.map_or(self.memory_size, |m| m.1);
        self.card_memory_size = u.card_memory.map_or(self.card_memory_size, |m| m.1);
        self.mechanical |= u.mechanical;
        self.heat += u.brakes.heat as u32;
        self.power += u.brakes.power as u32;
        self.card_heat.add(s.gpu);
        self.processor_heat.add(s.cpu);
        self.liquid.add(s.cooling.map(|c| c.liquid));
        self.fans.add(s.cooling.map(|c| c.fans[0].1 as f32));
        for o in &u.others {
            let i = self.beside.iter().position(|b| b.name == o.name).unwrap_or_else(|| {
                self.beside.push(Beside { name: o.name.clone(), ..Default::default() });
                self.beside.len() - 1
            });
            let b = &mut self.beside[i];
            b.total += o.processor;
            b.memory = b.memory.max(o.memory);
        }
        self.draw([u.card, u.thread, u.disk].map(|v| v.unwrap_or(0.0)));
    }

    fn draw(&mut self, v: [f32; 3]) {
        let (sum, n) = &mut self.pending;
        for (s, v) in sum.iter_mut().zip(v) {
            *s += v;
        }
        *n += 1;
        if *n < self.step.max(1) {
            return;
        }
        self.curve.push(sum.map(|s| (s / *n as f32).round() as u8));
        self.pending = Default::default();
        if self.curve.len() >= POINTS {
            // deux fois moins de points, deux fois plus longs
            self.curve = self.curve.chunks(2).map(|c| std::array::from_fn(|i| (c.iter().map(|p| p[i] as u32).sum::<u32>() / c.len() as u32) as u8)).collect();
            self.step = self.step.max(1) * 2;
        }
    }

    pub fn seconds(&self) -> u64 {
        self.count as u64 * PERIOD.as_secs()
    }

    fn part(&self, n: u32) -> f32 {
        100.0 * n as f32 / self.count.max(1) as f32
    }

    /// Ce qui a limité le jeu, en % du temps, le plus fréquent d'abord.
    pub fn limits(&self) -> Vec<(Limit, f32)> {
        let mut list: Vec<_> = LIMITS.iter().zip(self.limits).map(|(l, n)| (*l, self.part(n))).collect();
        list.sort_by(|a, b| b.1.total_cmp(&a.1));
        list
    }

    pub fn main_limit(&self) -> Limit {
        self.limits()[0].0
    }

    /// Le verdict en une phrase, puis son explication.
    pub fn verdict(&self) -> (&'static str, String) {
        let list = self.limits();
        let (title, why) = match list[0].0 {
            Limit::Card => (pick("La carte graphique donne tout", "The graphics card gives everything"), pick("C'est le cas normal : le jeu va aussi vite qu'elle le permet.", "This is the normal case: the game runs as fast as the card allows.")),
            Limit::Processor => (pick("Le processeur freine le jeu", "The processor holds the game back"), pick("Un de ses cœurs était à fond pendant que la carte graphique attendait.", "One of its cores was maxed out while the graphics card waited.")),
            Limit::Disk => (pick("Le disque fait attendre le jeu", "The disk keeps the game waiting"), pick("Il lisait ou écrivait sans arrêt.", "It was reading or writing non-stop.")),
            Limit::Memory => (pick("La mémoire est pleine", "Memory is full"), pick("Windows doit ranger des données sur le disque, d'où des saccades.", "Windows has to move data to the disk, which causes stutter.")),
            Limit::Nothing if self.card.mean().is_none() => (pick("Ni le processeur, ni la mémoire, ni le disque", "Not the processor, memory or disk"), pick("Lueur ne sait mesurer que les cartes NVIDIA : la tienne est peut-être la limite.", "Lueur can only measure NVIDIA cards: yours may be the limit.")),
            Limit::Nothing => (pick("Rien ne bloque", "Nothing holds it back"), pick("Aucun composant n'était à fond : les images sont sans doute plafonnées par le jeu ou l'écran.", "No part was maxed out: frames are probably capped by the game or the display.")),
        };
        let shares: Vec<String> = list.iter().filter(|l| l.1 >= 5.0).map(|l| format!("{} {}", l.0.name().to_lowercase(), percent(l.1.round()))).collect();
        (title, format!("{why} {}", t!("Dans le temps : {}.", "Over time: {}.", shares.join(", "))))
    }

    /// Conseils, du plus utile au moins utile.
    pub fn tips(&self) -> Vec<String> {
        let mut tips = vec![];
        let hungry = self.beside().into_iter().filter(|b| b.name != "Windows").max_by(|a, b| a.memory.total_cmp(&b.memory));
        match self.main_limit() {
            Limit::Card => tips.push(t!("Pour gagner des images : baisse les ombres ou la résolution, ou active DLSS ou FSR.", "To gain frames: lower shadows or resolution, or turn on DLSS or FSR.")),
            Limit::Processor => tips.push(t!("Baisser la résolution n'y changera rien. Réduis plutôt la distance d'affichage, la foule ou la physique.", "Lowering the resolution will not help. Reduce view distance, crowds or physics instead.")),
            Limit::Disk if self.mechanical => tips.push(t!("Le jeu est sur un disque dur : déplace-le sur un SSD.", "The game is on a hard drive: move it to an SSD.")),
            Limit::Disk => tips.push(t!("Regarde si un téléchargement ou une sauvegarde tournait en même temps.", "Check whether a download or backup was running at the same time.")),
            Limit::Memory => tips.push(match hungry {
                Some(b) => t!("Ferme {} avant de jouer : {} Go pris.", "Close {} before playing: {} GB used.", b.name, decimal(b.memory)),
                None => t!("Ferme les logiciels inutiles avant de jouer.", "Close programs you do not need before playing."),
            }),
            Limit::Nothing => {}
        }
        let (heat, power) = (self.part(self.heat), self.part(self.power));
        if heat >= 3.0 {
            tips.push(t!("La carte graphique a ralenti à cause de la chaleur {:.0} % du temps : donne plus d'air au boîtier.", "The graphics card slowed down because of heat {:.0}% of the time: give the case more air.", heat));
        }
        if self.main_limit() == Limit::Card && power >= 50.0 {
            tips.push(t!("Elle était à sa limite de puissance {:.0} % du temps : c'est normal à fond.", "It was at its power limit {:.0}% of the time: this is normal under full load.", power));
        }
        if self.card_memory.mean().is_some_and(|v| v >= 93.0) {
            tips.push(t!("La mémoire de la carte était presque pleine : si le jeu saccade, baisse les textures.", "The card's memory was almost full: if the game stutters, lower textures."));
        }
        if let Some(max) = self.processor_heat.max().filter(|t| *t >= 90.0) {
            tips.push(t!("Le processeur est monté à {max:.0} °C : il ralentit quand il est trop chaud.", "The processor reached {max:.0} °C: it slows down when too hot."));
        }
        if let Some(b) = self.beside().into_iter().find(|b| b.name != "Windows" && b.processor(self) >= 5.0) {
            tips.push(t!("{} prenait {:.0} % du processeur pendant la partie.", "{} used {:.0}% of the processor during the game.", b.name, b.processor(self)));
        }
        tips
    }

    /// Les autres programmes, du plus gourmand au moins gourmand.
    pub fn beside(&self) -> Vec<&Beside> {
        let mut list: Vec<&Beside> = self.beside.iter().filter(|b| b.processor(self) >= 1.0 || b.memory >= 0.7).collect();
        // 1 Go compte comme 2 % du processeur
        list.sort_by(|a, b| (b.processor(self) + 2.0 * b.memory).total_cmp(&(a.processor(self) + 2.0 * a.memory)));
        list
    }

    /// À la fin, seuls les plus gourmands méritent d'être gardés.
    fn close(&mut self) {
        self.beside = self.beside().into_iter().take(4).cloned().collect();
    }

    fn summary(&self) -> String {
        let hot = |name: &str, s: &Stat| s.max().map(|t| format!("{name} {t:.0} °C"));
        let heats: Vec<String> = [hot(pick("carte", "card"), &self.card_heat), hot(pick("processeur", "processor"), &self.processor_heat), hot(pick("liquide", "coolant"), &self.liquid)].into_iter().flatten().collect();
        let most = if heats.is_empty() { String::new() } else { t!(" Au plus chaud : {}.", " At the hottest: {}.", heats.join(", ")) };
        format!("{}. {}.{most}", duration(self.seconds()), self.verdict().0)
    }
}

impl Beside {
    /// % du processeur, en moyenne sur la partie.
    pub fn processor(&self, of: &Play) -> f32 {
        self.total / of.count.max(1) as f32
    }
}

pub fn duration(seconds: u64) -> String {
    match (seconds / 3600, seconds / 60 % 60) {
        (0, m) => format!("{m} min"),
        (h, m) => format!("{h} h {m:02}"),
    }
}

/// Écart avec les dernières parties du même jeu : nombre de parties, puis carte,
/// processeur, liquide (°C) et ventilateurs (points).
pub type Change = (usize, [Option<f32>; 4]);

/// Parties gardées, la plus récente d'abord.
#[derive(Default, Serialize, Deserialize)]
pub struct Plays {
    list: Vec<Play>,
}

fn path() -> std::path::PathBuf {
    Config::folder().join("parties.json")
}

impl Plays {
    pub fn load() -> Self {
        serde_json::from_str(&std::fs::read_to_string(path()).unwrap_or_default()).unwrap_or_default()
    }

    pub fn list(&self) -> &[Play] {
        &self.list
    }

    /// Ajoute cette partie, ou remplace ce qui en était déjà écrit.
    fn put(&mut self, play: Play) {
        self.list.retain(|p| p.start != play.start);
        self.list.insert(0, play);
        self.list.truncate(KEEP);
    }

    pub fn remove(&mut self, start: u64) {
        self.list.retain(|p| p.start != start);
    }

    pub fn change(&self, play: &Play) -> Option<Change> {
        let before: Vec<&Play> = self.list.iter().filter(|p| p.exe == play.exe && p.start < play.start).take(COMPARED).collect();
        let gap = |of: fn(&Play) -> &Stat| {
            let known: Vec<f32> = before.iter().filter_map(|p| of(p).mean()).collect();
            Some(of(play).mean()? - known.iter().sum::<f32>() / (!known.is_empty()).then_some(known.len() as f32)?)
        };
        (!before.is_empty()).then(|| (before.len(), [gap(|p| &p.card_heat), gap(|p| &p.processor_heat), gap(|p| &p.liquid), gap(|p| &p.fans)]))
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string(self) {
            history::write_to(path(), &text);
        }
    }
}

/// Garde la partie en cours ; vrai si elle était assez longue.
fn store(engine: &Engine, mut play: Play) -> bool {
    if play.count < ENOUGH {
        return false;
    }
    play.close();
    engine.plays(|p| {
        p.put(play);
        p.save();
    });
    true
}

/// Fin de partie, ou fermeture de Lueur.
pub fn finish(engine: &Engine) -> Option<Play> {
    let play = engine.play(Option::take)?;
    store(engine, play.clone()).then_some(play)
}

/// Tourne jusqu'à l'arrêt.
pub fn run(engine: &Engine) {
    let mut meter: Option<Meter> = None;
    let mut game: Option<Game> = None;
    while !engine.quitting() {
        std::thread::sleep(PERIOD);
        let cfg = engine.config().play;
        let now = engine.playing().filter(|_| cfg.on);
        if now != game {
            if let Some(p) = finish(engine) {
                let text = p.summary();
                journal::log(&format!("bilan de {} : {text}", p.name));
                if cfg.notify {
                    tray::inform(&t!("Bilan de partie : {}", "Game summary: {}", p.name), &text);
                }
            }
            if let Some(g) = &now {
                engine.play(|p| *p = Some(Play::new(&g.path, history::now())));
            }
            if now.is_some() != game.is_some() {
                tray::playing(now.is_some());
            }
            (meter, game) = (None, now);
        }
        let wanted = game.is_some() || engine.viewing.load(Relaxed);
        engine.measuring.store(wanted, Relaxed);
        if !wanted {
            meter = None;
            engine.set_usage(None);
            continue;
        }
        let usage = meter.get_or_insert_with(Meter::new).read(game.as_ref().map(|g| (g.pid, g.path.as_str())));
        // réduit ou caché derrière une autre fenêtre, un jeu tourne au ralenti : ça fausserait tout
        let front = game.as_ref().is_some_and(|g| crate::system::foreground_pid() == g.pid);
        if let Some(u) = usage.as_ref().filter(|_| front) {
            let sensors = engine.sensors();
            let draft = engine.play(|p| {
                let p = p.as_mut()?;
                p.add(u, &sensors);
                (p.count % SAVE_EVERY == 0).then(|| p.clone())
            });
            draft.map(|p| store(engine, p));
        }
        engine.set_usage(usage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::nvml::Brakes;
    use crate::usage::Other;

    fn usage(card: f32, thread: f32) -> Usage {
        Usage { card: Some(card), thread: Some(thread), processor: Some(30.0), memory: Some((20.0, 32.0)), disk: Some(5.0), ..Default::default() }
    }

    fn sensors(gpu: f32) -> Sensors {
        Sensors { gpu: Some(gpu), ..Default::default() }
    }

    #[test]
    fn the_limit_is_what_is_maxed_out() {
        assert_eq!((limit(&usage(98.0, 99.0)), limit(&usage(60.0, 96.0)), limit(&usage(60.0, 50.0))), (Limit::Card, Limit::Processor, Limit::Nothing));
        assert_eq!(limit(&Usage { memory: Some((31.0, 32.0)), ..usage(98.0, 50.0) }), Limit::Memory);
        assert_eq!(limit(&Usage { disk: Some(97.0), ..usage(20.0, 95.0) }), Limit::Disk);
        assert_eq!(limit(&Usage::default()), Limit::Nothing);
    }

    #[test]
    fn a_play_tells_what_held_it_back() {
        let mut p = Play::new(r"E:\SteamLibrary\steamapps\common\PEAK\PEAK.exe", 100);
        let chrome = Other { name: "chrome".into(), processor: 8.0, memory: 3.2 };
        let heat = Brakes { heat: true, power: false };
        for i in 0..100 {
            let u = if i < 70 { usage(99.0, 60.0) } else { usage(50.0, 97.0) };
            p.add(&Usage { others: vec![chrome.clone()], brakes: if i < 10 { heat } else { Brakes::default() }, ..u }, &sensors(70.0 + (i % 5) as f32));
        }
        assert_eq!((p.name.as_str(), p.exe.as_str(), p.seconds()), ("PEAK", "peak.exe", 200));
        assert_eq!(p.limits()[..2], [(Limit::Card, 70.0), (Limit::Processor, 30.0)]);
        let (title, text) = p.verdict();
        assert!(title.starts_with("La carte") && text.contains("carte graphique 70 %, processeur 30 %"), "{text}");
        assert_eq!((p.card_heat.mean().map(f32::round), p.card_heat.max()), (Some(72.0), Some(74.0)));
        let tips = p.tips().join("\n");
        assert!(tips.contains("chaleur 10 %") && tips.contains("chrome prenait 8 %"), "{tips}");
        assert_eq!(p.summary(), "3 min. La carte graphique donne tout. Au plus chaud : carte 74 °C.");
    }

    #[test]
    fn long_plays_stay_small() {
        let mut p = Play::new("jeu.exe", 1);
        for i in 0..20_000 {
            p.add(&usage((i / 200) as f32, 10.0), &sensors(60.0));
        }
        assert!(p.curve.len() < POINTS && p.curve.len() >= POINTS / 2, "{}", p.curve.len());
        assert!(p.curve.windows(2).all(|w| w[0][0] <= w[1][0]), "la courbe garde son allure");
        p.close();
        let text = serde_json::to_string(&p).unwrap();
        assert!(text.len() < 5000, "{}", text.len());
        let back: Play = serde_json::from_str(&text).unwrap();
        assert_eq!((back.count, back.curve.len(), back.limits()), (p.count, p.curve.len(), p.limits()));
    }

    #[test]
    fn plays_of_one_game_are_compared() {
        let make = |exe: &str, start, gpu| {
            let mut p = Play::new(exe, start);
            p.add(&usage(50.0, 50.0), &sensors(gpu));
            p
        };
        let mut all = Plays::default();
        for (exe, start, gpu) in [("a.exe", 1, 60.0), ("b.exe", 2, 90.0), ("a.exe", 3, 64.0), ("a.exe", 4, 66.0)] {
            all.put(make(exe, start, gpu));
        }
        let (n, gaps) = all.change(&all.list()[0]).unwrap();
        assert_eq!((n, gaps), (2, [Some(4.0), None, None, None]));
        assert!(all.change(&make("c.exe", 9, 1.0)).is_none() && all.change(&all.list()[3]).is_none());
        all.put(make("a.exe", 4, 50.0));
        assert_eq!(all.list().len(), 4, "une partie déjà écrite est remplacée");
        all.remove(4);
        assert_eq!(all.list()[0].start, 3);
        (0..60).for_each(|i| all.put(make("a.exe", 10 + i, 50.0)));
        assert_eq!(all.list().len(), KEEP);
    }

    #[test]
    fn names_are_readable() {
        assert_eq!(game_name(r"C:\Program Files\Epic Games\Fortnite\Binaries\Fort-Win64-Shipping.exe"), "Fortnite");
        assert_eq!(game_name(r"E:\WG\World_of_Tanks_EU\win64\World_Of_Tanks.exe"), "World Of Tanks");
        assert_eq!((game_name("jeu.exe"), game_name("")), ("jeu".into(), String::new()));
        assert_eq!((duration(190), duration(3600 + 5 * 60)), ("3 min".into(), "1 h 05".into()));
    }
}
