//! Zones du clavier : une couleur par touche, le reste éteint ou suivant l'effet.
//! Une touche est désignée par sa place (code de balayage), pas par sa lettre :
//! les couleurs restent donc justes d'une langue de clavier à l'autre.

use crate::lang::pick;
use crate::types::Rgb;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Touche étendue (préfixe E0), puis touches propres au clavier.
const EXT: u16 = 0x100;
const OWN: u16 = 0x200;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeysConfig {
    pub on: bool,
    /// Éteindre tout sauf le clavier.
    pub alone: bool,
    /// Les touches sans couleur suivent l'effet, au lieu d'être éteintes.
    pub effect: bool,
    /// Luminosité du clavier, à la place de la luminosité générale.
    pub level: f32,
    /// Voyants Verr. num et Verr. maj, allumés en blanc par le clavier lui-même.
    pub locks: bool,
    pub colors: BTreeMap<u16, Rgb>,
}

impl Default for KeysConfig {
    fn default() -> Self {
        Self { on: false, alone: false, effect: false, level: 0.8, locks: true, colors: BTreeMap::new() }
    }
}

impl KeysConfig {
    /// Désactivées des deux côtés, elles ne comptent pas.
    pub fn same(&self, o: &Self) -> bool {
        (!self.on && !o.on) || self == o
    }

    /// Les deux couleurs les plus utilisées, pour résumer.
    pub fn main_colors(&self) -> Option<(Rgb, Rgb)> {
        let mut count: Vec<(Rgb, usize)> = vec![];
        for c in self.colors.values() {
            match count.iter_mut().find(|x| x.0 == *c) {
                Some(x) => x.1 += 1,
                None => count.push((*c, 1)),
            }
        }
        count.sort_by_key(|x| std::cmp::Reverse(x.1));
        let first = count.first()?.0;
        Some((first, count.get(1).map_or(first, |x| x.0)))
    }

    /// Le reste du PC est éteint.
    pub fn only_keyboard(&self) -> bool {
        self.on && self.alone
    }

    pub fn paint(&mut self, keys: impl IntoIterator<Item = u16>, color: Option<Rgb>) {
        self.on = true;
        for k in keys {
            match color {
                Some(c) => self.colors.insert(k, c),
                None => self.colors.remove(&k),
            };
        }
    }
}

/// Touche dessinée : code, puis place et taille en largeurs de touche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Key {
    pub id: u16,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Taille du dessin, en largeurs de touche.
pub const BOARD: (f32, f32) = (22.5, 6.25);
const NAV: f32 = 15.25;
const PAD: f32 = 18.5;

