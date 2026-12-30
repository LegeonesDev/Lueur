//! Appareils « éclairage dynamique » de toutes marques : HID LampArray, la norme que
//! Windows utilise lui aussi (HID Usage Tables, page 0x59).
//! Rien n'est écrit dans leur mémoire : en partant, on leur rend leur effet d'origine.
//! Désactivé au départ : le code suit la norme, mais n'a pas encore été essayé sur un vrai appareil.

use super::{RgbDevice, Zone};
use crate::types::Rgb;
use anyhow::{bail, ensure, Context, Result};
use hidapi::{HidApi, HidDevice};
use std::ffi::CString;
use std::sync::Mutex;
use std::time::Duration;

pub const ID: &str = "lamps";
const PAGE: u16 = 0x59;
/// Appareil virtuel de Logitech G HUB : il double la souris et ne répond qu'avec G HUB.
const G_HUB: (u16, u16) = (0x046D, 0x4099);
/// Un éclairage de plus de lampes que ça est une réponse abîmée.
const MAX_LAMPS: usize = 2048;

// usages de la page 0x59
const COUNT: u16 = 0x03;
const WIDTH: u16 = 0x04;
const HEIGHT: u16 = 0x05;
const KIND: u16 = 0x07;
const INTERVAL: u16 = 0x08;
const REQUEST: u16 = 0x20;
const LAMP: u16 = 0x21;
const RESPONSE: u16 = 0x22;
const X: u16 = 0x23;
const Y: u16 = 0x24;
/// Niveaux de rouge, vert, bleu et intensité.
const LEVELS: [u16; 4] = [0x28, 0x29, 0x2A, 0x2B];
const UPDATE: u16 = 0x50;
/// Rouge, vert, bleu, intensité.
const COLOR: [u16; 4] = [0x51, 0x52, 0x53, 0x54];
const FLAGS: u16 = 0x55;
const AUTONOMOUS: u16 = 0x71;

/// (vendeur, produit) des appareils pilotés ici, pour qu'OpenRGB ne les prenne pas aussi.
static CLAIMED: Mutex<Vec<(u16, u16)>> = Mutex::new(vec![]);

pub fn claimed(vid: u16, pid: u16) -> bool {
    CLAIMED.lock().unwrap_or_else(|e| e.into_inner()).contains(&(vid, pid))
}

/// Une valeur dans un rapport : sa place, en bits, après le numéro du rapport.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Field {
    usage: u16,
    at: usize,
    bits: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Report {
    id: u8,
    /// Usage de l'ensemble qui contient le rapport.
    group: u16,
    fields: Vec<Field>,
    bits: usize,
}

impl Report {
    /// Tampon vide, numéro du rapport compris.
    fn blank(&self) -> Vec<u8> {
        let mut b = vec![0; 1 + self.bits.div_ceil(8)];
        b[0] = self.id;
        b
    }

    fn all(&self, usage: u16) -> impl Iterator<Item = &Field> {
        self.fields.iter().filter(move |f| f.usage == usage)
    }

    fn get(&self, data: &[u8], usage: u16) -> u32 {
        let Some(f) = self.all(usage).next() else { return 0 };
        let bit = |i: usize| data.get(1 + (f.at + i) / 8).map_or(0, |b| (b >> ((f.at + i) % 8)) as u32 & 1);
        (0..f.bits.min(32)).fold(0, |v, i| v | bit(i) << i)
    }

    /// Écrit la énième valeur de cet usage.
    fn set(&self, data: &mut [u8], usage: u16, nth: usize, value: u32) {
        let Some(f) = self.all(usage).nth(nth) else { return };
        for i in 0..f.bits.min(32) {
            let (at, mask) = (1 + (f.at + i) / 8, 1 << ((f.at + i) % 8));
            if value >> i & 1 == 1 { data[at] |= mask } else { data[at] &= !mask }
        }
    }
}

