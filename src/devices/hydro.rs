//! Corsair H115i RGB Platinum : pompe (16 LED), 2 ventilateurs ML (4 LED chacun)
//! et refroidissement. Protocoles : OpenRGB (GPL-2.0-or-later) et liquidctl
//! (GPL-3.0-or-later).

use super::{open_hid, sys::SharedMutex, RgbDevice, Zone};
use crate::cooling::*;
use crate::types::Rgb;
use anyhow::{bail, ensure, Result};
use hidapi::HidDevice;
use std::time::Duration;

pub const CORSAIR_MUTEX: &str = "Global\\CorsairLinkReadWriteGuardMutex";

const LED_COUNT: usize = 24;
/// Le bleu de la pompe et des ML est nettement plus faible que le reste (constaté
/// à l'œil : blanc jaune, violet rose). Valeurs de départ, réglables dans l'app.
pub const GAIN: [f32; 3] = [0.5, 0.42, 1.0];

pub struct Hydro {
    dev: HidDevice,
    lock: SharedMutex,
    seq: u8,
    firmware: String,
    leds_ready: bool,
    emergency: bool,
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    Ok(Box::new(connect()?))
}

pub fn connect() -> Result<Hydro> {
    let dev = open_hid(0x1B1C, 0x0C17, None, None)?;
    let mut h = Hydro { dev, lock: SharedMutex::new(CORSAIR_MUTEX), seq: 0, firmware: String::new(), leds_ready: false, emergency: false };
    let r = h.send(0b000, Some(0xFF), &[])?;
    h.firmware = format!("{}.{}.{}", r[2] >> 4, r[2] & 0xF, r[3]);
    Ok(h)
}

/// CRC-8, polynôme 0x07.
fn crc8(data: &[u8]) -> u8 {
    data.iter().fold(0, |mut crc, b| {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
        crc
    })
}

fn packet(seq: u8, feature: u8, command: Option<u8>, data: &[u8]) -> [u8; 65] {
    let mut buf = [0u8; 65];
    buf[1] = 0x3F;
    buf[2] = (seq << 3) | feature;
    let mut at = 3;
    if let Some(c) = command {
        buf[3] = c;
        at = 4;
    }
    buf[at..at + data.len()].copy_from_slice(data);
    buf[64] = crc8(&buf[2..64]);
    buf
}

fn percent_to_byte(p: u8) -> u8 {
    (p.min(100) as f32 * 2.55 + 0.5) as u8
}

