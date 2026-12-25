//! Phase 31 : l'IA pilote l'animation avancée uniquement par MCP — graphe `.seanimgraph`
//! (création, validation, paramètres), émote, IK des pieds, interaction à deux, ragdoll,
//! retargeting — et chaque modification est annulable.

#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicU32, Ordering};

use se_anim::{AnimGraph, Emote, FootIk, Interaction, Ragdoll, install_anim};
use se_command::{CommandHistory, EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::Transform3d;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new() -> Self {
        // Un dossier par essai : ils tournent en parallèle et effacent le leur.
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let assets = std::env::temp_dir().join(format!(
            "se_anim_mcp_{}_{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("models")).unwrap();
        let source = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/models/personnage.glb");
        std::fs::copy(source, assets.join("models/personnage.glb")).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        install_anim(&mut engine, &assets, true).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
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
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let out = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        out.iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => {
                    Some(serde_json::from_str(t).unwrap_or(Value::String(t.clone())))
                }
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Png(_) => None,
            })
            .unwrap_or(Value::Null)
    }

    fn err(&mut self, tool: &str, args: Value) -> String {
        self.call(tool, args.clone())
            .err()
            .unwrap_or_else(|| panic!("{tool} {args} aurait dû échouer"))
    }

    fn get<T: se_ecs::component::Component + Clone>(&mut self, id: u64) -> Option<T> {
        let e = entity_by_id(&mut self.engine.world, EntityId(id)).unwrap();
        self.engine.world.get::<T>(e).cloned()
    }
}

