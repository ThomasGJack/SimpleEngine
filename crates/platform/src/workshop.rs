//! Steam Workshop (Greffe) : publier un mod et lister les objets auxquels le joueur est
//! abonné. Sans Steam, un **Workshop local** (`<dossier local>/workshop/<id>/`) joue le même
//! rôle : le jeu, les tests et l'IA passent par la même API.
//!
//! Le Workshop ne fait que transporter les fichiers : c'est `se_mods` qui vérifie la
//! signature du mod avant de l'installer dans un profil.

use std::path::{Path, PathBuf};

use crate::{Platform, PlatformError, io_err};

/// Dossier du Workshop local, sous le dossier local de la plateforme.
pub const LOCAL_WORKSHOP_DIR: &str = "workshop";
/// Fiche d'un objet du Workshop local.
pub const LOCAL_ITEM_FILE: &str = "objet.toml";

/// Visibilité d'un objet publié.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WorkshopVisibility {
    /// Visible de tous.
    #[default]
    Public,
    /// Amis seulement.
    FriendsOnly,
    /// Caché (lien direct).
    Unlisted,
    /// Privé (l'auteur seulement).
    Private,
}

impl WorkshopVisibility {
    fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::FriendsOnly => "amis",
            Self::Unlisted => "non_liste",
            Self::Private => "prive",
        }
    }
}

/// Description d'un objet à publier.
#[derive(Debug, Clone, Default)]
pub struct WorkshopMeta {
    /// Titre.
    pub title: String,
    /// Description.
    pub description: String,
    /// Tags (catégories du jeu).
    pub tags: Vec<String>,
    /// Visibilité.
    pub visibility: WorkshopVisibility,
    /// Note de version.
    pub change_note: String,
}

/// Objet du Workshop installé sur la machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkshopItem {
    /// Identifiant publié.
    pub id: u64,
    /// Dossier où Steam (ou le Workshop local) a posé les fichiers.
    pub folder: PathBuf,
}

impl Platform {
    /// `true` si les objets viennent du vrai Steam Workshop (sinon : Workshop local).
    #[must_use]
    pub fn workshop_is_steam(&self) -> bool {
        self.is_steam()
    }

    /// Dossier du Workshop local.
    #[must_use]
    pub fn local_workshop_dir(&self) -> PathBuf {
        self.local_dir.join(LOCAL_WORKSHOP_DIR)
    }

