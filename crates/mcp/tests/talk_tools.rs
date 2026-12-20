//! Phase 68 pilotée par l'IA : par MCP seulement, l'IA donne une fiche à un PNJ, ajoute du
//! lore, écrit un jeu de données (avec ses propres exemples), affine le modèle en
//! itérations notées, l'enregistre (confirmation, annulable), l'évalue et lui parle.

#![allow(clippy::unwrap_used)]

use se_brain::Precision;
use se_brain::talk::file::{TalkSpec, save_talk};
use se_brain::talk::infer::Talker;
use se_brain::talk::model::{TalkConfig, TalkModel};
use se_brain::talk::tokenizer::Tokenizer;
use se_brain::talk::world::{Persona, TalkWorld};
use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, RunState, ToolContent, ToolContext, handle_request};
use serde_json::{Value, json};

struct Harness {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: std::path::PathBuf,
}

impl Harness {
    fn new(name: &str) -> Self {
        let assets =
            std::env::temp_dir().join(format!("se_talk_mcp_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
            assets: assets.canonicalize().unwrap(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("claude-code", tool, args);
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
        rx.try_recv().unwrap()
    }

    fn ok(&mut self, tool: &str, args: Value) -> Vec<ToolContent> {
        self.call(tool, args.clone())
            .unwrap_or_else(|e| panic!("{tool} {args} : {e}"))
    }

    fn json(&mut self, tool: &str, args: Value) -> Value {
        json_of(&self.ok(tool, args))
    }
}

fn json_of(content: &[ToolContent]) -> Value {
    content
        .iter()
        .find_map(|c| match c {
            ToolContent::Text(t) => serde_json::from_str(t).ok(),
            ToolContent::Json(v) => Some(v.clone()),
            ToolContent::Png(_) => None,
        })
        .unwrap()
}

/// Petit modèle de base (au hasard) : assez pour vérifier la chaîne d'outils.
fn tiny_base(root: &std::path::Path) {
    let tok = Tokenizer::train(
        [
            "Bonjour voyageur, je suis forgeron.",
            "Une épée coûte douze pièces.",
        ]
        .into_iter(),
        320,
    );
    let cfg = TalkConfig {
        vocab: tok.vocab_size(),
        dim: 16,
        layers: 1,
        heads: 2,
        hidden: 32,
        context: 256,
    };
    let talker = Talker {
        tokenizer: tok,
        model: TalkModel::new(cfg, 1).unwrap(),
    };
    let mut spec = TalkSpec {
        version: 1,
        name: "base".into(),
        base: String::new(),
        precision: Precision::I8,
        weights: String::new(),
        weights_sha256: String::new(),
        config: cfg,
        persona: Persona::default(),
        world: TalkWorld::default(),
        history: vec![],
    };
    save_talk(root, "talk/base.setalk", &mut spec, &talker).unwrap();
}

#[test]
fn ai_finetunes_and_talks_with_a_blacksmith() {
    let mut h = Harness::new("forge");
    tiny_base(&h.assets);
    let npc = h.json("create_entity", json!({ "components": {} }));
    let id = npc["id"].as_u64().unwrap();
    let persona = json!({
        "name": "Brunhild", "role": "forgeronne", "home": "Valbrume", "traits": ["bourru"],
        "shop": [{ "item": "épée", "price": 12 }], "quests": ["lame_perdue"]
    });
    // Modèle absent : talk_train demande un modèle de base.
    let e = h
        .call(
            "talk_train",
            json!({ "model": "talk/forge.setalk", "persona": persona }),
        )
        .unwrap_err();
    assert!(e.contains("base"), "{e}");
    let started = h.json(
        "talk_train",
        json!({
            "model": "talk/forge.setalk", "base": "talk/base.setalk", "persona": persona,
            "iterations": 2, "examples": 20, "steps": 2
        }),
    );
    assert_eq!(started["from"], "talk/base.setalk");
    let mut status = Value::Null;
    for _ in 0..600 {
        status = h.json("talk_status", json!({ "model": "talk/forge.setalk" }));
        if status["jobs"][0]["state"] == "done" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let job = &status["jobs"][0];
    assert_eq!(job["state"], "done", "{status}");
    assert_eq!(
        job["versions"].as_array().unwrap().len(),
        3,
        "v0 + 2 itérations : {status}"
    );
    // Enregistrer écrase : confirmation obligatoire.
    let e = h
        .call("talk_save", json!({ "model": "talk/forge.setalk" }))
        .unwrap_err();
    assert!(e.contains("confirm"), "{e}");
    let saved = h.json(
        "talk_save",
        json!({ "model": "talk/forge.setalk", "confirm": true }),
    );
    assert_eq!(saved["history"].as_array().unwrap().len(), 2);
    assert!(h.assets.join("talk/forge.setalk.bin").exists());
    // Lore et quête, puis jeu de données avec un exemple écrit par l'IA.
    h.ok("talk_add_lore", json!({
        "model": "talk/forge.setalk",
        "facts": [{ "id": "mine", "text": "La mine de Ferroc est fermée depuis l'hiver." }],
        "quests": [{ "id": "lame_perdue", "title": "La lame perdue", "summary": "Retrouver l'épée volée, contre 30 pièces." }]
    }));
    let data = h.json("talk_generate_dataset", json!({
        "model": "talk/forge.setalk", "out": "talk/forge_data.json", "count": 30,
        "examples": [{ "topic": "achat", "question": "Tu fais des prix ?", "answer": "Jamais.", "intent": { "action": "refuser" } }]
    }));
    assert_eq!(data["examples"], 31);
    assert_eq!(data["from_ai"], 1);
    let ev = h.json(
        "talk_eval",
        json!({ "model": "talk/forge.setalk", "count": 4 }),
    );
    assert!(ev["score"].as_f64().unwrap() >= 0.0);
    // Conversation : le PNJ répond (modèle minuscule : texte quelconque), la mémoire est dans l'ECS.
    h.ok(
        "talk_set_persona",
        json!({ "ids": [id], "model": "talk/forge.setalk", "persona": persona }),
    );
    let a = h.json(
        "talk_test",
        json!({ "npc": id, "player": 1, "text": "Bonjour !" }),
    );
    assert_eq!(a["source"], "modele", "{a}");
    assert!(a["accepted"].is_object() || a["reason"].is_string(), "{a}");
    let mem = h.json("get_component", json!({ "id": id, "name": "TalkMemory" }));
    assert!(mem.to_string().contains("Bonjour"), "{mem}");
    // PNJ sans fiche : erreur lisible.
    let other = h.json("create_entity", json!({ "components": {} }))["id"]
        .as_u64()
        .unwrap();
    let e = h
        .call("talk_test", json!({ "npc": other, "text": "Salut" }))
        .unwrap_err();
    assert!(e.contains("talk_set_persona"), "{e}");
}
