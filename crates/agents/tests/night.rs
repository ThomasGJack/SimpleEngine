//! Validation phase 45 : trois agents travaillent en parallèle « une nuit » sans rien
//! casser. Chacun a sa branche ; un quatrième agent fautif est écarté ; `main` est vert au
//! matin ; la session se rejoue à l'identique ; le budget arrête un agent trop gourmand.

#![allow(clippy::unwrap_used)]

use std::collections::HashSet;
use std::path::PathBuf;

use se_agents::{
    Agent, AgentConfig, AgentRole, Budget, EngineExecutor, MAIN_BRANCH, ModelPrice, NightOutcome,
    NightPlan, PriceTable, SceneBranches, ScriptedProvider, Session, StopReason, ToolCall, replay,
    run_night,
};
use se_core::{SCENE_VERSION, SceneFile};
use serde_json::{Value, json};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn create(name: &str, x: f64, y: f64) -> ToolCall {
    ToolCall::new(
        "create_entity",
        json!({"components": {"Name": name, "Transform": {"translation": [x, y]},
                              "Sprite": {"image": "test/smiley_16.png"}}}),
    )
}

/// Vérification du matin : la scène se charge dans un moteur neuf, chaque entité a un nom
/// unique, rien n'est tombé sous le sol (y ≥ 0).
fn check(scene: &SceneFile) -> Result<(), String> {
    EngineExecutor::with_scene(assets(), scene)?;
    let mut names = HashSet::new();
    for e in &scene.entities {
        let name = e
            .components
            .get("Name")
            .and_then(Value::as_str)
            .ok_or("entité sans Name")?;
        if !names.insert(name.to_owned()) {
            return Err(format!("nom « {name} » en double"));
        }
        let y = e.components["Transform"]["translation"][1]
            .as_f64()
            .unwrap_or(0.0);
        if y < 0.0 {
            return Err(format!("« {name} » sous le sol (y = {y})"));
        }
    }
    Ok(())
}

fn initial() -> SceneFile {
    serde_json::from_value(json!({
        "version": SCENE_VERSION,
        "entities": [
            {"components": {"Name": "sol", "Transform": {"translation": [0, 0]}}},
            {"components": {"Name": "maison", "Transform": {"translation": [4, 0]}}}
        ]
    }))
    .unwrap()
}

const PLAN: &str = r#"
version = 1

[budget]
max_tokens = 100000

[[agents]]
name = "batisseur"
role = "level_design"
task = "Ajoute trois arbres autour de la maison."

[[agents]]
name = "decorateur"
role = "art"
task = "Teinte la maison en rouge."

[[agents]]
name = "testeur"
role = "qa"
task = "Avance 20 ticks et vérifie qu'il n'y a pas d'erreur."

[[agents]]
name = "maladroit"
role = "level_design"
task = "Ajoute un puits."
"#;

