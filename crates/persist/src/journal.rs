//! Journal local des joueurs (phase 142) : ce que la base n'a pas encore reçu.
//!
//! Un changement d'inventaire est écrit ici avant d'être annoncé au joueur. Un serveur tué,
//! ou une base coupée pendant des heures, ne fait donc rien perdre : au démarrage suivant, le
//! journal est relu et ses joueurs repartent vers la base.
//!
//! Une ligne JSON par enregistrement, ajoutée à la fin du fichier. Le système garde ces
//! écritures même si le processus est tué ; elles sont forcées sur le disque chaque seconde,
//! ce qui borne la perte à une seconde en cas de coupure de courant.

use std::collections::BTreeMap;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{PersistError, PlayerRecord};

/// Au-delà de cette taille, le fichier est réécrit avec ses seuls enregistrements utiles.
const COMPACT_ABOVE: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
struct Line<T> {
    seq: u64,
    record: T,
}

/// Journal ouvert.
#[derive(Debug)]
pub(crate) struct Journal {
    path: PathBuf,
    file: File,
    /// Verrou tenu tant que ce serveur vit ; le système le rend, même après un arrêt brutal.
    _lock: File,
    seq: u64,
    /// Dernier enregistrement de chaque joueur que la base n'a pas confirmé.
    live: BTreeMap<String, (u64, PlayerRecord)>,
    bytes: u64,
    unsynced: bool,
    /// La dernière écriture a échoué.
    broken: bool,
}

impl Journal {
    fn error(path: &Path, what: &str, e: &std::io::Error) -> PersistError {
        PersistError::Journal {
            path: path.display().to_string(),
            reason: format!("{what} : {e}"),
        }
    }

