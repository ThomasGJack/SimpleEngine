//! Veille des assets (phase 133) : les fichiers déplacés dans l'explorateur, ajoutés ou
//! modifiés pendant que l'éditeur est ouvert.
//!
//! Un fil à part regarde le dossier des assets ; quand il a changé puis s'est calmé, il
//! prévient l'éditeur, qui met les fiches à jour, réécrit les liens et réimporte les seules
//! sources modifiées.
//!
//! Ces écritures suivent un geste fait hors de l'éditeur : elles n'entrent pas dans
//! l'historique (annuler remettrait des liens vers l'ancienne place, aussitôt réparés).
//! Pour revenir en arrière, on remet le fichier à sa place. La scène ouverte, elle, change
//! par une commande. Les outils MCP `asset_*` sont entièrement annulables.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, SystemTime};

use se_assetpipe::ids::{outdated_sources, plan_import, plan_sync};
use se_command::Command;

use crate::state::{EditorState, Severity};

/// Délai entre deux regards sur le dossier.
const PERIOD: Duration = Duration::from_secs(2);

type Snapshot = BTreeMap<PathBuf, (u64, Option<SystemTime>)>;

/// État du dossier : taille et date de chaque fichier visible.
fn snapshot(dir: &Path, out: &mut Snapshot) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        if meta.is_dir() {
            snapshot(&entry.path(), out);
        } else {
            out.insert(entry.path(), (meta.len(), meta.modified().ok()));
        }
    }
}

/// Regarde `root` jusqu'à ce que l'éditeur s'arrête. Un changement n'est annoncé qu'une fois
/// le dossier stable, pour ne pas lire une copie en cours.
fn watch(root: &Path, changed: &Sender<()>) {
    let mut handled = None;
    let mut last = Snapshot::new();
    loop {
        let mut now = Snapshot::new();
        snapshot(root, &mut now);
        if now == last && handled.as_ref() != Some(&now) {
            // Lit ici les fichiers changés : leurs empreintes sont gardées, l'éditeur n'a
            // plus qu'à comparer.
            let _ = se_core::scan_assets(root);
            if changed.send(()).is_err() {
                return;
            }
            handled = Some(now.clone());
        }
        last = now;
        std::thread::sleep(PERIOD);
    }
}

/// Veille en cours.
pub struct AssetWatch {
    changed: Receiver<()>,
}

impl AssetWatch {
    /// Commence à surveiller `root` ; le premier passage fait le point sur le projet.
    ///
    /// # Errors
    /// Fil impossible à créer.
    pub fn start(root: PathBuf) -> std::io::Result<Self> {
        let (tx, changed) = channel();
        std::thread::Builder::new()
            .name("veille-assets".to_owned())
            .spawn(move || watch(&root, &tx))?;
        Ok(Self { changed })
    }

    /// Traite les changements annoncés. À appeler à chaque image.
    pub fn poll(&self, state: &mut EditorState) {
        if self.changed.try_iter().count() > 0 {
            sync_assets(state);
        }
    }
}

/// Met les fiches à jour, répare les liens et réimporte les sources modifiées.
pub fn sync_assets(state: &mut EditorState) {
    let root = state.assets_root.clone();
    let mut report = match plan_sync(&root, false) {
        Ok(r) => r,
        Err(e) => return state.say(Severity::Error, format!("liens des assets : {e}")),
    };
    for e in &report.errors {
        state.say(Severity::Warn, e.clone());
    }
    let summary = report.summary();
    let (links, moves) = (report.plan.links(), report.plan.moves.clone());
    if let Err(e) = report.plan.apply() {
        return state.say(Severity::Error, format!("liens des assets : {e}"));
    }
    se_core::forget_asset_index(&root);
    if links > 0 || !moves.is_empty() {
        // La scène ouverte suit son fichier.
        if let Some(open) = &state.scene_path
            && let Ok(rel) = open.strip_prefix(&root)
            && let Some(new) = moves.get(&rel.to_string_lossy().replace('\\', "/"))
        {
            state.scene_path = Some(root.join(new));
        }
        report.plan.ops.clear();
        let command = se_mcp::plan_command(&mut state.engine, "liens des assets", report.plan);
        if !matches!(&command, Command::Batch { commands, .. } if commands.is_empty()) {
            state.execute(command);
        }
        state.say(Severity::Info, summary);
    }
    match outdated_sources(&root) {
        Ok(sources) => sources.iter().for_each(|s| reimport(state, &root, s)),
        Err(e) => state.say(Severity::Error, format!("réimport : {e}")),
    }
}

fn reimport(state: &mut EditorState, root: &Path, source: &str) {
    match plan_import(root, source, None) {
        Ok(import) if import.conflicts.is_empty() => match import.plan.apply() {
            Ok(()) => state.say(Severity::Info, format!("« {source} » modifié : réimporté")),
            Err(e) => state.say(Severity::Error, format!("réimport de « {source} » : {e}")),
        },
        Ok(import) => state.say(
            Severity::Warn,
            format!(
                "« {source} » modifié mais pas réimporté : {} retouché(s) à la main (outil asset_reimport pour écraser)",
                import.conflicts.join(", ")
            ),
        ),
        Err(e) => state.say(Severity::Error, format!("réimport de « {source} » : {e}")),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_file_moved_in_the_explorer_keeps_its_links() {
        let base = std::env::temp_dir().join(format!("se_watch_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("assets");
        std::fs::create_dir_all(root.join("img")).unwrap();
        std::fs::write(root.join("img/a.png"), "a").unwrap();
        let scene = r#"{"version": 1, "entities": [{"components": {"Sprite": {"image": "img/a.png", "size": [1.0, 1.0]}}}]}"#;
        std::fs::write(root.join("s.sescene"), scene).unwrap();
        let mut state = EditorState::new(&root, base.join("mcp.json")).unwrap();
        sync_assets(&mut state);
        assert!(root.join("img/a.png.semeta").is_file());
        state.open_scene(&root.join("s.sescene"));

        std::fs::create_dir_all(root.join("niveau")).unwrap();
        std::fs::rename(root.join("img/a.png"), root.join("niveau/b.png")).unwrap();
        std::fs::rename(root.join("s.sescene"), root.join("niveau/s.sescene")).unwrap();
        sync_assets(&mut state);
        assert_eq!(state.scene_path, Some(root.join("niveau/s.sescene")));
        let text = std::fs::read_to_string(root.join("niveau/s.sescene")).unwrap();
        assert!(text.contains("niveau/b.png"), "{text}");
        let live = |state: &mut EditorState| {
            let mut q = state.engine.world.query::<&se_ecs::Sprite>();
            q.iter(&state.engine.world).next().unwrap().image.clone()
        };
        assert_eq!(live(&mut state), "niveau/b.png");
        state.undo();
        assert_eq!(live(&mut state), "img/a.png");
        let _ = std::fs::remove_dir_all(&base);
    }
}
