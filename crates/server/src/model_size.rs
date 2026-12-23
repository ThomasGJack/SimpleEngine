//! Taille des modèles `.glb` : le serveur ne les affiche pas, mais doit savoir qu'un terrain ou
//! un immeuble se voit de loin.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use bevy_ecs::resource::Resource;
use se_core::glb_objects::{glb_header, glb_objects};

/// Un modèle refait pendant la partie est relu au plus tard après ce délai.
const RECHECK: Duration = Duration::from_secs(5);

struct Known {
    checked: Instant,
    modified: Option<SystemTime>,
    reach: f32,
}

/// Rayon de chaque modèle utilisé par la scène.
#[derive(Resource)]
pub struct ModelSizes {
    root: PathBuf,
    known: HashMap<String, Known>,
}

impl ModelSizes {
    /// Modèles cherchés dans le dossier d'assets `root`.
    #[must_use]
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            known: HashMap::new(),
        }
    }

    /// Distance (m) entre l'origine du modèle et le coin le plus éloigné de ses objets. 0 si le
    /// fichier est absent ou illisible : le client, qui l'affiche, le signale.
    pub fn reach(&mut self, model: &str) -> f32 {
        let now = Instant::now();
        if let Some(known) = self.known.get(model)
            && now.duration_since(known.checked) < RECHECK
        {
            return known.reach;
        }
        let path = se_core::asset_path(&self.root, model);
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if let Some(known) = self.known.get_mut(model)
            && known.modified == modified
        {
            known.checked = now;
            return known.reach;
        }
        let reach = modified.map_or(0.0, |_| reach_of_file(&path));
        self.known.insert(
            model.to_owned(),
            Known {
                checked: now,
                modified,
                reach,
            },
        );
        reach
    }
}

fn reach_of_file(path: &Path) -> f32 {
    std::fs::File::open(path)
        .ok()
        .and_then(glb_header)
        .map(|header| glb_objects(&header))
        .into_iter()
        .flatten()
        .map(|o| o.low.abs().max(o.high.abs()).length())
        .filter(|r| r.is_finite())
        .fold(0.0, f32::max)
}