/// Touches dans l'ordre des LED du Keychron V6, ISO (109) ou ANSI (108).
pub fn board(leds: usize) -> Vec<Key> {
    let iso = match leds {
        109 => true,
        108 => false,
        _ => return vec![],
    };
    let mut out = Vec::with_capacity(leds);
    let mut row = |y: f32, start: f32, list: &[(u16, f32)]| {
        let mut x = start;
        for (id, w) in list {
            out.push(Key { id: *id, x, y, w: *w, h: 1.0 });
            x += w;
        }
    };
    let run = |from: u16, to: u16| (from..=to).map(|id| (id, 1.0)).collect::<Vec<_>>();
    let with = |head: &[(u16, f32)], mid: Vec<(u16, f32)>, tail: &[(u16, f32)]| [head, &mid, tail].concat();
    let ext = |c: u16| (EXT | c, 1.0);

    row(0.0, 0.0, &[(0x01, 1.0)]);
    row(0.0, 1.25, &run(0x3B, 0x3E));
    row(0.0, 5.5, &run(0x3F, 0x42));
    row(0.0, 9.75, &[(0x43, 1.0), (0x44, 1.0), (0x57, 1.0), (0x58, 1.0)]);
    row(0.0, NAV, &[ext(0x37), (OWN, 1.0), (OWN + 1, 1.0)]);
    row(0.0, PAD, &run(OWN + 2, OWN + 5));

    row(1.25, 0.0, &with(&[(0x29, 1.0)], run(0x02, 0x0D), &[(0x0E, 2.0)]));
    row(1.25, NAV, &[ext(0x52), ext(0x47), ext(0x49)]);
    row(1.25, PAD, &[(0x45, 1.0), ext(0x35), (0x37, 1.0), (0x4A, 1.0)]);

    row(2.25, 0.0, &with(&[(0x0F, 1.5)], run(0x10, 0x1B), &[if iso { (0x1C, 1.5) } else { (0x2B, 1.5) }]));
    row(2.25, NAV, &[ext(0x53), ext(0x4F), ext(0x51)]);
    row(2.25, PAD, &run(0x47, 0x49));

    row(3.25, 0.0, &with(&[(0x3A, 1.75)], run(0x1E, 0x28), &[if iso { (0x2B, 1.0) } else { (0x1C, 2.25) }]));
    row(3.25, PAD, &run(0x4B, 0x4D));
    row(2.25, PAD + 3.0, &[(0x4E, 1.0)]);

    row(4.25, 0.0, &with(if iso { &[(0x2A, 1.25), (0x56, 1.0)] } else { &[(0x2A, 2.25)] }, run(0x2C, 0x35), &[(0x36, 2.75)]));
    row(4.25, NAV + 1.0, &[ext(0x48)]);
    row(4.25, PAD, &run(0x4F, 0x51));

    row(5.25, 0.0, &[(0x1D, 1.25), (EXT | 0x5B, 1.25), (0x38, 1.25), (0x39, 6.25), (EXT | 0x38, 1.25), (EXT | 0x5C, 1.25), (OWN + 6, 1.25), (EXT | 0x1D, 1.25)]);
    row(5.25, NAV, &[ext(0x4B), ext(0x50), ext(0x4D)]);
    row(5.25, PAD, &[(0x52, 2.0), (0x53, 1.0)]);
    row(4.25, PAD + 3.0, &[(EXT | 0x1C, 1.0)]);

    for k in &mut out {
        let tall = matches!(k.id, 0x4E) || k.id == EXT | 0x1C || (iso && k.id == 0x1C);
        if tall {
            k.h = 2.0;
        }
        if iso && k.id == 0x1C {
            // Entrée en deux morceaux : on dessine celui qui ne passe pas sur la touche d'à côté
            (k.x, k.w) = (13.75, 1.25);
        }
    }
    out
}

#[link(name = "user32")]
extern "system" {
    fn GetKeyboardLayout(thread: u32) -> isize;
    fn MapVirtualKeyExW(code: u32, kind: u32, layout: isize) -> u32;
}

/// Ce que tape la touche avec le clavier choisi dans Windows : « A », « 1 », « ; ».
fn typed(id: u16) -> Option<char> {
    let (vk, c) = unsafe {
        let layout = GetKeyboardLayout(0);
        let vk = MapVirtualKeyExW(id as u32, 3, layout);
        (vk, MapVirtualKeyExW(vk, 2, layout) & 0xFFFF)
    };
    if (0x30..=0x39).contains(&vk) {
        return char::from_u32(vk);
    }
    char::from_u32(c).filter(|c| !c.is_control()).map(|c| c.to_uppercase().next().unwrap_or(c))
}

const MAIN: [std::ops::RangeInclusive<u16>; 4] = [0x02..=0x0D, 0x10..=0x1B, 0x1E..=0x29, 0x2B..=0x35];

/// Touche du bloc principal qui écrit un caractère.
fn writes(id: u16) -> bool {
    id == 0x56 || MAIN.iter().any(|r| r.contains(&id))
}

pub fn label(id: u16) -> String {
    if writes(id) {
        return typed(id).map(String::from).unwrap_or_default();
    }
    let text = match id {
        0x01 => pick("Éch", "Esc"),
        0x3B..=0x44 => return format!("F{}", id - 0x3A),
        0x57 | 0x58 => return format!("F{}", id - 0x4C),
        0x0E => "←",
        0x0F => "Tab",
        0x1C => pick("Entrée", "Enter"),
        0x3A => pick("Verr. maj", "Caps"),
        0x2A | 0x36 => pick("Maj", "Shift"),
        0x1D => "Ctrl",
        0x38 => "Alt",
        0x45 => "Num",
        0x37 => "*",
        0x4A => "-",
        0x4E => "+",
        0x47..=0x49 => return (id - 0x40).to_string(),
        0x4B..=0x4D => return (id - 0x47).to_string(),
        0x4F..=0x51 => return (id - 0x4E).to_string(),
        0x52 => "0",
        0x53 => ".",
        _ if id == OWN + 6 => "Fn",
        _ if id < EXT || id >= OWN => "",
        _ => match id - EXT {
            0x1C => "↵",
            0x1D => "Ctrl",
            0x35 => "/",
            0x37 => pick("Impr", "PrtSc"),
            0x38 => "Alt",
            0x47 => pick("Déb", "Home"),
            0x48 => "↑",
            0x49 => "Pg↑",
            0x4B => "←",
            0x4D => "→",
            0x4F => pick("Fin", "End"),
            0x50 => "↓",
            0x51 => "Pg↓",
            0x52 => pick("Ins", "Ins"),
            0x53 => pick("Suppr", "Del"),
            0x5B | 0x5C => "Win",
            _ => "",
        },
    };
    text.into()
}

