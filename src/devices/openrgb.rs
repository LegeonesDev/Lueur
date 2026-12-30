//! Passerelle facultative vers OpenRGB, pour les appareils que Lueur ne pilote pas
//! lui-même. OpenRGB tourne à côté et Lueur lui envoie des couleurs.
//! Protocole : Documentation/OpenRGBSDK.md d'OpenRGB, version 4 (OpenRGB 0.9 et suivants).
//!
//! Seul le mode « Direct » est utilisé : c'est celui qu'OpenRGB réserve aux images qui
//! changent sans cesse. Les autres peuvent écrire dans la mémoire de l'appareil et l'user.

use super::sys::{HELPER, HIDE_CONSOLE};
use super::{lamparray, RgbDevice, Zone};
use crate::system;
use crate::types::Rgb;
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub const ID: &str = "openrgb";
const VERSION: u32 = 4;
const MAX_PACKET: usize = 8 << 20;

const COUNT: u32 = 0;
const DATA: u32 = 1;
const PROTOCOL: u32 = 40;
const CLIENT_NAME: u32 = 50;
const LIST_UPDATED: u32 = 100;
const UPDATE_LEDS: u32 = 1050;
const CUSTOM_MODE: u32 = 1100;

const AUTOMATIC_SAVE: u32 = 1 << 9;
const KINDS: [&str; 21] = [
    "carte mère", "RAM", "carte graphique", "refroidissement", "ruban", "clavier", "souris", "tapis", "casque", "support de casque", "manette",
    "lampe", "enceinte", "virtuel", "stockage", "boîtier", "micro", "accessoire", "pavé", "portable", "écran",
];

/// Ce que Lueur retient d'un modèle, et tout ce qui peut être signalé (voir share.rs).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Model {
    pub name: String,
    pub vendor: String,
    pub kind: &'static str,
    /// « 1532:0226 » ou « I2C 0x49 » ; `None` : lampe réseau, appareil virtuel…
    pub bus: Option<String>,
    /// Pilotable image par image.
    pub direct: bool,
    pub zones: Vec<(String, u32)>,
    pub modes: Vec<String>,
}

impl Model {
    pub fn key(&self) -> String {
        format!("{} {}", self.bus.as_deref().unwrap_or("-"), self.name)
    }
}

struct Controller {
    index: u32,
    model: Model,
    /// Première LED de chaque zone, et place de ses LED.
    zones: Vec<(String, usize, Vec<[f32; 2]>, bool)>,
    colors: usize,
}

/// Modèles vus à la dernière connexion et que Lueur ne pilote pas lui-même.
static SEEN: Mutex<Vec<Model>> = Mutex::new(Vec::new());
/// OpenRGB lancé par Lueur.
static SERVER: Mutex<Option<Child>> = Mutex::new(None);

fn lock<T>(m: &'static Mutex<T>) -> MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn seen() -> Vec<Model> {
    lock(&SEEN).clone()
}

pub fn installed() -> bool {
    exe().is_some()
}

/// `LUEUR_OPENRGB_EXE` sert aux essais.
fn exe() -> Option<PathBuf> {
    let usual = || Some(PathBuf::from(std::env::var_os("ProgramFiles")?).join(r"OpenRGB\OpenRGB.exe"));
    let path = std::env::var_os("LUEUR_OPENRGB_EXE").map(PathBuf::from).or_else(usual)?;
    path.exists().then_some(path)
}

/// Ferme OpenRGB si c'est Lueur qui l'a lancé.
pub fn stop() {
    lock(&SEEN).clear();
    if let Some(mut child) = lock(&SERVER).take() {
        let _ = child.kill();
        let _ = child.wait();
    }
}

/// `LUEUR_OPENRGB` sert aux essais.
fn address() -> SocketAddr {
    let custom = std::env::var("LUEUR_OPENRGB").ok().and_then(|a| a.parse().ok());
    custom.unwrap_or_else(|| ([127, 0, 0, 1], 6742).into())
}

