//! Page « Flux d'air » : schéma du boîtier, prises de la carte mère et repérage.

use crate::airflow::{self, advice, balance, verdict, CaseFan, Plug, Sim, Source, CASE, IMAGE};
use crate::cooling::TRIM_MAX;
use crate::engine::Engine;
use crate::fan_link::{HEADERS, TASK};
use crate::lang::{self, percent, pick};
use crate::ui::{App, CoolItem, FanItem, HeaderItem, TipItem, ZoneItem};
use crate::{chart_ui, system, t};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedPixelBuffer, VecModel};
use std::sync::Arc;
use std::time::Instant;

fn rect(r: [f32; 4]) -> ZoneItem {
    ZoneItem { x: r[0], y: r[1], w: r[2], h: r[3], ..Default::default() }
}

/// Chaque ventilateur avec sa vitesse, si on la connaît.
fn speeds(engine: &Engine) -> Vec<(CaseFan, Option<f32>)> {
    let (s, case) = (engine.sensors(), engine.case.state());
    let rpm = |f: &CaseFan| match f.source {
        Source::Unknown => None,
        Source::Header(i) => case.headers.get(i as usize).filter(|_| case.online).map(|h| h.0 as f32),
        Source::Radiator => s.cooling.map(|c| (c.fans[0].0 as f32 + c.fans[1].0 as f32) / 2.0),
    };
    engine.config().airflow.fans.into_iter().map(|f| (rpm(&f), f)).map(|(r, f)| (f, r)).collect()
}

/// Remplace seulement les lignes changées : un glissement en cours n'est pas coupé.
pub fn sync<T: Clone + PartialEq + 'static>(model: ModelRc<T>, items: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    match model.as_any().downcast_ref::<VecModel<T>>() {
        Some(list) if list.row_count() == items.len() => {
            for (i, item) in items.into_iter().enumerate() {
                if list.row_data(i).as_ref() != Some(&item) {
                    list.set_row_data(i, item);
                }
            }
        }
        _ => set(ModelRc::new(VecModel::from(items))),
    }
}

fn label(source: Source) -> String {
    match source {
        Source::Unknown => t!("prise inconnue", "unknown header"),
        Source::Header(i) => HEADERS.get(i as usize).copied().unwrap_or("?").into(),
        Source::Radiator => "H115i".into(),
    }
}

