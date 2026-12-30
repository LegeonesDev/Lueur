//! Langue de l'interface : français ou anglais.
//!
//! Les textes de `app.slint` sont traduits dans `lang/en/LC_MESSAGES/lueur.po`, ceux du
//! code avec `t!("français", "english")`. Les messages gardés en mémoire (appareils,
//! assistant, journal) restent en français et passent par `show` au moment de les afficher.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Lang {
    /// Celle de Windows.
    #[default]
    Auto,
    French,
    English,
}

static ENGLISH: AtomicBool = AtomicBool::new(false);

#[link(name = "kernel32")]
extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

pub fn set(lang: Lang) {
    ENGLISH.store(english(lang, unsafe { GetUserDefaultUILanguage() }), Relaxed);
}

fn english(lang: Lang, windows: u16) -> bool {
    match lang {
        Lang::French => false,
        Lang::English => true,
        // les dix bits du bas donnent la langue, sans le pays
        Lang::Auto => windows & 0x3FF != 0x0C,
    }
}

pub fn en() -> bool {
    ENGLISH.load(Relaxed)
}

pub fn pick<T>(french: T, english: T) -> T {
    if en() { english } else { french }
}

/// `format!` dans la langue choisie.
#[macro_export]
macro_rules! t {
    ($fr:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::lang::en() { format!($en $(, $arg)*) } else { format!($fr $(, $arg)*) }
    };
}

/// « 50 % » ou « 50% ».
pub fn percent(v: impl std::fmt::Display) -> String {
    t!("{v} %", "{v}%")
}

/// Une décimale, avec la virgule en français.
pub fn decimal(v: f32) -> String {
    let s = format!("{v:.1}");
    if en() { s } else { s.replace('.', ",") }
}

