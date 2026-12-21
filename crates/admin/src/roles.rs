//! Rôles et permissions d'administration.
//!
//! Rôles intégrés : `owner` (tout), `admin` (tout sauf gérer les rôles), `moderator`
//! (kick, mute, annonces, lecture), `support` (lecture seule). `admin.toml` peut en ajouter.

use serde::{Deserialize, Serialize};

/// Une action d'administration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum AdminPermission {
    /// Voir joueurs, sanctions, historique, métriques, alertes.
    View,
    /// Expulser.
    Kick,
    /// Bannir / débannir.
    Ban,
    /// Rendre muet / rendre la parole.
    Mute,
    /// Restaurer l'état passé d'un joueur.
    Rollback,
    /// Annonce à tous les joueurs.
    Announce,
    /// Donner un rôle à quelqu'un.
    ManageRoles,
    /// Exporter / supprimer les données d'un joueur (RGPD, phase 41).
    Privacy,
    /// Émettre des jetons de connexion du mode sécurisé (service de connexion du jeu,
    /// joueurs navigateur, phase 38).
    Connect,
}

impl AdminPermission {
    /// Toutes les permissions.
    pub const ALL: [Self; 9] = [
        Self::View,
        Self::Kick,
        Self::Ban,
        Self::Mute,
        Self::Rollback,
        Self::Announce,
        Self::ManageRoles,
        Self::Privacy,
        Self::Connect,
    ];

    /// Nom dans les fichiers (`kick`, `ban`…).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Kick => "kick",
            Self::Ban => "ban",
            Self::Mute => "mute",
            Self::Rollback => "rollback",
            Self::Announce => "announce",
            Self::ManageRoles => "manage_roles",
            Self::Privacy => "privacy",
            Self::Connect => "connect",
        }
    }
}

/// Un rôle : nom + permissions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    /// Nom (`owner`, `admin`, `moderator`…).
    pub name: String,
    /// Permissions accordées.
    pub permissions: Vec<AdminPermission>,
}

impl Role {
    /// Rôles intégrés.
    #[must_use]
    pub fn builtin() -> Vec<Self> {
        use AdminPermission as P;
        let role = |name: &str, permissions: &[P]| Self {
            name: name.to_owned(),
            permissions: permissions.to_vec(),
        };
        vec![
            role("owner", &P::ALL),
            role(
                "admin",
                &[P::View, P::Kick, P::Ban, P::Mute, P::Rollback, P::Announce],
            ),
            role("moderator", &[P::View, P::Kick, P::Mute, P::Announce]),
            role("support", &[P::View]),
            // Service de connexion du jeu : ne fait qu'émettre des jetons.
            role("login", &[P::Connect]),
        ]
    }

    /// `true` si le rôle donne `permission`.
    #[must_use]
    pub fn allows(&self, permission: AdminPermission) -> bool {
        self.permissions.contains(&permission)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_roles() {
        let roles = Role::builtin();
        let moderator = roles.iter().find(|r| r.name == "moderator").unwrap();
        assert!(moderator.allows(AdminPermission::Kick));
        assert!(!moderator.allows(AdminPermission::Ban));
        assert!(roles[0].allows(AdminPermission::ManageRoles));
    }
}
