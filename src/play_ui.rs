//! Page « Parties » : les bilans, et la petite vue à garder sur un autre écran.

use crate::airflow_ui::sync;
use crate::engine::Engine;
use crate::lang::{self, decimal, percent, pick};
use crate::play::{self, duration, Change, Play, Stat};
use crate::ui::{push_status_text, App, HeatItem, PlayItem, SmallView, UseItem};
use crate::{journal, system, t, tray};
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

/// Titre de la petite vue, pour la retrouver.
const VIEW: &str = "Lueur, petite vue";
/// Taille d'origine, et distance au coin de l'écran.
const SIZE: (i32, i32) = (460, 270);
const MARGIN: i32 = 24;
/// Temps que met Windows à montrer une fenêtre neuve.
const SETTLE: Duration = Duration::from_millis(300);
/// Avant une minute, un verdict ne voudrait rien dire.
const EARLY: u32 = 30;

/// « 74 % » et « 60 °C » ne se coupent pas en fin de ligne.
fn tied(text: &str) -> SharedString {
    text.replace(" %", "\u{a0}%").replace(" °C", "\u{a0}°C").into()
}

fn day(at: u64) -> String {
    let t = system::local_time(at);
    if lang::en() { format!("{:02}-{:02} {:02}:{:02}", t[1], t[3], t[4], t[5]) } else { format!("{:02}/{:02} à {:02}:{:02}", t[3], t[1], t[4], t[5]) }
}

/// Parties à montrer : celle en cours d'abord. Vrai pour elle.
fn listed(engine: &Engine) -> Vec<(Play, bool)> {
    let now = engine.play(|p| p.clone()).filter(|p| p.count > 0);
    let start = now.as_ref().map(|p| p.start);
    let before = engine.plays(|p| p.list().to_vec()).into_iter().filter(|p| Some(p.start) != start).map(|p| (p, false));
    now.map(|p| (p, true)).into_iter().chain(before).collect()
}

/// Ce que le jeu utilise, du plus au moins.
fn uses(p: &Play) -> Vec<UseItem> {
    let main = p.main_limit();
    let size = |s: &Stat, total: f32| s.mean().map_or(String::new(), |m| t!("{} Go sur {:.0}", "{} of {:.0} GB", decimal(m * total / 100.0), total));
    let memory = p.game_memory.max().map_or_else(|| size(&p.memory, p.memory_size), |g| t!("{}, dont {} pour le jeu", "{}, {} for the game", size(&p.memory, p.memory_size), decimal(g)));
    let rows = [
        (pick("Carte graphique", "Graphics card"), &p.card, String::new(), main == play::Limit::Card),
        (pick("Processeur, cœur du jeu", "Processor, game's core"), &p.thread, pick("Le plus chargé", "The busiest one").into(), main == play::Limit::Processor),
        (pick("Processeur entier", "Whole processor"), &p.processor, String::new(), false),
        (pick("Mémoire", "Memory"), &p.memory, memory, main == play::Limit::Memory),
        (pick("Mémoire de la carte", "Card memory"), &p.card_memory, size(&p.card_memory, p.card_memory_size), false),
        (pick("Disque du jeu", "Game's disk"), &p.disk, if p.mechanical { pick("Disque dur", "Hard drive") } else { "SSD" }.into(), main == play::Limit::Disk),
    ];
    let mut items: Vec<UseItem> = rows
        .into_iter()
        .filter_map(|(name, s, note, limit)| {
            let (mean, max) = (s.mean()?, s.max()?);
            Some(UseItem { name: name.into(), mean, max, value: percent(mean.round()).into(), note: note.into(), limit })
        })
        .collect();
    items.sort_by(|a, b| b.mean.total_cmp(&a.mean));
    items
}