/// Lit les rapports « Feature » d'un descripteur HID.
fn reports(descriptor: &[u8]) -> Vec<Report> {
    let mut out: Vec<Report> = vec![];
    let (mut page, mut size, mut count, mut id) = (0u16, 0usize, 0usize, 0u8);
    let mut usages: Vec<u16> = vec![];
    let mut range = (0u16, 0u16);
    let mut groups: Vec<u16> = vec![];
    let mut at = 0;
    while at < descriptor.len() {
        let head = descriptor[at];
        if head == 0xFE {
            // élément long, jamais utilisé en pratique
            at += 3 + descriptor.get(at + 1).copied().unwrap_or(0) as usize;
            continue;
        }
        let len = [0, 1, 2, 4][(head & 3) as usize];
        let Some(data) = descriptor.get(at + 1..at + 1 + len) else { break };
        let v = data.iter().rev().fold(0u32, |v, b| v << 8 | *b as u32);
        at += 1 + len;
        match head & 0xFC {
            0x04 => page = v as u16,
            0x74 => size = v as usize,
            0x94 => count = v as usize,
            0x84 => id = v as u8,
            0x08 => usages.push(v as u16),
            0x18 => range.0 = v as u16,
            0x28 => {
                range.1 = v as u16;
                usages.extend((range.0..=range.1).take(256));
            }
            0xA0 => {
                groups.push(usages.first().copied().filter(|_| page == PAGE).unwrap_or(0));
                usages.clear();
            }
            0xC0 => {
                groups.pop();
                usages.clear();
            }
            0xB0 => {
                let i = out.iter().position(|r| r.id == id).unwrap_or_else(|| {
                    out.push(Report { id, group: groups.last().copied().unwrap_or(0), ..Default::default() });
                    out.len() - 1
                });
                let r = &mut out[i];
                if size <= 32 && count <= 4096 {
                    for n in 0..count {
                        // bit 0 : constante, simple remplissage
                        if let Some(u) = usages.get(n).or(usages.last()).filter(|_| v & 1 == 0 || page == PAGE) {
                            r.fields.push(Field { usage: *u, at: r.bits + n * size, bits: size });
                        }
                    }
                    r.bits += size * count;
                }
                usages.clear();
            }
            0x80 | 0x90 => usages.clear(),
            _ => {}
        }
    }
    out
}

fn kind_name(kind: u32) -> &'static str {
    match kind {
        1 => "Clavier",
        2 => "Souris",
        3 => "Manette",
        4 => "Périphérique",
        5 => "Ambiance",
        6 => "Boîtier",
        7 => "Bouton",
        8 => "Meuble",
        9 => "Art",
        10 => "Casque",
        _ => "Éclairage",
    }
}

struct Lamps {
    dev: HidDevice,
    key: (u16, u16),
    name: String,
    update: Report,
    control: Report,
    /// Niveaux de rouge, vert, bleu, intensité de chaque lampe.
    levels: Vec<[u32; 4]>,
    places: Vec<[f32; 2]>,
    /// Largeur et hauteur, en mm.
    size: (f32, f32),
    interval: Duration,
}

fn ask(dev: &HidDevice, r: &Report) -> Result<Vec<u8>> {
    let mut b = r.blank();
    // Windows veut un tampon au moins aussi grand que le plus long rapport
    b.resize(b.len().max(1024), 0);
    let n = dev.get_feature_report(&mut b)?;
    ensure!(n > r.bits / 8, "réponse incomplète");
    Ok(b)
}

/// Positions de 0 à 1 dans le cadre de l'appareil.
fn spread(raw: &[(f32, f32)]) -> Vec<[f32; 2]> {
    let ends = |get: fn(&(f32, f32)) -> f32| raw.iter().map(get).fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
    let ((x0, x1), (y0, y1)) = (ends(|p| p.0), ends(|p| p.1));
    if x1 - x0 < 1.0 && y1 - y0 < 1.0 {
        // positions non renseignées : une ligne
        return (0..raw.len()).map(|i| [(i as f32 + 0.5) / raw.len() as f32, 0.5]).collect();
    }
    let place = |v: f32, a: f32, b: f32| if b - a < 1.0 { 0.5 } else { 0.05 + 0.9 * (v - a) / (b - a) };
    raw.iter().map(|p| [place(p.0, x0, x1), place(p.1, y0, y1)]).collect()
}

