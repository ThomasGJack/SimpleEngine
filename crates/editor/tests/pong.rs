//! Test Pong (validation phase 6) : la scène `examples/pong`, créée uniquement via MCP,
//! se charge dans l'éditeur, la balle marque des points et Stop restaure la scène.
#![allow(clippy::unwrap_used)]

use std::path::Path;

use editor::state::EditorState;
use se_command::existing_ids;

#[test]
fn pong_scene_plays_and_stop_restores() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/pong/assets");
    let config = std::env::temp_dir().join(format!("se_pong_mcp_{}.toml", std::process::id()));
    let mut state = EditorState::new(&root, &config).unwrap();
    state.open_scene(&root.join("scenes/pong.sescene"));
    let before = existing_ids(&mut state.engine.world).len();
    assert_eq!(before, 8, "la scène Pong contient 8 entités");

    // 400 ticks (20 s) sans joueur : la balle sort et des points sont marqués
    // (chaque point crée une entité « point_* »).
    state.step(400);
    let during = existing_ids(&mut state.engine.world).len();
    assert!(during > before, "aucun point marqué en 400 ticks");

    state.stop();
    assert_eq!(existing_ids(&mut state.engine.world).len(), before);
    let _ = std::fs::remove_file(config);
}
