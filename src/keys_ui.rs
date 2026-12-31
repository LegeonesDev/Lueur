//! Page « Clavier » : peindre les touches, et le mode provisoire du refroidissement.

use crate::airflow_ui::sync;
use crate::cooling::Timed;
use crate::engine::{Engine, KEYBOARD};
use crate::keys::{self, Group, Key, BOARD, GROUPS, PRESETS};
use crate::t;
use crate::types::Rgb;
use crate::ui::{color, look, rgb, App, KeyItem, PROFILES_PAGE};
use slint::{Color, ComponentHandle, ModelRc, Timer, VecModel};
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Touches du clavier branché, dans l'ordre des LED.
fn board(engine: &Engine) -> Vec<Key> {
    let slot = engine.slots.iter().find(|s| s.driver.id == KEYBOARD);
    keys::board(slot.map_or(0, |s| s.state().zones.iter().map(|z| z.leds.len()).sum()))
}

pub fn push(app: &App, engine: &Engine) {
    let (c, board) = (engine.config(), board(engine));
    let k = &c.keys;
    app.set_has_keyboard(!board.is_empty());
    app.set_keys_on(k.on);
    app.set_keys_alone(k.alone);
    app.set_keys_effect(k.effect);
    app.set_keys_locks(k.locks);
    app.set_keys_level(k.level * 100.0);
    let (from, to) = look(&c.effect);
    let names: Vec<slint::SharedString> = GROUPS.iter().map(|g| g.name().into()).collect();
    sync(app.get_key_groups(), names, |m| app.set_key_groups(m));
    sync(app.get_key_presets(), (0..PRESETS).map(|i| keys::preset_name(i).into()).collect(), |m| app.set_key_presets(m));
    let list = board.iter().map(|key| {
        let painted = k.colors.get(&key.id).filter(|_| k.on);
        // sans zones, tout le clavier suit l'effet
        let follows = painted.is_none() && (!k.on || k.effect);
        let (from, to) = match painted {
            Some(p) => (color(*p), color(*p)),
            None if follows => (from, to),
            None => (Color::default(), Color::default()),
        };
        let light = painted.is_some_and(|p| p.r as u32 * 3 + p.g as u32 * 6 + p.b as u32 > 1300);
        KeyItem { label: keys::label(key.id).into(), spoken: keys::spoken(key.id).into(), x: key.x, y: key.y, w: key.w, h: key.h, painted: painted.is_some(), follows, light, from, to }
    });
    sync(app.get_key_items(), list.collect(), |m| app.set_key_items(m));
}

pub fn push_timed(app: &App, engine: &Engine) {
    let t = engine.timed();
    app.set_timed(match t {
        None => 0,
        Some((Timed::Quiet, _)) => 1,
        Some((Timed::Full, _)) => 2,
    });
    app.set_timed_text(t.map_or(String::new(), |(mode, left)| t!("{} encore {} min", "{} for {} more min", mode.name(), left.as_secs().div_ceil(60))).into());
}

/// 1 = silence, 2 = à fond ; choisir celui en cours l'arrête.
pub fn toggle_timed(engine: &Engine, which: i32) {
    let want = if which == 1 { Timed::Quiet } else { Timed::Full };
    engine.set_timed(Some(want).filter(|w| engine.timed().is_none_or(|t| t.0 != *w)));
}

fn at(board: &[Key], x: f32, y: f32) -> Option<u16> {
    let (x, y) = (x * BOARD.0, y * BOARD.1);
    board.iter().find(|k| x >= k.x && x < k.x + k.w && y >= k.y && y < k.y + k.h).map(|k| k.id)
}

/// `changed` redessine la fenêtre et enregistre.
pub fn wire(app: &App, engine: &Arc<Engine>, changed: impl Fn() + Clone + 'static) {
    app.set_key_items(ModelRc::new(VecModel::default()));
    app.set_key_groups(ModelRc::new(VecModel::default()));
    app.set_key_presets(ModelRc::new(VecModel::default()));
    push(app, engine);
    push_timed(app, engine);
    // couleur du geste en cours ; `None` = gomme
    let gesture = Rc::new(Cell::new(None::<Rgb>));
    let paint = {
        let (weak, e, done) = (app.as_weak(), engine.clone(), changed.clone());
        move |id: u16, first: bool| {
            let a = weak.unwrap();
            if first {
                let brush = rgb(a.get_brush());
                // un clic sur une touche déjà de cette couleur l'efface
                let again = e.config().keys.colors.get(&id) == Some(&brush);
                gesture.set((!a.get_erasing() && !again).then_some(brush));
            }
            let want = gesture.get();
            let c = e.config().keys;
            if !c.on || c.colors.get(&id) != want.as_ref() {
                e.update(|c| c.keys.paint([id], want));
                done();
            }
        }
    };
    let (e, p) = (engine.clone(), paint.clone());
    app.on_key_painted(move |x, y, first| {
        if let Some(id) = at(&board(&e), x, y) {
            p(id, first);
        }
    });
    let e = engine.clone();
    app.on_key_chosen(move |i| {
        if let Some(k) = board(&e).get(i as usize) {
            paint(k.id, true);
        }
    });
    let (weak, e, done) = (app.as_weak(), engine.clone(), changed.clone());
    app.on_key_group(move |i| {
        let a = weak.unwrap();
        let ids = GROUPS.get(i as usize).unwrap_or(&Group::All).keys(&board(&e));
        e.update(|c| c.keys.paint(ids, (!a.get_erasing()).then(|| rgb(a.get_brush()))));
        done();
    });
    let (e, done) = (engine.clone(), changed.clone());
    app.on_key_preset(move |i| {
        let b = board(&e);
        e.update(|c| c.keys = keys::preset(i as usize, &b));
        done();
    });
    let (weak, e, done) = (app.as_weak(), engine.clone(), changed.clone());
    app.on_keys_changed(move || {
        let a = weak.unwrap();
        e.update(|c| {
            let k = &mut c.keys;
            (k.on, k.alone, k.effect, k.locks) = (a.get_keys_on(), a.get_keys_alone(), a.get_keys_effect(), a.get_keys_locks());
            k.level = (a.get_keys_level() / 100.0).clamp(0.0, 1.0);
        });
        done();
    });
    let weak = app.as_weak();
    app.on_keys_to_profile(move || {
        weak.unwrap().set_page(PROFILES_PAGE);
        // changer de page ferme le profil ouvert : on attend que ce soit fait
        let weak = weak.clone();
        Timer::single_shot(Duration::from_millis(30), move || weak.unwrap().invoke_profile_created());
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_timed_picked(move |which| {
        toggle_timed(&e, which);
        push_timed(&weak.unwrap(), &e);
    });
}