impl Lamps {
    fn open(api: &HidApi, path: &CString, key: (u16, u16), name: String) -> Result<Self> {
        let dev = api.open_path(path)?;
        let mut raw = [0u8; 4096];
        let n = dev.get_report_descriptor(&mut raw)?;
        let list = reports(&raw[..n]);
        let with = |usage: u16| list.iter().find(|r| r.all(usage).next().is_some()).cloned();
        let group = |g: u16| list.iter().find(|r| r.group == g).cloned();
        let about = group(0x02).context("rapport d'éclairage absent")?;
        let request = group(REQUEST).context("rapport d'éclairage absent")?;
        let response = group(RESPONSE).context("rapport d'éclairage absent")?;
        let update = group(UPDATE).context("rapport d'éclairage absent")?;
        let control = with(AUTONOMOUS).context("rapport d'éclairage absent")?;
        let slots = update.all(LAMP).count();
        ensure!(slots > 0 && COLOR.iter().all(|c| update.all(*c).count() == slots), "rapport de couleurs inattendu");

        let b = ask(&dev, &about)?;
        let (count, kind) = (about.get(&b, COUNT) as usize, about.get(&b, KIND));
        ensure!((1..=MAX_LAMPS).contains(&count), "aucune LED annoncée");
        let mm = |usage| about.get(&b, usage) as f32 / 1000.0;
        let size = (mm(WIDTH), mm(HEIGHT));
        let interval = Duration::from_micros(about.get(&b, INTERVAL) as u64);
        // la demande de la première lampe ; l'appareil avance ensuite tout seul
        let mut q = request.blank();
        request.set(&mut q, LAMP, 0, 0);
        dev.send_feature_report(&q)?;
        let (mut raw, mut levels) = (vec![(0.0, 0.0); count], vec![[255; 4]; count]);
        for i in 0..count {
            let mut b = ask(&dev, &response)?;
            if response.get(&b, LAMP) as usize != i {
                request.set(&mut q, LAMP, 0, i as u32);
                dev.send_feature_report(&q)?;
                b = ask(&dev, &response)?;
            }
            ensure!(response.get(&b, LAMP) as usize == i, "lampe {i} illisible");
            raw[i] = (response.get(&b, X) as f32 / 1000.0, response.get(&b, Y) as f32 / 1000.0);
            levels[i] = LEVELS.map(|l| response.get(&b, l));
        }
        let name = if name.is_empty() || name.contains("VHF") { kind_name(kind).to_string() } else { name };
        Ok(Self { dev, key, name, update, control, levels, places: spread(&raw), size, interval })
    }

    /// Vrai : l'appareil joue son propre effet.
    fn autonomous(&self, on: bool) -> Result<()> {
        let mut b = self.control.blank();
        self.control.set(&mut b, AUTONOMOUS, 0, on as u32);
        Ok(self.dev.send_feature_report(&b)?)
    }

    fn paint(&self, colors: &[Rgb]) -> Result<()> {
        for b in frames(&self.update, &self.levels, colors) {
            self.dev.send_feature_report(&b)?;
        }
        Ok(())
    }
}