fn heats(p: &Play) -> Vec<HeatItem> {
    let row = |name: &str, s: &Stat, unit: &str| {
        let value = s.mean().map_or("–".into(), |m| format!("{m:.0}{unit}"));
        let note = s.max().map_or(String::new(), |m| t!("{m:.0}{unit} au plus", "{m:.0}{unit} at most"));
        HeatItem { name: name.into(), value: value.into(), note: note.into(), load: -1.0 }
    };
    vec![
        row(pick("Carte graphique", "Graphics card"), &p.card_heat, " °C"),
        row(pick("Processeur", "Processor"), &p.processor_heat, " °C"),
        row(pick("Liquide", "Coolant"), &p.liquid, " °C"),
        row(pick("Radiateur", "Radiator"), &p.fans, pick(" %", "%")),
    ]
}

fn compared(change: Option<Change>) -> String {
    let Some((n, gaps)) = change else { return String::new() };
    let names = pick([("carte graphique", " °C"), ("processeur", " °C"), ("liquide", " °C"), ("ventilateurs", " %")], [("graphics card", " °C"), ("processor", " °C"), ("coolant", " °C"), ("fans", "%")]);
    let parts: Vec<String> = names.iter().zip(gaps).filter_map(|((name, unit), g)| g.map(|g| (name, unit, g.round() as i32))).map(|(name, unit, g)| format!("{name} {g:+}{unit}").replace("+0", "±0")).collect();
    if parts.is_empty() {
        return String::new();
    }
    let who = if n == 1 { t!("ta partie d'avant", "your previous session") } else { t!("tes {n} parties d'avant", "your {n} previous sessions") };
    t!("Par rapport à {who} : {}.", "Compared with {who}: {}.", parts.join(", "))
}

fn beside(p: &Play) -> String {
    let list: Vec<String> = p
        .beside()
        .into_iter()
        .take(4)
        .map(|b| t!("{} ({:.0} % du processeur, {} Go)", "{} ({:.0}% of the processor, {} GB)", b.name, b.processor(p), decimal(b.memory)))
        .collect();
    if list.is_empty() { String::new() } else { t!("À côté du jeu : {}.", "Alongside the game: {}.", list.join(", ")) }
}

/// Tracé dans une boîte de 100 de haut et `100 * ratio` de large.
fn path(p: &Play, series: usize, ratio: f32) -> String {
    let last = p.curve.len().saturating_sub(1).max(1) as f32;
    let point = |(i, c): (usize, &[u8; 3])| format!("{} {:.2} {:.2} ", if i == 0 { "M" } else { "L" }, 100.0 * ratio * i as f32 / last, 100.0 - c[series.min(2)] as f32);
    p.curve.iter().enumerate().map(point).collect()
}

fn read(p: &Play, x: f32) -> String {
    let i = (x.clamp(0.0, 1.0) * p.curve.len().saturating_sub(1) as f32).round() as usize;
    let Some(c) = p.curve.get(i) else { return String::new() };
    let at = duration((p.seconds() as f32 * x.clamp(0.0, 1.0)) as u64);
    t!("À {at} : carte {} %, cœur du jeu {} %, disque {} %", "At {at}: card {}%, game's core {}%, disk {}%", c[0], c[1], c[2])
}

/// Remplit la page avec la partie choisie.
pub fn push(app: &App, engine: &Engine) {
    let list = listed(engine);
    let chosen = (app.get_play_chosen().max(0) as usize).min(list.len().saturating_sub(1));
    app.set_play_chosen(chosen as i32);
    let items = list.iter().map(|(p, live)| PlayItem {
        name: p.name.clone().into(),
        when: if *live { t!("En cours · {}", "Now · {}", duration(p.seconds())) } else { format!("{} · {}", day(p.start), duration(p.seconds())) }.into(),
        limit: p.main_limit().name().into(),
        live: *live,
    });
    sync(app.get_plays(), items.collect(), |m| app.set_plays(m));
    let Some((p, live)) = list.get(chosen) else { return };
    let early = *live && p.count < EARLY;
    let (title, text) = if early { (pick("Mesure en cours", "Measuring"), t!("Le verdict arrive après une minute de jeu.", "The verdict comes after one minute of play.")) } else { p.verdict() };
    app.set_play_title(title.into());
    app.set_play_text(tied(&text));
    app.set_play_compare(tied(&compared(engine.plays(|all| all.change(p)).filter(|_| !early))));
    app.set_play_beside(tied(&beside(p)));
    app.set_play_length(duration(p.seconds()).into());
    app.set_play_live(*live);
    sync(app.get_play_uses(), uses(p), |m| app.set_play_uses(m));
    sync(app.get_play_heats(), heats(p), |m| app.set_play_heats(m));
    sync(app.get_play_tips(), p.tips().iter().filter(|_| !early).map(|t| tied(t)).collect(), |m| app.set_play_tips(m));
    app.set_play_rev(app.get_play_rev().wrapping_add(1));
}

