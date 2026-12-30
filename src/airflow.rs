//! Schéma du boîtier et estimation du flux d'air.
//!
//! Le boîtier est vu de côté, façade à droite. Chaque ventilateur pousse un débit
//! proportionnel à sa vitesse et au cube de son diamètre ; l'excédent passe par les
//! grilles arrière. Le champ de vitesse vient d'un écoulement potentiel en 2D :
//! une bonne idée du trajet de l'air, pas une simulation thermique.

use crate::calibrate::{self, Speeds};
use crate::fan_link::HEADERS;
use serde::{Deserialize, Serialize};

/// Taille du dessin, en unités ; le boîtier y est en retrait pour montrer l'extérieur.
pub const CANVAS: (f32, f32) = (100.0, 96.0);
pub const CASE: [f32; 4] = [11.0, 11.0, 78.0, 74.0];
/// Carte graphique, en fraction du boîtier.
const GPU: [f32; 4] = [0.0, 0.6, 0.66, 0.09];
/// Grilles arrière (équerres PCI), en fraction de la hauteur.
const VENTS: (f32, f32) = (0.56, 0.86);
const MM_PER_UNIT: f32 = 5.6;
const THICKNESS: f32 = 5.0;
/// Vitesse supposée quand la prise est inconnue.
const ASSUMED_RPM: f32 = 900.0;
/// Un radiateur freine l'air.
const RADIATOR: f32 = 0.6;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Unknown,
    /// Prise SYS_FAN, à partir de 0.
    Header(u8),
    /// Ventilateurs du H115i.
    Radiator,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wall {
    Front,
    Back,
    Top,
    Bottom,
    /// Sur le panneau latéral, face à nous.
    Side,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CaseFan {
    pub name: String,
    /// Centre, en fraction du boîtier ; 0 ou 1 = contre une paroi.
    pub x: f32,
    pub y: f32,
    /// Diamètre en mm.
    pub size: u16,
    /// Vrai : l'air entre dans le boîtier.
    pub intake: bool,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Airflow {
    /// Lueur pilote les prises SYS_FAN à la place du BIOS.
    pub control: bool,
    /// Calibrage : radiateur, puis SYS_FAN1 à 4.
    pub speeds: [Option<Speeds>; calibrate::FANS],
    /// Plage bruyante à éviter sur chaque prise SYS_FAN, en %.
    pub avoid: [Option<(u8, u8)>; HEADERS.len()],
    /// Ancien emplacement des écarts, déplacés dans chaque profil (`CoolingConfig::trims`).
    #[serde(skip_serializing)]
    pub trims: Option<[i8; 5]>,
    pub fans: Vec<CaseFan>,
}

impl Default for Airflow {
    fn default() -> Self {
        let fan = |name: &str, x, y, intake, source| CaseFan { name: name.into(), x, y, size: 120, intake, source };
        let q = Source::Unknown;
        Self {
            control: false,
            speeds: [None; calibrate::FANS],
            avoid: [None; HEADERS.len()],
            trims: None,
            fans: vec![
                fan("Avant 1", 1.0, 0.17, true, q),
                fan("Avant 2", 1.0, 0.48, true, q),
                fan("Avant 3", 1.0, 0.79, true, q),
                fan("Arrière", 0.0, 0.32, false, q),
                fan("Radiateur 1", 0.68, 0.0, false, Source::Radiator),
                fan("Radiateur 2", 0.38, 0.0, false, Source::Radiator),
            ],
        }
    }
}

impl CaseFan {
    pub fn wall(&self) -> Wall {
        match (self.x, self.y) {
            (x, _) if x >= 1.0 => Wall::Front,
            (x, _) if x <= 0.0 => Wall::Back,
            (_, y) if y <= 0.0 => Wall::Top,
            (_, y) if y >= 1.0 => Wall::Bottom,
            _ => Wall::Side,
        }
    }

    fn half(&self) -> (f32, f32) {
        let r = self.size as f32 / MM_PER_UNIT / 2.0;
        (r / CASE[2], r / CASE[3])
    }

    /// Déplace le ventilateur ; près d'une paroi, il s'y accroche.
    pub fn place(&mut self, x: f32, y: f32) {
        let (hx, hy) = self.half();
        let (cx, cy) = (x.clamp(hx, 1.0 - hx), y.clamp(hy, 1.0 - hy));
        let walls = [(x, 0.0, cy), (1.0 - x, 1.0, cy), (y, cx, 0.0), (1.0 - y, cx, 1.0)];
        let near = walls.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)).filter(|w| w.0 < 0.13);
        (self.x, self.y) = near.map_or((cx, cy), |w| (w.1, w.2));
    }

    /// Cadre dans le dessin : x, y, largeur, hauteur.
    pub fn rect(&self) -> [f32; 4] {
        let (cx, cy) = (CASE[0] + self.x * CASE[2], CASE[1] + self.y * CASE[3]);
        let d = self.size as f32 / MM_PER_UNIT;
        match self.wall() {
            Wall::Front => [cx - THICKNESS, cy - d / 2.0, THICKNESS, d],
            Wall::Back => [cx, cy - d / 2.0, THICKNESS, d],
            Wall::Top => [cx - d / 2.0, cy, d, THICKNESS],
            Wall::Bottom => [cx - d / 2.0, cy - THICKNESS, d, THICKNESS],
            Wall::Side => [cx - d / 2.0, cy - d / 2.0, d, d],
        }
    }

    /// Sens de la flèche : 0 droite, 1 bas, 2 gauche, 3 haut, 4 entre, 5 sort.
    pub fn arrow(&self) -> i32 {
        let inward = match self.wall() {
            Wall::Front => 2,
            Wall::Back => 0,
            Wall::Top => 1,
            Wall::Bottom => 3,
            Wall::Side => return if self.intake { 4 } else { 5 },
        };
        if self.intake { inward } else { (inward + 2) % 4 }
    }

    /// Débit, 1 = un 120 mm à 1000 tr/min ; positif = entrant.
    fn flow(&self, rpm: Option<f32>) -> f32 {
        let q = rpm.unwrap_or(ASSUMED_RPM) / 1000.0 * (self.size as f32 / 120.0).powi(3);
        let q = if self.source == Source::Radiator { q * RADIATOR } else { q };
        if self.intake { q } else { -q }
    }
}

