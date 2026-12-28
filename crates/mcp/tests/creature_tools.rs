//! Phase 177 par MCP : « une araignée à six pattes, lourde devant » naît d'une phrase, marche vers
//! son but, encaisse une bourrade, et une leçon se lance, se suit et s'arrête.

#![allow(clippy::unwrap_used)]

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use se_physics::Physics3dConfig;
use serde_json::{Value, json};

struct Ai {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    dir: std::path::PathBuf,
}

impl Ai {
    fn new(name: &str) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::install_physics3d(&mut engine, Physics3dConfig::default()).unwrap();
        let dir = std::env::temp_dir().join(format!("se_creatures_{name}_{}", std::process::id()));
        se_creature::install_creatures(&mut engine, &dir).unwrap();
        Self {
            engine,
            history: CommandHistory::default(),
            run: RunState { paused: true },
            dir,
        }
    }

    fn ask(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let mut log = McpLog::default();
        let (request, mut rx) = McpRequest::new("ia", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut log,
            assets_root: &self.dir,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        Ok(match rx.try_recv().unwrap()?.into_iter().next() {
            Some(ToolContent::Json(v)) => v,
            Some(ToolContent::Text(t)) => serde_json::from_str(&t).unwrap_or(Value::String(t)),
            _ => Value::Null,
        })
    }

    fn call(&mut self, tool: &str, args: Value) -> Value {
        self.ask(tool, args)
            .unwrap_or_else(|e| panic!("{tool} : {e}"))
    }

    fn place(&mut self, id: u64) -> [f64; 3] {
        let t = self.call("get_component", json!({"id": id, "name": "Transform3d"}));
        [0, 1, 2].map(|k| t["translation"][k].as_f64().unwrap())
    }

    fn seconds(&mut self, s: usize) {
        for _ in 0..s {
            self.call("step", json!({ "n": 20 }));
        }
    }

    fn state(&mut self, id: u64) -> Value {
        self.call("creature_state", json!({ "id": id }))
    }
}

impl Drop for Ai {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_sentence_makes_a_creature_that_walks_to_its_goal() {
    let mut ai = Ai::new("but");
    let born = ai.call(
        "creature_create",
        json!({"text": "une araignée à six pattes, lourde devant", "minutes": 0, "goal": [4, 0, -6]}),
    );
    assert_eq!(born["legs"], 6, "{born}");
    assert_eq!(born["floor_added"], true, "scène vide : un sol est posé");
    let id = born["id"].as_u64().unwrap();
    let model = ai.dir.join(born["model"].as_str().unwrap());
    assert!(model.exists(), "peau écrite : {}", model.display());

    for _ in 0..40 {
        ai.seconds(1);
        if ai.state(id)["arrived"] == true {
            break;
        }
    }
    let state = ai.state(id);
    assert_eq!(state["arrived"], true, "{state} en {:?}", ai.place(id));
    assert_eq!(
        (&state["falls"], &state["stance"]),
        (&json!(0), &json!("debout"))
    );

    // Une bourrade de côté ne la fait pas tomber, puis elle repart.
    ai.call("creature_push", json!({ "id": id }));
    ai.seconds(3);
    assert_eq!(ai.state(id)["stance"], "debout");
    ai.call(
        "creature_order",
        json!({"id": id, "speed": 0.3, "turn": 0.2}),
    );
    let before = ai.state(id)["walked"].as_f64().unwrap();
    ai.seconds(4);
    let state = ai.state(id);
    assert!(state["walked"].as_f64().unwrap() > before + 0.4, "{state}");

