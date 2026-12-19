//! Hash des fichiers : SHA-256 en hexadécimal minuscule.

use std::io::Read;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::AssetError;

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Hash SHA-256 de `bytes` (64 caractères hexadécimaux).
#[must_use]
pub fn hash_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

/// Hash SHA-256 et taille d'un fichier, lu par blocs.
///
/// # Errors
/// [`AssetError::Io`] si le fichier est illisible.
pub fn hash_file(path: &Path) -> Result<(String, u64), AssetError> {
    let mut file = std::fs::File::open(path).map_err(|e| AssetError::io(path, &e))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 64 * 1024];
    let mut size = 0_u64;
    loop {
        let n = file.read(&mut buf).map_err(|e| AssetError::io(path, &e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hex(&hasher.finalize()), size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_sha256() {
        assert_eq!(
            hash_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
