//! Validation phase 14 (partie automatisable) : l'IA crée par MCP un objet 32×32 animé
//! (4 frames), le pose dans la scène, et l'animation tourne en jeu sans redémarrage ; une
//! retouche ultérieure (comme celle d'un humain dans le panneau) est relue à chaud, et undo
//! annule les écritures de l'IA.

#![allow(clippy::unwrap_used)]

use se_command::{CommandHistory, CommandSource, entity_by_id, existing_ids};
use se_core::Engine;
use se_ecs::Sprite;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_pixel::{AnimLibrary, PixelEditor, Rgba, Tool, animate_sprites, register_pixel_components};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let assets =
            std::env::temp_dir().join(format!("se_pixel_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        register_pixel_components(&mut engine.registry).unwrap();
        engine.world.insert_resource(AnimLibrary::new(&assets));
        engine.add_fixed_systems(animate_sprites);
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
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

    fn ok(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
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

/// Pièce : disque orange dont un reflet se déplace d'une frame à l'autre.
fn draw_coin(h: &mut Harness) {
    for frame in 0..4 {
        let shine = 10 + frame * 4;
        h.ok(
            "sprite_draw",
            json!({"path": "sprites/piece.sesprite", "frame": frame, "ops": [
                {"op": "circle", "center": [15, 15], "radius": 13, "color": "#f2c14e"},
                {"op": "circle", "center": [15, 15], "radius": 13, "filled": false, "color": "#7a2f2f"},
                {"op": "line", "from": [shine, 6], "to": [shine, 24], "color": "#f4f1ea"}
            ]}),
        );
    }
}

fn sprite_region(h: &mut Harness, id: u64) -> [u32; 4] {
    let e = entity_by_id(&mut h.engine.world, se_command::EntityId(id)).unwrap();
    h.engine.world.get::<Sprite>(e).unwrap().region.unwrap()
}

#[test]
fn ai_creates_animated_32px_object_that_runs_in_game_without_restart() {
    let mut h = Harness::new("valid");
    let created = h.ok(
        "sprite_create",
        json!({"path": "sprites/piece.sesprite", "width": 32, "height": 32, "frames": 4}),
    );
    assert_eq!(json_of(&created)["frames"], 4);
    draw_coin(&mut h);
    h.ok(
        "anim_set_timing",
        json!({"path": "sprites/piece.sesprite", "duration_ms": 150}),
    );
    let generated = h.ok(
        "anim_generate",
        json!({"path": "sprites/piece.sesprite",
               "clips": [{"name": "tourne", "from": 0, "to": 3, "looping": true}]}),
    );
    let components = json_of(&generated)["components"].clone();
    assert_eq!(components["Sprite"]["image"], "sprites/piece.png");

    // Aperçu pour que l'IA vérifie son dessin.
    let preview = h.ok("sprite_preview", json!({"path": "sprites/piece.sesprite"}));
    assert!(matches!(&preview[0], ToolContent::Png(p) if p.starts_with(b"\x89PNG")));

    // L'objet est posé dans la scène qui tourne déjà : aucun redémarrage.
    let made = h.ok("create_entity", json!({"components": components}));
    let id = json_of(&made)["id"].as_u64().unwrap();
    h.engine.run_ticks(1);
    assert_eq!(sprite_region(&mut h, id), [0, 0, 32, 32]);
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..12 {
        h.engine.run_ticks(1);
        seen.insert(sprite_region(&mut h, id)[0]);
    }
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [0, 32, 64, 96],
        "4 frames jouées"
    );

    // La spritesheet exportée contient bien les 4 frames.
    let sheet =
        se_pixel::Canvas::from_png(&std::fs::read(h.assets.join("sprites/piece.png")).unwrap())
            .unwrap();
    assert_eq!((sheet.width(), sheet.height()), (128, 32));
    assert_eq!(sheet.get(15, 15), Some(Rgba::parse("#f2c14e").unwrap()));

    // Un humain retouche ensuite dans le panneau : nouvelle frame, relue à chaud par le jeu.
    let mut editor = PixelEditor::open(&h.assets, "sprites/piece.sesprite").unwrap();
    assert_eq!(editor.doc.frames.len(), 4);
    editor.frame = 3;
    let cmd = editor.add_frame().unwrap().unwrap();
    h.history
        .execute(
            &mut h.engine.world,
            &h.engine.registry,
            CommandSource::Editor,
            cmd,
        )
        .unwrap();
    editor.tool = Tool::Fill;
    editor.primary = Rgba::rgb(123, 216, 143);
    editor.pointer_down(15, 15, false);
    let cmd = editor.pointer_up().unwrap().unwrap();
    h.history
        .execute(
            &mut h.engine.world,
            &h.engine.registry,
            CommandSource::Editor,
            cmd,
        )
        .unwrap();
    // Le clip « tourne » s'étend à la nouvelle frame ; le jeu relit le .seanim (≤ 10 ticks).
    let mut seen = std::collections::BTreeSet::new();
    for _ in 0..60 {
        h.engine.run_ticks(1);
        seen.insert(sprite_region(&mut h, id)[0]);
    }
    assert!(
        seen.contains(&128),
        "la 5e frame ajoutée dans le panneau est jouée : {seen:?}"
    );

    // Undo ×2 (retouches humaines) puis undo de create_entity.
    for _ in 0..3 {
        h.history
            .undo(
                &mut h.engine.world,
                &h.engine.registry,
                CommandSource::Editor,
            )
            .unwrap();
    }
    assert!(existing_ids(&mut h.engine.world).is_empty());
    let back = h.ok("sprite_preview", json!({"path": "sprites/piece.sesprite"}));
    assert_eq!(json_of(&back)["frames"], 4);
    let _ = std::fs::remove_dir_all(&h.assets);
}

#[test]
fn readable_errors_and_undo_of_creation() {
    let mut h = Harness::new("errors");
    let err = h
        .call("sprite_draw", json!({"path": "absent.sesprite", "ops": []}))
        .unwrap_err();
    assert!(err.contains("sprite_create"), "{err}");
    let err = h
        .call(
            "sprite_create",
            json!({"path": "../x.sesprite", "width": 8, "height": 8}),
        )
        .unwrap_err();
    assert!(err.contains("refusé"), "{err}");
    h.ok(
        "sprite_create",
        json!({"path": "a.sesprite", "width": 8, "height": 8, "fill": "#ff0000"}),
    );
    let err = h
        .call(
            "sprite_create",
            json!({"path": "a.sesprite", "width": 8, "height": 8}),
        )
        .unwrap_err();
    assert!(err.contains("confirm"), "{err}");
    let err = h
        .call(
            "sprite_draw",
            json!({"path": "a.sesprite", "frame": 3, "ops": []}),
        )
        .unwrap_err();
    assert!(err.contains("frame 3") && err.contains("0 à 0"), "{err}");
    let err = h
        .call(
            "sprite_draw",
            json!({"path": "a.sesprite", "ops": [{"op": "spray"}]}),
        )
        .unwrap_err();
    assert!(err.contains("rows") && err.contains("spray"), "{err}");
    let err = h
        .call(
            "sprite_recolor",
            json!({"path": "a.sesprite", "from": "#00ff00", "to": "#000"}),
        )
        .unwrap_err();
    assert!(err.contains("#ff0000"), "{err}");
    let ok = h.ok(
        "sprite_recolor",
        json!({"path": "a.sesprite", "from": "#ff0000", "to": "#0000ff"}),
    );
    assert!(matches!(&ok[0], ToolContent::Text(t) if t.starts_with("64 pixel")));
    assert!(
        h.ok(
            "anim_add_frame",
            json!({"path": "a.sesprite", "copy_from": 0})
        )
        .len()
            == 1
    );

    // Undo de toutes les écritures de l'IA : plus aucun fichier.
    while h
        .history
        .undo(
            &mut h.engine.world,
            &h.engine.registry,
            CommandSource::Editor,
        )
        .is_ok()
    {}
    for f in ["a.sesprite", "a.png", "a.seanim"] {
        assert!(!h.assets.join(f).exists(), "{f} doit avoir disparu");
    }
    assert!(
        h.log
            .entries()
            .any(|e| e.tool == "sprite_recolor" && e.result.is_err())
    );
    let _ = std::fs::remove_dir_all(&h.assets);
}
