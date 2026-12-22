//! Phase 107 : aucune valeur écrite dans une scène (à la main, par l'IA, par un mod) ne doit
//! faire tomber le moteur. Chaque nombre de chaque composant est remplacé tour à tour par des
//! valeurs extrêmes, puis la scène tourne quelques ticks. Même test dans `crates/server`.

#![allow(clippy::unwrap_used)]

#[path = "../../server/tests/common/extremes.rs"]
mod extremes;

use std::path::PathBuf;

use editor::state::EditorState;

struct Editor {
    dir: PathBuf,
    state: EditorState,
}

impl Editor {
    fn new(dir: PathBuf) -> Self {
        let state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        Self { dir, state }
    }
}

impl extremes::Target for Editor {
    fn fresh(&self) -> Self {
        Self::new(self.dir.clone())
    }

    fn engine(&mut self) -> &mut se_core::Engine {
        &mut self.state.engine
    }

    fn tick(&mut self) {
        self.state.engine.run_ticks(1);
    }
}

#[test]
fn extreme_numbers_never_crash_a_scene() {
    let dir = std::env::temp_dir().join(format!("se_extremes_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    extremes::check(Editor::new(dir.clone()));
    let _ = std::fs::remove_dir_all(dir);
}
