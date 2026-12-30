//! Page Refroidissement : températures cibles, calibrage et suivi de l'encrassement.

use crate::airflow_ui::sync;
use crate::alerts::row_name;
use crate::calibrate::FANS;
use crate::care::{Care, ALL};
use crate::cooling::GOALS;
use crate::engine::Engine;
use crate::fan_link::HEADERS;
use crate::lang::{self, decimal, percent, pick};
use crate::t;
use crate::target::Loop;
use crate::ui::{App, CalItem, CareItem};
use crate::{history, system};
use slint::ComponentHandle;
use std::sync::Arc;

/// Demi-largeur d'une plage à éviter, en points de %.
const AROUND: f32 = 5.0;

fn band(duty: f32) -> (u8, u8) {
    ((duty - AROUND).clamp(0.0, 100.0) as u8, (duty + AROUND).clamp(0.0, 100.0) as u8)
}

fn goal_text(name: &str, state: Option<Loop>, goal: f32) -> String {
    let Some(l) = state else { return t!("{name} : pas de mesure.", "{name}: no reading.") };
    let t = t!("{name} à {:.0} °C", "{name} at {:.0} °C", l.temp);
    if l.idle {
        t!("{t}, sous la cible : ventilateurs au minimum.", "{t}, below target: fans at minimum.")
    } else if l.stuck {
        t!("{t} : cible trop basse, même à {:.0} %. Monte-la un peu.", "{t}: target too low, even at {:.0}%. Raise it a little.", l.duty)
    } else if (l.temp - goal).abs() < 1.0 {
        t!("{t} : cible tenue à {:.0} %.", "{t}: target held at {:.0}%.", l.duty)
    } else if l.temp < goal {
        t!("{t} : il y a de la marge, ça ralentit ({:.0} %).", "{t}: some headroom, slowing down ({:.0}%).", l.duty)
    } else {
        t!("{t} : au-dessus de la cible, ça accélère ({:.0} %).", "{t}: above target, speeding up ({:.0}%).", l.duty)
    }
}

fn signed(v: f32) -> String {
    let v = if v.abs() < 0.05 { 0.0 } else { v };
    format!("{}{} °C", if v > 0.0 { "+" } else { "" }, decimal(v))
}

fn care_rows(c: &Care, now: u64) -> Vec<CareItem> {
    let mut rows: Vec<CareItem> = ALL
        .into_iter()
        .map(|w| {
            let (drift, gain) = (c.drift(w, now), c.gain(w));
            let (value, note, high) = match (drift, gain, c.learning(now)) {
                (Some(d), ..) if c.high(w, d) => (signed(d), w.advice(), true),
                (Some(d), ..) => (signed(d), pick("Comme d'habitude, à effort égal.", "As usual, for the same load."), false),
                (None, Some(g), _) => (signed(g), pick("Par rapport à avant le nettoyage.", "Compared with before cleaning."), false),
                (None, None, Some(_)) => ("–".into(), pick("Référence en cours.", "Baseline in progress."), false),
                (None, None, None) => ("–".into(), pick("Pas encore assez de moments comparables.", "Not enough comparable moments yet."), false),
            };
            CareItem { name: w.name().into(), value: value.into(), note: note.into(), high }
        })
        .collect();
    let paces: Vec<f32> = (0..FANS).filter_map(|i| c.pace(i)).collect();
    let slow = (0..FANS).filter(|i| c.slow(*i)).count();
    let worst = paces.iter().copied().fold(f32::INFINITY, f32::min);
    let (value, note) = match (paces.is_empty(), slow) {
        (true, _) => ("–".into(), t!("Lance d'abord le calibrage, puis laisse tourner une heure.", "Run the calibration first, then let it run for an hour.")),
        (_, 0) => (percent((worst.min(1.0) * 100.0).round()), t!("De leur vitesse au calibrage.", "Of their speed at calibration.")),
        (_, n) => (percent((worst * 100.0).round()), t!("{n} plus lent{} qu'au calibrage : poussière ou usure.", "{n} slower than at calibration{}: dust or wear.", if n > 1 { pick("s", "") } else { "" })),
    };
    rows.push(CareItem { name: pick("Ventilateurs", "Fans").into(), value: value.into(), note: note.into(), high: slow > 0 });
    rows
}

fn date(at: u64) -> String {
    let t = system::local_time(at);
    if lang::en() { format!("{}-{:02}-{:02}", t[0], t[1], t[3]) } else { format!("{:02}/{:02}/{}", t[3], t[1], t[0]) }
}

