//! Parcours d'un débutant : ce qui bloquait en créant un jeu de zéro par le MCP.

#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use editor::headless::HeadlessEditor;
use editor::state::{EditorState, Severity};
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

/// Un menu ouvert par un script s'essaie dans l'éditeur, sans exporter le jeu.
#[test]
fn a_menu_opens_while_playing_in_the_editor() {
    let mut bench = Bench::new("plateforme-2d");
    let screen = json!({
        "version": 1, "name": "accueil",
        "root": { "type": "panel", "children": [{ "type": "text", "text": "Mon jeu", "size": 40 }] },
    });
    bench.tool("ui_write_screen", json!({ "screen": screen }));
    bench.tool(
        "write_script",
        json!({ "path": "accueil.luau", "source": "function on_start(self: number) ui.open(\"accueil\") end\n" }),
    );
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "accueil", "Script": { "path": "accueil.luau" } } }),
    );
    bench.tool("step", json!({ "n": 2 }));
    let current = bench
        .state
        .engine
        .world
        .get_non_send::<se_ui::UiFlow>()
        .and_then(|flow| flow.current().map(str::to_owned));
    assert_eq!(current.as_deref(), Some("accueil"));
    assert_eq!(errors(&mut bench), Vec::<String>::new());
}

/// Pendant la lecture, la vue 2D suit la caméra du jeu ; Stop rend celle de l'éditeur. Une
/// carte de tuiles se voit.
#[test]
fn the_2d_view_shows_tiles_and_follows_the_game_camera() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool("new_scene", json!({ "confirm": true }));
    bench.tool(
        "create_entity",
        json!({ "components": {
            "Name": "carte", "Transform": { "translation": [40, 0] },
            "Tilemap": { "width": 2, "height": 2, "cell_size": [4, 4], "tileset": "@white", "tile_px": [4, 4], "columns": 1, "tiles": [1, 1, 1, 1] },
        } }),
    );
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "camera", "Transform": { "translation": [44, 4] }, "Camera2d": { "height": 6 } } }),
    );
    // Le banc garde le dossier jusqu'à la fin.
    let other = bench.dir.join("autre");
    let state = std::mem::replace(
        &mut bench.state,
        EditorState::new(other.join("brouillon"), other.join("mcp.toml")).unwrap(),
    );
    let mut editor = HeadlessEditor::new(state, (1440, 900)).unwrap();
    editor.set_render_scale(1.0);
    editor.ui.welcome.open = false;
    editor.frame().unwrap();
    let edit = glam::Vec2::new(-3.0, 1.0);
    editor.viewport.camera.position = edit;
    editor.state.play();
    for _ in 0..3 {
        editor.frame().unwrap();
    }
    let shown = editor.viewport.camera;
    assert_eq!(shown.position, glam::Vec2::new(44.0, 4.0));
    assert!((shown.view_height - 6.0).abs() < 1e-3);
    let image = editor.screenshot().unwrap();
    let white = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[..3].iter().all(|c| *c > 240))
        .count();
    assert!(
        white > 100_000,
        "la carte de tuiles ne se voit pas : {white} pixels"
    );
    editor.state.stop();
    editor.frame().unwrap();
    assert_eq!(editor.viewport.camera.position, edit);
}