fn connect() -> Result<TcpStream> {
    let to = address();
    if let Ok(link) = TcpStream::connect_timeout(&to, Duration::from_millis(700)) {
        return Ok(link);
    }
    let mut server = lock(&SERVER);
    if server.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None))) {
        bail!("OpenRGB démarre…");
    }
    *server = None;
    if system::processes().iter().any(|p| p.1 == "openrgb.exe") {
        bail!("OpenRGB est ouvert sans son serveur : démarre-le dans son onglet « SDK Server », ou ferme OpenRGB");
    }
    let exe = exe().context("OpenRGB n'est pas installé")?;
    // sans fenêtre ni icône ; l'ouvrir à côté reste possible
    let args = ["--server", "--noautoconnect", "--server-port", &to.port().to_string()].map(String::from);
    let null = Stdio::null;
    *server = Some(Command::new(exe).args(args).creation_flags(HIDE_CONSOLE).stdin(null()).stdout(null()).stderr(null()).spawn()?);
    bail!("OpenRGB démarre…")
}

fn packet(device: u32, id: u32, data: &[u8]) -> Vec<u8> {
    let head = [device, id, data.len() as u32].map(u32::to_le_bytes).concat();
    [b"ORGB", &head[..], data].concat()
}

/// Lecture d'un bloc reçu : chaque longueur est vérifiée.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        ensure!(n <= self.0.len(), "réponse incomplète d'OpenRGB");
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }

    fn u16(&mut self) -> Result<usize> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into()?) as usize)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into()?))
    }

    fn text(&mut self) -> Result<String> {
        let n = self.u16()?;
        let b = self.take(n)?;
        let b = b.split(|c| *c == 0).next().unwrap_or_default();
        Ok(String::from_utf8_lossy(b).chars().filter(|c| !c.is_control()).take(80).collect::<String>().trim().into())
    }
}

/// Identifiant du modèle dans l'adresse donnée par OpenRGB. Le reste de l'adresse,
/// propre à ce PC, n'est pas gardé.
fn bus(location: &str) -> Option<String> {
    let l = location.to_lowercase();
    let id = |tag: &str| {
        let rest = &l[l.find(tag)? + tag.len()..];
        // USB : « vid_1532 » ; Bluetooth : « vid&021532 », les quatre derniers chiffres comptent
        let hex: String = rest.strip_prefix(['_', '&'])?.chars().take_while(char::is_ascii_hexdigit).collect();
        hex.get(hex.len().checked_sub(4)?..).map(String::from)
    };
    if let (Some(v), Some(p)) = (id("vid"), id("pid")) {
        return Some(format!("{v}:{p}"));
    }
    let address = l.strip_prefix("i2c")?.rsplit("0x").next()?;
    let address: String = address.chars().take_while(char::is_ascii_hexdigit).take(2).collect();
    Some(format!("I2C 0x{address}"))
}

/// Vrai si Lueur a son propre pilote : OpenRGB ne doit pas y toucher en même temps.
fn native(m: &Model, ram: bool) -> bool {
    const USB: [&str; 5] = ["1b1c:0c17", "1b1c:0c1a", "1462:7b93", "3434:0c61", "046d:c095"];
    let name = m.name.to_uppercase();
    let lamps = |b: &str| b.split_once(':').and_then(|(v, p)| Some((u16::from_str_radix(v, 16).ok()?, u16::from_str_radix(p, 16).ok()?))).is_some_and(|(v, p)| lamparray::claimed(v, p));
    m.bus.as_deref().is_some_and(|b| USB.contains(&b) || lamps(b))
        || name.contains("G502 X PLUS")
        || name.contains("RTX 3080 GAMING X TRIO")
        || (ram && m.kind == "RAM" && ["ENE", "G.SKILL", "TRIDENT"].iter().any(|n| name.contains(n)))
}

