//! Le serveur d'un jeu lit et écrit dans les assets de ce jeu.

use std::path::PathBuf;

use se_net::ServerConfig;
use server::{GameServer, ServerSetup, asset_root_of};

#[test]
fn the_assets_are_those_of_the_served_scene() {
    let root = |scene: Option<&str>| {
        asset_root_of(&ServerConfig {
            scene: scene.map(PathBuf::from),
            ..ServerConfig::default()
        })
    };
    let game = PathBuf::from("jeux/rallye/assets");
    assert_eq!(root(Some("jeux/rallye/assets/scenes/course.sescene")), game);
    assert_eq!(
        root(Some("jeux/rallye/assets/scenes/nuit/course.sescene")),
        game
    );
    assert_eq!(root(Some("jeux/rallye/assets/course.sescene")), game);
    assert_eq!(
        root(Some("jeux/rallye/scenes/course.sescene")),
        PathBuf::from("jeux/rallye")
    );
    assert_eq!(root(None), PathBuf::from("assets"));
}

/// En ligne comme en solo, un jeu qui prend une ressource garde ses propres scripts.
#[test]
fn a_scene_script_runs_beside_the_resources() {
    let dir = std::env::temp_dir().join(format!("se_serveur_libres_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let assets = dir.join("assets");
    let write = |path: &str, text: &str| {
        let path = assets.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    let spawn = |name: &str| {
        format!("function on_start(self)\n    entity.create({{ Name = \"{name}\" }})\nend\n")
    };
    write(
        "scenes/carte.sescene",
        r#"{ "version": 1, "entities": [
            { "components": { "Name": "porte", "Script": { "path": "porte.luau" } } }
        ] }"#,
    );
    write("scripts/porte.luau", &spawn("du_projet"));
    write(
        "resources/regles/regles.seres",
        "version = 1\nname = \"regles\"\nserver_scripts = [\"server/main.luau\"]\n",
    );
    write(
        "resources/regles/server/main.luau",
        &spawn("de_la_ressource"),
    );
    let config = ServerConfig {
        port: 0,
        scene: Some(assets.join("scenes/carte.sescene")),
        ..ServerConfig::default()
    };
    let resources = assets.join("resources");
    let setup = ServerSetup {
        resources: Some(&resources),
        ..ServerSetup::default()
    };
    let mut server = GameServer::with_setup(&config, setup).unwrap();
    for _ in 0..3 {
        server.tick();
    }
    let world = &mut server.engine.world;
    let mut names = world.query::<&se_ecs::Name>();
    let names: Vec<&str> = names.iter(world).map(|n| n.0.as_str()).collect();
    for name in ["du_projet", "de_la_ressource"] {
        assert!(names.contains(&name), "{name} : {names:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
