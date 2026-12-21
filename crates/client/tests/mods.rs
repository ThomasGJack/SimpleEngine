//! Validation phase 86 (Greffe 1) : sur le jeu de démo compilé, un mod ajoute une voiture et
//! remplace une texture sans toucher au `.sepak` ; un mod qui remplace un asset non moddable
//! est refusé avec un message clair. Le build exporte aussi le kit de mod.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use se_build::{BuildOptions, build};

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(from, to).unwrap();
}

#[test]
fn mod_adds_a_car_and_replaces_a_texture_without_touching_the_pak() {
    let root = std::env::temp_dir().join(format!("se_phase86_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let assets = workspace.join("assets").canonicalize().unwrap();

    // Jeu de démo avec la section [mods] : la scène, trois composants et une texture ouverts.
    let project = root.join("demo_mods.seproj");
    write(
        &project,
        &format!(
            "version = 1\nname = \"Demo Mods\"\ngame_version = \"0.1.0\"\nassets = {:?}\n\
             start_scene = \"scenes/sprites_1000.sescene\"\n\n[mods]\nenabled = true\n\
             components = [\"Name\", \"Sprite\", \"Transform\"]\n\
             data = [\"scenes/sprites_1000.sescene\"]\nreplaceable = [\"test/smiley_16.png\"]\n\
             hooks = [\"on_vehicle_spawn\"]\npermissions = [\"entities\"]\n",
            assets.display().to_string()
        ),
    );
    let report = build(&BuildOptions {
        project,
        out: root.join("dist"),
        steam: false,
        target: None,
        platform: None,
        runtime: Some(PathBuf::from(env!("CARGO_BIN_EXE_client"))),
        workspace,
        optimize: true,
    })
    .unwrap();

    // Kit de mod : seulement ce qui est ouvert.
    let kit = report.modkit.clone().unwrap();
    assert_eq!(kit.data, ["scenes/sprites_1000.sescene"]);
    assert_eq!(kit.replaceable, ["test/smiley_16.png"]);
    let schemas = std::fs::read_to_string(kit.dir.join("schemas/components.json")).unwrap();
    assert!(schemas.contains("\"image\""), "{schemas}");
    assert!(
        std::fs::read_to_string(kit.dir.join("hooks.md"))
            .unwrap()
            .contains("on_vehicle_spawn")
    );
    let manifest = se_build::ModKitManifest::load(&kit.dir).unwrap();
    assert_eq!(manifest.game_id, "demo-mods");

    let pak = report.game_dir.join(se_build::DIST_PAK_NAME);
    let pak_before = std::fs::read(&pak).unwrap();

    // Mod 1 : une voiture (nouvelle image + entité ajoutée par JSON Patch) et une texture
    // remplacée. Signé par son auteur.
    let mods = report.game_dir.join("mods");
    let car = mods.join("voitures");
    write(
        &car.join("mod.toml"),
        "version = 1\nid = \"thomas.voitures\"\nname = \"Voitures\"\nauthors = [\"Thomas\"]\n\
         mod_version = \"1.0.0\"\n[compat]\ngame = \"demo-mods\"\ngame_version = \">=0.1\"\n\
         [permissions]\nrequests = [\"entities\"]\n",
    );
    copy(
        &assets.join("2d/caisse.png"),
        &car.join("assets/voitures/voiture.png"),
    );
    copy(
        &assets.join("2d/heros.png"),
        &car.join("assets/test/smiley_16.png"),
    );
    write(
        &car.join("patches/scenes/sprites_1000.sescene.jsonpatch"),
        r#"[{"op": "add", "path": "/entities/-", "value": {"components": {
            "Name": "voiture",
            "Sprite": {"image": "voitures/voiture.png", "size": [1.5, 0.8], "color": [1, 1, 1, 1]},
            "Transform": {"translation": [0.0, -7.0], "rotation": 0.0, "scale": [1.0, 1.0]}}}}]"#,
    );
    // Phase 87 : un script Luau du mod klaxonne au démarrage.
    write(
        &car.join("server/main.luau"),
        "function on_start()\n    entity.create({ Name = \"klaxon\" })\nend\n",
    );
    let (secret, _public) = se_mods::generate_key().unwrap();
    se_mods::sign_mod(&car, &secret).unwrap();

    // Mod 2 : remplace la scène, qui n'est pas un asset remplaçable → refusé.
    let cheat = mods.join("triche");
    write(
        &cheat.join("mod.toml"),
        "version = 1\nid = \"autre.triche\"\nname = \"Triche\"\nmod_version = \"1.0.0\"\n\
         [compat]\ngame = \"demo-mods\"\n",
    );
    write(&cheat.join("assets/scenes/sprites_1000.sescene"), "{}");

    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let saved = root.join("monde.sescene");
    let output = Command::new(&report.executable)
        .args(["--headless", "--ticks", "10", "--fast", "--save"])
        .arg(&saved)
        .current_dir(&root)
        .env("HOME", &home)
        .env("LOCALAPPDATA", &home)
        .env_remove("XDG_DATA_HOME")
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    assert!(
        output.status.success(),
        "{stdout}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(stdout.contains("mod « autre.triche » refusé"), "{stdout}");
    assert!(
        stdout.contains("« scenes/sprites_1000.sescene » n'est pas remplaçable"),
        "{stdout}"
    );
    assert!(
        stdout.contains("1 actif(s) [thomas.voitures 1.0.0]"),
        "{stdout}"
    );
    assert!(stdout.contains("1 asset(s) remplacé(s)"), "{stdout}");
    assert!(stdout.contains("1001 entités"), "voiture ajoutée\n{stdout}");

    // La voiture tourne dans le monde, la texture vue par le jeu est celle du mod.
    let world = std::fs::read_to_string(&saved).unwrap();
    assert!(
        world.contains("\"voiture\""),
        "voiture absente du monde sauvegardé"
    );
    let overlay = stdout
        .split("mods posés dans « ")
        .nth(1)
        .and_then(|s| s.split(" »").next())
        .map(PathBuf::from)
        .unwrap();
    assert_eq!(
        std::fs::read(overlay.join("test/smiley_16.png")).unwrap(),
        std::fs::read(assets.join("2d/heros.png")).unwrap()
    );
    assert!(overlay.join("voitures/voiture.png").is_file());

    // Le .sepak n'a pas bougé.
    assert_eq!(std::fs::read(&pak).unwrap(), pak_before);
    let _ = std::fs::remove_dir_all(&root);
}