/// Les outils de l'éditeur se trouvent aussi avec des mots de tous les jours.
#[test]
fn editor_tools_are_found_with_everyday_words() {
    let mut bench = Bench::new("plateforme-2d");
    for (query, tool) in [
        ("ouvrir un projet", "open_project"),
        ("jouer à deux en ligne", "play_multiplayer"),
        ("jouer avec un ami", "play_multiplayer"),
        ("inviter un ami avec un code", "invite_open"),
        ("créer un projet", "create_project"),
    ] {
        let found = bench.tool("find_tools", json!({ "query": query }));
        let found: serde_json::Value = serde_json::from_str(&text(&found)).unwrap();
        let names: Vec<&str> = found["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .take(4)
            .collect();
        assert!(names.contains(&tool), "« {query} » : {names:?}");
    }
}

/// Les règles d'un jeu en ligne se lisent et se changent par le MCP de l'éditeur : elles sont
/// dans une ressource du serveur, pas dans le dossier des scripts.
#[test]
fn online_rules_are_read_and_changed_from_the_editor() {
    let mut bench = Bench::new("arene-multijoueur");
    let path = "resources/arene/server/main.luau";
    let list = text(&bench.tool("read_script", json!({})));
    assert!(list.contains(path), "{list}");
    let source = text(&bench.tool("read_script", json!({ "path": path })));
    assert!(source.contains("POINTS_TO_WIN: number = 10"), "{source}");
    let source = source.replace("POINTS_TO_WIN: number = 10", "POINTS_TO_WIN: number = 3");
    let done = text(&bench.tool(
        "write_script",
        json!({ "path": path, "source": source, "confirm": true }),
    ));
    assert!(done.contains("serveur du jeu"), "{done}");
    let assets = bench.state.assets_root.clone();
    assert_eq!(std::fs::read_to_string(assets.join(path)).unwrap(), source);
    assert!(!assets.join("scripts/resources").exists());
    // Sans « resources/ » devant, comme sur le serveur.
    let same = text(&bench.tool("read_script", json!({ "path": "arene/server/main.luau" })));
    assert_eq!(same, source);
    // La vérification lit les mêmes scripts, sans démarrer le serveur.
    let checked = text(&bench.tool("check_script", json!({ "path": path })));
    assert!(checked.contains("\"ok\": true"), "{checked}");

    assert!(text(&bench.tool("list_resources", json!({}))).contains("arene"));
    bench.tool(
        "create_resource",
        json!({ "name": "bonus", "server_scripts": ["server/main.luau"] }),
    );
    bench.tool(
        "write_script",
        json!({ "path": "bonus/server/main.luau", "source": "function on_start() end\n" }),
    );
    assert!(assets.join("resources/bonus/server/main.luau").is_file());
}

/// Sans caméra, le jeu montre son terrain, pas un gros plan du héros, et la capture le dit.
#[test]
fn a_scene_without_camera_shows_the_playground() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool("new_scene", json!({ "confirm": true }));
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "vaisseau", "Transform": { "translation": [0, -4] }, "Sprite": { "size": [1, 1] } } }),
    );
    let size = json!({ "width": 160, "height": 90 });
    let shot = bench.tool("screenshot", size.clone());
    assert!(text(&shot).contains("Aucune Camera2d"), "{}", text(&shot));
    let png = shot
        .iter()
        .find_map(|p| match p {
            ToolContent::Png(png) => Some(png.clone()),
            _ => None,
        })
        .unwrap();
    let image = se_render::ImageData::from_png_bytes(&png, "capture").unwrap();
    let ship = image
        .rgba()
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[0] > 240)
        .count();
    // 1 m sur 10 m de haut : 9 pixels de côté.
    assert!((60..110).contains(&ship), "{ship} pixels");
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "camera", "Transform": {}, "Camera2d": { "height": 12 } } }),
    );
    assert!(!text(&bench.tool("screenshot", size)).contains("Aucune Camera2d"));
}

