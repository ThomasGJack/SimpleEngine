//! Phase 145 : construire vite, par les outils MCP de l'éditeur (sans carte graphique). Les mêmes
//! gestes à la souris sont dans les parcours `selection-multiple` et `piece-meublee`.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use editor::state::EditorState;
use se_command::EntityId;
use se_ecs::{Model3d, Parent, Transform3d};
use se_mcp::ToolContent;
use serde_json::{Value, json};

fn editor(name: &str) -> (EditorState, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_construire_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    (state, dir)
}

fn call(state: &mut EditorState, tool: &str, args: Value) -> Result<Value, String> {
    let reply = state.run_tool(tool, args)?;
    let ToolContent::Text(text) = &reply[0] else {
        return Err("texte attendu".to_owned());
    };
    Ok(serde_json::from_str(text).unwrap_or_else(|_| json!(text)))
}

fn place(state: &mut EditorState, items: Value) -> Vec<u64> {
    let reply = call(state, "place_assets", json!({ "items": items })).unwrap();
    let placed = reply["placed"].as_array().unwrap();
    placed.iter().map(|p| p["id"].as_u64().unwrap()).collect()
}

fn at(state: &mut EditorState, id: u64) -> Transform3d {
    let entity = state.entity(EntityId(id)).unwrap();
    *state.engine.world.get::<Transform3d>(entity).unwrap()
}

#[track_caller]
fn near(real: glam::Vec3, wanted: [f32; 3]) {
    let wanted = glam::Vec3::from(wanted);
    assert!(
        (real - wanted).length() < 2e-3,
        "{real} au lieu de {wanted}"
    );
}

