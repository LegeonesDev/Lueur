//! Dialogue entre Lueur et son assistant pour les ventilateurs de la carte mère
//! (`lueur-ram.exe --ventilateurs`, administrateur).
//!
//! L'assistant annonce `OK;2` (`OK` : version 1, sans processeur) ou `ERR;<message>`. Lueur envoie ensuite un ordre par
//! prise, au moins une fois toutes les `SILENCE` ; l'assistant répond `.` et les
//! mesures (version 2 : puis la température du processeur en °C, 0 = inconnue), ou `ERR;<message>`. Sans ordre, ou canal fermé : le BIOS reprend la main.

use std::time::Duration;

pub const PIPE: &str = r"\\.\pipe\Lueur.Ventilateurs";
pub const TASK: &str = "Lueur ventilateurs";
pub const ARG: &str = "--ventilateurs";
pub const HEADERS: [&str; 4] = ["SYS_FAN1", "SYS_FAN2", "SYS_FAN3", "SYS_FAN4"];

pub const HELLO: &str = "OK;2";
pub const HELLO_V1: &str = "OK";

/// Ordre « laisse faire le BIOS ». Les autres ordres sont des puissances en %.
pub const BIOS: u8 = 0xFF;
/// Arrêt bref d'une seule prise, pour repérer ses ventilateurs.
pub const STOP: u8 = 0;
pub const STOP_LIMIT: Duration = Duration::from_secs(15);
/// En dessous, un ventilateur peut caler.
pub const MIN_DUTY: u8 = 30;
pub const SILENCE: Duration = Duration::from_secs(5);

pub type Order = [u8; HEADERS.len()];
/// Vitesse en tr/min et puissance en % de chaque prise.
pub type Readings = [(u16, u8); HEADERS.len()];
pub const READINGS_SIZE: usize = HEADERS.len() * 3;

pub fn encode(r: &Readings) -> [u8; READINGS_SIZE] {
    let mut out = [0; READINGS_SIZE];
    for (b, (rpm, duty)) in out.chunks_exact_mut(3).zip(r) {
        b[..2].copy_from_slice(&rpm.to_le_bytes());
        b[2] = *duty;
    }
    out
}

pub fn decode(b: &[u8; READINGS_SIZE]) -> Readings {
    std::array::from_fn(|i| (u16::from_le_bytes([b[i * 3], b[i * 3 + 1]]), b[i * 3 + 2]))
}