    /// Objets du Workshop auxquels le joueur est abonné **et déjà téléchargés** (Steam), ou
    /// tous les objets du Workshop local. Triés par identifiant.
    #[must_use]
    pub fn workshop_items(&self) -> Vec<WorkshopItem> {
        #[cfg(feature = "steam")]
        if let crate::Backend::Steam(client) = &self.backend {
            let ugc = client.ugc();
            let mut items: Vec<WorkshopItem> = ugc
                .subscribed_items(false)
                .into_iter()
                .filter_map(|id| {
                    let info = ugc.item_install_info(id)?;
                    Some(WorkshopItem {
                        id: id.0,
                        folder: PathBuf::from(info.folder),
                    })
                })
                .collect();
            items.sort_by_key(|i| i.id);
            return items;
        }
        let dir = self.local_workshop_dir();
        let mut items: Vec<WorkshopItem> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.flatten()
                    .filter(|e| e.path().is_dir())
                    .filter_map(|e| {
                        let id = e.file_name().to_str()?.parse::<u64>().ok()?;
                        Some(WorkshopItem {
                            id,
                            folder: e.path(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        items.sort_by_key(|i| i.id);
        items
    }

    /// Publie le contenu de `content` (dossier qui contient l'archive `.semod`) sur le
    /// Workshop. `existing` met à jour un objet déjà publié. Renvoie l'identifiant publié.
    ///
    /// Avec Steam, l'appel attend la fin de l'envoi (2 minutes au plus) en traitant les
    /// événements Steam.
    ///
    /// # Errors
    /// Dossier vide ou absent, titre vide, Steam refuse (accord du Workshop non accepté,
    /// App sans Workshop), écriture locale impossible.
    pub fn workshop_publish(
        &self,
        content: &Path,
        meta: &WorkshopMeta,
        existing: Option<u64>,
    ) -> Result<u64, PlatformError> {
        if meta.title.trim().is_empty() {
            return Err(PlatformError::Steam(
                "Workshop : titre vide (donner le nom du mod)".to_owned(),
            ));
        }
        let files: Vec<_> = std::fs::read_dir(content)
            .map_err(|e| io_err(content, &e))?
            .flatten()
            .collect();
        if files.is_empty() {
            return Err(PlatformError::Steam(format!(
                "Workshop : dossier « {} » vide (y mettre l'archive .semod)",
                content.display()
            )));
        }
        #[cfg(feature = "steam")]
        if let crate::Backend::Steam(client) = &self.backend {
            return steam_publish(client, content, meta, existing);
        }
        self.local_publish(content, meta, existing)
    }

    fn local_publish(
        &self,
        content: &Path,
        meta: &WorkshopMeta,
        existing: Option<u64>,
    ) -> Result<u64, PlatformError> {
        let root = self.local_workshop_dir();
        let id = match existing {
            Some(id) => {
                if !root.join(id.to_string()).is_dir() {
                    let known: Vec<String> = self
                        .workshop_items()
                        .iter()
                        .map(|i| i.id.to_string())
                        .collect();
                    return Err(PlatformError::Steam(format!(
                        "Workshop local : objet {id} introuvable ; objets existants : {}",
                        if known.is_empty() {
                            "aucun".to_owned()
                        } else {
                            known.join(", ")
                        }
                    )));
                }
                id
            }
            None => self.workshop_items().last().map_or(1, |i| i.id + 1),
        };
        let dir = root.join(id.to_string());
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| io_err(&dir, &e))?;
        }
        copy_dir(content, &dir)?;
        let card = format!(
            "titre = {:?}\ndescription = {:?}\ntags = [{}]\nvisibilite = \"{}\"\nnote = {:?}\n",
            meta.title,
            meta.description,
            meta.tags
                .iter()
                .map(|t| format!("{t:?}"))
                .collect::<Vec<_>>()
                .join(", "),
            meta.visibility.as_str(),
            meta.change_note
        );
        let card_path = dir.join(LOCAL_ITEM_FILE);
        std::fs::write(&card_path, card).map_err(|e| io_err(&card_path, &e))?;
        Ok(id)
    }
}

fn copy_dir(from: &Path, to: &Path) -> Result<(), PlatformError> {
    std::fs::create_dir_all(to).map_err(|e| io_err(to, &e))?;
    for entry in std::fs::read_dir(from).map_err(|e| io_err(from, &e))? {
        let entry = entry.map_err(|e| io_err(from, &e))?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            std::fs::copy(&src, &dst).map_err(|e| io_err(&src, &e))?;
        }
    }
    Ok(())
}

#[cfg(feature = "steam")]
fn steam_publish(
    client: &steamworks::Client,
    content: &Path,
    meta: &WorkshopMeta,
    existing: Option<u64>,
) -> Result<u64, PlatformError> {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};
    use steamworks::{FileType, PublishedFileId, PublishedFileVisibility};

    const TIMEOUT: Duration = Duration::from_secs(120);
    let app = client.utils().app_id();
    let ugc = client.ugc();
    let wait = |rx: &mpsc::Receiver<_>, what: &str| {
        let start = Instant::now();
        loop {
            client.run_callbacks();
            if let Ok(v) = rx.try_recv() {
                return Ok(v);
            }
            if start.elapsed() > TIMEOUT {
                return Err(PlatformError::Steam(format!(
                    "Workshop : pas de réponse de Steam après {} s ({what})",
                    TIMEOUT.as_secs()
                )));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    };
    let id = match existing {
        Some(id) => PublishedFileId(id),
        None => {
            let (tx, rx) = mpsc::channel();
            ugc.create_item(app, FileType::Community, move |r| {
                let _ = tx.send(r);
            });
            let (id, legal) = wait(&rx, "création de l'objet")?
                .map_err(|e| PlatformError::Steam(format!("Workshop, création : {e}")))?;
            if legal {
                return Err(PlatformError::Steam(format!(
                    "Workshop : objet {} créé, mais l'accord du Workshop doit être accepté \
                     dans Steam avant qu'il soit visible",
                    id.0
                )));
            }
            id
        }
    };
    let visibility = match meta.visibility {
        WorkshopVisibility::Public => PublishedFileVisibility::Public,
        WorkshopVisibility::FriendsOnly => PublishedFileVisibility::FriendsOnly,
        WorkshopVisibility::Unlisted => PublishedFileVisibility::Unlisted,
        WorkshopVisibility::Private => PublishedFileVisibility::Private,
    };
    let (tx, rx) = mpsc::channel();
    let _watch = ugc
        .start_item_update(app, id)
        .title(&meta.title)
        .description(&meta.description)
        .tags(meta.tags.clone(), false)
        .visibility(visibility)
        .content_path(content)
        .submit(Some(&meta.change_note), move |r| {
            let _ = tx.send(r);
        });
    let (id, _) = wait(&rx, "envoi des fichiers")?
        .map_err(|e| PlatformError::Steam(format!("Workshop, envoi : {e}")))?;
    Ok(id.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PlatformConfig;

    #[test]
    fn local_workshop_publish_update_and_list() {
        let dir = std::env::temp_dir().join(format!("se_platform_ws_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (p, _) = Platform::init(&PlatformConfig {
            game: "test".to_owned(),
            steam_app_id: Some(480),
            require_steam: false,
            local_dir: Some(dir.join("local")),
        });
        assert!(!p.workshop_is_steam());
        let content = dir.join("contenu");
        std::fs::create_dir_all(&content).unwrap();
        let meta = WorkshopMeta {
            title: "Taxi jaune".to_owned(),
            ..WorkshopMeta::default()
        };
        assert!(p.workshop_publish(&content, &meta, None).is_err(), "vide");
        std::fs::write(content.join("taxi.semod"), b"zip").unwrap();
        assert_eq!(p.workshop_publish(&content, &meta, None).unwrap(), 1);
        assert_eq!(p.workshop_publish(&content, &meta, None).unwrap(), 2);
        assert_eq!(p.workshop_publish(&content, &meta, Some(1)).unwrap(), 1);
        let err = p.workshop_publish(&content, &meta, Some(9)).unwrap_err();
        assert!(err.to_string().contains("1, 2"), "{err}");
        let items = p.workshop_items();
        assert_eq!(items.iter().map(|i| i.id).collect::<Vec<_>>(), vec![1, 2]);
        assert!(items[0].folder.join("taxi.semod").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
