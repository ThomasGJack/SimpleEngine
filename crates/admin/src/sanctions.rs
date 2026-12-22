//! Bans et mutes : durée, raison, auteur. Fichier `sanctions.json` (versionné), réécrit à
//! chaque changement pour survivre aux redémarrages.
//!
//! Un ban vise un **nom** et, si on le connaît, un **jeton de session** : changer de nom
//! avec le même jeton ne suffit pas à revenir.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::AdminError;

/// Version du fichier `sanctions.json`.
pub const SANCTIONS_VERSION: u32 = 1;

/// Type de sanction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SanctionKind {
    /// Interdit de connexion.
    Ban,
    /// Ne peut plus écrire dans le chat ni parler au micro.
    Mute,
}

/// Une sanction en cours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sanction {
    /// Numéro unique.
    pub id: u64,
    /// Type.
    pub kind: SanctionKind,
    /// Nom du joueur visé.
    pub player: String,
    /// Jeton de session du joueur, s'il était connu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    /// Raison (montrée au joueur).
    pub reason: String,
    /// Auteur (administrateur, `mcp:<client>`, `anticheat`…).
    pub by: String,
    /// Début (secondes Unix).
    pub at: i64,
    /// Fin (secondes Unix) ; `None` = définitive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<i64>,
}

impl Sanction {
    /// `true` si la sanction est encore active à `now`.
    #[must_use]
    pub fn active(&self, now: i64) -> bool {
        self.until.is_none_or(|u| now < u)
    }

    /// Texte pour le joueur (« banni jusqu'au … : raison »).
    #[must_use]
    pub fn message(&self, now: i64) -> String {
        let what = match self.kind {
            SanctionKind::Ban => "Tu es banni de ce serveur",
            SanctionKind::Mute => "Tu ne peux plus écrire ni parler",
        };
        match self.until {
            None => format!("{what} définitivement : {}", self.reason),
            Some(u) => format!(
                "{what} encore {} : {}",
                human_duration(u.saturating_sub(now)),
                self.reason
            ),
        }
    }
}

/// Durée lisible (« 2 h 5 min », « 40 s »).
#[must_use]
pub fn human_duration(seconds: i64) -> String {
    let s = seconds.max(0);
    let (d, h, m) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60);
    if d > 0 {
        format!("{d} j {h} h")
    } else if h > 0 {
        format!("{h} h {m} min")
    } else if m > 0 {
        format!("{m} min")
    } else {
        format!("{s} s")
    }
}

#[derive(Serialize, Deserialize)]
struct SanctionsFile {
    version: u32,
    next_id: u64,
    sanctions: Vec<Sanction>,
}

/// Liste des sanctions, éventuellement liée à un fichier.
#[derive(Debug, Default)]
pub struct Sanctions {
    path: Option<PathBuf>,
    next_id: u64,
    list: Vec<Sanction>,
}

impl Sanctions {
    /// Toutes les sanctions d'un joueur, en cours ou non (export RGPD, phase 41).
    #[must_use]
    pub fn of_player(&self, player: &str) -> Vec<&Sanction> {
        self.list
            .iter()
            .filter(|s| s.player.eq_ignore_ascii_case(player))
            .collect()
    }

    /// Remplace le nom d'un joueur par un pseudonyme (effacement RGPD, phase 41) : les bans
    /// restent appliqués par jeton. Renvoie le nombre de sanctions modifiées.
    ///
    /// # Errors
    /// Écriture de `sanctions.json` impossible.
    pub fn pseudonymize(&mut self, player: &str, pseudonym: &str) -> Result<usize, AdminError> {
        let mut n = 0;
        for s in &mut self.list {
            if s.player.eq_ignore_ascii_case(player) {
                s.player = pseudonym.to_owned();
                s.reason = format!("{} (compte effacé)", s.reason);
                n += 1;
            }
        }
        if n > 0 {
            self.save()?;
        }
        Ok(n)
    }

