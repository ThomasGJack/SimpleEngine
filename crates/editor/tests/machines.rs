//! Phase 209 dans l'éditeur : une roue lâchée près d'une autre se cale contre elle, et le clic dans
//! la vue touche une pièce de machine. Les mêmes gestes à la souris : parcours `machine-a-la-souris`.

#![allow(clippy::unwrap_used)]

use editor::state::EditorState;
use glam::{DVec3, Vec3};
use se_command::EntityId;
use se_ecs::{MachinePart, Transform3d};
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn call(state: &mut EditorState, tool: &str, args: Value) -> Value {
    let reply = state.run_tool(tool, args).unwrap();
    let ToolContent::Text(text) = &reply[0] else {
        panic!("texte attendu");
    };
    serde_json::from_str(text).unwrap()
}

fn gear(state: &mut EditorState, teeth: u32, at: [f64; 3]) -> EntityId {
    let made = call(
        state,
        "machine_part",
        json!({ "kind": "gear", "size": { "teeth": teeth }, "position": at }),
    );
    EntityId(made["id"].as_u64().unwrap())
}

fn place(state: &mut EditorState, id: EntityId) -> DVec3 {
    let entity = state.entity(id).unwrap();
    let world = &state.engine.world;
    world.get::<Transform3d>(entity).unwrap().position()
}

#[test]
fn a_dropped_wheel_snaps_and_a_click_finds_it() {
    let dir = std::env::temp_dir().join(format!("se_machines_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut s = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    let small = gear(&mut s, 12, [0.0, 1.0, 0.0]);
    // Lâchée un peu trop loin, et un peu de travers : 12 et 36 dents de module 2 cm, 48 cm.
    let big = gear(&mut s, 36, [0.52, 1.02, 0.01]);
    s.snap_machine(big);
    let gap = place(&mut s, big) - place(&mut s, small);
    assert!(
        (gap.length() - 0.48).abs() < 1e-5 && gap.z.abs() < 1e-5,
        "{gap}"
    );
    // Trop loin pour qu'on l'ait voulu : elle reste où elle est.
    let far = gear(&mut s, 24, [3.0, 1.0, 0.0]);
    s.snap_machine(far);
    assert_eq!(place(&mut s, far), DVec3::new(3.0, 1.0, 0.0));
    // Le moyeu de la grande roue est sous la souris.
    let boxes = s.scene_boxes(DVec3::ZERO);
    assert_eq!(boxes.len(), 3);
    let at = place(&mut s, big).as_vec3();
    let eye = at + Vec3::new(0.12, 0.0, 5.0);
    let (found, _) = s.pick_solid(&boxes, (eye, Vec3::NEG_Z)).unwrap();
    assert_eq!(found, big);
    let entity = s.entity(big).unwrap();
    assert!(s.engine.world.get::<MachinePart>(entity).is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
