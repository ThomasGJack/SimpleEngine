//! Phase 157 : rien de publié ne disparaît sans remplacement.
//!
//! L'API publique courante (fonctions Luau, outils MCP, composants, formats) est relevée sur un
//! vrai serveur et un vrai éditeur, puis comparée à chaque `crates/compat/api/<version>.json`.
//!
//! Publier une version : `SE_FREEZE_API=1 cargo test -p server --test public_api` écrit l'API
//! de la version du workspace (voir `docs/compatibilite.md`).

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use editor::state::EditorState;
use se_compat::{
    ENGINE_VERSION, FormatSurface, McpSurface, PublicApi, Replacements, breaks, engine_version,
    published_apis,
};
use se_core::{Engine, FileKind};
use se_ecs::world::World;
use se_mcp::ToolDef;
use se_net::ServerConfig;
use se_script::ScriptHost;
use serde_json::{Value, json};
use server::{GameServer, ServerSetup};

/// Constantes `*_VERSION` qui ne décrivent pas un fichier de jeu : protocoles, caches, fichiers
/// que le moteur écrit et relit seul.
const NOT_GAME_FILES: &[&str] = &[
    "PROTOCOL_VERSION",
    "NATIVE_API_VERSION",
    "MASTER_API_VERSION",
    "TEXTURE_CACHE_VERSION",
    "PERF_VERSION",
    "CRASH_VERSION",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Champs d'un composant, lus dans l'erreur « champ inconnu » de sa lecture.
fn fields(engine: &Engine, name: &str) -> BTreeSet<String> {
    let mut world = World::new();
    let mut entity = world.spawn_empty();
    let Err(error) = engine
        .registry
        .insert(&mut entity, name, json!({ "__inconnu__": 0 }))
    else {
        return BTreeSet::new();
    };
    let error = error.to_string();
    let Some((_, list)) = error.split_once("`__inconnu__`, expected") else {
        return BTreeSet::new();
    };
    list.split('`')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

fn add_engine(api: &mut PublicApi, engine: &mut Engine) {
    for name in engine.registry.names() {
        let found = fields(engine, name);
        api.components
            .entry(name.to_owned())
            .or_default()
            .extend(found);
    }
    let host = engine.world.remove_non_send::<ScriptHost>().unwrap();
    api.luau.extend(host.api_names(&mut engine.world).unwrap());
    engine.world.insert_non_send(host);
}

fn add_tools(api: &mut PublicApi, tools: Vec<ToolDef>) {
    for tool in tools {
        let names = |v: Option<&Value>| -> BTreeSet<String> {
            match v {
                Some(Value::Object(map)) => map.keys().cloned().collect(),
                Some(Value::Array(items)) => items
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect(),
                _ => BTreeSet::new(),
            }
        };
        api.mcp.insert(
            tool.name.to_owned(),
            McpSurface {
                params: names(tool.schema.get("properties")),
                required: names(tool.schema.get("required")),
            },
        );
    }
}

/// Versions des formats, lues dans les sources : un nouveau format est suivi sans rien déclarer.
fn formats() -> BTreeMap<String, FormatSurface> {
    fn visit(dir: &Path, name: &str, out: &mut BTreeMap<String, FormatSurface>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                visit(&path, name, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                for line in std::fs::read_to_string(&path).unwrap().lines() {
                    let line = line.trim();
                    let found = line
                        .strip_prefix("pub const ")
                        .or_else(|| line.strip_prefix("const "))
                        .and_then(|l| l.split_once(": u32 = "))
                        .filter(|(c, _)| c.ends_with("_VERSION") && !NOT_GAME_FILES.contains(c))
                        .and_then(|(c, v)| Some((c, v.trim_end_matches(';').parse().ok()?)));
                    if let Some((constant, version)) = found {
                        out.insert(
                            format!("{name}::{constant}"),
                            FormatSurface {
                                reads_from: version,
                                writes: version,
                            },
                        );
                    }
                }
            }
        }
    }
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(root().join("crates")).unwrap() {
        let path = entry.unwrap().path();
        let src = path.join("src");
        if src.is_dir() {
            visit(&src, &path.file_name().unwrap().to_string_lossy(), &mut out);
        }
    }
    // Formats convertis à l'ouverture (phase 111).
    for (kind, constant) in FileKind::ALL.map(|k| match k {
        FileKind::Scene => (k, "core::SCENE_VERSION"),
        FileKind::Prefab => (k, "core::PREFAB_VERSION"),
    }) {
        let oldest = kind.steps().iter().map(|s| s.from).min();
        out.get_mut(constant).unwrap().reads_from = oldest.unwrap_or(kind.version());
    }
    // `input.toml` : la version 1 (actions seules) est lue telle quelle, sans conversion.
    let first = "version = 1\n[actions]\njump = [\"Key:Space\"]\n";
    if se_input::InputMap::from_toml_str(first, Path::new("input.toml"))
        .is_ok_and(|map| map.actions().count() == 1)
    {
        out.get_mut("input::INPUT_MAP_VERSION").unwrap().reads_from = 1;
    }
    // `.sevehicle` : la version 1 (avant l'atelier) est lue telle quelle.
    let first = "version = 1\nname = \"ancien\"\n[params.car]\nmax_speed = 50.0\n";
    if se_vehicle::VehicleType::from_toml(first, "ancien.sevehicle")
        .is_ok_and(|ty| ty.params.top_speed() > 0.0)
    {
        out.get_mut("vehicle::VEHICLE_TYPE_VERSION")
            .unwrap()
            .reads_from = 1;
    }
    out
}

fn current() -> PublicApi {
    let dir = std::env::temp_dir().join(format!("se-api-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("assets/scripts")).unwrap();
    let mut api = PublicApi {
        version: ENGINE_VERSION.to_owned(),
        formats: formats(),
        ..PublicApi::default()
    };
    let mut editor = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
    add_engine(&mut api, &mut editor.engine);
    let config = ServerConfig {
        port: 0,
        ..ServerConfig::load(root().join("assets/server.seserver")).unwrap()
    };
    let mut server = {
        let resources = root().join("assets/resources");
        let setup = ServerSetup {
            resources: Some(&resources),
            ..ServerSetup::default()
        };
        GameServer::with_setup(&config, setup).unwrap()
    };
    add_engine(&mut api, &mut server.engine);
    add_tools(&mut api, se_mcp::tool_defs());
    add_tools(&mut api, editor::mcp_tools::editor_tool_defs());
    add_tools(&mut api, server::mcp::server_tool_defs());
    drop(editor);
    let _ = std::fs::remove_dir_all(&dir);
    api
}

/// Les annotations de chaque outil servi (moteur, éditeur, serveur) disent la vérité sur ce que
/// son schéma laisse voir.
#[test]
fn every_tool_says_what_it_can_do() {
    let mut tools = se_mcp::tool_defs();
    tools.extend(editor::mcp_tools::editor_tool_defs());
    tools.extend(server::mcp::server_tool_defs());
    let mut wrong = Vec::new();
    for tool in &tools {
        let hints = tool.hints;
        if hints.read_only && (hints.destructive || !hints.idempotent) {
            wrong.push(format!("{} : une lecture ne détruit rien", tool.name));
        }
        // Un outil qui demande confirmation peut faire perdre quelque chose.
        let asks = ["confirm", "discard"]
            .iter()
            .any(|p| tool.schema["properties"].get(p).is_some());
        if asks && !hints.destructive {
            wrong.push(format!(
                "{} : demande confirmation, donc destructif",
                tool.name
            ));
        }
        // Ce que le logiciel d'une IA couperait, refuserait ou laisserait deviner.
        for problem in se_mcp::problems(tool) {
            wrong.push(format!("{} : {problem}", tool.name));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn nothing_published_disappears_without_a_replacement() {
    let api = current();
    let dir = root().join("crates/compat/api");
    if std::env::var_os("SE_FREEZE_API").is_some() {
        let file = dir.join(format!("{ENGINE_VERSION}.json"));
        std::fs::write(&file, api.to_json().unwrap()).unwrap();
        println!("API de la {ENGINE_VERSION} figée dans {}", file.display());
    }
    assert!(api.luau.contains("entity.get") && api.mcp.contains_key("run"));
    assert!(api.components["Sprite"].contains("image"));
    let published = published_apis(&dir).unwrap();
    assert!(!published.is_empty());
    let table = Replacements::shipped();
    let mut found = Vec::new();
    for old in &published {
        found.extend(breaks(old, &api, table, engine_version()));
    }
    found.sort();
    found.dedup();
    assert!(
        found.is_empty(),
        "{} rupture(s) de compatibilité :\n- {}\nRègle : docs/compatibilite.md",
        found.len(),
        found.join("\n- ")
    );
    // La preuve que le contrôle voit un retrait : la même API, une fonction, un outil et un
    // champ en moins.
    let mut cut = api.clone();
    cut.luau.remove("entity.get");
    cut.mcp.remove("run");
    cut.components.get_mut("Sprite").unwrap().remove("image");
    let found = breaks(&published[0], &cut, table, engine_version());
    assert_eq!(found.len(), 3, "{found:#?}");
}
