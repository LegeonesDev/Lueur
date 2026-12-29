//! Graphique de la page Refroidissement : courbes à déplacer et historique.

use crate::airflow_ui::sync;
use crate::cooling::{interpolate, Which};
use crate::engine::{Engine, HISTORY, HISTORY_STEP};
use crate::ui::{App, CurvePoint};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::sync::Arc;

const HISTORY_TAB: i32 = 2;
/// Températures aux deux bouts de l'axe : courbes en x, historique en y.
const RADIATOR_AXIS: (f32, f32) = (20.0, 60.0);
const CASE_AXIS: (f32, f32) = (30.0, 90.0);
const HISTORY_AXIS: (f32, f32) = (20.0, 100.0);

fn at(axis: (f32, f32), t: f32) -> f32 {
    ((t - axis.0) / (axis.1 - axis.0)).clamp(0.0, 1.0)
}

fn tab(app: &App) -> (Which, (f32, f32)) {
    if app.get_chart_tab() == 0 { (Which::Radiator, RADIATOR_AXIS) } else { (Which::Case, CASE_AXIS) }
}

/// Tracé dans une boîte de 100 de haut et `100 * ratio` de large.
/// `kind` : 0 radiateur, 1 boîtier, 2 à 4 historique, 5 radiateur avec son écart.
fn path(engine: &Engine, kind: i32, ratio: f32) -> String {
    let mut s = String::new();
    let mut draw = |start: bool, x: f32, y: f32| s += &format!("{} {:.2} {:.2} ", if start { "M" } else { "L" }, x * 100.0 * ratio, 100.0 - y);
    if (2..5).contains(&kind) {
        let samples = engine.history();
        let missing = HISTORY - samples.len();
        let mut start = true;
        for (i, sample) in samples.iter().enumerate() {
            let t = sample[kind as usize - 2];
            if t.is_nan() {
                start = true;
                continue;
            }
            draw(start, (missing + i) as f32 / (HISTORY - 1) as f32, at(HISTORY_AXIS, t) * 100.0);
            start = false;
        }
        return s;
    }
    let cooling = engine.config().cooling;
    let (axis, curve) = match kind {
        0 => (RADIATOR_AXIS, cooling.shown(Which::Radiator)),
        1 => (CASE_AXIS, cooling.shown(Which::Case)),
        _ if cooling.trims[0] == 0 => return s,
        _ => (RADIATOR_AXIS, cooling.curve().to_vec()),
    };
    draw(true, 0.0, interpolate(&curve, axis.0));
    for (t, d) in curve.iter().filter(|p| p.0 as f32 > axis.0 && (p.0 as f32) < axis.1) {
        draw(false, at(axis, *t as f32), *d as f32);
    }
    draw(false, 1.0, interpolate(&curve, axis.1));
    s
}

/// Ce que montre l'historique à cet endroit (0 = il y a une heure, 1 = maintenant).
fn read(engine: &Engine, x: f32) -> String {
    let samples = engine.history();
    let back = ((1.0 - x.clamp(0.0, 1.0)) * (HISTORY - 1) as f32).round() as usize;
    let Some(s) = samples.len().checked_sub(back + 1).map(|i| samples[i]) else { return "Pas encore de mesure à ce moment-là.".into() };
    let seconds = back as u64 * HISTORY_STEP.as_secs();
    let when = match seconds {
        0..=59 => format!("Il y a {seconds} s"),
        _ => format!("Il y a {} min", seconds / 60),
    };
    let known = ["liquide", "carte graphique", "processeur"].iter().zip(s).filter(|v| !v.1.is_nan());
    let list: Vec<String> = known.map(|(name, t)| format!("{name} {t:.0} °C")).collect();
    format!("{when} : {}", list.join(" · "))
}

/// `changed` : redessine aussi les courbes.
pub fn push(app: &App, engine: &Engine, changed: bool) {
    let history = app.get_chart_tab() == HISTORY_TAB;
    let s = engine.sensors();
    let ((which, axis), cooling) = (tab(app), engine.config().cooling);
    let points = cooling.points(which).map(|(t, d)| CurvePoint { x: at(axis, t as f32), temp: t as i32, duty: d as i32 });
    sync(app.get_chart_points(), points.to_vec(), |m| app.set_chart_points(m));
    let now = if which == Which::Radiator { s.cooling.map(|c| c.liquid) } else { s.gpu };
    app.set_chart_marker(now.filter(|_| !history).map_or(-1.0, |t| at(axis, t)));
    if changed || history {
        app.set_chart_rev(app.get_chart_rev().wrapping_add(1));
    }
}

pub fn wire(app: &App, engine: &Arc<Engine>, changed: impl Fn() + 'static) {
    let e = engine.clone();
    app.on_chart_path(move |kind, _, ratio| path(&e, kind, ratio).into());
    let e = engine.clone();
    app.on_history_at(move |x, _| read(&e, x).into());
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_chart_tab_changed(move || {
        let a = weak.unwrap();
        a.set_chart_points(ModelRc::new(VecModel::default()));
        push(&a, &e, true);
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_chart_moved(move |i, duty| {
        let (which, _) = tab(&weak.unwrap());
        let duty = duty.round().clamp(0.0, 100.0) as u8;
        if e.config().cooling.points(which).get(i as usize).is_none_or(|p| p.1 == duty) {
            return;
        }
        e.update(|c| {
            c.cooling.move_point(which, i as usize, duty);
            c.cooling.enabled |= which == Which::Radiator;
        });
        e.case.wake();
        changed();
    });
}
