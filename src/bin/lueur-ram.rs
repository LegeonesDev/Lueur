//! Assistant de Lueur : le seul programme lancé en administrateur.
//! Sans argument, il s'occupe de la RAM ; avec `--ventilateurs`, des prises SYS_FAN
//! de la carte mère (voir superio.rs).
//!
//! Pour la RAM, il n'accepte que des couleurs, et n'écrit que dans les registres de couleur
//! des contrôleurs ENE des barrettes (jamais dans leur mémoire permanente, ni
//! aux adresses SPD 0x30-0x37 et 0x50-0x57).
//! Protocole : OpenRGB, ENESMBusController (GPL-2.0-or-later).
//! Module SMBus : PawnIO.Modules 0.2.12 (LGPL-2.1), signé par son auteur.
#![windows_subsystem = "windows"]

#[path = "../cpu.rs"]
mod cpu;
#[allow(dead_code)]
#[path = "../fan_link.rs"]
mod fan_link;
#[path = "../pawn.rs"]
mod pawn;
#[allow(dead_code)]
#[path = "../ram_link.rs"]
mod ram_link;
#[path = "../superio.rs"]
mod superio;
#[allow(dead_code)]
#[path = "../devices/sys.rs"]
mod sys;

use anyhow::{bail, ensure, Context, Result};
use pawn::Pawn;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

const MODULE: &[u8] = include_bytes!("../../assets/SmbusPIIX4.bin");
const SECURITY_IDENTIFICATION: u32 = 0x1_0000;

/// Adresse commune des barrettes à la mise sous tension.
const SHARED: u8 = 0x77;
/// Adresses où OpenRGB range les barrettes, dans le même ordre.
const SLOTS: [u8; 7] = [0x70, 0x71, 0x72, 0x73, 0x74, 0x75, 0x76];
const MAX_LEDS: usize = 10;

const REG_NAME: u16 = 0x1000;
const REG_MICRON: u16 = 0x1030;
const REG_CONFIG: u16 = 0x1C00;
const REG_DIRECT: u16 = 0x8020;
const REG_APPLY: u16 = 0x80A0;
const REG_SLOT: u16 = 0x80F8;
const REG_ADDRESS: u16 = 0x80F9;

struct Bus {
    pawn: Pawn,
    mutex: sys::SharedMutex,
}

impl Bus {
    fn open() -> Result<Self> {
        let bus = Self { pawn: Pawn::open(MODULE)?, mutex: sys::SharedMutex::new("Global\\Access_SMBUS.HTP.Method") };
        let _g = bus.lock()?;
        bus.pawn.call(c"ioctl_piix4_port_sel", &[0], &mut [0]).context("port SMBus")?;
        drop(_g);
        Ok(bus)
    }

    fn lock(&self) -> Result<sys::Guard<'_>> {
        let g = self.mutex.lock();
        ensure!(g.held(), "bus SMBus occupé par un autre logiciel");
        Ok(g)
    }

    /// `kind` : 1 = octet, 2 = octet + registre, 3 = mot, 5 = bloc.
    fn transfer(&self, addr: u8, read: bool, reg: u8, kind: u64, data: [u64; 5]) -> Result<u8> {
        if addr != SHARED && !SLOTS.contains(&addr) {
            bail!("adresse {addr:02X} interdite");
        }
        let mut out = [0u64; 5];
        let head = [addr as u64, read as u64, reg as u64, kind];
        let input: Vec<u64> = head.into_iter().chain(data).collect();
        self.pawn.call(c"ioctl_smbus_xfer", &input, &mut out)?;
        Ok(out[0] as u8)
    }

    fn present(&self, addr: u8) -> bool {
        self.lock().and_then(|_g| self.transfer(addr, true, 0, 1, [0; 5])).is_ok()
    }

    fn select(&self, addr: u8, reg: u16) -> Result<()> {
        self.transfer(addr, false, 0x00, 3, [reg.swap_bytes() as u64, 0, 0, 0, 0]).map(drop)
    }

    fn read(&self, addr: u8, reg: u16) -> Result<u8> {
        let _g = self.lock()?;
        self.select(addr, reg)?;
        self.transfer(addr, true, 0x81, 2, [0; 5])
    }

    fn write(&self, addr: u8, reg: u16, value: u8) -> Result<()> {
        let _g = self.lock()?;
        self.select(addr, reg)?;
        self.transfer(addr, false, 0x01, 2, [value as u64, 0, 0, 0, 0]).map(drop)
    }

    fn write3(&self, addr: u8, reg: u16, v: [u8; 3]) -> Result<()> {
        let _g = self.lock()?;
        self.select(addr, reg)?;
        self.transfer(addr, false, 0x03, 5, [block(v), 0, 0, 0, 0]).map(drop)
    }

    /// Signature d'un contrôleur ENE : les registres A0-AF valent 0 à 15.
    fn is_ene(&self, addr: u8) -> bool {
        self.lock().is_ok_and(|_g| (0..16u8).all(|i| self.transfer(addr, true, 0xA0 + i, 2, [0; 5]).is_ok_and(|v| v == i)))
    }
}