/// Nom pour les lecteurs d'écran, jamais vide.
pub fn spoken(id: u16) -> String {
    let l = label(id);
    match (id, l.is_empty()) {
        (0x39, _) => pick("Espace", "Space").into(),
        (_, true) => crate::t!("Touche {}", "Key {}", id),
        _ => l,
    }
}

/// A à Z, ou une lettre d'un autre alphabet. « ù » et « ñ » vont avec les symboles.
fn is_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || (c.is_alphabetic() && c > '\u{24F}')
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Group {
    Letters,
    Digits,
    Symbols,
    Function,
    Control,
    Arrows,
    Pad,
    Moves,
    All,
}

pub const GROUPS: [Group; 9] = [Group::Letters, Group::Digits, Group::Symbols, Group::Function, Group::Control, Group::Arrows, Group::Pad, Group::Moves, Group::All];
const MOVES: [u16; 4] = [0x11, 0x1E, 0x1F, 0x20];

impl Group {
    pub fn name(self) -> String {
        match self {
            Self::Letters => pick("Lettres", "Letters").into(),
            Self::Digits => pick("Chiffres", "Digits").into(),
            Self::Symbols => pick("Symboles", "Symbols").into(),
            Self::Function => "F1–F12".into(),
            Self::Control => pick("Maj, Ctrl, Entrée…", "Shift, Ctrl, Enter…").into(),
            Self::Arrows => pick("Flèches", "Arrows").into(),
            Self::Pad => pick("Pavé numérique", "Number pad").into(),
            // ZQSD ou WASD, selon le clavier
            Self::Moves => MOVES.map(label).concat(),
            Self::All => pick("Tout", "All").into(),
        }
    }

    fn has(self, id: u16) -> bool {
        match self {
            Self::Letters => writes(id) && typed(id).is_some_and(is_letter) && !Self::Digits.has(id),
            Self::Digits => (0x02..=0x0B).contains(&id),
            Self::Symbols => writes(id) && !Self::Letters.has(id) && !Self::Digits.has(id),
            Self::Function => (0x3B..=0x44).contains(&id) || matches!(id, 0x57 | 0x58),
            Self::Control => matches!(id, 0x01 | 0x0E | 0x0F | 0x1C | 0x1D | 0x2A | 0x36 | 0x38 | 0x39 | 0x3A) || matches!(id ^ EXT, 0x1D | 0x38 | 0x5B | 0x5C),
            Self::Arrows => matches!(id ^ EXT, 0x48 | 0x4B | 0x4D | 0x50),
            Self::Pad => matches!(id, 0x37 | 0x45 | 0x47..=0x53) || matches!(id ^ EXT, 0x1C | 0x35),
            Self::Moves => MOVES.contains(&id),
            Self::All => true,
        }
    }

    pub fn keys(self, board: &[Key]) -> Vec<u16> {
        board.iter().map(|k| k.id).filter(|id| self.has(*id)).collect()
    }
}

pub const PRESETS: usize = 3;

pub fn preset_name(i: usize) -> &'static str {
    [pick("Code", "Code"), pick("Nuit", "Night"), pick("Jeu", "Game")][i.min(PRESETS - 1)]
}

