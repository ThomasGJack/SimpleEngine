//! Phase 107 : aucun appel d'outil MCP, même absurde, ne doit faire tomber l'éditeur. Chaque
//! outil est appelé avec des arguments plausibles d'après son schéma, puis chaque argument est
//! remplacé tour à tour par des valeurs extrêmes ou du mauvais type.
//!
//! `SE_OUTIL=<nom>` limite à un outil, `SE_OUTIL_APRES=<nom>` reprend après un outil,
//! `SE_EXTREMES=tout` enlève la limite de temps par outil, `SE_EXTREMES_VERBEUX=1` écrit chaque appel avant de le
//! faire.

#![allow(clippy::unwrap_used)]

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use editor::state::EditorState;
use serde_json::{Map, Value, json};

/// Outils qui lancent un programme, un réseau ou un long calcul : leurs arguments sont
/// vérifiés par leurs propres tests.
const SKIPPED: &[&str] = &[
    "backup_now",
    "build_game",
    "build_web",
    "collab_host",
    "collab_join",
    "deploy_server",
    "fidelity_check",
    "list_backups",
    "run_blender_script",
    "tester_play",
];

/// Un appel plus long gèle la fenêtre de l'éditeur. Large : sans carte graphique, une première
/// image prend plus de 20 s sur une machine chargée.
const TOO_SLOW: Duration = Duration::from_secs(60);

/// Images de référence (path tracing, 256 échantillons par défaut) calculées par le processeur :
/// plus d'une minute sur 4 cœurs. Avec une vraie carte graphique, [`TOO_SLOW`] s'applique.
const TOO_SLOW_REFERENCE: Duration = Duration::from_secs(240);
const REFERENCE_TOOLS: &[&str] = &["compare_with_reference", "screenshot_path_traced"];

fn too_slow(tool: &str, state: &EditorState) -> Duration {
    let software = state
        .engine
        .world
        .get_resource::<se_ecs::GpuCapabilities>()
        .is_some_and(|gpu| gpu.adapter.contains("llvmpipe"));
    if software && REFERENCE_TOOLS.contains(&tool) {
        TOO_SLOW_REFERENCE
    } else {
        TOO_SLOW
    }
}

/// Temps passé au plus sur chaque outil, sauf avec `SE_EXTREMES=tout`.
const BUDGET: Duration = Duration::from_millis(100);

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

/// Valeur plausible pour un schéma JSON.
fn plausible(name: &str, schema: &Value) -> Value {
    if let Some(first) = schema["enum"].get(0) {
        return first.clone();
    }
    let kind = match &schema["type"] {
        Value::Array(kinds) => kinds.first().and_then(Value::as_str).unwrap_or("object"),
        other => other.as_str().unwrap_or("object"),
    };
    match (kind, name) {
        ("integer" | "number", _) => schema["minimum"]
            .as_f64()
            .filter(|m| *m >= 1.0)
            .map_or(json!(1), |_| schema["minimum"].clone()),
        ("boolean", _) => json!(true),
        ("string", "path" | "scene") => json!("scenes/essai.sescene"),
        ("string", _) => json!("essai"),
        ("array", _) => {
            let count = schema["minItems"].as_u64().unwrap_or(1).max(1);
            (0..count)
                .map(|_| plausible(name, &schema["items"]))
                .collect()
        }
        _ => schema["properties"].as_object().map_or_else(
            || json!({}),
            |props| {
                props
                    .iter()
                    .map(|(k, v)| (k.clone(), plausible(k, v)))
                    .collect::<Map<_, _>>()
                    .into()
            },
        ),
    }
}

fn hostile() -> Vec<Value> {
    vec![
        json!(null),
        json!(0),
        json!(-1),
        json!(2),
        json!(3e9),
        json!(1e-30),
        json!(-3e38),
        json!(1e300),
        json!(i64::MIN),
        json!(u64::MAX),
        json!(""),
        json!("é\u{0}\u{1F600}/../..\\"),
        json!("x".repeat(5000)),
        json!([]),
        json!([0, 0]),
        json!([1e300, -1e300]),
        json!([1e30, 1e30, 1e30]),
        json!([[1e300, 0], [0, 0], [-1e300, 1]]),
        json!({}),
        json!({ "x": -1e300 }),
    ]
}

struct Rig {
    dir: PathBuf,
    state: EditorState,
}

impl Rig {
    fn new(dir: &Path) -> Self {
        let mut state = EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap();
        state.open_scene(&dir.join("assets/scenes/essai.sescene"));
        Self {
            dir: dir.to_owned(),
            state,
        }
    }
}

/// Parts jouées en même temps : les outils qui calculent une image sont longs sans carte
/// graphique.
const PARTS: usize = 4;

#[test]
fn hostile_tool_calls_never_crash_the_editor_1() {
    check_part(0);
}

#[test]
fn hostile_tool_calls_never_crash_the_editor_2() {
    check_part(1);
}

#[test]
fn hostile_tool_calls_never_crash_the_editor_3() {
    check_part(2);
}