/// Longueur puis données, octet de poids faible en premier.
fn block(v: [u8; 3]) -> u64 {
    u64::from_le_bytes([3, v[0], v[1], v[2], 0, 0, 0, 0])
}

struct Stick {
    addr: u8,
    colors: u16,
    leds: usize,
}

/// Registre des couleurs selon le contrôleur ; None = modèle inconnu, on n'écrit pas.
fn color_register(version: &str) -> Option<u16> {
    match version {
        "DIMM_LED-0102" | "DIMM_LED-0103" => Some(0x8000),
        "AUDA0-E6K5-0101" => Some(0x8100),
        _ => None,
    }
}

/// Au démarrage du PC, toutes les barrettes répondent à la même adresse :
/// on leur en attribue une chacune (oublié à l'extinction).
fn spread(bus: &Bus) -> Result<()> {
    for slot in 0..8u8 {
        if !bus.present(SHARED) || !bus.is_ene(SHARED) {
            break;
        }
        let Some(free) = SLOTS.iter().copied().find(|a| !bus.present(*a)) else { break };
        bus.write(SHARED, REG_SLOT, slot)?;
        bus.write(SHARED, REG_ADDRESS, free << 1)?;
    }
    Ok(())
}

fn detect(bus: &Bus, log: &mut Vec<String>) -> Result<(String, Vec<Stick>)> {
    spread(bus)?;
    let (mut sticks, mut name) = (vec![], String::new());
    for addr in SLOTS {
        if !bus.present(addr) {
            continue;
        }
        if !bus.is_ene(addr) {
            log.push(format!("{addr:02X} : présent, mais pas ENE"));
            continue;
        }
        let text = |reg: u16, n: u16| -> Result<String> {
            let b = (0..n).map(|i| bus.read(addr, reg + i)).collect::<Result<Vec<u8>>>()?;
            Ok(b.iter().take_while(|c| **c != 0).map(|c| *c as char).collect())
        };
        let (version, micron) = (text(REG_NAME, 16)?, text(REG_MICRON, 6)?);
        let leds = bus.read(addr, REG_CONFIG + 2)? as usize;
        log.push(format!("{addr:02X} : {version}, {leds} LED"));
        match color_register(&version) {
            Some(colors) if micron != "Micron" && (1..=MAX_LEDS).contains(&leds) => {
                name = version;
                sticks.push(Stick { addr, colors, leds });
            }
            _ => log.push(format!("{addr:02X} : ignoré")),
        }
    }
    ensure!(!sticks.is_empty(), "aucune barrette RGB trouvée ({})", if log.is_empty() { "rien ne répond".into() } else { log.join(" ; ") });
    Ok((name, sticks))
}

fn direct(bus: &Bus, sticks: &[Stick], on: bool) -> Result<()> {
    for s in sticks {
        bus.write(s.addr, REG_DIRECT, on as u8)?;
        bus.write(s.addr, REG_APPLY, 0x01)?;
    }
    Ok(())
}