/// Morceaux de messages, à traduire au moment de les afficher. Le plus long gagne.
const PIECES: &[(&str, &str)] = &[
    // appareils
    ("non branchée", "not connected"),
    ("non branché", "not connected"),
    ("désactivé", "turned off"),
    ("Recherche…", "Searching…"),
    ("pas de réponse du Lighting Node", "no answer from the Lighting Node"),
    ("Lighting Node muet", "the Lighting Node does not answer"),
    ("pas de réponse", "no answer"),
    ("réponse corrompue", "corrupted answer"),
    ("température illisible", "unreadable temperature"),
    (" LED + refroidissement", " LEDs + cooling"),
    ("nombre de LED inattendu", "unexpected number of LEDs"),
    (" touches, firmware ", " keys, firmware "),
    ("clavier : ", "keyboard: "),
    ("souris : erreur", "mouse: error"),
    ("autre appareil sur ce récepteur", "another device on this receiver"),
    ("souris sans fonction RGB", "mouse without RGB"),
    ("souris sans contrôle par LED", "mouse without per-LED control"),
    ("souris en veille ou hors de portée", "mouse asleep or out of range"),
    ("aucune LED annoncée", "no LED reported"),
    ("DPI illisible", "unreadable DPI"),
    ("nom illisible", "unreadable name"),
    ("câble, ", "cable, "),
    ("sans fil, ", "wireless, "),
    ("câble : ", "cable: "),
    ("sans fil : ", "wireless: "),
    ("format Mystic Light inattendu", "unexpected Mystic Light format"),
    (" octets), écriture refusée", " bytes), nothing written"),
    ("pilote NVIDIA absent", "NVIDIA driver missing"),
    ("initialisation refusée", "initialisation refused"),
    ("aucun GPU NVIDIA", "no NVIDIA GPU"),
    ("identifiant illisible", "unreadable identifier"),
    ("erreur I2C", "I2C error"),
    ("carte non reconnue", "unknown card"),
    ("), écriture refusée", "), nothing written"),
    ("1 zone de couleur, arc-en-ciel intégré", "1 colour zone, built-in rainbow"),
    ("6 LED + 5 zones", "6 LEDs + 5 zones"),
    ("OpenRGB est ouvert sans son serveur : démarre-le dans son onglet « SDK Server », ou ferme OpenRGB", "OpenRGB is running without its server: start it in its “SDK Server” tab, or close OpenRGB"),
    ("OpenRGB démarre…", "OpenRGB is starting…"),
    ("OpenRGB n'est pas installé", "OpenRGB is not installed"),
    ("réponse incomplète d'OpenRGB", "incomplete answer from OpenRGB"),
    ("réponse démesurée d'OpenRGB", "oversized answer from OpenRGB"),
    ("zone démesurée", "oversized zone"),
    ("plan de zone incohérent", "inconsistent zone map"),
    ("zones et couleurs ne correspondent pas", "zones and colours do not match"),
    ("OpenRGB ne voit rien de plus que Lueur", "OpenRGB sees nothing more than Lueur"),
    ("aucun de ces appareils n'a de pilotage direct", "none of these devices can be controlled directly"),
    ("OpenRGB s'est fermé", "OpenRGB was closed"),
    ("OpenRGB ne répond pas", "OpenRGB does not answer"),
    ("ce n'est pas OpenRGB", "this is not OpenRGB"),
    ("OpenRGB cherche les appareils…", "OpenRGB is looking for devices…"),
    (" sans pilotage direct", " without direct control"),
    (" barrettes, ", " sticks, "),
    (" LED (", " LEDs ("),
    ("réponse illisible de l'assistant RAM", "unreadable answer from the RAM helper"),
    ("assistant RAM arrêté", "RAM helper stopped"),
    ("image de mauvaise taille", "image of the wrong size"),
    ("Éclairage dynamique de Windows (à l'essai)", "Windows Dynamic Lighting (experimental)"),
    ("rapport d'éclairage absent", "lighting report missing"),
    ("rapport de couleurs inattendu", "unexpected colour report"),
    ("réponse incomplète", "incomplete answer"),
    (" LED · ", " LEDs · "),
    ("Autres appareils, avec OpenRGB", "Other devices, through OpenRGB"),
    ("Ventilateurs Corsair QL", "Corsair QL fans"),
    // assistant et cartes mères
    ("assistant non installé", "helper not installed"),
    ("l'assistant ne répond pas", "the helper does not answer"),
    ("assistant arrêté", "helper stopped"),
    ("la tâche « ", "the task “"),
    (" » ne démarre pas", "” does not start"),
    ("canal fermé", "channel closed"),
    (" indisponible", " unavailable"),
    ("canal ", "channel "),
    ("délai dépassé", "timed out"),
    ("la puce ne répond pas comme prévu", "the chip does not answer as expected"),
    ("puce de surveillance inconnue", "unknown monitoring chip"),
    ("bus occupé par un autre logiciel", "bus used by another program"),
    ("bus SMBus occupé par un autre logiciel", "SMBus used by another program"),
    ("bus PCI occupé par un autre logiciel", "PCI bus used by another program"),
    ("adresse de base inattendue", "unexpected base address"),
    ("accès à la puce verrouillé par le BIOS", "chip access locked by the BIOS"),
    (" refuse le pilotage", " refuses to be controlled"),
    (" n'est pas revenu au BIOS", " did not go back to the BIOS"),
    ("carte mère non prise en charge", "motherboard not supported"),
    ("aucune barrette RGB trouvée", "no RGB stick found"),
    ("rien ne répond", "nothing answers"),
    ("présent, mais pas ENE", "present, but not ENE"),
    ("la barrette ", "stick "),
    (" ne répond plus", " no longer answers"),
    ("PawnIO n'est pas installé", "PawnIO is not installed"),
    ("PawnIO refuse l'accès", "PawnIO refuses access"),
    ("module PawnIO refusé", "PawnIO module refused"),
    ("erreur PawnIO", "PawnIO error"),
    // noms des éléments
    ("Capot carte mère", "Motherboard cover"),
    ("Carte mère", "Motherboard"),
    ("Carte graphique", "Graphics card"),
    ("Prise J", "J"),
    ("Pompe", "Pump"),
    ("Clavier", "Keyboard"),
    ("Souris", "Mouse"),
    ("Ventilo ", "Fan "),
    ("Manette", "Controller"),
    ("Périphérique", "Peripheral"),
    ("Ambiance", "Ambient light"),
    ("Boîtier", "Case"),
    ("Casque", "Headset"),
    ("Éclairage", "Lighting"),
    ("Barrette ", "Stick "),
    // calibrage
    ("Calibrage arrêté, rien n'a changé.", "Calibration stopped, nothing changed."),
    ("Calibrage terminé.", "Calibration done."),
    ("Calibrage interrompu : ", "Calibration interrupted: "),
    ("un jeu est ouvert", "a game is running"),
    ("le PC chauffe, réessaie quand il sera au repos", "the PC is warm, try again when it is idle"),
    ("il manque la température du liquide ou de la carte graphique", "the coolant or graphics card temperature is missing"),
    ("prises de la carte mère indisponibles", "motherboard headers unavailable"),
    // mises à jour
    ("Vérification impossible : ", "Could not check: "),
    ("Mise à jour impossible : ", "Could not update: "),
    ("La mise à jour n'a pas pu s'installer. Ta version actuelle est intacte.", "The update could not be installed. Your current version is untouched."),
    ("le site ne répond pas", "the site does not answer"),
    ("réponse illisible du site", "unreadable answer from the site"),
    ("réponse inattendue du site", "unexpected answer from the site"),
    ("téléchargement interrompu", "download interrupted"),
    ("fichier refusé, sa signature n'est pas la bonne", "file refused, its signature is wrong"),
    // sauvegardes
    ("ce n'est pas une sauvegarde de Lueur", "this is not a Lueur backup"),
    ("sauvegarde abîmée", "damaged backup"),
    ("fichier illisible", "unreadable file"),
    (" : ", ": "),
];

