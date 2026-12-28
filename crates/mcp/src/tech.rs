//! Fiches des technologies du moteur : pour un grand sujet (ciel, eau, voiture, foule,
//! lumière…), quoi utiliser au lieu de le recoder, avec quels réglages et à quel prix.
//!
//! - [`TechGuide`] : une fiche ; [`TECH_GUIDES`] les réunit toutes (`tech/guides.rs`).
//! - `tech_guide` rend une fiche complète ; `find_tools` signale d'elle-même la fiche du sujet
//!   cherché ([`advice`]), pour qu'une IA tombe dessus sans la connaître.
//!
//! Une fiche ne cite que des outils qui existent, sa recette marche telle quelle dans une scène
//! vide et chaque coût se retrouve dans la documentation : `crates/mcp/tests/tech.rs` le vérifie.

mod guides;

use se_ecs::prelude::World;
use serde_json::{Map, Value, json};

use crate::catalog::{all_tools, same_word, singular, summary, tokens};
use crate::dispatch::{Out, json_text};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

pub use guides::TECH_GUIDES;

/// Un appel de la recette d'une fiche.
#[derive(Debug, Clone, Copy)]
pub struct TechStep {
    /// Outil MCP.
    pub tool: &'static str,
    /// Arguments, en JSON. `"<id de l'étape N>"` : l'identifiant rendu par l'étape N.
    pub args: &'static str,
    /// Ce que l'appel apporte.
    pub why: &'static str,
}

/// Un coût mesuré. Un coût jamais mesuré va dans [`TechGuide::not_measured`].
#[derive(Debug, Clone, Copy)]
pub struct TechCost {
    /// Ce qui a été mesuré.
    pub what: &'static str,
    /// Le résultat.
    pub result: &'static str,
    /// La machine, et la définition de l'image s'il s'agit de rendu.
    pub machine: &'static str,
    /// Le document du dépôt qui donne la mesure.
    pub source: &'static str,
    /// Le passage de ce document qui porte le chiffre.
    pub proof: &'static str,
}

/// Fiche d'un grand sujet.
#[derive(Debug, Clone, Copy)]
pub struct TechGuide {
    /// Nom court, à donner à `tech_guide`.
    pub topic: &'static str,
    /// Ce que la fiche couvre.
    pub title: &'static str,
    /// Mots d'une demande qui mènent à cette fiche, au singulier et sans accents.
    pub words: &'static [&'static str],
    /// La technologie à utiliser, en une ou deux phrases.
    pub use_first: &'static str,
    /// Appels qui donnent un bon résultat, dans l'ordre.
    pub recipe: &'static [TechStep],
    /// Réglages réalistes.
    pub realistic: &'static [&'static str],
    /// Coûts mesurés.
    pub cost: &'static [TechCost],
    /// Ce dont le coût reste inconnu (vide : rien).
    pub not_measured: &'static str,
    /// Comment alléger.
    pub lighter: &'static str,
    /// Ce qu'il ne faut pas recoder, et les limites à connaître.
    pub avoid: &'static [&'static str],
    /// Comment vérifier le résultat.
    pub check: &'static str,
    /// Autres outils du sujet.
    pub also: &'static [&'static str],
    /// Page du wiki, sans extension.
    pub page: &'static str,
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "tech_guide",
        description: "La technologie du moteur à utiliser pour un grand sujet, à lire avant de coder un effet ou un système soi-même. `topic` : ciel, pluie, eau, lumiere, voiture, foule, personnage, nature, feu… ou quelques mots (« une rivière en crue »). Renvoie quoi utiliser, une recette d'appels prête à jouer, les réglages réalistes, le coût mesuré avec sa machine, comment alléger, ce qu'il ne faut pas recoder et comment vérifier. Sans argument : la liste des fiches.",
        schema: object(json!({ "topic": { "type": "string" } }), &[]),
        permission: Permission::Read,
        hints: ToolHints::READ,
    }]
}

