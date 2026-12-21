//! Phase 102 : cache de bytecode Luau.
//!
//! Compiler un script Luau coûte bien plus cher que charger son bytecode. Le cache garde
//! le bytecode de chaque source déjà compilée, en mémoire et, si on lui donne un dossier,
//! sur le disque : un rechargement qui revient à un texte déjà vu, un `restart` de
//! ressource ou un redémarrage du serveur ne recompilent plus rien.
//!
//! La clé est le SHA-256 du texte et des réglages du compilateur (niveaux d'optimisation,
//! de débogage et de couverture) et de la version de Luau : changer un seul de ces éléments
//! donne une autre entrée. Le nom du script n'en fait pas partie (Luau le reçoit au
//! chargement), si bien que deux fichiers identiques partagent leur bytecode.
//!
//! Sécurité : Luau ne vérifie pas le bytecode qu'il charge. Le dossier du cache doit donc
//! appartenir au moteur (dossier de cache de l'utilisateur), jamais à un mod ni à un
//! contenu téléchargé. Chaque fichier porte sa clé ; un fichier dont l'en-tête ne
//! correspond pas est ignoré et recompilé.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mlua::chunk::Compiler;
use serde::Serialize;
use sha2::{Digest, Sha256};

/// Version de Luau embarquée (change la clé quand `mlua` met Luau à jour).
pub const LUAU_VERSION: &str = "luau-0.12/mlua-sys-0.14";
/// Niveau d'optimisation du compilateur Luau pour les scripts normaux (2 = inlining,
/// déroulage de boucles ; le niveau 1 par défaut de Luau garde plus d'informations de
/// débogage). Les scripts en mode débogage ou tracés restent au niveau 1.
pub const OPTIMIZATION_LEVEL: u8 = 2;
/// En-tête des fichiers du cache disque.
const MAGIC: &[u8; 8] = b"SELUAUC1";
/// Extension des fichiers du cache disque.
pub const BYTECODE_EXTENSION: &str = "luauc";

/// Réglages de compilation qui changent le bytecode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CompileOptions {
    /// Niveau d'optimisation (0 à 2).
    pub optimization: u8,
    /// Niveau de couverture (0 = aucune, 2 = par ligne, pour la trace de la phase 44).
    pub coverage: u8,
}

impl Default for CompileOptions {
    fn default() -> Self {
        Self {
            optimization: OPTIMIZATION_LEVEL,
            coverage: 0,
        }
    }
}

impl CompileOptions {
    fn compiler(self) -> Compiler {
        Compiler::new()
            .set_optimization_level(self.optimization)
            .set_coverage_level(self.coverage)
    }
}

/// Clé du cache : SHA-256 du texte, des réglages et de la version de Luau.
pub type BytecodeKey = [u8; 32];

/// Calcule la clé d'une source compilée avec ces réglages.
#[must_use]
pub fn bytecode_key(source: &str, options: CompileOptions) -> BytecodeKey {
    let mut h = Sha256::new();
    h.update(LUAU_VERSION.as_bytes());
    h.update([0, options.optimization, options.coverage, 0]);
    h.update(source.as_bytes());
    h.finalize().into()
}

