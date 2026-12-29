//! Dialogue entre Lueur et son assistant RAM (`lueur-ram.exe`, administrateur).
//! Lueur crée le canal, l'assistant s'y connecte.
//!
//! Assistant -> Lueur : une ligne, `OK;<contrôleur>;<LED par barrette, séparées par des virgules>`
//! ou `ERR;<message>`. Ensuite, Lueur envoie des images (3 octets par LED) et
//! l'assistant répond `.` à chacune, ou une ligne `ERR;<message>` avant de quitter.

pub const PIPE: &str = r"\\.\pipe\Lueur.Ram";
pub const TASK: &str = "Lueur RAM";