/// Écrit les LED qui changent ; tout, si l'image est identique (rafraîchissement).
fn paint(bus: &Bus, sticks: &[Stick], frame: &[u8], sent: &mut Vec<u8>) -> Result<()> {
    let partial = sent != &frame[..] && sent.len() == frame.len();
    let mut at = 0;
    for s in sticks {
        for led in 0..s.leds {
            let c = &frame[at..at + 3];
            if !partial || sent[at..at + 3] != *c {
                // ordre du contrôleur : rouge, bleu, vert
                let (reg, v) = (s.colors + 3 * led as u16, [c[0], c[2], c[1]]);
                if (0..3).all(|_| bus.write3(s.addr, reg, v).is_err()) {
                    sent.clear();
                    bail!("la barrette {:02X} ne répond plus", s.addr);
                }
            }
            at += 3;
        }
    }
    sent.clear();
    sent.extend_from_slice(frame);
    Ok(())
}

fn connect(pipe: &str) -> Result<std::fs::File> {
    let end = Instant::now() + Duration::from_secs(3);
    loop {
        // « identification » : l'autre bout ne peut pas emprunter nos droits
        let f = std::fs::OpenOptions::new().read(true).write(true).security_qos_flags(SECURITY_IDENTIFICATION).open(pipe);
        match f {
            Ok(f) => return Ok(f),
            Err(e) if Instant::now() > end => return Err(e.into()),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

fn serve(link: &mut std::fs::File) -> Result<()> {
    let bus = Bus::open()?;
    let (name, sticks) = detect(&bus, &mut vec![])?;
    let counts: Vec<String> = sticks.iter().map(|s| s.leds.to_string()).collect();
    direct(&bus, &sticks, true)?;
    writeln!(link, "OK;{name};{}", counts.join(","))?;
    let mut frame = vec![0u8; sticks.iter().map(|s| s.leds * 3).sum()];
    let mut sent = vec![];
    let result = loop {
        if link.read_exact(&mut frame).is_err() {
            break Ok(()); // Lueur s'est fermé
        }
        if let Err(e) = paint(&bus, &sticks, &frame, &mut sent) {
            break Err(e);
        }
        if link.write_all(b".").is_err() {
            break Ok(());
        }
    };
    let _ = direct(&bus, &sticks, false);
    result
}

/// Rapport de détection et mesure de vitesse, sans changer les couleurs.
fn report() -> String {
    let mut log = vec![];
    let run = |log: &mut Vec<String>| -> Result<()> {
        let bus = Bus::open()?;
        let (_, sticks) = detect(&bus, log)?;
        for mode in 0..3u64 {
            bus.pawn.call(c"ioctl_set_sleep_mode", &[mode], &mut [])?;
            let t = Instant::now();
            for _ in 0..50 {
                bus.read(sticks[0].addr, REG_DIRECT)?;
            }
            log.push(format!("attente {mode} : {:.2} ms par registre", t.elapsed().as_secs_f64() * 20.0));
        }
        Ok(())
    };
    if let Err(e) = run(&mut log) {
        log.push(format!("ERREUR {e:#}"));
    }
    log.join("\r\n")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["--rapport", path] => return drop(std::fs::write(path, report())),
        ["--ventilos", path] => {
            let mut log = vec![];
            if let Err(e) = superio::report(&mut log) {
                log.push(format!("ERREUR {e:#}"));
            }
            return drop(std::fs::write(path, log.join("\r\n")));
        }
        [fan_link::ARG] => {
            let Ok(link) = connect(fan_link::PIPE).map(sys::Pipe::client) else { return };
            if let Err(e) = superio::serve(&link) {
                let _ = link.write(format!("ERR;{e:#}\n").as_bytes());
                std::thread::sleep(Duration::from_millis(500));
            }
            return;
        }
        _ => return,
    }
    let Ok(mut link) = connect(ram_link::PIPE) else { return };
    if let Err(e) = serve(&mut link) {
        let _ = writeln!(link, "ERR;{e:#}");
        // laisse le temps de lire le message avant de fermer le canal
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_targets_spd() {
        for a in SLOTS.iter().chain([&SHARED]) {
            assert!(!(0x30..=0x37).contains(a) && !(0x50..=0x57).contains(a));
        }
    }

    #[test]
    fn wire_formats() {
        assert_eq!(block([0xAA, 0xBB, 0xCC]), 0xCCBB_AA03);
        assert_eq!(0x8020u16.swap_bytes(), 0x2080);
        assert_eq!(color_register("AUMA0-E6K5-0106"), None);
    }
}
