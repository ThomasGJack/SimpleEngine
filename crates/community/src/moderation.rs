//! Modération : bannissements et signalements de joueurs (`moderation.json`, versionné).
//!
//! Le serveur relit le fichier quand il change ([`ModerationWatcher`]) : un bannissement
//! écrit par l'IA (outil MCP `ban_player`) ou par un modérateur s'applique à la connexion
//! suivante et expulse le joueur s'il est en ligne.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use crate::error::{CommunityError, check_version, load_json, save_json};

/// Version actuelle du fichier de modération.
pub const MODERATION_VERSION: u32 = 1;
/// Nom de fichier conventionnel.
pub const MODERATION_FILE: &str = "moderation.json";

/// Un bannissement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ban {
    /// Nom du joueur (comparé sans tenir compte de la casse).
    pub player: String,
    /// Raison affichée au joueur.
    pub reason: String,
    /// Auteur (modérateur, « ia:claude »…).
    #[serde(default)]
    pub by: String,
    /// Date (secondes Unix).
    #[serde(default)]
    pub at: u64,
    /// Fin (secondes Unix) ; absent = définitif.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

/// État d'un signalement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    /// À traiter.
    #[default]
    Open,
    /// Traité, sanction prise.
    Actioned,
    /// Classé sans suite.
    Dismissed,
}

/// Signalement d'un joueur par un autre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Numéro unique.
    pub id: u64,
    /// Auteur du signalement.
    pub reporter: String,
    /// Joueur signalé.
    pub target: String,
    /// Motif.
    pub reason: String,
    /// Date (secondes Unix).
    #[serde(default)]
    pub at: u64,
    /// État.
    #[serde(default)]
    pub status: ReportStatus,
}

/// Contenu de `moderation.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModerationList {
    /// Version ([`MODERATION_VERSION`]).
    pub version: u32,
    /// Bannissements.
    #[serde(default)]
    pub bans: Vec<Ban>,
    /// Signalements.
    #[serde(default)]
    pub reports: Vec<Report>,
}

impl Default for ModerationList {
    fn default() -> Self {
        Self {
            version: MODERATION_VERSION,
            bans: Vec::new(),
            reports: Vec::new(),
        }
    }
}

impl ModerationList {
    /// Lit le fichier (liste vide s'il n'existe pas).
    ///
    /// # Errors
    /// Fichier illisible, JSON invalide, version non gérée.
    pub fn load(path: &Path) -> Result<Self, CommunityError> {
        let list: Self = load_json(path)?;
        check_version(path, list.version, MODERATION_VERSION)?;
        Ok(list)
    }

    /// Écrit le fichier.
    ///
    /// # Errors
    /// Écriture impossible.
    pub fn save(&self, path: &Path) -> Result<(), CommunityError> {
        save_json(path, self)
    }

    /// Bannissement actif de `player` à l'instant `now`.
    #[must_use]
    pub fn active_ban(&self, player: &str, now: u64) -> Option<&Ban> {
        let player = player.trim();
        self.bans.iter().find(|b| {
            b.player.eq_ignore_ascii_case(player) && b.until.is_none_or(|until| now < until)
        })
    }

    /// Message de refus pour `player`, s'il est banni.
    #[must_use]
    pub fn refusal(&self, player: &str, now: u64) -> Option<String> {
        self.active_ban(player, now).map(|b| match b.until {
            Some(until) => format!(
                "Tu es banni de ce serveur jusqu'à {until} (encore {} min) : {}",
                until.saturating_sub(now).div_ceil(60),
                b.reason
            ),
            None => format!("Tu es banni définitivement de ce serveur : {}", b.reason),
        })
    }

    /// Bannit `player` (remplace un bannissement existant du même joueur).
    pub fn ban(&mut self, ban: Ban) {
        self.bans
            .retain(|b| !b.player.eq_ignore_ascii_case(&ban.player));
        self.bans.push(ban);
    }

