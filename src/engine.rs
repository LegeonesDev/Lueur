//! Un thread calcule les images, un thread par appareil les envoie.
//! Un appareil lent ou débranché ne ralentit donc jamais les autres.

use crate::care::Care;
use crate::case_fans::CaseFans;
use crate::config::Config;
use crate::cooling::{CoolingConfig, CoolingStatus, Timed};
use crate::devices::{msi_gpu::NvGpu, openrgb, Driver, RgbDevice, Zone, DRIVERS};
use crate::effects::{self, Clock, Kind, Point};
use crate::history::{self, Cell, History};
use crate::keys::{self, KeysConfig};
use crate::journal;
use crate::play::{Play, Plays};
use crate::types::Rgb;
use crate::usage::Usage;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

pub const CANVAS: (f32, f32) = (290.0, 190.0);

const FRAME: Duration = Duration::from_millis(33);
const COOLING_PERIOD: Duration = Duration::from_secs(2);
const BATTERY_PERIOD: Duration = Duration::from_secs(300);
const COOLING_REAPPLY: Duration = Duration::from_secs(60);
/// Message de la passerelle quand elle est désactivée.
const OFF: &str = "désactivé";
/// Un trou plus long que ça = le PC sort de veille.
const SLEEP_GAP: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct SlotState {
    pub online: bool,
    pub message: String,
    pub zones: Arc<Vec<Zone>>,
    pub frame: Arc<Vec<Rgb>>,
    rev: u64,
    /// Images réellement envoyées depuis le démarrage.
    pub sent: u64,
    /// Charge en %, et si elle est en cours.
    pub battery: Option<(u8, bool)>,
}

pub struct Slot {
    pub driver: &'static Driver,
    state: Mutex<SlotState>,
    wake: Condvar,
}

impl Slot {
    pub fn state(&self) -> MutexGuard<'_, SlotState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[derive(Clone, Copy, Default)]
pub struct Sensors {
    pub cooling: Option<CoolingStatus>,
    pub gpu: Option<f32>,
    pub cpu: Option<f32>,
}

const HISTORY_STEP: Duration = Duration::from_secs(history::STEPS[0]);
/// Clignotement d'alerte de la souris : trois éclats.
const BLINK: Duration = Duration::from_millis(400);
const BLINKS: u32 = 3;
/// Pilote dont les touches peuvent avoir chacune leur couleur.
pub const KEYBOARD: &str = "keyboard";

/// Jeu en cours.
#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub pid: u32,
    pub path: String,
    /// « jeu.exe »
    pub name: String,
}

/// Affichage provisoire demandé par la fenêtre, jamais enregistré.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Focus {
    #[default]
    None,
    /// Seul cet élément (« appareil/zone ») reste allumé.
    Zone(String),
    /// Tout prend cette couleur, pour comparer les appareils.
    Color(Rgb),
}

pub struct Engine {
    focus: Mutex<Focus>,
    config: Mutex<Config>,
    pub slots: Vec<Slot>,
    sensors: Mutex<Sensors>,
    /// Ventilateurs branchés sur la carte mère.
    pub case: CaseFans,
    history: Mutex<History>,
    /// Suivi de l'encrassement.
    care: Mutex<Care>,
    /// Puissance imposée au radiateur pour l'instant.
    hold: Mutex<Option<u8>>,
    /// Pannes en cours, en clair.
    troubles: Mutex<Vec<String>>,
    blink: Mutex<Option<Instant>>,
    /// Tout passe au rouge jusque-là : panne grave.
    alarm: Mutex<Option<Instant>>,
    /// Refroidissement provisoire, et sa fin.
    timed: Mutex<Option<(Timed, Instant)>>,
    /// PC verrouillé ou inactif : lumières éteintes, sans toucher aux réglages.
    pub away: AtomicBool,
    game: Mutex<Option<Game>>,
    /// Bilan de la partie en cours, et ceux d'avant.
    play: Mutex<Option<Play>>,
    plays: Mutex<Plays>,
    usage: Mutex<Option<Usage>>,
    /// La petite vue est ouverte.
    pub viewing: AtomicBool,
    /// Une partie ou la petite vue a besoin de mesures fréquentes.
    pub measuring: AtomicBool,
    /// Derniers programmes passés au premier plan, le plus récent d'abord.
    recent: Mutex<Vec<String>>,
    cooling_rev: AtomicU64,
    /// Vrai quand la fenêtre est visible.
    pub watched: AtomicBool,
    quit: AtomicBool,
    dirty: Mutex<bool>,
    render_wake: Condvar,
}

