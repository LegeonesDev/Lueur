//! RAM G.Skill Trident Z RGB. L'accès au bus demande les droits administrateur :
//! il est confié à `lueur-ram.exe`, lancé par une tâche planifiée.

use super::sys::{start_helper, Pipe};
use super::{RgbDevice, Zone};
use crate::ram_link::{PIPE, TASK};
use crate::types::Rgb;
use anyhow::{bail, ensure, Context, Result};
use std::time::Duration;

pub struct Ram {
    link: Pipe,
    controller: String,
    sticks: Vec<usize>,
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let link = start_helper(PIPE, TASK)?;
    let (controller, sticks) = parse_hello(&link.read_line(Duration::from_secs(15))?)?;
    Ok(Box::new(Ram { link, controller, sticks }))
}

fn parse_hello(line: &str) -> Result<(String, Vec<usize>)> {
    let mut parts = line.splitn(2, ';');
    let (status, rest) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    ensure!(status == "OK", "{rest}");
    let (name, counts) = rest.split_once(';').context("réponse illisible de l'assistant RAM")?;
    let sticks = counts.split(',').map(|n| Ok(n.parse::<usize>()?)).collect::<Result<Vec<_>>>()?;
    ensure!(sticks.iter().all(|n| (1..=10).contains(n)), "nombre de LED inattendu ({counts})");
    Ok((name.to_string(), sticks))
}

impl RgbDevice for Ram {
    fn zones(&self) -> Vec<Zone> {
        let zone = |(i, n): (usize, &usize)| Zone {
            id: format!("dimm{}", i + 1),
            name: format!("Barrette {}", i + 1),
            leds: (0..*n).map(|l| [0.5, (l as f32 + 0.5) / *n as f32]).collect(),
            default_rect: [237.0 + i as f32 * 6.0, 54.0, 5.0, 38.0],
        };
        self.sticks.iter().enumerate().map(zone).collect()
    }

    fn details(&self) -> String {
        format!("{} barrettes, {} LED ({})", self.sticks.len(), self.sticks.iter().sum::<usize>(), self.controller)
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        ensure!(colors.len() == self.sticks.iter().sum::<usize>(), "image de mauvaise taille");
        let frame: Vec<u8> = colors.iter().flat_map(|c| [c.r, c.g, c.b]).collect();
        self.link.write(&frame)?;
        let t = Duration::from_secs(3);
        if self.link.read_byte(t)? != b'.' {
            let line = self.link.read_line(t).unwrap_or_default();
            bail!("{}", line.split_once(';').map_or("assistant RAM arrêté", |p| p.1));
        }
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        // le bus monopolise un cœur pendant l'envoi (environ 1 ms par LED)
        Duration::from_millis(100)
    }

    fn refresh_interval(&self) -> Duration {
        Duration::from_secs(30)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hello_lines() {
        assert_eq!(parse_hello("OK;DIMM_LED-0102;5,5,5,5").unwrap(), ("DIMM_LED-0102".into(), vec![5; 4]));
        assert_eq!(parse_hello("ERR;PawnIO absent").unwrap_err().to_string(), "PawnIO absent");
        assert!(parse_hello("OK;X;5,200").is_err() && parse_hello("").is_err());
    }
}