    /// Ouvre (ou crée) le journal et relit ce qu'il contient. Une dernière ligne coupée par un
    /// arrêt brutal est ignorée : le joueur n'avait pas encore été prévenu de ce changement.
    pub(crate) fn open(path: &Path) -> Result<Self, PersistError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| Self::error(path, "dossier impossible à créer", &e))?;
        }
        let lock = Self::lock(path)?;
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(e) => return Err(Self::error(path, "lecture impossible", &e)),
        };
        let mut live = BTreeMap::new();
        let mut seq = 0;
        let mut damaged = 0;
        // Ce qui suit la dernière fin de ligne est une écriture interrompue.
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        for line in bytes[..whole]
            .split(|b| *b == b'\n')
            .filter(|l| !l.is_empty())
        {
            match serde_json::from_slice::<Line<PlayerRecord>>(line) {
                Ok(line) => {
                    seq = seq.max(line.seq);
                    live.insert(line.record.token.clone(), (line.seq, line.record));
                }
                Err(_) => damaged += 1,
            }
        }
        if damaged > 0 {
            // Le fichier va être réécrit sans ces lignes : elles restent lisibles à côté.
            let copy = path.with_extension("abime");
            std::fs::copy(path, &copy)
                .map_err(|e| Self::error(path, "copie des lignes illisibles impossible", &e))?;
            eprintln!(
                "journal des joueurs « {} » : {damaged} ligne(s) illisible(s) ignorée(s), \
                 fichier d'origine gardé dans « {} »",
                path.display(),
                copy.display()
            );
        }
        let mut journal = Self {
            path: path.to_owned(),
            file: Self::append_handle(path)?,
            _lock: lock,
            seq,
            live,
            bytes: 0,
            unsynced: false,
            broken: false,
        };
        // Repart d'un fichier propre : une ligne coupée ne doit pas se coller à la suivante.
        journal.rewrite()?;
        Ok(journal)
    }

    /// Réserve le journal à ce serveur : deux serveurs lancés dans le même dossier
    /// effaceraient chacun les joueurs de l'autre.
    fn lock(path: &Path) -> Result<File, PersistError> {
        // Ouvert en écriture simple : Windows refuse de verrouiller un fichier ouvert en ajout.
        let lock = path.with_extension("lock");
        let file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .open(&lock)
            .map_err(|e| Self::error(&lock, "ouverture impossible", &e))?;
        match file.try_lock() {
            Err(TryLockError::WouldBlock) => Err(PersistError::Journal {
                path: path.display().to_string(),
                reason: "un autre serveur s'en sert déjà ; arrête-le, ou donne à chaque serveur \
                         son propre dossier avec --save-dir"
                    .to_owned(),
            }),
            // Certains disques réseau ne savent pas verrouiller : on continue sans.
            Ok(()) | Err(TryLockError::Error(_)) => Ok(file),
        }
    }

    fn append_handle(path: &Path) -> Result<File, PersistError> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| Self::error(path, "ouverture impossible", &e))
    }

    /// Enregistrements que la base n'a pas confirmés.
    pub(crate) fn unconfirmed(&self) -> Vec<(u64, PlayerRecord)> {
        self.live.values().cloned().collect()
    }

    /// Nombre d'enregistrements non confirmés.
    pub(crate) fn len(&self) -> usize {
        self.live.len()
    }

    /// Numéro du dernier enregistrement non confirmé de ce joueur (0 : aucun).
    pub(crate) fn seq_of(&self, token: &str) -> u64 {
        self.live.get(token).map_or(0, |(seq, _)| *seq)
    }

    /// Ajoute des enregistrements en une seule écriture. Renvoie leurs numéros.
    pub(crate) fn append(&mut self, records: &[PlayerRecord]) -> Result<Vec<u64>, PersistError> {
        let mut text = Vec::new();
        let mut seqs = Vec::with_capacity(records.len());
        for record in records {
            self.seq += 1;
            Self::push_line(&mut text, self.seq, record)?;
            seqs.push(self.seq);
            self.live
                .insert(record.token.clone(), (self.seq, record.clone()));
        }
        if self.broken {
            // Une écriture a échoué au milieu d'une ligne : repartir d'un fichier entier.
            self.rewrite()?;
            return Ok(seqs);
        }
        if let Err(e) = self.file.write_all(&text) {
            self.broken = true;
            return Err(Self::error(&self.path, "écriture impossible", &e));
        }
        self.bytes += text.len() as u64;
        self.unsynced = true;
        Ok(seqs)
    }

    fn push_line(out: &mut Vec<u8>, seq: u64, record: &PlayerRecord) -> Result<(), PersistError> {
        serde_json::to_writer(&mut *out, &Line { seq, record }).map_err(|e| {
            PersistError::InvalidRecord {
                token: record.token.clone(),
                reason: e.to_string(),
            }
        })?;
        out.push(b'\n');
        Ok(())
    }

    /// La base a confirmé ce joueur jusqu'au numéro `seq`.
    pub(crate) fn confirm(&mut self, token: &str, seq: u64) {
        if self.live.get(token).is_some_and(|(s, _)| *s <= seq) {
            self.live.remove(token);
        }
    }

    /// Oublie un joueur (effacement demandé) et réécrit le fichier sans lui.
    pub(crate) fn forget(&mut self, token: &str) -> Result<(), PersistError> {
        if self.live.remove(token).is_some() || self.bytes > 0 {
            self.rewrite()?;
        }
        Ok(())
    }

    /// Vide le fichier quand tout est confirmé ; le réduit s'il a trop grossi.
    pub(crate) fn tidy(&mut self) -> Result<(), PersistError> {
        if self.bytes > 0 && self.live.is_empty() {
            // Sous Windows, un fichier ouvert en ajout ne peut pas être raccourci.
            OpenOptions::new()
                .write(true)
                .open(&self.path)
                .and_then(|file| file.set_len(0))
                .map_err(|e| Self::error(&self.path, "remise à zéro impossible", &e))?;
            self.bytes = 0;
            self.unsynced = true;
        } else if self.bytes > COMPACT_ABOVE {
            self.rewrite()?;
            if self.bytes > COMPACT_ABOVE / 2 {
                // Beaucoup de joueurs en attente : inutile de réécrire à chaque passage.
                self.bytes /= 4;
            }
        }
        Ok(())
    }

    fn rewrite(&mut self) -> Result<(), PersistError> {
        let mut text = Vec::new();
        for (seq, record) in self.live.values() {
            Self::push_line(&mut text, *seq, record)?;
        }
        let temporary = self.path.with_extension("tmp");
        let write = || -> std::io::Result<()> {
            let mut file = File::create(&temporary)?;
            file.write_all(&text)?;
            file.sync_all()?;
            std::fs::rename(&temporary, &self.path)
        };
        write().map_err(|e| Self::error(&self.path, "réécriture impossible", &e))?;
        self.file = Self::append_handle(&self.path)?;
        self.bytes = text.len() as u64;
        self.unsynced = false;
        self.broken = false;
        Ok(())
    }

    /// Copie du fichier à forcer sur le disque (hors verrou), s'il a changé.
    pub(crate) fn take_sync(&mut self) -> Option<File> {
        if !std::mem::take(&mut self.unsynced) {
            return None;
        }
        self.file.try_clone().ok()
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec2;
    use serde_json::json;

    use super::*;

    fn record(token: &str, coins: u32) -> PlayerRecord {
        let mut r = PlayerRecord::new(token, token, Vec2::ZERO);
        r.data = json!({ "Wallet": { "coins": coins } });
        r
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("se-journal-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir.join("players.journal")
    }

    #[test]
    fn unconfirmed_changes_survive_and_confirmed_ones_leave() {
        let path = temp("survive");
        let mut journal = Journal::open(&path).unwrap();
        journal.append(&[record("a", 1), record("b", 5)]).unwrap();
        let seq = journal.append(&[record("a", 2)]).unwrap()[0];
        // Arrêt brutal au milieu d'une ligne.
        journal.file.write_all(b"{\"seq\":9,\"rec").unwrap();
        drop(journal);

        let mut journal = Journal::open(&path).unwrap();
        let live = journal.unconfirmed();
        assert_eq!(live.len(), 2);
        assert_eq!(live[0].1.data, json!({ "Wallet": { "coins": 2 } }));
        assert_eq!(journal.seq_of("a"), seq);
        // Une confirmation plus ancienne que le dernier changement ne l'efface pas.
        journal.confirm("a", seq - 1);
        journal.confirm("b", u64::MAX);
        assert_eq!(journal.len(), 1);
        journal.confirm("a", seq);
        journal.tidy().unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
        journal.append(&[record("c", 1)]).unwrap();
        drop(journal);
        assert_eq!(Journal::open(&path).unwrap().len(), 1);
    }

    #[test]
    fn one_server_at_a_time_uses_a_journal() {
        let path = temp("lock");
        let mut first = Journal::open(&path).unwrap();
        first.append(&[record("a", 1)]).unwrap();
        let refused = Journal::open(&path).unwrap_err().to_string();
        assert!(refused.contains("--save-dir"), "{refused}");
        first.append(&[record("b", 1)]).unwrap();
        drop(first);
        assert_eq!(Journal::open(&path).unwrap().len(), 2);
    }

    #[test]
    fn unreadable_lines_are_kept_beside_the_journal() {
        let path = temp("damaged");
        let mut journal = Journal::open(&path).unwrap();
        journal.append(&[record("a", 1), record("b", 2)]).unwrap();
        drop(journal);
        let text = std::fs::read_to_string(&path).unwrap();
        let broken = text.replacen("\"token\"", "\"jeton\"", 1);
        std::fs::write(&path, &broken).unwrap();
        assert_eq!(Journal::open(&path).unwrap().len(), 1);
        let copy = std::fs::read_to_string(path.with_extension("abime")).unwrap();
        assert_eq!(copy, broken);
    }

    #[test]
    fn the_file_does_not_grow_without_end() {
        let path = temp("grow");
        let mut journal = Journal::open(&path).unwrap();
        let mut big = record("a", 1);
        big.name = "x".repeat(100_000);
        for _ in 0..200 {
            journal.append(std::slice::from_ref(&big)).unwrap();
            journal.tidy().unwrap();
        }
        assert!(std::fs::metadata(&path).unwrap().len() <= COMPACT_ABOVE + 200_000);
        assert_eq!(journal.len(), 1);
    }
}
