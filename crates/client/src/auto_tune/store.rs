//! Réglages gardés pour cette machine, dans un fichier TOML lisible du dossier du joueur.
//!
//! Une mesure ne vaut que pour la carte, le pilote et le jeu qui l'ont donnée : chaque scène garde
//! leur empreinte, et n'est plus à jour quand l'un d'eux change.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use se_ecs::RenderSettings;
use serde::{Deserialize, Serialize};

/// Nom du fichier.
pub const TUNED_FILE: &str = "reglages_auto.toml";
const VERSION: u32 = 1;
/// Fichiers qui changent le prix ou l'aspect d'une image.
const WEIGHED: [&str; 12] = [
    "sescene", "seprefab", "glb", "gltf", "png", "semat", "sepatine", "serelief", "seproc",
    "sefigure", "wgsl", "toml",
];
/// Fichiers comptés au plus dans l'empreinte d'un jeu.
const MOST_FILES: usize = 50_000;

/// Réglages trouvés pour une scène.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Cadence demandée (images par seconde).
    pub fps: f32,
    /// Taille de l'image mesurée.
    pub size: (u32, u32),
    /// La cadence est tenue.
    pub holds: bool,
    /// Temps d'une image pendant la vérification (ms).
    pub ms: f32,
    /// Écart à l'image « ultra » (0 : la même).
    pub gap: f32,
    /// Durée de la recherche (s).
    pub seconds: f32,
    /// Réglages essayés.
    #[serde(default)]
    pub tried: usize,
    /// Carte et jeu pour lesquels le joueur a arrêté la mise à jour : elle ne se relance pas.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skipped: String,
    /// Carte graphique et pilote.
    pub gpu: String,
    /// Version du moteur.
    pub engine: String,
    /// Empreinte du jeu.
    pub game: String,
    /// Explications.
    pub why: Vec<String>,
    /// Écart et temps des préréglages : ultra, haut, moyen, bas.
    #[serde(default)]
    pub presets: BTreeMap<String, Preset>,
    /// Réglages posés sous ceux du créateur.
    pub settings: RenderSettings,
}

/// Mesure d'un préréglage.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Preset {
    pub ms: f32,
    pub gap: f32,
}

/// Ce que contient le fichier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Store {
    pub version: u32,
    /// Dernière scène réglée : ses réglages servent aux scènes jamais mesurées.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last: Option<String>,
    #[serde(default, rename = "scene")]
    pub scenes: BTreeMap<String, Entry>,
}

impl Default for Store {
    fn default() -> Self {
        Self {
            version: VERSION,
            last: None,
            scenes: BTreeMap::new(),
        }
    }
}

impl Store {
    /// Relit le fichier ; absent : vide.
    ///
    /// # Errors
    /// Fichier illisible, avec son chemin.
    pub fn load(file: &Path) -> Result<Self, String> {
        let error = |e: String| {
            format!(
                "réglages automatiques ignorés (« {} ») : {e}",
                file.display()
            )
        };
        let text = match std::fs::read_to_string(file) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(error(e.to_string())),
        };
        let read: Self = toml::from_str(&text).map_err(|e| error(e.to_string()))?;
        if read.version > VERSION {
            return Err(error(format!(
                "version {} non prise en charge (attendue : {VERSION})",
                read.version
            )));
        }
        Ok(read)
    }

    /// Écrit le fichier.
    ///
    /// # Errors
    /// Écriture impossible, avec le chemin.
    pub fn save(&self, file: &Path) -> Result<(), String> {
        let error = |e: String| {
            format!(
                "réglages automatiques non gardés dans « {} » : {e}",
                file.display()
            )
        };
        let text = toml::to_string_pretty(self).map_err(|e| error(e.to_string()))?;
        let text = format!(
            "# Réglages graphiques trouvés en mesurant ce jeu sur cette machine.\n\
             # Supprimer ce fichier rend les réglages du jeu.\n\n{text}"
        );
        (file.parent().map_or(Ok(()), std::fs::create_dir_all))
            .and_then(|()| std::fs::write(file, text))
            .map_err(|e| error(e.to_string()))
    }

    /// Réglages d'une scène ; à défaut, ceux de la dernière scène réglée.
    #[must_use]
    pub fn entry(&self, scene: &str) -> Option<&Entry> {
        (self.scenes.get(scene)).or_else(|| self.scenes.get(self.last.as_deref()?))
    }
}

impl Entry {
    /// La mesure vaut-elle encore ?
    #[must_use]
    pub fn is_current(&self, gpu: &str, game: &str, size: (u32, u32)) -> bool {
        let pixels = |(w, h): (u32, u32)| w as f32 * h as f32;
        self.gpu == gpu
            && self.game == game
            && self.engine == se_core::ENGINE_VERSION
            && (pixels(size) / pixels(self.size).max(1.0) - 1.0).abs() < 0.1
    }
}

