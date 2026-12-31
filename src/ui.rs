//! Fenêtre Slint et icône de la zone de notification.

use crate::config::Profile;
use crate::cooling::{self, PumpMode};
use crate::effects::{self, Kind};
use crate::devices::{lamparray, logitech::round_dpi, openrgb};
use crate::engine::{zone_hidden, zone_name, zone_rect, Engine, Focus, CANVAS};
use crate::types::Rgb;
use crate::lang::{self, decimal, percent, pick, Lang};
use crate::{airflow::Sim, airflow_ui, alerts, auto, auto_ui, care_ui, chart_ui, hotkeys, journal, keys_ui, play, play_ui, share, system, t, tray, update};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, PhysicalPosition, PhysicalSize, Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;

slint::include_modules!();

const FRAME: Duration = Duration::from_millis(66);
/// Numéro de la page « Flux d'air » dans app.slint.
const AIR_PAGE: i32 = 6;
const COOLING_PAGE: i32 = 2;
const DEVICES_PAGE: i32 = 3;
const PLAYS_PAGE: i32 = 8;
pub const PROFILES_PAGE: i32 = 5;
pub const SETTINGS_PAGE: i32 = 4;
const PREVIEW_SCALE: f32 = 2.0;
const SWATCHES: [u32; 9] = [0xFF0000, 0xFF6A00, 0xFFC800, 0x00E650, 0x00D2E6, 0x1446FF, 0x8C28FF, 0xFF28A0, 0xFFFFFF];

pub fn color(c: Rgb) -> Color {
    Color::from_rgb_u8(c.r, c.g, c.b)
}

pub fn rgb(c: Color) -> Rgb {
    Rgb::new(c.red(), c.green(), c.blue())
}

/// « #FF8800 », avec ou sans dièse.
fn parse_hex(text: &str) -> Option<Color> {
    let t = text.trim().trim_start_matches('#');
    let ok = t.len() == 6 && t.bytes().all(|b| b.is_ascii_hexdigit());
    ok.then(|| u32::from_str_radix(t, 16).ok()).flatten().map(|v| Color::from_argb_encoded(0xFF00_0000 | v))
}

/// Flèche dans un carré de 20 ; les effets avancent dans ce sens.
fn arrow(degrees: f32) -> String {
    let (s, c) = degrees.to_radians().sin_cos();
    let at = |along: f32, side: f32| format!("{:.1} {:.1}", 10.0 + along * c - side * s, 10.0 + along * s + side * c);
    format!("M {} L {} M {} L {} L {}", at(-7.0, 0.0), at(7.0, 0.0), at(2.0, -4.5), at(7.0, 0.0), at(2.0, 4.5))
}

/// Anneau multicolore : icône de l'app et de la zone de notification.
pub fn icon_pixels(size: u32) -> Vec<u8> {
    let c = (size as f32 - 1.0) / 2.0;
    (0..size * size)
        .flat_map(|i| {
            let (x, y) = ((i % size) as f32 - c, (i / size) as f32 - c);
            let r = (x * x + y * y).sqrt() / (size as f32 / 2.0);
            let edge = size as f32 / 2.0;
            let alpha = ((0.98 - r) * edge).clamp(0.0, 1.0) * ((r - 0.5) * edge).clamp(0.0, 1.0);
            let p = Rgb::from_hsv(y.atan2(x) / std::f32::consts::TAU, 0.75, 1.0);
            [p.r, p.g, p.b, (alpha * 255.0) as u8]
        })
        .collect()
}

