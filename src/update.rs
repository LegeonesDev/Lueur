//! Mises à jour : cherche une nouvelle version sur le site, la télécharge, vérifie
//! sa signature puis lance l'installeur, qui remplace Lueur et le relance.
//! Rien n'est envoyé au site, à part la demande du fichier.

use crate::devices::sys::HIDE_CONSOLE;
use crate::engine::Engine;
use crate::ui::App;
use crate::{journal, lang, signed, t, tray};
use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const SITE: &str = "https://lueur.legeones.fr";
const DAY: Duration = Duration::from_secs(24 * 3600);
const MAX_SIZE: u64 = 100 << 20;

/// Arguments donnés par l'installeur quand il relance Lueur.
pub const DONE: &str = "--mis-a-jour";
pub const FAILED: &str = "--maj-echouee";

/// Contenu de `version.json`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
struct Release {
    version: String,
    size: u64,
    signature: String,
    #[serde(default)]
    notes: Vec<String>,
    #[serde(default)]
    notes_en: Vec<String>,
}

impl Release {
    fn notes(&self) -> &[String] {
        if lang::en() && !self.notes_en.is_empty() { &self.notes_en } else { &self.notes }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Step {
    Unknown,
    Checking,
    UpToDate,
    /// Pourcentage téléchargé.
    Downloading(u64),
    Installing,
    Installed,
    Failed(String),
}

struct State {
    step: Step,
    found: Option<Release>,
}

static STATE: Mutex<State> = Mutex::new(State { step: Step::Unknown, found: None });

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Trois nombres, rien d'autre : la version sert à former une adresse et un nom de fichier.
fn parse(version: &str) -> Option<[u32; 3]> {
    let v = version.split('.').map(|n| n.parse().ok().filter(|v: &u32| v.to_string() == n)).collect::<Option<Vec<u32>>>()?;
    v.try_into().ok()
}

fn is_newer(version: &str, than: &str) -> bool {
    matches!((parse(version), parse(than)), (Some(a), Some(b)) if a > b)
}

fn file_name(version: &str) -> String {
    format!("Lueur-Setup-{version}.exe")
}

/// `LUEUR_SITE` sert aux essais ; la signature reste vérifiée.
pub fn site() -> String {
    std::env::var("LUEUR_SITE").unwrap_or_else(|_| SITE.into())
}

fn folder() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("Lueur").join("maj")
}

/// curl est fourni avec Windows : proxy et certificats du système, sans bibliothèque en plus.
pub fn curl(url: &str, limit: Duration, max: u64) -> Command {
    let mut c = Command::new(r"C:\Windows\System32\curl.exe");
    c.args(["-q", "--silent", "--show-error", "--fail", "--connect-timeout", "15"]);
    c.args(["--proto", if url.starts_with("http://127.0.0.1") { "=http" } else { "=https" }]);
    c.args(["--max-time", &limit.as_secs().to_string(), "--max-filesize", &max.to_string()]);
    c.arg(url).creation_flags(HIDE_CONSOLE).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}

fn look() -> Result<Option<Release>> {
    let out = curl(&format!("{}/version.json", site()), Duration::from_secs(30), 64 << 10).output()?;
    ensure!(out.status.success(), "le site ne répond pas");
    let r: Release = serde_json::from_slice(&out.stdout).context("réponse illisible du site")?;
    ensure!(parse(&r.version).is_some() && r.size <= MAX_SIZE, "réponse inattendue du site");
    Ok(is_newer(&r.version, VERSION).then_some(r))
}

fn check(quiet: bool) {
    {
        let mut s = state();
        if matches!(s.step, Step::Checking | Step::Downloading(_) | Step::Installing) {
            return;
        }
        if !quiet {
            s.step = Step::Checking;
        }
    }
    let result = look();
    let mut s = state();
    match result {
        Ok(found) => {
            if found.is_some() && s.found != found {
                journal::log(&format!("version {} disponible", found.as_ref().map_or("", |r| &r.version)));
            }
            s.found = found;
            // la vérification du jour n'efface pas le résultat d'une installation
            if !quiet || !matches!(s.step, Step::Installed | Step::Failed(_)) {
                s.step = Step::UpToDate;
            }
        }
        // sans réseau, la vérification du jour se tait et réessaie plus tard
        Err(e) if !quiet => s.step = Step::Failed(format!("Vérification impossible : {e}.")),
        Err(_) => {}
    }
}

fn download(r: &Release) -> Result<PathBuf> {
    let dir = folder();
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(file_name(&r.version));
    let _ = std::fs::remove_file(&path);
    let url = format!("{}/telecharger/{}", site(), file_name(&r.version));
    let mut job = curl(&url, Duration::from_secs(900), r.size).arg("--output").arg(&path).spawn()?;
    let status = loop {
        if let Some(status) = job.try_wait()? {
            break status;
        }
        let have = std::fs::metadata(&path).map_or(0, |m| m.len());
        state().step = Step::Downloading((have * 100 / r.size.max(1)).min(99));
        std::thread::sleep(Duration::from_millis(200));
    };
    ensure!(status.success(), "téléchargement interrompu");
    let data = std::fs::read(&path)?;
    if data.len() as u64 != r.size || !signed::valid(&r.version, &data, &r.signature) {
        let _ = std::fs::remove_file(&path);
        bail!("fichier refusé, sa signature n'est pas la bonne");
    }
    Ok(path)
}

fn install() {
    let release = {
        let mut s = state();
        if matches!(s.step, Step::Downloading(_) | Step::Installing) {
            return;
        }
        let Some(r) = s.found.clone() else { return };
        s.step = Step::Downloading(0);
        r
    };
    let run = || -> Result<()> {
        let setup = download(&release)?;
        state().step = Step::Installing;
        let log = format!("/LOG={}", folder().join("installation.txt").display());
        Command::new(setup).args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/MAJ=1", &log]).spawn()?;
        Ok(())
    };
    match run() {
        Ok(()) => {
            journal::log(&format!("installation de la version {}", release.version));
            tray::quit();
        }
        Err(e) => {
            journal::log(&format!("mise à jour : {e:#}"));
            state().step = Step::Failed(format!("Mise à jour impossible : {e}."));
        }
    }
}

pub fn check_now() {
    std::thread::spawn(|| check(false));
}

pub fn install_now() {
    std::thread::spawn(install);
}

/// Retient ce que dit l'installeur, puis cherche une fois par jour si l'utilisateur le veut.
pub fn run(engine: &Engine, arg: &str) {
    match arg {
        DONE => state().step = Step::Installed,
        FAILED => state().step = Step::Failed("La mise à jour n'a pas pu s'installer. Ta version actuelle est intacte.".into()),
        _ => {}
    }
    let started = Instant::now();
    let mut next = Duration::from_secs(20);
    while !engine.quitting() {
        std::thread::sleep(Duration::from_secs(5));
        if started.elapsed() < next || !engine.config().updates {
            continue;
        }
        // l'installeur précédent est libéré depuis longtemps
        if state().step != Step::Installing && !matches!(state().step, Step::Downloading(_)) {
            for f in std::fs::read_dir(folder()).into_iter().flatten().flatten() {
                if f.path().extension().is_some_and(|e| e == "exe") {
                    let _ = std::fs::remove_file(f.path());
                }
            }
        }
        check(true);
        let known = state().step != Step::Unknown;
        next = started.elapsed() + if known { DAY } else { Duration::from_secs(900) };
    }
}

pub fn push(app: &App) {
    let s = state();
    let found = s.found.as_ref();
    let text = match &s.step {
        Step::Checking => t!("Recherche en cours…", "Checking…"),
        Step::Downloading(n) => t!("Téléchargement : {n} %", "Downloading: {n}%"),
        Step::Installing => t!("Installation, Lueur va redémarrer…", "Installing, Lueur will restart…"),
        Step::Failed(e) => lang::show(e),
        Step::Installed if found.is_none() => t!("Mise à jour installée.", "Update installed."),
        _ if found.is_some() => t!("Tes réglages sont conservés, Lueur redémarre tout seul.", "Your settings are kept, Lueur restarts by itself."),
        Step::Unknown => String::new(),
        _ => t!("Lueur est à jour.", "Lueur is up to date."),
    };
    app.set_update_text(text.into());
    app.set_update_version(found.map_or("", |r| &r.version).into());
    app.set_update_notes(found.map_or(String::new(), |r| r.notes().iter().map(|n| format!("•  {n}")).collect::<Vec<_>>().join("\n")).into());
    app.set_update_busy(matches!(s.step, Step::Checking | Step::Downloading(_) | Step::Installing));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("0.10.0", "0.9.9") && is_newer("1.0.0", "0.99.0"));
        assert!(!is_newer("0.2.0", "0.2.0") && !is_newer("0.1.9", "0.2.0"));
        for bad in ["", "1.2", "1.2.3.4", "1.2.x", "../1.2.3", "1.2.3/..", "01.2.3", "+1.2.3", "1.2.3 "] {
            assert!(!is_newer(bad, "0.0.1"), "{bad}");
        }
        assert!(parse(VERSION).is_some());
    }

    #[test]
    fn unsigned_files_are_refused() {
        assert!(!signed::valid("0.2.0", b"programme", ""));
        assert!(!signed::valid("0.2.0", b"programme", "zz"));
        assert!(!signed::valid("0.2.0", b"programme", &"ab".repeat(64)));
        assert_ne!(signed::message("0.2.0", b"x"), signed::message("0.2.1", b"x"), "la version est signée aussi");
        assert_eq!(signed::unhex(&signed::hex(&[0, 171, 255])), Some(vec![0, 171, 255]));
        assert_eq!(signed::unhex("é"), None);
    }

    #[test]
    fn site_answer() {
        let r: Release = serde_json::from_str(r#"{"version":"0.2.0","size":3,"signature":"ab","date":"2026-12-29","notes":["x"]}"#).unwrap();
        assert!(r.notes == ["x"] && file_name(&r.version) == "Lueur-Setup-0.2.0.exe");
    }
}