/// Un jeu tout en boutons : la réponse aux clics se trouve dans l'aide du module `ui`, un texte
/// garde ses mots autour de la valeur, et une entité se désigne par son nom.
#[test]
fn a_clicker_game_is_made_in_a_few_calls() {
    let mut bench = Bench::new("plateforme-2d");
    let help = text(&bench.tool("script_api", json!({ "module": "ui" })));
    assert!(help.contains("on_ui_action"), "{help}");
    let early = bench.state.run_tool("ui_list", json!({})).unwrap_err();
    assert!(
        early.contains("ui_write_screen") && early.contains("run"),
        "{early}"
    );

    bench.tool("create_entity", json!({ "name": "Boulangerie" }));
    bench
        .tool(
            "set_component",
            json!({ "id": "boulangerie", "component": "Data", "value": { "pains": 0, "temps": 1.234_567 } }),
        );
    let missing = bench
        .state
        .run_tool(
            "get_component",
            json!({ "id": "Boucherie", "name": "Data" }),
        )
        .unwrap_err();
    assert!(missing.contains("Boulangerie"), "{missing}");
    bench
        .tool(
            "write_script",
            json!({ "path": "four.luau", "source": "function on_start(self: EntityId)\n  ui.open(\"four\")\nend\nfunction on_ui_action(self: EntityId, action: string, screen: string)\n  local d = entity.get(self, \"Data\")\n  d.pains += 1\n  entity.set(self, \"Data\", d)\nend\n" }),
        );
    bench.tool(
        "set_component",
        json!({ "id": "Boulangerie", "name": "Script", "value": { "path": "four.luau" } }),
    );
    bench
        .tool(
            "ui_write_screen",
            json!({ "screen": { "version": 1, "name": "four", "focus": "cuire", "root": { "type": "panel", "children": [
                { "type": "text", "id": "pains", "text": "Pains : {}", "bind": "Boulangerie.Data.pains" },
                { "type": "text", "id": "temps", "text": "{} s", "bind": "Boulangerie.Data.temps" },
                { "type": "button", "id": "cuire", "text": "Cuire", "action": "cuire", "align": "center" }
            ] } } }),
        );
    bench.tool("run", json!({}));
    for _ in 0..10 {
        bench.state.update(std::time::Duration::from_millis(50));
    }
    for _ in 0..2 {
        bench.tool("ui_click", json!({ "id": "cuire" }));
        for _ in 0..5 {
            bench.state.update(std::time::Duration::from_millis(50));
        }
    }
    let widgets = text(&bench.tool("ui_list", json!({})));
    assert!(widgets.contains("Pains : 2"), "{widgets}");
    assert!(widgets.contains("1.23 s"), "{widgets}");
}

/// `print` et `warn` s'affichent dans la console, et une fonction inventée ou venue d'un autre
/// moteur est signalée dès l'écriture du script, puis nommée dans l'erreur.
#[test]
fn invented_functions_are_named_when_the_script_is_written() {
    let mut bench = Bench::new("plateforme-2d");
    let source = "print(\"chargé\")\nfunction on_start(self)\n  print(\"bonjour\", 3)\n  warn(\"attention\")\n  wait(1)\nend\n";
    let said = text(&bench.tool(
        "write_script",
        json!({ "path": "essai.luau", "source": source }),
    ));
    assert!(
        said.contains("ligne 5") && said.contains("timer.after"),
        "{said}"
    );
    bench.tool(
        "create_entity",
        json!({ "name": "essai", "components": { "Script": { "path": "essai.luau" } } }),
    );
    bench.tool("step", json!({ "n": 2 }));
    let logs = text(&bench.tool("get_logs", json!({})));
    assert!(logs.contains("chargé"), "{logs}");
    assert!(logs.contains("bonjour 3"), "{logs}");
    assert!(logs.contains("attention"), "{logs}");
    assert!(logs.contains("« wait » n'existe pas"), "{logs}");

    // Une ligne hors de toute fonction : l'erreur dit où la mettre.
    let early = bench
        .state
        .run_tool(
            "write_script",
            json!({ "path": "tot.luau", "source": "entity.create({ Name = \"a\" })\n" }),
        )
        .unwrap_err();
    assert!(early.contains("on_start"), "{early}");
}

