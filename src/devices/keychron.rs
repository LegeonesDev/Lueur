//! Keychron V6 Ultra 8K en USB, firmware d'origine (canal « raw HID »).
//! Protocole : OpenRGB, QMKKeychronController (GPL-2.0-or-later) et le firmware
//! Keychron/zmk (branche rtl8762g). Rien n'est écrit en mémoire flash.
//!
//! Limite du firmware d'origine : il ignore la luminosité par touche. On règle
//! donc la luminosité globale sur la LED la plus vive de l'image.

use super::{open_hid, RgbDevice, Zone};
use crate::types::Rgb;
use anyhow::{bail, ensure, Result};
use hidapi::HidDevice;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const EFFECT_PER_KEY: u8 = 23;
const CHANNEL_RGB: u8 = 3;
const ID_BRIGHTNESS: u8 = 1;
const ID_EFFECT: u8 = 2;

const ISO: [(u8, u8); 109] = [
    (0, 0), (15, 0), (27, 0), (39, 0), (51, 0), (65, 0), (77, 0), (89, 0), (101, 0), (113, 0), (125, 0), (137, 0),
    (149, 0), (180, 0), (192, 0), (204, 0), (216, 0), (228, 0), (240, 0), (252, 0), (0, 15), (12, 15), (24, 15), (36, 15),
    (48, 15), (60, 15), (72, 15), (84, 15), (96, 15), (108, 15), (120, 15), (132, 15), (144, 15), (168, 15), (180, 15), (192, 15),
    (204, 15), (216, 15), (228, 15), (240, 15), (252, 15), (1, 26), (13, 26), (25, 26), (37, 26), (49, 26), (61, 26), (73, 26),
    (85, 26), (97, 26), (109, 26), (121, 26), (133, 26), (145, 26), (168, 26), (180, 26), (192, 26), (204, 26), (216, 26), (228, 26),
    (240, 26), (2, 38), (14, 38), (26, 38), (38, 38), (50, 38), (62, 38), (74, 38), (86, 38), (98, 38), (110, 38), (122, 38),
    (134, 38), (150, 38), (216, 38), (228, 38), (240, 38), (252, 32), (1, 49), (13, 49), (24, 49), (36, 49), (48, 49), (60, 49),
    (72, 49), (84, 49), (96, 49), (108, 49), (120, 49), (132, 49), (168, 49), (192, 49), (216, 49), (228, 49), (240, 49), (0, 61),
    (13, 61), (27, 61), (75, 61), (120, 61), (133, 61), (144, 61), (168, 61), (180, 61), (192, 61), (204, 61), (222, 61), (240, 61),
    (252, 55),
];

const ANSI: [(u8, u8); 108] = [
    (0, 0), (15, 0), (27, 0), (39, 0), (51, 0), (65, 0), (77, 0), (89, 0), (101, 0), (113, 0), (125, 0), (137, 0),
    (149, 0), (180, 0), (192, 0), (204, 0), (216, 0), (228, 0), (240, 0), (252, 0), (0, 15), (12, 15), (24, 15), (36, 15),
    (48, 15), (60, 15), (72, 15), (84, 15), (96, 15), (108, 15), (120, 15), (132, 15), (144, 15), (168, 15), (180, 15), (192, 15),
    (204, 15), (216, 15), (228, 15), (240, 15), (252, 15), (1, 26), (13, 26), (25, 26), (37, 26), (49, 26), (61, 26), (73, 26),
    (85, 26), (97, 26), (109, 26), (121, 26), (133, 26), (145, 26), (168, 26), (180, 26), (192, 26), (204, 26), (216, 26), (228, 26),
    (240, 26), (2, 38), (14, 38), (26, 38), (38, 38), (50, 38), (62, 38), (74, 38), (86, 38), (98, 38), (110, 38), (122, 38),
    (134, 38), (168, 38), (216, 38), (228, 38), (240, 38), (252, 32), (3, 49), (24, 49), (36, 49), (48, 49), (60, 49), (72, 49),
    (84, 49), (96, 49), (108, 49), (120, 49), (132, 49), (168, 49), (192, 49), (216, 49), (228, 49), (240, 49), (0, 61), (13, 61),
    (27, 61), (75, 61), (120, 61), (133, 61), (144, 61), (168, 61), (180, 61), (192, 61), (204, 61), (222, 61), (240, 61), (252, 55),
];

/// Effet et luminosité d'origine, lus une seule fois.
static BEFORE: OnceLock<(u8, u8)> = OnceLock::new();