fn parse(index: u32, data: &[u8], version: u32) -> Result<Controller> {
    let mut r = Reader(data);
    r.u32()?;
    let kind = KINDS.get(r.u32()? as usize).copied().unwrap_or("autre");
    let name = r.text()?;
    let vendor = if version >= 1 { r.text()? } else { String::new() };
    // description, version et numéro de série : lus, jamais gardés
    for _ in 0..3 {
        r.text()?;
    }
    let n = r.u16()?;
    let bus = bus(&String::from_utf8_lossy(r.take(n)?));

    let count = r.u16()?;
    r.u32()?;
    let (mut modes, mut direct) = (vec![], false);
    for _ in 0..count {
        let mode = r.text()?;
        r.u32()?;
        let flags = r.u32()?;
        // vitesses, luminosités, nombres de couleurs, réglages en cours, sens
        r.take(4 * if version >= 3 { 9 } else { 6 })?;
        let per_led = matches!(r.u32()?, 1 | 2);
        let colors = r.u16()?;
        r.take(4 * colors)?;
        direct |= mode == "Direct" && per_led && flags & AUTOMATIC_SAVE == 0;
        modes.push(mode);
    }

    let (mut zones, mut start) = (vec![], 0);
    for _ in 0..r.u16()? {
        let name = r.text()?;
        r.take(12)?;
        let leds = r.u32()? as usize;
        ensure!(leds <= 4096, "zone démesurée");
        let size = r.u16()?;
        let mut map = Reader(r.take(size)?);
        let mut spots: Vec<[f32; 2]> = (0..leds).map(|i| [(i as f32 + 0.5) / leds as f32, 0.5]).collect();
        let matrix = size > 8;
        if matrix {
            spots.fill([0.5, 0.5]);
            let (h, w) = (map.u32()?, map.u32()?);
            ensure!(h as u64 * w as u64 * 4 + 8 == size as u64 && w > 0, "plan de zone incohérent");
            for y in 0..h {
                for x in 0..w {
                    // les cases vides valent 0xFFFFFFFF
                    if let Some(s) = spots.get_mut(map.u32()? as usize) {
                        *s = [(x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / h as f32];
                    }
                }
            }
        }
        if version >= 4 {
            for _ in 0..r.u16()? {
                r.text()?;
                r.take(12)?;
            }
        }
        zones.push((name, start, spots, matrix));
        start += leds;
    }
    for _ in 0..r.u16()? {
        r.text()?;
        r.u32()?;
    }
    let colors = r.u16()?;
    ensure!(start <= colors, "zones et couleurs ne correspondent pas");
    let sizes = zones.iter().map(|z| (z.0.clone(), z.2.len() as u32)).collect();
    Ok(Controller { index, model: Model { name, vendor, kind, bus, direct, zones: sizes, modes }, zones, colors })
}

pub struct Bridge {
    link: TcpStream,
    used: Vec<Controller>,
    /// Modèles sans mode « Direct », laissés tranquilles.
    skipped: usize,
    sent: Vec<Vec<u8>>,
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let link = connect()?;
    link.set_nodelay(true)?;
    link.set_read_timeout(Some(Duration::from_secs(3)))?;
    link.set_write_timeout(Some(Duration::from_secs(3)))?;
    let mut b = Bridge { link, used: vec![], skipped: 0, sent: vec![] };
    let version = Reader(&b.ask(0, PROTOCOL, &VERSION.to_le_bytes())?).u32()?.min(VERSION);
    b.send(0, CLIENT_NAME, b"Lueur\0")?;
    let count = Reader(&b.ask(0, COUNT, &[])?).u32()?;
    let mut found = vec![];
    for i in 0..count.min(256) {
        let data = b.ask(i, DATA, &version.to_le_bytes())?;
        found.push(parse(i, &data, version)?);
    }
    let ram = std::path::Path::new(HELPER).exists();
    found.retain(|c| !native(&c.model, ram));
    *lock(&SEEN) = found.iter().map(|c| c.model.clone()).collect();
    ensure!(!found.is_empty(), "OpenRGB ne voit rien de plus que Lueur");
    (b.used, found) = found.into_iter().partition(|c| c.model.direct && c.zones.iter().any(|z| !z.2.is_empty()));
    b.skipped = found.len();
    ensure!(!b.used.is_empty(), "aucun de ces appareils n'a de pilotage direct ({})", names(&found));
    for i in 0..b.used.len() {
        b.send(b.used[i].index, CUSTOM_MODE, &[])?;
    }
    Ok(Box::new(b))
}

fn names(list: &[Controller]) -> String {
    list.iter().map(|c| c.model.name.as_str()).collect::<Vec<_>>().join(", ")
}

impl Bridge {
    fn send(&mut self, device: u32, id: u32, data: &[u8]) -> Result<()> {
        self.link.write_all(&packet(device, id, data)).context("OpenRGB s'est fermé")
    }

    fn receive(&mut self) -> Result<(u32, Vec<u8>)> {
        let mut head = [0; 16];
        self.link.read_exact(&mut head).context("OpenRGB ne répond pas")?;
        ensure!(head.starts_with(b"ORGB"), "ce n'est pas OpenRGB");
        let (id, size) = (u32::from_le_bytes(head[8..12].try_into()?), u32::from_le_bytes(head[12..].try_into()?) as usize);
        ensure!(size <= MAX_PACKET, "réponse démesurée d'OpenRGB");
        let mut data = vec![0; size];
        self.link.read_exact(&mut data).context("OpenRGB ne répond pas")?;
        // les numéros d'appareils ne sont plus valables
        ensure!(id != LIST_UPDATED, "OpenRGB cherche les appareils…");
        Ok((id, data))
    }

    fn ask(&mut self, device: u32, id: u32, data: &[u8]) -> Result<Vec<u8>> {
        self.send(device, id, data)?;
        for _ in 0..50 {
            let (got, data) = self.receive()?;
            if got == id {
                return Ok(data);
            }
        }
        bail!("OpenRGB ne répond pas")
    }

    /// Lit ce qu'OpenRGB a envoyé de lui-même, sans attendre.
    fn listen(&mut self) -> Result<()> {
        loop {
            self.link.set_nonblocking(true)?;
            let state = self.link.peek(&mut [0; 1]);
            self.link.set_nonblocking(false)?;
            match state {
                Ok(0) => bail!("OpenRGB s'est fermé"),
                Ok(_) => drop(self.receive()?),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(e).context("OpenRGB s'est fermé"),
            }
        }
    }
}

/// Place de départ, dans la partie droite du plan : la gauche est celle du boîtier.
pub fn arrange(sizes: &[(f32, f32)]) -> Vec<[f32; 4]> {
    const LEFT: f32 = 155.0;
    let (mut x, mut y, mut row) = (LEFT, 8.0, 0.0f32);
    let place = |&(w, h): &(f32, f32)| {
        if x + w > 282.0 {
            (x, y, row) = (LEFT, y + row + 6.0, 0.0);
        }
        if y + h > 182.0 {
            y = 8.0;
        }
        let r = [x, y, w, h];
        (x, row) = (x + w + 6.0, row.max(h));
        r
    };
    sizes.iter().map(place).collect()
}

impl RgbDevice for Bridge {
    fn zones(&self) -> Vec<Zone> {
        let (mut out, mut sizes, mut twins) = (vec![], vec![], BTreeMap::new());
        for c in &self.used {
            let n = twins.entry(c.model.key()).and_modify(|n| *n += 1).or_insert(1);
            let label = if *n > 1 { format!("{} ({n})", c.model.name) } else { c.model.name.clone() };
            let many = c.zones.iter().filter(|z| !z.2.is_empty()).count() > 1;
            for (i, (name, _, leds, matrix)) in c.zones.iter().enumerate().filter(|(_, z)| !z.2.is_empty()) {
                sizes.push(match leds.len() {
                    1 => (14.0, 14.0),
                    n if *matrix && n > 30 => (100.0, 32.0),
                    _ if *matrix => (30.0, 24.0),
                    n => ((n as f32 * 3.0).clamp(20.0, 90.0), 8.0),
                });
                let name = if many { format!("{label} : {name}") } else { label.clone() };
                out.push(Zone { id: format!("{}#{n}/{i}", c.model.key()), name, leds: leds.clone(), default_rect: [0.0; 4] });
            }
        }
        for (zone, rect) in out.iter_mut().zip(arrange(&sizes)) {
            zone.default_rect = rect;
        }
        out
    }

    fn details(&self) -> String {
        let more = if self.skipped > 0 { format!(" · {} sans pilotage direct", self.skipped) } else { String::new() };
        format!("{}{more}", names(&self.used))
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        self.listen()?;
        let mut at = 0;
        let mut images = vec![];
        for c in &self.used {
            let mut leds = vec![0u8; c.colors * 4];
            for (_, start, spots, _) in &c.zones {
                for (i, p) in colors.iter().skip(at).take(spots.len()).enumerate() {
                    leds[(start + i) * 4..][..3].copy_from_slice(&[p.r, p.g, p.b]);
                }
                at += spots.len();
            }
            let size = (6 + leds.len()) as u32;
            images.push([&size.to_le_bytes()[..], &(c.colors as u16).to_le_bytes(), &leds].concat());
        }
        // image identique : c'est un rappel, tout repart
        let again = images == self.sent;
        for (i, image) in images.iter().enumerate() {
            if again || self.sent.get(i) != Some(image) {
                self.send(self.used[i].index, UPDATE_LEDS, image)?;
            }
        }
        self.sent = images;
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        Duration::from_millis(40)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn model(name: &str, kind: &'static str, bus: Option<&str>) -> Model {
        Model { name: name.into(), vendor: "V".into(), kind, bus: bus.map(Into::into), direct: true, zones: vec![("Z".into(), 3)], modes: vec!["Direct".into()] }
    }

    fn text(s: &str) -> Vec<u8> {
        [&(s.len() as u16 + 1).to_le_bytes()[..], s.as_bytes(), &[0]].concat()
    }

    /// Un appareil : une matrice 2 x 2 avec une case vide, puis une zone de 2 LED.
    fn sample(mode: &str, flags: u32) -> Vec<u8> {
        let n = |v: u32| v.to_le_bytes().to_vec();
        let s = |v: u16| v.to_le_bytes().to_vec();
        let mut d = vec![n(0), n(5), text("Clavier"), text("Marque"), text("d"), text("v"), text("SERIE"), text(r"HID: \\?\hid#vid_1532&pid_0226&mi_02#8&abc")];
        d.extend([s(1), n(0), text(mode), n(0), n(flags), vec![0; 36], n(1), s(1), n(9)]);
        d.extend([s(2), text("Touches"), n(2), n(3), n(3), n(3), s(24), n(2), n(2), n(0), n(1), n(u32::MAX), n(2), s(0)]);
        d.extend([text("Contour"), n(1), n(2), n(2), n(2), s(0), s(1), text("Segment"), n(1), n(0), n(2)]);
        d.extend([s(1), text("A"), n(4), s(5), vec![0; 20]]);
        d.concat()
    }

    #[test]
    fn controllers_are_read() {
        let c = parse(3, &sample("Direct", 1 << 5), 4).unwrap();
        assert!(c.model.direct && c.colors == 5 && c.model.kind == "clavier");
        assert_eq!(c.model.bus.as_deref(), Some("1532:0226"));
        assert_eq!(c.zones[0].2, [[0.25, 0.25], [0.75, 0.25], [0.75, 0.75]]);
        assert_eq!((c.zones[1].1, c.zones[1].2.len()), (3, 2));
        let all = serde_json::to_string(&c.model).unwrap();
        assert!(!all.contains("SERIE") && !all.contains("abc"), "rien de propre à ce PC : {all}");
        assert!(!parse(0, &sample("Direct", AUTOMATIC_SAVE), 4).unwrap().model.direct, "un mode qui s'enregistre n'est pas animé");
        assert!(!parse(0, &sample("Static", 0), 4).unwrap().model.direct);
    }

    #[test]
    fn truncated_answers_are_errors() {
        let d = sample("Direct", 0);
        for n in 0..d.len() - 20 {
            assert!(parse(0, &d[..n], 4).is_err(), "{n}");
        }
    }

    #[test]
    fn addresses_keep_only_the_model() {
        assert_eq!(bus(r"HID: \\?\hid#{00001812}&dev_vid&021532_pid&0083_rev").as_deref(), Some("1532:0083"));
        assert_eq!(bus("I2C: NVidia NvAPI on GPU 0, address 0x49").as_deref(), Some("I2C 0x49"));
        for private in ["IP: 192.168.1.20", "COM3", "", "HID: vid_é", "Lampe de Zoé"] {
            assert_eq!(bus(private), None, "{private}");
        }
    }

    #[test]
    fn own_drivers_come_first() {
        assert!(native(&model("Corsair Lighting Node CORE", "refroidissement", Some("1b1c:0c1a")), false));
        assert!(native(&model("MSI GeForce RTX 3080 Gaming X Trio", "carte graphique", Some("I2C 0x68")), false));
        assert!(native(&model("Logitech G502 X PLUS", "souris", Some("046d:c547")), false));
        assert!(!native(&model("Logitech G Pro", "souris", Some("046d:c547")), false), "même récepteur, autre souris");
        let ram = model("ENE DRAM", "RAM", Some("I2C 0x70"));
        assert!(native(&ram, true) && !native(&ram, false));
        assert!(!native(&model("Corsair Vengeance", "RAM", None), true));
    }

    #[test]
    fn zones_fit_on_the_plan() {
        for r in arrange(&[(100.0, 32.0); 30]) {
            assert!(r[0] + r[2] <= 290.0 && r[1] + r[3] <= 190.0, "{r:?}");
        }
    }
}
