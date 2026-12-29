//! Clé et signatures des mises à jour ; utilisé par scripts/publier.ps1.
//! cargo run --example signature -- cle <fichier secret>
//! cargo run --example signature -- signer <fichier secret> <version> <installeur>

use ed25519_compact::{KeyPair, Seed};
use std::io::Write;

#[path = "../src/signed.rs"]
mod signed;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["cle", secret] => {
            let pair = KeyPair::generate();
            // jamais d'écrasement : une clé perdue bloque toutes les mises à jour
            let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(secret).expect("ce fichier existe déjà");
            f.write_all(signed::hex(&pair.sk.seed()[..]).as_bytes()).unwrap();
            println!("{}", signed::hex(&pair.pk[..]));
        }
        ["signer", secret, version, file] => {
            let seed = signed::unhex(std::fs::read_to_string(secret).expect("clé illisible").trim()).expect("clé abîmée");
            let pair = KeyPair::from_seed(Seed::from_slice(&seed).expect("clé abîmée"));
            let data = std::fs::read(file).expect("installeur illisible");
            let signature = signed::hex(&pair.sk.sign(signed::message(version, &data), None)[..]);
            assert!(signed::valid(version, &data, &signature), "cette clé n'est pas celle que Lueur connaît");
            println!("{signature}");
        }
        _ => {
            eprintln!("cle <secret> | signer <secret> <version> <installeur>");
            std::process::exit(2);
        }
    }
}