fn cooling_payload(curve: &Curve, pump: PumpMode) -> [u8; 60] {
    let mut d = [0u8; 60];
    d[..8].copy_from_slice(&[0x00, 0xFF, 0x05, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    d[0x1D - 3] = CURVE_POINTS as u8;
    d[0x17 - 3] = pump as u8;
    // mode 0 = courbe interne suivant la température du liquide
    for (mode, profile) in [(0x0B - 3, 0x1E - 3), (0x11 - 3, 0x2C - 3)] {
        d[mode] = 0;
        for (i, (t, p)) in curve.iter().enumerate() {
            d[profile + i * 2] = *t;
            d[profile + i * 2 + 1] = percent_to_byte(*p);
        }
    }
    d
}

fn parse_status(r: &[u8]) -> CoolingStatus {
    let rpm = |i: usize| u16::from_le_bytes([r[i + 1], r[i + 2]]);
    let duty = |i: usize| (r[i] as f32 / 2.55).round() as u8;
    CoolingStatus {
        liquid: r[8] as f32 + r[7] as f32 / 255.0,
        fans: [(rpm(14), duty(14)), (rpm(21), duty(21))],
        pump: (rpm(28), duty(28)),
        emergency: false,
    }
}

fn magic(head: &[u8]) -> [u8; 61] {
    let mut m = [0xFF; 61];
    m[..head.len()].copy_from_slice(head);
    m
}

impl Hydro {
    /// Il arrive que les réponses se décalent de quelques octets (constaté : à peu près
    /// tous les 2000 échanges). Insister n'y change rien, le contrôleur ne se recale
    /// que dans le silence : les pauses s'allongent.
    fn send(&mut self, feature: u8, command: Option<u8>, data: &[u8]) -> Result<[u8; 64]> {
        const PAUSES: [u64; 5] = [20, 60, 150, 300, 600];
        for pause in PAUSES {
            if let Ok(r) = self.send_once(feature, command, data) {
                return Ok(r);
            }
            std::thread::sleep(Duration::from_millis(pause));
        }
        self.send_once(feature, command, data)
    }

    fn send_once(&mut self, feature: u8, command: Option<u8>, data: &[u8]) -> Result<[u8; 64]> {
        self.seq = self.seq % 31 + 1;
        let buf = packet(self.seq, feature, command, data);
        let mut rx = [0u8; 64];
        {
            let _g = self.lock.lock();
            while self.dev.read_timeout(&mut rx, 0)? > 0 {}
            self.dev.write(&buf)?;
            let n = self.dev.read_timeout(&mut rx, 200)?;
            ensure!(n == 64, "H115i : pas de réponse");
        }
        // évite de bloquer le contrôleur (constaté par OpenRGB)
        std::thread::sleep(Duration::from_millis(5));
        if crc8(&rx[1..]) != 0 {
            bail!("H115i : réponse corrompue");
        }
        Ok(rx)
    }

    pub fn status(&mut self) -> Result<CoolingStatus> {
        let s = parse_status(&self.send(0b000, Some(0xFF), &[])?);
        ensure!(s.liquid > 0.0 && s.liquid < 100.0, "H115i : température illisible");
        Ok(s)
    }

    pub fn apply_cooling(&mut self, curve: &Curve, pump: PumpMode) -> Result<()> {
        self.send(0b000, Some(0x14), &cooling_payload(curve, pump))?;
        Ok(())
    }

    fn enable_leds(&mut self) -> Result<()> {
        let mut m1 = magic(&[0x01, 0x01]);
        m1[15..19].fill(0x7F);
        for i in [20, 25, 30, 35, 40, 45] {
            m1[i] = 0x00;
        }
        let m2 = magic(&(0x00..0x28).collect::<Vec<u8>>());
        let m3 = magic(&(0x28..0x50).collect::<Vec<u8>>());
        self.send(0b001, None, &m1)?;
        self.send(0b010, None, &m2)?;
        self.send(0b011, None, &m3)?;
        self.leds_ready = true;
        Ok(())
    }
}

impl RgbDevice for Hydro {
    fn zones(&self) -> Vec<Zone> {
        // positions (colonne, ligne) sur la grille 5x5 de la pompe, LED 0 à 15
        const PUMP: [(u8, u8); 16] = [
            (1, 2), (2, 1), (3, 2), (2, 3), (4, 3), (3, 4), (2, 4), (1, 4),
            (0, 3), (0, 2), (0, 1), (1, 0), (2, 0), (3, 0), (4, 1), (4, 2),
        ];
        let mut z = vec![Zone {
            id: "pump".into(),
            name: "Pompe".into(),
            leds: PUMP.iter().map(|(x, y)| [0.1 + *x as f32 * 0.2, 0.1 + *y as f32 * 0.2]).collect(),
            default_rect: [150.0, 34.0, 26.0, 26.0],
        }];
        for i in 0..2 {
            z.push(Zone {
                id: format!("ml{}", i + 1),
                name: format!("Ventilo ML {}", i + 1),
                leds: super::ring(4, 0.16, false).collect(),
                default_rect: [184.0 + i as f32 * 40.0, 14.0, 36.0, 36.0],
            });
        }
        z
    }

    fn details(&self) -> String {
        format!("firmware {}, {LED_COUNT} LED + refroidissement", self.firmware)
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        if !self.leds_ready {
            self.enable_leds()?;
        }
        for (chunk, feature) in colors.chunks(20).zip([0b100, 0b101]) {
            let data: Vec<u8> = chunk.iter().flat_map(|c| [c.b, c.g, c.r]).collect();
            self.send(feature, None, &data)?;
        }
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(50)
    }

    fn cooling(&mut self, cfg: &CoolingConfig, apply: bool) -> Result<Option<CoolingStatus>> {
        let mut s = self.status()?;
        let was = self.emergency;
        // hystérésis de 5 °C pour ne pas osciller
        self.emergency = s.liquid >= EMERGENCY_TEMP || (was && s.liquid > EMERGENCY_TEMP - 5.0);
        if self.emergency {
            if !was || apply {
                self.apply_cooling(&[(0, 100); CURVE_POINTS], PumpMode::Extreme)?;
            }
        } else if cfg.enabled && (apply || was) {
            self.apply_cooling(&cfg.curve(), cfg.pump)?;
        }
        s.emergency = self.emergency;
        Ok(Some(s))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_reference() {
        assert_eq!(crc8(b"123456789"), 0xF4);
        let p = packet(5, 0b100, None, &[1, 2, 3]);
        assert_eq!(p[2], 0x2C);
        assert_eq!(crc8(&p[2..65]), 0);
    }

    #[test]
    fn cooling_layout_matches_liquidctl() {
        let curve = [(20, 30), (28, 36), (33, 46), (38, 62), (43, 82), (48, 100), (60, 100)];
        let p = packet(1, 0, Some(0x14), &cooling_payload(&curve, PumpMode::Extreme));
        // décalages du protocole, comptés depuis l'octet 0x3F
        let at = |i: usize| p[i + 1];
        assert_eq!(at(0x02), 0x14);
        assert_eq!((at(0x0B), at(0x11)), (0, 0));
        assert_eq!(at(0x17), 2);
        assert_eq!(at(0x1D), 7);
        assert_eq!((at(0x1E), at(0x1F)), (20, percent_to_byte(30)));
        assert_eq!((at(0x2C + 12), at(0x2C + 13)), (60, 255));
    }

    #[test]
    fn status_parsing() {
        let mut r = [0u8; 64];
        r[7] = 127;
        r[8] = 31;
        r[14] = 128;
        r[15..17].copy_from_slice(&900u16.to_le_bytes());
        r[28] = 255;
        r[29..31].copy_from_slice(&2700u16.to_le_bytes());
        let s = parse_status(&r);
        assert!((s.liquid - 31.5).abs() < 0.01);
        assert_eq!(s.fans[0], (900, 50));
        assert_eq!(s.pump, (2700, 100));
    }
}
