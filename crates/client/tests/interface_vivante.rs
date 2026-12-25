//! Phase 144 : interface reliée au monde, créée et vérifiée par les outils MCP. « Ajoute une
//! minimap », « pose un panneau cliquable devant la porte », « change le thème », « mode
//! daltonien ». `SE_INTERFACE_PNG=<dossier>` garde les captures.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::Instant;

use client::capture::Capturer;
use client::{game_ui, pick, world_map, world_panels};
use glam::{Vec2, Vec3};
use se_command::CommandHistory;
use se_core::Engine;
use se_ecs::Transform3d;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_render::{ImageData, TextureFilter};
use se_ui::{FlowEvent, UiFlow, UiInput};
use serde_json::{Value, json};

const SIZE: (u32, u32) = (640, 360);

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    root: PathBuf,
    capturer: Capturer,
    png: Vec<u8>,
}

impl Rig {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui")).unwrap();
        let cube =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/models/building/cube.glb");
        std::fs::copy(cube, root.join("cube.glb")).unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        let (loaded, messages) = game_ui::load_flow(&mut engine.world, &root, None);
        assert!(loaded, "{messages:?}");
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            capturer: Capturer::new(root.clone(), TextureFilter::Linear),
            root,
            png: Vec::new(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
        let capturer = &mut self.capturer;
        let mut capture =
            |engine: &mut Engine, r: &se_mcp::ScreenshotRequest| capturer.capture(engine, r);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.root,
            screenshot: Some(&mut capture),
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        let mut out = Value::Null;
        for c in self
            .call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
        {
            match c {
                ToolContent::Text(t) => out = serde_json::from_str(&t).unwrap_or(Value::String(t)),
                ToolContent::Json(v) => out = v,
                ToolContent::Png(p) => self.png = p,
            }
        }
        out
    }

    fn entity(&mut self, components: Value) -> Value {
        self.ok("create_entity", json!({ "components": components }))["id"].clone()
    }

    fn shot(&mut self, name: &str) -> ImageData {
        self.ok("screenshot", json!({"width": SIZE.0, "height": SIZE.1}));
        if let Ok(dir) = std::env::var("SE_INTERFACE_PNG") {
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(Path::new(&dir).join(name), &self.png).unwrap();
        }
        ImageData::from_png_bytes(&self.png, name).unwrap()
    }

    /// Petite place : sol, caméra au sud qui regarde vers −Z.
    fn scene(&mut self) {
        self.entity(json!({ "Name": "sol",
            "Transform3d": { "translation": [0, -0.05, 0], "scale": [40, 0.1, 40] },
            "Model3d": { "model": "cube.glb", "tint": [0.35, 0.4, 0.35, 1.0] } }));
        self.entity(json!({ "Name": "soleil",
            "DirectionalLight": { "direction": [-0.4, -1, -0.7], "shadows": false } }));
        self.entity(json!({ "Name": "caméra",
            "Transform3d": { "translation": [0, 1.5, 5] },
            "Camera3d": {} }));
    }
}

/// Couleur moyenne du centre de l'image.
fn center(image: &ImageData) -> [f32; 3] {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut sum = [0.0; 3];
    let mut n = 0.0;
    for y in h / 2 - 8..h / 2 + 8 {
        for x in w / 2 - 8..w / 2 + 8 {
            for (c, s) in sum.iter_mut().enumerate() {
                *s += f32::from(image.rgba()[(y * w + x) * 4 + c]);
            }
            n += 1.0;
        }
    }
    sum.map(|s| s / n)
}

fn button(color: &str) -> Value {
    json!({ "version": 1, "name": "borne", "root": {
        "type": "panel", "width": "100%", "height": "100%", "background": color,
        "align": "center", "justify": "end", "children": [
            { "type": "button", "id": "borne.ok", "text": "Ouvrir", "action": "porte",
              "variant": "primary", "width": 240 }] } })
}

