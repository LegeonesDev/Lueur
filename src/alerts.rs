//! Notifications Windows : panne de refroidissement, batterie de la souris.

use crate::airflow::Source;
use crate::care::{Reading, What};
use crate::cooling::CoolingStatus;
use crate::devices::nvml::Power;
use crate::engine::Engine;
use crate::fan_link::{Readings, HEADERS};
use crate::lang::pick;
use crate::{history, journal, system, t, tray};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_secs(2);
/// Un trou plus long = le PC sort de veille : les délais repartent de zéro.
const GAP: Duration = Duration::from_secs(10);
/// Une panne qui va et vient ne prévient qu'une fois.
const QUIET: Duration = Duration::from_secs(300);
/// Niveau où la souris va bientôt s'éteindre.
const BATTERY_LAST: u8 = 10;
const FANS: usize = 2 + HEADERS.len();

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AlertConfig {
    pub cooling: bool,
    /// Niveau de batterie qui prévient ; 0 = jamais.
    pub battery: u8,
    /// Mettre toutes les lumières au rouge pour une panne grave.
    pub lights: bool,
    /// Faire aussi clignoter la souris.
    pub blink: bool,
    /// Dernier niveau annoncé pendant cette décharge ; 0 = aucun.
    pub told: u8,
    /// Ventilateurs déjà vus en marche : radiateur 1 et 2, puis SYS_FAN1 à 4.
    pub turning: [bool; FANS],
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self { cooling: true, lights: true, battery: 20, blink: false, told: 0, turning: [false; FANS] }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trouble {
    Hot,
    Pump,
    Lost,
    Fan(usize),
}

impl Trouble {
    fn delay(self) -> Duration {
        Duration::from_secs(match self {
            Self::Hot => 0,
            Self::Pump => 10,
            Self::Fan(_) => 20,
            Self::Lost => 120,
        })
    }

    fn critical(self) -> bool {
        matches!(self, Self::Hot | Self::Pump)
    }

    /// Titre et texte ; `names` : noms des ventilateurs.
    fn text(self, names: &[String; FANS]) -> (&'static str, String) {
        match self {
            Self::Hot => (pick("Liquide trop chaud", "Coolant too hot"), t!("Pompe et ventilateurs sont forcés au maximum. Si ça ne baisse pas, éteins le PC.", "Pump and fans are forced to maximum. If it does not cool down, turn the PC off.")),
            Self::Pump => (pick("La pompe est arrêtée", "The pump has stopped"), t!("La pompe du H115i ne tourne plus. Enregistre ton travail et éteins le PC.", "The H115i pump is no longer running. Save your work and turn the PC off.")),
            Self::Lost => (pick("Le H115i ne répond plus", "The H115i no longer answers"), t!("Il continue avec sa dernière courbe, mais Lueur ne surveille plus la pompe.", "It keeps running on its last curve, but Lueur can no longer watch the pump.")),
            Self::Fan(i) => (pick("Un ventilateur est arrêté", "A fan has stopped"), t!("{} devrait tourner. Regarde si un câble le bloque.", "{} should be spinning. Check whether a cable blocks it.", names[i])),
        }
    }
}

/// Vitesse et puissance de chaque ventilateur ; `None` = pas mesuré.
type Fans = [Option<(u16, u8)>; FANS];

/// Repère les pannes qui durent. Sans horloge propre : `now` vient de l'appelant.
#[derive(Default)]
pub struct Watch {
    last: Option<Instant>,
    /// Le H115i a répondu depuis le démarrage.
    met: bool,
    /// Ventilateurs vus en marche, session précédente comprise.
    pub turning: [bool; FANS],
    since: BTreeMap<Trouble, Instant>,
    told: BTreeMap<Trouble, Instant>,
}

impl Watch {
    /// Pannes à annoncer maintenant, et toutes celles en cours.
    fn check(&mut self, now: Instant, cooling: Option<CoolingStatus>, fans: &Fans) -> (Vec<Trouble>, Vec<Trouble>) {
        if self.last.is_some_and(|t| now - t > GAP) {
            self.since.clear();
        }
        self.last = Some(now);
        self.met |= cooling.is_some();
        let mut seen = vec![];
        match cooling {
            Some(c) => {
                seen.extend(c.emergency.then_some(Trouble::Hot));
                seen.extend((c.pump.0 < 300).then_some(Trouble::Pump));
            }
            None => seen.extend(self.met.then_some(Trouble::Lost)),
        }
        for (i, fan) in fans.iter().enumerate() {
            let Some((rpm, duty)) = *fan else { continue };
            self.turning[i] |= rpm >= 200;
            // sous 25 %, certains ventilateurs s'arrêtent normalement
            seen.extend((self.turning[i] && rpm < 100 && duty >= 25).then_some(Trouble::Fan(i)));
        }
        self.since.retain(|t, _| seen.contains(t));
        self.told.retain(|t, at| seen.contains(t) || now - *at < QUIET);
        let ongoing: Vec<Trouble> = seen.into_iter().filter(|t| now - *self.since.entry(*t).or_insert(now) >= t.delay()).collect();
        let new = ongoing.iter().filter(|t| self.told.insert(**t, now).is_none()).copied().collect();
        (new, ongoing)
    }
}

/// Niveau à annoncer, s'il le faut. `told` suit la décharge en cours.
fn battery(level: u8, charging: bool, limit: u8, playing: bool, told: &mut u8) -> Option<u8> {
    if charging || level > limit.max(BATTERY_LAST) + 5 {
        *told = 0;
    }
    let step = if limit == 0 || charging || level > limit { return None } else if level <= BATTERY_LAST { BATTERY_LAST } else { limit };
    // le premier avis attend la fin du jeu, le dernier non
    if (*told != 0 && step >= *told) || (playing && step > BATTERY_LAST) {
        return None;
    }
    *told = step;
    Some(level)
}

fn fan_names(engine: &Engine) -> [String; FANS] {
    let fans = engine.config().airflow.fans;
    std::array::from_fn(|i| match i {
        0 | 1 => t!("Le ventilateur {} du radiateur", "Radiator fan {}", i + 1),
        _ => {
            let here: Vec<&str> = fans.iter().filter(|f| f.source == Source::Header(i as u8 - 2)).map(|f| f.name.as_str()).collect();
            let plug = HEADERS[i - 2];
            if here.is_empty() { t!("Le ventilateur de la prise {plug}", "The fan on header {plug}") } else { format!("{} ({plug})", here.join(", ")) }
        }
    })
}

/// Nom d'une ligne du calibrage : radiateur, puis SYS_FAN1 à 4.
pub fn row_name(engine: &Engine, i: usize) -> String {
    if i == 0 { t!("Radiateur", "Radiator") } else { fan_names(engine)[i + 1].clone() }
}

/// Alimente le suivi de l'encrassement et annonce une vraie hausse.
fn care(engine: &Engine, watts: Option<f32>, load: Option<f32>, headers: Option<Readings>, tell: bool) {
    let (cfg, s, now) = (engine.live(), engine.sensors(), history::now());
    let radiator = s.cooling.map(|c| (((c.fans[0].0 as u32 + c.fans[1].0 as u32) / 2) as u16, c.fans[0].1));
    let playing = engine.game().is_some();
    let reading = Reading {
        playing,
        liquid: s.cooling.map(|c| c.liquid),
        cpu: s.cpu,
        gpu: s.gpu,
        load,
        watts,
        pump: if cfg.cooling.enabled { cfg.cooling.pump as u8 } else { 3 },
        fans: std::array::from_fn(|i| if i == 0 { radiator } else { headers.map(|h| h[i - 1]) }),
    };
    let (hot, slow) = engine.care(|c| {
        let hot = c.add(now, &reading, &cfg.airflow.speeds);
        c.save_due(now);
        (hot, if playing { None } else { c.slow_news() })
    });
    let hot = hot.into_iter().map(|(w, up)| {
        let who = if w == What::Radiator { pick("Le liquide", "The coolant") } else if w == What::Card { pick("La carte graphique", "The graphics card") } else { pick("Le processeur", "The processor") };
        (t!("{who} chauffe plus qu'avant", "{who} runs hotter than before"), t!("{up:.0} °C de plus à effort égal. {}", "{up:.0} °C more for the same load. {}", w.advice()))
    });
    let slow = slow.map(|(i, p)| (t!("Un ventilateur ralentit", "A fan is slowing down"), t!("{} tourne {:.0} % moins vite qu'au calibrage. Dépoussière-le ; s'il gratte, il s'use.", "{} spins {:.0}% slower than at calibration. Clean it; if it grinds, it is wearing out.", row_name(engine, i), (1.0 - p) * 100.0)));
    for (title, text) in hot.chain(slow) {
        journal::log(&format!("suivi : {title}. {text}"));
        if tell {
            tray::notify(&title, &text, false);
        }
    }
}

/// Ce que mesurent le H115i et la carte mère ; rien pendant le repérage d'une prise.
fn read_fans(cooling: Option<CoolingStatus>, headers: Option<Readings>) -> Fans {
    std::array::from_fn(|i| match i {
        0 | 1 => cooling.map(|c| c.fans[i]),
        _ => headers.map(|h| h[i - 2]),
    })
}

/// Montre à quoi ressemble une alerte.
pub fn sample(engine: &Engine) {
    tray::notify(pick("Essai d'alerte", "Test alert"), pick("Lueur te préviendra comme ceci.", "This is how Lueur will warn you."), false);
    let cfg = engine.config().alerts;
    if cfg.lights {
        engine.alarm(Duration::from_secs(4));
    }
    if cfg.blink {
        engine.blink();
    }
}

/// Tourne jusqu'à l'arrêt ; `changed` enregistre ce qui a été annoncé.
pub fn run(engine: &Engine, changed: impl Fn()) {
    let mut watch = Watch { turning: engine.config().alerts.turning, ..Default::default() };
    let (mut tested, mut tip) = (None::<Instant>, String::new());
    let (power, mut times) = (Power::open(), (0, 0));
    while !engine.quitting() {
        std::thread::sleep(PERIOD);
        let (cfg, sensors, case) = (engine.config().alerts, engine.sensors(), engine.case.state());
        if case.test.is_some() || case.sweep.is_some() || case.listen.is_some() {
            tested = Some(Instant::now());
        }
        // le temps qu'un ventilateur arrêté exprès reparte
        let quiet = tested.is_some_and(|t| t.elapsed() < Duration::from_secs(30));
        let headers = Some(case.headers).filter(|_| case.online && !quiet);
        let (new, mut ongoing) = watch.check(Instant::now(), sensors.cooling, &read_fans(sensors.cooling, headers));
        care(engine, power.as_ref().and_then(Power::watts), system::cpu_load(&mut times), headers, cfg.cooling);
        let names = fan_names(engine);
        if cfg.cooling {
            for t in &new {
                let (title, text) = t.text(&names);
                journal::log(&format!("alerte : {title}. {text}"));
                tray::notify(title, &text, t.critical());
            }
        } else {
            ongoing.retain(|t| *t == Trouble::Hot);
        }
        if cfg.cooling && cfg.lights && ongoing.iter().any(|t| t.critical()) {
            // prolongé à chaque tour, tant que la panne dure
            engine.alarm(PERIOD * 3);
        }
        let list = ongoing.iter().map(|t| t.text(&names)).map(|(title, text)| format!("{title}. {text}")).collect();
        engine.set_troubles(list);

        let mut told = cfg.told;
        let level = engine.battery();
        if let Some(n) = level.and_then(|(n, charging)| battery(n, charging, cfg.battery, engine.game().is_some(), &mut told)) {
            journal::log(&format!("alerte : souris à {n} %"));
            let text = if n <= BATTERY_LAST { pick("Elle va bientôt s'éteindre : branche-la.", "It will soon turn off: plug it in.") } else { pick("Pense à la recharger.", "Remember to charge it.") };
            tray::notify(&t!("Souris à {n} %", "Mouse at {n}%"), text, false);
            if cfg.blink {
                engine.blink();
            }
        }
        // un ventilateur retiré du PC ne prévient qu'une fois, pas à chaque démarrage
        let turning = std::array::from_fn(|i| watch.turning[i] && !watch.told.contains_key(&Trouble::Fan(i)));
        if told != cfg.told || turning != cfg.turning {
            engine.update(|c| (c.alerts.told, c.alerts.turning) = (told, turning));
            changed();
        }

        let text = level.map_or("Lueur".into(), |(n, charging)| t!("Lueur · Souris {n} %{}", "Lueur · Mouse {n}%{}", if charging { pick(", en charge", ", charging") } else { "" }));
        if text != tip && !engine.away.load(Relaxed) {
            tray::tip(&text);
            tip = text;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cooling(pump: u16, fan: u16) -> Option<CoolingStatus> {
        Some(CoolingStatus { liquid: 30.0, fans: [(fan, 30), (600, 30)], pump: (pump, 67), emergency: false })
    }

    /// Alertes pendant `seconds`, une mesure toutes les 2 s.
    fn play(w: &mut Watch, now: &mut Instant, seconds: u64, c: Option<CoolingStatus>, h: Option<Readings>) -> Vec<Trouble> {
        (0..seconds / 2)
            .flat_map(|_| {
                *now += PERIOD;
                w.check(*now, c, &read_fans(c, h)).0
            })
            .collect()
    }

    #[test]
    fn failures_are_told_once() {
        let (mut w, mut now) = (Watch::default(), Instant::now());
        assert!(play(&mut w, &mut now, 60, None, None).is_empty(), "un PC sans H115i ne prévient pas");
        assert!(play(&mut w, &mut now, 60, cooling(2300, 600), None).is_empty());
        assert!(play(&mut w, &mut now, 8, cooling(0, 600), None).is_empty(), "un raté bref ne compte pas");
        assert!(play(&mut w, &mut now, 4, cooling(2300, 600), None).is_empty());
        assert_eq!(play(&mut w, &mut now, 60, cooling(0, 600), None), [Trouble::Pump]);
        play(&mut w, &mut now, 60, cooling(2300, 600), None);
        assert!(play(&mut w, &mut now, 60, cooling(0, 600), None).is_empty(), "une panne qui va et vient ne harcèle pas");
        play(&mut w, &mut now, 400, cooling(2300, 600), None);
        assert_eq!(play(&mut w, &mut now, 60, cooling(0, 600), None), [Trouble::Pump]);
        assert_eq!(play(&mut w, &mut now, 200, None, None), [Trouble::Lost]);
    }

    #[test]
    fn stopped_fans_are_seen_only_if_they_used_to_turn() {
        let (mut w, mut now) = (Watch::default(), Instant::now());
        let h = |a, b| Some([(a, 40), (b, 40), (500, 40), (0, 0)]);
        assert!(play(&mut w, &mut now, 100, cooling(2300, 600), h(640, 0)).is_empty(), "prise 2 vide");
        assert_eq!(play(&mut w, &mut now, 100, cooling(2300, 0), h(0, 0)), [Trouble::Fan(0), Trouble::Fan(2)]);
        // au démarrage suivant, un ventilateur bloqué est reconnu tout de suite
        let mut w = Watch { turning: w.turning, ..Default::default() };
        assert_eq!(play(&mut w, &mut now, 100, cooling(2300, 600), h(0, 0)), [Trouble::Fan(2)]);
        let mut w = Watch { turning: [true; FANS], ..Default::default() };
        assert!(play(&mut w, &mut now, 100, cooling(2300, 600), Some([(0, 10); 4])).is_empty(), "arrêt normal à faible puissance");
    }

    #[test]
    fn waking_up_restarts_the_delays() {
        let (mut w, mut now) = (Watch::default(), Instant::now());
        play(&mut w, &mut now, 10, cooling(2300, 600), None);
        play(&mut w, &mut now, 8, cooling(0, 600), None);
        now += Duration::from_secs(3600);
        assert!(play(&mut w, &mut now, 8, cooling(0, 600), None).is_empty());
        let hot = cooling(2300, 600).map(|c| CoolingStatus { emergency: true, ..c });
        assert_eq!(play(&mut w, &mut now, 2, hot, None), [Trouble::Hot]);
    }

    #[test]
    fn battery_tells_twice_per_discharge() {
        let mut told = 0;
        let mut run = |levels: &[u8], limit, playing| -> Vec<u8> { levels.iter().filter_map(|n| battery(*n, false, limit, playing, &mut told)).collect() };
        assert_eq!(run(&[40, 21, 20, 19, 22, 18, 11, 10, 9, 5], 20, false), [20, 10]);
        assert_eq!(run(&[90, 20, 15, 10, 9], 20, true), [10], "en jeu, seul le dernier avis passe");
        assert_eq!(run(&[90, 20, 15], 20, true), [0u8; 0]);
        assert_eq!(run(&[14], 20, false), [14], "l'avis arrive après le jeu");
        assert_eq!(run(&[90, 30, 10, 5, 1], 0, false), [0u8; 0]);
        assert_eq!(run(&[90, 30, 20, 10, 5], 10, false), [10]);
        assert_eq!(battery(8, true, 20, false, &mut told), None);
        assert_eq!((told, battery(8, false, 20, false, &mut told)), (0, Some(8)), "débranchée trop tôt");
    }
}