pub fn push(app: &App, engine: &Engine) {
    let (cfg, case, now) = (engine.config(), engine.case.state(), history::now());
    let goals = cfg.cooling.goals();
    let mut lines = vec![goal_text(pick("Liquide", "Coolant"), case.target.liquid, goals[0])];
    if cfg.airflow.control {
        lines.push(goal_text(pick("Carte graphique", "Graphics card"), case.target.card, goals[1]));
    }
    if case.sweep.is_some() {
        lines = vec![t!("Calibrage en cours, la cible reprend ensuite.", "Calibration running, the target resumes afterwards.")];
    }
    app.set_goal_text(if !cfg.cooling.targeted() || !cfg.cooling.enabled { String::new() } else { lines.join("\n") }.into());

    let rows = engine.care(|c| {
        app.set_care_since(match c.learning(now) {
            Some(d) => t!("Référence depuis le {}, encore {d} jour{}.", "Baseline since {}, {d} day{} left.", date(c.start), if d > 1 { "s" } else { "" }),
            None => t!("Comparé aux deux semaines après le {}.", "Compared with the two weeks after {}.", date(c.start)),
        }.into());
        care_rows(c, now)
    });
    sync(app.get_care(), rows, |m| app.set_care(m));

    let items = (0..FANS).map(|i| {
        let speeds = cfg.airflow.speeds[i];
        let avoid = if i == 0 { None } else { cfg.airflow.avoid[i - 1] };
        CalItem {
            name: row_name(engine, i).into(),
            text: speeds.map_or(t!("Pas encore mesuré", "Not measured yet"), |s| s.text()).into(),
            avoid: avoid.map_or(String::new(), |(a, b)| t!("évite {a} à {b} %", "avoids {a} to {b}%")).into(),
        }
    });
    sync(app.get_cal_fans(), items.collect(), |m| app.set_cal_fans(m));
    app.set_cal_running(case.sweep.is_some());
    app.set_cal_progress(case.sweep.as_ref().map_or(0.0, |s| s.progress()));
    app.set_cal_text(case.sweep.as_ref().map_or(lang::show(&case.sweep_text), |s| t!("Mesure à {} %…", "Measuring at {}%…", s.duty())).into());
    match case.listen {
        Some((h, d, _)) => {
            let rpm = case.headers[h].0;
            app.set_listen_text(t!("{d} % : {rpm} tr/min", "{d}%: {rpm} rpm").into());
        }
        // arrêt automatique, ou PC trop chaud
        None if app.get_listening() >= 0 => app.set_listening(-1),
        None => {}
    }
}

/// `changed` redessine la fenêtre et enregistre.
pub fn wire(app: &App, engine: &Arc<Engine>, changed: impl Fn() + Clone + 'static) {
    let ranges = GOALS.map(|(a, b)| (a as f32, b as f32));
    app.set_goal_min_liquid(ranges[0].0);
    app.set_goal_max_liquid(ranges[0].1);
    app.set_goal_min_gpu(ranges[1].0);
    app.set_goal_max_gpu(ranges[1].1);
    let (weak, e, done) = (app.as_weak(), engine.clone(), changed.clone());
    app.on_goals_changed(move || {
        let a = weak.unwrap();
        e.update(|c| c.cooling.goals = [a.get_goal_liquid(), a.get_goal_gpu()].map(|v| v.round() as u8));
        e.case.wake();
        done();
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_calibrate_fans(move |on| {
        e.case.calibrate(on);
        push(&weak.unwrap(), &e);
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_listen(move |row, duty| {
        // la ligne 0 est le radiateur, piloté par le H115i
        let at = usize::try_from(row - 1).ok().filter(|h| *h < HEADERS.len());
        e.case.listen(at.map(|h| (h, duty.round() as u8)));
        push(&weak.unwrap(), &e);
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_avoid(move |row, duty| {
        let Some(h) = usize::try_from(row - 1).ok().filter(|h| *h < HEADERS.len()) else { return };
        e.update(|c| c.airflow.avoid[h] = (duty > 0.0).then(|| band(duty.round())));
        e.case.listen(None);
        weak.unwrap().set_listening(-1);
        push(&weak.unwrap(), &e);
        changed();
    });
    let (weak, e) = (app.as_weak(), engine.clone());
    app.on_cleaned(move || {
        e.care(|c| c.cleaned(history::now()));
        push(&weak.unwrap(), &e);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_match_the_state() {
        let l = |duty, temp, idle, stuck| Some(Loop { duty, temp, idle, stuck });
        assert!(goal_text("Liquide", l(25.0, 31.0, true, false), 36.0).contains("minimum"));
        assert!(goal_text("Liquide", l(45.0, 36.2, false, false), 36.0).ends_with("cible tenue à 45 %."));
        assert!(goal_text("Liquide", l(68.0, 33.0, false, true), 30.0).contains("trop basse"));
        assert!(goal_text("Liquide", l(31.0, 33.0, false, false), 36.0).contains("ralentit") && goal_text("Liquide", l(31.0, 38.0, false, false), 36.0).contains("accélère"));
        assert!(goal_text("Liquide", None, 30.0).contains("pas de mesure"));
        assert_eq!((signed(1.26).as_str(), signed(-0.04).as_str(), signed(-2.0).as_str()), ("+1,3 °C", "0,0 °C", "-2,0 °C"));
        assert_eq!((band(45.0), band(98.0)), ((40, 50), (93, 100)));
        let rows = care_rows(&Care::default(), 0);
        assert!(rows.len() == 4 && rows.iter().all(|r| !r.high && r.value == "–"));
    }
}
