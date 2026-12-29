//! Ventilateurs branchés sur la carte mère (NCT6797D).
//! Seules les quatre prises SYS_FAN peuvent être pilotées ; celles de la pompe,
//! du processeur et du chipset ne sont jamais écrites.
//! Registres : LibreHardwareMonitor, Nct677X.cs et LpcIO.cs (MPL-2.0).
//! Module LpcIO : PawnIO.Modules 0.2.12 (LGPL-2.1), signé par son auteur.

use crate::fan_link::{self, Order, Readings, BIOS, HEADERS, MIN_DUTY, STOP, STOP_LIMIT};
use crate::{cpu::Cpu, pawn::Pawn, sys};
use anyhow::{bail, ensure, Result};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MODULE: &[u8] = include_bytes!("../assets/LpcIO.bin");
/// Identifiant du NCT6797D, monté sur les cartes MSI X570.
const NCT6797D: u16 = 0xD451;
const MONITOR: u64 = 0x0B;
/// Cartes MSI dont l'ordre des prises est connu (MPG X570 Gaming Pro Carbon et Plus).
/// Ailleurs, « SYS_FAN1 » pourrait être une pompe : on ne pilote rien.
const BOARDS: [&str; 2] = ["MS-7B93", "MS-7C37"];

/// Ordre des prises relevé sur la MSI X570 Gaming Plus.
const NAMES: [&str; 7] = ["PUMP_FAN", "CPU_FAN", HEADERS[0], HEADERS[1], HEADERS[2], HEADERS[3], "Chipset"];
const COUNT: [u16; 7] = [0x4B0, 0x4B2, 0x4B4, 0x4B6, 0x4B8, 0x4BA, 0x4CC];
const DUTY: [u16; 7] = [0x001, 0x003, 0x011, 0x013, 0x015, 0xA09, 0xB09];
const MODE: [u16; 7] = [0x102, 0x202, 0x302, 0x802, 0x902, 0xA02, 0xB02];
/// Rang de SYS_FAN1 dans les tableaux ci-dessus.
const FIRST: usize = 2;
/// Mode et puissance demandée des quatre prises SYS_FAN : les seuls registres écrits.
const SET_MODE: [u16; 4] = [0x302, 0x802, 0x902, 0xA02];
const SET_DUTY: [u16; 4] = [0x309, 0x809, 0x909, 0xA09];

struct Chip {
    pawn: Pawn,
    bus: sys::SharedMutex,
    base: u64,
}

impl Chip {
    fn open(log: &mut Vec<String>) -> Result<Self> {
        let mut chip = Self { pawn: Pawn::open(MODULE)?, bus: sys::SharedMutex::new("Global\\Access_ISABUS.HTP.Method"), base: 0 };
        for (slot, port) in [(0, 0x2E), (1, 0x4E)] {
            let base = chip.locked(|c| {
                c.pawn.call(c"ioctl_select_slot", &[slot], &mut [])?;
                c.outb(port, 0x87)?;
                c.outb(port, 0x87)?;
                let found = c.identify(log);
                c.outb(port, 0xAA)?; // toujours quitter le mode configuration
                found
            })?;
            if let Some(base) = base {
                chip.base = base;
                let vendor = chip.locked(|c| Ok((c.read(0x804F)? as u16) << 8 | c.read(0x004F)? as u16))?;
                ensure!(vendor == 0x5CA3, "la puce ne répond pas comme prévu ({vendor:04X})");
                return Ok(chip);
            }
        }
        bail!("puce de surveillance inconnue")
    }

    fn locked<T>(&self, f: impl FnOnce(&Self) -> Result<T>) -> Result<T> {
        let g = self.bus.lock();
        ensure!(g.held(), "bus occupé par un autre logiciel");
        f(self)
    }

    fn outb(&self, port: u64, v: u64) -> Result<()> {
        self.pawn.call(c"ioctl_pio_outb", &[port, v], &mut [])
    }

    fn config(&self, reg: u64) -> Result<u64> {
        let mut out = [0];
        self.pawn.call(c"ioctl_superio_inb", &[reg], &mut out)?;
        Ok(out[0] & 0xFF)
    }