#[test]
fn objects_rest_on_what_is_there() {
    let (mut s, dir) = editor("poser");
    let ids = place(
        &mut s,
        json!([
            { "asset": "@sol", "at": [0, 0] },
            { "asset": "@table", "at": [1, 1] },
            { "asset": "@livres", "at": [1, 1] },
            { "asset": "@plante", "on": "#1", "at": [0.5, 0] },
            { "asset": "@mur", "at": [0, -2] },
            { "asset": "@tableau", "against": "#4", "at": [0.5, 1.6, 0] },
            { "asset": "@armoire", "against": "#4", "at": [-0.4, 0], "tint": [1, 0.5, 0.5] },
            { "asset": "@etagere", "at": [-1.5, 1], "rotation": 90 },
            { "asset": "@livres", "at": [-1.5, 0.9, 1], "rotation": 90 },
            { "asset": "@cube", "at": [0, 5, 0], "rest": false, "scale": 0.5 },
            { "asset": "@lampe", "on": "#1", "at": [-0.6, 0] }
        ]),
    );
    near(at(&mut s, ids[0]).translation, [0.0, 0.0, 0.0]);
    near(at(&mut s, ids[1]).translation, [1.0, 0.05, 1.0]);
    // Sur la table, déjà posée par le même appel.
    near(at(&mut s, ids[2]).translation, [1.0, 0.80, 1.0]);
    near(at(&mut s, ids[3]).translation, [1.5, 0.80, 1.0]);
    // Le tableau s'accroche à la face du mur ; l'armoire s'y adosse, debout sur le sol.
    near(at(&mut s, ids[5]).translation, [0.5, 1.6, -1.938]);
    let wardrobe = at(&mut s, ids[6]).translation;
    assert!(
        (wardrobe.y - 0.05).abs() < 1e-3 && wardrobe.z > -1.7,
        "{wardrobe}"
    );
    // Dans l'étagère, sur la planche du milieu, pas sur le dessus.
    near(at(&mut s, ids[8]).translation, [-1.5, 0.555, 1.0]);
    near(at(&mut s, ids[9]).translation, [0.0, 5.0, 0.0]);
    // La lampe éclaire : une ampoule y est attachée.
    let lamp = s.entity(EntityId(ids[10])).unwrap();
    assert_eq!(se_ecs::children_of(&s.engine.world, lamp).len(), 1);

    let entity = s.entity(EntityId(ids[6])).unwrap();
    let tint = s.engine.world.get::<Model3d>(entity).unwrap().tint;
    assert_eq!(tint, [1.0, 0.5, 0.5, 1.0]);
    // Un seul appel, une seule annulation.
    assert_eq!(s.entity_count(), 12);
    s.undo();
    assert_eq!(s.entity_count(), 0);

    for (item, reason) in [
        (json!({ "asset": "@licorne", "at": [0, 0] }), "introuvable"),
        (
            json!({ "asset": "../secret.glb", "at": [0, 0] }),
            "introuvable",
        ),
        (json!({ "asset": "@table" }), "« at »"),
        (json!({ "asset": "@table", "on": 99, "at": [0, 0] }), "99"),
        (
            json!({ "asset": "notes.txt", "at": [0, 0] }),
            "ne se pose pas",
        ),
    ] {
        let e = call(&mut s, "place_assets", json!({ "items": [item] })).unwrap_err();
        assert!(e.contains(reason) && e.contains("items[0]"), "{e}");
        assert_eq!(s.entity_count(), 0);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn several_objects_move_copy_and_group_together() {
    let (mut s, dir) = editor("ensemble");
    let ids = place(
        &mut s,
        json!([
            { "asset": "@table", "at": [0, 0] },
            { "asset": "@chaise", "at": [2, 0], "parent": null },
            { "asset": "@cube", "at": [0, 3, 6], "rest": false }
        ]),
    );
    let pair = json!([ids[0], ids[1]]);
    call(
        &mut s,
        "move_entities",
        json!({ "ids": pair, "by": [0, 0, 1], "turn": 90 }),
    )
    .unwrap();
    // Un quart de tour autour de leur centre (1, 0, 0), puis un mètre plus loin.
    near(at(&mut s, ids[0]).translation, [1.0, 0.0, 2.0]);
    near(at(&mut s, ids[1]).translation, [1.0, 0.0, 0.0]);
    assert!((at(&mut s, ids[1]).rotation.y - 90.0).abs() < 1e-3);
    s.undo();
    near(at(&mut s, ids[0]).translation, [0.0, 0.0, 0.0]);

    let group = call(
        &mut s,
        "group_entities",
        json!({ "ids": pair, "name": "coin repas" }),
    );
    let group = group.unwrap()["id"].as_u64().unwrap();
    call(
        &mut s,
        "move_entities",
        json!({ "ids": [group], "by": [3, 0, 0] }),
    )
    .unwrap();
    near(at(&mut s, ids[1]).translation, [5.0, 0.0, 0.0]);

    // La copie d'un groupe garde ses propres objets attachés.
    let args = json!({ "ids": [group], "copies": 2, "offset": [0, 0, 4] });
    let copies = call(&mut s, "duplicate_entities", args).unwrap();
    let last = copies["ids"][1].as_u64().unwrap();
    near(at(&mut s, last).translation, [4.0, 0.0, 8.0]);
    let entity = s.entity(EntityId(last)).unwrap();
    let children = se_ecs::children_of(&s.engine.world, entity);
    assert_eq!(children.len(), 2);
    let world = &s.engine.world;
    let child = world.get::<Transform3d>(children[0]).unwrap();
    near(child.translation, [3.0, 0.0, 8.0]);
    assert_eq!(s.entity_count(), 10);
    let names = s.entity_names();
    for name in ["coin repas 3", "table"] {
        assert!(names.iter().any(|n| n == name), "{names:?}");
    }

    // Déplacer un groupe et un de ses objets : l'objet ne bouge pas deux fois.
    call(
        &mut s,
        "move_entities",
        json!({ "ids": [group, ids[0]], "by": [1, 0, 0] }),
    )
    .unwrap();
    near(at(&mut s, ids[0]).translation, [4.0, 0.0, 0.0]);

    call(&mut s, "ungroup_entities", json!({ "ids": [group] })).unwrap();
    near(at(&mut s, ids[0]).translation, [4.0, 0.0, 0.0]);
    let table = s.entity(EntityId(ids[0])).unwrap();
    assert!(s.engine.world.get::<Parent>(table).is_none());
    assert!(s.entity(EntityId(group)).is_none());
    s.undo();
    assert!(s.entity(EntityId(group)).is_some());

    call(&mut s, "drop_entities", json!({ "ids": [ids[2]] })).unwrap();
    near(at(&mut s, ids[2]).translation, [0.0, 0.5, 6.0]);

    call(&mut s, "select_entities", json!({ "ids": pair })).unwrap();
    let selection = call(&mut s, "get_selection", json!({})).unwrap();
    assert_eq!(selection[1]["name"], "chaise");
    s.delete_selected();
    assert_eq!(s.entity_count(), 8);
    s.undo();
    assert_eq!(s.entity_count(), 10);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn assets_are_found_without_accents_and_placed_in_2d() {
    let (mut s, dir) = editor("chercher");
    let image = image::RgbaImage::from_pixel(64, 32, image::Rgba([255, 0, 0, 255]));
    image.save(dir.join("assets/Étoile.png")).unwrap();
    let found = call(&mut s, "search_assets", json!({ "query": "ETAGERE" })).unwrap();
    assert_eq!(found["assets"][0]["asset"], "@etagere");
    assert_eq!(found["assets"][0]["size"], json!([0.8, 1.8, 0.3]));
    let found = call(&mut s, "search_assets", json!({ "kind": "decoration" })).unwrap();
    assert_eq!(found["total"], 7);
    let found = call(&mut s, "search_assets", json!({ "query": "etoile" })).unwrap();
    assert_eq!(found["assets"][0]["kind"], "image");

    let id = place(
        &mut s,
        json!([{ "asset": "Étoile.png", "at": [3, 2], "rotation": 90 }]),
    )[0];
    let entity = s.entity(EntityId(id)).unwrap();
    let sprite = s.engine.world.get::<se_ecs::Sprite>(entity).unwrap();
    assert_eq!(sprite.size, glam::Vec2::new(1.0, 0.5));
    let t = s.engine.world.get::<se_ecs::Transform>(entity).unwrap();
    assert!((t.rotation - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    let e = call(
        &mut s,
        "place_assets",
        json!({ "items": [{ "asset": "@chaise", "at": [0, 0] }] }),
    );
    assert!(e.unwrap_err().contains("scène est en 2D"));

    let snap = call(&mut s, "set_snap", json!({ "grid": 0.5, "surfaces": true })).unwrap();
    assert_eq!(
        snap,
        json!({ "on": true, "grid": 0.5, "angle": 15.0, "surfaces": true })
    );
    assert!(call(&mut s, "set_snap", json!({ "grid": 0 })).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

/// Phase 113 : la même pièce, montée au centre puis à 100 km, est la même au dixième de millimètre.
#[test]
fn far_from_the_center_everything_is_placed_the_same() {
    let build = |name: &str, x: f64, z: f64| {
        let (mut s, dir) = editor(name);
        let ids = place(
            &mut s,
            json!([
                { "asset": "@sol", "at": [x, z] },
                { "asset": "@table", "at": [x + 1.1, z + 0.7] },
                { "asset": "@livres", "at": [x + 1.1, z + 0.7] },
                { "asset": "@plante", "on": "#1", "at": [0.5, 0] },
                { "asset": "@mur", "at": [x, z - 2.0] },
                { "asset": "@tableau", "against": "#4", "at": [x + 0.53, 1.6, z] },
                { "asset": "@cube", "at": [x + 0.3, 3, z + 1.3], "rest": false, "scale": 0.5 }
            ]),
        );
        let cube = ids[6];
        let turned = [ids[1], ids[2]];
        call(
            &mut s,
            "move_entities",
            json!({ "ids": turned, "by": [0.013, 0, 0.027], "turn": 30 }),
        )
        .unwrap();
        call(&mut s, "drop_entities", json!({ "ids": [cube] })).unwrap();
        let copy = call(
            &mut s,
            "duplicate_entities",
            json!({ "ids": [cube], "offset": [0.007, 0, 0] }),
        )
        .unwrap();
        let copy = copy["ids"][0].as_u64().unwrap();
        let group = call(&mut s, "group_entities", json!({ "ids": [cube, copy] })).unwrap();
        let group = group["id"].as_u64().unwrap();
        let origin = glam::DVec3::new(x, 0.0, z);
        let places: Vec<_> = ids
            .into_iter()
            .chain([copy, group])
            .map(|id| at(&mut s, id).position() - origin)
            .collect();
        let _ = std::fs::remove_dir_all(dir);
        places
    };
    let center = build("pres", 0.0, 0.0);
    let far = build("loin", 100_000.0, -70_000.0);
    for (i, (a, b)) in center.iter().zip(&far).enumerate() {
        assert!((*a - *b).length() < 1.5e-4, "objet {i} : {a} et {b}");
    }
}