#[test]
fn ai_drives_advanced_animation_through_mcp() {
    let mut h = Harness::new();
    let graph = "anim/joueur.seanimgraph";

    // Graphe : création depuis le modèle, confirmation avant écrasement, validation.
    let created = h.ok("anim_graph_create", json!({"path": graph}));
    assert!(
        created["states"].as_array().unwrap().len() >= 3,
        "{created}"
    );
    assert!(h.assets.join(graph).is_file());
    let err = h.err("anim_graph_create", json!({"path": graph}));
    assert!(err.contains("confirm"), "{err}");
    let bad = json!({"version": 1, "entry": "voler", "states": {
        "marcher": {"motion": {"clip": {"name": "marche"}}}}});
    let err = h.err(
        "anim_graph_set",
        json!({"path": graph, "graph": bad, "confirm": true}),
    );
    assert!(err.contains("voler") && err.contains("marcher"), "{err}");
    let good = json!({"version": 1,
        "parameters": {"vitesse": {"kind": "float"}, "saluer": {"kind": "trigger"}},
        "entry": "sol",
        "states": {
            "sol": {"motion": {"blend1d": {"parameter": "vitesse", "children": [
                {"clip": "repos", "at": 0.0}, {"clip": "marche", "at": 1.1}, {"clip": "course", "at": 2.3}]}}},
            "salut": {"motion": {"clip": {"name": "salut", "looping": false}}}},
        "transitions": [
            {"from": "sol", "to": "salut", "conditions": [{"parameter": "saluer"}], "duration": 0.2},
            {"from": "salut", "to": "sol", "exit_time": 1.0, "duration": 0.3}]});
    let set = h.ok(
        "anim_graph_set",
        json!({"path": graph, "graph": good, "model": "models/personnage.glb", "confirm": true}),
    );
    assert_eq!(set["warnings"], json!([]), "{set}");

    // Deux personnages.
    let mut ids = Vec::new();
    for x in [0.0, 3.0] {
        let out = h.ok(
            "create_entity",
            json!({"components": {
                "Model3d": {"model": "models/personnage.glb"},
                "Transform3d": {"translation": [x, 0.0, 0.0]}}}),
        );
        ids.push(out["id"].as_u64().unwrap());
    }
    let (a, b) = (ids[0], ids[1]);

    // Paramètres : ajout du composant, erreur lisible, déclencheur consommé.
    h.ok(
        "anim_set_param",
        json!({"id": a, "name": "vitesse", "value": 1.1, "graph": graph}),
    );
    let err = h.err(
        "anim_set_param",
        json!({"id": a, "name": "sauter", "value": 1}),
    );
    assert!(
        err.contains("sauter") && err.contains("saluer, vitesse"),
        "{err}"
    );
    h.ok("step", json!({"n": 10}));
    let g: AnimGraph = h.get(a).unwrap();
    assert_eq!(g.state, "sol");
    assert!(
        (g.phase - 0.5).abs() < 0.02,
        "marche : 1 cycle/s, {}",
        g.phase
    );
    h.ok(
        "anim_set_param",
        json!({"id": a, "name": "saluer", "value": 1}),
    );
    h.ok("step", json!({"n": 1}));
    let g: AnimGraph = h.get(a).unwrap();
    assert_eq!((g.state.as_str(), g.params["saluer"]), ("salut", 0.0));

    // Émote sur le haut du corps, retirée à la fin du clip (2 s).
    let err = h.err("anim_play_emote", json!({"id": b, "clip": "danser"}));
    assert!(err.contains("danser") && err.contains("salut"), "{err}");
    h.ok(
        "anim_play_emote",
        json!({"id": b, "clip": "salut", "mask": ["torse"]}),
    );
    assert!(h.get::<Emote>(b).is_some());
    h.ok("step", json!({"n": 41}));
    assert!(h.get::<Emote>(b).is_none(), "émote retirée");

    // IK des pieds : deux pieds en appui sur un sol plat.
    h.ok("anim_foot_ik", json!({"id": b, "enabled": true}));
    h.ok("step", json!({"n": 3}));
    let fik: FootIk = h.get(b).unwrap();
    assert_eq!(fik.feet.len(), 2);
    assert!(fik.feet.iter().all(|f| f.planted), "{fik:?}");

    // Interaction : face à face, puis retirée après 3 s ; annulable.
    let out = h.ok("anim_start_interaction", json!({"a": a, "b": b}));
    assert_eq!(out["warnings"], json!([]), "{out}");
    h.ok("step", json!({"n": 2}));
    let ia: Interaction = h.get(a).unwrap();
    assert!(ia.started());
    let (ta, tb): (Transform3d, Transform3d) = (h.get(a).unwrap(), h.get(b).unwrap());
    assert!((ta.translation.distance(tb.translation) - 0.65).abs() < 1e-3);
    assert!((ta.forward() - (tb.translation - ta.translation).normalize()).length() < 1e-3);
    let inspect = h.ok("anim_inspect", json!({"id": a}));
    let joints = inspect["joints_world"].as_object().unwrap();
    assert!(joints.contains_key("main.G") && joints.contains_key("pied.D"));
    h.ok("step", json!({"n": 60}));
    assert!(h.get::<Interaction>(a).is_none() && h.get::<Interaction>(b).is_none());

    // Ragdoll : le corps tombe au sol (hauteur ≈ 0) ; undo coupe le ragdoll.
    h.ok(
        "anim_ragdoll",
        json!({"id": b, "impulse": [0.0, 0.0, -2.0]}),
    );
    h.ok("step", json!({"n": 60}));
    let rag: Ragdoll = h.get(b).unwrap();
    let top = rag.points.iter().map(|p| p[1]).fold(f32::MIN, f32::max);
    assert!(top < 0.6, "plus haut point du ragdoll : {top}");
    h.ok("undo", json!({}));
    assert!(h.get::<Ragdoll>(b).is_none());

    // Retargeting : correspondance d'os (modèle sur lui-même : identité).
    let map = h.ok(
        "anim_retarget",
        json!({"source": "models/personnage.glb", "target": "models/personnage.glb"}),
    );
    assert_eq!(map["mirrored"], json!(false));
    assert!(map["pairs"].as_array().unwrap().len() >= 15, "{map}");
    let _ = std::fs::remove_dir_all(&h.assets);
}