impl Engine {
    pub fn start(config: Config) -> (Arc<Self>, Vec<JoinHandle<()>>) {
        let engine = Arc::new(Self {
            focus: Mutex::default(),
            config: Mutex::new(config),
            slots: DRIVERS
                .iter()
                .map(|driver| Slot { driver, state: Mutex::new(SlotState { message: "Recherche…".into(), ..Default::default() }), wake: Condvar::new() })
                .collect(),
            sensors: Mutex::default(),
            case: CaseFans::default(),
            history: Mutex::new(History::load()),
            care: Mutex::new(Care::load()),
            hold: Mutex::default(),
            troubles: Mutex::default(),
            blink: Mutex::default(),
            alarm: Mutex::default(),
            timed: Mutex::default(),
            away: AtomicBool::new(false),
            game: Mutex::default(),
            play: Mutex::default(),
            plays: Mutex::new(Plays::load()),
            usage: Mutex::default(),
            viewing: AtomicBool::new(false),
            measuring: AtomicBool::new(false),
            recent: Mutex::default(),
            cooling_rev: AtomicU64::new(1),
            watched: AtomicBool::new(false),
            quit: AtomicBool::new(false),
            dirty: Mutex::new(true),
            render_wake: Condvar::new(),
        });
        let mut threads: Vec<_> = (0..engine.slots.len())
            .map(|i| {
                let e = engine.clone();
                std::thread::spawn(move || e.device_loop(i))
            })
            .collect();
        let e = engine.clone();
        threads.push(std::thread::spawn(move || e.render_loop()));
        let e = engine.clone();
        threads.push(std::thread::spawn(move || e.case.run(&e)));
        (engine, threads)
    }

    pub fn config(&self) -> Config {
        self.config.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_focus(&self, focus: Focus) {
        *self.focus.lock().unwrap_or_else(|e| e.into_inner()) = focus;
        self.refresh();
    }

    /// Ce qu'il faut afficher : les réglages, plus l'élément mis en évidence.
    fn scene(&self) -> (Config, Option<String>) {
        let mut cfg = self.config();
        if self.alarmed() {
            (cfg.lights_on, cfg.brightness, cfg.keys.on) = (true, 1.0, false);
            (cfg.effect.kind, cfg.effect.color1, cfg.effect.speed) = (Kind::Breathing, Rgb::new(255, 0, 0), 1.0);
            cfg.devices.values_mut().for_each(|d| d.brightness = 1.0);
            return (cfg, None);
        }
        match self.focus.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            Focus::None => {
                cfg.lights_on &= !self.away.load(Relaxed);
                (cfg, None)
            }
            Focus::Zone(key) => (cfg, Some(key)),
            Focus::Color(c) => {
                (cfg.lights_on, cfg.brightness, cfg.keys.on) = (true, 1.0, false);
                (cfg.effect.kind, cfg.effect.color1) = (Kind::Solid, c);
                (cfg, None)
            }
        }
    }

    pub fn update(&self, change: impl FnOnce(&mut Config)) {
        let mut c = self.config.lock().unwrap_or_else(|e| e.into_inner());
        let cooling = c.cooling.clone();
        change(&mut c);
        let cooling_changed = c.cooling != cooling;
        drop(c);
        if cooling_changed {
            self.cooling_rev.fetch_add(1, Relaxed);
        }
        self.refresh();
    }

    /// Réglages de refroidissement, avec la puissance imposée du moment.
    fn cooling(&self) -> CoolingConfig {
        CoolingConfig { hold: *self.hold.lock().unwrap_or_else(|e| e.into_inner()), ..self.live().cooling }
    }

