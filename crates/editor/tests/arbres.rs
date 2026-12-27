//! Phase 178 : un débutant tape une phrase, voit l'arbre, le pose, le change et l'exporte.
#![allow(clippy::unwrap_used)]

mod commun;

use std::time::Duration;

use commun::Bench;
use editor::panels::{EditorUi, Tab};
use editor::viewport::Viewport;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, Vec2};
use se_gameplay::GrownTree;
use se_render::GpuContext;

struct Desk {
    bench: Bench,
    ui: EditorUi,
    viewport: Viewport,
    ctx: egui::Context,
    events: Vec<Event>,
    texts: Vec<(String, Rect)>,
}

fn texts_of(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Text(t) => out.push((
            t.galley.text().to_owned(),
            t.galley.rect.translate(t.pos.to_vec2()),
        )),
        egui::Shape::Vec(v) => v.iter().for_each(|s| texts_of(s, out)),
        _ => {}
    }
}

impl Desk {
    fn frame(&mut self) {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(700.0, 1600.0))),
            events: std::mem::take(&mut self.events),
            ..egui::RawInput::default()
        };
        let (ui, state, viewport) = (&mut self.ui, &mut self.bench.state, &mut self.viewport);
        let mut output = (self.ctx).run_ui(input, |root| ui.show(root, state, viewport));
        output.textures_delta.clear();
        self.texts.clear();
        for s in &output.shapes {
            texts_of(&s.shape, &mut self.texts);
        }
    }

    fn click(&mut self, label: &str) {
        self.frame();
        let found = self.texts.iter().find(|(t, _)| t == label);
        let pos = found
            .unwrap_or_else(|| panic!("« {label} » absent"))
            .1
            .center();
        for pressed in [true, false] {
            self.events.push(Event::PointerMoved(pos));
            self.events.push(Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            });
            self.frame();
        }
        self.frame();
    }

    /// Attend l'aperçu.
    fn drawn(&mut self) {
        for _ in 0..1200 {
            self.frame();
            if self.ui.trees.ready() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("aperçu jamais prêt");
    }

    fn trees(&mut self) -> Vec<GrownTree> {
        let world = &mut self.bench.state.engine.world;
        world.query::<&GrownTree>().iter(world).cloned().collect()
    }
}

#[test]
fn a_beginner_makes_places_and_exports_a_tree() {
    let Ok(gpu) = GpuContext::new_headless() else {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    };
    let bench = Bench::empty("arbres");
    let mut desk = Desk {
        viewport: Viewport::new(&gpu, &bench.state.assets_root),
        bench,
        ui: EditorUi::default(),
        ctx: egui::Context::default(),
        events: Vec::new(),
        texts: Vec::new(),
    };
    desk.frame();
    desk.ui.dock = egui_dock::DockState::new(vec![Tab::Trees]);
    desk.drawn();

    desk.click("Poser cet arbre");
    let trees = desk.trees();
    assert_eq!(trees.len(), 1);
    assert_eq!(trees[0].recipe.species, "fir");
    assert!(trees[0].recipe.snow > 0.0);

    // L'arbre posé est sélectionné : l'exemple suivant le remplace, à la même place.
    desk.click("un pommier mort");
    desk.drawn();
    desk.click("Changer l'arbre sélectionné");
    let trees = desk.trees();
    assert_eq!(trees.len(), 1);
    assert_eq!(trees[0].recipe.species, "apple");
    assert_eq!(
        trees[0].recipe.health,
        desk.ui.trees.recipe().unwrap().health
    );

    desk.click("Enregistrer la recette");
    desk.click("Exporter l'arbre en .glb");
    let assets = desk.bench.state.assets_root.clone();
    let saved = std::fs::read_to_string(assets.join("arbres/apple.setree")).unwrap();
    assert_eq!(
        se_tree::Recipe::from_json(&saved).unwrap(),
        *desk.ui.trees.recipe().unwrap()
    );
    let model = se_render::ModelData::from_glb_file(assets.join("arbres/apple.glb")).unwrap();
    assert!(model.bounds().is_some());
}

/// Une phrase pour chaque arbre, et les distances où on le regarde (m).
const PHRASES: [&str; 9] = [
    "un vieux sapin enneigé",
    "un chêne",
    "un hêtre en automne",
    "un bouleau",
    "un érable en automne",
    "un pin",
    "un pommier au printemps",
    "un palmier",
    "un épicéa",
];
const DISTANCES: [f32; 3] = [3.0, 30.0, 300.0];

fn shot(
    bench: &mut Bench,
    distance: f32,
    height: f32,
    side: u32,
) -> (Vec<u8>, se_render::ImageData) {
    // À 3 m on regarde le tronc, de loin l'arbre entier.
    let look = if distance < 10.0 { 1.6 } else { height * 0.5 };
    let args = serde_json::json!({
        "width": side, "height": side,
        "eye": [0.0, 1.7, distance], "look_at": [0.0, look, 0.0],
    });
    let png = (bench.tool("screenshot", args).into_iter())
        .find_map(|c| match c {
            se_mcp::ToolContent::Png(bytes) => Some(bytes),
            _ => None,
        })
        .unwrap();
    let image = se_render::ImageData::from_png_bytes(&png, "arbre").unwrap();
    (png, image)
}

