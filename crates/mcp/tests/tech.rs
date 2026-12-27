//! Fiches des technologies (`tech_guide`) : elles ne citent que ce qui existe, leurs recettes
//! marchent, leurs coûts viennent de la documentation, et `find_tools` y mène.

#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{
    McpLog, McpRequest, RunState, TECH_GUIDES, ToolContent, ToolContext, ToolDef, handle_request,
    tool_defs,
};
use serde_json::{Value, json};

struct Rig {
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
    assets: PathBuf,
}

impl Rig {
    fn new(name: &str) -> Self {
        let assets = std::env::temp_dir().join(format!("se_tech_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&assets);
        std::fs::create_dir_all(&assets).unwrap();
        Self {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            run: RunState { paused: true },
            log: McpLog::default(),
            assets,
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Vec<ToolContent>, String> {
        let (request, mut rx) = McpRequest::new("test", tool, args);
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

    /// Dernier JSON d'une réponse.
    fn json(&mut self, tool: &str, args: Value) -> Value {
        let content = self.call(tool, args).unwrap();
        found_json(&content).unwrap()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.assets);
    }
}

fn found_json(content: &[ToolContent]) -> Option<Value> {
    content.iter().rev().find_map(|c| match c {
        ToolContent::Json(v) => Some(v.clone()),
        ToolContent::Text(t) => serde_json::from_str(t).ok(),
        ToolContent::Png(_) => None,
    })
}

fn tools() -> HashMap<&'static str, ToolDef> {
    tool_defs().into_iter().map(|d| (d.name, d)).collect()
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Mots d'un texte qui ont la forme d'un nom d'outil.
fn tool_like(text: &str) -> Vec<&str> {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|w| w.contains('_') && !w.starts_with('_') && !w.ends_with('_'))
        .collect()
}

#[test]
fn guides_only_name_what_exists() {
    let tools = tools();
    // Champs, réglages et fonctions Luau écrits comme un nom d'outil.
    let mut fields: Vec<String> = [
        "park_ratio",
        "depth_blur",
        "motion_blur",
        "path_tracing",
        "tout_terrain",
        "on_see",
        "on_hear",
    ]
    .map(str::to_owned)
    .to_vec();
    for def in tools.values() {
        if let Some(properties) = def.schema["properties"].as_object() {
            fields.extend(properties.keys().cloned());
        }
    }
    // Champs décrits seulement en toutes lettres dans l'aide d'un outil.
    let described = |word: &str| tools.values().any(|d| d.description.contains(word));
    let mut topics = Vec::new();
    for guide in TECH_GUIDES {
        assert!(
            !topics.contains(&guide.topic),
            "« {} » en double",
            guide.topic
        );
        topics.push(guide.topic);
        for name in guide
            .also
            .iter()
            .chain(guide.recipe.iter().map(|s| &s.tool))
        {
            assert!(
                tools.contains_key(name),
                "« {} » : outil {name}",
                guide.topic
            );
        }
        let texts = [
            guide.use_first,
            guide.lighter,
            guide.check,
            guide.not_measured,
        ]
        .into_iter()
        .chain(guide.realistic.iter().copied())
        .chain(guide.avoid.iter().copied())
        .chain(guide.recipe.iter().map(|s| s.why));
        for word in texts.flat_map(tool_like) {
            assert!(
                tools.contains_key(word) || fields.iter().any(|f| f == word) || described(word),
                "« {} » cite « {word} », qui n'existe pas",
                guide.topic
            );
        }
        for word in guide.words {
            assert!(
                word.is_ascii() && word.to_lowercase() == *word,
                "« {} » : le mot « {word} » doit être sans accents ni majuscules",
                guide.topic
            );
        }
        let page = repo().join(format!("docs/wiki/{}.md", guide.page));
        assert!(
            page.is_file(),
            "« {} » : page {}",
            guide.topic,
            page.display()
        );
    }
}

#[test]
fn every_cost_comes_from_the_documentation() {
    for guide in TECH_GUIDES {
        assert!(
            !guide.cost.is_empty() || !guide.not_measured.is_empty(),
            "« {} » : dire au moins ce qui n'est pas mesuré",
            guide.topic
        );
        for cost in guide.cost {
            assert!(!cost.machine.is_empty(), "« {} » : machine", guide.topic);
            let text = std::fs::read_to_string(repo().join(cost.source)).unwrap();
            assert!(
                text.contains(cost.proof),
                "« {} » : « {} » n'est plus dans {} ; mettre la fiche à jour avec la nouvelle mesure",
                guide.topic,
                cost.proof,
                cost.source
            );
        }
    }
}

/// Arguments des recettes : du JSON valide, des noms que l'outil connaît, rien d'oublié.
/// Les recettes elles-mêmes sont jouées dans l'éditeur (`crates/editor/tests/fiches.rs`).
#[test]
fn recipes_use_known_arguments() {
    let tools = tools();
    for guide in TECH_GUIDES {
        assert!(!guide.recipe.is_empty(), "« {} » sans recette", guide.topic);
        for step in guide.recipe {
            let place = format!("« {} », {}", guide.topic, step.tool);
            let args: Value =
                serde_json::from_str(step.args).unwrap_or_else(|e| panic!("{place} : {e}"));
            let schema = &tools[step.tool].schema;
            for name in args.as_object().unwrap().keys() {
                assert!(
                    schema["properties"].get(name).is_some(),
                    "{place} : argument « {name} » inconnu"
                );
            }
            for required in schema["required"].as_array().into_iter().flatten() {
                let name = required.as_str().unwrap();
                assert!(args.get(name).is_some(), "{place} : « {name} » manque");
            }
        }
    }
}

/// Une IA qui cherche un sujet tombe sur sa fiche sans la connaître.
#[test]
fn a_search_leads_to_the_guide() {
    let mut rig = Rig::new("recherche");
    for (query, topic) in [
        ("faire un ciel réaliste", "ciel"),
        ("realistic sky with clouds", "ciel"),
        ("il pleut sur la route", "pluie"),
        ("une rivière en crue", "eau"),
        ("ajouter des lampes et des ombres", "lumiere"),
        ("ajouter une voiture", "voiture"),
        ("un avion de chasse", "engins"),
        ("une foule de passants", "foule"),
        ("remplis le stade puis déclenche l'alarme", "evacuation"),
        ("ajouter un ennemi", "pnj"),
        ("un personnage qui marche", "personnage"),
        ("une forêt avec de l'herbe", "nature"),
        ("générer une ville", "ville"),
        ("une explosion", "feu"),
        ("un mur qui peut se casser", "destruction"),
        ("texture de briques", "matiere"),
        ("un drapeau dans le vent", "tissu"),
        ("un moulin à eau qui fait tourner une scie", "machines"),
        ("ajouter une musique", "son"),
        ("une cinématique", "camera"),
        ("une porte qui s'ouvre", "objet"),
        ("scanner un vrai objet en photos", "scan"),
        ("un jeu de plateforme en 2D", "2d"),
        ("mon jeu rame", "performance"),
    ] {
        let found = rig.json("find_tools", json!({ "query": query }));
        let first = &found["guides"][0];
        assert_eq!(first["topic"], topic, "« {query} » : {found}");
        assert!(first["read"].as_str().unwrap().contains("tech_guide"));
        assert!(found["guides"].as_array().unwrap().len() <= 2);
        // Le même texte ouvre la fiche directement.
        assert_eq!(
            rig.json("tech_guide", json!({ "topic": query }))["topic"],
            topic
        );
    }
    // Un sujet sans fiche garde la réponse d'avant.
    let found = rig.json("find_tools", json!({ "query": "calque" }));
    assert!(found.get("guides").is_none(), "{found}");
}

#[test]
fn a_guide_is_complete_and_short_enough() {
    let mut rig = Rig::new("lecture");
    let list = rig.json("tech_guide", json!({}));
    assert_eq!(list["guides"].as_array().unwrap().len(), TECH_GUIDES.len());
    for guide in TECH_GUIDES {
        let full = rig.json("tech_guide", json!({ "topic": guide.topic }));
        assert_eq!(full["topic"], guide.topic);
        assert_eq!(full["recipe"].as_array().unwrap().len(), guide.recipe.len());
        assert_eq!(full["also"].as_array().unwrap().len(), guide.also.len());
        assert!(full["recipe"][0]["args"].is_object(), "{full}");
        let size = full.to_string().chars().count();
        assert!(size < 8000, "« {} » : {size} caractères", guide.topic);
    }
    let err = rig
        .call("tech_guide", json!({ "topic": "comptabilité" }))
        .unwrap_err();
    assert!(
        err.contains("ciel, ") && err.contains("find_tools"),
        "{err}"
    );
}
