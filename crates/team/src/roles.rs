//! Rôles et permissions, projet par projet.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

/// Une action permise dans un projet. Gérer les comptes, les projets et le serveur n'en fait
/// pas partie : c'est réservé aux administrateurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// Voir le projet dans l'éditeur.
    View,
    /// Voir les images, vidéos et démos.
    Media,
    /// Jouer sur un serveur de test.
    Play,
    /// Signaler un bug.
    Report,
    /// Modifier et réserver.
    Edit,
    /// Lancer un serveur de test.
    TestServer,
    /// Publier une démo pour les testeurs.
    Demo,
    /// Libérer la réservation d'un autre.
    FreeLocks,
    /// Remettre tout le projet à une ancienne version.
    Restore,
    /// Ajouter, changer ou retirer quelqu'un.
    Members,
}

impl Permission {
    /// Toutes, dans l'ordre du panneau.
    pub const ALL: [Self; 10] = [
        Self::View,
        Self::Media,
        Self::Play,
        Self::Report,
        Self::Edit,
        Self::TestServer,
        Self::Demo,
        Self::FreeLocks,
        Self::Restore,
        Self::Members,
    ];

    /// Libellé affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::View => "Voir le projet dans l'éditeur",
            Self::Media => "Voir les images, vidéos et démos",
            Self::Play => "Jouer sur un serveur de test",
            Self::Report => "Signaler un bug",
            Self::Edit => "Modifier et réserver",
            Self::TestServer => "Lancer un serveur de test",
            Self::Demo => "Publier une démo pour les testeurs",
            Self::FreeLocks => "Libérer la réservation d'un autre",
            Self::Restore => "Remettre le projet à une ancienne version",
            Self::Members => "Gérer les membres du projet",
        }
    }
}

/// Un rôle : des permissions, et les fichiers sur lesquels porte la modification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Role {
    /// Nom affiché.
    pub name: String,
    /// Actions permises.
    pub permissions: BTreeSet<Permission>,
    /// Fichiers modifiables : dossier (`sons/`), type (`*.ogg`) ou fichier exact. Vide : tous.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<String>,
}

/// Identifiants et contenu des rôles fournis.
#[must_use]
pub fn builtin() -> Vec<(&'static str, Role)> {
    use Permission as P;
    let role = |name: &str, permissions: &[P]| Role {
        name: name.to_owned(),
        permissions: permissions.iter().copied().collect(),
        only: Vec::new(),
    };
    vec![
        ("chef_de_projet", role("Chef de projet", &P::ALL)),
        (
            "developpeur",
            role(
                "Développeur",
                &[P::View, P::Media, P::Play, P::Report, P::Edit],
            ),
        ),
        ("testeur", role("Testeur", &[P::Media, P::Play, P::Report])),
        ("lecteur", role("Lecteur", &[P::View, P::Media])),
    ]
}

/// Met un chemin de projet sous sa forme unique (`/`, sans `.` ni dossier vide) ; `None` s'il
/// sort du projet.
#[must_use]
pub fn clean_path(path: &str) -> Option<String> {
    let path = path.replace('\\', "/");
    if path.starts_with('/') || path.contains(':') || path.contains('\0') {
        return None;
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            p => parts.push(p),
        }
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

impl Role {
    /// `true` si le rôle permet de modifier le fichier `path` du projet.
    #[must_use]
    pub fn can_edit(&self, path: &str) -> bool {
        self.permissions.contains(&Permission::Edit)
            && clean_path(path).is_some_and(|p| {
                self.only.is_empty() || self.only.iter().any(|rule| matches(rule, &p))
            })
    }

    /// `true` si `self` donne au moins tout ce que donne `other` : on ne peut pas donner à
    /// quelqu'un plus de droits qu'on n'en a.
    #[must_use]
    pub fn covers(&self, other: &Self) -> bool {
        other.permissions.is_subset(&self.permissions)
            && (self.only.is_empty()
                || !other.permissions.contains(&Permission::Edit)
                || (!other.only.is_empty() && other.only.iter().all(|r| self.only.contains(r))))
    }

    /// Vérifie le nom, les permissions et les règles de fichiers.
    ///
    /// # Errors
    /// Message qui dit quoi corriger.
    pub fn check(&self) -> Result<(), String> {
        let n = self.name.trim().chars().count();
        if !(2..=32).contains(&n) {
            return Err("le nom d'un rôle fait de 2 à 32 caractères".to_owned());
        }
        if self.permissions.is_empty() {
            return Err("un rôle doit permettre au moins une action".to_owned());
        }
        if self.only.len() > 64 {
            return Err("64 règles de fichiers au plus par rôle".to_owned());
        }
        for rule in &self.only {
            let body = rule.strip_prefix("*.").unwrap_or(rule);
            if clean_path(body).is_none() || body.contains('*') || rule.len() > 200 {
                return Err(format!(
                    "règle de fichiers « {rule} » refusée ; exemples : sons/ (un dossier), \
                     *.ogg (un type), scripts/porte.luau (un fichier)"
                ));
            }
        }
        Ok(())
    }
}

/// Les règles ne distinguent pas les majuscules : sous Windows, `Sons/` et `sons/` sont le
/// même dossier.
fn matches(rule: &str, path: &str) -> bool {
    let (rule, path) = (rule.to_lowercase(), path.to_lowercase());
    if let Some(ext) = rule.strip_prefix("*.") {
        return path
            .rsplit('/')
            .next()
            .and_then(|name| name.strip_suffix(ext))
            .is_some_and(|stem| stem.ends_with('.') && stem.len() > 1);
    }
    let Some(clean) = clean_path(&rule) else {
        return false;
    };
    if rule.ends_with('/') {
        path.strip_prefix(&clean)
            .is_some_and(|r| r.starts_with('/'))
    } else {
        path == clean
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sound() -> Role {
        Role {
            name: "Son".into(),
            permissions: [Permission::View, Permission::Edit].into(),
            only: vec!["*.ogg".into(), "assets/audio/".into()],
        }
    }

    #[test]
    fn un_role_limite_ne_sort_pas_de_ses_fichiers() {
        let r = sound();
        for ok in [
            "pas.ogg",
            "a/b/PAS.OGG",
            "assets/audio/x.wav",
            "assets\\Audio\\x.wav",
        ] {
            assert!(r.can_edit(ok), "{ok}");
        }
        for no in [
            "main.luau",
            "assets/audio",
            "assets/audiox/x.wav",
            "assets/audio/../main.luau",
            "../pas.ogg",
            "/etc/pas.ogg",
            "C:/pas.ogg",
            "pas.ogg.luau",
            ".ogg",
            "",
        ] {
            assert!(!r.can_edit(no), "{no}");
        }
    }

    #[test]
    fn on_ne_donne_pas_plus_que_ses_droits() {
        let builtin = builtin();
        let chief = &builtin[0].1;
        let dev = &builtin[1].1;
        assert!(chief.covers(dev) && !dev.covers(chief));
        assert!(dev.covers(&sound()), "limité ⊂ complet");
        assert!(!sound().covers(dev), "complet ⊄ limité");
        let mut only_view = sound();
        only_view.only.clear();
        only_view.permissions = [Permission::View].into();
        assert!(sound().covers(&only_view));
    }

    #[test]
    fn regles_de_fichiers_verifiees() {
        let mut r = sound();
        assert!(r.check().is_ok());
        for bad in ["../x/", "*", "a/*/b", "/etc/", ""] {
            r.only = vec![bad.into()];
            assert!(r.check().is_err(), "{bad}");
        }
    }
}