fn hex(key: &BytecodeKey) -> String {
    use std::fmt::Write as _;
    key.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Compteurs du cache (outil MCP, éditeur, banc).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct BytecodeStats {
    /// Entrées en mémoire.
    pub entries: usize,
    /// Octets de bytecode en mémoire.
    pub bytes: usize,
    /// Sources trouvées en mémoire.
    pub memory_hits: u64,
    /// Sources trouvées sur le disque.
    pub disk_hits: u64,
    /// Sources compilées.
    pub compiled: u64,
    /// Fichiers du disque ignorés (en-tête faux, illisibles).
    pub disk_rejected: u64,
}

/// Cache de bytecode Luau (mémoire + disque optionnel).
#[derive(Debug, Default)]
pub struct BytecodeCache {
    entries: HashMap<BytecodeKey, Arc<[u8]>>,
    dir: Option<PathBuf>,
    stats: BytecodeStats,
}

impl BytecodeCache {
    /// Cache en mémoire seulement.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Range aussi le bytecode dans `dir` (créé au besoin). Le dossier doit appartenir au
    /// moteur : voir la note de sécurité du module.
    pub fn set_dir(&mut self, dir: Option<PathBuf>) {
        self.dir = dir;
    }

    /// Dossier du cache disque.
    #[must_use]
    pub fn dir(&self) -> Option<&Path> {
        self.dir.as_deref()
    }

    /// Compteurs.
    #[must_use]
    pub fn stats(&self) -> BytecodeStats {
        BytecodeStats {
            entries: self.entries.len(),
            bytes: self.entries.values().map(|b| b.len()).sum(),
            ..self.stats
        }
    }

    /// Vide la mémoire (le disque est gardé).
    pub fn clear(&mut self) {
        self.entries.clear();
    }

    fn file_of(&self, key: &BytecodeKey) -> Option<PathBuf> {
        self.dir
            .as_ref()
            .map(|d| d.join(format!("{}.{BYTECODE_EXTENSION}", hex(key))))
    }

    fn read_disk(&mut self, key: &BytecodeKey) -> Option<Arc<[u8]>> {
        let path = self.file_of(key)?;
        let bytes = std::fs::read(&path).ok()?;
        let header = MAGIC.len() + key.len();
        if bytes.len() <= header
            || &bytes[..MAGIC.len()] != MAGIC
            || bytes[MAGIC.len()..header] != key[..]
        {
            self.stats.disk_rejected += 1;
            return None;
        }
        Some(Arc::from(&bytes[header..]))
    }

    fn write_disk(&self, key: &BytecodeKey, bytecode: &[u8]) {
        let Some(path) = self.file_of(key) else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut data = Vec::with_capacity(MAGIC.len() + key.len() + bytecode.len());
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(key);
        data.extend_from_slice(bytecode);
        // Écriture dans un fichier temporaire puis renommage : jamais de fichier à moitié écrit.
        let tmp = path.with_extension(format!("{BYTECODE_EXTENSION}.tmp"));
        if std::fs::write(&tmp, &data).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }

    /// Bytecode de `source` : mémoire, puis disque, sinon compilation (gardée aux deux
    /// endroits). Une erreur de syntaxe n'est jamais mise en cache.
    ///
    /// # Errors
    /// Erreur de syntaxe Luau (le message porte la ligne).
    pub fn get_or_compile(
        &mut self,
        source: &str,
        options: CompileOptions,
    ) -> Result<Arc<[u8]>, mlua::Error> {
        let key = bytecode_key(source, options);
        if let Some(b) = self.entries.get(&key) {
            self.stats.memory_hits += 1;
            return Ok(b.clone());
        }
        if let Some(b) = self.read_disk(&key) {
            self.stats.disk_hits += 1;
            self.entries.insert(key, b.clone());
            return Ok(b);
        }
        let bytecode: Arc<[u8]> = Arc::from(options.compiler().compile(source)?);
        self.stats.compiled += 1;
        self.write_disk(&key, &bytecode);
        self.entries.insert(key, bytecode.clone());
        Ok(bytecode)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn key_depends_on_source_and_options() {
        let o = CompileOptions::default();
        assert_eq!(bytecode_key("x = 1", o), bytecode_key("x = 1", o));
        assert_ne!(bytecode_key("x = 1", o), bytecode_key("x = 2", o));
        let traced = CompileOptions { coverage: 2, ..o };
        assert_ne!(bytecode_key("x = 1", o), bytecode_key("x = 1", traced));
    }

    #[test]
    fn memory_then_disk_hits_and_bad_files_are_rejected() {
        let dir = std::env::temp_dir().join(format!("se_bytecode_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let o = CompileOptions::default();
        let src = "local a = 1\nfunction on_tick() a += 1 end\n";
        let mut cache = BytecodeCache::new();
        cache.set_dir(Some(dir.clone()));
        let first = cache.get_or_compile(src, o).unwrap();
        let again = cache.get_or_compile(src, o).unwrap();
        assert_eq!(first, again);
        assert_eq!(cache.stats().compiled, 1);
        assert_eq!(cache.stats().memory_hits, 1);

        // Nouveau cache (redémarrage) : lu sur le disque, pas recompilé.
        let mut fresh = BytecodeCache::new();
        fresh.set_dir(Some(dir.clone()));
        assert_eq!(fresh.get_or_compile(src, o).unwrap(), first);
        assert_eq!(fresh.stats().disk_hits, 1);
        assert_eq!(fresh.stats().compiled, 0);

        // Fichier altéré : ignoré, recompilé.
        let file = fresh.file_of(&bytecode_key(src, o)).unwrap();
        std::fs::write(&file, b"SELUAUC1garbage").unwrap();
        let mut third = BytecodeCache::new();
        third.set_dir(Some(dir.clone()));
        assert_eq!(third.get_or_compile(src, o).unwrap(), first);
        assert_eq!(third.stats().disk_rejected, 1);
        assert_eq!(third.stats().compiled, 1);

        // Erreur de syntaxe : remontée avec la ligne, jamais mise en cache.
        let err = third.get_or_compile("local = ", o).unwrap_err();
        assert!(err.to_string().contains('1'), "{err}");
        assert_eq!(third.stats().entries, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
