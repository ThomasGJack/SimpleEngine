//! Validation phase 49 : une chaîne de quêtes à embranchements écrite par l'IA (outils MCP
//! data_define_*) se joue de bout en bout, toujours par MCP : dialogues, choix exclusif,
//! objectifs (récolte, combat, fabrication, dialogue), récompenses, compétences et métier.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_command::CommandHistory;
use se_core::Engine;
use se_gameplay::{GameplayConfig, install};
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request, tool_defs};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, mut rx) = McpRequest::new("ia", tool, args);
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &self.assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.try_recv().unwrap().map(|content| {
            let text: String = content
                .into_iter()
                .filter_map(|c| match c {
                    ToolContent::Text(t) => Some(t),
                    _ => None,
                })
                .collect();
            serde_json::from_str(&text).unwrap_or(Value::String(text))
        })
    }

    fn ok(&mut self, tool: &str, args: Value) -> Value {
        match self.call(tool, args.clone()) {
            Ok(v) => v.get("result").cloned().unwrap_or(v),
            Err(e) => panic!("{tool} {args} : {e}"),
        }
    }
}

fn rig() -> (Rig, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_quests_mcp_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("village/data")).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    install(&mut engine, GameplayConfig::new(&dir)).unwrap();
    (
        Rig {
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets: dir.clone(),
        },
        dir,
    )
}

