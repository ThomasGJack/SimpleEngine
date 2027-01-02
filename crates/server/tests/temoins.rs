//! Phase 157 : les projets d'exemple de chaque version publiée s'ouvrent, se jouent et se
//! compilent avec la version courante, sans modification à la main.
//!
//! `tests/temoins/<version>/` contient les exemples tels que publiés (`scripts/figer-version.sh`).
//! Rien n'y est jamais retouché : un témoin qui échoue montre une rupture à réparer dans le
//! moteur.

#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use editor::state::{EditorState, Severity};
use se_build::{BuildOptions, DistPlatform, ProjectFile, build, mount_pak, upgrade};
use se_net::ServerConfig;
use se_script::{LogLevel, ScriptHost};
use server::{GameServer, ServerSetup};

/// Durée jouée par scène : 3 s à 20 Hz.
const TICKS: u64 = 60;

fn witnesses() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/temoins");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    assert!(!dirs.is_empty());
    dirs
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Fichiers du projet (hors dossiers cachés) et leur contenu.
fn contents(dir: &Path, out: &mut BTreeMap<PathBuf, Vec<u8>>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            contents(&path, out);
        } else {
            out.insert(path.clone(), std::fs::read(&path).unwrap());
        }
    }
}

fn with_extension(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut all = BTreeMap::new();
    contents(dir, &mut all);
    all.into_keys()
        .filter(|p| p.extension().is_some_and(|e| e == extension))
        .collect()
}

