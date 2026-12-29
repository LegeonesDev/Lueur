//! Corsair Lighting Node CORE + 6 ventilateurs QL (34 LED chacun).
//! Protocole : OpenRGB, CorsairLightingNodeController (GPL-2.0-or-later).

use super::{open_hid, ring, sys::SharedMutex, RgbDevice, Zone};
use crate::types::Rgb;
use anyhow::{ensure, Result};
use hidapi::HidDevice;
use std::time::{Duration, Instant};

const FANS: usize = 6;
const LEDS_PER_FAN: usize = 34;
const CHANNEL: u8 = 0;

pub struct Node {
    dev: HidDevice,
    lock: SharedMutex,
    firmware: String,
    last_port_state: Option<Instant>,
    sent: Vec<Vec<u8>>,
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let dev = open_hid(0x1B1C, 0x0C1A, None, None)?;
    let mut n = Node { dev, lock: SharedMutex::new(super::hydro::CORSAIR_MUTEX), firmware: String::new(), last_port_state: None, sent: vec![] };
    let r = n.transact(&[0x02])?;
    ensure!(r.len() >= 4, "pas de réponse du Lighting Node");
    n.firmware = format!("{}.{}.{}", r[1], r[2], r[3]);
    Ok(Box::new(n))
}

impl Node {
    fn transact(&self, payload: &[u8]) -> Result<Vec<u8>> {
        let mut buf = [0u8; 65];
        buf[1..=payload.len()].copy_from_slice(payload);
        let _g = self.lock.lock();
        let mut rx = [0u8; 64];
        // vide les réponses destinées à d'autres programmes
        while self.dev.read_timeout(&mut rx, 0)? > 0 {}
        self.dev.write(&buf)?;
        let n = self.dev.read_timeout(&mut rx, 50)?;
        Ok(rx[..n].to_vec())
    }
}

/// Paquets couleur : 50 LED au plus par paquet, un paquet par composante.
fn color_packets(colors: &[Rgb]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for (i, chunk) in colors.chunks(50).enumerate() {
        for (c, get) in [(0u8, (|p: &Rgb| p.r) as fn(&Rgb) -> u8), (1, |p| p.g), (2, |p| p.b)] {
            let mut p = vec![0x32, CHANNEL, (i * 50) as u8, chunk.len() as u8, c];
            p.extend(chunk.iter().map(get));
            out.push(p);
        }
    }
    out
}

impl RgbDevice for Node {
    fn zones(&self) -> Vec<Zone> {
        (0..FANS)
            .map(|i| {
                // avant : 4 au centre, 12 en couronne ; arrière : 6 puis 12, en miroir
                let leds = ring(4, 0.14, false)
                    .chain(ring(12, 0.46, false))
                    .chain(ring(6, 0.2, true))
                    .chain(ring(12, 0.46, true))
                    .collect();
                Zone {
                    id: format!("fan{}", i + 1),
                    name: format!("Ventilo QL {}", i + 1),
                    leds,
                    default_rect: [16.0 + (i % 3) as f32 * 40.0, 14.0 + (i / 3) as f32 * 40.0, 36.0, 36.0],
                }
            })
            .collect()
    }

    fn details(&self) -> String {
        format!("Lighting Node CORE, firmware {}, {} LED", self.firmware, FANS * LEDS_PER_FAN)
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        if self.last_port_state.is_none_or(|t| t.elapsed() > Duration::from_secs(4)) {
            ensure!(!self.transact(&[0x38, CHANNEL, 0x02])?.is_empty(), "Lighting Node muet");
            self.last_port_state = Some(Instant::now());
            self.sent.clear();
        }
        // seuls les paquets modifiés repartent
        let packets = color_packets(colors);
        for (i, p) in packets.iter().enumerate() {
            if self.sent.get(i) != Some(p) {
                self.transact(p)?;
            }
        }
        self.sent = packets;
        ensure!(!self.transact(&[0x33, 0xFF])?.is_empty(), "Lighting Node muet");
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(33)
    }

    fn release(&mut self) {
        let _ = self.transact(&[0x38, CHANNEL, 0x01]);
        let _ = self.transact(&[0x33, 0xFF]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_cover_every_led_once() {
        let colors: Vec<Rgb> = (0..FANS * LEDS_PER_FAN).map(|i| Rgb::new(i as u8, 1, 2)).collect();
        let p = color_packets(&colors);
        assert_eq!(p.len(), 15);
        assert!(p.iter().all(|x| x.len() <= 64));
        let reds: Vec<u8> = p.iter().filter(|x| x[4] == 0).flat_map(|x| x[5..].to_vec()).collect();
        assert_eq!(reds, (0..204).map(|i| i as u8).collect::<Vec<_>>());
        assert_eq!(p[12][2], 200);
        assert_eq!(p[12][3], 4);
    }
}
