//! Côté Lueur du pilotage des ventilateurs de la carte mère. L'assistant ne
//! tourne que si on pilote, si on teste une prise ou si la page est affichée.

use crate::calibrate::{skip, Sweep, FANS};
use crate::config::Config;
use crate::cooling::trimmed;
use crate::devices::sys::{self, Pipe};
use crate::engine::{Engine, Sensors};
use crate::fan_link::*;
use crate::target::Target;
use crate::tray;
use anyhow::{bail, Result};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_secs(1);
/// Un peu moins que la limite de l'assistant.
pub const TEST_TIME: Duration = Duration::from_secs(12);
/// On n'arrête pas un ventilateur si le PC chauffe.
const TEST_MAX: (f32, f32) = (70.0, 42.0);
/// Une écoute oubliée s'arrête seule.
const LISTEN: Duration = Duration::from_secs(60);
/// Écart à partir duquel le H115i reçoit une nouvelle puissance.
const HOLD_STEP: f32 = 2.0;

#[derive(Clone, Default)]
pub struct State {
    pub online: bool,
    pub message: String,
    /// L'assistant installé ne sait pas lire le processeur.
    pub outdated: bool,
    pub headers: Readings,
    /// Prise à l'arrêt, et jusqu'à quand.
    pub test: Option<(usize, Instant)>,
    /// Calibrage en cours, et ce qu'il faut en dire.
    pub sweep: Option<Sweep>,
    pub sweep_text: String,
    /// Prise écoutée à une puissance fixe, et jusqu'à quand.
    pub listen: Option<(usize, u8, Instant)>,
    /// Mode « Cible ».
    pub target: Target,
}

#[derive(Default)]
pub struct CaseFans {
    state: Mutex<State>,
    wake: Condvar,
    /// Vrai quand la page est affichée.
    pub watched: AtomicBool,
}

impl CaseFans {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn state(&self) -> State {
        self.lock().clone()
    }

    pub fn wake(&self) {
        self.wake.notify_all();
    }

    pub fn watch(&self, on: bool) {
        if self.watched.swap(on, Relaxed) != on {
            self.wake();
        }
    }

    /// Arrête une prise quelques secondes ; `None` interrompt le test.
    pub fn test(&self, header: Option<usize>) {
        self.lock().test = header.filter(|h| *h < HEADERS.len()).map(|h| (h, Instant::now() + TEST_TIME));
        self.wake();
    }

    pub fn needed(&self, control: bool) -> bool {
        let busy = |s: MutexGuard<State>| s.test.is_some() || s.sweep.is_some() || s.listen.is_some();
        control || self.watched.load(Relaxed) || busy(self.lock())
    }

    /// Lance ou arrête le calibrage.
    pub fn calibrate(&self, on: bool) {
        let mut st = self.lock();
        (st.test, st.listen) = (None, None);
        if on {
            (st.sweep, st.sweep_text) = (Some(Sweep::new(Instant::now())), String::new());
        } else if st.sweep.take().is_some() {
            st.sweep_text = "Calibrage arrêté, rien n'a changé.".into();
        }
        drop(st);
        self.wake();
    }

    /// Fait tourner une prise à cette puissance ; `None` = retour à la normale.
    pub fn listen(&self, at: Option<(usize, u8)>) {
        let at = at.filter(|(h, _)| *h < HEADERS.len());
        self.lock().listen = at.map(|(h, d)| (h, d.clamp(MIN_DUTY, 100), Instant::now() + LISTEN));
        self.wake();
    }