    /// Lève le bannissement de `player`. Renvoie `true` s'il y en avait un.
    pub fn unban(&mut self, player: &str) -> bool {
        let before = self.bans.len();
        self.bans.retain(|b| !b.player.eq_ignore_ascii_case(player));
        before != self.bans.len()
    }

    /// Ajoute un signalement ; renvoie son numéro.
    pub fn report(&mut self, reporter: &str, target: &str, reason: &str, at: u64) -> u64 {
        let id = self.reports.iter().map(|r| r.id).max().unwrap_or(0) + 1;
        self.reports.push(Report {
            id,
            reporter: reporter.into(),
            target: target.into(),
            reason: reason.into(),
            at,
            status: ReportStatus::Open,
        });
        id
    }

    /// Change l'état d'un signalement.
    ///
    /// # Errors
    /// Numéro inconnu (la liste des numéros existants est donnée).
    pub fn set_report_status(
        &mut self,
        id: u64,
        status: ReportStatus,
    ) -> Result<(), CommunityError> {
        let ids: Vec<String> = self.reports.iter().map(|r| r.id.to_string()).collect();
        let report = self
            .reports
            .iter_mut()
            .find(|r| r.id == id)
            .ok_or_else(|| {
                CommunityError::Invalid(format!(
                    "signalement {id} introuvable ; signalements existants : {}",
                    if ids.is_empty() {
                        "aucun".into()
                    } else {
                        ids.join(", ")
                    }
                ))
            })?;
        report.status = status;
        Ok(())
    }
}

/// Relit `moderation.json` quand sa date de modification change.
#[derive(Debug)]
pub struct ModerationWatcher {
    path: PathBuf,
    stamp: Option<SystemTime>,
    list: ModerationList,
    last_error: Option<String>,
}

impl ModerationWatcher {
    /// Surveille `path` (le fichier peut ne pas exister encore).
    ///
    /// # Errors
    /// Fichier présent mais invalide.
    pub fn new(path: impl Into<PathBuf>) -> Result<Self, CommunityError> {
        let path = path.into();
        let list = ModerationList::load(&path)?;
        let stamp = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        Ok(Self {
            path,
            stamp,
            list,
            last_error: None,
        })
    }

    /// Relit le fichier s'il a changé. Renvoie `true` si la liste a été remplacée. Un fichier
    /// devenu invalide garde l'ancienne liste (erreur dans [`ModerationWatcher::last_error`]).
    pub fn poll(&mut self) -> bool {
        let stamp = std::fs::metadata(&self.path)
            .and_then(|m| m.modified())
            .ok();
        if stamp == self.stamp {
            return false;
        }
        self.stamp = stamp;
        match ModerationList::load(&self.path) {
            Ok(list) => {
                self.list = list;
                self.last_error = None;
                true
            }
            Err(e) => {
                self.last_error = Some(e.to_string());
                false
            }
        }
    }

    /// Liste actuelle.
    #[must_use]
    pub fn list(&self) -> &ModerationList {
        &self.list
    }

    /// Dernière erreur de lecture.
    #[must_use]
    pub fn last_error(&self) -> Option<&str> {
        self.last_error.as_deref()
    }

    /// Fichier surveillé.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bans_and_reports() {
        let mut list = ModerationList::default();
        list.ban(Ban {
            player: "Troll".into(),
            reason: "insultes".into(),
            by: "ia".into(),
            at: 0,
            until: Some(600),
        });
        assert!(list.refusal("troll", 10).unwrap().contains("insultes"));
        assert!(list.refusal("troll", 600).is_none());
        assert!(list.refusal("Alice", 10).is_none());
        let id = list.report("Alice", "Troll", "spam", 5);
        assert_eq!(id, 1);
        list.set_report_status(1, ReportStatus::Actioned).unwrap();
        let err = list
            .set_report_status(7, ReportStatus::Open)
            .unwrap_err()
            .to_string();
        assert!(err.contains("existants : 1"), "{err}");
        assert!(list.unban("TROLL"));
    }
}