/// Aucune fausse alerte : les scripts livrés et les exemples de l'aide n'appellent que des noms
/// qui existent.
#[test]
fn shipped_scripts_only_use_known_names() {
    fn luau(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                luau(&path, out);
            } else if path.extension().is_some_and(|e| e == "luau")
                && !path.to_string_lossy().ends_with(".d.luau")
            {
                out.push(path);
            }
        }
    }
    let mut bench = Bench::new("plateforme-2d");
    let world = &mut bench.state.engine.world;
    let known = se_script::KnownNames::of(world);
    let mut wrong = Vec::new();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["assets", "examples"] {
        luau(&root.join(dir), &mut files);
    }
    assert!(files.len() > 20, "{}", files.len());
    for file in files {
        for unknown in known.unknown_in(&std::fs::read_to_string(&file).unwrap()) {
            wrong.push(format!("{} : {unknown:?}", file.display()));
        }
    }
    for f in se_script::api_functions(world) {
        for unknown in known.unknown_in(&f.example) {
            wrong.push(format!("{} : {unknown:?}", f.full_name()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Une couleur s'écrit comme partout ailleurs, dans l'outil comme dans un script.
#[test]
fn colors_are_written_as_usual() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool(
        "create_entity",
        json!({ "name": "carte", "components": { "Transform": {}, "Sprite": { "size": [2, 3], "color": "#ff0000" } } }),
    );
    let color = |bench: &mut Bench| bench.component("carte", "Sprite")["color"].clone();
    assert_eq!(color(&mut bench), json!([1.0, 0.0, 0.0, 1.0]));
    bench.tool(
        "write_script",
        json!({ "path": "carte.luau", "source": "function on_start(self)\n  local s = entity.get(self, \"Sprite\")\n  s.color = \"blanc\"\n  entity.set(self, \"Sprite\", s)\nend\n" }),
    );
    bench.tool(
        "set_component",
        json!({ "id": "carte", "name": "Script", "value": { "path": "carte.luau" } }),
    );
    bench.tool("step", json!({ "n": 2 }));
    assert_eq!(color(&mut bench), json!([1.0, 1.0, 1.0, 1.0]));
    assert_eq!(errors(&mut bench), Vec::<String>::new());
    // Trois nombres pour une lampe, quatre pour un matériau : le moteur s'en charge.
    bench.tool(
        "create_entity",
        json!({ "components": { "Transform3d": {}, "PointLight": { "color": "orange" }, "Material3d": { "color": "#336699", "pattern_color": "red" } } }),
    );
}

/// Une nouvelle scène ne devient pas celle du jeu toute seule : l'outil le dit, une fois.
#[test]
fn a_new_scene_says_where_the_game_starts() {
    let mut bench = Bench::new("plateforme-2d");
    bench.tool("new_scene", json!({ "confirm": true }));
    let first = text(&bench.tool("save_scene", json!({})));
    assert!(first.contains("set_start_scene"), "{first}");
    let again = text(&bench.tool("save_scene", json!({})));
    assert!(!again.contains("set_start_scene"), "{again}");
    bench.tool("set_start_scene", json!({}));
}

/// Une valeur mal formée : l'erreur montre une valeur valide.
#[test]
fn a_wrong_component_shows_a_right_one() {
    let mut bench = Bench::new("plateforme-2d");
    let error = bench
        .state
        .run_tool(
            "create_entity",
            json!({ "components": { "Transform3d": {}, "Collider3d": { "shape": "box" } } }),
        )
        .unwrap_err();
    assert!(error.contains("half_extents"), "{error}");
}

/// « Je veux y jouer avec un ami » : un jeu solo devient un jeu en ligne en un appel, et un seul
/// Ctrl+Z revient en arrière.
#[test]
fn a_solo_game_becomes_multiplayer() {
    let mut bench = Bench::new("plateforme-2d");
    let e = bench
        .state
        .run_tool("play_multiplayer", json!({}))
        .unwrap_err();
    assert!(e.contains("make_multiplayer"), "{e}");
    let e = bench
        .state
        .run_tool("make_multiplayer", json!({ "hero": "chat" }))
        .unwrap_err();
    assert!(e.contains("« chat »") && e.contains("heros"), "{e}");

    let assets = bench.state.assets_root.clone();
    let solo = std::fs::read_to_string(assets.join("scenes/niveau1.sescene")).unwrap();
    let said = text(&bench.tool("make_multiplayer", json!({})));
    for expected in ["play_multiplayer", "vue de côté", "« heros »", "piece.luau"] {
        assert!(said.contains(expected), "{expected} absent : {said}");
    }
    let created = [
        "scenes/niveau1-en-ligne.sescene",
        "serveur.seserver",
        "resources/partie/partie.seres",
        "resources/partie/server/main.luau",
    ];
    for file in created {
        assert!(assets.join(file).is_file(), "{file}");
    }
    assert_eq!(
        solo,
        std::fs::read_to_string(assets.join("scenes/niveau1.sescene")).unwrap()
    );
    let online = |bench: &Bench| {
        let project = bench.state.project.as_ref().unwrap();
        project.settings.multiplayer.is_some()
    };
    assert!(online(&bench));
    let e = bench
        .state
        .run_tool("make_multiplayer", json!({}))
        .unwrap_err();
    assert!(e.contains("déjà à plusieurs"), "{e}");

    bench.tool("undo", json!({}));
    assert!(!online(&bench));
    for file in created {
        assert!(!assets.join(file).exists(), "{file}");
    }
}

/// Un casse-tête parti d'un projet vide : le héros passe devant la caisse grâce à son plan, et un
/// script retrouve ses objets par leur nom.
#[test]
fn a_puzzle_starts_from_an_empty_project() {
    let mut bench = Bench::new("vide");
    // Le héros est créé avant la caisse : sans plan, elle le cacherait.
    for (name, color, layer) in [
        ("heros", "red", 1),
        ("caisse 1", "blue", 0),
        ("caisse 2", "blue", 0),
    ] {
        let x = if name == "caisse 2" { 3 } else { 0 };
        bench.tool(
            "create_entity",
            json!({ "components": { "Name": name, "Transform": { "translation": [x, 0] },
                "Sprite": { "color": color, "size": [2, 2], "layer": layer } } }),
        );
    }
    let center = |bench: &mut Bench| {
        let parts = bench.tool("screenshot", json!({}));
        let png = parts
            .iter()
            .find_map(|p| match p {
                ToolContent::Png(data) => Some(data.clone()),
                _ => None,
            })
            .unwrap();
        let image = se_render::ImageData::from_png_bytes(&png, "capture").unwrap();
        let [red, _, blue, _] = image.pixel(image.width() / 2, image.height() / 2).unwrap();
        [red, blue]
    };
    let [red, blue] = center(&mut bench);
    assert!(red > blue, "le héros est caché : {red} {blue}");

    bench.tool(
        "write_script",
        json!({ "path": "compte.luau", "source": "function on_start(self: number)\n  local n = #world.find_all(\"caisse\")\n  entity.set(world.find(\"heros\"), \"Data\", { caisses = n, rien = world.find(\"dragon\") == nil })\nend\n" }),
    );
    bench.tool(
        "create_entity",
        json!({ "components": { "Name": "partie", "Script": { "path": "compte.luau" } } }),
    );
    bench.state.play();
    for _ in 0..3 {
        bench.state.update(std::time::Duration::from_millis(50));
    }
    assert_eq!(errors(&mut bench), Vec::<String>::new());
    assert_eq!(
        bench.component("heros", "Data"),
        json!({ "caisses": 2, "rien": true })
    );

    // Une seule touche se donne sans liste.
    bench.tool("press_action", json!({ "action": "move_left", "ticks": 1 }));

    // Un mot d'un autre moteur mène au bon composant, sans la liste des 150 autres.
    let e = bench
        .state
        .run_tool(
            "create_entity",
            json!({ "components": { "Tags": ["mur"] } }),
        )
        .unwrap_err();
    assert!(e.contains("« Name »") && e.len() < 700, "{e}");
}

/// Les champs cités par l'aide d'un composant existent : celle de `Camera2d` en annonçait un autre.
#[test]
fn component_help_names_real_fields() {
    let mut bench = Bench::new("vide");
    let list = text(&bench.tool("describe_component", json!({})));
    let list: serde_json::Value = serde_json::from_str(&list).unwrap();
    let mut checked = 0;
    for (name, role) in list["usual"].as_object().unwrap() {
        // D'autres aides citent aussi des fonctions de script ou des champs de `shape`.
        if !["Camera2d", "Camera3d", "Sprite", "Transform"].contains(&name.as_str()) {
            continue;
        }
        let one = text(&bench.tool("describe_component", json!({ "name": name })));
        let one: serde_json::Value = serde_json::from_str(&one).unwrap();
        let fields: Vec<&str> = one["fields"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|f| f.as_str())
            .collect();
        let words: Vec<&str> = role.as_str().unwrap().split_whitespace().collect();
        for pair in words.windows(2) {
            let word = pair[0].trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
            let field = pair[1] == "=" || word.contains('_');
            if field
                && !fields.is_empty()
                && word.chars().all(|c| c.is_ascii_lowercase() || c == '_')
            {
                assert!(
                    fields.contains(&word),
                    "{name} : « {word} » absent de {fields:?}"
                );
                checked += 1;
            }
        }
    }
    assert!(checked > 0);
}

/// Phase 202 : dès la première scène, avec les touches du modèle, le héros porte une caisse,
/// tombe à l'eau, nage et remonte sur l'île.
#[test]
fn the_first_scene_already_carries_swims_and_climbs() {
    let mut bench = Bench::new("collecte-3d");
    bench.walk("Transform3d", 2, 2.0, "move_up", "move_down");
    bench.walk("Transform3d", 0, 3.2, "move_left", "move_right");
    bench.press(&["carry"], 1);
    bench.tool("step", json!({ "n": 60 }));
    let load = |bench: &mut Bench| {
        let id = bench.named("heros");
        let entity = bench.state.entity(id).unwrap();
        let burden = bench.state.engine.world.get::<se_physics::Burden>(entity);
        burden.map(|b| f64::from(b.held[0]))
    };
    let held = load(&mut bench).unwrap_or(0.0);
    assert!(
        (held - 12.0).abs() < 1.0,
        "{held} kg, en {}, caisse {}, mains {}, {:?}",
        bench.component("heros", "Transform3d"),
        bench.component("caisse 1", "Transform3d"),
        bench.component("heros", "Hands"),
        errors(&mut bench)
    );
    let (mut swam, mut climbed) = (0, 0);
    // Vers le bord est, puis demi-tour une fois au large.
    for turn in 0..60 {
        let far = bench.at("heros", "Transform3d", 0) > 26.0;
        if far {
            swam = turn;
            break;
        }
        bench.press(&["move_right"], 10);
    }
    assert!(swam > 0, "resté à terre");
    let kind = bench.component("heros", "Gesture")["kind"].clone();
    // Entre deux appuis, il se maintient à la surface.
    let swims = kind == "crawl" || kind == "tread";
    let state = bench.component("heros", "CharacterController")["state"].clone();
    let at = bench.component("heros", "Transform3d")["translation"].clone();
    assert!(swims, "il nage : {kind} {at} {state}");
    for _ in 0..80 {
        bench.press(&["move_left", "jump"], 5);
        climbed +=
            u32::from(!bench.component("heros", "CharacterController")["state"]["climb"].is_null());
        let state = bench.component("heros", "CharacterController")["state"].clone();
        if state["grounded"] == true && bench.at("heros", "Transform3d", 0) < 19.5 {
            break;
        }
    }
    let y = bench.at("heros", "Transform3d", 1);
    assert!(climbed > 0 && y > -0.05, "remonté : {climbed}, {y}");
    assert!(load(&mut bench).unwrap_or(0.0) > 11.0, "la caisse a suivi");
    assert_eq!(errors(&mut bench), Vec::<String>::new());
}
