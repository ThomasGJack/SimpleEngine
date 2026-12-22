//! Un jeu compilé fait ce qu'il faisait dans l'éditeur : scripts du projet à côté de ceux des
//! ressources, cinématiques et trajets. Vrai build, vrai programme, monde relu à la fin.
#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

use se_build::{BuildOptions, build};
use serde_json::{Value, json};

const COUNTER: &str = r#"
function on_start(self: EntityId)
    message.on("cine_event", "event")
    message.on("cine_end", "over")
    cine.play("cine/intro.secine")
end
function event(self: EntityId, data: any)
    entity.set(self, "Data", { event = data.text, seen = camera.get().position[1] })
end
function over(self: EntityId, data: any)
    local kept = entity.get(self, "Data")
    kept.over = data.cine
    entity.set(self, "Data", kept)
end
"#;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn project(root: &Path) -> PathBuf {
    let assets = root.join("projet/assets");
    write(
        &assets.join("scenes/niveau.sescene"),
        &json!({ "version": 1, "entities": [
            { "components": { "Name": "camera", "Transform3d": { "translation": [1, 2, 3] }, "Camera3d": {} } },
            { "components": { "Name": "porte", "Transform3d": {} } },
            { "components": { "Name": "garde", "Transform3d": {},
                "TrailPlayback": { "trail": "trails/ronde.setrail" } } },
            { "components": { "Name": "compteur", "Script": { "path": "compteur.luau" }, "Data": {} } }
        ]})
        .to_string(),
    );
    write(&assets.join("scripts/compteur.luau"), COUNTER);
    write(
        &assets.join("cine/intro.secine"),
        &json!({
            "version": 1, "name": "intro", "duration": 1.0,
            "tracks": [{ "target": "porte", "component": "Transform3d", "field": "translation",
                "keys": [{ "t": 0, "value": [0, 0, 0] }, { "t": 1, "value": [0, 4, 0] }] }],
            "camera": { "eye": [{ "t": 0, "value": [50, 5, 0] }], "look_at": [{ "t": 0, "value": [0, 0, 0] }] },
            "events": [{ "t": 0.5, "text": "la porte s'ouvre" }]
        })
        .to_string(),
    );
    let trail = se_trail::TrailFile::from_waypoints(
        "ronde",
        se_trail::TrailKind::Npc,
        20.0,
        &[glam::DVec3::ZERO, glam::DVec3::new(6.0, 0.0, 0.0)],
        &[6.0],
    )
    .unwrap();
    write(&assets.join("trails/ronde.setrail"), &trail.to_json());
    let resource = assets.join("resources/regles");
    write(
        &resource.join("regles.seres"),
        "version = 1\nname = \"regles\"\nserver_scripts = [\"server/main.luau\"]\n",
    );
    write(
        &resource.join("server/main.luau"),
        "function on_start()\n    entity.create({ Name = \"regle\" })\nend\n",
    );
    let file = root.join("projet/jeu.seproj");
    write(
        &file,
        "version = 1\nname = \"Essai\"\nstart_scene = \"scenes/niveau.sescene\"\n\
         resources = [\"regles\"]\n",
    );
    file
}

#[test]
fn a_built_game_plays_its_scripts_cinematics_and_trails() {
    let root = std::env::temp_dir().join(format!("se_jeu_compile_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let report = build(&BuildOptions {
        project: project(&root),
        out: root.join("dist"),
        steam: false,
        target: None,
        platform: None,
        runtime: Some(PathBuf::from(env!("CARGO_BIN_EXE_client"))),
        workspace: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
        optimize: true,
    })
    .unwrap();
    let missing = &report.pipeline.as_ref().unwrap().missing;
    assert!(missing.is_empty(), "{missing:?}");

    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let saved = root.join("fin.sescene");
    let output = Command::new(&report.executable)
        .args(["--headless", "--ticks", "40", "--fast", "--save"])
        .arg(&saved)
        .current_dir(&root)
        .env("HOME", &home)
        .env("LOCALAPPDATA", &home)
        .env_remove("XDG_DATA_HOME")
        .output()
        .unwrap();
    let log = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(output.status.success(), "{log}");
    let scene: Value = serde_json::from_str(&std::fs::read_to_string(&saved).unwrap()).unwrap();
    let find = |name: &str| {
        scene["entities"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| &e["components"])
            .find(|c| c["Name"] == name)
            .unwrap_or_else(|| panic!("« {name} » absent\n{log}\n{scene:#}"))
            .clone()
    };
    find("regle");
    assert_eq!(find("porte")["Transform3d"]["translation"][1], 4.0, "{log}");
    let guard = find("garde");
    assert_eq!(guard["TrailPlayback"]["status"], "finished", "{guard}");
    let x = guard["Transform3d"]["translation"][0].as_f64().unwrap();
    assert!((x - 6.0).abs() < 0.1, "{x}");
    let data = &find("compteur")["Data"];
    assert_eq!(data["event"], "la porte s'ouvre", "{log}");
    assert_eq!(
        data["seen"], 50.0,
        "la caméra filme la cinématique : {data}"
    );
    assert_eq!(data["over"], "cine/intro.secine");
    // La caméra du jeu a repris sa place.
    assert_eq!(
        find("camera")["Transform3d"]["translation"],
        json!([1.0, 2.0, 3.0])
    );
    let _ = std::fs::remove_dir_all(&root);
}
