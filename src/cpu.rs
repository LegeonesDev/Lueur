//! Température du processeur AMD (Zen 2 et suivants), lecture seule.
//! Registre : LibreHardwareMonitor, Amd17Cpu.cs (MPL-2.0).
//! Module AMDFamily17 : PawnIO.Modules 0.2.12 (LGPL-2.1), signé par son auteur.

use crate::{pawn::Pawn, sys};
use anyhow::{ensure, Result};

const MODULE: &[u8] = include_bytes!("../assets/AMDFamily17.bin");
/// Température rapportée (Tctl), la seule adresse jamais lue.
const TCTL: u64 = 0x0005_9800;

pub struct Cpu {
    pawn: Pawn,
    bus: sys::SharedMutex,
}

impl Cpu {
    pub fn open() -> Result<Self> {
        let family = family();
        ensure!(matches!(family, 0x17 | 0x19 | 0x1A), "processeur non pris en charge (famille {family:X})");
        Ok(Self { pawn: Pawn::open(MODULE)?, bus: sys::SharedMutex::new("Global\\Access_PCI") })
    }

    /// En °C.
    pub fn temperature(&self) -> Result<f32> {
        let g = self.bus.lock();
        ensure!(g.held(), "bus PCI occupé par un autre logiciel");
        let mut out = [0];
        self.pawn.call(c"ioctl_read_smn", &[TCTL], &mut out)?;
        let t = decode(out[0] as u32);
        ensure!((1.0..=125.0).contains(&t), "température invraisemblable ({t})");
        Ok(t)
    }
}

/// Famille d'un processeur AMD, 0 pour une autre marque.
fn family() -> u32 {
    #[allow(unused_unsafe)] // selon la version de Rust
    let (id, v) = unsafe { (std::arch::x86_64::__cpuid(0), std::arch::x86_64::__cpuid(1).eax) };
    let amd = (id.ebx, id.edx, id.ecx) == (0x6874_7541, 0x6974_6E65, 0x444D_4163);
    if amd { (v >> 8 & 0xF) + (v >> 20 & 0xFF) } else { 0 }
}

/// Bits 31 à 21 : huitièmes de degré ; certains modes ajoutent 49 °C.
fn decode(raw: u32) -> f32 {
    let shifted = raw & 0x8_0000 != 0 || raw & 0x3_0000 == 0x3_0000;
    (raw >> 21) as f32 * 0.125 - if shifted { 49.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn tctl_register() {
        assert_eq!(decode(400 << 21), 50.0);
        assert_eq!(decode((800 << 21) | 0x8_0000), 51.0);
        assert_eq!(decode((800 << 21) | 0x3_0000), 51.0);
    }
}