#[test]
fn three_agents_work_overnight_and_main_stays_green() {
    let dir = std::env::temp_dir().join(format!("se_agents_night_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let branches = SceneBranches::open(dir.join("branches"), &initial()).unwrap();
    let plan = NightPlan::from_toml_str(PLAN).unwrap();
    let tasks = plan.tasks(|a| {
        let turns = match a.name.as_str() {
            "batisseur" => vec![
                vec![create("arbre1", -2.0, 0.0), create("arbre2", 2.0, 0.0)],
                vec![create("arbre3", 6.0, 0.0)],
            ],
            "decorateur" => vec![vec![
                ToolCall::new("query_entities", json!({"name_contains": "maison"})),
                ToolCall::new(
                    "set_component",
                    json!({"id": 2, "name": "Sprite",
                           "value": {"image": "test/smiley_16.png", "color": [1, 0, 0, 1]}}),
                ),
            ]],
            // Le testeur essaie aussi de modifier la scène : refusé par son rôle.
            "testeur" => vec![vec![
                ToolCall::new("pause", json!({})),
                ToolCall::new("step", json!({"n": 20})),
                ToolCall::new("get_logs", json!({})),
                create("triche", 0.0, 0.0),
            ]],
            // Le maladroit place son puits sous le sol : sa branche sera écartée.
            _ => vec![vec![create("puits", 1.0, -3.0)]],
        };
        Box::new(ScriptedProvider::from_calls(turns))
    });
    assert_eq!(tasks.len(), 4);

    let report = run_night(
        &branches,
        tasks,
        |scene| EngineExecutor::with_scene(assets(), scene),
        check,
    );
    let md = report.to_markdown();
    println!("{md}");

    assert!(report.main_is_green(), "{md}");
    assert_eq!(report.merged(), 2, "{md}"); // bâtisseur + décorateur
    let by = |b: &str| {
        report
            .agents
            .iter()
            .find(|a| a.branch == b)
            .unwrap()
            .clone()
    };
    assert!(matches!(
        by("nuit-batisseur").outcome,
        NightOutcome::Merged(_)
    ));
    assert!(matches!(
        by("nuit-decorateur").outcome,
        NightOutcome::Merged(_)
    ));
    assert_eq!(by("nuit-testeur").outcome, NightOutcome::NoChange);
    let tester = by("nuit-testeur").report.unwrap();
    assert_eq!(tester.tool_errors, 1, "create_entity refusé au rôle QA");
    match by("nuit-maladroit").outcome {
        NightOutcome::CheckFailed(e) => assert!(e.contains("sous le sol"), "{e}"),
        other => panic!("{other:?}"),
    }

    // Au matin, main contient le travail des deux agents, et rien du maladroit.
    let main = branches.load(MAIN_BRANCH).unwrap();
    let names: Vec<&str> = main
        .entities
        .iter()
        .filter_map(|e| e.components.get("Name").and_then(Value::as_str))
        .collect();
    assert_eq!(names, ["sol", "maison", "arbre1", "arbre2", "arbre3"]);
    assert_eq!(
        main.entities[1].components["Sprite"]["color"],
        json!([1.0, 0.0, 0.0, 1.0])
    );
    assert!(branches.list().contains(&"nuit-maladroit".to_owned()));
    assert!(md.contains("# Rapport du matin") && md.contains("vert"));

    // La session est enregistrée, relue, et le travail du bâtisseur se rejoue à l'identique
    // sur un moteur neuf, sans rappeler le modèle.
    let path = dir.join("sessions/nuit.json");
    report.session.save(&path).unwrap();
    let loaded = Session::load(&path).unwrap();
    assert_eq!(loaded, report.session);
    let mut fresh = EngineExecutor::with_scene(assets(), &initial()).unwrap();
    let replayed = replay(&loaded.for_agent("batisseur"), &mut fresh);
    assert_eq!(replayed.calls, 3);
    assert!(replayed.is_identical(), "{replayed:?}");
    assert!(loaded.usage().total() > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn budget_stops_a_costly_agent_and_cost_is_counted() {
    let mut prices = PriceTable::default();
    prices.models.insert(
        "fake".into(),
        ModelPrice {
            input_per_million: 1_000.0,
            output_per_million: 1_000.0,
        },
    );
    let mut config = AgentConfig::new("gourmand", AgentRole::LevelDesign);
    config.budget = Budget {
        max_tokens: None,
        max_cost: Some(0.05),
    };
    let calls: Vec<Vec<ToolCall>> = (0..50)
        .map(|i| vec![create(&format!("caisse{i}"), f64::from(i), 0.0)])
        .collect();
    let mut agent =
        Agent::new(config, Box::new(ScriptedProvider::from_calls(calls))).with_prices(prices);
    let mut exec = EngineExecutor::new(assets()).unwrap();
    let mut session = Session::new("budget");
    let report = agent.run("Remplis l'entrepôt.", &mut exec, &mut session);
    assert!(
        matches!(report.stop, StopReason::Budget(_)),
        "{:?}",
        report.stop
    );
    assert!(report.steps < 50);
    assert!(report.cost > 0.05);
    assert!((session.cost() - report.cost).abs() < 1e-9);
    // Les appels passent par le journal IA sous le nom de l'agent.
    assert!(exec.log.entries().all(|e| e.client == "agent:gourmand"));
    let _ = SceneFile {
        version: SCENE_VERSION,
        entities: Vec::new(),
    };
}