pub fn gpu_rect() -> [f32; 4] {
    [CASE[0] + GPU[0] * CASE[2], CASE[1] + GPU[1] * CASE[3], GPU[2] * CASE[2], GPU[3] * CASE[3]]
}

/// Entrant, sortant (sans les grilles).
pub fn balance(fans: &[(CaseFan, Option<f32>)]) -> (f32, f32) {
    fans.iter().fold((0.0, 0.0), |(i, o), (f, rpm)| {
        let q = f.flow(*rpm);
        (i + q.max(0.0), o - q.min(0.0))
    })
}

pub fn verdict((inflow, outflow): (f32, f32)) -> &'static str {
    let gap = (inflow - outflow) / inflow.max(outflow).max(0.01);
    if inflow.max(outflow) < 0.05 {
        "Aucun ventilateur ne tourne."
    } else if gap > 0.12 {
        "Pression positive : le surplus sort par les grilles, peu de poussière entre."
    } else if gap < -0.12 {
        "Pression négative : de l'air non filtré entre par les grilles arrière."
    } else {
        "Pression équilibrée : il entre à peu près autant d'air qu'il en sort."
    }
}

const GX: usize = 60;
const GY: usize = 56;
/// Pixels par unité du dessin.
pub const PIXELS: usize = 5;
pub const IMAGE: (usize, usize) = (CANVAS.0 as usize * PIXELS, CANVAS.1 as usize * PIXELS);
const MAX_PARTICLES: usize = 900;

struct Vent {
    cells: Vec<usize>,
    flow: f32,
    wall: Wall,
    /// Chaleur prise en traversant un radiateur.
    heat: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Entering(f32),
    Inside,
    Leaving(f32, Wall),
}

struct Particle {
    /// Position en cellules du boîtier.
    x: f32,
    y: f32,
    speed: f32,
    age: f32,
    heat: f32,
    wall: Wall,
    phase: Phase,
}