/// La petite vue. Windows l'affiche et la cache sans jamais l'activer : un jeu en plein
/// écran perdrait la main et se réduirait.
struct View {
    app: slint::Weak<App>,
    engine: Arc<Engine>,
    window: RefCell<Option<SmallView>>,
    /// Créée et cachée pour de bon.
    ready: Cell<bool>,
    timer: Timer,
    /// Ouverte par un jeu : elle se referme avec lui.
    auto: Cell<bool>,
}

impl View {
    /// Crée la fenêtre, cachée. À faire hors d'un jeu si possible.
    fn prepare(self: &Rc<Self>) -> bool {
        if self.window.borrow().is_some() {
            return true;
        }
        let Ok(w) = SmallView::new() else { return false };
        w.set_window_title(VIEW.into());
        w.set_app_icon(self.app.unwrap().get_app_icon());
        w.set_heats(ModelRc::new(VecModel::default()));
        w.on_grabbed(|| system::drag(VIEW));
        let v = Rc::downgrade(self);
        w.on_closed(move || v.upgrade().iter().for_each(|v| v.close()));
        w.window().set_position(slint::PhysicalPosition::new(-32000, -32000));
        if let Err(e) = w.show() {
            journal::log(&format!("petite vue : {e}"));
            return false;
        }
        system::make_quiet(VIEW);
        *self.window.borrow_mut() = Some(w);
        // la fenêtre n'est vraiment affichée qu'un peu plus tard : on la recache
        let v = Rc::downgrade(self);
        Timer::single_shot(SETTLE, move || {
            system::make_quiet(VIEW);
            v.upgrade().iter().for_each(|v| v.ready.set(true));
        });
        true
    }

    /// Sa dernière place, sinon le coin d'un autre écran, sinon celui de l'écran principal.
    fn place(&self) -> [i32; 4] {
        if let Some(r) = self.engine.config().play.view.filter(|r| r[2] > 100 && r[3] > 60 && system::on_screen(r[0] + r[2] / 2, r[1] + 20)) {
            return r;
        }
        let k = self.app.unwrap().window().scale_factor();
        let (w, h) = ((SIZE.0 as f32 * k) as i32, (SIZE.1 as f32 * k) as i32);
        match system::other_screen() {
            Some(a) => [a[0] + MARGIN, a[1] + MARGIN, w, h],
            None => {
                let a = system::work_area(0, 0);
                [a[2] - w - MARGIN, a[3] - h - MARGIN, w, h]
            }
        }
    }

    fn open(self: &Rc<Self>, auto: bool) {
        if self.timer.running() || !self.prepare() {
            return;
        }
        if !self.ready.get() {
            let v = Rc::downgrade(self);
            return Timer::single_shot(SETTLE * 2, move || v.upgrade().iter().for_each(|v| v.open(auto)));
        }
        let place = self.place();
        // d'elle-même, elle ne se pose jamais par-dessus le jeu
        if auto && system::on_main_screen(place[0] + place[2] / 2, place[1] + 20) {
            return;
        }
        self.auto.set(auto);
        self.engine.viewing.store(true, Relaxed);
        self.push();
        system::show_quietly(VIEW, place);
        let v = Rc::downgrade(self);
        self.timer.start(TimerMode::Repeated, Duration::from_secs(1), move || {
            if let Some(v) = v.upgrade() {
                v.push();
                v.remember();
            }
        });
        self.opened(true);
    }