pub fn push(app: &App, engine: &Engine) {
    let (cfg, case, fans) = (engine.config().airflow, engine.case.state(), speeds(engine));
    let testing = app.get_air_test();
    let items = fans.iter().map(|(f, rpm)| {
        let [x, y, w, h] = f.rect();
        FanItem {
            name: f.name.as_str().into(),
            x,
            y,
            w,
            h,
            arrow: f.arrow(),
            wall: f.wall() as i32,
            intake: f.intake,
            big: f.size >= 140,
            source: match f.source {
                Source::Unknown => -1,
                Source::Header(i) => i as i32,
                Source::Radiator => HEADERS.len() as i32,
            },
            note: rpm.map_or(label(f.source), |r| t!("{r:.0} tr/min", "{r:.0} rpm")).into(),
            linked: testing >= 0 && f.source == Source::Header(testing as u8),
        }
    });
    sync(app.get_air_fans(), items.collect(), |m| app.set_air_fans(m));
    let headers = HEADERS.iter().enumerate().map(|(i, name)| {
        let n = fans.iter().filter(|(f, _)| f.source == Source::Header(i as u8)).count();
        let (rpm, duty) = case.headers[i];
        HeaderItem {
            name: (*name).into(),
            speed: if case.online { t!("{rpm} tr/min · {duty} %", "{rpm} rpm · {duty}%") } else { "–".into() }.into(),
            fans: match n {
                0 => t!("à repérer", "to identify"),
                1 => t!("1 ventilateur", "1 fan"),
                n => t!("{n} ventilateurs", "{n} fans"),
            }
            .into(),
        }
    });
    sync(app.get_air_headers(), headers.collect(), |m| app.set_air_headers(m));
    app.set_air_found(!fans.is_empty() && fans.iter().all(|(f, _)| f.source != Source::Unknown));
    let cooling = engine.config().cooling;
    let rows = (0..=HEADERS.len()).map(|i| {
        let source = if i == 0 { Source::Radiator } else { Source::Header(i as u8 - 1) };
        let names: Vec<&str> = fans.iter().filter(|(f, _)| f.source == source).map(|(f, _)| f.name.as_str()).collect();
        let speed = match i {
            0 => engine.sensors().cooling.map(|c| ((c.fans[0].0 + c.fans[1].0) / 2, c.fans[0].1.max(c.fans[1].1))),
            i => Some(case.headers[i - 1]).filter(|_| case.online),
        };
        CoolItem {
            named: !names.is_empty(),
            names: if names.is_empty() { t!("Ventilateurs à repérer", "Fans to identify") } else { names.join(", ") }.into(),
            plug: label(source).into(),
            speed: speed.map_or("–".into(), |(rpm, duty)| t!("{rpm} tr/min · {duty} %", "{rpm} rpm · {duty}%")).into(),
            trim: cooling.trims[i] as f32,
            driven: if i == 0 { cooling.enabled && !cooling.targeted() } else { cfg.control },
        }
    });
    let rows: Vec<CoolItem> = rows.collect();
    // écarts changés ailleurs (profil) : lignes recréées, car un curseur déjà touché ne suit plus le modèle
    if app.get_cool_fans().iter().zip(&rows).any(|(a, b)| a.trim != b.trim) {
        app.set_cool_fans(ModelRc::default());
    }
    sync(app.get_cool_fans(), rows, |m| app.set_cool_fans(m));
    app.set_air_outdated(case.outdated);
    app.set_air_control(cfg.control);
    app.set_air_verdict(verdict(balance(&fans)).into());
    app.set_air_message(if case.message.is_empty() { String::new() } else { t!("Prises de la carte mère : {}", "Motherboard headers: {}", lang::show(&case.message)) }.into());
    let plugs: Vec<Plug> = (0..HEADERS.len())
        .filter(|_| cfg.control && case.online)
        .map(|i| Plug { duty: case.headers[i].1, trim: cooling.trims[i + 1], speeds: cfg.speeds[i + 1] })
        .collect();
    let mut tips = advice(&fans, &plugs).into_iter().map(|t| {
        let (row, trim) = t.trim.map_or((-1, 0), |(i, trim)| (i as i32 + 1, trim as i32));
        // le bouton montre le changement, pas l'écart final
        let action = t.trim.map_or(String::new(), |(i, to)| {
            let step = to - plugs[i].trim;
            format!("{} {}{}", HEADERS[i], if step > 0 { "+" } else { "−" }, percent(step.abs()))
        });
        TipItem { text: t.text.into(), row, trim, action: action.into() }
    }).collect::<Vec<_>>();
    // un calibrage ou un repérage change les vitesses : les conseils attendent
    if case.sweep.is_some() || case.test.is_some() {
        tips = app.get_air_tips().iter().collect();
    } else if tips.is_empty() {
        tips.push(TipItem { text: pick("Rien à changer : l'air suit un bon trajet.", "Nothing to change: air follows a good path.").into(), row: -1, ..Default::default() });
    }
    sync(app.get_air_tips(), tips, |m| app.set_air_tips(m));
    let missing = case.message.contains(TASK) || case.message.contains("non installé");
    app.set_air_missing(missing);
    if missing {
        app.set_air_message(pick("Lueur n'a pas encore accès à ces prises. Windows va demander une autorisation, une seule fois.", "Lueur does not have access to these headers yet. Windows will ask for permission, only once.").into());
    }
    let left = case.test.map(|t| t.1.saturating_duration_since(Instant::now()).as_secs() + 1);
    app.set_air_test_running(left.is_some());
    if let Some(name) = HEADERS.get(testing as usize) {
        let rpm = case.headers[testing as usize].0;
        app.set_air_test_text(
            match left {
                _ if !case.online => t!("{name} : assistant indisponible.", "{name}: helper unavailable."),
                Some(s) if rpm > 0 => t!("{name} ralentit : {rpm} tr/min. Encore {s} s.", "{name} is slowing down: {rpm} rpm. {s} s left."),
                Some(s) => t!("{name} est à l'arrêt. Encore {s} s.", "{name} has stopped. {s} s left."),
                None => t!("{name} est repartie : {rpm} tr/min.", "{name} is spinning again: {rpm} rpm."),
            }
            .into(),
        );
    }
}

/// Avance l'animation et la dessine.
pub fn animate(app: &App, engine: &Engine, sim: &mut Sim, dt: f32) {
    let s = engine.sensors();
    sim.set(&speeds(engine), s.gpu.unwrap_or(40.0), s.cooling.map_or(30.0, |c| c.liquid));
    sim.step(dt);
    let mut buf = SharedPixelBuffer::<slint::Rgb8Pixel>::new(IMAGE.0 as u32, IMAGE.1 as u32);
    sim.paint(buf.make_mut_slice());
    app.set_air_picture(Image::from_rgb8(buf));
}