    /// Avance le calibrage, ou l'interrompt si le PC travaille.
    fn sweep(&self, engine: &Engine, cfg: &Config, s: &Sensors, hot: bool) {
        let mut st = self.lock();
        let Some(mut sweep) = st.sweep.take() else { return };
        let radiator = s.cooling.filter(|_| cfg.cooling.enabled);
        let stop = if engine.game().is_some() {
            "un jeu est ouvert"
        } else if hot && s.gpu.is_some() && s.cooling.is_some() {
            "le PC chauffe, réessaie quand il sera au repos"
        } else if s.gpu.is_none() || s.cooling.is_none() {
            if sweep.wait(Instant::now()) {
                st.sweep = Some(sweep);
                return;
            }
            "il manque la température du liquide ou de la carte graphique"
        } else {
            ""
        };
        if !stop.is_empty() {
            st.sweep_text = format!("Calibrage interrompu : {stop}.");
            return;
        }
        // les mesures ne comptent qu'une fois l'assistant connecté
        if !st.online {
            st.sweep = Some(Sweep::new(Instant::now()));
            return;
        }
        let mean = radiator.map_or(0, |c| ((c.fans[0].0 as u32 + c.fans[1].0 as u32) / 2) as u16);
        let rpm: [u16; FANS] = std::array::from_fn(|i| if i == 0 { mean } else { st.headers[i - 1].0 });
        let Some(found) = sweep.tick(Instant::now(), rpm) else {
            st.sweep = Some(sweep);
            return;
        };
        st.sweep_text = "Calibrage terminé.".into();
        drop(st);
        engine.update(|c| {
            for (i, (old, new)) in c.airflow.speeds.iter_mut().zip(found).enumerate() {
                if i > 0 || radiator.is_some() {
                    *old = Some(new);
                }
            }
        });
        engine.care(|c| c.recalibrated());
        tray::changed();
    }

    /// Puissance imposée au radiateur : calibrage, sinon mode « Cible ».
    fn hold(&self, engine: &Engine, cfg: &Config, sent: &mut Option<f32>) {
        let st = self.lock();
        let sweeping = st.sweep.as_ref().map(|s| s.duty() as f32);
        let wanted = sweeping.or(st.target.liquid.map(|l| l.duty)).filter(|_| cfg.cooling.enabled);
        drop(st);
        let same = matches!((*sent, wanted), (Some(a), Some(b)) if (a - b).abs() < HOLD_STEP) || (sent.is_none() && wanted.is_none());
        if !same {
            *sent = wanted;
            engine.set_hold(wanted.map(|d| d.round() as u8));
        }
    }

    pub fn run(&self, engine: &Engine) {
        let mut link: Option<(Pipe, bool)> = None;
        let (mut used, mut retry) = (Instant::now(), Instant::now());
        let mut duty = [None; HEADERS.len()];
        let mut cpu: Option<f32> = None;
        let (mut target, mut stepped, mut held) = (Target::default(), Instant::now(), None);
        while !engine.quitting() {
            if engine.timed_out() {
                tray::changed();
            }
            let cfg = engine.live();
            let s = engine.sensors();
            let hot = s.gpu.is_none_or(|t| t > TEST_MAX.0) || s.cooling.is_none_or(|c| c.liquid > TEST_MAX.1);
            {
                let mut st = self.lock();
                // les capteurs mettent une seconde à arriver : on ne juge qu'une fois lus
                let refused = hot && s.gpu.is_some();
                if st.test.is_some_and(|t| Instant::now() >= t.1 || refused) {
                    st.test = None;
                }
                if st.listen.is_some_and(|l| Instant::now() >= l.2 || refused) {
                    st.listen = None;
                }
                if cfg.cooling.targeted() {
                    let radiator = s.cooling.map_or(40.0, |c| c.fans[0].1 as f32);
                    let case = duty.iter().flatten().copied().fold(MIN_DUTY as f32, f32::max);
                    target.step(&cfg.cooling, s.cooling.map(|c| c.liquid), s.gpu, (radiator, case), stepped.elapsed().as_secs_f32());
                } else {
                    target = Target::default();
                }
                stepped = Instant::now();
                st.target = target;
            }
            self.sweep(engine, &cfg, &s, hot);
            self.hold(engine, &cfg, &mut held);
            if self.needed(cfg.airflow.control) || engine.measuring.load(Relaxed) {
                used = Instant::now();
            } else if used.elapsed() > Duration::from_secs(20) && link.take().is_some() {
                let mut st = self.lock();
                *st = State { target: st.target, sweep_text: std::mem::take(&mut st.sweep_text), ..State::default() };
                drop(st);
                cpu = None;
                engine.set_cpu(None);
            }
            if link.is_none() && used.elapsed() < PERIOD && Instant::now() >= retry {
                match open() {
                    Ok(l) => link = Some(l),
                    Err(e) => self.failed(&e, &mut retry),
                }
            }
            if let Some((l, with_cpu)) = &link {
                let wanted = match (s.gpu, s.cooling) {
                    (Some(gpu), Some(c)) if cfg.airflow.control => Some(match target.card {
                        Some(l) => cfg.cooling.case_goal(l.duty, gpu, c.liquid, cpu),
                        None => cfg.cooling.case_duty(gpu, c.liquid, cpu),
                    }),
                    _ => None, // sans capteur, le BIOS décide
                };
                let mut st = self.lock();
                let mut order: Order = std::array::from_fn(|i| {
                    let goal = wanted.map(|t| trimmed(t, cfg.cooling.trims[i + 1]));
                    match ramp(&mut duty[i], goal, st.headers[i].1) {
                        BIOS => BIOS,
                        d => skip(d.max(cfg.airflow.speeds[i + 1].map_or(MIN_DUTY, |s| s.floor())), cfg.airflow.avoid[i]),
                    }
                });
                if let Some(sweep) = &st.sweep {
                    order = [sweep.duty(); HEADERS.len()];
                }
                if let Some((h, d, _)) = st.listen {
                    order[h] = d;
                }
                if let Some((h, _)) = st.test.filter(|_| !hot) {
                    order[h] = STOP;
                }
                drop(st);
                match exchange(l, order, *with_cpu) {
                    Ok((headers, heat)) => {
                        // lissé sur quelques secondes : un processeur fait des pics très brefs
                        cpu = heat.map(|t| cpu.map_or(t, |old| old + (t - old) * 0.2));
                        engine.set_cpu(cpu);
                        st = self.lock();
                        (st.online, st.headers, st.outdated) = (true, headers, !with_cpu);
                        st.message.clear();
                    }
                    Err(e) => {
                        link = None;
                        cpu = None;
                        engine.set_cpu(None);
                        self.failed(&e, &mut retry);
                    }
                }
            }
            let guard = self.lock();
            if !engine.quitting() {
                drop(self.wake.wait_timeout(guard, PERIOD));
            }
        }
    }