    fn identify(&self, log: &mut Vec<String>) -> Result<Option<u64>> {
        let id = (self.config(0x20)? << 8 | self.config(0x21)?) as u16;
        if id != NCT6797D {
            if id != 0 && id != 0xFFFF {
                log.push(format!("puce {id:04X} ignorée"));
            }
            return Ok(None);
        }
        self.pawn.call(c"ioctl_superio_outb", &[0x07, MONITOR], &mut [])?;
        let base = self.config(0x60)? << 8 | self.config(0x61)?;
        let lock = self.config(0x28)? >> 4 & 1;
        log.push(format!("NCT6797D, base {base:04X}, verrou {lock}"));
        ensure!(base >= 0x100 && base & 0x07 == 0, "adresse de base inattendue");
        ensure!(lock == 0, "accès à la puce verrouillé par le BIOS");
        self.pawn.call(c"ioctl_find_bars", &[], &mut [])?;
        Ok(Some(base))
    }

    fn select(&self, reg: u16) -> Result<()> {
        let (index, data) = (self.base + 5, self.base + 6);
        self.outb(index, 0x4E)?;
        self.outb(data, (reg >> 8) as u64)?;
        self.outb(index, (reg & 0xFF) as u64)
    }

    fn read(&self, reg: u16) -> Result<u8> {
        self.select(reg)?;
        let mut out = [0];
        self.pawn.call(c"ioctl_pio_inb", &[self.base + 6], &mut out)?;
        Ok(out[0] as u8)
    }

    fn write(&self, reg: u16, v: u8) -> Result<()> {
        ensure!(writable(reg), "registre {reg:03X} interdit");
        self.select(reg)?;
        self.outb(self.base + 6, v as u64)
    }

    fn measure(&self, i: usize) -> Result<(u16, u8)> {
        let speed = rpm(self.read(COUNT[i])?, self.read(COUNT[i] + 1)?);
        Ok((speed, (self.read(DUTY[i])? as u32 * 100 / 255) as u8))
    }
}

fn known_board(name: &str) -> bool {
    BOARDS.iter().any(|b| name.contains(b))
}

fn board() -> String {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_LOCAL_MACHINE).open_subkey(r"HARDWARE\DESCRIPTION\System\BIOS");
    key.and_then(|k| k.get_value("BaseBoardProduct")).unwrap_or_default()
}

fn writable(reg: u16) -> bool {
    SET_MODE.contains(&reg) || SET_DUTY.contains(&reg)
}

/// Le quartet haut vaut 0 quand la puissance est imposée, sinon le BIOS décide.
fn is_manual(mode: u8) -> bool {
    mode & 0xF0 == 0
}

/// Compteur 13 bits -> tr/min ; un compteur saturé veut dire arrêté ou absent.
fn rpm(high: u8, low: u8) -> u16 {
    let count = (high as u32) << 5 | (low & 0x1F) as u32;
    if (0x15..0x1FFF).contains(&count) { (1_350_000 / count).min(u16::MAX as u32) as u16 } else { 0 }
}

/// Réglages du BIOS, gardés sur disque tant qu'une prise est pilotée : si
/// l'assistant est tué, le suivant les remet.
fn backup_path() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("ventilateurs.txt"))
}

type Saved = [(u8, u8); 4];

fn parse_backup(text: &str) -> Option<Saved> {
    let v = text.split_whitespace().map(|n| n.parse().ok()).collect::<Option<Vec<u8>>>()?;
    (v.len() == 8).then(|| std::array::from_fn(|i| (v[i * 2], v[i * 2 + 1])))
}

/// Ce qu'un ordre a le droit de faire ; `None` = le BIOS décide.
fn allowed(order: Order, i: usize, stopped: Duration, floor: u8) -> Option<u8> {
    match order[i] {
        BIOS => None,
        STOP => {
            let alone = order.iter().filter(|o| **o == STOP).count() == 1;
            (alone && stopped < STOP_LIMIT).then_some(0)
        }
        d => Some(d.clamp(floor.max(MIN_DUTY), 100)),
    }
}

