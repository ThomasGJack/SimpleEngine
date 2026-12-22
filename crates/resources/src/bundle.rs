//! Paquets de scripts envoyés du serveur aux clients, et leur application côté client.
//!
//! Le transport (réseau de jeu) sérialise [`ResourceBundle`] en JSON ; ce module ne dépend
//! d'aucun réseau.

use std::collections::BTreeSet;
use std::path::PathBuf;

use se_script::ScriptHost;
use serde::{Deserialize, Serialize};

use crate::error::io;
use crate::manifest::check_script_path;
use crate::{
    RESOURCE_EXTENSION, ResourceError, ResourceManager, ResourceManifest, RestartReport, Side,
    is_valid_resource_name,
};

/// Un script d'un paquet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BundleFile {
    /// Chemin relatif à la ressource (`client/hud.luau`, `shared/config.luau`).
    pub path: String,
    /// Code Luau.
    pub source: String,
}

/// Scripts client + partagés d'une ressource, ou ordre d'arrêt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceBundle {
    /// Ressource.
    pub resource: String,
    /// Numéro croissant côté serveur (ordre d'application).
    pub revision: u64,
    /// `true` : la ressource est arrêtée, le client décharge ses scripts.
    pub stopped: bool,
    /// Manifeste `.seres` (TOML).
    pub manifest: String,
    /// Scripts `client/` et `shared/`.
    pub files: Vec<BundleFile>,
}

impl ResourceBundle {
    /// Ordre d'arrêt de `resource`.
    #[must_use]
    pub fn stopped(resource: &str, revision: u64) -> Self {
        Self {
            resource: resource.to_owned(),
            revision,
            stopped: true,
            manifest: String::new(),
            files: Vec::new(),
        }
    }

    /// Taille approximative en octets (scripts + manifeste).
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.manifest.len()
            + self
                .files
                .iter()
                .map(|f| f.path.len() + f.source.len())
                .sum::<usize>()
    }
}

/// Ressources d'un client : cache local des scripts reçus + gestionnaire côté client.
pub struct ClientResources {
    manager: ResourceManager,
    applied: u64,
}

impl ClientResources {
    /// Cache des scripts reçus dans `cache_dir` (créé si besoin). Le [`ScriptHost`] du
    /// client doit utiliser ce même dossier ; appelez [`Self::install_filter`].
    ///
    /// # Errors
    /// [`ResourceError::Io`].
    pub fn new(cache_dir: impl Into<PathBuf>) -> Result<Self, ResourceError> {
        Ok(Self {
            manager: ResourceManager::scan(cache_dir, Side::Client)?,
            applied: 0,
        })
    }

    /// Gestionnaire côté client (liste, état).
    #[must_use]
    pub fn manager(&self) -> &ResourceManager {
        &self.manager
    }

    /// Paquets appliqués depuis la création.
    #[must_use]
    pub fn applied(&self) -> u64 {
        self.applied
    }

    /// Filtre de l'hôte de scripts du client (refuse `server/`).
    pub fn install_filter(&self, host: &mut ScriptHost) {
        self.manager.install_filter(host);
    }

    /// Applique un paquet reçu du serveur : écrit les scripts dans le cache, supprime ceux
    /// qui ont disparu, puis démarre ou redémarre la ressource à chaud (sans toucher au
    /// monde ECS). Un paquet d'arrêt décharge ses scripts.
    ///
    /// # Errors
    /// Paquet invalide (nom, chemin hors `client/`/`shared/`, manifeste), écriture
    /// impossible.
    pub fn apply(
        &mut self,
        bundle: &ResourceBundle,
        host: &mut ScriptHost,
    ) -> Result<RestartReport, ResourceError> {
        let name = bundle.resource.as_str();
        if !is_valid_resource_name(name) {
            return Err(ResourceError::Invalid(format!(
                "paquet refusé : nom de ressource « {name} » invalide"
            )));
        }
        if bundle.stopped {
            if self.manager.state(name).is_some() {
                self.manager.stop(name, host)?;
            }
            self.applied += 1;
            let mut report = RestartReport {
                resource: name.to_owned(),
                reloaded: Vec::new(),
                unloaded: Vec::new(),
                errors: Vec::new(),
                started_dependencies: Vec::new(),
                broadcast: false,
            };
            report.unloaded.push(format!("{name}/"));
            return Ok(report);
        }
        let manifest = ResourceManifest::from_toml(&bundle.manifest, name)?;
        if manifest.name != name {
            return Err(ResourceError::Invalid(format!(
                "paquet refusé : manifeste de « {} » pour la ressource « {name} »",
                manifest.name
            )));
        }
        for file in &bundle.files {
            let folder = file.path.split('/').next().unwrap_or_default();
            if folder != "client" && folder != "shared" {
                return Err(ResourceError::Invalid(format!(
                    "paquet refusé : « {} » hors de client/ et shared/",
                    file.path
                )));
            }
            check_script_path(&file.path, folder).map_err(ResourceError::Invalid)?;
        }
        let dir = self.manager.root().join(name);
        let wanted: BTreeSet<&str> = bundle.files.iter().map(|f| f.path.as_str()).collect();
        // Supprime les scripts qui ne sont plus dans le paquet.
        let mut existing = Vec::new();
        for folder in ["client", "shared"] {
            collect(&dir, &dir.join(folder), &mut existing);
        }
        for old in existing {
            if !wanted.contains(old.as_str()) {
                let path = dir.join(&old);
                std::fs::remove_file(&path).map_err(|e| io(&path, &e))?;
            }
        }
        for file in &bundle.files {
            let path = dir.join(&file.path);
            if std::fs::read_to_string(&path).is_ok_and(|s| s == file.source) {
                continue;
            }
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| io(parent, &e))?;
            }
            std::fs::write(&path, &file.source).map_err(|e| io(&path, &e))?;
        }
        // Une ressource sans script client n'envoie que son manifeste.
        std::fs::create_dir_all(&dir).map_err(|e| io(&dir, &e))?;
        let manifest_path = dir.join(format!("{name}.{RESOURCE_EXTENSION}"));
        std::fs::write(&manifest_path, &bundle.manifest).map_err(|e| io(&manifest_path, &e))?;
        self.applied += 1;
        self.manager.restart(name, host)
    }
}

fn collect(base: &std::path::Path, dir: &std::path::Path, out: &mut Vec<String>) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for path in read.filter_map(|e| e.ok().map(|e| e.path())) {
        if path.is_dir() {
            collect(base, &path, out);
        } else if path.extension().is_some_and(|e| e == "luau")
            && let Ok(rel) = path.strip_prefix(base)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}
