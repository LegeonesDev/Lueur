//! MSI MPG X570 Gaming Pro Carbon WiFi (Mystic Light, paquet de 185 octets).
//! Protocole : OpenRGB, MSIMotherboard185Controller (GPL-2.0-or-later),
//! variante « par zone » validée pour la carte 7B93.

use super::{open_hid, RgbDevice, Zone};
use crate::types::Rgb;
use anyhow::{ensure, Result};
use hidapi::HidDevice;
use std::time::Duration;

const LEN: usize = 185;
/// Emplacements des zones dans le paquet.
const JRGB1: usize = 1;
const JPIPE1: usize = 11;
const JRAINBOW1: usize = 31;
const JRAINBOW2: usize = 42;
const JCORSAIR: usize = 53;
const ONBOARD1: usize = 84;

pub struct Board {
    dev: HidDevice,
}

pub fn read_settings(dev: &HidDevice) -> Result<Vec<u8>> {
    let mut buf = [0u8; 200];
    buf[0] = 0x52;
    let n = dev.get_feature_report(&mut buf)?;
    Ok(buf[..n].to_vec())
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let dev = open_hid(0x1462, 0x7B93, None, None)?;
    let n = read_settings(&dev)?.len();
    ensure!(n == LEN || n == LEN + 1, "format Mystic Light inattendu ({n} octets), écriture refusée");
    Ok(Box::new(Board { dev }))
}

fn base_packet() -> [u8; LEN] {
    let mut p = [0u8; LEN];
    p[0] = 0x52;
    // zones simples de 10 octets : effet fixe, luminosité 100 %, couleur perso
    let simple = [JRGB1, JPIPE1, 21, JRAINBOW1, JRAINBOW2].into_iter().chain((74..=174).step_by(10));
    for z in simple {
        p[z] = 1;
        p[z + 4] = 10 << 2;
        p[z + 8] = 0x80;
    }
    p[JRAINBOW1 + 10] = 100;
    p[JRAINBOW2 + 10] = 100;
    p[JCORSAIR] = 1;
    p[JCORSAIR + 4] = 40;
    p[64] = 1; // j_corsair_outerll120, inutilisé
    // p[184] = 0 : ne jamais enregistrer dans la mémoire flash
    p
}

fn build(colors: &[Rgb]) -> [u8; LEN] {
    let mut p = base_packet();
    let offsets = (0..6).map(|i| ONBOARD1 + i * 10).chain([JPIPE1, JRGB1, JRAINBOW1, JRAINBOW2, JCORSAIR]);
    for (z, c) in offsets.zip(colors) {
        p[z + 1..z + 4].copy_from_slice(&[c.r, c.g, c.b]);
        if z != JCORSAIR {
            p[z + 5..z + 8].copy_from_slice(&[c.r, c.g, c.b]);
        }
    }
    p
}

impl RgbDevice for Board {
    fn zones(&self) -> Vec<Zone> {
        let one = |id: &str, name: &str, r| Zone { id: id.into(), name: name.into(), leds: vec![[0.5, 0.5]], default_rect: r };
        vec![
            Zone {
                id: "onboard".into(),
                name: "Carte mère".into(),
                leds: (0..6).map(|i| [0.5, (i as f32 + 0.5) / 6.0]).collect(),
                default_rect: [262.0, 14.0, 12.0, 76.0],
            },
            one("pipe", "Capot carte mère", [150.0, 66.0, 26.0, 10.0]),
            one("jrgb", "Prise JRGB", [150.0, 80.0, 18.0, 10.0]),
            one("jrainbow1", "Prise JRAINBOW 1", [172.0, 80.0, 18.0, 10.0]),
            one("jrainbow2", "Prise JRAINBOW 2", [194.0, 80.0, 18.0, 10.0]),
            one("jcorsair", "Prise JCORSAIR", [216.0, 80.0, 18.0, 10.0]),
        ]
    }

    fn details(&self) -> String {
        "Mystic Light, 6 LED + 5 zones".into()
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        self.dev.send_feature_report(&build(colors))?;
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(66)
    }

    fn refresh_interval(&self) -> Duration {
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packet_layout_and_never_saves() {
        let c: Vec<Rgb> = (1..=11).map(|i| Rgb::new(i, i + 20, i + 40)).collect();
        let p = build(&c);
        assert_eq!(p[0], 0x52);
        assert_eq!(p[184], 0, "l'octet d'enregistrement doit rester à zéro");
        assert_eq!(&p[84..94], &[1, 1, 21, 41, 40, 1, 21, 41, 0x80, 0]);
        assert_eq!(&p[134..138], &[1, 6, 26, 46]);
        assert_eq!(&p[JCORSAIR..JCORSAIR + 11], &[1, 11, 31, 51, 40, 0, 0, 0, 0, 0, 0]);
        assert_eq!(p[41], 100);
        assert_eq!(p[52], 100);
    }
}