#[test]
fn chaine_de_quetes_a_embranchements_ecrite_par_l_ia() {
    let (mut rig, dir) = rig();
    let f = json!("village/data/histoire.json");
    // 1. L'IA écrit le contenu : objets, compétences, recette, métier, quêtes, dialogue.
    for (id, value) in [("bois", 2), ("croc", 5), ("crochet", 8), ("medaille", 50)] {
        rig.ok(
            "data_define_item",
            json!({ "file": f, "item": { "id": id, "value": value } }),
        );
    }
    rig.ok(
        "data_define_skill",
        json!({ "file": f, "skill": { "id": "chasse", "xp_base": 100 } }),
    );
    rig.ok(
        "data_define_skill",
        json!({ "file": f, "skill": { "id": "artisanat", "xp_base": 50 } }),
    );
    rig.ok("data_define_recipe", json!({ "file": f, "recipe": { "id": "crochet", "inputs": [{ "item": "bois", "count": 1 }],
        "outputs": [{ "item": "crochet", "count": 1 }], "skill": { "skill": "artisanat", "level": 0 }, "xp": 60 } }));
    rig.ok("data_define_job", json!({ "file": f, "job": { "id": "garde", "skill": "chasse", "min_level": 2, "salary": 15, "pay_every": 10, "xp_per_pay": 10 } }));
    let quests = [
        json!({ "id": "arrivee", "name": "Bienvenue au village", "turn_in": true,
            "objectives": [{ "id": "bois", "kind": "collect", "target": "bois", "count": 3, "consume": true }],
            "rewards": { "coins": 10, "flags": ["arrive"] } }),
        json!({ "id": "garde", "name": "Aider la garde", "requires": ["arrivee"], "excludes": ["voleurs"],
            "objectives": [{ "id": "loups", "kind": "kill", "target": "loup", "count": 3 }],
            "rewards": { "coins": 30, "xp": [{ "skill": "chasse", "xp": 300 }] } }),
        json!({ "id": "voleurs", "name": "Rejoindre les voleurs", "requires": ["arrivee"], "excludes": ["garde"],
            "objectives": [{ "id": "crochet", "kind": "craft", "target": "crochet", "count": 1 }],
            "rewards": { "coins": 40 } }),
        json!({ "id": "heros", "name": "Héros du village", "requires": ["garde"],
            "objectives": [
                { "id": "crocs", "kind": "collect", "target": "croc", "count": 2 },
                { "id": "outil", "kind": "craft", "target": "crochet", "count": 1 },
                { "id": "rapport", "kind": "talk", "target": "ancien/felicitations" }],
            "rewards": { "items": [{ "item": "medaille", "count": 1 }] } }),
    ];
    for q in quests {
        rig.ok("data_define_quest", json!({ "file": f, "quest": q }));
    }
    rig.ok("data_define_dialogue", json!({ "file": f, "dialogue": {
        "id": "ancien", "start": "accueil",
        "nodes": [
            { "id": "accueil", "speaker": "Ancien", "text": "Bienvenue, voyageur.", "choices": [
                { "text": "Je veux aider.", "next": "aide", "conditions": [{ "quest_available": "arrivee" }], "actions": [{ "start_quest": "arrivee" }] },
                { "text": "Voici le bois.", "next": "choix", "conditions": [{ "quest_active": "arrivee" }, { "has_item": { "item": "bois", "count": 3 } }], "actions": [{ "turn_in": "arrivee" }] },
                { "text": "J'ai chassé les loups.", "next": "felicitations", "conditions": [{ "quest_active": "heros" }] },
                { "text": "Au revoir." }
            ] },
            { "id": "aide", "speaker": "Ancien", "text": "Rapporte-moi 3 bûches.", "choices": [{ "text": "D'accord." }] },
            { "id": "choix", "speaker": "Ancien", "text": "La garde et les voleurs cherchent de l'aide. Qui choisis-tu ?", "choices": [
                { "text": "La garde.", "actions": [{ "start_quest": "garde" }, { "set_flag": "loyal" }] },
                { "text": "Les voleurs.", "actions": [{ "start_quest": "voleurs" }] }
            ] },
            { "id": "felicitations", "speaker": "Ancien", "text": "Le village te doit beaucoup.", "choices": [{ "text": "Merci." }] }
        ] } }));
    let saved: Value = serde_json::from_str(
        &std::fs::read_to_string(dir.join("village/data/histoire.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["quests"].as_array().unwrap().len(), 4);

    // 2. Un joueur joue la chaîne, uniquement par MCP.
    let p = rig.ok(
        "create_entity",
        json!({ "components": { "Name": "joueur", "Inventory": { "capacity": 10 } } }),
    )["id"]
        .as_u64()
        .unwrap();
    rig.ok("pause", json!({}));
    let v = rig.ok(
        "dialogue_start",
        json!({ "entity": p, "dialogue": "ancien" }),
    );
    assert_eq!(v["choices"].as_array().unwrap().len(), 2, "{v}");
    let v = rig.ok("dialogue_choose", json!({ "entity": p, "choice": 0 }));
    assert_eq!(v["node"], json!("aide"));
    rig.ok("dialogue_choose", json!({ "entity": p, "choice": 0 }));
    // Pas encore le bois : le choix « Voici le bois » n'est pas proposé.
    let v = rig.ok(
        "dialogue_start",
        json!({ "entity": p, "dialogue": "ancien" }),
    );
    assert!(
        v["choices"]
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["choice"] != json!(1)),
        "{v}"
    );
    rig.ok("dialogue_end", json!({ "entity": p }));
    rig.ok(
        "inventory_give",
        json!({ "entity": p, "item": "bois", "count": 5 }),
    );
    rig.ok("step", json!({ "n": 10 }));
    let st = rig.ok("quest_status", json!({ "entity": p }));
    assert_eq!(
        st["active"][0]["objectives"][0]["progress"],
        json!(3),
        "{st}"
    );
    rig.ok(
        "dialogue_start",
        json!({ "entity": p, "dialogue": "ancien" }),
    );
    let v = rig.ok("dialogue_choose", json!({ "entity": p, "choice": 1 }));
    assert_eq!(v["node"], json!("choix"), "{v}");
    assert_eq!(
        rig.ok("inventory_count", json!({ "entity": p, "item": "bois" })),
        json!(2)
    );
    // Embranchement : la garde.
    rig.ok("dialogue_choose", json!({ "entity": p, "choice": 0 }));
    let err = rig
        .call("quest_accept", json!({ "entity": p, "quest": "voleurs" }))
        .unwrap_err();
    assert!(err.contains("embranchement « garde »"), "{err}");
    // Trop faible pour le métier de garde.
    let err = rig
        .call("job_join", json!({ "entity": p, "job": "garde" }))
        .unwrap_err();
    assert!(err.contains("niveau 2 en « chasse »"), "{err}");
    // Combat (évènements « killed » publiés par le système de combat ou un script).
    for _ in 0..3 {
        rig.ok(
            "events_emit",
            json!({ "kind": "killed", "data": { "killer": p, "kind": "loup" } }),
        );
    }
    rig.ok(
        "events_emit",
        json!({ "kind": "killed", "data": { "killer": p, "kind": "lapin" } }),
    );
    rig.ok("step", json!({ "n": 2 }));
    let st = rig.ok("quest_status", json!({ "entity": p }));
    assert_eq!(st["done"], json!(["arrivee", "garde"]), "{st}");
    assert!(
        st["available"]
            .as_array()
            .unwrap()
            .contains(&json!("heros")),
        "{st}"
    );
    let skills = rig.ok("skill_get", json!({ "entity": p }));
    assert_eq!(skills["chasse"]["level"], json!(2), "{skills}");
    // Niveau atteint : embauche, puis un salaire versé.
    rig.ok("job_join", json!({ "entity": p, "job": "garde" }));
    // Quête finale : récolte, fabrication (et XP d'artisanat), rapport à l'ancien.
    rig.ok("quest_accept", json!({ "entity": p, "quest": "heros" }));
    rig.ok(
        "inventory_give",
        json!({ "entity": p, "item": "croc", "count": 2 }),
    );
    rig.ok("craft_start", json!({ "entity": p, "recipe": "crochet" }));
    rig.ok("step", json!({ "n": 205 }));
    rig.ok(
        "dialogue_start",
        json!({ "entity": p, "dialogue": "ancien" }),
    );
    let v = rig.ok("dialogue_view", json!({ "entity": p }));
    let pick = v["choices"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["text"] == json!("J'ai chassé les loups."))
        .unwrap()["choice"]
        .clone();
    rig.ok("dialogue_choose", json!({ "entity": p, "choice": pick }));
    rig.ok("step", json!({ "n": 2 }));

    let st = rig.ok("quest_status", json!({ "entity": p }));
    assert_eq!(st["done"], json!(["arrivee", "garde", "heros"]), "{st}");
    assert!(st["flags"].as_array().unwrap().contains(&json!("loyal")));
    assert_eq!(
        rig.ok(
            "inventory_count",
            json!({ "entity": p, "item": "medaille" })
        ),
        json!(1)
    );
    // 10 + 30 de quêtes + au moins 15 de salaire (10 s de jeu écoulées).
    let coins = rig
        .ok("wallet_get", json!({ "entity": p }))
        .as_i64()
        .unwrap();
    assert!(coins >= 55, "pièces : {coins}");
    assert_eq!(
        rig.ok("skill_get", json!({ "entity": p }))["artisanat"]["xp"],
        json!(60)
    );
    let audit = rig.ok("economy_audit", json!({}));
    assert_eq!(audit["item_mismatches"], json!({}), "{audit}");
    assert_eq!(audit["coin_mismatch"], json!(0), "{audit}");
    if let Ok(path) = std::env::var("SE_QUEST_REPORT") {
        let events = rig.ok("events_since", json!({ "limit": 1000 }));
        std::fs::write(
            path,
            serde_json::to_string_pretty(&json!({ "status": st, "events": events })).unwrap(),
        )
        .unwrap();
    }
    let _ = std::fs::remove_dir_all(dir);
}