    /// Réglages réellement suivis : ceux de l'utilisateur, plus le mode provisoire.
    pub fn live(&self) -> Config {
        let mut c = self.config();
        if let Some((mode, _)) = self.timed().filter(|_| c.cooling.enabled) {
            c.cooling = c.cooling.during(mode);
        }
        c
    }

    /// Mode provisoire en cours, et le temps qu'il lui reste.
    pub fn timed(&self) -> Option<(Timed, Duration)> {
        let t = *self.timed.lock().unwrap_or_else(|e| e.into_inner());
        t.map(|(mode, end)| (mode, end.saturating_duration_since(Instant::now()))).filter(|t| !t.1.is_zero())
    }

    pub fn set_timed(&self, mode: Option<Timed>) {
        let new = mode.map(|m| (m, Instant::now() + Duration::from_secs(m.minutes() * 60)));
        let old = std::mem::replace(&mut *self.timed.lock().unwrap_or_else(|e| e.into_inner()), new);
        if old.is_some() || new.is_some() {
            self.cooling_rev.fetch_add(1, Relaxed);
            self.case.wake();
            journal::log(&mode.map_or("mode provisoire terminé".into(), |m| format!("mode provisoire : {m:?}, {} min", m.minutes())));
        }
    }

    /// Vrai une seule fois, quand le mode provisoire vient de finir.
    pub fn timed_out(&self) -> bool {
        let over = self.timed.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.1 <= Instant::now());
        if over {
            self.set_timed(None);
        }
        over
    }

    /// Met toutes les lumières au rouge pendant ce temps, même éteintes.
    pub fn alarm(&self, time: Duration) {
        *self.alarm.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + time);
        self.refresh();
    }

    fn alarmed(&self) -> bool {
        self.alarm.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|end| Instant::now() < end)
    }

    pub fn set_hold(&self, duty: Option<u8>) {
        *self.hold.lock().unwrap_or_else(|e| e.into_inner()) = duty;
        self.cooling_rev.fetch_add(1, Relaxed);
    }

    pub fn care<T>(&self, f: impl FnOnce(&mut Care) -> T) -> T {
        f(&mut self.care.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn sensors(&self) -> Sensors {
        *self.sensors.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn set_cpu(&self, t: Option<f32>) {
        self.sensors.lock().unwrap_or_else(|e| e.into_inner()).cpu = t;
    }

    pub fn playing(&self) -> Option<Game> {
        self.game.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_playing(&self, game: Option<Game>) {
        *self.game.lock().unwrap_or_else(|e| e.into_inner()) = game;
    }

    pub fn game(&self) -> Option<String> {
        self.playing().map(|g| g.name)
    }

    /// Partie en cours.
    pub fn play<T>(&self, f: impl FnOnce(&mut Option<Play>) -> T) -> T {
        f(&mut self.play.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// Parties gardées.
    pub fn plays<T>(&self, f: impl FnOnce(&mut Plays) -> T) -> T {
        f(&mut self.plays.lock().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn usage(&self) -> Option<Usage> {
        self.usage.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_usage(&self, usage: Option<Usage>) {
        *self.usage.lock().unwrap_or_else(|e| e.into_inner()) = usage;
    }

    pub fn recent_programs(&self) -> Vec<String> {
        self.recent.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn remember_program(&self, name: &str, keep: usize) {
        const WINDOWS: [&str; 7] = ["lueur.exe", "explorer.exe", "searchhost.exe", "shellexperiencehost.exe", "startmenuexperiencehost.exe", "lockapp.exe", "applicationframehost.exe"];
        if WINDOWS.contains(&name) {
            return;
        }
        let mut list = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        list.retain(|n| n != name);
        list.insert(0, name.into());
        list.truncate(keep);
    }

    /// `span` : rang dans `history::STEPS`.
    pub fn history(&self, span: usize) -> Vec<Cell> {
        self.history.lock().unwrap_or_else(|e| e.into_inner()).span(span)
    }

    fn record(&self) {
        let (s, now) = (self.sensors(), history::now());
        let mut h = self.history.lock().unwrap_or_else(|e| e.into_inner());
        h.add(now, [s.cooling.map(|c| c.liquid), s.gpu, s.cpu]);
        let text = h.due(now);
        drop(h);
        if let Some(text) = text {
            // l'écriture ne doit pas faire attendre l'animation
            std::thread::spawn(move || history::write(&text));
        }
    }

    pub fn save_history(&self) {
        let text = self.history.lock().unwrap_or_else(|e| e.into_inner()).text();
        text.iter().for_each(|t| history::write(t));
        self.care(|c| c.save());
    }

    pub fn troubles(&self) -> Vec<String> {
        self.troubles.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_troubles(&self, list: Vec<String>) {
        *self.troubles.lock().unwrap_or_else(|e| e.into_inner()) = list;
    }

    /// Charge de la souris en %, et si elle est en cours.
    pub fn battery(&self) -> Option<(u8, bool)> {
        self.slots.iter().find_map(|s| s.state().battery)
    }

    /// Fait clignoter la souris en rouge, même lumières éteintes.
    pub fn blink(&self) {
        *self.blink.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        self.refresh();
    }

    /// `Some(vrai)` pendant un éclat, `Some(faux)` entre deux.
    fn blinking(&self) -> Option<bool> {
        let mut at = self.blink.lock().unwrap_or_else(|e| e.into_inner());
        let n = (at.as_ref()?.elapsed().as_millis() / BLINK.as_millis()) as u32;
        if n >= BLINKS * 2 {
            *at = None;
        }
        at.map(|_| n % 2 == 0)
    }

    pub fn refresh(&self) {
        *self.dirty.lock().unwrap_or_else(|e| e.into_inner()) = true;
        self.render_wake.notify_all();
    }

    /// Renvoie les images même si elles n'ont pas changé (équilibre modifié).
    pub fn resend(&self) {
        for slot in &self.slots {
            slot.state().rev += 1;
            slot.wake.notify_all();
        }
    }

    pub fn quitting(&self) -> bool {
        self.quit.load(Relaxed)
    }

    pub fn stop(&self) {
        self.quit.store(true, Relaxed);
        self.case.wake();
        self.refresh();
        self.slots.iter().for_each(|s| s.wake.notify_all());
    }

    fn render_loop(&self) {
        let nv = NvGpu::first().ok();
        let (mut phase, mut last) = (0.0f64, Instant::now());
        let (mut gpu_read, mut recorded) = (None::<Instant>, None::<Instant>);
        while !self.quit.load(Relaxed) {
            let started = Instant::now();
            let (cfg, only) = self.scene();
            phase += started.duration_since(last).as_secs_f64().min(0.25) * cfg.effect.rate();
            last = started;

            let uses_heat = cfg.effect.kind == Kind::Temperature || self.case.needed(cfg.airflow.control);
            let every = if uses_heat || self.watched.load(Relaxed) || self.measuring.load(Relaxed) { Duration::from_secs(1) } else { HISTORY_STEP };
            if gpu_read.is_none_or(|t| t.elapsed() >= every) {
                let t = nv.as_ref().and_then(NvGpu::temperature);
                self.sensors.lock().unwrap_or_else(|e| e.into_inner()).gpu = t;
                gpu_read = Some(started);
            }
            if recorded.is_none_or(|t| t.elapsed() >= HISTORY_STEP) {
                recorded = Some(started);
                self.record();
            }
            let clock = Clock { phase, heat: heat(self.sensors()) };
            let (mut any, blink) = (false, self.blinking());
            for slot in &self.slots {
                any |= self.render_slot(slot, &cfg, only.as_deref(), clock, blink.filter(|_| slot.driver.id == "mouse"));
            }

            // clavier seul, sans effet : rien ne bouge
            let still = cfg.keys.only_keyboard() && !cfg.keys.effect;
            let animated = blink.is_some() || (any && cfg.lights_on && !still && effects::info(cfg.effect.kind).speed);
            let wait = if animated { FRAME.saturating_sub(started.elapsed()) } else { Duration::from_millis(1000) };
            let mut dirty = self.dirty.lock().unwrap_or_else(|e| e.into_inner());
            if !*dirty && !wait.is_zero() {
                dirty = self.render_wake.wait_timeout(dirty, wait).unwrap_or_else(|e| e.into_inner()).0;
            }
            *dirty = false;
        }
    }

    fn render_slot(&self, slot: &Slot, cfg: &Config, only: Option<&str>, clock: Clock, blink: Option<bool>) -> bool {
        let id = slot.driver.id;
        let dc = cfg.device(id);
        let (online, zones) = {
            let s = slot.state();
            (s.online, s.zones.clone())
        };
        if !online || !dc.enabled {
            return false;
        }
        let level = level(cfg, id);
        let keys = cfg.keys.on.then_some(&cfg.keys).filter(|_| id == KEYBOARD);
        let mut frame = Vec::with_capacity(zones.iter().map(|z| z.leds.len()).sum());
        for zone in zones.iter() {
            let [x, y, w, h] = zone_rect(cfg, id, zone);
            let hidden = zone_hidden(cfg, id, zone);
            let chosen = only.map(|key| key.split_once('/') == Some((id, zone.id.as_str())));
            let board = if keys.is_some() { keys::board(zone.leds.len()) } else { vec![] };
            for (i, led) in zone.leds.iter().enumerate() {
                let seed = frame.len() as u32 ^ (id.len() as u32) << 16;
                let p = Point { u: (x + led[0] * w) / CANVAS.0, v: (y + led[1] * h) / CANVAS.0, seed };
                frame.push(match chosen {
                    _ if hidden => Rgb::BLACK,
                    Some(false) => Rgb::BLACK,
                    // lumières éteintes : du blanc, pour quand même le repérer
                    Some(true) if level <= 0.0 => Rgb::new(255, 255, 255),
                    _ => match keys.zip(board.get(i)) {
                        Some((k, key)) => key_color(k, key.id, || effects::sample(&cfg.effect, p, clock)).scale(level),
                        None => effects::sample(&cfg.effect, p, clock).scale(level),
                    },
                });
            }
        }
        if let Some(on) = blink {
            frame.fill(if on { Rgb::new(255, 0, 0) } else { Rgb::BLACK });
        }
        let mut s = slot.state();
        if *s.frame != frame && s.zones.len() == zones.len() {
            s.frame = Arc::new(frame);
            s.rev += 1;
            slot.wake.notify_all();
        }
        true
    }

    /// Sans zones, celles déjà connues restent : le plan ne se vide pas à chaque coupure.
    fn set_status(&self, slot: &Slot, online: bool, message: String, zones: Option<Vec<Zone>>) {
        let mut s = slot.state();
        s.online = online;
        s.message = message;
        if let Some(zones) = zones {
            s.zones = Arc::new(zones);
        }
        s.frame = Arc::new(vec![]);
        drop(s);
        self.refresh();
    }

    fn sleep(&self, slot: &Slot, d: Duration) {
        let s = slot.state();
        if !self.quit.load(Relaxed) {
            drop(slot.wake.wait_timeout(s, d));
        }
    }

    /// La passerelle OpenRGB ne sert que si l'utilisateur l'a activée.
    fn wanted(&self, slot: &Slot) -> bool {
        slot.driver.id != openrgb::ID || self.config().openrgb
    }

    fn device_loop(&self, index: usize) {
        let slot = &self.slots[index];
        let mut failures = 0u32;
        while !self.quit.load(Relaxed) {
            if !self.wanted(slot) {
                if slot.state().message != OFF {
                    openrgb::stop();
                    self.set_status(slot, false, OFF.into(), Some(vec![]));
                }
                failures = 0;
                self.sleep(slot, Duration::from_secs(1));
                continue;
            }
            match (slot.driver.open)() {
                Ok(mut dev) => {
                    self.set_status(slot, true, dev.details(), Some(dev.zones()));
                    let began = Instant::now();
                    let end = self.drive(slot, dev.as_mut());
                    if self.quit.load(Relaxed) {
                        // un calibrage coupé net ne doit pas laisser le radiateur à sa puissance
                        if slot.driver.id == "hydro" && self.case.state().sweep.is_some() {
                            let _ = dev.cooling(&self.config().cooling, true);
                        }
                        dev.release();
                        return;
                    }
                    if began.elapsed() > Duration::from_secs(30) {
                        failures = 0;
                    }
                    if let Err(e) = end {
                        if failures == 0 {
                            journal::log(&format!("{} : {e:#}", slot.driver.name));
                        }
                        self.set_status(slot, false, format!("{e:#}"), None);
                    }
                }
                Err(e) => {
                    let msg = format!("{e:#}");
                    if slot.state().message != msg {
                        self.set_status(slot, false, msg, None);
                    }
                }
            }
            if slot.driver.id == "hydro" {
                self.sensors.lock().unwrap_or_else(|e| e.into_inner()).cooling = None;
            }
            failures += 1;
            // 1 s, 2 s, 4 s puis 8 s entre deux tentatives
            self.sleep(slot, Duration::from_secs(1 << (failures.clamp(1, 4) - 1)));
        }
    }

    /// Envoie les images jusqu'à une erreur, une sortie de veille ou l'arrêt.
    fn drive(&self, slot: &Slot, dev: &mut dyn RgbDevice) -> anyhow::Result<()> {
        let is_hydro = slot.driver.id == "hydro";
        let (mut sent_rev, mut sent_at) = (0, None::<Instant>);
        let (mut cooled_at, mut applied_at, mut applied_rev) = (None::<Instant>, Instant::now(), 0);
        let mut last_loop = Instant::now();
        let mut was_enabled = true;
        let mut battery_at = None::<Instant>;
        while !self.quit.load(Relaxed) {
            if last_loop.elapsed() > SLEEP_GAP || !self.wanted(slot) {
                return Ok(());
            }
            last_loop = Instant::now();

            if is_hydro && cooled_at.is_none_or(|t| t.elapsed() >= COOLING_PERIOD) {
                let rev = self.cooling_rev.load(Relaxed);
                let apply = rev != applied_rev || applied_at.elapsed() > COOLING_REAPPLY;
                let status = dev.cooling(&self.cooling(), apply)?;
                if apply {
                    (applied_rev, applied_at) = (rev, Instant::now());
                }
                self.sensors.lock().unwrap_or_else(|e| e.into_inner()).cooling = status;
                cooled_at = Some(Instant::now());
            }

            let away = self.away.load(Relaxed);
            if !away && battery_at.is_none_or(|t| t.elapsed() > BATTERY_PERIOD) {
                battery_at = Some(Instant::now());
                if let Some(b) = dev.battery() {
                    slot.state().battery = Some(b);
                }
            }

            let enabled = self.config().device(slot.driver.id).enabled;
            if was_enabled && !enabled {
                dev.release();
                return self.wait_enabled(slot, dev);
            }
            was_enabled = enabled;

            if enabled && !away {
                dev.dpi(self.config().dpi())?;
            }

            // en veille, on ne réveille pas la souris pour lui redire de rester éteinte
            let every = if away && slot.driver.id == "mouse" { BATTERY_PERIOD } else { dev.refresh_interval() };
            let s = slot.state();
            let due = !s.frame.is_empty() && (s.rev != sent_rev || sent_at.is_none_or(|t| t.elapsed() >= every));
            if due {
                let (frame, rev) = (s.frame.clone(), s.rev);
                drop(s);
                let start = Instant::now();
                let (cfg, only) = self.scene();
                let hidden = only.is_some_and(|key| key.split('/').next() != Some(slot.driver.id));
                let level = if hidden { 0.0 } else { level(&cfg, slot.driver.id) };
                dev.locks(!cfg.keys.on || cfg.keys.locks)?;
                let gain = cfg.gain(slot.driver);
                if !dev.native(&cfg.effect, level)? {
                    let leds: Vec<Rgb> = frame.iter().map(|c| c.to_led().balance(gain)).collect();
                    dev.write(&leds)?;
                }
                (sent_rev, sent_at) = (rev, Some(start));
                slot.state().sent += 1;
                std::thread::sleep(dev.frame_interval().saturating_sub(start.elapsed()));
            } else {
                drop(slot.wake.wait_timeout(s, Duration::from_millis(500)));
            }
        }
        Ok(())
    }

    /// Éclairage désactivé pour cet appareil ; le refroidissement continue.
    fn wait_enabled(&self, slot: &Slot, dev: &mut dyn RgbDevice) -> anyhow::Result<()> {
        let (mut rev_done, mut at) = (0, Instant::now());
        while !self.quit.load(Relaxed) && self.wanted(slot) && !self.config().device(slot.driver.id).enabled {
            if slot.driver.id == "hydro" {
                let rev = self.cooling_rev.load(Relaxed);
                let apply = rev != rev_done || at.elapsed() > COOLING_REAPPLY;
                let status = dev.cooling(&self.cooling(), apply)?;
                if apply {
                    (rev_done, at) = (rev, Instant::now());
                }
                self.sensors.lock().unwrap_or_else(|e| e.into_inner()).cooling = status;
            }
            self.sleep(slot, COOLING_PERIOD);
        }
        Ok(())
    }
}

/// Luminosité de cet appareil, de 0 à 1.
fn level(cfg: &Config, id: &str) -> f32 {
    let base = match id {
        _ if !cfg.lights_on => 0.0,
        KEYBOARD if cfg.keys.on => cfg.keys.level,
        _ if cfg.keys.only_keyboard() => 0.0,
        _ => cfg.brightness,
    };
    base * cfg.device(id).brightness
}

fn key_color(k: &KeysConfig, id: u16, effect: impl FnOnce() -> Rgb) -> Rgb {
    k.colors.get(&id).copied().unwrap_or_else(|| if k.effect { effect() } else { Rgb::BLACK })
}

pub fn zone_name(cfg: &Config, device: &str, zone: &Zone) -> String {
    cfg.names.get(&format!("{device}/{}", zone.id)).cloned().unwrap_or_else(|| if device == openrgb::ID { zone.name.clone() } else { crate::lang::show(&zone.name) })
}

pub fn zone_hidden(cfg: &Config, device: &str, zone: &Zone) -> bool {
    cfg.hidden.contains(&format!("{device}/{}", zone.id))
}

pub fn zone_rect(cfg: &Config, device: &str, zone: &Zone) -> [f32; 4] {
    cfg.layout.get(&format!("{device}/{}", zone.id)).copied().unwrap_or(zone.default_rect)
}

/// Le plus chaud : liquide (25-45 °C), GPU (35-80 °C) ou processeur (45-85 °C).
fn heat(s: Sensors) -> f32 {
    let liquid = s.cooling.map_or(0.0, |c| (c.liquid - 25.0) / 20.0);
    let gpu = s.gpu.map_or(0.0, |t| (t - 35.0) / 45.0);
    let cpu = s.cpu.map_or(0.0, |t| (t - 45.0) / 40.0);
    liquid.max(gpu).max(cpu).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_can_stay_lit_alone() {
        let mut c = Config { brightness: 0.5, ..Default::default() };
        assert_eq!((level(&c, KEYBOARD), level(&c, "ram")), (0.5, 0.5));
        (c.keys.on, c.keys.level) = (true, 0.2);
        assert_eq!((level(&c, KEYBOARD), level(&c, "ram")), (0.2, 0.5));
        c.keys.alone = true;
        assert_eq!((level(&c, KEYBOARD), level(&c, "ram")), (0.2, 0.0));
        c.lights_on = false;
        assert_eq!(level(&c, KEYBOARD), 0.0);
        let red = Rgb::new(255, 0, 0);
        c.keys.paint([0x10], Some(red));
        assert_eq!((key_color(&c.keys, 0x10, || Rgb::BLACK), key_color(&c.keys, 0x11, || red)), (red, Rgb::BLACK));
        c.keys.effect = true;
        assert_eq!(key_color(&c.keys, 0x11, || red), red);
    }
}
