//! Parties enregistrées : sur le PC d'abord, en ligne si le joueur le demande.
//!
//! Chaque emplacement est un fichier `.sesave` lisible. En ligne, chaque envoi porte le numéro
//! de la version dont il part ; si une autre version est arrivée entre-temps, rien n'est
//! écrasé : le joueur choisit ([`Keep`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::error::write_json;
use crate::{CreatorApi, CreatorError, check_name, now_unix, sha256_hex};

/// Extension d'une partie enregistrée.
pub const SAVE_EXTENSION: &str = "sesave";
/// Version du format `.sesave`.
pub const SAVE_VERSION: u32 = 1;
/// Taille maximale d'une partie.
pub const MAX_SAVE: usize = 16 * 1024 * 1024;
/// Longueur des textes d'un résumé (caractères) : le serveur les garde tous en mémoire.
const MAX_META_TEXT: usize = 200;
const SYNC_FILE: &str = "synchro.json";

/// Vérifie un nom d'emplacement.
///
/// # Errors
/// [`CreatorError::Name`].
pub fn check_slot(slot: &str) -> Result<(), CreatorError> {
    check_name("partie", slot, 32)
}

/// Partie enregistrée.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SaveFile {
    /// Version du format ([`SAVE_VERSION`]).
    pub version: u32,
    /// Résumé affiché.
    pub meta: SaveMeta,
    /// État du monde (contenu d'une `.sescene`).
    pub world: Value,
    /// Données ajoutées par le jeu.
    #[serde(default)]
    pub data: Value,
}

/// Ce qui s'affiche dans la liste des parties et quand il faut choisir.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SaveMeta {
    /// Titre (« Forêt, niveau 12 »).
    pub title: String,
    /// Date (secondes Unix).
    pub saved_at: u64,
    /// Temps de jeu (s).
    pub played: f64,
    /// Version du jeu.
    pub game_version: String,
    /// Système où elle a été enregistrée (« windows », « linux »…).
    pub device: String,
}

impl SaveMeta {
    fn texts(&mut self) -> [&mut String; 3] {
        [&mut self.title, &mut self.game_version, &mut self.device]
    }

    /// Coupe les textes trop longs.
    pub(crate) fn shorten(&mut self) {
        for text in self.texts() {
            if let Some((end, _)) = text.char_indices().nth(MAX_META_TEXT) {
                text.truncate(end);
            }
        }
    }
}

/// Synchronisation connue d'un emplacement.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    revision: u64,
    /// Vide : effacée sur ce PC, pas encore en ligne.
    hash: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SyncState {
    /// Clé du compte de sauvegarde (vide : hors ligne).
    account: String,
    slots: BTreeMap<String, Known>,
}

/// Version en ligne d'une partie.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Remote {
    /// Numéro de version, qui augmente à chaque envoi.
    pub revision: u64,
    /// Empreinte du contenu.
    pub hash: String,
    /// Résumé.
    pub meta: SaveMeta,
}

/// Deux versions différentes d'une même partie.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Conflict {
    /// Emplacement.
    pub slot: String,
    /// Version de ce PC.
    pub local: SaveMeta,
    /// Version en ligne.
    pub remote: SaveMeta,
}

/// Choix du joueur devant un conflit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// Garder la partie de ce PC.
    Local,
    /// Garder la partie en ligne.
    Remote,
    /// Garder les deux : celle de ce PC est copiée dans un autre emplacement.
    Both,
}

/// Résultat de la synchronisation d'un emplacement.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum SlotSync {
    /// Rien à faire.
    Same,
    /// Envoyée en ligne.
    Sent,
    /// Reçue sur ce PC.
    Received,
    /// Effacée par le joueur sur l'un de ses PC, donc partout.
    Deleted,
    /// Le joueur doit choisir ; rien n'a changé d'aucun côté.
    Conflict(Conflict),
    /// Cette partie n'a pas pu être synchronisée ; les autres le sont quand même.
    Failed {
        /// Ce que répond le serveur ou le disque.
        reason: String,
    },
}

/// Parties enregistrées d'un jeu sur ce PC.
#[derive(Debug, Clone)]
pub struct SaveStore {
    dir: PathBuf,
}

