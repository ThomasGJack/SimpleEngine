//! Moteur pour navigateur, déjà compilé : le même pour tous les jeux. Publier ne compile rien.

use std::path::{Path, PathBuf};

use crate::PublishError;

/// Fichiers du moteur qu'une page télécharge pour jouer, et leur rôle dans `jeu.js`.
pub(crate) const RUN_FILES: [(&str, &str); 3] = [
    ("se_page.js", "engine"),
    ("wasi.js", "wasi"),
    ("se_page.wasm.gz", "wasm"),
];
/// Le programme, près d'un tiers plus léger, pour un navigateur qui lit le brotli (`https` ou ce PC).
/// Facultatif : sans lui, tout le monde reçoit le `.gz`.
pub(crate) const LIGHTER: (&str, &str) = ("se_page.wasm.gz", "se_page.wasm.br");
/// Fichiers de la page elle-même.
pub(crate) const PAGE_FILES: [&str; 2] = ["jeu.js", "jeu.css"];
/// Modèles remplis pour chaque jeu.
pub(crate) const TEMPLATES: [&str; 3] = ["index.html", "cadre.html", "cadre.js"];

/// Moteur pour navigateur prêt à servir.
#[derive(Debug, Clone)]
pub struct Engine {
    dir: PathBuf,
    id: String,
}

impl Engine {
    /// Dossier écrit par `scripts/moteur-navigateur.sh`, ou livré avec l'installation.
    ///
    /// # Errors
    /// [`PublishError::NoEngine`] s'il manque un fichier.
    pub fn open(dir: &Path) -> Result<Self, PublishError> {
        let names = RUN_FILES.iter().map(|(name, _)| *name);
        let mut hashes = String::new();
        for name in names.chain(PAGE_FILES).chain(TEMPLATES) {
            let data = std::fs::read(dir.join(name))
                .map_err(|_| PublishError::NoEngine(dir.display().to_string()))?;
            hashes += &se_creator::sha256_hex(&data);
        }
        let mut id = se_creator::sha256_hex(hashes.as_bytes());
        id.truncate(16);
        Ok(Self {
            dir: dir.to_path_buf(),
            id,
        })
    }

    /// Cherche le moteur de l'installation `root`, puis celui compilé depuis les sources.
    ///
    /// # Errors
    /// [`PublishError::NoEngine`] si aucun n'est là.
    pub fn find(root: &Path) -> Result<Self, PublishError> {
        Self::open(&root.join("bin/runtime/navigateur"))
            .or_else(|_| Self::open(&root.join("target/moteur-navigateur")))
    }

    /// Empreinte : deux moteurs différents n'ont jamais la même.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Dossier des fichiers.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn text(&self, name: &str) -> Result<String, PublishError> {
        let path = self.dir.join(name);
        std::fs::read_to_string(&path).map_err(|e| PublishError::file(&path, e))
    }

    /// Tous les fichiers dont une page a besoin.
    pub(crate) fn served() -> impl Iterator<Item = &'static str> {
        RUN_FILES.iter().map(|(name, _)| *name)
    }
}