#[test]
fn a_screen_stands_in_the_3d_scene_and_answers_clicks() {
    let mut rig = Rig::new("panneau");
    rig.scene();
    let empty = center(&rig.shot("panneau_0_vide.png"));
    rig.ok("ui_write_screen", json!({ "screen": button("#d020d0") }));
    let panel = rig.ok(
        "add_world_panel",
        json!({ "screen": "borne", "position": [0, 1.5, 0], "size": [1.6, 0.9] }),
    );
    let seen = center(&rig.shot("panneau_1.png"));
    let magenta = |c: [f32; 3]| c[0] > 150.0 && c[1] < 90.0 && c[2] > 150.0;
    assert!(magenta(seen) && !magenta(empty), "{seen:?} {empty:?}");

    // Le contenu change : l'image suit, à chaud.
    rig.ok(
        "ui_write_screen",
        json!({ "screen": button("#20d020"), "confirm": true }),
    );
    let green = center(&rig.shot("panneau_2_vert.png"));
    assert!(green[1] > 150.0 && green[0] < 90.0, "{green:?}");

    // Clic du joueur au milieu du bouton, en bas du panneau.
    let aim = |rig: &mut Rig, target: Vec3, click: bool| {
        let world = &mut rig.engine.world;
        let mut view = pick::camera_view(world, Vec2::ZERO, Vec2::new(16.0, 9.0)).unwrap();
        view.dir = (target.as_dvec3() - view.eye).as_vec3().normalize();
        world_panels::pointer(world, &view, click)
    };
    let (over, events) = aim(&mut rig, Vec3::new(0.0, 1.14, 0.0), true);
    assert!(over);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, FlowEvent::Action { action, .. } if action == "porte")),
        "{events:?}"
    );
    let (over, _) = aim(&mut rig, Vec3::new(3.0, 1.5, 0.0), true);
    assert!(!over, "à côté du panneau");

    // Un mur le cache.
    let wall = rig.entity(json!({ "Name": "mur",
        "Transform3d": { "translation": [0, 1.5, 1.5], "scale": [3, 3, 0.2] },
        "Model3d": { "model": "cube.glb", "tint": [0.8, 0.1, 0.1, 1.0] } }));
    let hidden = center(&rig.shot("panneau_3_mur.png"));
    assert!(
        hidden[0] > 200.0 && hidden[1] < 150.0 && hidden[2] < 150.0,
        "le mur rouge : {hidden:?}"
    );
    rig.ok("delete_entity", json!({ "id": wall, "confirm": true }));

    // Il s'annule comme le reste.
    rig.ok(
        "delete_entity",
        json!({ "id": panel["id"], "confirm": true }),
    );
    let gone = center(&rig.shot("panneau_4_retire.png"));
    assert!(!magenta(gone) && gone[0] > 150.0, "{gone:?}");
}

/// Caméra de recul, rétroviseur, surveillance : le panneau montre ce que voit un autre objet.
#[test]
fn a_panel_shows_what_another_object_sees() {
    let mut rig = Rig::new("camera");
    rig.scene();
    // La borne regarde vers −Z, loin derrière le panneau ; le cube rouge est devant elle, à droite.
    rig.entity(json!({ "Name": "borne", "Transform3d": { "translation": [0, 1.5, 12] } }));
    let cube = rig.entity(json!({ "Name": "cube",
        "Transform3d": { "translation": [1.2, 1.5, 9], "scale": [2, 2, 0.2] },
        "Model3d": { "model": "cube.glb", "tint": [0.9, 0.05, 0.05, 1.0] } }));
    rig.ok(
        "add_world_panel",
        json!({ "camera": "borne", "position": [0, 1.5, 0], "size": [3.2, 1.8] }),
    );
    let red = |image: &ImageData, x: u32| {
        let at = ((SIZE.1 / 2 * image.width() + x) * 4) as usize;
        let c = &image.rgba()[at..at + 3];
        c[0] > 120 && c[1] < 100 && c[2] < 100
    };
    let (left, right) = (SIZE.0 / 2 - 60, SIZE.0 / 2 + 60);
    let seen = rig.shot("camera_0.png");
    assert!(red(&seen, right) && !red(&seen, left));

    // Le cube passe de l'autre côté : l'image suit.
    rig.ok(
        "set_component",
        json!({ "id": cube, "component": "Transform3d",
            "value": { "translation": [-1.2, 1.5, 9], "scale": [2, 2, 0.2] } }),
    );
    let moved = rig.shot("camera_1.png");
    assert!(red(&moved, left) && !red(&moved, right));
    rig.ok(
        "add_world_panel",
        json!({ "camera": "borne", "mirror": true, "position": [0, 1.5, 0.1], "size": [3.2, 1.8] }),
    );
    let mirror = rig.shot("camera_2_miroir.png");
    assert!(red(&mirror, right) && !red(&mirror, left));

    let error = rig
        .call(
            "add_world_panel",
            json!({ "camera": "born", "position": [0, 1, 0] }),
        )
        .unwrap_err();
    assert!(
        error.contains("« born »") && error.contains("borne"),
        "{error}"
    );
}