/// `arg` : premier argument de la ligne de commande.
pub fn run(engine: Arc<Engine>, arg: &str) -> Result<(), Box<dyn std::error::Error>> {
    let app = App::new()?;
    let icon = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(&icon_pixels(64), 64, 64);
    app.set_app_icon(Image::from_rgba8(icon));
    app.set_swatches(model(SWATCHES.iter().map(|c| Swatch { value: Color::from_argb_encoded(0xFF00_0000 | c) }).collect()));
    speak(&app);
    let tools = app.global::<Tools>();
    tools.on_hex(|c| format!("#{:02X}{:02X}{:02X}", c.red(), c.green(), c.blue()).into());
    tools.on_parse(|t| parse_hex(&t).map_or(Parsed::default(), |value| Parsed { ok: true, value }));
    tools.on_arrow(|a| arrow(a).into());

    let zones = Rc::new(VecModel::<ZoneItem>::default());
    let devices = Rc::new(VecModel::<DeviceItem>::default());
    app.set_zones(zones.clone().into());
    app.set_devices(devices.clone().into());
    app.set_profiles(model(vec![]));
    push_config(&app, &engine);

    // sauvegarde différée : une seule écriture après une série de réglages
    let saver = Rc::new(Timer::default());
    let save = {
        let (saver, engine) = (saver.clone(), engine.clone());
        move || {
            let engine = engine.clone();
            saver.start(TimerMode::SingleShot, Duration::from_millis(800), move || {
                let _ = engine.config().save();
            });
        }
    };

    wire_effects(&app, &engine, save.clone());
    wire_layout(&app, &engine, &zones, save.clone());
    wire_cooling(&app, &engine, save.clone());
    wire_devices(&app, &engine, save.clone());
    wire_calibration(&app, &engine, save.clone());
    wire_profiles(&app, &engine, save.clone());
    wire_settings(&app, &engine, save.clone());
    let (processor, card) = system::hardware_names();
    app.set_cpu_name(processor.into());
    app.set_gpu_name(card.into());
    airflow_ui::wire(&app, &engine, save.clone());
    // réglages changés ailleurs : jeu, raccourci, import
    let changed = {
        let (weak, engine, save) = (app.as_weak(), engine.clone(), save.clone());
        move || {
            push_config(&weak.unwrap(), &engine);
            save();
        }
    };
    chart_ui::wire(&app, &engine, changed.clone());
    auto_ui::wire(&app, &engine, changed.clone());
    care_ui::wire(&app, &engine, changed.clone());
    keys_ui::wire(&app, &engine, changed.clone());
    play_ui::wire(&app, &engine, changed.clone());

    // rafraîchissement, actif seulement quand la fenêtre est visible
    let refresh = Rc::new(Timer::default());
    let tick = {
        let (weak, engine, save) = (app.as_weak(), engine.clone(), save.clone());
        let (count, buffer) = (Cell::new(0u32), RefCell::new(Vec::new()));
        let sim = RefCell::new(Sim::default());
        move || {
            let Some(app) = weak.upgrade() else { return };
            let n = count.get();
            count.set(n.wrapping_add(1));
            if n % 15 == 0 {
                if app.get_page() == COOLING_PAGE {
                    chart_ui::push(&app, &engine, false);
                    care_ui::push(&app, &engine);
                }
                if app.get_page() == PLAYS_PAGE {
                    play_ui::push(&app, &engine);
                }
                if remember_window(&app, &engine) {
                    save();
                }
                push_status(&app, &engine, &zones, &devices);
            }
            let air = app.get_page() == AIR_PAGE;
            let fans = air || app.get_page() == COOLING_PAGE;
            engine.case.watch(fans);
            if fans && n % 5 == 0 {
                airflow_ui::push(&app, &engine);
            }
            if air {
                airflow_ui::animate(&app, &engine, &mut sim.borrow_mut(), FRAME.as_secs_f32());
            }
            if app.get_page() <= 1 {
                app.set_picture(preview(&engine, &mut buffer.borrow_mut()));
            }
        }
    };
    let tick = Rc::new(tick);
    let show = {
        let (weak, engine, refresh) = (app.as_weak(), engine.clone(), refresh.clone());
        move || {
            let Some(app) = weak.upgrade() else { return };
            push_config(&app, &engine);
            if !app.window().is_visible() {
                place_window(&app, &engine);
            }
            engine.watched.store(true, Relaxed);
            engine.refresh();
            let tick = tick.clone();
            tick();
            refresh.start(TimerMode::Repeated, FRAME, move || tick());
            let _ = app.show();
            app.window().set_minimized(false);
        }
    };
    {
        let (weak, engine, refresh) = (app.as_weak(), engine.clone(), refresh.clone());
        app.window().on_close_requested(move || {
            weak.unwrap().invoke_page_left();
            refresh.stop();
            engine.watched.store(false, Relaxed);
            engine.case.watch(false);
            slint::CloseRequestResponse::HideWindow
        });
    }

    let lights = {
        let (weak, engine) = (app.as_weak(), engine.clone());
        move || {
            engine.update(|c| c.lights_on = !c.lights_on);
            push_config(&weak.unwrap(), &engine);
            save();
        }
    };
    let _tray = tray::start(&app, &engine, show.clone(), lights, changed)?;
    push_profiles(&app, &engine);
    hotkeys::start(tray::hotkey);
    {
        let engine = engine.clone();
        std::thread::spawn(move || auto::run(&engine, tray::changed));
    }
    {
        let engine = engine.clone();
        std::thread::spawn(move || alerts::run(&engine, tray::changed));
    }
    {
        let engine = engine.clone();
        std::thread::spawn(move || play::run(&engine));
    }
    {
        let (engine, arg) = (engine.clone(), arg.to_string());
        std::thread::spawn(move || update::run(&engine, &arg));
    }
    {
        let engine = engine.clone();
        std::thread::spawn(move || share::run(&engine, tray::changed));
    }
    if arg == update::DONE || arg == update::FAILED {
        app.set_page(SETTINGS_PAGE);
    }
    if arg != "--reduit" {
        show();
    }
    // une erreur d'affichage passagère (écran éteint, pilote relancé) ne ferme pas Lueur
    let mut failures = 0;
    while let Err(e) = slint::run_event_loop_until_quit() {
        failures += 1;
        if failures > 5 {
            return Err(e.into());
        }
        journal::log(&format!("interface relancée : {e}"));
        std::thread::sleep(Duration::from_secs(2));
    }
    Ok(())
}

/// Rouvre la fenêtre là où elle était, si cet écran est toujours branché.
fn place_window(app: &App, engine: &Engine) {
    let Some([x, y, w, h]) = engine.config().window else { return };
    // le milieu de la barre de titre doit rester attrapable
    if w > 0 && h > 0 && system::on_screen(x + w / 2, y + 10) {
        app.window().set_position(PhysicalPosition::new(x, y));
        app.window().set_size(PhysicalSize::new(w as u32, h as u32));
    }
}