/// Phase 33 bis : ragdoll actif piloté par MCP (réglages, croc-en-jambe, état), annulable.
#[test]
fn ai_drives_active_ragdoll_through_mcp() {
    let mut h = Harness::new();
    let out = h.ok(
        "create_entity",
        json!({"components": {
            "Model3d": {"model": "models/personnage.glb"},
            "Transform3d": {"translation": [0.0, 0.0, 0.0]}}}),
    );
    let id = out["id"].as_u64().unwrap();
    let err = h.err("ragdoll_state", json!({"id": id}));
    assert!(err.contains("ragdoll_settings"), "{err}");
    h.ok(
        "ragdoll_settings",
        json!({"id": id, "strength": 0.5, "down_time": 0.8}),
    );
    let rag = h.get::<se_anim::ActiveRagdoll>(id).unwrap();
    assert_eq!((rag.strength, rag.down_time), (0.5, 0.8));
    let err = h.err("ragdoll_push", json!({"id": id, "velocity": [1.0]}));
    assert!(err.contains("[x, y, z]"), "{err}");
    h.ok(
        "ragdoll_trip",
        json!({"id": id, "direction": [0.0, 0.0, 2.0]}),
    );
    h.run = RunState { paused: false };
    for _ in 0..20 {
        h.engine.tick();
    }
    let state = h.ok("ragdoll_state", json!({"id": id}));
    assert_eq!(state["falls"], 1, "{state}");
    assert_ne!(state["state"], "standing", "{state}");
    // Annulable : création + réglages + croc-en-jambe dans l'historique.
    assert!(h.history.undo_len() >= 3, "{}", h.history.undo_len());
}

/// Phase 190 : « ce personnage marche-t-il bien ? » : le tableau, ce qui cloche, une image, et la
/// mesure pendant que le jeu tourne.
#[test]
fn ai_checks_how_a_character_walks() {
    let mut h = Harness::new();
    let id = h.ok(
        "create_entity",
        json!({ "name": "Marcheur", "components": {
            "Transform3d": {}, "Model3d": { "model": "models/personnage.glb" } } }),
    )["id"]
        .as_u64()
        .unwrap();
    let on = h.ok("anim_stride", json!({ "id": id }));
    assert!(on["leg_m"].as_f64().unwrap() > 0.5, "{on}");
    let e = entity_by_id(&mut h.engine.world, EntityId(id)).unwrap();
    assert!(h.engine.world.get::<se_anim::Stride>(e).is_some());

    let out = h.call("gait_check", json!({ "id": id })).unwrap();
    assert!(
        matches!(&out[0], ToolContent::Png(png) if png.starts_with(b"\x89PNG")),
        "une planche de poses"
    );
    if let (Ok(dir), ToolContent::Png(png)) = (std::env::var("SE_SHOT_DIR"), &out[0]) {
        std::fs::write(std::path::Path::new(&dir).join("gait_check.png"), png).unwrap();
    }
    let table = h.ok("gait_check", json!({ "id": id }));
    assert_eq!(table["walks_well"], true, "{table}");
    assert_eq!(table["trials"].as_array().unwrap().len(), 5);
    assert_eq!(table["problems"], json!([]));

    // Un personnage qui glisse sans bouger les jambes : l'outil dit ce qui cloche.
    h.ok("anim_stride", json!({ "id": id, "enabled": false }));
    h.ok("gait_watch", json!({ "id": id, "seconds": 2.0 }));
    let mut walk = |h: &mut Harness| {
        for _ in 0..60 {
            h.engine
                .world
                .get_mut::<Transform3d>(e)
                .unwrap()
                .translation
                .z -= 1.11 / 20.0;
            h.engine.run_ticks(1);
        }
    };
    walk(&mut h);
    let bad = h.ok("gait_watch", json!({ "id": id }));
    assert_eq!(bad["result"]["good"], false, "{bad}");
    assert!(!bad["result"]["problems"].as_array().unwrap().is_empty());

    // Avec la foulée du moteur, la même mesure est bonne.
    h.ok("anim_stride", json!({ "id": id }));
    walk(&mut h);
    walk(&mut h);
    let good = h.ok("gait_watch", json!({ "id": id }));
    assert_eq!(good["result"]["good"], true, "{good}");
    let last = h.ok("gait_watch", json!({ "id": id, "stop": true }));
    assert_eq!(last["watching"], false);
    assert!(h.engine.world.get::<se_anim::GaitProbe>(e).is_none());

    let error = h.call("gait_check", json!({ "id": 99 })).unwrap_err();
    assert!(error.contains("99"), "{error}");
}
