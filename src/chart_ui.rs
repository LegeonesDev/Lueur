//! Graphique de la page Refroidissement : courbes à déplacer et historique.

use crate::airflow_ui::sync;
use crate::cooling::{interpolate, Which};
use crate::engine::Engine;
use crate::history::{self, Cell, POINTS, STEPS};
use crate::lang::{self, pick};
use crate::{system, t};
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
/// `kind` : 0 radiateur, 1 boîtier, 5 radiateur avec son écart ; historique : 10 fois
/// la durée (`history::STEPS`), plus 2 à 4 pour la série.
fn path(engine: &Engine, kind: i32, ratio: f32) -> String {
    let mut s = String::new();
    let mut draw = |start: bool, x: f32, y: f32| s += &format!("{} {:.2} {:.2} ", if start { "M" } else { "L" }, x * 100.0 * ratio, 100.0 - y);
    if (2..5).contains(&(kind % 10)) {
        let (series, span) = (kind as usize % 10 - 2, kind as usize / 10);
        let now = history::now() / STEPS[span];
        // une mesure toutes les 5 s tombe parfois à cheval sur deux cases
        let hole = if span == 0 { 4 } else { 1 };
        let mut last = None;
        for c in engine.history(span) {
            let Some(t) = c.mean(series) else { continue };
            let x = 1.0 - now.saturating_sub(c.at) as f32 / (POINTS - 1) as f32;
            if x < 0.0 {
                continue;
            }
            let y = at(HISTORY_AXIS, t) * 100.0;
            let joined = last.is_some_and(|l| c.at - l <= hole);
            draw(!joined, x, y);
            if !joined {
                // une mesure isolée reste visible
                draw(false, x + 0.001, y);
            }
            last = Some(c.at);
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

/// Ce que montre l'historique à cet endroit (0 = le début, 1 = maintenant).
fn read(cells: &[Cell], now: u64, x: f32, span: usize) -> String {
    let back = ((1.0 - x.clamp(0.0, 1.0)) * (POINTS - 1) as f32).round() as u64;
    let at = now / STEPS[span] - back;
    let t = system::local_time(at * STEPS[span]);
    let when = match (span, back * STEPS[0]) {
        (0, s @ 0..=59) => t!("Il y a {s} s", "{s} s ago"),
        (0, s) => t!("Il y a {} min", "{} min ago", s / 60),
        (1, _) => t!("À {:02}:{:02}", "At {:02}:{:02}", t[4], t[5]),
        _ => if lang::en() { format!("{:02}-{:02} around {}:00", t[1], t[3], t[4]) } else { format!("Le {:02}/{:02} vers {} h", t[3], t[1], t[4]) },
    };
    // la case exacte, sinon sa voisine
    let near = if span == 0 { 2 } else { 0 };
    let Some(c) = cells.iter().rev().filter(|c| c.at.abs_diff(at) <= near).min_by_key(|c| c.at.abs_diff(at)) else {
        return t!("{when} : pas de mesure.", "{when}: no reading.");
    };
    let value = |i: usize| {
        let (mean, max) = (c.mean(i)?, c.max(i)?);
        let peak = if max - mean >= 1.5 { format!(" (max {max:.0})") } else { String::new() };
        Some(format!("{} {mean:.0} °C{peak}", pick(["liquide", "carte graphique", "processeur"], ["coolant", "graphics card", "processor"])[i]))
    };
    t!("{when} : {}", "{when}: {}", (0..3).filter_map(value).collect::<Vec<_>>().join(" · "))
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
    app.on_history_at(move |x, _, span| read(&e.history(span as usize), history::now(), x, span as usize).into());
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_reads_in_words() {
        let (now, mut h) = (1_800_000_000, history::History::default());
        for t in (now - 7200..=now).step_by(5) {
            h.add(t, [Some(if t % 600 == 0 { 36.0 } else { 31.0 }), None, Some(55.0)]);
        }
        let at = |x, span| read(&h.span(span), now, x, span);
        assert_eq!(at(1.0, 0), "Il y a 0 s : liquide 36 °C · processeur 55 °C");
        assert!(at(0.4, 0).starts_with("Il y a 35 min : liquide 31 °C"));
        assert!(at(0.99, 1).starts_with("À ") && at(0.99, 1).contains("liquide 31 °C"), "{}", at(0.99, 1));
        assert!(at(1.0, 2).starts_with("Le ") && at(1.0, 2).contains("vers"), "{}", at(1.0, 2));
        assert!(at(1.0 - 1.0 / 719.0, 2).contains("liquide 31 °C (max 36)"), "{}", at(1.0 - 1.0 / 719.0, 2));
        assert!(at(0.2, 1).ends_with("pas de mesure."));
        assert!(read(&[], now, 0.0, 2).ends_with("pas de mesure."));
    }
}
