//! Dossiers des assets dans l'éditeur : créer, renommer, déplacer, ranger, et garder ouverts les
//! fichiers qui viennent de changer de place.

use std::path::{Path, PathBuf};

use se_assetpipe::folders::{Tidy, plan_create_folders, plan_remove_folder, plan_tidy};
use se_assetpipe::ids::{FilePlan, plan_move};

use crate::state::{EditorState, PlayMode};

/// Ancienne et nouvelle place d'un fichier ouvert : l'annulation le ramène à la première.
#[derive(Debug, Clone, Default)]
pub struct Trail(Option<(PathBuf, PathBuf)>);

impl Trail {
    /// Place actuelle de `open`, s'il n'est plus là où on l'a ouvert.
    pub fn follow(&mut self, assets: &Path, open: &Path) -> Option<PathBuf> {
        if open.exists() {
            return None;
        }
        let back = self
            .0
            .as_ref()
            .and_then(|(a, b)| {
                if open == a {
                    Some(b)
                } else if open == b {
                    Some(a)
                } else {
                    None
                }
            })
            .filter(|p| p.is_file())
            .cloned();
        let now = back.or_else(|| {
            let rel = open.strip_prefix(assets).ok()?;
            let rel = rel.to_string_lossy().replace('\\', "/");
            let found = se_core::asset_path(assets, &rel);
            found.is_file().then_some(found)
        })?;
        self.0 = Some((open.to_path_buf(), now.clone()));
        Some(now)
    }
}

impl EditorState {
    /// Exécute un plan de fichiers en une seule annulation ; la scène ouverte suit.
    fn run_plan(&mut self, label: &str, plan: FilePlan) -> Result<(), String> {
        if plan.ops.is_empty() {
            return Ok(());
        }
        if self.mode() != PlayMode::Edit {
            return Err("arrêter la partie avant de ranger les fichiers".to_owned());
        }
        let saved = !self.has_unsaved_changes();
        let command = se_mcp::plan_command(&mut self.engine, label, plan);
        let done = self.execute(command).is_some();
        se_core::forget_asset_index(&self.assets_root);
        self.follow_moved_scene();
        self.reread_project();
        if !done {
            return Err("rien n'a changé : voir Messages".to_owned());
        }
        if saved {
            // Le fichier de la scène a reçu les mêmes liens : rien à enregistrer.
            self.mark_saved();
        }
        Ok(())
    }

    /// Crée un dossier, chemin relatif aux assets. Annulable.
    ///
    /// # Errors
    /// Nom refusé ou déjà pris.
    pub fn create_folder(&mut self, path: &str) -> Result<(), String> {
        if self.assets_root.join(path).exists() {
            return Err(format!("« {path} » existe déjà"));
        }
        let plan = plan_create_folders(&self.assets_root, &[path.to_owned()]);
        self.run_plan("nouveau dossier", plan.map_err(|e| e.to_string())?)
    }

    /// Retire un dossier vide. Annulable.
    ///
    /// # Errors
    /// Dossier absent ou qui contient des fichiers.
    pub fn remove_folder(&mut self, path: &str) -> Result<(), String> {
        let plan = plan_remove_folder(&self.assets_root, path).map_err(|e| e.to_string())?;
        self.run_plan("supprimer le dossier", plan)
    }

    /// Déplace ou renomme des fichiers et des dossiers ; les liens suivent. Rend le nombre de
    /// fichiers déplacés. Annulable.
    ///
    /// # Errors
    /// Place refusée ou déjà prise.
    pub fn move_assets(&mut self, pairs: &[(String, String)]) -> Result<usize, String> {
        let plan = plan_move(&self.assets_root, pairs).map_err(|e| e.to_string())?;
        let count = plan.moves.len();
        self.run_plan("déplacer des fichiers", plan)?;
        Ok(count)
    }

    /// Rangement proposé pour `folder` (`""` : tout le projet), sans rien changer.
    ///
    /// # Errors
    /// Dossier absent ou illisible.
    pub fn planned_tidy(&self, folder: &str) -> Result<Tidy, String> {
        plan_tidy(&self.assets_root, folder).map_err(|e| e.to_string())
    }

    /// Range `folder` tout seul. Rend le nombre de fichiers déplacés. Annulable.
    ///
    /// # Errors
    /// Comme [`Self::planned_tidy`].
    pub fn tidy_assets(&mut self, folder: &str) -> Result<usize, String> {
        let tidy = self.planned_tidy(folder)?;
        let count = tidy.plan.moves.len();
        self.run_plan("ranger les fichiers", tidy.plan)?;
        Ok(count)
    }

    /// La scène ouverte garde son fichier quand il change de place (déplacement, annulation,
    /// outil MCP) : Ctrl+S n'en recrée pas un à l'ancienne.
    pub(crate) fn follow_moved_scene(&mut self) {
        let Some(open) = self.scene_path.clone() else {
            return;
        };
        if let Some(now) = self.scene_trail.follow(&self.assets_root, &open) {
            self.scene_path = Some(now);
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn the_open_scene_follows_its_folder_and_comes_back() {
        let base = std::env::temp_dir().join(format!("se_ranger_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("assets");
        for dir in ["img", "scenes"] {
            std::fs::create_dir_all(root.join(dir)).unwrap();
        }
        std::fs::write(root.join("img/a.png"), "a").unwrap();
        let scene = r#"{"version": 1, "entities": [{"components": {"Sprite": {"image": "img/a.png", "size": [1.0, 1.0]}}}]}"#;
        std::fs::write(root.join("scenes/s.sescene"), scene).unwrap();
        let mut state = EditorState::new(&root, base.join("mcp.json")).unwrap();
        crate::asset_watch::sync_assets(&mut state);
        state.open_scene(&root.join("scenes/s.sescene"));
        let image = |state: &mut EditorState| {
            let mut q = state.engine.world.query::<&se_ecs::Sprite>();
            q.iter(&state.engine.world).next().unwrap().image.clone()
        };
        let mv = |a: &str, b: &str| (a.to_owned(), b.to_owned());

        state.create_folder("scenes/monde 1").unwrap();
        assert!(state.create_folder("scenes/monde 1").is_err());
        let pairs = [
            mv("scenes/s.sescene", "scenes/monde 1/"),
            mv("img", "images"),
        ];
        assert_eq!(state.move_assets(&pairs).unwrap(), 2);
        let moved = root.join("scenes/monde 1/s.sescene");
        assert_eq!(state.scene_path.as_ref(), Some(&moved));
        assert_eq!(image(&mut state), "images/a.png");
        assert!(!state.has_unsaved_changes() && !root.join("img").exists());

        state.undo();
        assert_eq!(state.scene_path, Some(root.join("scenes/s.sescene")));
        assert_eq!(image(&mut state), "img/a.png");
        assert!(!root.join("images").exists());
        state.redo();
        assert_eq!(state.scene_path.as_ref(), Some(&moved));
        state.undo();
        state.undo();
        assert!(!root.join("scenes/monde 1").exists());

        assert!(
            state
                .remove_folder("img")
                .unwrap_err()
                .contains("1 fichier")
        );
        state.play();
        assert!(state.create_folder("x").unwrap_err().contains("partie"));
        state.stop();
        let _ = std::fs::remove_dir_all(&base);
    }
}