#[test]
fn hostile_tool_calls_never_crash_the_editor_4() {
    check_part(3);
}

/// Appelle un outil sur [`PARTS`], à partir du numéro `part`.
fn check_part(part: usize) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("se_outils_{part}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for part in [
        "scenes",
        "resources",
        "sprites",
        "scripts",
        "models",
        "i18n",
    ] {
        let from = root.join("assets").join(part);
        if from.is_dir() {
            copy_dir(&from, &dir.join("assets").join(part));
        }
    }
    let scene = json!({ "version": 1, "entities": [
        { "components": { "Name": "cube",
            "Transform": { "translation": [0.0, 0.0] },
            "Transform3d": { "translation": [0.0, 1.0, 0.0] },
            "Model3d": { "model": "@cube" } } },
        { "components": { "Name": "sprite",
            "Transform": { "translation": [2.0, 0.0] },
            "Sprite": { "image": "@white" } } },
    ]});
    std::fs::write(dir.join("assets/scenes/essai.sescene"), scene.to_string()).unwrap();

    let only = std::env::var("SE_OUTIL").ok();
    let after = std::env::var("SE_OUTIL_APRES").ok();
    let all = std::env::var_os("SE_EXTREMES").is_some_and(|v| v == "tout");
    let verbose = std::env::var_os("SE_EXTREMES_VERBEUX").is_some();
    let mut rig = Rig::new(&dir);
    let mut tools = se_mcp::all_tools(&rig.state.engine.world);
    assert!(tools.len() > 200, "{} outils seulement", tools.len());
    if let Some(at) = after
        .as_ref()
        .and_then(|a| tools.iter().position(|t| t.name == a))
    {
        tools.drain(..=at);
    }
    let mut failures = Vec::new();
    let mut cases = 0_u32;
    for tool in tools.into_iter().skip(part).step_by(PARTS) {
        if SKIPPED.contains(&tool.name) || only.as_ref().is_some_and(|o| o != tool.name) {
            continue;
        }
        let empty = Map::new();
        let props = tool.schema["properties"].as_object().unwrap_or(&empty);
        let base: Map<String, Value> = props
            .iter()
            .map(|(k, v)| (k.clone(), plausible(k, v)))
            .collect();
        let required: Map<String, Value> = base
            .iter()
            .filter(|(k, _)| {
                tool.schema["required"]
                    .as_array()
                    .is_some_and(|r| r.iter().any(|x| x == *k))
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut calls = vec![Map::new(), required.clone(), base.clone()];
        for name in props.keys() {
            for value in hostile() {
                // Avec les seuls arguments obligatoires : les autres gardent leur défaut.
                let mut call = required.clone();
                call.insert(name.clone(), value);
                if props.contains_key("confirm") && name != "confirm" {
                    call.insert("confirm".into(), json!(true));
                }
                calls.push(call);
            }
        }
        let tool_start = Instant::now();
        for call in calls {
            if !all && tool_start.elapsed() > BUDGET {
                break;
            }
            let shown: String = Value::Object(call.clone())
                .to_string()
                .chars()
                .take(300)
                .collect();
            if verbose {
                eprintln!("> {} {shown}", tool.name);
            }
            cases += 1;
            let again = call.clone();
            let start = Instant::now();
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                let _ = rig.state.run_tool(tool.name, Value::Object(call));
                rig.state.engine.run_ticks(1);
            }));
            if outcome.is_err() {
                failures.push(format!("panique : {} {shown}", tool.name));
                rig = Rig::new(&rig.dir);
            } else if let Some(fault) = rig.state.engine.take_new_faults().first()
                && tool.name != "test_panic"
            {
                // Phase 111 : une panique de système ne remonte plus jusqu'ici.
                failures.push(format!("{fault} : {} {shown}", tool.name));
                rig = Rig::new(&rig.dir);
            } else if start.elapsed() > too_slow(tool.name, &rig.state) {
                eprintln!("LENT {} s : {}", start.elapsed().as_secs(), tool.name);
                // Au premier emploi, le pilote de la carte traduit les shaders de l'outil, une
                // fois pour toutes : jusqu'à deux minutes sur une machine occupée. Un appel lent
                // l'est donc aussi la seconde fois.
                let start = Instant::now();
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    rig.state.run_tool(tool.name, Value::Object(again))
                }));
                if start.elapsed() <= too_slow(tool.name, &rig.state) {
                    continue;
                }
                failures.push(format!(
                    "{} s : {} {shown}",
                    start.elapsed().as_secs(),
                    tool.name
                ));
            }
        }
        if verbose {
            eprintln!("= {} ms {}", tool_start.elapsed().as_millis(), tool.name);
        }
        rig = Rig::new(&rig.dir);
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        only.is_some() || after.is_some() || cases > 1000,
        "{cases} appels seulement"
    );
    assert!(
        failures.is_empty(),
        "{} échec(s) sur {cases} appels :\n{}",
        failures.len(),
        failures.join("\n")
    );
}