pub fn wire(app: &App, engine: &Arc<Engine>, save: impl Fn() + Clone + 'static) {
    app.set_air_case(rect(CASE));
    app.set_air_gpu(rect(airflow::gpu_rect()));
    push(app, engine);

    let edit = {
        let (weak, engine) = (app.as_weak(), engine.clone());
        let save = save.clone();
        move |change: &dyn Fn(&mut Vec<CaseFan>)| {
            engine.update(|c| change(&mut c.airflow.fans));
            push(&weak.unwrap(), &engine);
            save();
        }
    };
    let on_fan = {
        let (weak, edit) = (app.as_weak(), edit.clone());
        move |change: &dyn Fn(&mut CaseFan)| {
            let i = weak.unwrap().get_air_selected() as usize;
            edit(&|fans| fans.get_mut(i).into_iter().for_each(change));
        }
    };
    let e = edit.clone();
    app.on_fan_moved(move |i, x, y| {
        // x, y : coin du cadre dans le dessin
        e(&|fans| {
            if let Some(f) = fans.get_mut(i as usize) {
                let [_, _, w, h] = f.rect();
                f.place((x + w / 2.0 - CASE[0]) / CASE[2], (y + h / 2.0 - CASE[1]) / CASE[3]);
            }
        })
    });
    let f = on_fan.clone();
    app.on_fan_renamed(move |name| f(&|fan| fan.name = name.trim().into()));
    let f = on_fan.clone();
    app.on_fan_turned(move |intake| f(&|fan| fan.intake = intake));
    let f = on_fan.clone();
    app.on_fan_sized(move |big| {
        f(&|fan| {
            fan.size = if big { 140 } else { 120 };
            fan.place(fan.x, fan.y);
        })
    });
    app.on_fan_sourced(move |s| {
        on_fan(&|fan| {
            fan.source = match s {
                s if s < 0 => Source::Unknown,
                s if (s as usize) < HEADERS.len() => Source::Header(s as u8),
                _ => Source::Radiator,
            }
        })
    });
    let (weak, e, s) = (app.as_weak(), engine.clone(), save.clone());
    app.on_fan_trimmed(move |i, v| {
        let (i, trim) = (i as usize, (v.round() as i8).clamp(-TRIM_MAX, TRIM_MAX));
        e.update(|c| c.cooling.trims.get_mut(i).into_iter().for_each(|t| *t = trim));
        e.case.wake();
        let (a, trim) = (weak.unwrap(), trim as f32);
        let rows = a.get_cool_fans();
        if let Some(row) = rows.row_data(i) {
            rows.set_row_data(i, CoolItem { trim, ..row });
        }
        chart_ui::push(&a, &e, true);
        s();
    });
    let (weak, e, s) = (app.as_weak(), engine.clone(), save.clone());
    app.on_trims_reset(move || {
        e.update(|c| c.cooling.trims = Default::default());
        e.case.wake();
        let a = weak.unwrap();
        push(&a, &e);
        chart_ui::push(&a, &e, true);
        s();
    });
    app.on_air_install(system::install_helper);
    let (e, s) = (engine.clone(), save.clone());
    app.on_air_control_toggled(move |on| {
        e.update(|c| c.airflow.control = on);
        e.case.wake();
        s();
    });
    let (weak, e) = (app.as_weak(), edit.clone());
    app.on_fan_added(move || {
        e(&|fans| {
            let n = fans.iter().filter(|f| f.name.starts_with("be quiet!")).count() + 1;
            let mut f = CaseFan { name: format!("be quiet! {n}"), x: 0.5, y: 0.45, size: 140, intake: true, source: Source::Unknown };
            f.place(0.3 + 0.12 * (n % 5) as f32, 0.4);
            fans.push(f);
        });
        let a = weak.unwrap();
        a.set_air_selected(a.get_air_fans().row_count() as i32 - 1);
    });
    let (weak, e) = (app.as_weak(), edit.clone());
    app.on_fan_removed(move || {
        let a = weak.unwrap();
        let i = a.get_air_selected() as usize;
        a.set_air_selected(-1);
        e(&|fans| {
            if i < fans.len() {
                fans.remove(i);
            }
        });
    });
    // pendant le repérage, un clic relie ou délie le ventilateur
    let weak = app.as_weak();
    app.on_fan_linked(move |i| {
        let header = Source::Header(weak.unwrap().get_air_test() as u8);
        edit(&|fans| {
            if let Some(f) = fans.get_mut(i as usize) {
                f.source = if f.source == header { Source::Unknown } else { header };
            }
        })
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_air_test_header(move |h| {
        let a = weak.unwrap();
        let h = if (h as usize) < HEADERS.len() { h } else { -1 };
        a.set_air_selected(-1);
        a.set_air_test(h);
        e.case.test(usize::try_from(h).ok());
        push(&a, &e);
    });
}
