//! Phase 42 : catalogue des outils, couverture et outils d'édition ajoutés.
//!
//! - chaque outil déclaré est réellement exécuté (aucun « outil inconnu ») ;
//! - chaque outil a un groupe, une description et un schéma objet ;
//! - `find_tools`, `tool_coverage`, `new_scene`, `remove_component`, calques et frames.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::{CommandHistory, existing_ids};
use se_core::Engine;
use se_mcp::{
    AppTools, McpLog, McpRequest, Permission, RunState, ToolContent, ToolContext, ToolDef,
    ToolHints, handle_request, tool_defs, tool_group,
};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<String, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap().map(|content| {
            content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    ToolContent::Json(v) => Some(v.to_string()),
                    ToolContent::Png(_) => None,
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
    }
}

#[test]
fn every_declared_tool_is_implemented() {
    let mut rig = Rig::new("dispatch");
    let defs = tool_defs();
    let mut names: Vec<&str> = defs.iter().map(|d| d.name).collect();
    names.sort_unstable();
    let before = names.len();
    names.dedup();
    assert_eq!(before, names.len(), "nom d'outil en double");
    for def in &defs {
        // Arguments vides : l'outil doit répondre (résultat ou erreur lisible), jamais
        // « outil inconnu ».
        let out = rig.call(def.name, json!({}));
        if let Err(e) = &out {
            assert!(
                !e.contains("à find_tools"),
                "l'outil « {} » est déclaré mais pas exécuté : {e}",
                def.name
            );
            assert!(!e.is_empty(), "« {} » : erreur vide", def.name);
        }
        assert!(
            def.description.len() >= 20,
            "« {} » : description trop courte pour une IA",
            def.name
        );
        assert_eq!(def.schema["type"], "object", "« {} » : schéma", def.name);
        assert_ne!(
            tool_group(def.name),
            "autre",
            "« {} » sans groupe",
            def.name
        );
    }
}

#[test]
fn find_tools_and_coverage() {
    let mut rig = Rig::new("catalog");
    rig.engine.world.insert_resource(AppTools(vec![ToolDef {
        name: "spawn_bots",
        description: "Outil de l'application, pour le test.",
        schema: json!({ "type": "object", "properties": {} }),
        permission: Permission::Run,
        hints: ToolHints::CHANGE,
    }]));
    let groups = rig.call("find_tools", json!({})).unwrap();
    assert!(groups.contains("\"scène\""), "{groups}");
    assert!(
        groups.contains("\"serveur\""),
        "outils d'application : {groups}"
    );
    let found = rig
        .call("find_tools", json!({ "query": "calque" }))
        .unwrap();
    assert!(found.contains("sprite_add_layer"), "{found}");
    let scene = rig.call("find_tools", json!({ "group": "scene" })).unwrap();
    assert!(scene.contains("remove_component"), "{scene}");
    let none = rig
        .call("find_tools", json!({ "query": "zzz" }))
        .unwrap_err();
    assert!(none.contains("groupes existants"), "{none}");
    let coverage = rig.call("tool_coverage", json!({})).unwrap();
    assert!(coverage.contains("domaines couverts"), "{coverage}");
    assert!(coverage.contains("\"build\""), "{coverage}");
}

