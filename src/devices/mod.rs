//! Pilotes des périphériques. Un pilote = un fichier.

pub mod hydro;
pub mod keychron;
pub mod lamparray;
pub mod lighting_node;
pub mod logitech;
pub mod msi_board;
pub mod msi_gpu;
pub mod nvml;
pub mod openrgb;
pub mod ram;
pub mod sys;

use crate::cooling::{CoolingConfig, CoolingStatus};
use crate::effects::EffectConfig;
use crate::types::Rgb;
use anyhow::{Context, Result};
use hidapi::{HidApi, HidDevice};
use std::time::Duration;

/// Groupe de LED que l'utilisateur place d'un bloc sur le plan.
/// Les positions des LED vont de 0 à 1 dans la boîte de la zone.
#[derive(Clone, Debug)]
pub struct Zone {
    pub id: String,
    pub name: String,
    pub leds: Vec<[f32; 2]>,
    /// Position et taille par défaut sur le plan : x, y, largeur, hauteur.
    pub default_rect: [f32; 4],
}

pub trait RgbDevice: Send {
    fn zones(&self) -> Vec<Zone>;
    fn details(&self) -> String;
    /// `colors` suit l'ordre des zones puis des LED.
    fn write(&mut self, colors: &[Rgb]) -> Result<()>;
    /// Confie l'effet à l'appareil quand il sait mieux le faire que nous.
    /// Vrai = pris en charge, l'image n'est pas envoyée.
    fn native(&mut self, _effect: &EffectConfig, _level: f32) -> Result<bool> {
        Ok(false)
    }
    /// Délai minimal entre deux images.
    fn frame_interval(&self) -> Duration;
    /// Renvoi périodique quand l'image ne change pas.
    fn refresh_interval(&self) -> Duration {
        Duration::from_secs(5)
    }
    /// Charge en %, et si elle est en cours.
    fn battery(&mut self) -> Option<(u8, bool)> {
        None
    }
    /// Sensibilité de la souris ; `None` = celle de l'utilisateur. Appelé souvent.
    fn dpi(&mut self, _want: Option<u16>) -> Result<()> {
        Ok(())
    }
    /// Voyants de verrouillage du clavier. Appelé souvent.
    fn locks(&mut self, _on: bool) -> Result<()> {
        Ok(())
    }
    /// Rend la main au firmware.
    fn release(&mut self) {}
    fn cooling(&mut self, _cfg: &CoolingConfig, _apply: bool) -> Result<Option<CoolingStatus>> {
        Ok(None)
    }
}

pub struct Driver {
    pub id: &'static str,
    pub name: &'static str,
    pub open: fn() -> Result<Box<dyn RgbDevice>>,
    /// Équilibre rouge, vert, bleu par défaut (1 = pleine puissance).
    pub gain: [f32; 3],
}

const NEUTRAL: [f32; 3] = [1.0; 3];

pub const DRIVERS: &[Driver] = &[
    Driver { id: "hydro", name: "Corsair H115i RGB Platinum", open: hydro::open, gain: hydro::GAIN },
    Driver { id: "node", name: "Ventilateurs Corsair QL", open: lighting_node::open, gain: NEUTRAL },
    Driver { id: "board", name: "MSI X570 Gaming Pro Carbon", open: msi_board::open, gain: NEUTRAL },
    Driver { id: "gpu", name: "MSI RTX 3080 Gaming X Trio", open: msi_gpu::open, gain: NEUTRAL },
    Driver { id: "ram", name: "G.Skill Trident Z RGB", open: ram::open, gain: NEUTRAL },
    Driver { id: "mouse", name: "Logitech G502 X PLUS", open: logitech::open, gain: NEUTRAL },
    Driver { id: "keyboard", name: "Keychron V6 Ultra 8K", open: keychron::open, gain: NEUTRAL },
    // en option (Config.openrgb) : tout ce que les pilotes ci-dessus ne couvrent pas
    Driver { id: lamparray::ID, name: "Éclairage dynamique de Windows (à l'essai)", open: lamparray::open, gain: NEUTRAL },
    Driver { id: openrgb::ID, name: "Autres appareils, avec OpenRGB", open: openrgb::open, gain: NEUTRAL },
];

pub fn open_hid(vid: u16, pid: u16, usage_page: Option<u16>, usage: Option<u16>) -> Result<HidDevice> {
    let api = HidApi::new()?;
    let info = api
        .device_list()
        .find(|d| {
            d.vendor_id() == vid
                && d.product_id() == pid
                && usage_page.is_none_or(|u| d.usage_page() == u)
                && usage.is_none_or(|u| d.usage() == u)
        })
        .context("non branché")?;
    Ok(info.open_device(&api)?)
}

/// LED réparties sur un cercle, dans le sens horaire, à partir du haut.
pub fn ring(n: usize, radius: f32, mirror: bool) -> impl Iterator<Item = [f32; 2]> {
    (0..n).map(move |i| {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let x = a.sin() * radius;
        [0.5 + if mirror { -x } else { x }, 0.5 - a.cos() * radius]
    })
}