/// Par MCP : chaque phrase donne un arbre dans les tailles publiées, visible à 3, 30 et 300 m, et
/// aussi haut à l'image que sur le papier. `SE_ARBRES_CAPTURES=<dossier>` garde les images,
/// `SE_ARBRES_COTE` leur côté en pixels, `SE_ARBRES_QUALITE` la qualité du rendu,
/// `SE_ARBRES_PHRASE` se limite à un arbre.
#[test]
fn every_species_is_right_at_three_distances() {
    if GpuContext::new_headless().is_err() {
        assert!(std::env::var("SE_REQUIRE_GPU").is_err(), "pas de GPU");
        return;
    }
    let folder = std::env::var_os("SE_ARBRES_CAPTURES").map(std::path::PathBuf::from);
    let side = std::env::var("SE_ARBRES_COTE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(256);
    let mut bench = Bench::empty("especes");
    if let Ok(quality) = std::env::var("SE_ARBRES_QUALITE") {
        bench.tool(
            "set_render_quality",
            serde_json::json!({ "quality": quality }),
        );
    }
    let day = serde_json::json!({
        "city": "Paris", "date": "2026-06-21", "hour": 16.0, "day_length": 0
    });
    bench.tool("place_sky", day);
    // Des nuages qui avancent entre deux images fausseraient la mesure.
    bench.tool(
        "set_sky",
        serde_json::json!({ "cumulus": 0.0, "cirrus": 0.0 }),
    );
    let ground = serde_json::json!({ "components": {
        "Transform3d": { "translation": [0.0, 0.0, 0.0], "scale": [400.0, 1.0, 400.0] },
        "Model3d": { "model": "@plan", "tint": [0.16, 0.2, 0.08, 1.0] }
    }});
    bench.tool("create_entity", ground);
    let only = std::env::var("SE_ARBRES_PHRASE").ok();
    for phrase in PHRASES {
        if only.as_ref().is_some_and(|o| o != phrase) {
            continue;
        }
        let grown = bench.tool("trees_grow", serde_json::json!({ "phrase": phrase }));
        let text = grown
            .iter()
            .find_map(|c| match c {
                se_mcp::ToolContent::Json(v) => Some(v.clone()),
                se_mcp::ToolContent::Text(t) => serde_json::from_str(t).ok(),
                se_mcp::ToolContent::Png(_) => None,
            })
            .unwrap();
        let text = &text["result"];
        let read = |v: &serde_json::Value| v.as_f64().unwrap() as f32;
        for field in ["height", "trunk_cm"] {
            let (value, range) = (read(&text[field]), &text["published"][field]);
            assert!(
                value >= read(&range[0]) - 0.01 && value <= read(&range[1]) + 0.01,
                "{phrase} : {field} {value} hors de {range}"
            );
        }
        let height = read(&text["height"]);
        let with: Vec<_> = (DISTANCES.iter())
            .map(|d| shot(&mut bench, *d, height, side))
            .collect();
        let entity = &text["entity"];
        bench.tool(
            "delete_entity",
            serde_json::json!({ "id": entity, "confirm": true }),
        );
        for ((png, image), distance) in with.iter().zip(DISTANCES) {
            if let Some(folder) = &folder {
                let name = format!("{}-{distance}m.png", text["species"].as_str().unwrap());
                std::fs::write(folder.join(name), png).unwrap();
            }
            let (bare_png, bare) = shot(&mut bench, distance, height, side);
            if let Some(folder) = &folder {
                let name = format!("{}-{distance}m-nu.png", text["species"].as_str().unwrap());
                std::fs::write(folder.join(name), bare_png).unwrap();
            }
            let differs = |i: usize| {
                let (a, b) = (
                    &image.rgba()[i * 4..i * 4 + 3],
                    &bare.rgba()[i * 4..i * 4 + 3],
                );
                a.iter().zip(b).any(|(a, b)| a.abs_diff(*b) > 24)
            };
            let wide = side as usize;
            let rows: Vec<usize> = (0..wide)
                .filter(|y| (0..wide).any(|x| differs(y * wide + x)))
                .collect();
            assert!(!rows.is_empty(), "{phrase} invisible à {distance} m");
            if distance > 100.0 {
                let seen = (rows[rows.len() - 1] - rows[0] + 1) as f32;
                let expected = height / (2.0 * distance * 25f32.to_radians().tan()) * side as f32;
                println!("{phrase} à {distance} m : {seen} pixels, {expected:.1} attendus");
                assert!(
                    (seen - expected).abs() < expected * 0.2 + 2.5,
                    "{phrase} : {seen} pour {expected:.1}"
                );
            }
        }
    }
}