/// Rapports à envoyer pour une image ; le dernier demande de l'afficher.
fn frames(update: &Report, levels: &[[u32; 4]], colors: &[Rgb]) -> Vec<Vec<u8>> {
    let lamps: Vec<_> = levels.iter().zip(colors).enumerate().collect();
    let slots = update.all(LAMP).count().max(1);
    let last = lamps.len().div_ceil(slots).max(1) - 1;
    let fill = |(n, part): (usize, &[(usize, (&[u32; 4], &Rgb))])| {
        let mut b = update.blank();
        update.set(&mut b, COUNT, 0, part.len() as u32);
        update.set(&mut b, FLAGS, 0, (n == last) as u32);
        for (slot, (id, (level, c))) in part.iter().enumerate() {
            update.set(&mut b, LAMP, slot, *id as u32);
            for (k, v) in [c.r, c.g, c.b].into_iter().enumerate() {
                update.set(&mut b, COLOR[k], slot, v as u32 * level[k].min(255) / 255);
            }
            let lit = **c != Rgb::BLACK;
            update.set(&mut b, COLOR[3], slot, if lit { level[3].clamp(1, 255) } else { 0 });
        }
        b
    };
    lamps.chunks(slots).enumerate().map(fill).collect()
}

struct All {
    list: Vec<Lamps>,
    ready: bool,
}

pub fn open() -> Result<Box<dyn RgbDevice>> {
    let api = HidApi::new()?;
    let (mut list, mut last) = (vec![], None);
    let known = |d: &hidapi::DeviceInfo| (d.vendor_id(), d.product_id()) == G_HUB;
    for d in api.device_list().filter(|d| d.usage_page() == PAGE && d.usage() == 1 && !known(d)) {
        let name = d.product_string().unwrap_or_default().trim().to_string();
        match Lamps::open(&api, &d.path().to_owned(), (d.vendor_id(), d.product_id()), name) {
            Ok(l) => list.push(l),
            Err(e) => last = Some(e),
        }
    }
    *CLAIMED.lock().unwrap_or_else(|e| e.into_inner()) = list.iter().map(|l| l.key).collect();
    match last {
        _ if !list.is_empty() => Ok(Box::new(All { list, ready: false })),
        Some(e) => Err(e),
        None => bail!("non branché"),
    }
}

impl RgbDevice for All {
    fn zones(&self) -> Vec<Zone> {
        let mut zones: Vec<Zone> = vec![];
        for l in &self.list {
            let n = zones.iter().filter(|z| z.id.starts_with(&format!("{:04x}-{:04x}", l.key.0, l.key.1))).count() + 1;
            let name = if n > 1 { format!("{} {n}", l.name) } else { l.name.clone() };
            // à l'échelle des autres éléments du plan
            let (w, h) = ((l.size.0 * 0.45).clamp(14.0, 210.0), (l.size.1 * 0.45).clamp(10.0, 60.0));
            zones.push(Zone { id: format!("{:04x}-{:04x}#{n}", l.key.0, l.key.1), name, leds: l.places.clone(), default_rect: [0.0, 0.0, w, h] });
        }
        let sizes: Vec<_> = zones.iter().map(|z| (z.default_rect[2], z.default_rect[3])).collect();
        for (z, r) in zones.iter_mut().zip(super::openrgb::arrange(&sizes)) {
            z.default_rect = r;
        }
        zones
    }

    fn details(&self) -> String {
        self.list.iter().map(|l| format!("{} : {} LED", l.name, l.places.len())).collect::<Vec<_>>().join(" · ")
    }

    fn write(&mut self, colors: &[Rgb]) -> Result<()> {
        if !self.ready {
            self.list.iter().try_for_each(|l| l.autonomous(false))?;
            self.ready = true;
        }
        let mut rest = colors;
        for l in &self.list {
            let (mine, next) = rest.split_at(l.places.len().min(rest.len()));
            l.paint(mine)?;
            rest = next;
        }
        Ok(())
    }

    fn frame_interval(&self) -> Duration {
        self.list.iter().map(|l| l.interval).max().unwrap_or_default().clamp(Duration::from_millis(50), Duration::from_secs(1))
    }