/// Note la place de la fenêtre ; vrai si elle a changé.
fn remember_window(app: &App, engine: &Engine) -> bool {
    let w = app.window();
    if !w.is_visible() || w.is_minimized() || w.is_maximized() || w.is_fullscreen() {
        return false;
    }
    let (p, s) = (w.position(), w.size());
    let now = Some([p.x, p.y, s.width as i32, s.height as i32]);
    if s.width == 0 || !system::on_screen(p.x + s.width as i32 / 2, p.y + 10) || engine.config().window == now {
        return false;
    }
    engine.update(|c| c.window = now);
    true
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn effect_item(m: &effects::Meta) -> EffectItem {
    let (from, to) = match m.kind {
        Kind::Solid => (0xFFFFB454, 0xFFFFB454),
        Kind::Breathing => (0xFFFF6A6A, 0xFF3A1414),
        Kind::Cycle => (0xFF28E65A, 0xFF8C32FF),
        Kind::Rainbow => (0xFFFF3C3C, 0xFF2878FF),
        Kind::Wave => (0xFFFF5AC8, 0xFF2850FF),
        Kind::Comet => (0xFFFFFFFF, 0xFF1E2850),
        Kind::Aurora => (0xFF28E6A0, 0xFF7832FF),
        Kind::Fire => (0xFFFFC814, 0xFFE62800),
        Kind::Sparkle => (0xFFFFF0B4, 0xFF283264),
        Kind::Temperature => (0xFF2878FF, 0xFFFF2814),
    };
    EffectItem { name: m.name().into(), from: Color::from_argb_encoded(from), to: Color::from_argb_encoded(to), colors: m.colors as i32, speed: m.speed, shape: m.shape }
}

/// Les deux couleurs qui résument un effet, avec celles choisies par l'utilisateur.
pub fn look(e: &effects::EffectConfig) -> (Color, Color) {
    let m = effects::info(e.kind);
    let own = effect_item(m);
    match m.colors {
        0 => (own.from, own.to),
        1 if e.kind == Kind::Solid => (color(e.color1), color(e.color1)),
        1 => (color(e.color1), color(e.color1.scale(0.25))),
        _ => (color(e.color1), color(e.color2)),
    }
}

/// Met l'interface dans la langue choisie.
fn speak(app: &App) {
    // « fr » est la langue des textes de app.slint
    let _ = slint::select_bundled_translation(pick("", "en"));
    app.set_effects(model(effects::ALL.iter().map(effect_item).collect()));
    app.set_english(lang::en());
    tray::speak();
}

fn push_config(app: &App, engine: &Engine) {
    let c = engine.config();
    if app.get_english() != lang::en() {
        speak(app);
    }
    app.set_language(c.lang as i32);
    let m = effects::info(c.effect.kind);
    app.set_effect(effects::ALL.iter().position(|x| x.kind == c.effect.kind).unwrap_or(0) as i32);
    app.set_effect_colors(m.colors as i32);
    app.set_effect_speed(m.speed);
    app.set_effect_shape(m.shape);
    app.set_speed(c.effect.speed * 100.0);
    app.set_scale(c.effect.scale * 100.0);
    app.set_angle(c.effect.angle);
    app.set_brightness(c.brightness * 100.0);
    app.set_lights_on(c.lights_on);
    app.set_color1(color(c.effect.color1));
    app.set_color2(color(c.effect.color2));
    app.set_cooling_enabled(c.cooling.enabled);
    app.set_curve(c.cooling.preset as i32);
    app.set_pump_mode(c.cooling.pump as i32);
    let goals = c.cooling.goals();
    app.set_goal_liquid(goals[0]);
    app.set_goal_gpu(goals[1]);
    app.set_autostart(system::autostart());
    app.set_updates_daily(c.updates);
    app.set_openrgb(c.openrgb);
    app.set_share(c.share);
    if app.get_capturing() < -1 {
        auto_ui::sync_keys(&c);
    }
    chart_ui::push(app, engine, true);
    keys_ui::push(app, engine);
    play_ui::push_config(app, engine);
    push_profiles(app, engine);
}

/// Températures et vitesses, déjà mises en forme.
pub fn push_status_text(app: &App, engine: &Engine) {
    let s = engine.sensors();
    app.set_cooling_online(s.cooling.is_some());
    keys_ui::push_timed(app, engine);
    let dash = || slint::SharedString::from("–");
    app.set_gpu(s.gpu.map_or_else(dash, |t| format!("{t:.0}").into()));
    app.set_cpu(s.cpu.map_or_else(dash, |t| format!("{t:.0}").into()));
    let battery = engine.battery();
    app.set_battery_level(battery.map_or(-1, |b| b.0 as i32));
    app.set_battery_low(battery.is_some_and(|(n, charging)| !charging && n <= engine.config().alerts.battery.max(10)));
    app.set_trouble(engine.troubles().join("\n").into());
    app.set_battery(battery.map_or(String::new(), |(b, charging)| format!("{}{}", percent(b), if charging { pick(", en charge", ", charging") } else { "" })).into());
    if let Some(c) = s.cooling {
        app.set_liquid(decimal(c.liquid).into());
        app.set_pump_rpm(c.pump.0.to_string().into());
        app.set_pump_duty(percent(c.pump.1).into());
        app.set_fan_rpm(((c.fans[0].0 as u32 + c.fans[1].0 as u32) / 2).to_string().into());
        app.set_fan_duty(percent(c.fans[0].1.max(c.fans[1].1)).into());
    } else {
        for set in [App::set_liquid, App::set_pump_rpm, App::set_fan_rpm] {
            set(app, dash());
        }
    }
}

fn openrgb_offline(engine: &Engine) -> bool {
    engine.slots.iter().any(|s| s.driver.id == openrgb::ID && !s.state().online)
}

/// `moved` : positions changées ailleurs que par la souris.
fn push_zones(app: &App, engine: &Engine, zones: &VecModel<ZoneItem>, moved: bool) {
    let cfg = engine.config();
    let (mut list, mut hidden) = (Vec::new(), Vec::new());
    for slot in &engine.slots {
        let (id, st) = (slot.driver.id, slot.state());
        if id == openrgb::ID && !cfg.openrgb {
            continue;
        }
        for z in st.zones.iter() {
            let [x, y, w, h] = zone_rect(&cfg, id, z);
            let item = ZoneItem { key: format!("{id}/{}", z.id).into(), name: zone_name(&cfg, id, z).into(), x, y, w, h };
            if zone_hidden(&cfg, id, z) {
                hidden.push(item);
            } else {
                list.push((z.default_rect[2] * z.default_rect[3], item));
            }
        }
    }
    // les plus petits devant, pour rester attrapables
    list.sort_by(|a, b| b.0.total_cmp(&a.0));
    let list: Vec<ZoneItem> = list.into_iter().map(|(_, z)| z).collect();
    let same = zones.row_count() == list.len() && zones.iter().zip(&list).all(|(a, b)| a.key == b.key && a.name == b.name);
    if !same || moved {
        zones.set_vec(list);
    }
    if !app.get_hidden_zones().iter().eq(hidden.iter().cloned()) {
        app.set_hidden_zones(ModelRc::new(VecModel::from(hidden)));
    }
}

fn push_status(app: &App, engine: &Engine, zones: &VecModel<ZoneItem>, devices: &VecModel<DeviceItem>) {
    let cfg = engine.config();
    push_status_text(app, engine);

    let mut rows = Vec::new();
    for slot in &engine.slots {
        let st = slot.state();
        // en option, ou sans appareil : la ligne n'apparaît que si elle sert
        let unused = match slot.driver.id {
            openrgb::ID => !cfg.openrgb,
            lamparray::ID => !st.online && st.zones.is_empty(),
            _ => false,
        };
        if unused {
            continue;
        }
        let dc = cfg.device(slot.driver.id);
        let item = DeviceItem {
            id: slot.driver.id.into(),
            name: lang::show(slot.driver.name).into(),
            message: match st.battery.filter(|_| st.online) {
                Some((b, charging)) => t!("{} · batterie {b} %{}", "{} · battery {b}%{}", lang::show(&st.message), if charging { pick(", en charge", ", charging") } else { "" }),
                None => lang::show(&st.message),
            }
            .into(),
            online: st.online,
            enabled: dc.enabled,
            brightness: dc.brightness * 100.0,
        };
        rows.push(item);
    }
    while devices.row_count() > rows.len() {
        devices.remove(rows.len());
    }
    for (i, item) in rows.into_iter().enumerate() {
        if i >= devices.row_count() {
            devices.push(item);
        } else if devices.row_data(i).as_ref() != Some(&item) {
            devices.set_row_data(i, item);
        }
    }
    push_zones(app, engine, zones, false);
    if app.get_key_items().row_count() == 0 {
        keys_ui::push(app, engine);
    }
    app.set_has_mouse(engine.slots.iter().any(|s| s.driver.id == "mouse" && !s.state().zones.is_empty()));
    push_profiles(app, engine);
    update::push(app);
    if app.get_page() == DEVICES_PAGE {
        app.set_openrgb_missing(cfg.openrgb && !openrgb::installed() && openrgb_offline(engine));
        app.set_share_preview(if cfg.openrgb { share::preview() } else { String::new() }.into());
    }
    if app.get_page() == PROFILES_PAGE {
        app.set_game(engine.game().unwrap_or_default().into());
        auto_ui::push_recent(app, engine);
    }
    if app.get_page() == SETTINGS_PAGE {
        app.set_lights_key(auto_ui::key_label(cfg.lights_hotkey).into());
        app.set_conflicts(system::conflicts(cfg.openrgb).into());
        app.set_dynamic_lighting(system::dynamic_lighting());
    }
}

fn wire_effects(app: &App, engine: &Arc<Engine>, save: impl Fn() + Clone + 'static) {
    let (weak, e, s) = (app.as_weak(), engine.clone(), save.clone());
    app.on_effect_picked(move |i| {
        if let Some(m) = effects::ALL.get(i as usize) {
            e.update(|c| c.effect.kind = m.kind);
            weak.unwrap().set_effect(i);
            push_config(&weak.unwrap(), &e);
            s();
        }
    });
    let (weak, e, s) = (app.as_weak(), engine.clone(), save.clone());
    app.on_params_changed(move || {
        let a = weak.unwrap();
        e.update(|c| {
            c.brightness = a.get_brightness() / 100.0;
            c.effect.speed = a.get_speed() / 100.0;
            c.effect.scale = a.get_scale() / 100.0;
            c.effect.angle = a.get_angle();
        });
        s();
    });
    let (weak, e, s) = (app.as_weak(), engine.clone(), save.clone());
    app.on_color_picked(move |which, value| {
        let a = weak.unwrap();
        e.update(|c| if which == 1 { c.effect.color1 = rgb(value) } else { c.effect.color2 = rgb(value) });
        if which == 1 { a.set_color1(value) } else { a.set_color2(value) }
        s();
    });
    let e = engine.clone();
    app.on_lights_toggled(move |on| {
        e.update(|c| c.lights_on = on);
        save();
    });
}

fn find_zone(zones: &VecModel<ZoneItem>, key: &str) -> Option<(usize, ZoneItem)> {
    zones.iter().enumerate().find(|(_, z)| z.key == key)
}

fn default_zone(engine: &Engine, key: &str) -> Option<(String, [f32; 4])> {
    let (device, zone) = key.split_once('/')?;
    let slot = engine.slots.iter().find(|s| s.driver.id == device)?;
    let st = slot.state();
    let found = st.zones.iter().find(|z| z.id == zone).map(|z| (z.name.clone(), z.default_rect));
    found
}

/// Distance, en unités du plan, sous laquelle un élément s'aligne sur un autre.
const SNAP: f32 = 1.5;

/// Coin aligné sur les bords ou le milieu des voisins, et les repères à montrer.
fn snap(z: [f32; 4], others: &[[f32; 4]]) -> ([f32; 2], [f32; 2]) {
    let (mut corner, mut guides) = ([z[0], z[1]], [-1.0; 2]);
    for a in 0..2 {
        let mut best = SNAP;
        for o in others {
            let (mine, size) = ([z[a], z[a] + z[a + 2]], o[a + 2]);
            let edges = [o[a], o[a] + size].into_iter().flat_map(|t| mine.map(|m| (t, t - m)));
            let middle = o[a] + size / 2.0;
            for (target, shift) in edges.chain([(middle, middle - z[a] - z[a + 2] / 2.0)]) {
                if shift.abs() < best {
                    (best, corner[a], guides[a]) = (shift.abs(), z[a] + shift, target);
                }
            }
        }
    }
    (corner, guides)
}

/// Dispositions d'avant, la plus récente à la fin.
#[derive(Default)]
struct Undo {
    past: Vec<Placing>,
    /// Geste en cours : ses étapes comptent pour une seule.
    gesture: String,
}

type Placing = (std::collections::BTreeMap<String, [f32; 4]>, std::collections::BTreeSet<String>);

impl Undo {
    fn mark(&mut self, now: Placing, gesture: &str) {
        let same = !gesture.is_empty() && self.gesture == gesture;
        self.gesture = gesture.into();
        if !same && self.past.last() != Some(&now) {
            self.past.push(now);
            if self.past.len() > 50 {
                self.past.remove(0);
            }
        }
    }

    fn back(&mut self, now: &Placing) -> Option<Placing> {
        self.gesture.clear();
        while let Some(p) = self.past.pop() {
            if p != *now {
                return Some(p);
            }
        }
        None
    }

    fn available(&self, now: &Placing) -> bool {
        self.past.iter().any(|p| p != now)
    }
}

fn wire_layout(app: &App, engine: &Arc<Engine>, zones: &Rc<VecModel<ZoneItem>>, save: impl Fn() + Clone + 'static) {
    let undo = Rc::new(RefCell::new(Undo::default()));
    let placing = {
        let engine = engine.clone();
        move || -> Placing {
            let c = engine.config();
            (c.layout, c.hidden)
        }
    };
    // à appeler avant chaque changement de place
    let mark = {
        let (undo, placing) = (undo.clone(), placing.clone());
        move |gesture: &str| undo.borrow_mut().mark(placing(), gesture)
    };
    let done = {
        let (weak, undo, placing, save) = (app.as_weak(), undo.clone(), placing.clone(), save.clone());
        move || {
            weak.unwrap().set_can_undo(undo.borrow().available(&placing()));
            save();
        }
    };
    let place = {
        let (engine, zones) = (engine.clone(), zones.clone());
        move |i: usize, mut z: ZoneItem| {
            z.x = z.x.clamp(0.0, (CANVAS.0 - z.w).max(0.0));
            z.y = z.y.clamp(0.0, (CANVAS.1 - z.h).max(0.0));
            engine.update(|c| {
                c.layout.insert(z.key.to_string(), [z.x, z.y, z.w, z.h]);
            });
            zones.set_row_data(i, z);
        }
    };
    let m = mark.clone();
    app.on_zone_grabbed(move || m(""));
    let (weak, z, p, s) = (app.as_weak(), zones.clone(), place.clone(), done.clone());
    app.on_zone_moved(move |key, x, y| {
        if let Some((i, item)) = find_zone(&z, &key) {
            let others: Vec<[f32; 4]> = z.iter().filter(|o| o.key != key).map(|o| [o.x, o.y, o.w, o.h]).collect();
            let ([x, y], guides) = snap([x, y, item.w, item.h], &others);
            let a = weak.unwrap();
            a.set_guide_x(guides[0]);
            a.set_guide_y(guides[1]);
            p(i, ZoneItem { x, y, ..item });
            s();
        }
    });
    let (weak, z, p, m, s) = (app.as_weak(), zones.clone(), place.clone(), mark.clone(), done.clone());
    app.on_zone_nudged(move |dx, dy| {
        let key = weak.unwrap().get_selected_zone();
        if let Some((i, item)) = find_zone(&z, &key) {
            m(&format!("pousser {key}"));
            p(i, ZoneItem { x: item.x + dx, y: item.y + dy, ..item });
            s();
        }
    });
    let (weak, e, z) = (app.as_weak(), engine.clone(), zones.clone());
    app.on_zone_selected(move |key| {
        e.set_focus(if key.is_empty() { Focus::None } else { Focus::Zone(key.to_string()) });
        if let (Some((_, item)), Some((name, d))) = (find_zone(&z, &key), default_zone(&e, &key)) {
            let a = weak.unwrap();
            a.set_selected_default(name.into());
            a.set_selected_size(item.w / d[2] * 100.0);
            a.set_selected_name(item.name);
        }
    });
    let (weak, e, z, m, s) = (app.as_weak(), engine.clone(), zones.clone(), mark.clone(), done.clone());
    app.on_zone_resized(move |percent| {
        let key = weak.unwrap().get_selected_zone();
        if let (Some((i, item)), Some((_, d))) = (find_zone(&z, &key), default_zone(&e, &key)) {
            m(&format!("taille {key}"));
            // grandit autour de son centre
            let k = (percent / 100.0).min(CANVAS.0 / d[2]).min(CANVAS.1 / d[3]);
            let (w, h) = (d[2] * k, d[3] * k);
            place(i, ZoneItem { x: item.x + (item.w - w) / 2.0, y: item.y + (item.h - h) / 2.0, w, h, ..item });
            s();
        }
    });
    let (weak, e, z, s) = (app.as_weak(), engine.clone(), zones.clone(), save.clone());
    app.on_zone_renamed(move |name| {
        let key = weak.unwrap().get_selected_zone();
        if let (Some((i, item)), Some((default, _))) = (find_zone(&z, &key), default_zone(&e, &key)) {
            let name = name.trim();
            let custom = !name.is_empty() && name != default;
            e.update(|c| {
                if custom {
                    c.names.insert(key.to_string(), name.into());
                } else {
                    c.names.remove(key.as_str());
                }
            });
            z.set_row_data(i, ZoneItem { name: if custom { name.into() } else { default.into() }, ..item });
            s();
        }
    });
    let (weak, e, z, m, s) = (app.as_weak(), engine.clone(), zones.clone(), mark.clone(), done.clone());
    app.on_zone_shown(move |key, shown| {
        m("");
        e.update(|c| {
            if shown {
                c.hidden.remove(key.as_str());
            } else {
                c.hidden.insert(key.to_string());
            }
        });
        weak.unwrap().set_selected_zone("".into());
        e.set_focus(Focus::None);
        push_zones(&weak.unwrap(), &e, &z, true);
        s();
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_page_left(move || {
        let a = weak.unwrap();
        a.set_selected_zone("".into());
        a.set_calibrating("".into());
        a.set_capturing(-2);
        a.set_capture_text("".into());
        a.set_notice("".into());
        auto_ui::push(&a, &e);
        a.set_editing(-1);
        a.set_air_selected(-1);
        a.set_air_test(-1);
        a.set_listening(-1);
        e.case.test(None);
        e.case.listen(None);
        e.set_focus(Focus::None);
    });
    let (weak, e, z, d) = (app.as_weak(), engine.clone(), zones.clone(), done.clone());
    app.on_layout_reset(move || {
        mark("");
        e.update(|c| c.layout.clear());
        let a = weak.unwrap();
        a.set_selected_zone("".into());
        push_zones(&a, &e, &z, true);
        a.set_notice(pick("Disposition d'origine remise. « Annuler » rend la tienne.", "Default layout restored. “Undo” brings yours back.").into());
        d();
    });
    let (weak, e, z) = (app.as_weak(), engine.clone(), zones.clone());
    app.on_layout_undo(move || {
        let Some((layout, hidden)) = undo.borrow_mut().back(&placing()) else { return };
        e.update(|c| (c.layout, c.hidden) = (layout, hidden));
        let a = weak.unwrap();
        push_zones(&a, &e, &z, true);
        a.set_notice("".into());
        a.invoke_zone_selected(a.get_selected_zone());
        done();
    });
}

fn pump_mode(i: i32) -> PumpMode {
    [PumpMode::Quiet, PumpMode::Balanced, PumpMode::Extreme][i.clamp(0, 2) as usize]
}

fn to_draft(p: &Profile) -> Draft {
    Draft {
        lights: p.lights_on,
        brightness: p.brightness * 100.0,
        effect: effects::ALL.iter().position(|m| m.kind == p.effect.kind).unwrap_or(0) as i32,
        speed: p.effect.speed * 100.0,
        scale: p.effect.scale * 100.0,
        angle: p.effect.angle,
        color1: color(p.effect.color1),
        color2: color(p.effect.color2),
        cooling: p.cooling.enabled,
        curve: p.cooling.preset as i32,
        pump: p.cooling.pump as i32,
        trim0: p.cooling.trims[0] as f32,
        trim1: p.cooling.trims[1] as f32,
        trim2: p.cooling.trims[2] as f32,
        trim3: p.cooling.trims[3] as f32,
        trim4: p.cooling.trims[4] as f32,
        goal0: p.cooling.goals()[0],
        goal1: p.cooling.goals()[1],
        dpi: p.dpi.unwrap_or(0) as i32,
    }
}

/// Nom, raccourci, zones du clavier et courbes « Perso » ne passent pas par le brouillon : ils restent.
fn apply_draft(p: &mut Profile, d: &Draft) {
    (p.lights_on, p.brightness) = (d.lights, d.brightness / 100.0);
    let e = &mut p.effect;
    e.kind = effects::ALL.get(d.effect as usize).unwrap_or(&effects::ALL[0]).kind;
    (e.speed, e.scale, e.angle) = (d.speed / 100.0, d.scale / 100.0, d.angle);
    (e.color1, e.color2) = (rgb(d.color1), rgb(d.color2));
    p.dpi = u16::try_from(d.dpi).ok().filter(|v| *v > 0).map(round_dpi);
    let c = &mut p.cooling;
    (c.enabled, c.pump, c.preset) = (d.cooling, pump_mode(d.pump), (d.curve.max(0) as usize).min(cooling::TARGET));
    c.goals = [d.goal0, d.goal1].map(|v| v.round() as u8);
    c.trims = [d.trim0, d.trim1, d.trim2, d.trim3, d.trim4].map(|t| (t.round() as i8).clamp(-cooling::TRIM_MAX, cooling::TRIM_MAX));
}

fn wire_cooling(app: &App, engine: &Arc<Engine>, save: impl Fn() + Clone + 'static) {
    let apply = {
        let (weak, engine) = (app.as_weak(), engine.clone());
        move |change: &dyn Fn(&mut crate::cooling::CoolingConfig)| {
            engine.set_timed(None);
            engine.update(|c| change(&mut c.cooling));
            engine.case.wake();
            push_config(&weak.unwrap(), &engine);
            save();
        }
    };
    let a = apply.clone();
    app.on_cooling_toggled(move |on| a(&|c| c.enabled = on));
    let a = apply.clone();
    app.on_curve_picked(move |i| a(&|c| (c.preset, c.enabled) = (i as usize, true)));
    app.on_pump_picked(move |i| {
        apply(&|c| (c.pump, c.enabled) = (pump_mode(i), true))
    });
}

fn wire_devices(app: &App, engine: &Arc<Engine>, save: impl Fn() + Clone + 'static) {
    let (e, s) = (engine.clone(), save.clone());
    app.on_device_toggled(move |id, on| {
        e.update(|c| c.device_mut(&id).enabled = on);
        s();
    });
    let (e, s) = (engine.clone(), save.clone());
    app.on_openrgb_toggled(move |on| {
        e.update(|c| c.openrgb = on);
        s();
    });
    let (e, s) = (engine.clone(), save.clone());
    app.on_share_toggled(move |on| {
        e.update(|c| c.share = on);
        s();
    });
    app.on_openrgb_install(system::install_openrgb);
    let e = engine.clone();
    app.on_device_dimmed(move |id, v| {
        e.update(|c| c.device_mut(&id).brightness = v / 100.0);
        save();
    });
}

fn wire_calibration(app: &App, engine: &Arc<Engine>, save: impl Fn() + Clone + 'static) {
    fn show(a: &App, gain: [f32; 3]) {
        a.set_gain_r(gain[0] * 100.0);
        a.set_gain_g(gain[1] * 100.0);
        a.set_gain_b(gain[2] * 100.0);
    }
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_calibrate(move |id| {
        let a = weak.unwrap();
        a.set_calibrating(id.clone());
        let Some(slot) = e.slots.iter().find(|s| id == s.driver.id) else { return e.set_focus(Focus::None) };
        a.set_calibrating_name(slot.driver.name.into());
        show(&a, e.config().gain(slot.driver));
        a.invoke_test_picked(Color::from_rgb_u8(255, 255, 255));
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_test_picked(move |c| {
        weak.unwrap().set_test_color(c);
        e.set_focus(Focus::Color(rgb(c)));
    });
    let (weak, e, s) = (app.as_weak(), engine.clone(), save.clone());
    app.on_gain_changed(move || {
        let a = weak.unwrap();
        let gain = [a.get_gain_r(), a.get_gain_g(), a.get_gain_b()].map(|v| (v / 100.0).clamp(0.05, 1.0));
        e.update(|c| c.device_mut(&a.get_calibrating()).gain = Some(gain));
        e.resend();
        s();
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_gain_reset(move || {
        let a = weak.unwrap();
        let id = a.get_calibrating();
        e.update(|c| c.device_mut(&id).gain = None);
        e.resend();
        if let Some(slot) = e.slots.iter().find(|s| id == s.driver.id) {
            show(&a, slot.driver.gain);
        }
        save();
    });
}

fn wire_profiles(app: &App, engine: &Arc<Engine>, save: impl Fn() + Clone + 'static) {
    let edit = {
        let (weak, engine) = (app.as_weak(), engine.clone());
        move |change: &dyn Fn(&mut crate::config::Config)| {
            engine.update(|c| change(c));
            push_config(&weak.unwrap(), &engine);
            save();
        }
    };
    let e = edit.clone();
    let en = engine.clone();
    app.on_profile_applied(move |i| {
        en.set_timed(None);
        e(&|c| c.apply(i as usize))
    });
    let e = edit.clone();
    app.on_profile_renamed(move |i, name| {
        e(&|c| {
            if !name.trim().is_empty() {
                c.rename_profile(i as usize, name.trim());
            }
        })
    });
    let e = edit.clone();
    app.on_profile_removed(move |i| {
        e(&|c| {
            if (i as usize) < c.profiles.len() {
                c.profiles.remove(i as usize);
            }
        })
    });
    let (weak, en) = (app.as_weak(), engine.clone());
    app.on_profile_edited(move |i| {
        if let Some(p) = en.config().profiles.get(i as usize) {
            let a = weak.unwrap();
            a.set_draft(to_draft(p));
            a.set_editing(i);
        }
    });
    let (weak, e) = (app.as_weak(), edit.clone());
    app.on_draft_changed(move || {
        let a = weak.unwrap();
        let (i, d) = (a.get_editing() as usize, a.get_draft());
        e(&|c| c.edit_profile(i, |p| apply_draft(p, &d)))
    });
    let (weak, e) = (app.as_weak(), edit.clone());
    app.on_draft_from_current(move || {
        let i = weak.unwrap().get_editing();
        e(&|c| {
            let now = c.current("");
            c.edit_profile(i as usize, |p| *p = Profile { name: p.name.clone(), hotkey: p.hotkey, dpi: p.dpi, ..now });
        });
        weak.unwrap().invoke_profile_edited(i);
    });
    let (weak, e) = (app.as_weak(), edit.clone());
    app.on_profile_kept(move || {
        e(&|c| c.keep());
        let a = weak.unwrap();
        a.set_notice(t!("« {} » enregistré.", "“{}” saved.", a.get_profile_name()).into());
    });
    let e = edit.clone();
    app.on_profile_reverted(move || e(&|c| c.revert()));
    // les nouveaux profils s'ouvrent aussitôt, pour les nommer
    let (weak, e) = (app.as_weak(), edit.clone());
    app.on_profile_created(move || {
        let i = Cell::new(0);
        e(&|c| i.set(c.create_profile()));
        let a = weak.unwrap();
        a.set_naming(true);
        a.invoke_profile_edited(i.get() as i32);
    });
    let weak = app.as_weak();
    app.on_profile_duplicated(move |i| {
        let new = Cell::new(0);
        edit(&|c| new.set(c.duplicate_profile(i as usize)));
        let a = weak.unwrap();
        // recrée la page : les champs repartent du nouveau profil
        a.set_editing(-1);
        a.set_naming(true);
        a.invoke_profile_edited(new.get() as i32);
    });
}

/// Met à jour la page Profils et le menu de la zone de notification.
/// Un profil qui n'allume que le clavier montre les couleurs du clavier.
fn profile_look(p: &Profile) -> (Color, Color) {
    let keys = p.keys.main_colors().filter(|_| p.keys.only_keyboard());
    keys.map_or_else(|| look(&p.effect), |(a, b)| (color(a), color(b)))
}

fn push_profiles(app: &App, engine: &Engine) {
    let cfg = engine.config();
    let items: Vec<ProfileItem> =
        cfg
            .profiles
            .iter()
            .map(|p| ProfileItem {
                lit: p.lights_on,
                from: profile_look(p).0,
                to: profile_look(p).1,
                keyed: p.lights_on && p.keys.on,
                name: p.name.as_str().into(),
                summary: p.summary().into(),
                active: cfg.active(p),
                modified: cfg.modified() == Some(p.name.as_str()),
                hotkey: auto_ui::key_label(p.hotkey).into(),
            })
            .collect();
    app.set_profile_name(if cfg.profiles.iter().any(|p| p.name == cfg.last) { cfg.last.as_str() } else { "" }.into());
    app.set_profile_modified(cfg.modified().is_some());
    airflow_ui::sync(app.get_profile_names(), items.iter().map(|p| p.name.clone()).collect(), |m| app.set_profile_names(m));
    let example = cfg.profiles.first().map_or(pick("Nom", "Name"), |p| p.name.as_str());
    let exe = std::env::current_exe().unwrap_or_default();
    app.set_command_line(format!("\"{}\" {} \"{example}\"", exe.display(), pick("--profil", "--profile")).into());
    tray::sync_menu(cfg.lights_on, items.iter().map(|p| (p.name.to_string(), p.active)).collect());
    let shown = app.get_profiles();
    let Some(list) = shown.as_any().downcast_ref::<VecModel<ProfileItem>>() else { return };
    if list.row_count() != items.len() {
        return list.set_vec(items);
    }
    for (i, item) in items.into_iter().enumerate() {
        if list.row_data(i).as_ref() != Some(&item) {
            list.set_row_data(i, item);
        }
    }
}

fn wire_settings(app: &App, engine: &Arc<Engine>, save: impl Fn() + Clone + 'static) {
    app.set_version(update::VERSION.into());
    let (weak, e, s) = (app.as_weak(), engine.clone(), save.clone());
    app.on_language_picked(move |i| {
        let choice = [Lang::Auto, Lang::French, Lang::English][i.clamp(0, 2) as usize];
        e.update(|c| c.lang = choice);
        lang::set(choice);
        push_config(&weak.unwrap(), &e);
        s();
    });
    let engine = engine.clone();
    app.on_updates_toggled(move |on| {
        engine.update(|c| c.updates = on);
        save();
    });
    let weak = app.as_weak();
    app.on_update_clicked(move || {
        let a = weak.unwrap();
        if a.get_update_version().is_empty() { update::check_now() } else { update::install_now() }
        a.set_update_busy(true);
    });
    let weak = app.as_weak();
    app.on_autostart_toggled(move |on| {
        let a = weak.unwrap();
        a.set_notice(system::set_autostart(on).err().map_or(String::new(), |e| t!("Démarrage automatique : {e}", "Start with Windows: {e}")).into());
        a.set_autostart(system::autostart());
    });
    let weak = app.as_weak();
    app.on_dynamic_lighting_off(move || {
        let a = weak.unwrap();
        a.set_notice(system::disable_dynamic_lighting().err().map_or(String::new(), |e| t!("Éclairage dynamique : {e}", "Dynamic Lighting: {e}")).into());
        a.set_dynamic_lighting(system::dynamic_lighting());
    });
}

/// Dessine le plan : chaque LED est un halo doux additionné sur fond sombre.
fn preview(engine: &Engine, light: &mut Vec<[f32; 3]>) -> Image {
    let (w, h) = ((CANVAS.0 * PREVIEW_SCALE) as usize, (CANVAS.1 * PREVIEW_SCALE) as usize);
    light.clear();
    light.resize(w * h, [0.0; 3]);
    let cfg = engine.config();
    for slot in &engine.slots {
        let (zones, frame) = {
            let s = slot.state();
            (s.zones.clone(), s.frame.clone())
        };
        if !cfg.device(slot.driver.id).enabled {
            continue;
        }
        let leds = zones.iter().flat_map(|z| z.leds.iter().map(move |l| (z, l)));
        for ((zone, led), c) in leds.zip(frame.iter()) {
            if zone_hidden(&cfg, slot.driver.id, zone) {
                continue;
            }
            // chaque lueur reste dans son cadre, pour ne pas déborder sur les voisins
            let [x, y, zw, zh] = zone_rect(&cfg, slot.driver.id, zone);
            let single = zone.leds.len() == 1;
            let r = if single { zh / 2.0 } else { 4.0 };
            let inset = |size: f32| (r * 0.75).min(size / 2.0);
            let (px, py) = (x + inset(zw) + led[0] * (zw - 2.0 * inset(zw)), y + inset(zh) + led[1] * (zh - 2.0 * inset(zh)));
            let radius = r * PREVIEW_SCALE;
            let stretch = if single { zw / zh } else { 1.0 };
            glow(light, w, h, px * PREVIEW_SCALE, py * PREVIEW_SCALE, radius, stretch, *c);
        }
    }
    let mut buf = SharedPixelBuffer::<slint::Rgb8Pixel>::new(w as u32, h as u32);
    for (px, l) in buf.make_mut_slice().iter_mut().zip(light.iter()) {
        let f = |v: f32, base: f32| (base + v).min(255.0) as u8;
        *px = slint::Rgb8Pixel { r: f(l[0], 10.0), g: f(l[1], 11.0), b: f(l[2], 14.0) };
    }
    Image::from_rgb8(buf)
}

#[allow(clippy::too_many_arguments)]
fn glow(light: &mut [[f32; 3]], w: usize, h: usize, cx: f32, cy: f32, r: f32, stretch: f32, c: Rgb) {
    if c == Rgb::BLACK {
        return;
    }
    let range = |c: f32, r: f32, max: usize| ((c - r).max(0.0) as usize)..((c + r + 1.0).max(0.0) as usize).min(max);
    for y in range(cy, r, h) {
        for x in range(cx, r * stretch, w) {
            let (dx, dy) = ((x as f32 - cx) / (r * stretch), (y as f32 - cy) / r);
            let k = 1.0 - dx * dx - dy * dy;
            if k > 0.0 {
                let k = k * k;
                let l = &mut light[y * w + x];
                for (l, v) in l.iter_mut().zip([c.r, c.g, c.b]) {
                    *l = l.max(v as f32 * k);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_can_be_typed() {
        let orange = Some(Color::from_rgb_u8(255, 136, 0));
        assert_eq!((parse_hex("#FF8800"), parse_hex(" ff8800 ")), (orange, orange));
        assert_eq!((parse_hex("#F80"), parse_hex("+F8800"), parse_hex("rouge"), parse_hex("éé")), (None, None, None, None));
    }

    #[test]
    fn items_snap_to_their_neighbours() {
        let other = [[100.0, 50.0, 20.0, 20.0]];
        // bord contre bord, puis milieu contre milieu
        assert_eq!(snap([121.0, 80.0, 10.0, 10.0], &other), ([120.0, 80.0], [120.0, -1.0]));
        assert_eq!(snap([105.8, 10.0, 10.0, 10.0], &other), ([105.0, 10.0], [110.0, -1.0]));
        assert_eq!(snap([150.0, 90.0, 10.0, 10.0], &other), ([150.0, 90.0], [-1.0, -1.0]));
        assert_eq!(snap([1.0, 1.0, 10.0, 10.0], &[]), ([1.0, 1.0], [-1.0, -1.0]));
    }

    #[test]
    fn undo_goes_back_one_gesture_at_a_time() {
        let at = |x: f32| -> Placing { ([("a".to_string(), [x, 0.0, 1.0, 1.0])].into(), Default::default()) };
        let mut u = Undo::default();
        assert_eq!((u.available(&at(0.0)), u.back(&at(0.0))), (false, None));
        u.mark(at(0.0), "");
        assert!(!u.available(&at(0.0)), "un simple clic n'est pas un changement");
        // trois crans au clavier : un seul geste
        for x in [0.0, 1.0, 2.0] {
            u.mark(at(x), "pousser a");
        }
        u.mark(at(3.0), "");
        assert_eq!(u.back(&at(9.0)), Some(at(3.0)));
        assert_eq!(u.back(&at(3.0)), Some(at(0.0)));
        assert_eq!(u.back(&at(0.0)), None);
    }
}