pub struct Sim {
    phi: Vec<f32>,
    source: Vec<f32>,
    solid: Vec<bool>,
    velocity: Vec<[f32; 2]>,
    vents: Vec<Vent>,
    known: Vec<(CaseFan, Option<f32>)>,
    gpu_heat: f32,
    particles: Vec<Particle>,
    owed: f32,
    light: Vec<[f32; 3]>,
    seed: u32,
}

fn cell(x: usize, y: usize) -> usize {
    y * GX + x
}

fn outward(wall: Wall) -> (f32, f32) {
    match wall {
        Wall::Front => (1.0, 0.0),
        Wall::Back => (-1.0, 0.0),
        Wall::Top => (0.0, -1.0),
        Wall::Bottom => (0.0, 1.0),
        Wall::Side => (0.0, 0.0),
    }
}

impl Default for Sim {
    fn default() -> Self {
        let inside = |v: f32, a: f32, len: f32| v >= a && v < a + len;
        let solid = (0..GX * GY)
            .map(|i| {
                let (x, y) = (((i % GX) as f32 + 0.5) / GX as f32, ((i / GX) as f32 + 0.5) / GY as f32);
                inside(x, GPU[0], GPU[2]) && inside(y, GPU[1], GPU[3])
            })
            .collect();
        Self {
            phi: vec![0.0; GX * GY],
            source: vec![0.0; GX * GY],
            solid,
            velocity: vec![[0.0; 2]; GX * GY],
            vents: vec![],
            known: vec![],
            gpu_heat: 0.0,
            particles: vec![],
            owed: 0.0,
            light: vec![[0.0; 3]; IMAGE.0 * IMAGE.1],
            seed: 0x9E37_79B9,
        }
    }
}

