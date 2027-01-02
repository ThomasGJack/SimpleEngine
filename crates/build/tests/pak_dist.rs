//! Archive .sepak et dossier de distribution, sans compiler le runtime (`--runtime`).

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_build::{BuildError, BuildOptions, DistPlatform, build, mount_pak};

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_build_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Petit projet : scène, image, script, fichier caché (exclu).
fn make_project(root: &Path, steam: bool) -> PathBuf {
    let assets = root.join("assets");
    std::fs::create_dir_all(assets.join("scenes")).unwrap();
    std::fs::create_dir_all(assets.join("scripts")).unwrap();
    std::fs::create_dir_all(assets.join(".simpleengine")).unwrap();
    std::fs::write(assets.join("scenes/main.sescene"), "{\"version\":1}").unwrap();
    std::fs::write(assets.join("scripts/a.luau"), "-- script").unwrap();
    std::fs::write(assets.join("hero.png"), [0x89, b'P', b'N', b'G']).unwrap();
    std::fs::write(assets.join(".simpleengine/mcp.toml"), "token = \"secret\"").unwrap();
    let mut text =
        "version = 1\nname = \"Test jeu\"\nstart_scene = \"scenes/main.sescene\"\n".to_owned();
    if steam {
        text.push_str("[steam]\napp_id = 480\n");
    }
    let path = root.join("test.seproj");
    std::fs::write(&path, text).unwrap();
    path
}

fn options(project: PathBuf, out: PathBuf, runtime: PathBuf) -> BuildOptions {
    BuildOptions {
        project,
        out,
        steam: false,
        target: None,
        // Disposition Windows (dépôt 481, upload.ps1) quelle que soit la machine de test.
        platform: Some(DistPlatform::Windows),
        runtime: Some(runtime),
        workspace: PathBuf::from("."),
        optimize: false,
    }
}