/// Modèles : Code, Nuit, Jeu.
pub fn preset(i: usize, board: &[Key]) -> KeysConfig {
    use Group::*;
    const WHITE: Rgb = Rgb::new(255, 255, 255);
    const ORANGE: Rgb = Rgb::new(255, 120, 0);
    const RED: Rgb = Rgb::new(255, 30, 0);
    const BLUE: Rgb = Rgb::new(60, 150, 255);
    let mut c = KeysConfig { on: true, ..Default::default() };
    let groups: &[(Group, Rgb)] = match i {
        0 => &[(Letters, WHITE), (Digits, BLUE), (Symbols, BLUE), (Pad, BLUE), (Function, ORANGE), (Arrows, Rgb::new(60, 230, 120)), (Control, Rgb::new(150, 90, 255))],
        1 => &[(Letters, ORANGE), (Digits, ORANGE), (Symbols, ORANGE), (Function, RED), (Arrows, RED), (Control, RED)],
        _ => &[(Moves, RED), (Function, BLUE)],
    };
    for (g, color) in groups {
        c.paint(g.keys(board), Some(*color));
    }
    match i {
        0 => {}
        1 => (c.level, c.alone, c.locks) = (0.4, true, false),
        _ => {
            c.level = 1.0;
            // 1 à 5, E, R, F, Tab, Maj, Ctrl et Espace servent dans presque tous les jeux
            c.paint([0x02, 0x03, 0x04, 0x05, 0x06], Some(ORANGE));
            c.paint([0x12, 0x13, 0x21, 0x0F, 0x2A, 0x1D, 0x39], Some(WHITE));
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn boards_match_the_leds() {
        for n in [108, 109] {
            let b = board(n);
            assert_eq!(b.len(), n);
            assert_eq!(b.iter().map(|k| k.id).collect::<BTreeSet<_>>().len(), n, "chaque touche a son code");
            for (i, a) in b.iter().enumerate() {
                assert!(a.x >= 0.0 && a.x + a.w <= BOARD.0 && a.y + a.h <= BOARD.1, "{a:?}");
                let clash = b[i + 1..].iter().find(|o| a.x < o.x + o.w && o.x < a.x + a.w && a.y < o.y + o.h && o.y < a.y + a.h);
                assert!(clash.is_none(), "{a:?} sur {clash:?}");
            }
            let at = |id| b.iter().position(|k| k.id == id).unwrap();
            // vérifié à l'œil sur le clavier : F1 à F12, puis la première lettre de chaque rangée
            assert_eq!((at(0x3B), at(0x58), at(0x10), at(0x1E)), (1, 12, 42, 62));
            assert_eq!(at(0x2C), if n == 109 { 80 } else { 79 });
        }
        assert!(board(0).is_empty() && board(87).is_empty());
    }

    #[test]
    fn groups_cover_the_board_once() {
        let b = board(109);
        assert_eq!(Group::Letters.keys(&b).len(), 26, "26 lettres, quelle que soit la langue du clavier latin");
        assert_eq!((Group::Function.keys(&b).len(), Group::Arrows.keys(&b).len(), Group::Pad.keys(&b).len()), (12, 4, 17));
        let parts = [Group::Letters, Group::Digits, Group::Symbols, Group::Function, Group::Control, Group::Arrows, Group::Pad];
        let all: Vec<u16> = parts.iter().flat_map(|g| g.keys(&b)).collect();
        assert_eq!(all.len(), all.iter().collect::<BTreeSet<_>>().len(), "aucune touche dans deux groupes");
        assert_eq!(Group::All.keys(&b).len(), 109);
        assert!(b.iter().all(|k| !spoken(k.id).is_empty()));
        assert!(b.iter().filter(|k| writes(k.id)).all(|k| label(k.id).chars().count() == 1));
    }

    #[test]
    fn painting_and_comparing() {
        let b = board(109);
        let (mut a, off) = (KeysConfig::default(), KeysConfig::default());
        a.level = 0.1;
        assert!(a.same(&off), "désactivées, elles ne changent rien");
        a.paint([0x10, 0x11], Some(Rgb::new(1, 2, 3)));
        assert!(a.on && !a.same(&off) && a.colors.len() == 2);
        a.paint([0x10], None);
        assert_eq!(a.colors.keys().collect::<Vec<_>>(), [&0x11]);
        assert_eq!((a.main_colors(), off.main_colors()), (Some((Rgb::new(1, 2, 3), Rgb::new(1, 2, 3))), None));
        assert_eq!(preset(0, &b).main_colors().map(|c| c.0), Some(Rgb::new(60, 150, 255)), "chiffres, symboles et pavé");
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<KeysConfig>(&text).unwrap(), a);
        for i in 0..PRESETS {
            let p = preset(i, &b);
            assert!(p.on && p.colors.len() > 15 && p.colors.keys().all(|id| b.iter().any(|k| k.id == *id)));
        }
        assert!(preset(1, &b).only_keyboard() && !preset(0, &b).only_keyboard());
    }
}