impl SaveStore {
    /// Parties rangées dans `dir` (créé à la première écriture).
    #[must_use]
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_path_buf(),
        }
    }

    fn path(&self, slot: &str) -> Result<PathBuf, CreatorError> {
        check_slot(slot)?;
        Ok(self.dir.join(format!("{slot}.{SAVE_EXTENSION}")))
    }

    /// Emplacements occupés, de la partie la plus récente à la plus ancienne. Une partie
    /// illisible est laissée de côté.
    #[must_use]
    pub fn list(&self) -> Vec<(String, SaveMeta)> {
        let mut out: Vec<(String, SaveMeta)> = self
            .slots()
            .into_iter()
            .filter_map(|slot| {
                let meta = self.load(&slot).ok()?.meta;
                Some((slot, meta))
            })
            .collect();
        out.sort_by(|a, b| b.1.saved_at.cmp(&a.1.saved_at).then(a.0.cmp(&b.0)));
        out
    }

    fn slots(&self) -> Vec<String> {
        let mut slots: Vec<String> = std::fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let path = e.path();
                let slot = path.file_stem()?.to_str()?.to_owned();
                (path.extension()? == SAVE_EXTENSION && check_slot(&slot).is_ok()).then_some(slot)
            })
            .collect();
        slots.sort();
        slots
    }

    fn bytes(&self, slot: &str) -> Result<Option<Vec<u8>>, CreatorError> {
        let path = self.path(slot)?;
        match std::fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(CreatorError::file(&path, e)),
        }
    }

    /// Lit une partie.
    ///
    /// # Errors
    /// Emplacement vide (avec la liste des autres) ou fichier illisible.
    pub fn load(&self, slot: &str) -> Result<SaveFile, CreatorError> {
        let bytes = self.bytes(slot)?.ok_or_else(|| CreatorError::UnknownSlot {
            slot: slot.to_owned(),
            known: match self.slots() {
                slots if slots.is_empty() => "aucune".to_owned(),
                slots => slots.join(", "),
            },
        })?;
        parse(&bytes).map_err(|reason| CreatorError::file(&self.dir.join(slot), reason))
    }

    /// Enregistre une partie ; la date, le système et la version du format sont remplis ici.
    ///
    /// # Errors
    /// Nom refusé, partie trop grosse ou disque plein.
    pub fn save(&self, slot: &str, mut file: SaveFile) -> Result<SaveMeta, CreatorError> {
        let path = self.path(slot)?;
        file.version = SAVE_VERSION;
        file.meta.saved_at = now_unix();
        std::env::consts::OS.clone_into(&mut file.meta.device);
        file.meta.shorten();
        let text = serde_json::to_string(&file).map_err(|e| CreatorError::file(&path, e))?;
        if text.len() > MAX_SAVE {
            return Err(CreatorError::TooBig {
                slot: slot.to_owned(),
                size: text.len(),
                max: MAX_SAVE,
            });
        }
        self.write(slot, text.as_bytes())?;
        Ok(file.meta)
    }

    fn write(&self, slot: &str, bytes: &[u8]) -> Result<(), CreatorError> {
        let path = self.path(slot)?;
        std::fs::create_dir_all(&self.dir).map_err(|e| CreatorError::file(&self.dir, e))?;
        se_core::write_atomic(&path, bytes).map_err(|e| CreatorError::file(&path, e))
    }

    /// `true` si l'emplacement est occupé, même par une partie que ce jeu ne sait pas lire
    /// (abîmée, ou enregistrée par une version plus récente) et que [`Self::list`] ne montre pas.
    #[must_use]
    pub fn is_taken(&self, slot: &str) -> bool {
        self.path(slot).is_ok_and(|path| path.exists())
    }

    /// Supprime une partie de ce PC, même illisible, et en ligne si elle y est. Sans `api`,
    /// elle s'efface en ligne à la prochaine synchronisation.
    ///
    /// # Errors
    /// Emplacement vide, serveur injoignable, ou version plus récente envoyée par un autre PC :
    /// rien n'est supprimé.
    pub fn delete(&self, slot: &str, api: Option<&CreatorApi>) -> Result<(), CreatorError> {
        if !self.is_taken(slot) {
            // Même message que la lecture, avec la liste des parties.
            self.load(slot)?;
        }
        let mut state = self.state()?;
        if let Some(known) = state.slots.get_mut(slot) {
            if let Some(api) = api {
                let revision = known.revision;
                if !erase_online(&account(api, &state)?, slot, revision)? {
                    return Err(CreatorError::Refused {
                        status: 409,
                        reason: format!(
                            "un autre PC a envoyé une version plus récente de « {slot} » : \
                             synchroniser, puis effacer"
                        ),
                    });
                }
                state.slots.remove(slot);
            } else {
                known.hash.clear();
            }
            // Noté avant d'effacer : après une coupure, la partie est au pire renvoyée.
            self.save_state(&state)?;
        }
        let path = self.path(slot)?;
        std::fs::remove_file(&path).map_err(|e| CreatorError::file(&path, e))
    }

    /// Compte en ligne et versions connues. Un fichier occupé est une erreur, pas une absence
    /// de compte : sa clé serait remplacée, et les parties en ligne perdues. Un fichier abîmé
    /// est gardé à côté.
    fn state(&self) -> Result<SyncState, CreatorError> {
        let path = self.dir.join(SYNC_FILE);
        let bytes = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(SyncState::default()),
            Err(e) => return Err(CreatorError::file(&path, e)),
        };
        if let Ok(state) = serde_json::from_slice(&bytes) {
            return Ok(state);
        }
        set_aside(&path)?;
        Ok(SyncState::default())
    }

    fn save_state(&self, state: &SyncState) -> Result<(), CreatorError> {
        write_json(&self.dir.join(SYNC_FILE), state)
    }

    /// Les sauvegardes en ligne sont activées sur ce PC.
    #[must_use]
    pub fn is_online(&self) -> bool {
        self.state().is_ok_and(|s| !s.account.is_empty())
    }

    /// Active les sauvegardes en ligne : crée un compte sans nom ni e-mail.
    ///
    /// # Errors
    /// Serveur injoignable.
    pub fn go_online(&self, api: &CreatorApi) -> Result<(), CreatorError> {
        if !self.state()?.account.is_empty() {
            return Ok(());
        }
        let v = api.json("POST", "/comptes", None)?;
        self.set_account(&v)
    }

    fn set_account(&self, v: &Value) -> Result<(), CreatorError> {
        let account = v["account"]
            .as_str()
            .filter(|a| crate::is_hex(a, 64))
            .ok_or_else(|| CreatorError::Refused {
                status: 200,
                reason: "clé de compte absente de la réponse".to_owned(),
            })?;
        self.save_state(&SyncState {
            account: account.to_owned(),
            slots: BTreeMap::new(),
        })
    }

    /// Code court à entrer sur l'autre PC. Il sert une fois et expire en dix minutes.
    ///
    /// # Errors
    /// Sauvegardes en ligne non activées ou serveur injoignable.
    pub fn link_code(&self, api: &CreatorApi) -> Result<String, CreatorError> {
        let v = account(api, &self.state()?)?.json("POST", "/comptes/code", None)?;
        Ok(v["code"].as_str().unwrap_or_default().to_owned())
    }

    /// Relie ce PC au compte de l'autre avec son code. Les parties de ce PC sont gardées et
    /// comparées à celles du compte à la prochaine synchronisation.
    ///
    /// # Errors
    /// Code faux, utilisé ou expiré.
    pub fn link_with(&self, api: &CreatorApi, code: &str) -> Result<(), CreatorError> {
        let body = json!({ "code": code }).to_string();
        let v = api.json("POST", "/comptes/lier", Some(body.as_bytes()))?;
        self.set_account(&v)
    }

    /// Arrête les sauvegardes en ligne sur ce PC. Avec `erase`, efface aussi le compte et ses
    /// parties en ligne. Les parties de ce PC restent.
    ///
    /// # Errors
    /// Serveur injoignable pendant un effacement : rien ne change.
    pub fn go_offline(&self, api: &CreatorApi, erase: bool) -> Result<(), CreatorError> {
        let state = self.state()?;
        if state.account.is_empty() {
            return Ok(());
        }
        if erase {
            account(api, &state)?.json("DELETE", "/comptes", None)?;
        }
        self.save_state(&SyncState::default())
    }

    /// Synchronise toutes les parties. Un conflit, une partie abîmée ou refusée ne bloque pas
    /// les autres.
    ///
    /// # Errors
    /// Sauvegardes en ligne non activées ou serveur injoignable.
    pub fn sync(&self, api: &CreatorApi) -> Result<BTreeMap<String, SlotSync>, CreatorError> {
        let mut state = self.state()?;
        let api = account(api, &state)?;
        let online = online_saves(&api)?;
        let mut slots = self.slots();
        slots.extend(online.saves.keys().cloned());
        slots.sort();
        slots.dedup();
        let mut out = BTreeMap::new();
        for slot in slots {
            let result = match self.sync_slot(&api, &mut state, &slot, &online) {
                Ok(result) => result,
                // Sans réseau ou sans compte, les suivantes échoueraient aussi.
                Err(e @ (CreatorError::Network { .. } | CreatorError::NotLinked)) => return Err(e),
                Err(e @ CreatorError::Refused { status: 401, .. }) => return Err(e),
                Err(e) => SlotSync::Failed {
                    reason: e.to_string(),
                },
            };
            self.save_state(&state)?;
            out.insert(slot, result);
        }
        Ok(out)
    }

    fn sync_slot(
        &self,
        api: &CreatorApi,
        state: &mut SyncState,
        slot: &str,
        online: &Online,
    ) -> Result<SlotSync, CreatorError> {
        let local = self.bytes(slot)?;
        let known = state.slots.get(slot).cloned().unwrap_or_default();
        let hash = local.as_deref().map(sha256_hex);
        match (local, online.saves.get(slot)) {
            (None, None) => {
                state.slots.remove(slot);
                Ok(SlotSync::Same)
            }
            (None, Some(remote))
                if known.revision == remote.revision
                    && known.hash.is_empty()
                    && erase_online(api, slot, known.revision)? =>
            {
                state.slots.remove(slot);
                Ok(SlotSync::Deleted)
            }
            (None, Some(remote)) => self.receive(api, state, slot, remote, None, false),
            (Some(bytes), None) => {
                // Effacée sur un autre PC, et pas rejouée ici depuis : elle ne revient pas. Une
                // partie absente du serveur sans avoir été effacée y est renvoyée.
                let deleted = online.deleted.get(slot).copied().unwrap_or(0);
                if deleted > known.revision && hash.as_deref() == Some(known.hash.as_str()) {
                    let path = self.path(slot)?;
                    std::fs::remove_file(&path).map_err(|e| CreatorError::file(&path, e))?;
                    state.slots.remove(slot);
                    return Ok(SlotSync::Deleted);
                }
                self.push(api, state, slot, &bytes, 0)
            }
            (Some(bytes), Some(remote)) => {
                if hash.as_deref() == Some(remote.hash.as_str()) {
                    state.slots.insert(slot.to_owned(), remote.known());
                    return Ok(SlotSync::Same);
                }
                // Fichier abîmé sur ce PC : la partie en ligne le remplace, il est gardé à côté.
                if serde_json::from_slice::<serde::de::IgnoredAny>(&bytes).is_err() {
                    return self.receive(api, state, slot, remote, hash.as_deref(), true);
                }
                let local_changed = hash.as_deref() != Some(known.hash.as_str());
                let remote_changed = remote.revision != known.revision;
                match (local_changed, remote_changed) {
                    (true, true) => Ok(self.conflict(slot, remote)),
                    (true, false) => self.push(api, state, slot, &bytes, known.revision),
                    (false, _) => self.receive(api, state, slot, remote, hash.as_deref(), false),
                }
            }
        }
    }

    fn conflict(&self, slot: &str, remote: &Remote) -> SlotSync {
        SlotSync::Conflict(Conflict {
            slot: slot.to_owned(),
            local: self.load(slot).map(|f| f.meta).unwrap_or_default(),
            remote: remote.meta.clone(),
        })
    }

    /// Envoie la version de ce PC ; `base` : version en ligne qu'elle remplace.
    fn push(
        &self,
        api: &CreatorApi,
        state: &mut SyncState,
        slot: &str,
        bytes: &[u8],
        base: u64,
    ) -> Result<SlotSync, CreatorError> {
        let sent = api.json(
            "PUT",
            &format!("/sauvegardes/{slot}?base={base}"),
            Some(bytes),
        );
        let v = match sent {
            Ok(v) => v,
            // L'autre PC a envoyé la sienne entre la liste et cet envoi.
            Err(CreatorError::Refused { status: 409, .. }) => {
                let remote = online_saves(api)?.saves;
                let remote = remote.get(slot).cloned().unwrap_or_default();
                return Ok(self.conflict(slot, &remote));
            }
            Err(e) => return Err(e),
        };
        state.slots.insert(
            slot.to_owned(),
            Known {
                revision: v["revision"].as_u64().unwrap_or(0),
                hash: sha256_hex(bytes),
            },
        );
        Ok(SlotSync::Sent)
    }

    /// Reçoit la version en ligne ; `replaced` : empreinte de la partie de ce PC qu'elle
    /// remplace (`None` : l'emplacement est vide), gardée à côté si elle est `damaged`.
    fn receive(
        &self,
        api: &CreatorApi,
        state: &mut SyncState,
        slot: &str,
        remote: &Remote,
        replaced: Option<&str>,
        damaged: bool,
    ) -> Result<SlotSync, CreatorError> {
        let (status, bytes) = api.call("GET", &format!("/sauvegardes/{slot}"), None)?;
        // Une partie coupée en route ne remplace jamais celle de ce PC.
        if status != 200 || sha256_hex(&bytes) != remote.hash {
            return Err(CreatorError::Refused {
                status,
                reason: format!(
                    "partie « {slot} » reçue abîmée ou modifiée entre-temps ; réessayer"
                ),
            });
        }
        parse(&bytes).map_err(|reason| CreatorError::file(&self.dir.join(slot), reason))?;
        // Le joueur a enregistré pendant le téléchargement : sa partie n'est pas écrasée.
        if self.bytes(slot)?.as_deref().map(sha256_hex).as_deref() != replaced {
            return Ok(self.conflict(slot, remote));
        }
        if damaged {
            set_aside(&self.path(slot)?)?;
        }
        self.write(slot, &bytes)?;
        state.slots.insert(slot.to_owned(), remote.known());
        Ok(SlotSync::Received)
    }

    /// Applique le choix du joueur devant un conflit. Renvoie l'emplacement de la copie avec
    /// [`Keep::Both`].
    ///
    /// # Errors
    /// Serveur injoignable ; les deux versions restent alors intactes.
    pub fn resolve(
        &self,
        api: &CreatorApi,
        slot: &str,
        keep: Keep,
    ) -> Result<Option<String>, CreatorError> {
        let mut state = self.state()?;
        let api = account(api, &state)?;
        let remote = online_saves(&api)?.saves;
        let Some(remote) = remote.get(slot) else {
            return Ok(None);
        };
        let mut copy = None;
        if keep == Keep::Local {
            let bytes = self.bytes(slot)?.unwrap_or_default();
            self.push(&api, &mut state, slot, &bytes, remote.revision)?;
        } else {
            let local = self.bytes(slot)?;
            if keep == Keep::Both
                && let Some(bytes) = &local
            {
                let name = self.free_slot(slot);
                self.write(&name, bytes)?;
                copy = Some(name);
            }
            let replaced = local.as_deref().map(sha256_hex);
            self.receive(&api, &mut state, slot, remote, replaced.as_deref(), false)?;
        }
        self.save_state(&state)?;
        Ok(copy)
    }

    fn free_slot(&self, slot: &str) -> String {
        let base: String = slot.chars().take(28).collect();
        let taken = self.slots();
        (2..)
            .map(|n| format!("{base}-{n}"))
            .find(|name| !taken.contains(name))
            .unwrap_or(base)
    }
}