    // Un seul undo par geste : l'ordre, puis la créature et son sol.
    for _ in 0..2 {
        ai.call("undo", json!({}));
    }
    assert_eq!(ai.call("creature_state", json!({}))["count"], 0);
}

#[test]
fn a_moved_or_reloaded_creature_keeps_living() {
    let mut ai = Ai::new("reprise");
    let id = ai.call(
        "creature_create",
        json!({"text": "un chien", "minutes": 0, "goal": [0, 0, -15]}),
    )["id"]
        .as_u64()
        .unwrap();
    ai.seconds(4);
    let on_the_way = ai.place(id);
    assert!(on_the_way[2] < -0.5, "{on_the_way:?}");

    // Enregistrer puis relire la scène en plein pas : elle reprend, sans tomber ni sursauter.
    ai.call("save_scene", json!({"path": "essai.sescene"}));
    ai.call(
        "load_scene",
        json!({"path": "essai.sescene", "confirm": true}),
    );
    let id = ai.call("creature_state", json!({}))["creatures"][0]["id"]
        .as_u64()
        .unwrap();
    ai.seconds(1);
    let [x, _, z] = ai.place(id);
    let jump = (x - on_the_way[0]).hypot(z - on_the_way[2]);
    assert!(jump < 1.5, "{on_the_way:?} puis {x} {z}");
    ai.seconds(4);
    let state = ai.state(id);
    assert_eq!(
        (&state["falls"], &state["stance"]),
        (&json!(0), &json!("debout"))
    );

    // Déplacée par le jeu, elle est vraiment ailleurs, et suit quelqu'un.
    let y = ai.place(id)[1];
    ai.call(
        "set_component",
        json!({"id": id, "name": "Transform3d", "value": {"translation": [10, y, 10]}}),
    );
    let friend = ai.call(
        "creature_create",
        json!({"text": "un crabe", "minutes": 0, "position": [10, 0, 4]}),
    )["id"]
        .as_u64()
        .unwrap();
    ai.call("creature_order", json!({"id": id, "follow": friend}));
    ai.seconds(10);
    let ([ax, _, az], [bx, _, bz]) = (ai.place(id), ai.place(friend));
    let gap = (ax - bx).hypot(az - bz);
    assert!(gap < 2.5, "à {gap} m de celle qu'elle suit");
}

#[test]
fn a_lesson_starts_queues_and_stops() {
    let mut ai = Ai::new("lecon");
    let a = ai.call(
        "creature_create",
        json!({"text": "un oiseau à deux pattes", "minutes": 5}),
    )["id"]
        .as_u64()
        .unwrap();
    let b = ai.call(
        "creature_create",
        json!({"text": "un chien", "minutes": 5, "position": [5, 0, 0]}),
    )["id"]
        .as_u64()
        .unwrap();
    assert_eq!(ai.state(b)["lesson"]["step"], "en attente");
    ai.seconds(1);
    ai.call("creature_train", json!({"id": b, "stop": true}));
    ai.call("creature_train", json!({"id": a, "stop": true}));
    let mut state = Value::Null;
    for _ in 0..600 {
        state = ai.state(a);
        if state["lesson"]["step"] == "arrêtée" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    assert_eq!(state["lesson"]["step"], "arrêtée", "{state}");
    assert!(
        state["lesson"]["report"]["tries"].as_u64().unwrap() > 0,
        "{state}"
    );
    assert!(state["problem"].is_null(), "{state}");
}

#[test]
fn a_drawing_makes_a_creature_and_mistakes_are_explained() {
    let mut ai = Ai::new("croquis");
    let oval: Vec<[f64; 2]> = (0..=24)
        .map(|i| {
            let (s, c) = (f64::from(i) / 24.0 * std::f64::consts::TAU).sin_cos();
            [200.0 + 100.0 * c, 100.0 + 35.0 * s]
        })
        .collect();
    let born = ai.call(
        "creature_create",
        json!({
            "drawing": [oval, [[130, 120], [140, 170], [130, 220]], [[270, 120], [260, 170], [270, 220]]],
            "height": 0.8, "text": "un chien rouge", "minutes": 0, "goal": [0, 0, -6],
        }),
    );
    assert_eq!(born["legs"], 4, "{born}");
    let id = born["id"].as_u64().unwrap();
    ai.seconds(6);
    let state = ai.state(id);
    assert_eq!(state["falls"], 0, "{state}");
    assert!(ai.place(id)[2] < -1.0, "{:?}", ai.place(id));

    for (args, word) in [
        (json!({}), "drawing"),
        (json!({"text": "un ver à 0 patte"}), "2 à 12"),
        (json!({"drawing": [[[0, 0], [1, 1]]]}), "tronc"),
    ] {
        let error = ai.ask("creature_create", args).unwrap_err();
        assert!(error.contains(word), "{error}");
    }
    let error = ai.ask("creature_order", json!({"id": 999})).unwrap_err();
    assert!(error.contains(&id.to_string()), "{error}");
}

#[test]
fn undoing_a_creature_takes_its_brains_away_and_ends_its_lesson() {
    let mut ai = Ai::new("annuler");
    let folder = ai.dir.join("creatures");
    let files = || {
        let mut all: Vec<_> = std::fs::read_dir(&folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| (f.file_name(), std::fs::read(f.path()).unwrap()))
            .collect();
        all.sort();
        all
    };
    let id = ai.call(
        "creature_create",
        json!({"text": "un chien", "name": "essai", "minutes": 5}),
    )["id"]
        .as_u64()
        .unwrap();
    let born = files();
    assert_eq!(born.len(), 5, "un modèle et deux cerveaux de deux fichiers");

    ai.call("undo", json!({}));
    assert_eq!(files().len(), 0);
    // La leçon s'en aperçoit et finit bien avant ses cinq minutes, sans rien réécrire.
    let begun = std::time::Instant::now();
    while ai
        .engine
        .world
        .resource::<se_creature::Lessons>()
        .running()
        .is_some()
    {
        assert!(begun.elapsed().as_secs() < 120, "la leçon continue");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert_eq!(files().len(), 0);

    ai.call("redo", json!({}));
    assert_eq!(files(), born);

    // Tout réapprendre remplace les cerveaux ; annuler rend ceux d'avant.
    ai.call(
        "creature_train",
        json!({"id": id, "minutes": 5, "from_scratch": true}),
    );
    assert_ne!(files(), born);
    ai.call("undo", json!({}));
    assert_eq!(files(), born);
}

/// Critère de la phase 177, d'une phrase à l'examen, comme une IA. Une vingtaine de minutes au plus
/// sur huit cœurs : `cargo test --release -p se_mcp --test creature_tools -- --ignored --nocapture`.
#[test]
#[ignore = "cinq leçons complètes"]
fn five_sentences_make_five_creatures_that_pass_their_exam() {
    let mut ai = Ai::new("examens");
    for (text, legs) in [
        ("une autruche", 2),
        ("un chien à trois pattes", 3),
        ("un chien", 4),
        ("un insecte à six pattes", 6),
        ("une araignée", 8),
    ] {
        let born = ai.call("creature_create", json!({"text": text, "minutes": 9}));
        assert_eq!(born["legs"], legs, "{born}");
        let id = born["id"].as_u64().unwrap();
        let lesson = loop {
            let lesson = ai.state(id)["lesson"].clone();
            if ["finie", "échec"]
                .iter()
                .any(|step| lesson["step"] == *step)
            {
                break lesson;
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        };
        let report = &lesson["report"];
        println!("{text} : {} s, {report}", lesson["elapsed_s"]);
        for test in ["crossed", "recovered"] {
            assert!(
                report[test].as_u64().unwrap() >= 9,
                "{text}, {test} : {lesson}"
            );
        }
        assert!(lesson["elapsed_s"].as_f64().unwrap() < 600.0, "{lesson}");
    }
}