/// Fiches qui répondent à une demande, la plus proche d'abord.
#[must_use]
pub fn guides_for(query: &str) -> Vec<&'static TechGuide> {
    let asked = tokens(query);
    let mut found: Vec<(usize, &TechGuide)> = TECH_GUIDES
        .iter()
        .map(|guide| {
            let hits = asked
                .iter()
                .filter(|word| {
                    let word = singular(word);
                    guide.topic == word || guide.words.iter().any(|w| singular(w) == word)
                })
                .count();
            (hits, guide)
        })
        .filter(|(hits, _)| *hits > 0)
        .collect();
    found.sort_by_key(|(hits, _)| std::cmp::Reverse(*hits));
    found.into_iter().map(|(_, guide)| guide).collect()
}

/// Ce que `find_tools` dit des fiches d'une demande : deux au plus, en bref.
pub(crate) fn advice(query: &str) -> Vec<Value> {
    guides_for(query)
        .into_iter()
        .take(2)
        .map(|g| {
            json!({
                "topic": g.topic,
                "use_first": g.use_first,
                "read": format!("tech_guide {{\"topic\": \"{}\"}} : recette, réglages réalistes et coût mesuré, avant de coder soi-même", g.topic),
            })
        })
        .collect()
}

fn list() -> Vec<Value> {
    TECH_GUIDES
        .iter()
        .map(|g| json!({ "topic": g.topic, "title": g.title }))
        .collect()
}

fn full(guide: &TechGuide, world: &World) -> Value {
    let tools = all_tools(world);
    let recipe: Vec<Value> = guide
        .recipe
        .iter()
        .map(|s| {
            let args: Value = serde_json::from_str(s.args).unwrap_or_else(|_| json!(s.args));
            json!({ "tool": s.tool, "args": args, "why": s.why })
        })
        .collect();
    let cost: Vec<Value> = guide
        .cost
        .iter()
        .map(|c| {
            json!({ "what": c.what, "result": c.result, "machine": c.machine, "source": c.source })
        })
        .collect();
    let also: Vec<Value> = guide
        .also
        .iter()
        .filter_map(|name| tools.iter().find(|t| t.name == *name))
        .map(|t| json!({ "tool": t.name, "summary": summary(t.description) }))
        .collect();
    let mut out = json!({
        "topic": guide.topic,
        "title": guide.title,
        "use_first": guide.use_first,
        "recipe": recipe,
        "realistic": guide.realistic,
        "cost": cost,
        "lighter": guide.lighter,
        "avoid": guide.avoid,
        "check": guide.check,
        "also": also,
        "page": format!("https://github.com/ThomasGJack/SimpleEngine/wiki/{}", guide.page),
    });
    if !guide.not_measured.is_empty() {
        out["cost_not_measured"] = json!(guide.not_measured);
    }
    out
}

pub(crate) fn tech_guide(world: &World, args: &Map<String, Value>) -> Out {
    let topic = args
        .get("topic")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or_default();
    if topic.is_empty() {
        return Ok((
            vec![json_text(&json!({ "guides": list() }))],
            format!("{} fiches", TECH_GUIDES.len()),
        ));
    }
    let found = guides_for(topic);
    // Un nom de fiche presque juste (« lumieres », « voit ») suffit aussi.
    let guide = found.first().copied().or_else(|| {
        let word = tokens(topic).into_iter().next()?;
        TECH_GUIDES
            .iter()
            .find(|g| same_word(g.topic, singular(&word)))
    });
    let Some(guide) = guide else {
        let topics: Vec<&str> = TECH_GUIDES.iter().map(|g| g.topic).collect();
        return Err(format!(
            "aucune fiche pour « {topic} » ; fiches existantes : {}. Pour un autre sujet, décrire ce que l'on veut faire à find_tools",
            topics.join(", ")
        ));
    };
    let mut out = full(guide, world);
    let others: Vec<&str> = found.iter().skip(1).map(|g| g.topic).collect();
    if !others.is_empty() {
        out["see_too"] = json!(others);
    }
    Ok((vec![json_text(&out)], format!("fiche « {} »", guide.topic)))
}