struct Fans {
    chip: Chip,
    saved: Saved,
    manual: [bool; 4],
    /// Prise à l'arrêt et depuis quand.
    stop: Option<(usize, Instant)>,
    /// Puissance minimale, relevée quand un ventilateur cale.
    floor: [u8; 4],
    spun: [bool; 4],
    checked: [Instant; 4],
}

impl Fans {
    fn open() -> Result<Self> {
        let chip = Chip::open(&mut vec![])?;
        let old = backup_path().and_then(|p| std::fs::read_to_string(p).ok()).and_then(|t| parse_backup(&t));
        let saved = chip.locked(|c| {
            let mut now: Saved = [(0, 0); 4];
            for i in 0..4 {
                now[i] = (c.read(SET_MODE[i])?, c.read(SET_DUTY[i])?);
                if let Some(old) = old.filter(|o| is_manual(now[i].0) && !is_manual(o[i].0)) {
                    now[i] = old[i];
                    c.write(SET_MODE[i], old[i].0)?;
                    c.write(SET_DUTY[i], old[i].1)?;
                }
            }
            Ok(now)
        })?;
        if let Some(p) = backup_path() {
            let _ = std::fs::remove_file(p);
        }
        Ok(Self { chip, saved, manual: [false; 4], stop: None, floor: [MIN_DUTY; 4], spun: [false; 4], checked: [Instant::now(); 4] })
    }

    fn apply(&mut self, order: Order) -> Result<Readings> {
        let stopping = order.iter().position(|o| *o == STOP);
        self.stop = stopping.map(|i| self.stop.filter(|s| s.0 == i).unwrap_or((i, Instant::now())));
        let stopped = self.stop.map_or(Duration::ZERO, |s| s.1.elapsed());
        let wanted: [Option<u8>; 4] = std::array::from_fn(|i| allowed(order, i, stopped, self.floor[i]));
        if wanted.iter().any(Option::is_some) && !self.manual.contains(&true) {
            let text: Vec<String> = self.saved.iter().map(|(m, d)| format!("{m} {d}")).collect();
            std::fs::write(backup_path().unwrap_or_default(), text.join("\n"))?;
        }
        let mut readings = Readings::default();
        for i in 0..4 {
            match wanted[i] {
                Some(d) => self.drive(i, d)?,
                None if self.manual[i] => self.release(i)?,
                None => {}
            }
            readings[i] = self.chip.locked(|c| c.measure(i + FIRST))?;
            self.watch(i, wanted[i], readings[i].0);
        }
        self.forget_backup();
        Ok(readings)
    }

    fn drive(&mut self, i: usize, duty: u8) -> Result<()> {
        self.manual[i] = true;
        self.chip.locked(|c| {
            // revérifié à chaque fois : la veille remet les réglages du BIOS
            if !is_manual(c.read(SET_MODE[i])?) {
                c.write(SET_MODE[i], 0)?;
            }
            c.write(SET_DUTY[i], (duty as u32 * 255).div_ceil(100) as u8)?;
            ensure!(is_manual(c.read(SET_MODE[i])?), "{} refuse le pilotage", HEADERS[i]);
            Ok(())
        })
    }

    fn release(&mut self, i: usize) -> Result<()> {
        let (mode, duty) = self.saved[i];
        self.chip.locked(|c| {
            c.write(SET_MODE[i], mode)?;
            c.write(SET_DUTY[i], duty)?;
            ensure!(c.read(SET_MODE[i])? == mode, "{} n'est pas revenu au BIOS", HEADERS[i]);
            Ok(())
        })?;
        self.manual[i] = false;
        Ok(())
    }

    /// Un ventilateur calé pendant 6 s reçoit 10 % de plus, jusqu'à repartir.
    fn watch(&mut self, i: usize, wanted: Option<u8>, speed: u16) {
        self.spun[i] |= speed > 0;
        if speed > 0 || !wanted.is_some_and(|d| d > 0) {
            self.checked[i] = Instant::now();
        } else if self.spun[i] && self.checked[i].elapsed() > Duration::from_secs(6) {
            self.floor[i] = (self.floor[i] + 10).min(100);
            self.checked[i] = Instant::now();
        }
    }

