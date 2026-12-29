#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod airflow;
mod airflow_ui;
mod auto;
mod auto_ui;
mod case_fans;
mod chart_ui;
mod config;
mod cooling;
mod devices;
mod effects;
mod engine;
#[allow(dead_code)] // partagé avec l'assistant
mod fan_link;
mod hotkeys;
mod journal;
mod ram_link;
mod share;
mod signed;
mod system;
mod tray;
mod types;
mod ui;
mod update;

use system::Signal;

const SHOW: &str = "Local\\Lueur.Montrer";
const QUIT: &str = "Local\\Lueur.Quitter";

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_default();
    match arg.as_str() {
        "--scan" => return scan(),
        "--quitter" => return Signal::new(QUIT).raise(),
        _ => {}
    }
    if system::leave_job() {
        return;
    }
    if !devices::sys::first_instance("Local\\Lueur.Instance") {
        return Signal::new(SHOW).raise();
    }
    journal::watch_panics();
    journal::log(&format!("démarrage {}", update::VERSION));
    let (engine, threads) = engine::Engine::start(config::Config::load());
    if let Err(e) = ui::run(engine.clone(), &arg) {
        journal::log(&format!("ERREUR de l'interface : {e}"));
    }
    let _ = engine.config().save();
    engine.stop();
    threads.into_iter().for_each(|t| drop(t.join()));
    devices::openrgb::stop();
    journal::log("fermeture");
}

/// Liste les appareils sans rien y écrire.
fn scan() {
    // la passerelle lancerait OpenRGB et changerait des modes
    for d in devices::DRIVERS.iter().filter(|d| d.id != devices::openrgb::ID) {
        match (d.open)() {
            Ok(dev) => println!("OK  {:<30} {}", d.name, dev.details()),
            Err(e) => println!("--  {:<30} {e:#}", d.name),
        }
    }
}
