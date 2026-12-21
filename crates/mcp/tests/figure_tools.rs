//! Phase 77 : l'IA crée des personnages réalistes par MCP — Figure depuis une description,
//! modification partielle (annulable), sauvegarde `.sefigure`, LOD et carte de peau.

#![allow(clippy::unwrap_used)]

use se_character::{Character, Figure};
use se_command::{CommandHistory, EntityId, entity_by_id};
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
        let assets = std::env::temp_dir().join(format!("se_figure_mcp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(assets.join("characters")).unwrap();
        let source = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/characters/catalog.json");
        std::fs::copy(source, assets.join("characters/catalog.json")).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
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

    fn ok(&mut self, tool: &str, args: Value) -> (Value, Vec<ToolContent>) {
        let out = self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"));
        let v = out
            .iter()
            .find_map(|c| match c {
                ToolContent::Text(t) => {
                    Some(serde_json::from_str(t).unwrap_or(Value::String(t.clone())))
                }
                ToolContent::Json(v) => Some(v.clone()),
                ToolContent::Png(_) => None,
            })
            .unwrap_or(Value::Null);
        (v, out)
    }

    fn get<T: bevy_ecs::component::Component + Clone>(&mut self, id: u64) -> T {
        let e = entity_by_id(&mut self.engine.world, EntityId(id)).unwrap();
        self.engine.world.get::<T>(e).cloned().unwrap()
    }
}

#[test]
fn ai_creates_realistic_characters_through_mcp() {
    let mut h = Harness::new();
    let (created, _) = h.ok(
        "figure_create",
        json!({ "description": "un vieil homme chauve avec une barbe longue, costaud, yeux bleus, en pull", "seed": 4 }),
    );
    let id = created["id"].as_u64().unwrap();
    assert!(
        created["understood"].as_array().unwrap().len() >= 5,
        "{created}"
    );
    let fig: Figure = h.get(id);
    assert_eq!(fig.hair.style, "chauve");
    assert_eq!(fig.hair.barbe, "longue");
    assert!(fig.age >= 70 && fig.feminite < 0.5);
    let ch: Character = h.get(id);
    assert_eq!(ch.parts["corps"], "corps_costaud");
    assert_eq!(ch.parts["haut"], "haut_pull");
    assert!(!ch.parts.contains_key("cheveux"));

    // Modification partielle : Figure et Character changent ensemble, un seul undo.
    h.ok(
        "figure_set",
        json!({ "id": id, "patch": { "hair": { "style": "long", "longueur": 0.4 }, "body": { "poids": -0.9, "muscles": -0.5 } } }),
    );
    assert_eq!(h.get::<Character>(id).parts["cheveux"], "cheveux_longs");
    assert_eq!(h.get::<Character>(id).parts["corps"], "corps_mince");
    let err = h
        .call(
            "figure_set",
            json!({ "id": id, "patch": { "hair": { "style": "iroquois" } } }),
        )
        .unwrap_err();
    assert!(err.contains("herisse"), "{err}");
    h.ok("undo", json!({}));
    assert_eq!(h.get::<Figure>(id), fig);
    assert_eq!(h.get::<Character>(id), ch);

    // Sauvegarde, confirmation avant écrasement, rechargement.
    h.ok(
        "figure_save",
        json!({ "id": id, "path": "figures/papi.sefigure" }),
    );
    let err = h
        .call(
            "figure_save",
            json!({ "id": id, "path": "figures/papi.sefigure" }),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let (again, _) = h.ok("figure_create", json!({ "from": "figures/papi.sefigure" }));
    let back: Figure = h.get(again["id"].as_u64().unwrap());
    assert_eq!(back, fig);

    // LOD et carte de peau en PNG.
    let (lods, out) = h.ok(
        "figure_lods",
        json!({ "path": "figures/papi.sefigure", "skin_map": true, "size": 64 }),
    );
    assert_eq!(lods["lods"].as_array().unwrap().len(), 5, "{lods}");
    assert_eq!(lods["base_strands"], 0, "chauve : pas de mèches");
    assert!(
        out.iter()
            .any(|c| matches!(c, ToolContent::Png(p) if p.starts_with(b"\x89PNG")))
    );
    let _ = std::fs::remove_dir_all(&h.assets);
}