    fn forget_backup(&self) {
        if !self.manual.contains(&true) {
            if let Some(p) = backup_path().filter(|p| p.exists()) {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

impl Drop for Fans {
    fn drop(&mut self) {
        for i in 0..4 {
            if self.manual[i] && !(0..5).any(|_| self.release(i).is_ok()) {
                // dernier recours : à fond plutôt que trop lent
                let _ = self.drive(i, 100);
            }
        }
        self.forget_backup();
    }
}

/// Obéit à Lueur jusqu'à la fermeture du canal, puis rend la main au BIOS.
pub fn serve(link: &sys::Pipe) -> Result<()> {
    let board = board();
    ensure!(known_board(&board), "carte mère non prise en charge ({board})");
    let mut fans = Fans::open()?;
    let cpu = Cpu::open().ok();
    link.write(format!("{}\n", fan_link::HELLO).as_bytes())?;
    loop {
        let mut order = Order::default();
        for b in &mut order {
            match link.read_byte(fan_link::SILENCE) {
                Ok(v) => *b = v,
                Err(_) => return Ok(()), // Lueur fermé ou bloqué
            }
        }
        let readings = fans.apply(order)?;
        let heat = cpu.as_ref().and_then(|c| c.temperature().ok()).map_or(0, |t| t.round() as u8);
        let reply: Vec<u8> = [b'.'].into_iter().chain(fan_link::encode(&readings)).chain([heat]).collect();
        if link.write(&reply).is_err() {
            return Ok(());
        }
    }
}

/// Relevé de toutes les prises, sans rien modifier.
pub fn report(log: &mut Vec<String>) -> Result<()> {
    log.push(match Cpu::open().and_then(|c| c.temperature()) {
        Ok(t) => format!("processeur : {t:.1} °C"),
        Err(e) => format!("processeur : {e:#}"),
    });
    let chip = Chip::open(log)?;
    for (i, name) in NAMES.iter().enumerate() {
        let ((speed, duty), mode) = chip.locked(|c| Ok((c.measure(i)?, c.read(MODE[i])?)))?;
        log.push(format!("{name} : {speed} tr/min, {duty} %, mode {mode:02X}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fan_counter() {
        assert_eq!((rpm(0xFF, 0x1F), rpm(0, 0)), (0, 0));
        assert_eq!(rpm((1350u32 >> 5) as u8, (1350 & 0x1F) as u8), 1000);
    }

    #[test]
    fn only_known_boards_are_driven() {
        assert!(known_board("MPG X570 GAMING PRO CARBON WIFI (MS-7B93)"));
        assert!(!known_board("ROG STRIX X570-E GAMING") && !known_board(""));
    }

    #[test]
    fn only_case_headers_are_writable() {
        assert_eq!(SET_MODE, MODE[FIRST..FIRST + 4]);
        for reg in [0x102, 0x109, 0x202, 0x209, 0xB02, 0xB09, 0x04E, 0x000] {
            assert!(!writable(reg), "{reg:03X}");
        }
    }

    #[test]
    fn orders_are_bounded() {
        let ok = |o, i, s| allowed(o, i, Duration::from_secs(s), 0);
        assert_eq!(ok([BIOS, 1, 60, 200], 0, 0), None);
        assert_eq!(ok([BIOS, 1, 60, 200], 1, 0), Some(MIN_DUTY));
        assert_eq!(ok([BIOS, 1, 60, 200], 3, 0), Some(100));
        assert_eq!(ok([STOP, BIOS, 60, 60], 0, 14), Some(0));
        assert_eq!(ok([STOP, BIOS, 60, 60], 0, 15), None, "jamais plus de 15 s");
        assert_eq!(ok([STOP, STOP, 60, 60], 0, 0), None, "jamais deux prises");
        assert_eq!(allowed([40; 4], 0, Duration::ZERO, 50), Some(50));
    }

    #[test]
    fn backup_and_readings_round_trip() {
        assert_eq!(parse_backup("66 145\n66 1\n2 3\n4 255"), Some([(66, 145), (66, 1), (2, 3), (4, 255)]));
        assert_eq!(parse_backup("66 145"), None);
        let r = [(1098, 57), (0, 0), (65535, 100), (660, 30)];
        assert_eq!(fan_link::decode(&fan_link::encode(&r)), r);
    }
}
