//! Keychron V6 Ultra 8K en USB, firmware d'origine (canal « raw HID »).
//! Protocole : OpenRGB, QMKKeychronController (GPL-2.0-or-later) et le firmware
//! Keychron/zmk (branche rtl8762g). Rien n'est écrit en mémoire flash.
//!
//! Limite du firmware d'origine : il ignore la luminosité par touche. On règle
//! donc la luminosité globale sur la LED la plus vive de l'image.
//! Pour éteindre vraiment une touche, on passe par son mode à deux zones : la
//! première garde une couleur par touche, la seconde réagit à la frappe, donc
//! reste noire au repos et s'éclaire brièvement quand on appuie.

use super::{open_hid, RgbDevice, Zone};
use crate::types::Rgb;
use anyhow::{bail, ensure, Result};
use hidapi::HidDevice;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const EFFECT_PER_KEY: u8 = 23;
const EFFECT_ZONES: u8 = 24;
const EFFECT_ON_PRESS: u8 = 18;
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

/// Commandes du canal A8. Jamais 0x02, qui enregistre en mémoire flash.
const LOCKS_GET: u8 = 0x03;
const LOCKS_SET: u8 = 0x04;
const ZONES_INFO: u8 = 0x0B;
const ZONES_GET: u8 = 0x0C;
const ZONES_SET: u8 = 0x0D;
const LIST_GET: u8 = 0x0E;
const LIST_SET: u8 = 0x0F;
/// Touches par message, effets par zone et octets par effet.
const PER_MESSAGE: usize = 28;
const LIST: usize = 5;
const ITEM: usize = 8;

type List = [u8; LIST * ITEM];

/// Réglages d'origine, lus une seule fois.
struct Before {
    effect: u8,
    brightness: u8,
    /// Voyants : éteints, puis teinte, saturation, valeur.
    locks: [u8; 4],
    /// Zone de chaque touche, puis effets des deux zones.
    zones: Option<(Vec<u8>, [List; 2])>,
}
static BEFORE: OnceLock<Before> = OnceLock::new();

/// Une zone avec un seul effet.
fn list(effect: u8, hue: u8, sat: u8, speed: u8) -> List {
    let mut l = [0; LIST * ITEM];
    l[..4].copy_from_slice(&[effect, hue, sat, speed]);
    l[4..8].copy_from_slice(&5000u32.to_le_bytes());
    l
}

pub struct Keyboard {
    dev: HidDevice,
    led_count: usize,
    firmware: String,
    ready: bool,
    brightness: Option<u8>,
    sent: Vec<[u8; 3]>,
    /// Zone envoyée pour chaque touche : 0 allumée, 1 éteinte.
    dark: Vec<u8>,
    locks: bool,
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let dev = open_hid(0x3434, 0x0C61, Some(0xFF60), Some(0x61))?;
    let mut k = Keyboard { dev, led_count: 0, firmware: String::new(), ready: false, brightness: None, sent: vec![], dark: vec![], locks: true };
    let r = k.command(&[0xA8, 0x05], 2)?;
    k.led_count = u16::from_be_bytes([r[3], r[4]]) as usize;
    if k.positions().is_none() {
        // certaines versions répondent sans octet d'état
        k.led_count = u16::from_be_bytes([r[2], r[3]]) as usize;
    }
    ensure!(k.positions().is_some(), "nombre de LED inattendu ({})", k.led_count);
    let fw = k.command(&[0xA1], 1)?;
    k.firmware = fw[1..].iter().take_while(|b| **b != 0).filter(|b| b.is_ascii_graphic() || **b == b' ').map(|b| *b as char).collect();
    if BEFORE.get().is_none() {
        let l = k.command(&[0xA8, LOCKS_GET], 2)?;
        let before = Before { effect: k.get(ID_EFFECT)?, brightness: k.get(ID_BRIGHTNESS)?, locks: [l[4], l[5], l[6], l[7]], zones: k.zones_before().ok() };
        let _ = BEFORE.set(before);
    }
    Ok(Box::new(k))
}

fn hsv_bytes(c: Rgb) -> ([u8; 3], u8) {
    let (h, s, v) = c.to_hsv();
    let v = (v * 255.0 + 0.5) as u8;
    ([(h * 256.0) as u32 as u8, (s * 255.0 + 0.5) as u8, v], v)
}

