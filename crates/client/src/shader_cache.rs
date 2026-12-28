//! Phase 147 : garde sur le téléphone les shaders du moteur 3D déjà compilés.
//!
//! Sur PC, le pilote les garde lui-même. Celui d'un téléphone laisse ce travail au jeu : sans ce
//! fichier, chaque lancement recompile tout (19 s sur 26 pour un Galaxy S22).
//!
//! Le fichier est effacé avant de servir et réécrit une fois la partie ouverte : si le pilote
//! plante en le relisant, le lancement suivant repart sans lui.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use anyhow::{Context, Result};
use se_assets::hash_bytes;
use se_render::GpuContext;

/// Nom du fichier, dans le cache de l'application.
const FILE: &str = "shaders.bin";
/// Au-delà, le fichier coûterait plus à relire qu'il ne rapporte.
const MOST_BYTES: usize = 128 * 1024 * 1024;

/// Crée le cache de shaders du pilote à partir des données gardées. `wgpu` en fait une fonction
/// `unsafe`, que seul le paquet `se_android` a le droit d'appeler : il la donne ici.
pub type OpenCache = fn(&wgpu::Device, Option<&[u8]>) -> Option<wgpu::PipelineCache>;

static OPENER: OnceLock<OpenCache> = OnceLock::new();

/// À appeler avant d'ouvrir le jeu ; sans cela, rien n'est gardé.
pub fn open_with(opener: OpenCache) {
    let _ = OPENER.set(opener);
}

/// Cache de shaders d'un périphérique, et son fichier.
pub(crate) struct ShaderCache {
    cache: wgpu::PipelineCache,
    file: PathBuf,
    /// Taille des données au dernier enregistrement.
    saved: Mutex<usize>,
}

impl ShaderCache {
    /// Relit les shaders gardés et les donne au moteur 3D. À appeler avant de le créer.
    pub(crate) fn open(gpu: &GpuContext) -> Option<Self> {
        // Un navigateur garde lui-même les shaders compilés.
        if cfg!(target_arch = "wasm32") {
            return None;
        }
        let opener = OPENER.get()?;
        if !gpu
            .device
            .features()
            .contains(wgpu::Features::PIPELINE_CACHE)
        {
            return None;
        }
        let file = se_platform::paths::cache_dir("client").join(FILE);
        let kept = take(&file);
        let cache = opener(&gpu.device, kept.as_deref())?;
        #[cfg(not(target_arch = "wasm32"))]
        se_render::use_pipeline_cache(&gpu.device, cache.clone());
        println!(
            "shaders gardés : {} Ko relus",
            kept.map_or(0, |data| data.len()) / 1024
        );
        Some(Self {
            cache,
            file,
            saved: Mutex::new(0),
        })
    }

    /// Écrit le fichier si des shaders sont arrivés depuis la dernière fois.
    pub(crate) fn save(&self) {
        let mut saved = self.saved.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(data) = self.cache.get_data() else {
            return;
        };
        if data.len() == *saved || data.len() > MOST_BYTES {
            return;
        }
        match write(&self.file, &data) {
            Ok(()) => {
                *saved = data.len();
                println!("shaders gardés : {} Ko écrits", data.len() / 1024);
            }
            Err(err) => eprintln!("shaders non gardés : {err:#}"),
        }
    }
}

/// Première ligne du fichier : une autre version du moteur, ou un fichier abîmé, ne la donne pas.
fn stamp(data: &[u8]) -> String {
    format!("{} {}\n", se_core::ENGINE_VERSION, hash_bytes(data))
}

/// Données gardées dans `file`, qui est effacé.
fn take(file: &Path) -> Option<Vec<u8>> {
    let mut bytes = std::fs::read(file).ok()?;
    // Impossible à effacer : il pourrait faire planter chaque lancement.
    std::fs::remove_file(file).ok()?;
    let start = bytes.iter().position(|b| *b == b'\n')? + 1;
    let data = bytes.split_off(start);
    (bytes == stamp(&data).as_bytes()).then_some(data)
}

fn write(file: &Path, data: &[u8]) -> Result<()> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)
            .with_context(|| format!("dossier « {} » impossible à créer", dir.display()))?;
    }
    let mut bytes = stamp(data).into_bytes();
    bytes.extend_from_slice(data);
    se_core::fs::write_atomic(file, bytes)
        .with_context(|| format!("écriture de « {} » impossible", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("se_shaders_{}_{name}", std::process::id()));
        dir.join(FILE)
    }

    #[test]
    fn kept_shaders_are_read_once() {
        let file = file("once");
        let data = b"en-tete\nligne\0suite";
        write(&file, data).unwrap();
        assert_eq!(take(&file).as_deref(), Some(&data[..]));
        assert!(take(&file).is_none(), "un plantage se répéterait");
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn a_damaged_or_older_file_is_ignored() {
        let file = file("damaged");
        write(&file, b"shaders").unwrap();
        let good = std::fs::read(&file).unwrap();
        let mut damaged = good.clone();
        *damaged.last_mut().unwrap() ^= 1;
        let mut older = b"0.0.1".to_vec();
        older.extend_from_slice(&good[good.iter().position(|b| *b == b' ').unwrap()..]);
        for bytes in [&damaged[..], &older, &good[..good.len() - 1], b"", b"\n"] {
            std::fs::write(&file, bytes).unwrap();
            assert!(take(&file).is_none());
        }
        std::fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