impl Remote {
    fn known(&self) -> Known {
        Known {
            revision: self.revision,
            hash: self.hash.clone(),
        }
    }
}

/// Copie un fichier abîmé sous le même nom suivi de `.abime`.
fn set_aside(path: &Path) -> Result<(), CreatorError> {
    let mut aside = path.as_os_str().to_owned();
    aside.push(".abime");
    std::fs::copy(path, &aside)
        .map(|_| ())
        .map_err(|e| CreatorError::file(path, e))
}

fn account(api: &CreatorApi, state: &SyncState) -> Result<CreatorApi, CreatorError> {
    if state.account.is_empty() {
        return Err(CreatorError::NotLinked);
    }
    Ok(api.with_token(&state.account))
}

/// Efface la version `revision` en ligne. `false` : un autre PC en a envoyé une plus récente,
/// et elle reste.
fn erase_online(api: &CreatorApi, slot: &str, revision: u64) -> Result<bool, CreatorError> {
    let path = format!("/sauvegardes/{slot}?base={revision}");
    match api.json("DELETE", &path, None) {
        Ok(_) => Ok(true),
        Err(CreatorError::Refused { status: 409, .. }) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Parties d'un compte vues du serveur.
#[derive(Debug, Default, Deserialize)]
struct Online {
    saves: BTreeMap<String, Remote>,
    /// Parties effacées par le joueur, avec le numéro de l'effacement (absent d'un ancien
    /// serveur).
    #[serde(default)]
    deleted: BTreeMap<String, u64>,
}

fn online_saves(api: &CreatorApi) -> Result<Online, CreatorError> {
    let v = api.json("GET", "/sauvegardes", None)?;
    serde_json::from_value(v).map_err(|e| CreatorError::Refused {
        status: 200,
        reason: format!("liste des parties illisible : {e}"),
    })
}

/// Lit le contenu d'un `.sesave`.
pub(crate) fn parse(bytes: &[u8]) -> Result<SaveFile, String> {
    let file: SaveFile = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    if file.version > SAVE_VERSION {
        return Err(format!(
            "partie au format {}, ce jeu lit jusqu'au format {SAVE_VERSION} : mettre le jeu à jour",
            file.version
        ));
    }
    Ok(file)
}