    fn close(&self) {
        if !self.timer.running() {
            return;
        }
        self.remember();
        self.timer.stop();
        system::hide(VIEW);
        self.engine.viewing.store(false, Relaxed);
        self.opened(false);
    }

    fn opened(&self, on: bool) {
        self.app.unwrap().set_view_open(on);
        tray::sync_view(on);
    }

    fn remember(&self) {
        let place = system::window_rect(VIEW).filter(|r| system::on_screen(r[0] + r[2] / 2, r[1] + 20));
        if place.is_some() && place != self.engine.config().play.view {
            self.engine.update(|c| c.play.view = place);
            let _ = self.engine.config().save();
        }
    }

    fn push(&self) {
        let (app, window) = (self.app.unwrap(), self.window.borrow());
        let Some(w) = window.as_ref() else { return };
        push_status_text(&app, &self.engine);
        let (s, u) = (self.engine.sensors(), self.engine.usage().unwrap_or_default());
        let play = self.engine.play(|p| p.as_ref().map(|p| (p.name.clone(), p.seconds())));
        let t = system::local_time(crate::history::now());
        w.set_clock(format!("{:02}:{:02}", t[4], t[5]).into());
        w.set_game(play.as_ref().map_or_else(|| "Lueur".into(), |p| p.0.clone()).into());
        w.set_length(play.as_ref().map_or(String::new(), |p| duration(p.1)).into());
        w.set_limit(match self.engine.usage().filter(|_| play.is_some()).map(|u| play::limit(&u)) {
            Some(play::Limit::Nothing) => pick("Rien ne bloque", "Nothing holds it back").into(),
            Some(l) => t!("Limité par : {}", "Limited by: {}", l.name().to_lowercase()),
            None => String::new(),
        }.into());
        let heat = |name: &str, t: Option<f32>, load: Option<f32>, note: String| HeatItem {
            name: name.into(),
            value: t.map_or("–".into(), |t| format!("{t:.0}°")).into(),
            note: note.into(),
            load: load.unwrap_or(-1.0),
        };
        let used = |v: Option<f32>| v.map_or(String::new(), |v| percent(v.round()));
        let radiator = s.cooling.map(|c| c.fans[0].1 as f32);
        sync(w.get_heats(), vec![
            heat(pick("Carte graphique", "Graphics card"), s.gpu, u.card, used(u.card)),
            heat(pick("Processeur", "Processor"), s.cpu, u.processor, used(u.processor)),
            heat(pick("Liquide", "Coolant"), s.cooling.map(|c| c.liquid), radiator, radiator.map_or(String::new(), |r| t!("ventilos {r:.0} %", "fans {r:.0}%"))),
        ], |m| w.set_heats(m));
        w.set_memory(u.memory.map_or(-1.0, |(a, b)| 100.0 * a / b));
        w.set_memory_text(u.memory.map_or(String::new(), |(a, b)| t!("{} Go sur {b:.0}", "{} of {b:.0} GB", decimal(a))).into());
        let c = self.engine.config();
        let mut foot = vec![if c.last.is_empty() { String::new() } else { t!("Profil {}", "Profile {}", c.last) }];
        foot.push(s.cooling.map_or(String::new(), |c| t!("pompe {} tr/min", "pump {} rpm", c.pump.0)));
        foot.push(self.engine.battery().map_or(String::new(), |b| t!("souris {} %", "mouse {}%", b.0)));
        w.set_foot(foot.into_iter().filter(|f| !f.is_empty()).collect::<Vec<_>>().join("  ·  ").into());
        w.set_trouble(self.engine.troubles().first().cloned().unwrap_or_default().into());
    }
}