/// Une carte sur un écran de la scène a son fond, sans carte à l'écran du joueur.
#[test]
fn a_map_on_a_panel_draws_the_ground() {
    let mut rig = Rig::new("carte_panneau");
    rig.scene();
    rig.ok(
        "ui_write_screen",
        json!({ "screen": { "version": 1, "name": "gps", "root": {
            "type": "panel", "width": "100%", "height": "100%", "background": "#0000ff", "children": [
                { "type": "map", "id": "gps.carte", "follow": "sol", "shape": "square", "value": 10,
                  "width": 640, "height": 360 }] } } }),
    );
    rig.ok(
        "add_world_panel",
        json!({ "screen": "gps", "position": [0, 1.5, 0], "size": [3.2, 1.8] }),
    );
    let before = rig.shot("carte_0.png");
    // Le fond se dessine dans un autre fil.
    let start = Instant::now();
    while rig.shot("carte_1.png").rgba() == before.rgba() {
        assert!(start.elapsed().as_secs() < 20, "fond jamais dessiné");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

#[test]
fn color_filter_reaches_the_3d_image() {
    let mut rig = Rig::new("filtre3d");
    rig.scene();
    rig.entity(json!({ "Name": "cube",
        "Transform3d": { "translation": [0, 1.5, 0], "scale": [2, 2, 2] },
        "Model3d": { "model": "cube.glb", "tint": [0.9, 0.1, 0.05, 1.0] } }));
    let spread = |c: [f32; 3]| c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]);
    let normal = center(&rig.shot("filtre_0.png"));
    assert!(spread(normal) > 40.0, "{normal:?}");
    rig.ok(
        "set_accessibility",
        json!({ "values": { "color_filter": "grayscale" } }),
    );
    let gray = center(&rig.shot("filtre_1_gris.png"));
    assert!(spread(gray) < 4.0, "{gray:?}");
}

