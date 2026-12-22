//! Phase 29 pilotée par l'IA : par MCP seulement, l'IA crée une parcelle, construit une
//! maison, la meuble, creuse, sème, abat un arbre, gère propriétaire / colocataires / clés,
//! vérifie les refus lisibles et annule avec `undo`.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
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
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets: std::env::temp_dir().join(format!("se_mcp_building_{}", std::process::id())),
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
        json_of(&out)
    }

    fn uid(&mut self, tool: &str, args: Value) -> u64 {
        self.ok(tool, args)["uid"].as_u64().unwrap()
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            _ => None,
        })
        .unwrap()
}

#[test]
fn ai_builds_furnishes_and_manages_a_house() {
    let mut h = Harness::new();
    let prop = h.uid(
        "property_create",
        json!({ "name": "lot 1", "min": [0, 0], "max": [3, 3] }),
    );
    // Un projet neuf reçoit le modèle des constructions, sinon tout s'affiche en rose vif.
    let cube = h.assets.join(se_building::CUBE_MODEL);
    assert!(cube.is_file());
    h.call("undo", json!({})).unwrap();
    assert!(!cube.exists(), "annulé avec la construction");
    h.call("redo", json!({})).unwrap();
    assert!(cube.is_file());
    // Un joueur prend la parcelle libre.
    h.ok(
        "property_set_owner",
        json!({ "property": prop, "owner": "alice", "as": "alice" }),
    );
    // Changer de propriétaire demande une confirmation.
    let err = h
        .call(
            "property_set_owner",
            json!({ "property": prop, "owner": "bob" }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    // Bob n'a pas le droit de construire chez alice : refus lisible.
    let err = h
        .call(
            "build_place",
            json!({ "kind": "foundation", "cell": [0, 0, 0], "as": "bob" }),
        )
        .unwrap_err();
    assert!(err.contains("alice"), "{err}");
    for x in 0..2 {
        for z in 0..2 {
            h.ok(
                "build_place",
                json!({ "kind": "foundation", "cell": [x, 0, z], "as": "alice" }),
            );
        }
    }
    let door = h.uid(
        "build_place",
        json!({ "kind": "door", "cell": [0, 0, 0], "rotation": 2, "as": "alice" }),
    );
    h.ok(
        "build_place",
        json!({ "kind": "window", "cell": [1, 0, 0], "rotation": 2 }),
    );
    let err = h
        .call("build_place", json!({ "kind": "roof", "cell": [3, 1, 3] }))
        .unwrap_err();
    assert!(err.contains("soutien"), "{err}");
    h.ok(
        "furniture_place",
        json!({ "kind": "bed", "position": [2.0, 0.0, 2.0], "rotation": 90, "as": "alice" }),
    );
    h.ok(
        "property_add_roommate",
        json!({ "property": prop, "name": "bob", "rights": { "build": false } }),
    );
    h.ok("key_give", json!({ "door": door, "to": "carol" }));
    h.ok(
        "ground_dig",
        json!({ "x": 20.0, "z": 20.0, "radius": 1.5, "depth": 0.5 }),
    );
    h.ok(
        "plant_seed",
        json!({ "species": "radis", "x": 7.5, "z": 7.5 }),
    );
    let tree = h.uid(
        "tree_spawn",
        json!({ "species": "pin", "x": 30.0, "z": 30.0 }),
    );
    let hit = h.ok("tree_chop", json!({ "uid": tree }));
    assert!(hit["summary"].as_str().unwrap().contains("PV"), "{hit}");

    let list = h.ok("building_list", json!({}));
    assert_eq!(list["totals"]["piece"], 6, "{list}");
    assert_eq!(list["totals"]["furniture"], 1);
    assert_eq!(list["totals"]["key"], 1);
    assert_eq!(list["totals"]["plant"], 1);
    assert_eq!(list["totals"]["tree"], 1);
    assert_eq!(list["totals"]["ground_edit"], 1);
    let pieces = h.ok("building_list", json!({ "kind": "piece", "limit": 2 }));
    assert_eq!(pieces["objects"].as_array().unwrap().len(), 2);

    // Démolir sans confirmation : refusé ; une fondation portant un meuble : refusé.
    let err = h.call("build_remove", json!({ "uid": door })).unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    h.ok("build_remove", json!({ "uid": door, "confirm": true }));
    let list = h.ok("building_list", json!({}));
    // La clé disparaît avec la porte.
    assert_eq!(list["totals"]["piece"], 5);
    assert!(list["totals"].get("key").is_none(), "{list}");
    // undo : la porte et sa clé reviennent.
    h.call("undo", json!({})).unwrap();
    let list = h.ok("building_list", json!({}));
    assert_eq!(list["totals"]["piece"], 6, "{list}");
    assert_eq!(list["totals"]["key"], 1);

    let tools = se_mcp::tool_defs();
    for name in [
        "build_place",
        "build_remove",
        "furniture_place",
        "ground_dig",
        "plant_seed",
        "tree_chop",
        "property_set_owner",
        "property_add_roommate",
        "key_give",
        "building_list",
    ] {
        assert!(tools.iter().any(|t| t.name == name), "{name} absent");
    }
}
