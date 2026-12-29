//! Signature des mises à jour. Lueur n'installe que ce qui a été signé avec la clé
//! de publication : prendre le contrôle du site ne suffit pas à pousser un programme.

use ed25519_compact::{PublicKey, Signature};

const PUBLIC_KEY: &str = include_str!("../assets/publication.pub");

#[allow(dead_code)] // sert à examples/signature.rs
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    let pair = |i| s.get(i..i + 2).and_then(|p| u8::from_str_radix(p, 16).ok());
    (s.len() % 2 == 0).then(|| (0..s.len()).step_by(2).map(pair).collect())?
}

/// La version est signée avec le fichier : un ancien installeur ne peut pas être
/// présenté comme un nouveau.
pub fn message(version: &str, data: &[u8]) -> Vec<u8> {
    [format!("Lueur {version}\n").as_bytes(), data].concat()
}

pub fn valid(version: &str, data: &[u8], signature: &str) -> bool {
    let check = || {
        let key = PublicKey::from_slice(&unhex(PUBLIC_KEY.trim())?).ok()?;
        key.verify(message(version, data), &Signature::from_slice(&unhex(signature)?).ok()?).ok()
    };
    check().is_some()
}
