#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod airflow;
mod airflow_ui;
mod alerts;
mod auto;
mod auto_ui;
mod calibrate;
mod care;
mod care_ui;
mod case_fans;
mod chart_ui;
mod command;
mod config;
mod cooling;
mod devices;
mod effects;
mod engine;
#[allow(dead_code)] // partagé avec l'assistant
mod fan_link;
mod history;
mod hotkeys;
mod journal;
mod keys;
mod keys_ui;
mod lang;
mod play;
mod play_ui;
mod ram_link;
mod share;
mod signed;
mod system;
mod target;
mod tray;
mod types;
mod ui;
mod update;
mod usage;

use system::Signal;

const SHOW: &str = "Local\\Lueur.Montrer";
const QUIT: &str = "Local\\Lueur.Quitter";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = args.first().cloned().unwrap_or_default();
    match arg.as_str() {
        "--scan" => return scan(),
        "--quitter" => return Signal::new(QUIT).raise(),
        _ => {}
    }
    lang::set(lang::Lang::Auto); // pour les noms d'origine des réglages neufs
    let mut config = config::Config::load();
    lang::set(config.lang);
    let command = match command::parse(&args, &config) {
        Some(Err(e)) => {
            system::console();
            eprintln!("{e}");
            std::process::exit(1);
        }
        c => c.and_then(Result::ok),
    };
    if system::leave_job() {
        return;
    }
    if !devices::sys::first_instance("Local\\Lueur.Instance") {
        let sent = command.map(|c| c.send());
        return if sent.is_none() { Signal::new(SHOW).raise() };
    }
    if let Some(c) = &command {
        c.apply(&mut config);
    }
    journal::watch_panics();
    journal::log(&format!("démarrage {}", update::VERSION));
    let (engine, threads) = engine::Engine::start(config);
    if let Err(e) = ui::run(engine.clone(), if command.is_some() { "--reduit" } else { &arg }) {
        journal::log(&format!("ERREUR de l'interface : {e}"));
    }
    let _ = engine.config().save();
    play::finish(&engine);
    engine.save_history();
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