#[test]
fn build_then_mount_round_trip() {
    let root = temp("roundtrip");
    let project = make_project(&root, true);
    let runtime = root.join("client.exe");
    std::fs::write(&runtime, b"fake exe").unwrap();
    let out = root.join("dist");

    let report = build(&options(project, out.clone(), runtime)).unwrap();
    assert_eq!(
        report.pak.files,
        ["hero.png", "scenes/main.sescene", "scripts/a.luau"],
        "fichiers cachés exclus, ordre trié"
    );
    assert!(out.join("game/Test_jeu.exe").is_file());
    assert!(out.join("steam/app_build_480.vdf").is_file());
    let depot = std::fs::read_to_string(out.join("steam/depot_build_481.vdf")).unwrap();
    assert!(depot.contains("\"DepotID\" \"481\""));
    assert!(out.join("build_report.txt").is_file());
    let licences = std::fs::read_to_string(out.join("game/LICENCES.txt")).unwrap();
    assert!(licences.contains(se_build::REQUIRED_NOTICE), "{licences}");

    let cache = root.join("cache");
    let mounted = mount_pak(&out.join("game/data.sepak"), &cache).unwrap();
    assert!(!mounted.reused);
    assert_eq!(mounted.project.name, "Test jeu");
    assert_eq!(mounted.project.assets, "assets");
    assert_eq!(
        std::fs::read_to_string(mounted.start_scene()).unwrap(),
        "{\"version\":1}"
    );
    assert!(!mounted.assets_dir().join(".simpleengine").exists());
    assert!(
        mount_pak(&out.join("game/data.sepak"), &cache)
            .unwrap()
            .reused
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// Sans elle, un jeu reçu sur un PC sans pilote Vulkan perd ses effets puis se ferme.
#[test]
fn a_windows_game_receives_the_directx_shader_compiler() {
    let root = temp("dxc");
    let project = make_project(&root, false);
    // Comme une installation : une seule copie dans `bin/`, le runtime un dossier plus bas.
    let runtime = root.join("bin/runtime/client.exe");
    std::fs::create_dir_all(runtime.parent().unwrap()).unwrap();
    std::fs::write(&runtime, b"x").unwrap();
    let mut how = options(project, root.join("dist"), runtime);
    how.workspace = root.clone();
    let without = build(&how).unwrap();
    assert!(without.dxc_missing && without.summary().contains("dxc.ps1"));
    std::fs::write(root.join("bin/dxcompiler.dll"), b"dxc").unwrap();
    assert!(!build(&how).unwrap().dxc_missing);
    let copied = std::fs::read(root.join("dist/game/dxcompiler.dll")).unwrap();
    assert_eq!(copied, b"dxc");
    let licences = std::fs::read_to_string(root.join("dist/game/LICENCES.txt")).unwrap();
    assert!(licences.contains("DirectX Shader Compiler"));
    how.platform = Some(DistPlatform::Linux);
    how.out = root.join("linux");
    assert!(!build(&how).unwrap().dxc_missing);
    assert!(!root.join("linux/game/dxcompiler.dll").exists());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn pak_is_deterministic() {
    let root = temp("determinism");
    let project = make_project(&root, false);
    let runtime = root.join("client");
    std::fs::write(&runtime, b"x").unwrap();
    let a = build(&options(project.clone(), root.join("a"), runtime.clone())).unwrap();
    let b = build(&options(project, root.join("b"), runtime)).unwrap();
    assert_eq!(a.pak.hash, b.pak.hash);
    assert!(a.steam_files.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn new_pak_version_replaces_old_cache() {
    let root = temp("purge");
    let project = make_project(&root, false);
    let runtime = root.join("client");
    std::fs::write(&runtime, b"x").unwrap();
    let out = root.join("dist");
    let cache = root.join("cache");
    build(&options(project.clone(), out.clone(), runtime.clone())).unwrap();
    let first = mount_pak(&out.join("game/data.sepak"), &cache).unwrap();
    std::fs::write(root.join("assets/scripts/b.luau"), "-- nouveau").unwrap();
    build(&options(project, out.clone(), runtime)).unwrap();
    let second = mount_pak(&out.join("game/data.sepak"), &cache).unwrap();
    assert_ne!(first.hash, second.hash);
    assert!(!first.root.exists(), "ancienne extraction purgée");
    assert!(second.assets_dir().join("scripts/b.luau").is_file());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_known_pak_is_not_read_again() {
    let root = temp("reconnue");
    let project = make_project(&root, false);
    let runtime = root.join("client");
    std::fs::write(&runtime, b"x").unwrap();
    let out = root.join("dist");
    let cache = root.join("cache");
    build(&options(project.clone(), out.clone(), runtime.clone())).unwrap();
    let pak = out.join("game/data.sepak");
    let first = mount_pak(&pak, &cache).unwrap();
    let note = cache.join("archive.txt");
    let known = std::fs::read_to_string(&note).unwrap();
    assert!(known.ends_with(&first.hash));
    let again = mount_pak(&pak, &cache).unwrap();
    assert!(again.reused && again.hash == first.hash);
    // Une note qui ment sur le nom du dossier ne mène nulle part : l'archive est relue.
    for bad in ["../..", "0123456789abcdef", ""] {
        std::fs::write(&note, known.replace(&first.hash, bad)).unwrap();
        assert_eq!(mount_pak(&pak, &cache).unwrap().hash, first.hash);
        assert_eq!(std::fs::read_to_string(&note).unwrap(), known);
    }
    // Même date et même taille, un fichier changé : la fin du zip porte sa somme de contrôle.
    let date = std::fs::metadata(&pak).unwrap().modified().unwrap();
    let text = std::fs::read_to_string(root.join("assets/scripts/a.luau")).unwrap();
    let other: String = text.chars().rev().collect();
    assert_ne!(text, other);
    std::fs::write(root.join("assets/scripts/a.luau"), other).unwrap();
    build(&options(project, out.clone(), runtime)).unwrap();
    let file = std::fs::File::options().write(true).open(&pak).unwrap();
    file.set_modified(date).unwrap();
    drop(file);
    assert_ne!(mount_pak(&pak, &cache).unwrap().hash, first.hash);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn errors_explain_what_exists() {
    let root = temp("errors");
    let project = make_project(&root, false);
    let text = std::fs::read_to_string(&project)
        .unwrap()
        .replace("scenes/main.sescene", "scenes/absente.sescene");
    std::fs::write(&project, text).unwrap();
    let runtime = root.join("client");
    std::fs::write(&runtime, b"x").unwrap();
    let err = build(&options(
        project.clone(),
        root.join("dist"),
        runtime.clone(),
    ))
    .unwrap_err()
    .to_string();
    assert!(
        err.contains("scènes disponibles : scenes/main.sescene"),
        "{err}"
    );

    // Un dossier de sortie inconnu et non vide n'est jamais vidé.
    let foreign = root.join("perso");
    std::fs::create_dir_all(&foreign).unwrap();
    std::fs::write(foreign.join("important.txt"), "ne pas supprimer").unwrap();
    let err = build(&options(project.clone(), foreign.clone(), runtime.clone())).unwrap_err();
    assert!(matches!(err, BuildError::OutDirNotEmpty { .. }));
    assert!(foreign.join("important.txt").is_file());

    // Build Steam demandé sans section [steam].
    let mut opts = options(project, root.join("dist2"), runtime);
    opts.steam = true;
    let err = build(&opts).unwrap_err().to_string();
    assert!(err.contains("app_id = 480"), "{err}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Phase 108 : un projet `[multiplayer]` donne le jeu qui rejoint son serveur, et le serveur.
#[test]
fn online_game_is_built_with_its_server() {
    let root = temp("online");
    let project = make_project(&root, false);
    let mut text = std::fs::read_to_string(&project).unwrap();
    text.push_str(
        "[multiplayer]\nserver = \"serveur.seserver\"\naddress = \"192.168.1.20:5000\"\n",
    );
    std::fs::write(&project, text).unwrap();
    let runtime = root.join("client.exe");
    std::fs::write(&runtime, b"fake exe").unwrap();

    // Configuration absente : l'erreur dit où elle est attendue.
    let missing = build(&options(
        project.clone(),
        root.join("dist"),
        runtime.clone(),
    ));
    let message = missing.unwrap_err().to_string();
    assert!(message.contains("serveur.seserver"), "{message}");

    std::fs::write(root.join("assets/serveur.seserver"), "version = 1\n").unwrap();
    std::fs::write(root.join("server.exe"), b"fake server").unwrap();
    let report = build(&options(
        project.clone(),
        root.join("dist"),
        runtime.clone(),
    ))
    .unwrap();
    let launch = std::fs::read_to_string(report.launch_file.unwrap()).unwrap();
    assert!(
        launch.contains("connect = \"192.168.1.20:5000\""),
        "{launch}"
    );
    assert!(launch.contains("title = \"Test jeu\""), "{launch}");
    let server = report.server_dir.unwrap();
    assert!(server.join("server.exe").is_file());
    assert!(server.join("assets/scenes/main.sescene").is_file());
    assert!(
        !server.join("assets/.simpleengine").exists(),
        "le jeton MCP ne doit pas être distribué"
    );
    let script = std::fs::read_to_string(server.join("Lancer le serveur.bat")).unwrap();
    assert!(script.contains("assets/serveur.seserver"), "{script}");

    // Entre amis : les explications parlent de l'écran que le joueur voit, pas d'un menu.
    let mut text = std::fs::read_to_string(&project).unwrap();
    text.push_str("friends = true\n");
    std::fs::write(&project, text).unwrap();
    let report = build(&options(project, root.join("dist"), runtime)).unwrap();
    let launch = std::fs::read_to_string(report.launch_file.unwrap()).unwrap();
    assert!(launch.contains("menu = true"), "{launch}");
    assert!(launch.contains("Jouer entre amis"), "{launch}");
    let help = std::fs::read_to_string(report.server_dir.unwrap().join("LISEZ-MOI.txt")).unwrap();
    assert!(help.contains("Rejoindre le serveur du jeu"), "{help}");
    let _ = std::fs::remove_dir_all(&root);
}

/// Le serveur nomme les images comme dans le projet : le jeu exporté doit les avoir sous ce nom,
/// ni réunies dans une planche ni exclues, sans recevoir les scripts du serveur.
#[test]
fn an_online_game_keeps_the_images_its_server_names() {
    let root = temp("online_images");
    let project = make_project(&root, false);
    let assets = root.join("assets");
    let mut text = std::fs::read_to_string(&project).unwrap();
    text.push_str("[multiplayer]\nserver = \"serveur.seserver\"\n");
    std::fs::write(&project, text).unwrap();
    for dir in ["images", "resources/arene/server"] {
        std::fs::create_dir_all(assets.join(dir)).unwrap();
    }
    let png = se_assetpipe::encode_png(2, 2, &[255; 16]).unwrap();
    for name in ["sol", "joueur", "piece", "oubli"] {
        std::fs::write(assets.join(format!("images/{name}.png")), &png).unwrap();
    }
    let scene = r#"{"version":1,"entities":[{"components":{"Transform":{"translation":[0,0]},
        "Sprite":{"image":"images/sol.png","size":[1,1]}}}]}"#;
    std::fs::write(assets.join("scenes/main.sescene"), scene).unwrap();
    let config = "version = 1\nname = \"Arène\"\nplayer_sprite = \"images/joueur.png\"\n";
    std::fs::write(assets.join("serveur.seserver"), config).unwrap();
    let script = "entity.create({ Sprite = { image = \"images/piece.png\" } })";
    std::fs::write(assets.join("resources/arene/server/main.luau"), script).unwrap();
    let runtime = root.join("client.exe");
    std::fs::write(&runtime, b"fake exe").unwrap();
    let mut opts = options(project, root.join("dist"), runtime);
    opts.optimize = true;
    let files = build(&opts).unwrap().pak.files;
    let images: Vec<&String> = files.iter().filter(|f| f.ends_with(".png")).collect();
    assert_eq!(
        images,
        ["images/joueur.png", "images/piece.png", "images/sol.png"],
        "{files:?}"
    );
    assert!(!files.iter().any(|f| f.contains("resources")), "{files:?}");
    let _ = std::fs::remove_dir_all(&root);
}