/// Ce qu'un débutant demande, dans ses mots.
#[test]
fn tools_are_found_with_everyday_words() {
    let mut rig = Rig::new("mots");
    for (query, tool) in [
        ("ajouter un son", "audio"),
        ("ajouter un ennemi", "npc"),
        ("je veux dessiner un sprite", "sprite_"),
        ("exporter mon jeu", "build_game"),
        ("changer le niveau de la scène", "scene"),
        ("ajouter une voiture", "vehicle"),
        ("créer un menu", "ui"),
    ] {
        let found = rig.call("find_tools", json!({ "query": query })).unwrap();
        let found: Value = serde_json::from_str(&found).unwrap();
        let names: Vec<&str> = found["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert!(names.len() <= 15);
        assert!(
            names.iter().take(6).any(|n| n.contains(tool)),
            "« {query} » : {names:?}"
        );
    }
}

/// Les composants s'expliquent sans lire le code du moteur.
#[test]
fn components_are_described() {
    let mut rig = Rig::new("composants");
    let all = rig.call("describe_component", json!({})).unwrap();
    assert!(all.contains("Sprite") && all.contains("others"), "{all}");
    let one = rig
        .call("describe_component", json!({ "name": "Camera3d" }))
        .unwrap();
    assert!(one.contains("fov") && one.contains("target"), "{one}");
    let sprite = rig
        .call("describe_component", json!({ "name": "Sprite" }))
        .unwrap();
    assert!(sprite.contains("@white"), "{sprite}");
    let err = rig
        .call("describe_component", json!({ "name": "Camera4d" }))
        .unwrap_err();
    assert!(err.contains("Camera3d"), "{err}");
    let err = rig.call("get_components", json!({})).unwrap_err();
    assert!(
        err.contains("get_component,") || err.contains("get_component ;"),
        "{err}"
    );
}

/// Une faute de frappe dans un paramètre se voit, que l'outil réussisse ou non.
#[test]
fn unknown_parameters_are_reported() {
    let mut rig = Rig::new("inconnus");
    let done = rig.call("step", json!({ "ticks": 3 })).unwrap();
    assert!(done.contains("« ticks »"), "{done}");
    assert!(done.contains("Paramètres acceptés : n"), "{done}");
    let err = rig
        .call("get_component", json!({ "entity": 1 }))
        .unwrap_err();
    assert!(err.contains("« entity »") && err.contains("id"), "{err}");
    let clean = rig.call("step", json!({ "n": 1 })).unwrap();
    assert!(!clean.contains("inconnu"), "{clean}");
}

/// Un nom d'outil deviné mène d'abord à l'outil qui fait la même chose.
#[test]
fn a_guessed_tool_name_leads_to_the_right_one() {
    let mut rig = Rig::new("devine");
    for (guess, right) in [
        ("open_scene", "load_scene"),
        ("add_entity", "create_entity"),
        ("remove_entity", "delete_entity"),
    ] {
        let err = rig.call(guess, json!({})).unwrap_err();
        assert!(err.contains(&format!("proches : {right}")), "{err}");
    }
}

#[test]
fn new_scene_and_remove_component() {
    let mut rig = Rig::new("editing");
    for i in 0..3 {
        rig.call(
            "create_entity",
            json!({ "components": { "Name": format!("e{i}"), "Transform": { "translation": [0, 0] } } }),
        )
        .unwrap();
    }
    let err = rig
        .call("remove_component", json!({ "id": 1, "name": "Sprite" }))
        .unwrap_err();
    assert!(err.contains("Sprite"), "{err}");
    rig.call("remove_component", json!({ "id": 1, "name": "Transform" }))
        .unwrap();
    let left = rig.call("get_component", json!({ "id": 1 })).unwrap();
    assert!(!left.contains("Transform"), "{left}");

    let err = rig.call("new_scene", json!({})).unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    rig.call("new_scene", json!({ "confirm": true })).unwrap();
    assert!(existing_ids(&mut rig.engine.world).is_empty());
    rig.call("undo", json!({})).unwrap();
    assert_eq!(existing_ids(&mut rig.engine.world).len(), 3);
}

#[test]
fn layers_and_frames() {
    let mut rig = Rig::new("pixel_layers");
    rig.call(
        "sprite_create",
        json!({ "path": "s/a.sesprite", "width": 4, "height": 4, "frames": 2 }),
    )
    .unwrap();
    let out = rig
        .call(
            "sprite_add_layer",
            json!({ "path": "s/a.sesprite", "name": "ombre" }),
        )
        .unwrap();
    assert!(out.contains("calque 1"), "{out}");
    let err = rig
        .call(
            "anim_remove_frame",
            json!({ "path": "s/a.sesprite", "frame": 1 }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    rig.call(
        "anim_remove_frame",
        json!({ "path": "s/a.sesprite", "frame": 1, "confirm": true }),
    )
    .unwrap();
    let set = rig
        .call(
            "sprite_set_layer",
            json!({ "path": "s/a.sesprite", "layer": 1, "visible": false, "opacity": 128 }),
        )
        .unwrap();
    assert!(set.contains("opacité 128"), "{set}");
    rig.call(
        "sprite_remove_layer",
        json!({ "path": "s/a.sesprite", "layer": 1, "confirm": true }),
    )
    .unwrap();
    let info = rig
        .call("sprite_preview", json!({ "path": "s/a.sesprite" }))
        .unwrap();
    assert!(info.contains("\"frames\""), "{info}");
    let err = rig
        .call(
            "anim_remove_frame",
            json!({ "path": "s/a.sesprite", "frame": 0, "confirm": true }),
        )
        .unwrap_err();
    assert!(!err.is_empty());
}

/// Phase 98 : profil CPU du tick lisible par l'IA.
#[test]
fn get_tick_profile_reports_stages() {
    let mut rig = Rig::new("tick_profile");
    let empty = rig.call("get_tick_profile", json!({})).unwrap();
    assert!(empty.contains("aucun tick"), "{empty}");
    rig.call("step", json!({ "n": 12 })).unwrap();
    let text = rig.call("get_tick_profile", json!({})).unwrap();
    assert!(text.starts_with("tick : moyenne"), "{text}");
    assert!(text.contains("budget 50.0 ms"), "{text}");
    assert!(text.contains("advance_animators"), "{text}");
    let json_line = text.lines().last().unwrap();
    let report: Value = serde_json::from_str(json_line).unwrap();
    assert_eq!(report["ticks"], 12);
    assert!(text.contains("ECS, autour des systèmes"), "{text}");
    let share = report["ecs_share"].as_f64().unwrap();
    assert!(report["ecs_ms"].as_f64().unwrap() > 0.0, "{report}");
    assert!((0.0..=1.0).contains(&share), "{report}");
    let top = rig.call("get_tick_profile", json!({ "top": 1 })).unwrap();
    let report: Value = serde_json::from_str(top.lines().last().unwrap()).unwrap();
    assert_eq!(report["stages"].as_array().unwrap().len(), 1);
}

/// Phase 99 : LOD de simulation réglable par l'IA.
#[test]
fn sim_lod_config_reads_and_updates() {
    let mut rig = Rig::new("sim_lod");
    let text = rig.call("sim_lod_config", json!({})).unwrap();
    assert!(text.contains("inactif"), "{text}");
    let text = rig
        .call(
            "sim_lod_config",
            json!({ "enabled": true, "freeze": 2000.0 }),
        )
        .unwrap();
    assert!(
        text.contains("actif") && text.contains("1 Hz < 2000 m"),
        "{text}"
    );
    let err = rig
        .call("sim_lod_config", json!({ "near": 500.0, "mid": 100.0 }))
        .unwrap_err();
    assert!(err.contains("non croissantes"), "{err}");
    let err = rig
        .call("sim_lod_config", json!({ "vitesse": 3 }))
        .unwrap_err();
    assert!(err.contains("champs"), "{err}");
}

/// Phase 101 : mémoire de l'ECS par composant, lisible par l'IA.
#[test]
fn get_memory_report_lists_components() {
    let mut rig = Rig::new("memory_report");
    let text = rig.call("get_memory_report", json!({})).unwrap();
    assert!(text.starts_with("mémoire de l'ECS : "), "{text}");
    let report: Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert!(report["entities"].as_u64().is_some(), "{text}");
    let top = rig.call("get_memory_report", json!({ "top": 1 })).unwrap();
    let report: Value = serde_json::from_str(top.lines().last().unwrap()).unwrap();
    assert!(report["components"].as_array().unwrap().len() <= 1);
}

#[test]
fn every_domain_is_covered() {
    let mut rig = Rig::new("domains");
    let coverage = rig.call("tool_coverage", json!({})).unwrap();
    let total = se_mcp::DOMAINS.len();
    assert!(
        coverage.starts_with(&format!("{total}/{total} domaines couverts")),
        "{coverage}"
    );
    assert!(!coverage.contains("manquent"), "{coverage}");
}

#[test]
fn light_and_material_tools() {
    let mut rig = Rig::new("lights");
    let sun = rig
        .call("light_add", json!({ "kind": "sun", "intensity": 2 }))
        .unwrap();
    assert!(sun.contains("DirectionalLight"), "{sun}");
    rig.call(
        "light_add",
        json!({ "kind": "point", "position": [1, 2, 3], "name": "torche", "range": 5 }),
    )
    .unwrap();
    rig.call("light_add", json!({ "kind": "2d", "position": [4, 5] }))
        .unwrap();
    let err = rig
        .call("light_add", json!({ "kind": "laser" }))
        .unwrap_err();
    assert!(err.contains("point, sun, 2d"), "{err}");
    let err = rig
        .call("light_add", json!({ "kind": "point", "position": [1, 2] }))
        .unwrap_err();
    assert!(err.contains("3 nombres"), "{err}");

    let list = rig.call("light_list", json!({})).unwrap();
    assert!(list.contains("torche"), "{list}");
    assert!(list.contains("Light2d"), "{list}");
    let lights: Value = serde_json::from_str(&list).unwrap();
    assert_eq!(lights["lights"].as_array().unwrap().len(), 3, "{list}");

    // Phase 121 : projecteur en lumens, tourné vers sa cible, et luminaire mesuré.
    let mut lamps = Rig::new("lamps");
    let spot = lamps
        .call(
            "light_add",
            json!({ "kind": "spot", "position": [0, 3, 0], "lumens": 1500, "angle": 30, "direction": [1, -1, 0] }),
        )
        .unwrap();
    let spot: Value = serde_json::from_str(&spot).unwrap();
    assert_eq!(spot["values"]["kind"], "spot", "{spot}");
    assert!(spot["values"]["range"].as_f64().unwrap() > 50.0, "{spot}");
    let world = &mut lamps.engine.world;
    let forward = world
        .query::<&se_ecs::Transform3d>()
        .iter(world)
        .next()
        .unwrap()
        .forward();
    assert!((forward.x - 0.5f32.sqrt()).abs() < 1e-3, "{forward}");
    assert!((forward.y + 0.5f32.sqrt()).abs() < 1e-3, "{forward}");
    lamps
        .call(
            "light_set",
            json!({ "id": 1, "values": { "direction": [0, 0, 1], "angle": 50 } }),
        )
        .unwrap();
    let list = lamps.call("light_list", json!({})).unwrap();
    assert!(
        list.contains("\"kind\":\"spot\"") || list.contains("\"kind\": \"spot\""),
        "{list}"
    );
    let err = lamps
        .call(
            "light_add",
            json!({ "kind": "point", "position": [0, 3, 0], "ies": "rue.ies" }),
        )
        .unwrap_err();
    assert!(err.contains("rue.ies"), "{err}");
    std::fs::write(
        lamps.assets.join("rue.ies"),
        "IESNA:LM-63-2002\nTILT=NONE\n1 1000 1 3 1 1 2 0 0 0\n1 1 100\n0 45 90\n0\n400 900 0\n",
    )
    .unwrap();
    let street = lamps
        .call(
            "light_add",
            json!({ "kind": "point", "position": [0, 6, 0], "ies": "rue.ies" }),
        )
        .unwrap();
    let street: Value = serde_json::from_str(&street).unwrap();
    // Portée automatique : là où un faisceau de 900 candelas ne donne plus qu'un lux.
    let range = street["values"]["range"].as_f64().unwrap();
    assert!((range - 30.0).abs() < 0.5, "{street}");
    lamps
        .call(
            "lights_add",
            json!({ "lights": [
                { "position": [0, 2, 0], "kind": "panel", "size": [1.2, 0.3], "lumens": 3600 },
                { "position": [1, 2, 0], "kind": "tube" }
            ] }),
        )
        .unwrap();

    // Seuls les champs donnés changent.
    let set = rig
        .call(
            "light_set",
            json!({ "id": 2, "values": { "intensity": 20 } }),
        )
        .unwrap();
    let set: Value = serde_json::from_str(&set).unwrap();
    assert_eq!(set["values"]["intensity"], json!(20.0));
    assert_eq!(set["values"]["range"], json!(5.0));
    let err = rig
        .call("light_set", json!({ "id": 2, "values": { "power": 1 } }))
        .unwrap_err();
    assert!(err.contains("champs valides"), "{err}");
    rig.call("undo", json!({})).unwrap();
    let back = rig
        .call("get_component", json!({ "id": 2, "name": "PointLight" }))
        .unwrap();
    assert!(back.contains("\"intensity\": 8"), "{back}");

    rig.call("create_entity", json!({ "components": { "Name": "cube" } }))
        .unwrap();
    // Trois lumières avant lui : le cube reçoit l'ID 4.
    let id = 4;
    let err = rig
        .call(
            "light_set",
            json!({ "id": id, "values": { "intensity": 1 } }),
        )
        .unwrap_err();
    assert!(err.contains("light_add"), "{err}");
    let mat = rig
        .call(
            "material_set",
            json!({ "id": id, "values": { "roughness": 0.2 } }),
        )
        .unwrap();
    assert!(mat.contains("Material3d"), "{mat}");
    let mat: Value = serde_json::from_str(&mat).unwrap();
    assert!((mat["values"]["roughness"].as_f64().unwrap() - 0.2).abs() < 1e-6);
}

#[test]
fn query_entities_reads_a_big_scene_page_by_page() {
    let mut rig = Rig::new("pages");
    for i in 1..=450 {
        rig.engine
            .world
            .spawn((se_ecs::EntityId(i), se_ecs::Name(format!("objet {i}"))));
    }
    let mut ids = Vec::new();
    let mut args = json!({"name_contains": "objet"});
    loop {
        let page: Value =
            serde_json::from_str(&rig.call("query_entities", args.clone()).unwrap()).unwrap();
        assert_eq!(page["total"], 450);
        for e in page["entities"].as_array().unwrap() {
            ids.push(e["id"].as_u64().unwrap());
        }
        let Some(next) = page["next"]["after"].as_u64() else {
            break;
        };
        args["after"] = json!(next);
    }
    assert_eq!(ids, (1..=450).collect::<Vec<u64>>());
    let page = rig.call("query_entities", json!({"limit": 3})).unwrap();
    let page: Value = serde_json::from_str(&page).unwrap();
    assert_eq!(page["entities"].as_array().unwrap().len(), 3);
    assert_eq!(page["next"]["left"], 447);
    let error = rig.call("query_entities", json!({"limit": 0})).unwrap_err();
    assert!(error.contains("1 à 1000"), "{error}");
}
