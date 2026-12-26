//! Objets prêts à poser dans l'éditeur : l'Inspecteur et les outils MCP font la même chose, et une
//! partie lancée joue tous les scripts de l'objet.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use editor::state::EditorState;
use se_command::{Command, EntityId};
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn editor(name: &str) -> (EditorState, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_objets_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    (state, dir)
}

fn call(state: &mut EditorState, tool: &str, args: Value) -> Value {
    let reply = state
        .run_tool(tool, args)
        .unwrap_or_else(|e| panic!("{tool} : {e}"));
    let texts = reply.iter().rev().filter_map(|c| match c {
        ToolContent::Text(t) => Some(t),
        _ => None,
    });
    let mut json = texts.map(|t| serde_json::from_str(t).unwrap_or_else(|_| json!(t)));
    json.next().unwrap()
}

fn component(state: &mut EditorState, id: u64, name: &str) -> Value {
    let entity = state.entity(EntityId(id)).unwrap();
    let engine = &state.engine;
    let value = engine.registry.get(&engine.world, entity, name).unwrap();
    value.unwrap_or_default()
}

/// Un panneau tournant : un script le tourne, l'autre compte les images.
fn sign(state: &mut EditorState) {
    for (file, source) in [
        (
            "tourne.luau",
            "function on_tick(self, dt)\n  local d = entity.get(self, \"Data\")\n  d.angle += d.vitesse * dt\n  entity.set(self, \"Data\", d)\nend\n",
        ),
        (
            "compte.luau",
            "function on_tick(self, dt)\n  local d = entity.get(self, \"Data\")\n  d.pas += 1\n  entity.set(self, \"Data\", d)\n  entity.patch(entity.part(self, \"lampe\"), \"PointLight\", { intensity = d.pas })\nend\n",
        ),
    ] {
        call(
            state,
            "write_script",
            json!({ "path": file, "source": source }),
        );
    }
    call(
        state,
        "prefab_assemble",
        json!({ "path": "prefabs/panneau.seprefab", "model": "@cube", "scripts": ["tourne.luau", "compte.luau"],
                "data": { "vitesse": 10, "angle": 0, "pas": 0 },
                "parts": [{ "name": "lampe", "at": [0, 2, 0], "light": true }] }),
    );
}

#[test]
fn every_script_of_a_placed_object_runs() {
    let (mut s, dir) = editor("jouer");
    sign(&mut s);
    let placed = call(
        &mut s,
        "place_assets",
        json!({ "items": [
            { "asset": "prefabs/panneau.seprefab", "at": [0, 0] },
            { "asset": "prefabs/panneau.seprefab", "at": [4, 0], "settings": { "vitesse": 100 } }
        ] }),
    );
    let ids: Vec<u64> = (0..2)
        .map(|i| placed["placed"][i]["id"].as_u64().unwrap())
        .collect();
    call(&mut s, "step", json!({ "n": 20 }));
    let data = |s: &mut EditorState, i: usize| component(s, ids[i], "Data");
    let (slow, fast) = (data(&mut s, 0), data(&mut s, 1));
    assert!(slow["pas"].as_f64().unwrap() >= 19.0, "{slow}");
    // Chaque objet éclaire avec sa propre lampe.
    let info = call(&mut s, "prefab_info", json!({ "id": ids[1] }));
    let lamp = info["parts"]["lampe"].as_u64().unwrap();
    assert_eq!(
        component(&mut s, lamp, "PointLight")["intensity"].as_f64(),
        fast["pas"].as_f64()
    );
    let ratio = fast["angle"].as_f64().unwrap() / slow["angle"].as_f64().unwrap();
    assert!((ratio - 10.0).abs() < 1e-3, "{slow} {fast}");
    // Changer le prefab arrête la partie : sinon Stop remettrait les anciens objets.
    call(
        &mut s,
        "prefab_edit",
        json!({ "path": "prefabs/panneau.seprefab", "model": "@sphere" }),
    );
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(component(&mut s, *id, "Model3d")["model"], "@sphere");
        assert_eq!(data(&mut s, i)["pas"].as_f64(), Some(0.0));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_inspector_makes_sets_updates_and_detaches() {
    let (mut s, dir) = editor("inspecteur");
    let placed = call(
        &mut s,
        "place_assets",
        json!({ "items": [{ "asset": "@table", "at": [3, 1] }, { "asset": "@plante", "on": "#0" }] }),
    );
    let ids: Vec<EntityId> = (0..2)
        .map(|i| EntityId(placed["placed"][i]["id"].as_u64().unwrap()))
        .collect();
    // Deux scripts ajoutés à la suite : l'objet garde le premier.
    let first = s.add_script(ids[0]).unwrap();
    let second = s.add_script(ids[0]).unwrap();
    let script = component(&mut s, ids[0].0, "Script");
    assert_eq!(script, json!({ "path": first, "more": [second] }));

    // Plusieurs objets choisis : un seul objet prêt à poser.
    let path = s.make_prefab(&ids).unwrap();
    let a = s.placed_prefab(ids[1]).unwrap().unwrap();
    assert_eq!(
        (a.path.as_str(), a.others, a.changes.len()),
        (path.as_str(), 0, 0)
    );
    let copy = call(
        &mut s,
        "place_assets",
        json!({ "items": [{ "asset": path, "at": [-3, 0] }] }),
    );
    let copy = EntityId(copy["placed"][0]["id"].as_u64().unwrap());

    s.execute(Command::SetComponent {
        id: ids[1],
        name: "Model3d".to_owned(),
        value: json!({ "model": "@chaise" }),
    });
    let changed = s.placed_prefab(ids[1]).unwrap().unwrap();
    assert_eq!(changed.changes.len(), 1, "{:?}", changed.changes);
    s.apply_to_prefab(changed.root).unwrap();
    let info = call(&mut s, "prefab_info", json!({ "id": copy.0 }));
    let parts: Vec<u64> = info["parts"]
        .as_object()
        .unwrap()
        .values()
        .filter_map(Value::as_u64)
        .collect();
    assert_eq!(parts.len(), 3);
    assert!(
        parts
            .iter()
            .any(|id| component(&mut s, *id, "Model3d")["model"] == "@chaise")
    );
    assert_eq!(info["differences"], json!([]));

    s.detach_from_prefab(copy).unwrap();
    assert!(s.placed_prefab(copy).unwrap().is_none());
    s.undo();
    assert!(s.placed_prefab(copy).unwrap().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}
