//! Logitech G502 X PLUS, via son récepteur LIGHTSPEED ou son câble (HID++ 2.0).
//! Protocole : OpenRGB, LogitechHIDPP20Controller (GPL-2.0-or-later).
//! Le profil embarqué (DPI, boutons) n'est pas modifié : le DPI d'un profil de Lueur est
//! provisoire. Celui de l'utilisateur est gardé dans un fichier jusqu'à ce qu'il soit rendu.

use super::{RgbDevice, Zone};
use crate::config::Config;
use crate::types::Rgb;
use anyhow::{bail, ensure, Context, Result};
use hidapi::{HidApi, HidDevice};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SW_ID: u8 = 0x0A;
const LONG: u8 = 0x11;
/// DPI permis par la souris, et leur pas.
const DPI: (u16, u16, u16) = (100, 25600, 50);
/// DPI de l'utilisateur, à rendre ; le premier niveau dit si le fichier a été lu.
static OWN_DPI: Mutex<Option<Option<u16>>> = Mutex::new(None);

fn own_file() -> PathBuf {
    Config::folder().join("souris-dpi.txt")
}

fn own_dpi() -> Option<u16> {
    let read = || std::fs::read_to_string(own_file()).ok()?.trim().parse().ok().filter(|v| (DPI.0..=DPI.1).contains(v));
    *OWN_DPI.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(read)
}

/// Retenu avant de changer le DPI : si Lueur est coupé net, il le rendra la fois suivante.
fn keep_dpi(own: Option<u16>) -> Result<()> {
    match own {
        Some(v) => std::fs::write(own_file(), v.to_string())?,
        None => drop(std::fs::remove_file(own_file())),
    }
    *OWN_DPI.lock().unwrap_or_else(|e| e.into_inner()) = Some(own);
    Ok(())
}

pub struct Mouse {
    dev: HidDevice,
    index: u8,
    rgb: u8,
    leds: u8,
    wireless_status: u8,
    battery: u8,
    dpi: u8,
    /// DPI demandé et accepté par la souris.
    dpi_set: Option<u16>,
    zone_ids: Vec<u8>,
    effects: u8,
    ready: bool,
    painted: bool,
    link: &'static str,
}

/// Cherche la souris : câble d'abord, récepteur ensuite.
pub fn connect() -> Result<Mouse> {
    let api = HidApi::new()?;
    let mut last = anyhow::anyhow!("non branchée");
    for (pid, index, link) in [(0xC095u16, 0xFFu8, "câble"), (0xC547, 0x01, "sans fil")] {
        let Some(info) = api.device_list().find(|d| d.vendor_id() == 0x046D && d.product_id() == pid && d.usage_page() == 0xFF00 && d.usage() == 2) else {
            continue;
        };
        match info.open_device(&api).map_err(Into::into).and_then(|dev| Mouse::init(dev, index, link)) {
            Ok(m) => return Ok(m),
            Err(e) => last = e,
        }
    }
    Err(last)
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    Ok(Box::new(connect()?))
}

fn frame(index: u8, feature: u8, function: u8, params: &[u8]) -> [u8; 20] {
    let mut b = [0u8; 20];
    b[..4].copy_from_slice(&[LONG, index, feature, function | SW_ID]);
    b[4..4 + params.len()].copy_from_slice(params);
    b
}

/// Valeur acceptée par la souris.
pub fn round_dpi(v: u16) -> u16 {
    let (low, high, step) = DPI;
    (v.clamp(low, high) + step / 2) / step * step
}

/// Numéros de LED annoncés par la souris : 3 pages de 112 bits.
fn zone_ids(page: u8, bitmap: &[u8]) -> Vec<u8> {
    (0..112u16)
        .filter(|b| !(page == 0 && *b == 0) && bitmap[(*b / 8) as usize] & (1 << (*b % 8)) != 0)
        .filter_map(|b| u8::try_from(page as u16 * 112 + b).ok())
        .collect()
}

impl Mouse {
    fn init(dev: HidDevice, index: u8, link: &'static str) -> Result<Self> {
        let mut m = Mouse { dev, index, rgb: 0, leds: 0, wireless_status: 0, battery: 0, dpi: 0, dpi_set: None, zone_ids: vec![], effects: 0, ready: false, painted: false, link };
        let name = m.name()?;
        ensure!(name.contains("G502"), "autre appareil sur ce récepteur ({name})");
        m.rgb = m.feature(0x8071)?.context("souris sans fonction RGB")?;
        m.leds = m.feature(0x8081)?.context("souris sans contrôle par LED")?;
        m.wireless_status = m.feature(0x1D4B)?.unwrap_or(0);
        m.battery = m.feature(0x1004)?.unwrap_or(0);
        m.dpi = m.feature(0x2201)?.unwrap_or(0);
        for page in 0..3 {
            let r = m.call(m.leds, 0x00, &[0, page, 0])?;
            m.zone_ids.extend(zone_ids(page, &r[2..16]));
        }
        ensure!(!m.zone_ids.is_empty(), "aucune LED annoncée");
        // nombre d'effets de la première zone
        m.effects = m.call(m.rgb, 0x00, &[0, 0xFF, 0])?[3];
        Ok(m)
    }

