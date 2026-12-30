//! Commandes données de l'extérieur (Stream Deck, script) :
//!   lueur --profil "Gaming"
//!   lueur --lumieres on|off|inverser
//! ou `--profile` et `--lights on|off|toggle`.
//! Lueur déjà ouvert les exécute ; sinon il démarre avec, dans la zone de notification.

use crate::config::Config;
use crate::system::Signal;
use crate::t;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const SIGNAL: &str = "Local\\Lueur.Commande";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Command {
    Profile(String),
    /// `None` = inverser.
    Lights(Option<bool>),
}

fn file() -> PathBuf {
    Config::folder().join("commande.json")
}

/// `None` : ce n'est pas une commande. `Err` : elle est mal écrite.
pub fn parse(args: &[String], c: &Config) -> Option<Result<Command, String>> {
    let value = args.get(1).map(|v| v.trim());
    Some(match args.first()?.as_str() {
        "--profil" | "--profile" => {
            let found = value.and_then(|v| c.profiles.iter().find(|p| p.name.to_lowercase() == v.to_lowercase()));
            let names: Vec<&str> = c.profiles.iter().map(|p| p.name.as_str()).collect();
            found.map(|p| Command::Profile(p.name.clone())).ok_or(t!("Profil inconnu. Profils : {}", "Unknown profile. Profiles: {}", names.join(", ")))
        }
        "--lumieres" | "--lights" => match value {
            Some("on") => Ok(Command::Lights(Some(true))),
            Some("off") => Ok(Command::Lights(Some(false))),
            Some("inverser" | "toggle") => Ok(Command::Lights(None)),
            _ => Err(t!("Écris : lueur --lumieres on, off ou inverser", "Write: lueur --lights on, off or toggle")),
        },
        _ => return None,
    })
}

impl Command {
    pub fn apply(&self, c: &mut Config) {
        match self {
            Self::Profile(name) => {
                if let Some(i) = c.profiles.iter().position(|p| p.name == *name) {
                    c.apply(i);
                }
            }
            Self::Lights(on) => c.lights_on = on.unwrap_or(!c.lights_on),
        }
    }

    /// Transmet la commande au Lueur déjà ouvert.
    pub fn send(&self) -> anyhow::Result<()> {
        let tmp = file().with_extension(format!("{}.tmp", std::process::id()));
        std::fs::write(&tmp, serde_json::to_string(self)?)?;
        std::fs::rename(tmp, file())?;
        Signal::new(SIGNAL).raise();
        Ok(())
    }
}

/// Attend les commandes, sans fin.
pub fn listen(run: impl Fn(Command)) {
    let signal = Signal::new(SIGNAL);
    while signal.wait() {
        let text = std::fs::read_to_string(file()).unwrap_or_default();
        let _ = std::fs::remove_file(file());
        if let Ok(c) = serde_json::from_str(&text) {
            run(c);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_checked() {
        let mut c = Config::default();
        let run = |list: &[&str], c: &Config| parse(&list.iter().map(|s| s.to_string()).collect::<Vec<_>>(), c);
        assert_eq!(run(&["--profil", "full BLACK"], &c), Some(Ok(Command::Profile("Full black".into()))));
        assert!(matches!(run(&["--profil", "Rien"], &c), Some(Err(e)) if e.contains("Gaming, Full black")));
        assert!(matches!((run(&["--profil"], &c), run(&["--lumieres"], &c)), (Some(Err(_)), Some(Err(_)))));
        assert!(run(&["--reduit"], &c).is_none() && run(&[], &c).is_none());
        Command::Profile("Full black".into()).apply(&mut c);
        assert!(!c.lights_on && c.last == "Full black");
        for (order, want) in [(None, true), (None, false), (Some(true), true), (Some(true), true), (Some(false), false)] {
            Command::Lights(order).apply(&mut c);
            assert_eq!(c.lights_on, want);
        }
    }
}