/// Dossiers de projet d'une version : la racine (projet de démo) et chaque exemple.
fn projects(root: &Path) -> Vec<PathBuf> {
    let mut dirs = vec![root.to_owned()];
    dirs.extend(
        std::fs::read_dir(root.join("examples"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.join("assets").is_dir()),
    );
    dirs.sort();
    dirs
}

fn errors(state: &EditorState) -> Vec<String> {
    state
        .console
        .iter()
        .filter(|l| l.severity == Severity::Error)
        .map(|l| l.text.clone())
        .collect()
}

/// `true` si la scène fait tourner des scripts de ressources : elle se joue avec
/// `--resources`, l'éditeur ne connaît que `scripts/`.
fn needs_resources(project: &Path, scene: &Path) -> bool {
    let text = std::fs::read_to_string(scene).unwrap();
    let scene: serde_json::Value = serde_json::from_str(&text).unwrap();
    let assets = project.join("assets");
    scene["entities"].as_array().is_some_and(|entities| {
        entities
            .iter()
            .filter_map(|e| e["components"]["Script"]["path"].as_str())
            .any(|p| {
                !assets.join("scripts").join(p).exists()
                    && assets.join("resources").join(p).exists()
            })
    })
}

/// Fait tourner un serveur avec ses ressources. Renvoie les erreurs.
fn serve(project: &Path, file: &Path, scene: Option<&Path>) -> Vec<String> {
    let mut config = ServerConfig {
        port: 0,
        ..ServerConfig::load(file).unwrap()
    };
    if let Some(scene) = scene {
        config.scene = Some(scene.to_owned());
    }
    let resources = project.join("assets/resources");
    let setup = ServerSetup {
        resources: Some(&resources),
        ..ServerSetup::default()
    };
    let name = scene.unwrap_or(file).display().to_string();
    let mut server = match GameServer::with_setup(&config, setup) {
        Ok(server) => server,
        Err(e) => return vec![format!("{} : {e:#}", file.display())],
    };
    for _ in 0..TICKS {
        server.tick();
    }
    let host = server.engine.world.get_non_send::<ScriptHost>().unwrap();
    host.logs
        .entries()
        .filter(|l| l.level == LogLevel::Error)
        .map(|l| format!("{name} : {l}"))
        .collect()
}

/// Ouvre et joue toutes les scènes d'un projet dans l'éditeur. Renvoie les erreurs.
fn open_and_play(project: &Path, work: &Path) -> (usize, Vec<String>) {
    let mut found = Vec::new();
    let scenes = with_extension(&project.join("assets"), "sescene");
    let mut state = EditorState::new(project.join("assets"), work.join("mcp.toml")).unwrap();
    for scene in &scenes {
        state.console.clear();
        state.open_scene(scene);
        let entities = std::fs::read_to_string(scene).unwrap();
        let entities: serde_json::Value = serde_json::from_str(&entities).unwrap();
        let expected = entities["entities"].as_array().map_or(0, Vec::len);
        let loaded = se_core::scene_entities(&mut state.engine.world, &state.engine.registry);
        if loaded.len() < expected {
            found.push(format!(
                "{} : {} entité(s) sur {expected}",
                scene.display(),
                loaded.len()
            ));
        }
        if needs_resources(project, scene) {
            let config = project.join("assets/server.seserver");
            found.extend(serve(project, &config, Some(scene)));
        } else {
            state.step(TICKS);
            state.update(Duration::ZERO);
        }
        found.extend(
            errors(&state)
                .into_iter()
                .map(|e| format!("{} : {e}", scene.display())),
        );
        state.stop();
    }
    (scenes.len(), found)
}

/// Compile le projet comme `sebuild` (sans recompiler le moteur) et vérifie que l'archive se
/// monte avec sa scène de départ.
fn compile(project: &Path, work: &Path) -> Vec<String> {
    let mut files = with_extension(project, "seproj");
    files.retain(|f| f.parent() == Some(project));
    if files.is_empty() {
        // Exemple publié sans `.seproj` : celui que l'utilisateur écrivait à cette version.
        let scene = with_extension(&project.join("assets"), "sescene").remove(0);
        let start = scene.strip_prefix(project.join("assets")).unwrap();
        let file = work.join("exemple.seproj");
        std::fs::write(
            &file,
            format!(
                "version = 1\nname = \"Exemple\"\nassets = \"assets\"\nstart_scene = \"{}\"\n",
                start.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        copy(&project.join("assets"), &work.join("assets"));
        files.push(file);
    }
    let runtime = work.join("client");
    std::fs::write(&runtime, b"moteur").unwrap();
    let mut found = Vec::new();
    for file in files {
        let out = work.join("dist");
        let options = BuildOptions {
            project: file.clone(),
            out: out.clone(),
            steam: false,
            target: None,
            platform: Some(DistPlatform::Windows),
            runtime: Some(runtime.clone()),
            // Les ressources officielles viennent du moteur courant.
            workspace: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
            optimize: true,
        };
        if let Err(e) = build(&options) {
            found.push(format!("{} : {e}", file.display()));
            continue;
        }
        let mounted = mount_pak(&out.join("game/data.sepak"), &work.join("cache")).unwrap();
        let mut state = EditorState::new(mounted.assets_dir(), work.join("mcp-dist.toml")).unwrap();
        state.open_scene(&mounted.start_scene());
        state.step(TICKS);
        state.update(Duration::ZERO);
        found.extend(
            errors(&state)
                .into_iter()
                .map(|e| format!("{} compilé : {e}", file.display())),
        );
    }
    found
}

#[test]
fn projects_of_every_published_version_open_play_and_build() {
    let mut found = Vec::new();
    for version in witnesses() {
        let name = version.file_name().unwrap().to_string_lossy().into_owned();
        let work = std::env::temp_dir().join(format!("se-temoin-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        copy(&version, &work.join("projet"));
        let mut scenes = 0;
        for (i, project) in projects(&work.join("projet")).iter().enumerate() {
            let scratch = work.join(format!("essai-{i}"));
            std::fs::create_dir_all(&scratch).unwrap();
            let (count, errors) = open_and_play(project, &scratch);
            scenes += count;
            found.extend(errors);
            found.extend(compile(project, &scratch));
        }
        // Les serveurs d'exemple démarrent et tournent.
        for file in with_extension(&work.join("projet/assets"), "seserver") {
            found.extend(serve(&work.join("projet"), &file, None));
        }
        println!("témoins {name} : {scenes} scènes ouvertes et jouées");
        assert!(scenes > 0);
        std::fs::remove_dir_all(&work).unwrap();
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn upgrading_an_old_project_then_going_back_changes_nothing() {
    for version in witnesses() {
        let name = version.file_name().unwrap().to_string_lossy().into_owned();
        let work = std::env::temp_dir().join(format!("se-maj-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        let project = work.join("projet");
        copy(&version, &project);
        let mut before = BTreeMap::new();
        contents(&project, &mut before);

        let file = upgrade::find_project(&project, None).unwrap();
        let plan = upgrade::plan(&file).unwrap();
        println!("{name} : {}", plan.summary());
        let (_, ops) = plan.ops().unwrap();
        upgrade::apply(&ops).unwrap();
        assert!(upgrade::plan(&file).unwrap().is_empty());
        assert!(ProjectFile::load(&file).unwrap().engine.is_some());
        let scratch = work.join("essai");
        std::fs::create_dir_all(&scratch).unwrap();
        let (_, errors) = open_and_play(&project, &scratch);
        assert!(errors.is_empty(), "{}", errors.join("\n"));

        let (_, ops) = upgrade::rollback(&file, false).unwrap();
        upgrade::apply(&ops).unwrap();
        let mut after = BTreeMap::new();
        contents(&project, &mut after);
        assert!(before == after, "{name} : le retour arrière diffère");
        std::fs::remove_dir_all(&work).unwrap();
    }
}

/// Réglages que l'enregistrement n'écrit pas quand ils ont leur valeur par défaut.
const DEFAULTS: [(&str, &str); 2] = [("UiLabel.background", "true"), ("PointLight.blend", "0.3")];

/// Valeurs de `old` absentes ou différentes dans `new`. Un champ ajouté depuis ne compte pas.
fn lost(old: &serde_json::Value, new: &serde_json::Value, at: &str, out: &mut Vec<String>) {
    use serde_json::Value;
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            for (key, value) in a {
                let at = format!("{at}.{key}");
                match b.get(key) {
                    Some(other) => lost(value, other, &at, out),
                    None if DEFAULTS.iter().any(|(field, usual)| {
                        at.ends_with(field)
                            && serde_json::from_str(usual)
                                .is_ok_and(|usual: serde_json::Value| usual == *value)
                    }) => {}
                    None => out.push(format!("{at} : {value} perdu")),
                }
            }
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => {
            for (i, (a, b)) in a.iter().zip(b).enumerate() {
                lost(a, b, &format!("{at}[{i}]"), out);
            }
        }
        (Value::Number(a), Value::Number(b)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            if (a - b).abs() > 1e-5 * a.abs().max(1.0) {
                out.push(format!("{at} : {a} devenu {b}"));
            }
        }
        _ if old == new => {}
        _ => out.push(format!("{at} : {old} devenu {new}")),
    }
}

/// Un débutant ouvre son ancien projet et enregistre : l'ouverture ne touche à aucun fichier, et
/// la scène enregistrée garde tout ce qu'il y avait mis.
#[test]
fn saving_an_old_scene_keeps_everything_in_it() {
    let mut found = Vec::new();
    for version in witnesses() {
        let name = version.file_name().unwrap().to_string_lossy().into_owned();
        let work = std::env::temp_dir().join(format!("se-garde-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&work);
        copy(&version, &work.join("projet"));
        for project in projects(&work.join("projet")) {
            let assets = project.join("assets");
            let mut state = EditorState::new(assets.clone(), work.join("mcp.toml")).unwrap();
            for scene in with_extension(&assets, "sescene") {
                let read = || std::fs::read_to_string(&scene).unwrap();
                let before = read();
                state.open_scene(&scene);
                assert!(read() == before, "{} changé à l'ouverture", scene.display());
                state.save_scene();
                let parse = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
                let (old, new) = (parse(&before), parse(&read()));
                let (old, new) = (
                    old["entities"].as_array().unwrap(),
                    new["entities"].as_array().unwrap(),
                );
                let place = scene.strip_prefix(&work).unwrap().display().to_string();
                if old.len() != new.len() {
                    found.push(format!("{name} {place} : {} → {}", old.len(), new.len()));
                }
                for (i, (a, b)) in old.iter().zip(new).enumerate() {
                    let at = format!("{name} {place} {i}");
                    lost(&a["components"], &b["components"], &at, &mut found);
                }
            }
        }
        std::fs::remove_dir_all(&work).unwrap();
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