/// Un message gardé en français, dans la langue choisie.
pub fn show(text: &str) -> String {
    if en() { translate(text) } else { text.into() }
}

fn translate(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text.strip_suffix(" LED").unwrap_or(text));
    while let Some(c) = rest.chars().next() {
        match PIECES.iter().filter(|p| rest.starts_with(p.0)).max_by_key(|p| p.0.len()) {
            Some((fr, en)) => {
                out += en;
                rest = &rest[fr.len()..];
            }
            None => {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if text.ends_with(" LED") {
        out += " LEDs";
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_windows() {
        assert!(!english(Lang::Auto, 0x040C) && !english(Lang::Auto, 0x0C0C), "France, Canada");
        assert!(english(Lang::Auto, 0x0409) && english(Lang::Auto, 0x0407), "les autres langues ont l'anglais");
        assert!(english(Lang::English, 0x040C) && !english(Lang::French, 0x0409));
    }

    #[test]
    fn messages_are_translated_piece_by_piece() {
        assert_eq!(translate("clavier : pas de réponse"), "keyboard: no answer");
        assert_eq!(translate("104 touches, firmware 1.2"), "104 keys, firmware 1.2");
        assert_eq!(translate("Prise JRAINBOW 1"), "JRAINBOW 1");
        assert_eq!(translate("4 barrettes, 20 LED (DIMM)"), "4 sticks, 20 LEDs (DIMM)");
        assert_eq!(translate("sans fil, 8 LED"), "wireless, 8 LEDs");
        assert_eq!(translate("Calibrage interrompu : un jeu est ouvert."), "Calibration interrupted: a game is running.");
        assert_eq!(translate("la tâche « Lueur RAM » ne démarre pas : délai dépassé"), "the task “Lueur RAM” does not start: timed out");
        assert_eq!(translate("Corsair H115i RGB Platinum"), "Corsair H115i RGB Platinum");
    }

    /// Une phrase modifiée dans le code sans l'être ici resterait en français.
    #[test]
    fn pieces_still_exist() {
        fn read(dir: &std::path::Path, all: &mut String) {
            for f in std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path()) {
                if f.is_dir() {
                    read(&f, all);
                } else if f.file_name().is_some_and(|n| n != "lang.rs") {
                    *all += &std::fs::read_to_string(f).unwrap();
                }
            }
        }
        let mut all = String::new();
        read(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut all);
        // ceux qui se composent de deux textes du code
        let joined = ["câble", "sans fil", "clavier", " LED · "];
        for (fr, _) in PIECES.iter().filter(|p| !joined.iter().any(|j| p.0.starts_with(j))) {
            assert!(all.contains(fr), "« {fr} » n'est plus dans le code");
        }
    }

    /// Chaque texte de l'interface a sa traduction, et aucune ne traîne.
    #[test]
    fn the_interface_is_fully_translated() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |f: &str| std::fs::read_to_string(root.join(f)).unwrap();
        let quoted = |text: &str, start: &str| -> std::collections::BTreeSet<String> {
            text.split(start).skip(1).filter_map(|t| t.split('"').next()).filter(|t| !t.is_empty()).map(String::from).collect()
        };
        let used = quoted(&(read("ui/app.slint") + &read("ui/widgets.slint")), "@tr(\"");
        let known = quoted(&read("lang/en/LC_MESSAGES/lueur.po"), "msgid \"");
        assert_eq!(used.difference(&known).collect::<Vec<_>>(), Vec::<&String>::new(), "à traduire");
        assert_eq!(known.difference(&used).collect::<Vec<_>>(), Vec::<&String>::new(), "à retirer");
    }
}