/// Carte graphique et version de son pilote.
#[must_use]
pub fn gpu_id(gpu: &se_render::GpuContext) -> String {
    let info = gpu.adapter.get_info();
    let driver = format!("{} {}", info.driver, info.driver_info);
    format!(
        "{} ({:?}), pilote {}",
        info.name,
        info.backend,
        driver.trim()
    )
}

/// Scènes du dossier `scenes/` qui montrent des modèles 3D.
#[must_use]
pub fn scenes_3d(assets: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut folders = vec![assets.join("scenes")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
            } else if path.extension().is_some_and(|e| e == "sescene")
                && std::fs::read_to_string(&path).is_ok_and(|text| text.contains("3d\""))
                && let Ok(name) = path.strip_prefix(assets)
            {
                out.push(name.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    out.sort();
    out
}

/// Empreinte de ce qui se voit dans un jeu : nom et taille de ses scènes, modèles, images et
/// matières.
#[must_use]
pub fn game_id(assets: &Path) -> String {
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut folders: Vec<PathBuf> = vec![assets.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_dir() {
                folders.push(path);
            } else if (path.extension().and_then(|e| e.to_str()))
                .is_some_and(|e| WEIGHED.contains(&e))
                && let Ok(name) = path.strip_prefix(assets)
            {
                files.push((name.to_string_lossy().replace('\\', "/"), meta.len()));
            }
        }
        if files.len() > MOST_FILES {
            break;
        }
    }
    files.sort();
    let mut hash = DefaultHasher::new();
    files.hash(&mut hash);
    // Une scène peut changer sans changer de taille.
    for (name, _) in files.iter().filter(|(n, _)| n.ends_with(".sescene")) {
        std::fs::read(assets.join(name))
            .unwrap_or_default()
            .hash(&mut hash);
    }
    format!("{:016x}", hash.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry() -> Entry {
        Entry {
            fps: 60.0,
            size: (1920, 1080),
            holds: true,
            ms: 15.2,
            gap: 0.012,
            seconds: 80.0,
            tried: 0,
            skipped: String::new(),
            gpu: "Carte, pilote 1".into(),
            engine: se_core::ENGINE_VERSION.into(),
            game: "ab".into(),
            why: vec!["Les ombres…".into()],
            presets: BTreeMap::from([("ultra".into(), Preset { ms: 22.0, gap: 0.0 })]),
            settings: serde_json::from_str(
                r#"{"quality": "high", "render_scale": 0.75, "shadows": {"cascades": 3}}"#,
            )
            .unwrap(),
        }
    }

    #[test]
    fn it_is_written_read_and_forgotten_when_something_changes() {
        let dir = std::env::temp_dir().join(format!("se-reglages-{}", std::process::id()));
        let file = dir.join("a").join(TUNED_FILE);
        assert_eq!(Store::load(&file).unwrap(), Store::default());
        let mut store = Store::default();
        store.scenes.insert("scenes/ville.sescene".into(), entry());
        store.last = Some("scenes/ville.sescene".into());
        store.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("render_scale = 0.75"), "{text}");
        let read = Store::load(&file).unwrap();
        assert_eq!(read.scenes.len(), 1);
        let back = read.entry("scenes/jamais_vue.sescene").unwrap();
        assert_eq!(back.settings, entry().settings);
        assert!(back.is_current("Carte, pilote 1", "ab", (1920, 1080)));
        assert!(!back.is_current("Carte, pilote 2", "ab", (1920, 1080)));
        assert!(!back.is_current("Carte, pilote 1", "ac", (1920, 1080)));
        assert!(!back.is_current("Carte, pilote 1", "ab", (2560, 1440)));

        std::fs::write(&file, "version = 9").unwrap();
        assert!(Store::load(&file).unwrap_err().contains("version 9"));
        std::fs::write(&file, "n'importe quoi").unwrap();
        assert!(Store::load(&file).unwrap_err().contains(TUNED_FILE));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_game_changes_with_its_scenes_and_models() {
        let dir = std::env::temp_dir().join(format!("se-empreinte-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let scene = dir.join("scenes/a.sescene");
        std::fs::write(&scene, "{1}").unwrap();
        let first = game_id(&dir);
        std::fs::write(dir.join("notes.txt"), "rien").unwrap();
        assert_eq!(game_id(&dir), first);
        std::fs::write(&scene, "{2}").unwrap();
        assert_ne!(game_id(&dir), first);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
