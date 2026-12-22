//! Modèles 3D relus quand leur fichier change : un `.glb` refait par Blender ou par
//! `terrain_bake` sous le même nom se voit sans relancer le moteur.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use crate::view::modified_time;

/// Fichiers regardés par image : une grande scène n'attend pas le disque.
const PER_FRAME: usize = 4;
/// Deux captures de suite (vidéo) ne regardent pas tout le disque à chaque image.
const EVERY: Duration = Duration::from_millis(100);

/// Date du fichier de chaque modèle chargé.
#[derive(Default)]
pub(crate) struct ModelDates {
    known: HashMap<String, Option<SystemTime>>,
    /// Chemins, dans l'ordre où ils sont regardés.
    order: Vec<String>,
    next: usize,
    complete: Option<Instant>,
}

impl ModelDates {
    /// Note la date du modèle `path`, qui vient d'être lu dans `file`.
    pub(crate) fn loaded(&mut self, path: &str, file: &Path) {
        if path.starts_with('@') {
            return;
        }
        if self
            .known
            .insert(path.to_owned(), modified_time(file))
            .is_none()
        {
            self.order.push(path.to_owned());
        }
    }

    /// Modèles dont le fichier a changé. Un fichier effacé garde son modèle à l'écran.
    pub(crate) fn changed(&mut self, root: &Path, every: bool) -> Vec<String> {
        if every && self.complete.is_some_and(|at| at.elapsed() < EVERY) {
            return Vec::new();
        }
        let count = if every {
            self.complete = Some(Instant::now());
            self.order.len()
        } else {
            PER_FRAME.min(self.order.len())
        };
        let mut found = Vec::new();
        for _ in 0..count {
            self.next = (self.next + 1) % self.order.len();
            let path = &self.order[self.next];
            let file: PathBuf = se_core::asset_path(root, path);
            let now = modified_time(&file);
            if let Some(known) = self.known.get_mut(path)
                && now.is_some()
                && *known != now
            {
                *known = now;
                found.push(path.clone());
            }
        }
        found
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::view3d::SceneModels;
    use se_render::ModelId;

    #[test]
    fn a_model_made_again_is_read_again() {
        let root = std::env::temp_dir().join(format!("se_dates_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        for i in 0..9 {
            std::fs::write(root.join(format!("m{i}.glb")), "a").unwrap();
        }
        let mut models = SceneModels::new(&root);
        let mut read = 0;
        let mut load = |_: &Path| {
            read += 1;
            Ok::<_, std::io::Error>(ModelId(read))
        };
        for i in 0..9 {
            let name = format!("m{i}.glb");
            assert_eq!(
                models.get_or_load(&name, &mut load).unwrap(),
                ModelId(i + 1)
            );
        }
        let again = |name: &str| {
            let file = std::fs::File::options().write(true).open(root.join(name));
            let later = SystemTime::now() + Duration::from_secs(5);
            file.unwrap().set_modified(later).unwrap();
        };
        // Capture : tout de suite. Fenêtre : en quelques images.
        again("m3.glb");
        models.notice_new_files(true);
        assert_eq!(
            models.get_or_load("m3.glb", &mut load).unwrap(),
            ModelId(10)
        );
        again("m7.glb");
        for _ in 0..3 {
            models.notice_new_files(false);
        }
        assert_eq!(
            models.get_or_load("m7.glb", &mut load).unwrap(),
            ModelId(11)
        );
        assert_eq!(models.get_or_load("m1.glb", &mut load).unwrap(), ModelId(2));
        // Effacé : le modèle affiché reste.
        std::fs::remove_file(root.join("m1.glb")).unwrap();
        for _ in 0..3 {
            models.notice_new_files(false);
        }
        assert_eq!(models.get_or_load("m1.glb", &mut load).unwrap(), ModelId(2));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
