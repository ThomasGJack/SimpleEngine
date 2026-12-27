//! Copie de la partie, de l'hôte à son successeur : seules les lignes changées voyagent.
//!
//! Le fichier est écrit par le serveur du jeu (`server --keep F`), une ligne par chose : clé,
//! tabulation, contenu. Ce module n'en connaît pas le sens.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use sha2::{Digest, Sha256};

const WHOLE: &str = "tout\n";
const CHANGES: &str = "suite\n";
/// Taille d'une copie dépliée, au plus.
const LARGEST: u64 = 512 * 1024 * 1024;
/// Marque d'une copie finale, dans sa première ligne (voir le serveur).
const LAST: &str = "\"last\":true";

fn print(line: &str) -> [u8; 16] {
    let hash = Sha256::digest(line.as_bytes());
    std::array::from_fn(|i| hash[i])
}

/// Côté hôte.
#[derive(Debug)]
pub(crate) struct Outgoing {
    path: PathBuf,
    written: Option<SystemTime>,
    /// Ce que le successeur a déjà.
    known: HashMap<String, [u8; 16]>,
    whole: bool,
}

impl Outgoing {
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            written: None,
            known: HashMap::new(),
            whole: true,
        }
    }

    /// Prochain envoi, si le fichier a changé ; `true` avec une copie finale.
    pub(crate) fn next(&mut self) -> Option<(Vec<u8>, bool)> {
        let written = std::fs::metadata(&self.path).ok()?.modified().ok()?;
        if self.written == Some(written) {
            return None;
        }
        let text = std::fs::read_to_string(&self.path).ok()?;
        self.written = Some(written);
        let last = text.lines().next().is_some_and(|head| head.contains(LAST));
        let mut out = String::from(if self.whole { WHOLE } else { CHANGES });
        let mut known = HashMap::with_capacity(self.known.len());
        for line in text.lines() {
            let (key, _) = line.split_once('\t')?;
            let print = print(line);
            if self.known.remove(key) != Some(print) {
                out.push('+');
                out.push_str(line);
                out.push('\n');
            }
            known.insert(key.to_owned(), print);
        }
        for gone in self.known.keys() {
            out.push('-');
            out.push_str(gone);
            out.push('\n');
        }
        self.known = known;
        self.whole = false;
        Some((zstd::bulk::compress(out.as_bytes(), 3).ok()?, last))
    }
}

/// Côté successeur.
#[derive(Debug)]
pub(crate) struct Incoming {
    path: PathBuf,
    lines: BTreeMap<String, String>,
}

impl Incoming {
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            lines: BTreeMap::new(),
        }
    }

    /// Applique un envoi et réécrit le fichier d'un coup.
    pub(crate) fn apply(&mut self, parcel: &[u8]) -> std::io::Result<()> {
        let mut text = String::new();
        zstd::Decoder::try_with_buffer(parcel)
            .map_err(|(_, e)| e)?
            .take(LARGEST)
            .read_to_string(&mut text)?;
        let changes = match text.strip_prefix(WHOLE) {
            Some(rest) => {
                self.lines.clear();
                rest
            }
            None => text
                .strip_prefix(CHANGES)
                .ok_or_else(|| std::io::Error::other("copie de la partie illisible"))?,
        };
        for line in changes.lines() {
            if let Some(key) = line.strip_prefix('-') {
                self.lines.remove(key);
            } else if let Some(line) = line.strip_prefix('+')
                && let Some((key, _)) = line.split_once('\t')
            {
                self.lines.insert(key.to_owned(), line.to_owned());
            }
        }
        // La ligne d'en-tête d'abord, comme chez l'hôte.
        let mut whole = String::with_capacity(text.len());
        let head = self.lines.get("H");
        let rest = self.lines.iter().filter(|(key, _)| *key != "H");
        for line in head.into_iter().chain(rest.map(|(_, line)| line)) {
            whole.push_str(line);
            whole.push('\n');
        }
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self.path.with_extension("tmp");
        std::fs::write(&tmp, whole)?;
        std::fs::rename(&tmp, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(path: &Path) -> Vec<String> {
        let text = std::fs::read_to_string(path).unwrap();
        let mut lines: Vec<String> = text.lines().map(str::to_owned).collect();
        assert!(lines[0].starts_with("H\t"));
        lines.sort();
        lines
    }

    #[test]
    fn only_the_changes_travel_and_the_copy_is_exact() {
        let dir = std::env::temp_dir().join(format!("se-copie-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (from, to) = (dir.join("hote"), dir.join("ami/copie"));
        let mut outgoing = Outgoing::new(&from);
        let mut incoming = Incoming::new(&to);
        assert!(outgoing.next().is_none(), "pas encore de fichier");
        let world = |tick: u32, moved: u32, last: bool| {
            let mut text = format!("H\t{{\"tick\":{tick},\"last\":{last}}}\n");
            for n in 0..2_000 {
                if n != moved + 1 {
                    let x = if n == moved { tick } else { n * 31 };
                    text += &format!("E{n}\t{{\"id\":{n},\"x\":{x}}}\n");
                }
            }
            text
        };
        let mut sizes = Vec::new();
        for (tick, moved) in [(1, 5), (2, 5), (3, 700)] {
            std::fs::write(&from, world(tick, moved, tick == 3)).unwrap();
            let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(u64::from(tick));
            let file = std::fs::File::options().write(true).open(&from).unwrap();
            file.set_modified(time).unwrap();
            let (parcel, last) = outgoing.next().unwrap();
            assert_eq!(last, tick == 3);
            assert!(outgoing.next().is_none(), "rien de neuf");
            incoming.apply(&parcel).unwrap();
            assert_eq!(lines(&to), lines(&from));
            sizes.push(parcel.len());
        }
        assert!(sizes[1] < 200 && sizes[1] < sizes[0] / 10, "{sizes:?}");
        assert!(incoming.apply(b"n'importe quoi").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