impl Sim {
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed >> 8) as f32 / (1 << 24) as f32
    }

    fn cells(&self, fan: &CaseFan) -> Vec<usize> {
        let (hx, hy) = fan.half();
        let along = |c: f32, h: f32, n: usize| (((c - h) * n as f32).round().max(0.0) as usize)..(((c + h) * n as f32).round() as usize).min(n);
        let (xs, ys) = (along(fan.x, hx, GX), along(fan.y, hy, GY));
        let all: Vec<usize> = match fan.wall() {
            Wall::Front => ys.map(|y| cell(GX - 1, y)).collect(),
            Wall::Back => ys.map(|y| cell(0, y)).collect(),
            Wall::Top => xs.map(|x| cell(x, 0)).collect(),
            Wall::Bottom => xs.map(|x| cell(x, GY - 1)).collect(),
            Wall::Side => ys
                .flat_map(|y| xs.clone().map(move |x| (x, y)))
                .filter(|(x, y)| {
                    let (dx, dy) = (((*x as f32 + 0.5) / GX as f32 - fan.x) / hx, ((*y as f32 + 0.5) / GY as f32 - fan.y) / hy);
                    dx * dx + dy * dy <= 1.0
                })
                .map(|(x, y)| cell(x, y))
                .collect(),
        };
        all.into_iter().filter(|c| !self.solid[*c]).collect()
    }

    /// Met à jour les débits ; ne recalcule l'écoulement que s'ils ont vraiment changé.
    pub fn set(&mut self, fans: &[(CaseFan, Option<f32>)], gpu: f32, liquid: f32) {
        self.gpu_heat = ((gpu - 30.0) / 45.0).clamp(0.0, 1.0);
        let close = |a: Option<f32>, b: Option<f32>| match (a, b) {
            (Some(a), Some(b)) => (a - b).abs() < 25.0,
            _ => a == b,
        };
        if self.known.len() == fans.len() && !self.vents.is_empty() && self.known.iter().zip(fans).all(|(a, b)| a.0 == b.0 && close(a.1, b.1)) {
            return;
        }
        self.known = fans.to_vec();
        let warm = ((liquid - 22.0) / 25.0).clamp(0.1, 1.0);
        self.vents = fans
            .iter()
            .map(|(f, rpm)| Vent { cells: self.cells(f), flow: f.flow(*rpm), wall: f.wall(), heat: if f.source == Source::Radiator { warm } else { 0.0 } })
            .filter(|v| !v.cells.is_empty())
            .collect();
        // l'air en trop ou manquant passe par les grilles arrière
        let net: f32 = self.vents.iter().map(|v| v.flow).sum();
        let rows = (VENTS.0 * GY as f32) as usize..(VENTS.1 * GY as f32) as usize;
        let cells = rows.map(|y| cell(0, y)).filter(|c| !self.solid[*c]).collect();
        self.vents.push(Vent { cells, flow: -net, wall: Wall::Back, heat: 0.0 });
        self.solve();
    }

    fn solve(&mut self) {
        self.source.fill(0.0);
        for v in &self.vents {
            for c in &v.cells {
                self.source[*c] += v.flow / v.cells.len() as f32;
            }
        }
        let near = |i: usize| {
            let (x, y) = (i % GX, i / GX);
            [(x > 0).then(|| i - 1), (x + 1 < GX).then(|| i + 1), (y > 0).then(|| i - GX), (y + 1 < GY).then(|| i + GX)]
        };
        for _ in 0..400 {
            for i in 0..GX * GY {
                if self.solid[i] {
                    continue;
                }
                let (mut sum, mut n) = (self.source[i], 0.0);
                for j in near(i).into_iter().flatten().filter(|j| !self.solid[*j]) {
                    sum += self.phi[j];
                    n += 1.0;
                }
                if n > 0.0 {
                    self.phi[i] += 1.85 * (sum / n - self.phi[i]);
                }
            }
        }
        // le potentiel est défini à une constante près : on l'empêche de dériver
        let mean = self.phi.iter().sum::<f32>() / self.phi.len() as f32;
        self.phi.iter_mut().for_each(|p| *p -= mean);
        for i in 0..GX * GY {
            let flux = |j: Option<usize>| j.filter(|j| !self.solid[*j] && !self.solid[i]).map_or(0.0, |j| self.phi[i] - self.phi[j]);
            let [l, r, u, d] = near(i).map(flux);
            self.velocity[i] = [(r - l) / 2.0, (d - u) / 2.0];
        }
    }

    /// Vitesse lissée entre les cellules voisines.
    fn at(&self, x: f32, y: f32) -> [f32; 2] {
        let (fx, fy) = ((x - 0.5).clamp(0.0, GX as f32 - 1.001), (y - 0.5).clamp(0.0, GY as f32 - 1.001));
        let (ix, iy) = (fx as usize, fy as usize);
        let (tx, ty) = (fx - ix as f32, fy - iy as f32);
        let mut out = [0.0; 2];
        for (dx, dy, k) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] {
            let v = self.velocity[cell(ix + dx, iy + dy)];
            out[0] += v[0] * k;
            out[1] += v[1] * k;
        }
        out
    }

    fn spawn(&mut self) {
        let total: f32 = self.vents.iter().map(|v| v.flow.max(0.0)).sum();
        let mut pick = self.random() * total;
        let (a, b, c) = (self.random(), self.random(), self.random());
        let Some(v) = self.vents.iter().find(|v| {
            pick -= v.flow.max(0.0);
            v.flow > 0.0 && pick <= 0.0
        }) else {
            return;
        };
        let at = v.cells[(a * v.cells.len() as f32) as usize % v.cells.len()];
        let (x, y) = ((at % GX) as f32 + b, (at / GX) as f32 + c);
        let speed = (v.flow / v.cells.len() as f32 * SPEED).clamp(4.0, MAX_SPEED);
        let phase = if v.wall == Wall::Side { Phase::Inside } else { Phase::Entering(OUTSIDE) };
        self.particles.push(Particle { x, y, speed, age: 0.0, heat: v.heat, wall: v.wall, phase });
    }

    pub fn step(&mut self, dt: f32) {
        let inflow: f32 = self.vents.iter().map(|v| v.flow.max(0.0)).sum();
        self.owed = (self.owed + inflow * 34.0 * dt).min(60.0);
        while self.owed >= 1.0 {
            self.owed -= 1.0;
            if self.particles.len() < MAX_PARTICLES {
                self.spawn();
            }
        }
        // sortie de chaque cellule : paroi et part de l'air qui s'en va
        let mut exits: Vec<Option<(Wall, f32, f32)>> = vec![None; GX * GY];
        for v in self.vents.iter().filter(|v| v.flow < 0.0) {
            let q = -v.flow / v.cells.len() as f32;
            v.cells.iter().for_each(|c| exits[*c] = Some((v.wall, q, v.heat)));
        }
        self.light.iter_mut().for_each(|l| l.iter_mut().for_each(|c| *c *= 0.84));
        let mut list = std::mem::take(&mut self.particles);
        list.retain_mut(|p| {
            let (x0, y0) = shown(p);
            p.age += dt;
            let alive = match p.phase {
                Phase::Entering(d) => {
                    let d = d - p.speed * dt;
                    p.phase = if d > 0.0 { Phase::Entering(d) } else { Phase::Inside };
                    true
                }
                Phase::Leaving(d, w) => {
                    p.phase = Phase::Leaving(d + p.speed * dt, w);
                    d < OUTSIDE && w != Wall::Side
                }
                Phase::Inside => self.drift(p, dt, &exits),
            };
            let (x1, y1) = shown(p);
            let fade = match p.phase {
                Phase::Entering(d) | Phase::Leaving(d, _) => 0.75 * (1.0 - d / OUTSIDE),
                Phase::Inside => (p.age * 3.0).min(1.0) * 0.75,
            };
            self.stroke((x0, y0), (x1, y1), tint(p.heat).map(|c| c * fade.clamp(0.0, 1.0)));
            alive && p.age < 14.0
        });
        self.particles = list;
    }

    fn drift(&mut self, p: &mut Particle, dt: f32, exits: &[Option<(Wall, f32, f32)>]) -> bool {
        let here = cell((p.x as usize).min(GX - 1), (p.y as usize).min(GY - 1));
        if let Some((wall, q, heat)) = exits[here] {
            let [u, v] = self.at(p.x, p.y);
            let through = (u * u + v * v).sqrt();
            // l'air qui atteint une sortie la prend, sauf s'il la longe
            if self.random() < (q / (q + through)).max(0.25) {
                p.heat = p.heat.max(heat);
                p.speed = (q * SPEED).clamp(4.0, MAX_SPEED);
                p.phase = Phase::Leaving(0.0, wall);
                return wall != Wall::Side;
            }
        }
        let [u, v] = self.at(p.x, p.y).map(|c| c * SPEED);
        let k = (MAX_SPEED / (u * u + v * v).sqrt().max(0.01)).min(1.0) * dt;
        // un peu de turbulence, pour ne pas voir que des lignes parfaites
        let (jx, jy) = ((self.random() - 0.5) * 5.0 * dt, (self.random() - 0.5) * 5.0 * dt);
        let (x, y) = ((p.x + u * k + jx).clamp(0.05, GX as f32 - 0.05), (p.y + v * k + jy).clamp(0.05, GY as f32 - 0.05));
        if !self.solid[cell(x as usize, y as usize)] {
            (p.x, p.y) = (x, y);
        } else if !self.solid[cell(x as usize, p.y as usize)] {
            p.x = x;
        }
        let (cx, cy) = (p.x / GX as f32, p.y / GY as f32);
        let near_gpu = cx < GPU[2] + 0.04 && cy > GPU[1] - 0.09 && cy < GPU[1] + GPU[3] + 0.07;
        if near_gpu {
            p.heat = (p.heat + self.gpu_heat * 0.9 * dt).min(1.0);
        }
        true
    }

    fn stroke(&mut self, a: (f32, f32), b: (f32, f32), color: [f32; 3]) {
        let n = ((b.0 - a.0).abs().max((b.1 - a.1).abs()).ceil() as usize).clamp(1, 40);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let (x, y) = ((a.0 + (b.0 - a.0) * t) as isize, (a.1 + (b.1 - a.1) * t) as isize);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (x, y) = (x + dx, y + dy);
                if x >= 0 && y >= 0 && (x as usize) < IMAGE.0 && (y as usize) < IMAGE.1 {
                    let l = &mut self.light[y as usize * IMAGE.0 + x as usize];
                    for (l, c) in l.iter_mut().zip(color) {
                        *l = l.max(c);
                    }
                }
            }
        }
    }

    pub fn paint(&self, out: &mut [slint::Rgb8Pixel]) {
        for (px, l) in out.iter_mut().zip(&self.light) {
            let f = |v: f32, base: f32| (base + v).min(255.0) as u8;
            *px = slint::Rgb8Pixel { r: f(l[0], 10.0), g: f(l[1], 11.0), b: f(l[2], 14.0) };
        }
    }
}