pub struct Keyboard {
    dev: HidDevice,
    led_count: usize,
    firmware: String,
    ready: bool,
    brightness: Option<u8>,
    sent: Vec<[u8; 3]>,
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let dev = open_hid(0x3434, 0x0C61, Some(0xFF60), Some(0x61))?;
    let mut k = Keyboard { dev, led_count: 0, firmware: String::new(), ready: false, brightness: None, sent: vec![] };
    let r = k.command(&[0xA8, 0x05], 2)?;
    k.led_count = u16::from_be_bytes([r[3], r[4]]) as usize;
    if k.positions().is_none() {
        // certaines versions répondent sans octet d'état
        k.led_count = u16::from_be_bytes([r[2], r[3]]) as usize;
    }
    ensure!(k.positions().is_some(), "nombre de LED inattendu ({})", k.led_count);
    let fw = k.command(&[0xA1], 1)?;
    k.firmware = fw[1..].iter().take_while(|b| **b != 0).filter(|b| b.is_ascii_graphic() || **b == b' ').map(|b| *b as char).collect();
    let before = (k.get(ID_EFFECT)?, k.get(ID_BRIGHTNESS)?);
    BEFORE.get_or_init(|| before);
    Ok(Box::new(k))
}

fn hsv_bytes(c: Rgb) -> ([u8; 3], u8) {
    let (h, s, v) = c.to_hsv();
    let v = (v * 255.0 + 0.5) as u8;
    ([(h * 256.0) as u32 as u8, (s * 255.0 + 0.5) as u8, v], v)
}

impl Keyboard {
    fn positions(&self) -> Option<&'static [(u8, u8)]> {
        match self.led_count {
            109 => Some(&ISO),
            108 => Some(&ANSI),
            _ => None,
        }
    }

    fn command(&self, payload: &[u8], echo: usize) -> Result<[u8; 32]> {
        let mut buf = [0u8; 33];
        buf[1..=payload.len()].copy_from_slice(payload);
        self.dev.write(&buf)?;
        let end = Instant::now() + Duration::from_millis(500);
        let mut rx = [0u8; 32];
        while Instant::now() < end {
            // ignore les messages destinés à un autre programme
            if self.dev.read_timeout(&mut rx, 100)? > 0 && rx[..echo] == payload[..echo] {
                return Ok(rx);
            }
        }
        bail!("clavier : pas de réponse")
    }

    fn get(&self, id: u8) -> Result<u8> {
        Ok(self.command(&[0x08, CHANNEL_RGB, id], 3)?[3])
    }

    fn set(&self, id: u8, v: u8) -> Result<()> {
        self.command(&[0x07, CHANNEL_RGB, id, v], 3).map(|_| ())
    }
}

impl RgbDevice for Keyboard {
    fn zones(&self) -> Vec<Zone> {
        let leds = self.positions().unwrap_or(&[]).iter().map(|(x, y)| [*x as f32 / 252.0, *y as f32 / 61.0]).collect();
        vec![Zone { id: "keys".into(), name: "Clavier".into(), leds, default_rect: [16.0, 124.0, 210.0, 52.0] }]
    }

    fn details(&self) -> String {
        format!("{} touches, firmware {}", self.led_count, self.firmware)
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        if !self.ready {
            self.command(&[0xA8, 0x08, 0], 2)?;
            self.set(ID_EFFECT, EFFECT_PER_KEY)?;
            self.ready = true;
        }
        let hsv: Vec<([u8; 3], u8)> = colors.iter().map(|c| hsv_bytes(*c)).collect();
        let max = hsv.iter().map(|h| h.1).max().unwrap_or(0);
        let frame: Vec<[u8; 3]> = hsv.iter().map(|h| h.0).collect();
        for (i, chunk) in frame.chunks(9).enumerate() {
            let at = i * 9;
            if self.sent.get(at..at + chunk.len()) == Some(chunk) {
                continue;
            }
            let mut p = vec![0xA8, 0x0A, at as u8, chunk.len() as u8];
            p.extend(chunk.iter().flatten());
            self.command(&p, 2)?;
        }
        self.sent = frame;
        if self.brightness != Some(max) {
            self.set(ID_BRIGHTNESS, max)?;
            self.brightness = Some(max);
        }
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(33)
    }

    fn release(&mut self) {
        if let Some((effect, brightness)) = BEFORE.get() {
            let _ = self.set(ID_BRIGHTNESS, *brightness);
            let _ = self.set(ID_EFFECT, *effect);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hue_bytes() {
        assert_eq!(hsv_bytes(Rgb::new(255, 0, 0)), ([0, 255, 255], 255));
        assert_eq!(hsv_bytes(Rgb::new(0, 0, 255)).0, [170, 255, 255]);
        assert_eq!(hsv_bytes(Rgb::new(255, 255, 255)).0, [0, 0, 255]);
    }
}
