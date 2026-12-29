//! Réglages : jeux, extinction automatique, raccourcis, sauvegarde et import.

use crate::auto::parse_list;
use crate::config::Config;
use crate::engine::Engine;
use crate::hotkeys::{self, Capture, Hotkey};
use crate::system;
use crate::ui::App;
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

/// Numéro du raccourci « lumières » ; ceux des profils suivent.
pub const LIGHTS_KEY: i32 = 1;
pub const PROFILE_KEYS: i32 = 100;
/// `capturing` dans app.slint : -2 = aucune saisie, -1 = lumières, sinon rang du profil.
const IDLE: i32 = -2;

pub fn key_label(h: Option<Hotkey>) -> String {
    h.map_or(String::new(), |h| h.label() + if hotkeys::is_refused(h) { " (déjà pris par un autre logiciel)" } else { "" })
}

/// Donne à Windows les raccourcis des réglages en cours.
pub fn sync_keys(c: &Config) {
    let profiles = c.profiles.iter().enumerate().filter_map(|(i, p)| Some((PROFILE_KEYS + i as i32, p.hotkey?)));
    hotkeys::set(profiles.chain(c.lights_hotkey.map(|h| (LIGHTS_KEY, h))).collect());
}

/// Champs de la page : à l'ouverture seulement, pour ne pas gêner la frappe.
pub fn push(app: &App, engine: &Engine) {
    let a = engine.config().auto;
    app.set_auto_game(a.game);
    app.set_auto_profile(a.profile.into());
    app.set_auto_extra(a.extra.join(", ").into());
    app.set_auto_ignored(a.ignored.join(", ").into());
    app.set_auto_lock(a.lock_off);
    app.set_auto_idle(a.idle_minutes as i32);
}

fn set_key(c: &mut Config, target: i32, key: Option<Hotkey>) {
    // un raccourci ne sert qu'une fois : le dernier choix l'emporte
    if key.is_some() {
        c.profiles.iter_mut().map(|p| &mut p.hotkey).chain([&mut c.lights_hotkey]).filter(|h| **h == key).for_each(|h| *h = None);
    }
    match usize::try_from(target) {
        Ok(i) => c.profiles.get_mut(i).into_iter().for_each(|p| p.hotkey = key),
        Err(_) => c.lights_hotkey = key,
    }
}

/// `changed` redessine la fenêtre et enregistre.
pub fn wire(app: &App, engine: &Arc<Engine>, changed: impl Fn() + Clone + 'static) {
    push(app, engine);
    let (weak, e, done) = (app.as_weak(), engine.clone(), changed.clone());
    app.on_auto_changed(move || {
        let a = weak.unwrap();
        e.update(|c| {
            c.auto.game = a.get_auto_game();
            c.auto.profile = a.get_auto_profile().into();
            c.auto.extra = parse_list(&a.get_auto_extra());
            c.auto.ignored = parse_list(&a.get_auto_ignored());
            c.auto.lock_off = a.get_auto_lock();
            c.auto.idle_minutes = a.get_auto_idle().max(0) as u32;
        });
        done();
    });
    let (weak, e, done) = (app.as_weak(), engine.clone(), changed.clone());
    app.on_game_refused(move || {
        let Some(name) = e.game() else { return };
        e.update(|c| {
            c.auto.extra.retain(|x| *x != name);
            c.auto.ignored.push(name.clone());
        });
        push(&weak.unwrap(), &e);
        done();
    });

    let timer = Rc::new(Timer::default());
    let (weak, e, done) = (app.as_weak(), engine.clone(), changed.clone());
    app.on_key_capture(move |target| {
        let a = weak.unwrap();
        if a.get_capturing() == target {
            return a.set_capturing(IDLE); // la minuterie s'arrête d'elle-même
        }
        a.set_capturing(target);
        a.set_capture_text("".into());
        // sans quoi un raccourci déjà pris par Lueur agirait pendant la saisie
        hotkeys::set(vec![]);
        let (weak, e, done, stop) = (weak.clone(), e.clone(), done.clone(), Rc::downgrade(&timer));
        timer.start(TimerMode::Repeated, Duration::from_millis(30), move || {
            let a = weak.unwrap();
            let captured = if a.get_capturing() == target && a.window().is_visible() { hotkeys::capture() } else { Capture::Cancelled };
            match captured {
                Capture::Waiting => return,
                Capture::Refused(why) => return a.set_capture_text(why.into()),
                Capture::Cancelled => {}
                Capture::Done(key) => e.update(|c| set_key(c, target, Some(key))),
            }
            if a.get_capturing() == target {
                a.set_capturing(IDLE);
            }
            a.set_capture_text("".into());
            stop.upgrade().iter().for_each(|t| t.stop());
            sync_keys(&e.config());
            done();
        });
    });
    let (e, done) = (engine.clone(), changed.clone());
    app.on_key_cleared(move |target| {
        e.update(|c| set_key(c, target, None));
        done();
    });

    // les fenêtres « Ouvrir » et « Enregistrer » bloquent : elles ont leur propre fil
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_export_clicked(move || {
        let (weak, e) = (weak.clone(), e.clone());
        std::thread::spawn(move || {
            let Some(path) = system::pick_file(true) else { return };
            let text = match e.config().export(&path) {
                Ok(()) => format!("Réglages enregistrés dans {}.", path.display()),
                Err(e) => format!("Réglages non enregistrés : {e:#}"),
            };
            let _ = weak.upgrade_in_event_loop(move |a| a.set_notice(text.into()));
        });
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_import_clicked(move || {
        let (weak, e) = (weak.clone(), e.clone());
        std::thread::spawn(move || {
            let Some(path) = system::pick_file(false) else { return };
            let text = match Config::import(&path) {
                Ok(new) => {
                    e.update(|c| *c = new);
                    e.resend();
                    e.case.wake();
                    "Réglages importés. Les précédents sont gardés dans config.avant-import.json."
                }
                .to_string(),
                Err(e) => format!("Rien n'a changé : {e:#}"),
            };
            let _ = weak.upgrade_in_event_loop(move |a| a.invoke_imported(text.into()));
        });
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_imported(move |text| {
        let a = weak.unwrap();
        a.set_notice(text);
        // lignes recréées : positions et curseurs repartent des nouveaux réglages
        if let Some(z) = a.get_zones().as_any().downcast_ref::<VecModel<_>>() {
            let _: &VecModel<crate::ui::ZoneItem> = z;
            z.set_vec(vec![]);
        }
        if let Some(d) = a.get_devices().as_any().downcast_ref::<VecModel<crate::ui::DeviceItem>>() {
            d.set_vec(vec![]);
        }
        a.set_cool_fans(ModelRc::default());
        push(&a, &e);
        changed();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shortcut_serves_once() {
        let key = Some(Hotkey { mods: 2, vk: 0x70 });
        let mut c = Config::default();
        set_key(&mut c, 0, key);
        set_key(&mut c, 1, key);
        assert_eq!((c.profiles[0].hotkey, c.profiles[1].hotkey), (None, key));
        set_key(&mut c, -1, key);
        assert_eq!((c.profiles[1].hotkey, c.lights_hotkey), (None, key));
        set_key(&mut c, -1, None);
        set_key(&mut c, 50, key);
        assert_eq!(c.lights_hotkey, None);
    }
}