/// Cellules par seconde pour un débit de 1 par cellule.
const SPEED: f32 = 330.0;
const MAX_SPEED: f32 = 45.0;
/// Distance visible hors du boîtier, en cellules.
const OUTSIDE: f32 = 8.0;

/// Position dans l'image, en pixels.
fn shown(p: &Particle) -> (f32, f32) {
    let (wall, d) = match p.phase {
        Phase::Entering(d) => (p.wall, d),
        Phase::Leaving(d, w) => (w, d),
        Phase::Inside => (p.wall, 0.0),
    };
    let (ox, oy) = outward(wall);
    let (x, y) = ((p.x + ox * d) / GX as f32, (p.y + oy * d) / GY as f32);
    ((CASE[0] + x * CASE[2]) * PIXELS as f32, (CASE[1] + y * CASE[3]) * PIXELS as f32)
}

/// Bleu frais, orange tiède, rouge chaud.
fn tint(heat: f32) -> [f32; 3] {
    const STOPS: [[f32; 3]; 3] = [[60.0, 150.0, 245.0], [245.0, 165.0, 60.0], [245.0, 60.0, 35.0]];
    let h = heat.clamp(0.0, 1.0) * 2.0;
    let i = (h as usize).min(1);
    std::array::from_fn(|c| STOPS[i][c] + (STOPS[i + 1][c] - STOPS[i][c]) * (h - i as f32))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fans() -> Vec<(CaseFan, Option<f32>)> {
        Airflow::default().fans.into_iter().map(|f| (f, Some(1000.0))).collect()
    }

    #[test]
    fn snaps_to_walls() {
        let mut f = Airflow::default().fans[0].clone();
        f.place(0.97, 0.02);
        assert_eq!(f.wall(), Wall::Top, "la paroi la plus proche gagne");
        f.place(0.05, 0.5);
        assert_eq!((f.wall(), f.arrow()), (Wall::Back, 0));
        f.intake = false;
        assert_eq!(f.arrow(), 2);
        f.place(0.5, 0.5);
        assert_eq!((f.wall(), f.arrow()), (Wall::Side, 5));
        f.place(9.0, 9.0);
        let [x, y, w, h] = f.rect();
        assert!(x >= CASE[0] - 0.01 && y >= CASE[1] - 0.01 && x + w <= CASE[0] + CASE[2] + 0.01 && y + h <= CASE[1] + CASE[3] + 0.01);
    }

    #[test]
    fn air_goes_from_front_to_back() {
        let mut s = Sim::default();
        s.set(&fans(), 40.0, 30.0);
        assert!(s.source.iter().sum::<f32>().abs() < 1e-3, "tout ce qui entre ressort");
        let v = s.at(GX as f32 * 0.8, GY as f32 * 0.45);
        assert!(v[0] < 0.0, "de la façade (droite) vers l'arrière : {v:?}");
        assert!(s.phi.iter().all(|p| p.is_finite()));
    }

    #[test]
    fn particles_stay_reasonable() {
        let mut s = Sim::default();
        s.set(&fans(), 60.0, 35.0);
        for _ in 0..200 {
            s.step(0.066);
        }
        assert!((50..=MAX_PARTICLES).contains(&s.particles.len()), "{}", s.particles.len());
        assert!(s.particles.iter().all(|p| (0.0..=GX as f32).contains(&p.x) && (0.0..=GY as f32).contains(&p.y)));
        s.set(&[], 40.0, 30.0);
        s.step(0.066);
    }

    #[test]
    fn verdicts() {
        assert!(verdict((3.0, 1.0)).starts_with("Pression positive"));
        assert!(verdict((1.0, 3.0)).starts_with("Pression négative"));
        assert!(verdict((2.0, 2.1)).starts_with("Pression équilibrée"));
        assert!(verdict((0.0, 0.0)).starts_with("Aucun"));
    }
}