    fn call(&mut self, feature: u8, function: u8, params: &[u8]) -> Result<[u8; 16]> {
        self.dev.write(&frame(self.index, feature, function, params))?;
        let end = Instant::now() + Duration::from_millis(400);
        let mut rx = [0u8; 64];
        while Instant::now() < end {
            let n = self.dev.read_timeout(&mut rx, 100)?;
            if n < 7 || rx[1] != self.index {
                continue;
            }
            if rx[2] == 0xFF && rx[3] == feature && rx[4] == function | SW_ID {
                bail!("souris : erreur HID++ {}", rx[5]);
            }
            if rx[2] == feature && rx[3] == function | SW_ID {
                return Ok(rx[4..20].try_into()?);
            }
            if self.wireless_status != 0 && rx[2] == self.wireless_status && rx[3] & 0x0F == 0 {
                // la souris vient de se réveiller : elle a oublié nos réglages
                self.ready = false;
                self.dpi_set = None;
            }
        }
        bail!("souris en veille ou hors de portée")
    }

    pub fn feature(&mut self, id: u16) -> Result<Option<u8>> {
        let [hi, lo] = id.to_be_bytes();
        let i = self.call(0, 0x00, &[hi, lo])?[0];
        Ok((i != 0).then_some(i))
    }

    fn name(&mut self) -> Result<String> {
        let f = self.feature(0x0005)?.context("nom illisible")?;
        let len = self.call(f, 0x00, &[])?[0] as usize;
        let mut s = Vec::new();
        while s.len() < len.min(48) {
            let r = self.call(f, 0x10, &[s.len() as u8])?;
            s.extend_from_slice(&r[..(len - s.len()).min(16)]);
        }
        Ok(String::from_utf8_lossy(&s).trim_end_matches('\0').to_string())
    }

    fn claim(&mut self) -> Result<()> {
        // contrôle partagé, puis préparation du mode par LED
        self.call(self.rgb, 0x50, &[1, 3, 6])?;
        self.call(self.rgb, 0x80, &[1, 1])?;
        let mut prep = [0u8; 16];
        prep[..2].copy_from_slice(&[0xFF, 0x02]);
        prep[8..10].copy_from_slice(&[0x20, 0x64]);
        prep[12] = 1;
        self.call(self.rgb, 0x10, &prep)?;
        let mut direct = [0u8; 16];
        direct[..2].copy_from_slice(&[0xFF, if self.effects == 0 { 4 } else { self.effects }]);
        direct[12] = 1;
        self.call(self.rgb, 0x10, &direct)?;
        self.ready = true;
        self.painted = false;
        Ok(())
    }
}

impl RgbDevice for Mouse {
    fn zones(&self) -> Vec<Zone> {
        // les 8 LED forment une ligne le long de la souris
        let n = self.zone_ids.len();
        let leds = (0..n).map(|i| [0.5, (i as f32 + 0.5) / n as f32]).collect();
        vec![Zone { id: "mouse".into(), name: "Souris".into(), leds, default_rect: [240.0, 124.0, 26.0, 46.0] }]
    }

    fn details(&self) -> String {
        format!("{}, {} LED", self.link, self.zone_ids.len())
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        if !self.ready {
            self.claim()?;
        }
        let entries: Vec<u8> = self.zone_ids.iter().zip(colors).flat_map(|(z, c)| [*z, c.r, c.g, c.b]).collect();
        for chunk in entries.chunks(16) {
            self.call(self.leds, 0x10, chunk)?;
        }
        self.call(self.leds, 0x70, &[])?;
        if !self.painted {
            // notre image est affichée : on peut couper le moteur d'effets interne
            self.call(self.rgb, 0x50, &[1, 3, 5])?;
            self.painted = true;
        }
        Ok(())
    }

    fn battery(&mut self) -> Option<(u8, bool)> {
        if self.battery == 0 {
            return None;
        }
        let r = self.call(self.battery, 0x10, &[]).ok()?;
        // charge, niveau, état (1 à 3 = en charge ou pleine)
        (1..=100).contains(&r[0]).then_some((r[0], (1..=3).contains(&r[2])))
    }

    fn dpi(&mut self, want: Option<u16>) -> Result<()> {
        let own = own_dpi();
        // après une reconnexion, `dpi_set` ne sait plus s'il reste un DPI à rendre : `own` oui
        if self.dpi == 0 || (want.is_some() && want == self.dpi_set) || (want.is_none() && own.is_none()) {
            return Ok(());
        }
        let value = match (want, own) {
            (Some(v), Some(_)) => round_dpi(v),
            (Some(v), None) => {
                let r = self.call(self.dpi, 0x20, &[0])?;
                let own = u16::from_be_bytes([r[1], r[2]]);
                ensure!((DPI.0..=DPI.1).contains(&own), "DPI illisible");
                keep_dpi(Some(own))?;
                round_dpi(v)
            }
            (None, Some(v)) => v,
            (None, None) => return Ok(()),
        };
        let [hi, lo] = value.to_be_bytes();
        self.call(self.dpi, 0x30, &[0, hi, lo])?;
        if want.is_none() {
            keep_dpi(None)?;
        }
        self.dpi_set = want;
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        // 20 images/s : ménage la batterie
        Duration::from_millis(50)
    }

    fn release(&mut self) {
        // une souris endormie perd les premières commandes, le temps de se réveiller
        let _ = (0..4).any(|_| self.dpi(None).is_ok());
        let _ = self.call(self.rgb, 0x50, &[1, 0, 0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_and_zone_bitmap() {
        let f = frame(1, 9, 0x50, &[1, 3, 6]);
        assert_eq!(&f[..8], &[0x11, 1, 9, 0x5A, 1, 3, 6, 0]);
        let mut bm = [0u8; 14];
        bm[0] = 0b0000_0111;
        bm[1] = 1;
        assert_eq!(zone_ids(0, &bm), vec![1, 2, 8]);
        assert_eq!(zone_ids(1, &bm), vec![112, 113, 114, 120]);
        bm[13] = 0x80;
        assert_eq!(zone_ids(2, &bm).last(), Some(&232));
    }
}
