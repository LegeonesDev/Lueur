//! Côté Lueur du pilotage des ventilateurs de la carte mère. L'assistant ne
//! tourne que si on pilote, si on teste une prise ou si la page est affichée.

use crate::cooling;
use crate::devices::sys::{self, Pipe};
use crate::engine::Engine;
use crate::fan_link::*;
use anyhow::{bail, Result};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const PERIOD: Duration = Duration::from_secs(1);
/// Un peu moins que la limite de l'assistant.
pub const TEST_TIME: Duration = Duration::from_secs(12);
/// On n'arrête pas un ventilateur si le PC chauffe.
const TEST_MAX: (f32, f32) = (70.0, 42.0);

#[derive(Clone, Default)]
pub struct State {
    pub online: bool,
    pub message: String,
    pub headers: Readings,
    /// Prise à l'arrêt, et jusqu'à quand.
    pub test: Option<(usize, Instant)>,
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
        control || self.watched.load(Relaxed) || self.lock().test.is_some()
    }

    pub fn run(&self, engine: &Engine) {
        let mut link: Option<Pipe> = None;
        let (mut used, mut retry) = (Instant::now(), Instant::now());
        let mut duty = [None; HEADERS.len()];
        while !engine.quitting() {
            let cfg = engine.config();
            let s = engine.sensors();
            let hot = s.gpu.is_none_or(|t| t > TEST_MAX.0) || s.cooling.is_none_or(|c| c.liquid > TEST_MAX.1);
            {
                let mut st = self.lock();
                // les capteurs mettent une seconde à arriver : on ne juge qu'une fois lus
                let refused = hot && s.gpu.is_some();
                if st.test.is_some_and(|t| Instant::now() >= t.1 || refused) {
                    st.test = None;
                }
            }
            if self.needed(cfg.airflow.control) {
                used = Instant::now();
            } else if used.elapsed() > Duration::from_secs(20) && link.take().is_some() {
                *self.lock() = State::default();
            }
            if link.is_none() && used.elapsed() < PERIOD && Instant::now() >= retry {
                match open() {
                    Ok(l) => link = Some(l),
                    Err(e) => self.failed(&e, &mut retry),
                }
            }
            if let Some(l) = &link {
                let target = match (s.gpu, s.cooling) {
                    (Some(gpu), Some(c)) if cfg.airflow.control => Some(cooling::case_duty(cfg.cooling.preset, gpu, c.liquid)),
                    _ => None, // sans capteur, le BIOS décide
                };
                let mut st = self.lock();
                let mut order: Order = std::array::from_fn(|i| ramp(&mut duty[i], target.map(|t| cooling::trimmed(t, cfg.airflow.trims[i + 1])), st.headers[i].1));
                if let Some((h, _)) = st.test.filter(|_| !hot) {
                    order[h] = STOP;
                }
                drop(st);
                match exchange(l, order) {
                    Ok(headers) => {
                        st = self.lock();
                        (st.online, st.headers) = (true, headers);
                        st.message.clear();
                    }
                    Err(e) => {
                        link = None;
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
        *self.lock() = State { message: format!("{e:#}"), ..State::default() };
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

fn open() -> Result<Pipe> {
    let link = sys::start_helper(PIPE, TASK)?;
    let line = link.read_line(Duration::from_secs(10))?;
    if line != "OK" {
        bail!("{}", line.split_once(';').map_or("l'assistant ne répond pas", |p| p.1));
    }
    Ok(link)
}

fn exchange(link: &Pipe, order: Order) -> Result<Readings> {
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
    Ok(decode(&b))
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
