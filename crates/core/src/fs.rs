//! Écriture de fichiers sans risque de les abîmer.
//!
//! [`write_atomic`] écrit d'abord un fichier temporaire à côté de la cible, le force sur le
//! disque puis le renomme : un plantage, une coupure de courant ou un disque plein pendant
//! l'écriture laissent l'ancien fichier intact au lieu d'un fichier tronqué. À utiliser pour
//! tout ce que l'utilisateur a créé (scènes, scripts, cerveaux, données de jeu…).

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Compteur ajouté au nom du fichier temporaire : deux écritures simultanées du même fichier
/// (deux fils) n'utilisent jamais le même temporaire.
static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

/// Fichier temporaire voisin de `path` : `.<nom>.<pid>-<n>.tmp`, dans le même dossier pour
/// que le renommage reste sur le même disque (donc atomique).
fn temp_path(path: &Path) -> PathBuf {
    let name = path
        .file_name()
        .map_or_else(|| "fichier".into(), |n| n.to_string_lossy().into_owned());
    let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    path.with_file_name(format!(
        ".{name}.{}-{n}.tmp",
        crate::beside::process_number()
    ))
}

/// Lit un fichier texte. Un dossier donné à la place reçoit une réponse claire : Windows ne
/// dirait que « Accès refusé ». `expected` : le fichier attendu (« un fichier .sescene »).
///
/// # Errors
/// Dossier, fichier absent, illisible, ou qui n'est pas du texte.
pub fn read_text(path: impl AsRef<Path>, expected: &str) -> std::io::Result<String> {
    let path = path.as_ref();
    if path.is_dir() {
        return Err(std::io::Error::other(format!(
            "c'est un dossier ; il faut {expected}"
        )));
    }
    std::fs::read_to_string(path)
}

/// Écrit `contents` dans `path` de façon atomique : soit le nouveau contenu complet, soit
/// l'ancien fichier inchangé, jamais un mélange ou un fichier tronqué.
///
/// Le dossier parent doit exister. En cas d'échec, le fichier temporaire est supprimé.
///
/// # Errors
/// Erreur système de création, d'écriture, de synchronisation ou de renommage.
pub fn write_atomic(path: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> std::io::Result<()> {
    let path = path.as_ref();
    let tmp = temp_path(path);
    let result = (|| {
        {
            // Fichier fermé à la fin du bloc, avant le renommage (Windows refuse de
            // renommer un fichier ouvert).
            let mut file = std::fs::File::create(&tmp)?;
            file.write_all(contents.as_ref())?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("se_core_fs_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn writes_and_replaces_without_leftovers() {
        let d = dir("replace");
        let f = d.join("scene.sescene");
        write_atomic(&f, "v1").unwrap();
        write_atomic(&f, b"v2 plus long").unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "v2 plus long");
        let names: Vec<_> = std::fs::read_dir(&d).unwrap().collect();
        assert_eq!(names.len(), 1, "aucun fichier temporaire ne doit rester");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn failure_keeps_old_file_and_cleans_temp() {
        let d = dir("fail");
        let f = d.join("data.json");
        write_atomic(&f, "ancien").unwrap();
        // Cible = un dossier non vide : le renommage échoue, l'ancien contenu doit rester.
        let target = d.join("dossier");
        std::fs::create_dir_all(target.join("x")).unwrap();
        assert!(write_atomic(&target, "nouveau").is_err());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "ancien");
        let tmp_left = std::fs::read_dir(&d)
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!tmp_left);
        let _ = std::fs::remove_dir_all(&d);
    }
}