    fn failed(&self, e: &anyhow::Error, retry: &mut Instant) {
        let mut st = self.lock();
        let sweep_text = if st.sweep.is_some() { "Calibrage interrompu : prises de la carte mère indisponibles.".into() } else { std::mem::take(&mut st.sweep_text) };
        *st = State { message: format!("{e:#}"), sweep_text, target: st.target, ..State::default() };
        *retry = Instant::now() + Duration::from_secs(15);
    }
}

/// Monte vite, redescend doucement : pas de ventilateur qui fait le yoyo.
fn ramp(duty: &mut Option<f32>, target: Option<u8>, measured: u8) -> u8 {
    *duty = target.map(|t| {
        let from = duty.unwrap_or(measured as f32);
        from + (t as f32 - from).clamp(-2.0, 10.0)
    });
    duty.map_or(BIOS, |d| (d.round() as u8).clamp(MIN_DUTY, 100))
}

/// Canal ouvert, et si l'assistant donne la température du processeur.
fn open() -> Result<(Pipe, bool)> {
    let link = sys::start_helper(PIPE, TASK)?;
    let line = link.read_line(Duration::from_secs(10))?;
    match line.as_str() {
        HELLO => Ok((link, true)),
        HELLO_V1 => Ok((link, false)),
        _ => bail!("{}", line.split_once(';').map_or("l'assistant ne répond pas", |p| p.1)),
    }
}

fn exchange(link: &Pipe, order: Order, with_cpu: bool) -> Result<(Readings, Option<f32>)> {
    let t = Duration::from_secs(4);
    link.write(&order)?;
    if link.read_byte(t)? != b'.' {
        let line = link.read_line(t).unwrap_or_default();
        bail!("{}", line.split_once(';').map_or("assistant arrêté", |p| p.1));
    }
    let mut b = [0; READINGS_SIZE];
    for v in &mut b {
        *v = link.read_byte(t)?;
    }
    let heat = if with_cpu { link.read_byte(t)? } else { 0 };
    Ok((decode(&b), (heat > 0).then_some(heat as f32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_is_smooth_and_bounded() {
        let mut d = None;
        assert_eq!(ramp(&mut d, None, 57), BIOS);
        assert_eq!(ramp(&mut d, Some(100), 57), 67);
        assert_eq!(ramp(&mut d, Some(30), 57), 65);
        for _ in 0..50 {
            ramp(&mut d, Some(5), 57);
        }
        assert_eq!(ramp(&mut d, Some(5), 57), MIN_DUTY);
        assert_eq!(ramp(&mut d, None, 57), BIOS);
        assert_eq!(d, None);
    }
}
