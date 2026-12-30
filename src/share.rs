//! Signalement facultatif des modèles que Lueur ne pilote pas encore, pour savoir
//! quels pilotes écrire. Rien ne part sans l'accord de l'utilisateur, et seul le
//! modèle part : ni nom, ni numéro de série, ni adresse de l'appareil (openrgb::Model).

use crate::devices::openrgb::{self, Model};
use crate::engine::Engine;
use crate::{journal, t, update};
use anyhow::{ensure, Result};
use std::io::Write;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Les lampes réseau et appareils virtuels portent souvent un nom choisi par
/// l'utilisateur : ils ne partent jamais.
fn shareable(seen: Vec<Model>) -> Vec<Model> {
    seen.into_iter().filter(|m| m.bus.is_some()).collect()
}

/// Exactement ce qui part, en clair.
pub fn preview() -> String {
    let line = |m: Model| {
        let zones: Vec<String> = m.zones.iter().map(|(n, c)| format!("{n} ({c})")).collect();
        let head: Vec<String> = [m.name, m.vendor, m.kind.into(), m.bus.unwrap_or_default()].into_iter().filter(|t| !t.is_empty()).collect();
        t!("{}\nZones et LED : {}\nModes : {}", "{}\nZones and LEDs: {}\nModes: {}", head.join(" · "), zones.join(", "), m.modes.join(", "))
    };
    shareable(openrgb::seen()).into_iter().map(line).collect::<Vec<_>>().join("\n\n")
}

fn send(models: &[Model]) -> Result<()> {
    let body = serde_json::json!({ "lueur": update::VERSION, "appareils": models }).to_string();
    let mut job = update::curl(&format!("{}/api/appareils", update::site()), Duration::from_secs(30), 1024)
        .args(["--header", "Content-Type: application/json", "--data-binary", "@-"])
        .stdin(Stdio::piped())
        .spawn()?;
    if let Some(mut input) = job.stdin.take() {
        input.write_all(body.as_bytes())?;
    }
    ensure!(job.wait()?.success(), "le site ne répond pas");
    Ok(())
}

/// Chaque modèle ne part qu'une fois par PC ; `changed` enregistre lesquels.
pub fn run(engine: &Engine, changed: impl Fn()) {
    let mut retry = Instant::now();
    while !engine.quitting() {
        std::thread::sleep(Duration::from_secs(5));
        let cfg = engine.config();
        if !cfg.openrgb || !cfg.share || Instant::now() < retry {
            continue;
        }
        let new: Vec<Model> = shareable(openrgb::seen()).into_iter().filter(|m| !cfg.shared.contains(&m.key())).take(20).collect();
        if new.is_empty() {
            continue;
        }
        match send(&new) {
            Ok(()) => {
                engine.update(|c| c.shared.extend(new.iter().map(Model::key)));
                changed();
            }
            Err(e) => {
                journal::log(&format!("signalement des appareils : {e:#}"));
                retry = Instant::now() + Duration::from_secs(3600);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::openrgb::tests::model;

    #[test]
    fn only_real_models_are_shared() {
        let list = shareable(vec![model("Lampe de Zoé", "lampe", None), model("Razer", "souris", Some("1532:0001"))]);
        assert!(list.len() == 1 && list[0].name == "Razer");
        let sent = serde_json::to_value(&list).unwrap();
        let mut keys: Vec<_> = sent[0].as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["bus", "direct", "kind", "modes", "name", "vendor", "zones"]);
    }
}