    /// Sanctions en mémoire seulement (tests).
    #[must_use]
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// Lit `path` (absent = liste vide) ; chaque changement y sera réécrit.
    ///
    /// # Errors
    /// Fichier illisible ou invalide.
    pub fn open(path: &Path) -> Result<Self, AdminError> {
        let mut out = Self {
            path: Some(path.to_path_buf()),
            next_id: 1,
            list: Vec::new(),
        };
        match std::fs::read_to_string(path) {
            Ok(text) => {
                let file: SanctionsFile =
                    serde_json::from_str(&text).map_err(|e| AdminError::Config {
                        path: path.display().to_string(),
                        reason: e.to_string(),
                    })?;
                if file.version != SANCTIONS_VERSION {
                    return Err(AdminError::Config {
                        path: path.display().to_string(),
                        reason: format!(
                            "version {} non gérée (attendue : {SANCTIONS_VERSION})",
                            file.version
                        ),
                    });
                }
                out.next_id = file.next_id.max(1);
                out.list = file.sanctions;
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(AdminError::io(path, &e)),
        }
        Ok(out)
    }

    fn save(&self) -> Result<(), AdminError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| AdminError::io(dir, &e))?;
        }
        let file = SanctionsFile {
            version: SANCTIONS_VERSION,
            next_id: self.next_id,
            sanctions: self.list.clone(),
        };
        let text =
            serde_json::to_string_pretty(&file).map_err(|e| AdminError::Invalid(e.to_string()))?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, text).map_err(|e| AdminError::io(&tmp, &e))?;
        std::fs::rename(&tmp, path).map_err(|e| AdminError::io(path, &e))
    }

    /// Ajoute une sanction (remplace une sanction du même type sur le même joueur).
    ///
    /// # Errors
    /// Écriture du fichier impossible.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        kind: SanctionKind,
        player: &str,
        token: Option<String>,
        reason: &str,
        by: &str,
        now: i64,
        seconds: Option<i64>,
    ) -> Result<Sanction, AdminError> {
        self.list
            .retain(|s| !(s.kind == kind && s.player.eq_ignore_ascii_case(player)));
        let sanction = Sanction {
            id: self.next_id.max(1),
            kind,
            player: player.to_owned(),
            token,
            reason: if reason.trim().is_empty() {
                "aucune raison donnée".to_owned()
            } else {
                reason.trim().to_owned()
            },
            by: by.to_owned(),
            at: now,
            until: seconds.map(|s| now + s.max(1)),
        };
        self.next_id = sanction.id + 1;
        self.list.push(sanction.clone());
        self.save()?;
        Ok(sanction)
    }

    /// Retire la sanction `kind` d'un joueur. Renvoie `true` s'il y en avait une.
    ///
    /// # Errors
    /// Écriture du fichier impossible.
    pub fn remove(&mut self, kind: SanctionKind, player: &str) -> Result<bool, AdminError> {
        let before = self.list.len();
        self.list
            .retain(|s| !(s.kind == kind && s.player.eq_ignore_ascii_case(player)));
        let removed = self.list.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    /// Retire les sanctions expirées. Renvoie leur nombre.
    pub fn expire(&mut self, now: i64) -> usize {
        let before = self.list.len();
        self.list.retain(|s| s.active(now));
        let n = before - self.list.len();
        if n > 0 {
            let _ = self.save();
        }
        n
    }

    /// Ban actif qui vise ce nom ou ce jeton.
    #[must_use]
    pub fn ban_of(&self, name: &str, token: Option<&str>, now: i64) -> Option<&Sanction> {
        self.find(SanctionKind::Ban, name, token, now)
    }

    /// Mute actif qui vise ce nom ou ce jeton.
    #[must_use]
    pub fn mute_of(&self, name: &str, token: Option<&str>, now: i64) -> Option<&Sanction> {
        self.find(SanctionKind::Mute, name, token, now)
    }

    fn find(
        &self,
        kind: SanctionKind,
        name: &str,
        token: Option<&str>,
        now: i64,
    ) -> Option<&Sanction> {
        self.list.iter().find(|s| {
            s.kind == kind
                && s.active(now)
                && (s.player.eq_ignore_ascii_case(name)
                    || (token.is_some() && s.token.as_deref() == token))
        })
    }

    /// Toutes les sanctions actives à `now`.
    #[must_use]
    pub fn active(&self, now: i64) -> Vec<&Sanction> {
        self.list.iter().filter(|s| s.active(now)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ban_by_name_or_token_and_expiry() {
        let mut s = Sanctions::in_memory();
        s.add(
            SanctionKind::Ban,
            "Tricheur",
            Some("abc".into()),
            "vitesse",
            "ia",
            100,
            Some(60),
        )
        .unwrap();
        assert!(s.ban_of("tricheur", None, 120).is_some());
        assert!(s.ban_of("autre_nom", Some("abc"), 120).is_some());
        assert!(s.ban_of("autre_nom", Some("zzz"), 120).is_none());
        assert!(s.mute_of("Tricheur", None, 120).is_none());
        let msg = s.ban_of("Tricheur", None, 130).unwrap().message(130);
        assert!(
            msg.contains("encore 30 s") && msg.contains("vitesse"),
            "{msg}"
        );
        assert!(s.ban_of("Tricheur", None, 161).is_none());
        assert_eq!(s.expire(161), 1);
    }

    #[test]
    fn file_round_trip() {
        let dir = std::env::temp_dir().join(format!("se_admin_sanctions_{}", std::process::id()));
        let path = dir.join("sanctions.json");
        let _ = std::fs::remove_file(&path);
        let mut s = Sanctions::open(&path).unwrap();
        s.add(SanctionKind::Mute, "Bavard", None, "spam", "modo", 0, None)
            .unwrap();
        let s2 = Sanctions::open(&path).unwrap();
        assert!(s2.mute_of("bavard", None, 1_000_000).is_some());
        assert!(
            std::fs::read_to_string(&path)
                .unwrap()
                .contains("\"version\": 1")
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