    fn release(&mut self) {
        self.list.iter().for_each(|l| drop(l.autonomous(true)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Descripteur de la souris virtuelle de G HUB, relevé sur un vrai PC.
    const REAL: &str = "05590901A1010902A10285010903150027FFFF000075109501B103090409050906090709081500 27FFFFFF7F75209505B103C00920A10285020921150027FFFF000075109501B102C00922A10285030921150027FFFF000075109501B1020923092409250927092615 0027FFFFFF7F75209505B10209280929092A092B092C092D150026FF0075089506B102C00950A1028504090309551500250875089502B1020921150027FFFF000075109508B1020951095209530954095109520953095409510952095309540951095209530954095109520953095409510952095309540951095209530954095109520953095415 0026FF0075089520B102C00960A10285050955150025087508 9501B10209610962150027FFFF000075109502B1020951095209530954150026FF0075089504B102C00970A10285060971150025017508 9501B102C08507050A0901150025017508950181 02C0";

    fn real() -> Vec<Report> {
        let hex: String = REAL.split_whitespace().collect();
        reports(&(0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect::<Vec<_>>())
    }

    #[test]
    fn reads_a_real_descriptor() {
        let list = real();
        assert_eq!(list.iter().map(|r| (r.id, r.group, r.bits / 8)).collect::<Vec<_>>(), [(1, 0x02, 22), (2, 0x20, 2), (3, 0x22, 28), (4, 0x50, 50), (5, 0x60, 9), (6, 0x70, 1)]);
        let mut answer = vec![1, 8, 0, 0x60, 0x35, 1, 0, 0x48, 1, 2, 0, 0x8C, 0xA0, 0, 0, 2, 0, 0, 0, 0x35, 0x82, 0, 0];
        let r = &list[0];
        assert_eq!([COUNT, WIDTH, HEIGHT, KIND, INTERVAL].map(|u| r.get(&answer, u)), [8, 79200, 131400, 2, 33333]);
        answer.truncate(4);
        assert_eq!(r.get(&answer, INTERVAL), 0, "une réponse courte ne fait rien planter");
    }

    #[test]
    fn frames_fill_every_slot() {
        let update = real()[3].clone();
        let colors: Vec<Rgb> = (0..10).map(|i| Rgb::new(i * 20, 255, 0)).collect();
        let f = frames(&update, &[[255, 255, 255, 1]; 10], &colors);
        assert_eq!(f.len(), 2);
        assert_eq!((&f[0][..5], &f[1][..7]), (&[4, 8, 0, 0, 0][..], &[4, 2, 1, 8, 0, 9, 0][..]), "seule la dernière partie demande l'affichage");
        assert_eq!(f[1][19..27], [160, 255, 0, 1, 180, 255, 0, 1]);
        let dark = frames(&update, &[[255, 255, 255, 255]; 1], &[Rgb::BLACK]);
        assert_eq!(dark[0][19..23], [0; 4]);
    }

    #[test]
    fn odd_descriptors_do_not_crash() {
        assert!(reports(&[]).is_empty());
        assert!(reports(&[0x27, 0xFF]).is_empty());
        assert!(reports(&[0xFE, 0xFF, 0x00]).is_empty());
        let mut seed = 7u32;
        for _ in 0..2000 {
            let noise: Vec<u8> = (0..64)
                .map(|_| {
                    seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                    (seed >> 16) as u8
                })
                .collect();
            for r in reports(&noise) {
                let mut b = r.blank();
                r.fields.iter().for_each(|f| r.set(&mut b, f.usage, 0, 1));
            }
        }
    }

    #[test]
    fn lamps_are_spread_in_their_frame() {
        let p = spread(&[(0.0, 0.0), (10.0, 0.0), (20.0, 40.0)]);
        assert!(p[0] == [0.05, 0.05] && (p[1][0] - 0.5).abs() < 1e-6 && p[2] == [0.95, 0.95]);
        assert_eq!(spread(&[(0.0, 0.0), (0.0, 0.0)]), [[0.25, 0.5], [0.75, 0.5]]);
    }
}