/// Teinte et saturation les plus répandues parmi les touches allumées.
fn usual(keys: &[([u8; 3], u8)]) -> [u8; 2] {
    let mut count = std::collections::BTreeMap::new();
    for (c, _) in keys.iter().filter(|k| k.1 > 0) {
        *count.entry([c[0], c[1]]).or_insert(0) += 1;
    }
    count.into_iter().max_by_key(|(_, n)| *n).map_or([0, 0], |(c, _)| c)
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

    /// Commande du canal A8 qui répond 0 quand elle est acceptée.
    fn custom(&self, payload: &[u8]) -> Result<[u8; 32]> {
        let r = self.command(payload, 2)?;
        ensure!(r[2] == 0, "clavier : commande {:#04x} refusée", payload[1]);
        Ok(r)
    }

    fn zones_before(&self) -> Result<(Vec<u8>, [List; 2])> {
        let info = self.command(&[0xA8, ZONES_INFO], 2)?;
        ensure!(info[3] >= 2 && info[4] as usize == LIST, "clavier sans zones");
        let mut zones = vec![];
        while zones.len() < self.led_count {
            let n = (self.led_count - zones.len()).min(PER_MESSAGE);
            zones.extend(&self.custom(&[0xA8, ZONES_GET, zones.len() as u8, n as u8])?[3..3 + n]);
        }
        let mut lists = [[0; LIST * ITEM]; 2];
        for (z, l) in lists.iter_mut().enumerate() {
            for (at, n) in [(0, 3), (3, 2)] {
                let r = self.custom(&[0xA8, LIST_GET, z as u8, at as u8, n as u8])?;
                l[at * ITEM..(at + n) * ITEM].copy_from_slice(&r[3..3 + n * ITEM]);
            }
        }
        Ok((zones, lists))
    }

    fn set_zones(&self, zones: &[u8]) -> Result<()> {
        for (i, chunk) in zones.chunks(PER_MESSAGE).enumerate() {
            let mut p = vec![0xA8, ZONES_SET, (i * PER_MESSAGE) as u8, chunk.len() as u8];
            p.extend(chunk);
            self.custom(&p)?;
        }
        Ok(())
    }

    fn set_list(&self, zone: u8, l: &List) -> Result<()> {
        for (at, n) in [(0, 3), (3, 2)] {
            let mut p = vec![0xA8, LIST_SET, zone, at as u8, n as u8];
            p.extend(&l[at * ITEM..(at + n) * ITEM]);
            self.custom(&p)?;
        }
        Ok(())
    }

    /// Le mode à deux zones existe sur ce clavier.
    fn zoned() -> bool {
        BEFORE.get().is_some_and(|b| b.zones.is_some())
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
            if Self::zoned() {
                self.set_list(0, &list(EFFECT_PER_KEY, 0, 0, 127))?;
            }
            self.dark.clear();
        }
        let hsv: Vec<([u8; 3], u8)> = colors.iter().map(|c| hsv_bytes(*c)).collect();
        let max = hsv.iter().map(|h| h.1).max().unwrap_or(0);
        // tout éteint : la luminosité suffit, inutile de changer les zones
        let dark: Vec<u8> = hsv.iter().map(|h| (h.1 == 0 && max > 0) as u8).collect();
        if Self::zoned() && self.dark != dark {
            let flash = usual(&hsv);
            self.set_list(1, &list(EFFECT_ON_PRESS, flash[0], flash[1], 255))?;
            self.set_zones(&dark)?;
            self.dark = dark;
        }
        if !self.ready {
            self.set(ID_EFFECT, if Self::zoned() { EFFECT_ZONES } else { EFFECT_PER_KEY })?;
            self.ready = true;
        }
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

    fn locks(&mut self, on: bool) -> Result<()> {
        if let Some(b) = BEFORE.get().filter(|_| on != self.locks) {
            let [off, h, s, v] = b.locks;
            self.custom(&[0xA8, LOCKS_SET, if on { off } else { off | 3 }, h, s, v])?;
            self.locks = on;
        }
        Ok(())
    }

    fn release(&mut self) {
        let _ = self.locks(true);
        if let Some(b) = BEFORE.get() {
            let _ = self.set(ID_BRIGHTNESS, b.brightness);
            let _ = self.set(ID_EFFECT, b.effect);
            if let Some((zones, lists)) = &b.zones {
                let _ = self.set_zones(zones);
                let _ = (self.set_list(0, &lists[0]), self.set_list(1, &lists[1]));
            }
        }
        (self.ready, self.brightness) = (false, None);
        self.sent.clear();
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

    #[test]
    fn pressed_dark_keys_take_the_usual_color() {
        let keys = [Rgb::BLACK, Rgb::BLACK, Rgb::BLACK, Rgb::new(0, 0, 255), Rgb::new(255, 0, 0), Rgb::new(255, 0, 0)].map(hsv_bytes);
        assert_eq!(usual(&keys), [0, 255], "rouge, jamais le noir");
        assert_eq!(usual(&[]), [0, 0]);
        assert_eq!(list(18, 1, 2, 255)[..9], [18, 1, 2, 255, 0x88, 0x13, 0, 0, 0]);
    }
}