/// `changed` redessine la fenêtre et enregistre.
pub fn wire(app: &App, engine: &Arc<Engine>, changed: impl Fn() + Clone + 'static) {
    app.set_plays(ModelRc::new(VecModel::default()));
    app.set_play_uses(ModelRc::new(VecModel::default()));
    app.set_play_heats(ModelRc::new(VecModel::default()));
    app.set_play_tips(ModelRc::new(VecModel::default()));
    let view = Rc::new(View { app: app.as_weak(), engine: engine.clone(), window: RefCell::default(), ready: false.into(), timer: Timer::default(), auto: false.into() });
    if engine.config().play.auto_view {
        // dès maintenant : la créer pendant le lancement d'un jeu le ferait ramer
        let v = view.clone();
        Timer::single_shot(Duration::from_secs(2), move || {
            v.prepare();
        });
    }
    let v = view.clone();
    app.on_view_toggled(move || if v.timer.running() { v.close() } else { v.open(false) });
    let (v, e) = (view.clone(), engine.clone());
    app.on_game_changed(move |on| {
        if on && e.config().play.auto_view {
            v.open(true);
        } else if !on && v.auto.get() {
            v.close();
        }
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_play_picked(move |i| {
        let a = weak.unwrap();
        a.set_play_chosen(i);
        push(&a, &e);
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_play_removed(move || {
        let a = weak.unwrap();
        if let Some((p, false)) = listed(&e).get(a.get_play_chosen().max(0) as usize) {
            e.plays(|all| {
                all.remove(p.start);
                all.save();
            });
        }
        push(&a, &e);
    });
    let chosen = |e: &Engine, i: i32| listed(e).into_iter().nth(i.max(0) as usize).map(|p| p.0);
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_play_path(move |series, _, ratio| chosen(&e, weak.unwrap().get_play_chosen()).map_or(String::new(), |p| path(&p, series as usize, ratio)).into());
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_play_at(move |x, _| chosen(&e, weak.unwrap().get_play_chosen()).map_or(String::new(), |p| read(&p, x)).into());
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_play_changed(move || {
        let a = weak.unwrap();
        e.update(|c| (c.play.on, c.play.notify, c.play.auto_view) = (a.get_play_on(), a.get_play_notify(), a.get_play_auto_view()));
        if a.get_play_auto_view() {
            view.prepare();
        }
        changed();
    });
}

pub fn push_config(app: &App, engine: &Engine) {
    let c = engine.config().play;
    app.set_play_on(c.on);
    app.set_play_notify(c.notify);
    app.set_play_auto_view(c.auto_view);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::Sensors;
    use crate::usage::Usage;

    #[test]
    fn the_page_says_it_in_words() {
        assert_eq!(compared(Some((1, [Some(3.2), Some(-1.6), None, Some(0.1)]))), "Par rapport à ta partie d'avant : carte graphique +3 °C, processeur -2 °C, ventilateurs ±0 %.");
        assert!(compared(None).is_empty() && compared(Some((2, [None; 4]))).is_empty());
        let mut p = Play::new("jeu.exe", 1);
        let u = Usage { card: Some(40.0), thread: Some(95.0), memory: Some((16.0, 32.0)), game_memory: Some(8.25), ..Default::default() };
        p.add(&u, &Sensors { gpu: Some(60.0), ..Default::default() });
        p.add(&u, &Sensors { gpu: Some(70.0), ..Default::default() });
        let rows = uses(&p);
        assert_eq!(rows.iter().map(|r| r.mean).collect::<Vec<_>>(), [95.0, 50.0, 40.0]);
        assert!(rows[0].limit && !rows[1].limit);
        assert_eq!(rows[1].note.as_str(), "16,0 Go sur 32, dont 8,2 pour le jeu");
        assert_eq!((heats(&p)[0].value.as_str(), heats(&p)[0].note.as_str(), heats(&p)[1].value.as_str()), ("65 °C", "70 °C au plus", "–"));
        assert_eq!(path(&p, 0, 1.0), "M 0.00 60.00 L 100.00 60.00 ");
        assert!(read(&p, 1.0).ends_with("carte 40 %, cœur du jeu 95 %, disque 0 %"));
        assert!(path(&Play::default(), 0, 1.0).is_empty() && read(&Play::default(), 0.5).is_empty());
    }
}