#[test]
fn a_minimap_asked_in_one_call_follows_the_player() {
    let mut rig = Rig::new("minimap");
    rig.scene();
    for (x, z) in [(-8.0, -6.0), (7.0, -9.0), (9.0, 6.0), (-10.0, 8.0)] {
        rig.entity(json!({ "Name": "maison",
            "Transform3d": { "translation": [x, 1.5, z], "scale": [4, 3, 5] },
            "Model3d": { "model": "cube.glb", "tint": [0.7, 0.6, 0.5, 1.0] } }));
    }
    let hero = rig.entity(json!({ "Name": "héros", "Transform3d": { "translation": [0, 0, 0] } }));
    let shop =
        rig.entity(json!({ "Name": "magasin", "Transform3d": { "translation": [6, 0, -4] } }));
    rig.ok(
        "add_map_marker",
        json!({ "id": shop, "label": "Magasin", "color": "#ff2020", "size": 16 }),
    );
    rig.ok("ui_add_minimap", json!({ "follow": "héros", "range": 20 }));
    let first = rig.shot("minimap_0.png");
    let entity = se_command::entity_by_id(
        &mut rig.engine.world,
        se_ecs::EntityId(hero.as_u64().unwrap()),
    )
    .unwrap();
    for (x, z) in [(3.0, -2.0), (10.0, 5.0), (-7.5, 12.0)] {
        rig.engine
            .world
            .get_mut::<Transform3d>(entity)
            .unwrap()
            .translation = Vec3::new(x, 0.0, z);
        let assets = rig.root.clone();
        world_map::update(&mut rig.engine.world, &assets, true);
        let map = rig.ok("get_map_view", json!({}))["maps"][0].clone();
        assert_eq!(map["center"], json!([x, -z]), "{map}");
        assert!(map["ground"].is_object(), "fond dessiné : {map}");
        let marker = map["points"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["label"] == "Magasin")
            .unwrap();
        assert_eq!(marker["position"], json!([6.0, 4.0]));
    }
    let last = rig.shot("minimap_1.png");
    assert_ne!(first.rgba(), last.rgba());
}

/// L'interface complète d'un jeu (HUD du moteur, minimap, cent repères) coûte moins de 1 ms de
/// calcul par image. Sans optimisation, la limite est large : l'ordinateur de test peut être
/// occupé ailleurs. La limite stricte vaut en `--release`.
#[test]
fn a_full_hud_costs_less_than_a_millisecond() {
    let mut rig = Rig::new("cout");
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let hud = std::fs::read_to_string(assets.join("ui/hud.seui")).unwrap();
    std::fs::write(rig.root.join("ui/hud.seui"), hud).unwrap();
    rig.scene();
    for i in 0..100 {
        let a = i as f32 * 0.7;
        rig.entity(json!({ "Name": format!("m{i}"),
            "Transform3d": { "translation": [a.cos() * i as f32, 0, a.sin() * i as f32] },
            "MapMarker": { "label": "m", "edge": i % 10 == 0 } }));
    }
    let joueur = rig.entity(
        json!({ "Name": "Joueur", "Transform3d": { "translation": [0, 0, 0] },
        "Data": { "health": 80, "energy": 50, "hunger": 40, "thirst": 90, "money": 12 } }),
    );
    let entity = se_command::entity_by_id(
        &mut rig.engine.world,
        se_ecs::EntityId(joueur.as_u64().unwrap()),
    )
    .unwrap();
    {
        let mut flow = rig.engine.world.get_non_send_mut::<UiFlow>().unwrap();
        flow.scan().unwrap();
        flow.open("hud").unwrap();
    }
    let size = Vec2::new(1280.0, 720.0);
    let mut times = Vec::new();
    let mut commands = 0;
    for i in 0..300 {
        // Le joueur bouge et une barre change : rien n'est gratuit parce qu'immobile.
        let world = &mut rig.engine.world;
        world.get_mut::<Transform3d>(entity).unwrap().translation.x = i as f32 * 0.1;
        let start = Instant::now();
        game_ui::sync_settings(world);
        game_ui::apply_bindings(world, &rig.engine.registry);
        let mut flow = world.get_non_send_mut::<UiFlow>().unwrap();
        flow.advance(1.0 / 60.0);
        flow.frame(&UiInput::default(), size).unwrap();
        world_map::update(world, &rig.root, i == 0);
        let flow = world.get_non_send::<UiFlow>().unwrap();
        commands = flow.visible().iter().map(|ui| ui.draw_list().len()).sum();
        if i >= 20 {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    println!(
        "interface : {median:.3} ms par image (95e centile {:.3}), {commands} éléments dessinés",
        times[times.len() * 95 / 100]
    );
    assert!(commands > 150, "{commands}");
    let limit = if cfg!(debug_assertions) { 8.0 } else { 1.0 };
    assert!(median < limit, "{median:.3} ms");
}
