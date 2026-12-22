//! Parcours d'un débutant : ce qui bloquait en créant un jeu de zéro par le MCP.

#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use editor::state::Severity;
use se_mcp::ToolContent;
use serde_json::json;

fn text(parts: &[ToolContent]) -> String {
    parts
        .iter()
        .filter_map(|p| match p {
            ToolContent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn errors(bench: &mut Bench) -> Vec<String> {
    bench.state.update(std::time::Duration::ZERO);
    bench
        .state
        .console
        .iter()
        .filter(|l| l.severity == Severity::Error)
        .map(|l| l.text.clone())
        .collect()
}

/// Un script passe au niveau 2 en emportant le héros, puis recommence le niveau.
#[test]
fn a_script_changes_the_level() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool("new_scene", json!({ "confirm": true }));
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "arrivee", "Transform": { "translation": [5, 0] }, "Sprite": { "size": [1, 1] } } }),
    );
    bench.tool(
        "save_scene",
        json!({ "path": "scenes/deux.sescene", "confirm": true }),
    );
    bench.tool("new_scene", json!({ "confirm": true }));
    bench.tool(
        "write_script",
        json!({ "path": "porte.luau", "source": "function on_tick(self: number, dt: number)\n  if scene.current() == \"scenes/un.sescene\" then\n    scene.load(\"deux\", { self })\n  elseif not scene.current() then\n    error(\"pas de scène\")\n  end\nend\n" }),
    );
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "heros", "Transform": { "translation": [0, 0] }, "Script": { "path": "porte.luau" } } }),
    );
    bench.tool("save_scene", json!({ "path": "scenes/un.sescene" }));
    // La scène ouverte s'enregistre sans chemin ni confirmation, comme avec Ctrl+S.
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "decor" } }),
    );
    assert!(text(&bench.tool("save_scene", json!({}))).contains("un.sescene"));
    bench.tool("step", json!({ "n": 3 }));
    let list = text(&bench.tool("query_entities", json!({})));
    assert!(list.contains("arrivee") && list.contains("heros"), "{list}");
    assert!(!list.contains("decor"), "le niveau 1 est resté : {list}");
    bench.tool("stop", json!({}));
    let list = text(&bench.tool("query_entities", json!({})));
    assert!(
        list.contains("decor") && !list.contains("arrivee"),
        "{list}"
    );
    assert_eq!(errors(&mut bench), Vec::<String>::new());
}

/// Jouer avec `press_action` sans avoir lancé la partie n'abîme pas la scène : Stop la rend.
#[test]
fn trying_the_game_does_not_change_the_scene() {
    let mut bench = Bench::new("collecte-3d");
    let start = bench.at("heros", "Transform3d", 0);
    bench.press(&["move_right"], 10);
    assert!(bench.at("heros", "Transform3d", 0) > start + 1.0);
    bench.tool("stop", json!({}));
    assert!((bench.at("heros", "Transform3d", 0) - start).abs() < 1e-4);
    assert!(!text(&bench.tool("query_entities", json!({}))).contains("corps du heros"));
}

/// Le menu d'un jeu de voiture part avec lui quand on repart d'une scène vide.
#[test]
fn the_race_menu_leaves_with_the_race() {
    let mut bench = Bench::new("jeu-de-voiture");
    bench.tool("screenshot", json!({ "width": 320, "height": 180 }));
    let open = |bench: &mut Bench| {
        bench
            .state
            .engine
            .world
            .get_non_send::<se_ui::UiFlow>()
            .is_some_and(|flow| flow.current().is_some())
    };
    assert!(open(&mut bench));
    bench.tool("new_scene", json!({ "confirm": true }));
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "sol", "Transform3d": {}, "Model3d": { "model": "@cube" } } }),
    );
    bench.tool("screenshot", json!({ "width": 320, "height": 180 }));
    assert!(!open(&mut bench));
}

/// Le nom d'un niveau absent donne la liste des niveaux.
#[test]
fn a_missing_level_lists_the_others() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool(
        "write_script",
        json!({ "path": "porte.luau", "source": "function on_start(self: number) scene.load(\"nivo2\") end\n" }),
    );
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "porte", "Script": { "path": "porte.luau" } } }),
    );
    bench.tool("step", json!({ "n": 2 }));
    let errors = errors(&mut bench).join("\n");
    assert!(errors.contains("« nivo2 » introuvable"), "{errors}");
    assert!(errors.contains("scenes/niveau1.sescene"), "{errors}");
}

/// Une image absente ne cache pas la scène : la capture se fait et dit laquelle.
#[test]
fn a_missing_image_does_not_hide_the_scene() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "panneau", "Transform": { "translation": [0, 2] }, "Sprite": { "image": "sprites/panno.png" } } }),
    );
    let shot = bench.tool("screenshot", json!({ "width": 320, "height": 180 }));
    assert!(shot.iter().any(|p| matches!(p, ToolContent::Png(_))));
    let said = text(&shot);
    assert!(
        said.contains("sprites/panno.png") && said.contains("panneau"),
        "{said}"
    );
    bench.tool("screenshot", json!({ "width": 320, "height": 180 }));
    let errors = errors(&mut bench);
    assert_eq!(errors.len(), 1, "{errors:?}");
}

/// Dans un projet neuf, un personnage et une foule se créent sans copier de fichier à la main.
#[test]
fn a_new_project_can_have_characters() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool(
        "character_create",
        json!({ "name": "Lina", "position": [0, 0, 0] }),
    );
    bench.tool("crowd_spawn_test", json!({ "count": 3 }));
    assert!(
        bench
            .state
            .assets_root
            .join("characters/catalog.json")
            .is_file()
    );
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "or", "Model3d": { "model": "@cube" }, "Material3d": { "color": [1, 0.8, 0.1, 1] } } }),
    );
    bench.tool("screenshot", json!({ "width": 320, "height": 180 }));
    assert_eq!(errors(&mut bench), Vec::<String>::new());
}
