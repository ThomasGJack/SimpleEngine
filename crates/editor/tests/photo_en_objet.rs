//! Phase 216 : des photos d'un objet connu, prises dans un studio simulé, redeviennent par MCP un
//! objet du jeu à la bonne taille, qui tombe, et qu'une seule annulation retire.
//!
//! Les photos sont données avec leur détourage : aucun modèle d'IA n'est nécessaire ici.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use editor::state::EditorState;
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_mcp::ToolContent;
use se_photo::Picture;
use se_photo::studio::{Set, Shoot, orbit, parcel};
use serde_json::{Value, json};

fn editor(name: &str) -> (EditorState, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_photo_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    // Jamais les vrais modèles de la machine : le test ne dépend pas de ce qui y est téléchargé.
    let none = se_photo::fetch::Store::new(dir.join("modeles"));
    state
        .engine
        .world
        .insert_resource(se_mcp::PhotoModels(none));
    (state, dir)
}

fn call(state: &mut EditorState, tool: &str, args: Value) -> Value {
    let reply = state
        .run_tool(tool, args)
        .unwrap_or_else(|e| panic!("{tool} : {e}"));
    let texts = reply.iter().filter_map(|c| match c {
        ToolContent::Text(t) => serde_json::from_str(t).ok(),
        _ => None,
    });
    texts.into_iter().next().unwrap_or_default()
}

#[test]
fn photos_become_an_object_of_the_right_size() {
    let (mut s, dir) = editor("boite");
    let photos = dir.join("photos");
    std::fs::create_dir_all(&photos).unwrap();
    let model = parcel(Vec3::new(0.24, 0.12, 0.15));
    let set = Set {
        seed: 5,
        scale: 0.24,
        sheet: Some((Vec2::new(0.0, 0.2), 0.2)),
    };
    let shoot = Shoot::new(&model, set);
    let cameras = orbit(&model.surface, 15, [1200, 900], 960.0, 5);
    for (i, c) in cameras.iter().enumerate() {
        std::fs::write(
            photos.join(format!("{i:02}.png")),
            shoot.snap(c, 1.5).png().unwrap(),
        )
        .unwrap();
        let data = shoot
            .silhouette(c)
            .iter()
            .flat_map(|m| [if *m { 255 } else { 0 }; 3])
            .collect();
        let mask = Picture {
            size: [1200, 900],
            data,
            focal: None,
        };
        std::fs::write(
            photos.join(format!("{i:02}.masque.png")),
            mask.png().unwrap(),
        )
        .unwrap();
    }

    let args =
        json!({ "photos": photos, "name": "colis", "material": "carton", "at": [1, 0.5, 0] });
    call(&mut s, "photo_object", args.clone());
    let started = Instant::now();
    let done = loop {
        let state = call(&mut s, "photo_object_status", json!({}));
        if state["id"].is_u64() {
            break state;
        }
        assert!(started.elapsed() < Duration::from_secs(300), "{state}");
        std::thread::sleep(Duration::from_millis(200));
    };
    let near = |v: &Value, want: f64, part: f64| {
        let v = v.as_f64().unwrap();
        assert!(
            (v / want - 1.0).abs() < part,
            "{v} au lieu de {want} : {done}"
        );
    };
    // Quinze photos pour aller vite ; à vingt, le tableau de fidélité tient 3 %.
    near(&done["size_m"]["length"], 0.24, 0.04);
    near(&done["size_m"]["width"], 0.12, 0.04);
    near(&done["size_m"]["height"], 0.15, 0.03);
    near(&done["matter_volume_m3"], 0.24 * 0.12 * 0.15, 0.1);
    assert_eq!(done["shape"], "mesurée");
    assert_eq!(done["can_be_carried"], true);

    // Posé, lié à son prefab, fiche écrite, puis il tombe et s'arrête sur le sol.
    let id = done["id"].as_u64().unwrap();
    let assets = dir.join("assets");
    let files = [
        "generated/colis.glb",
        "generated/colis_lod1.glb",
        "prefabs/colis.seprefab",
    ];
    assert!(files.iter().all(|f| assets.join(f).is_file()));
    let sheet = std::fs::read_to_string(assets.join("generated/generated.json")).unwrap();
    let sheet: Value = serde_json::from_str(&sheet).unwrap();
    assert_eq!(
        sheet["models"][0]["photo"]["photos"]
            .as_array()
            .unwrap()
            .len(),
        15
    );
    call(
        &mut s,
        "create_entity",
        json!({ "components": { "Name": "Sol", "Transform3d": { "translation": [0, -0.5, 0] },
            "RigidBody3d": { "kind": "fixed" },
            "Collider3d": { "shape": { "box": { "half_extents": [5, 0.5, 5] } } } } }),
    );
    call(&mut s, "step", json!({ "n": 60 }));
    let entity = s.entity(EntityId(id)).unwrap();
    let place = s
        .engine
        .registry
        .get(&s.engine.world, entity, "Transform3d")
        .unwrap()
        .unwrap();
    let y = place["translation"][1].as_f64().unwrap();
    assert!(y.abs() < 0.02, "posé sur le sol, pas à {y} m");
    call(&mut s, "stop", json!({}));

    // Le même nom demande confirmation ; tout se retire d'un coup.
    assert!(
        s.run_tool("photo_object", args)
            .unwrap_err()
            .contains("confirm")
    );
    call(&mut s, "undo", json!({}));
    call(&mut s, "undo", json!({}));
    assert!(s.entity(EntityId(id)).is_none());
    assert!(files.iter().all(|f| !assets.join(f).exists()));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn one_photo_says_what_to_download() {
    let (mut s, dir) = editor("absent");
    let photo = dir.join("vase.png");
    std::fs::write(&photo, parcel(Vec3::ONE).texture.png().unwrap()).unwrap();
    let e = s
        .run_tool("photo_object", json!({ "photos": photo, "name": "vase" }))
        .unwrap_err();
    assert!(e.contains("detourage") && e.contains("photo_models"), "{e}");
    let e = s
        .run_tool(
            "photo_object",
            json!({ "photos": photo, "name": "vase", "size": "très grand" }),
        )
        .unwrap_err();
    assert!(e.contains("80 cm"), "{e}");
    let models = call(&mut s, "photo_models", json!({}));
    assert_eq!(models.as_array().unwrap().len(), 3);
    assert!(
        models
            .as_array()
            .unwrap()
            .iter()
            .all(|m| m["here"] == false)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
