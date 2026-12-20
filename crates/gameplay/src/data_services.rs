//! Services des définitions (objets, recettes, boutiques) et des évènements.

use serde_json::{Value, json};

use crate::data::{DATA_VERSION, DataFile, ItemDef, RecipeDef, safe_data_path};
use crate::dialogue::DialogueDef;
use crate::events::GameEvents;
use crate::progression::{JobDef, SkillDef};
use crate::quests::QuestDef;
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::Tx;
use crate::{GameData, GameResult, GameplayError, service};

fn data_mut<'a>(tx: &'a mut Tx<'_>) -> bevy_ecs::world::Mut<'a, GameData> {
    tx.world_mut()
        .get_resource_or_insert_with(GameData::default)
}

fn s_load(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let path = a.str("path")?.to_owned();
    let mut data = data_mut(tx);
    data.load_file(&path)?;
    Ok(
        json!({ "path": path, "items": data.items.len(), "recipes": data.recipes.len(), "shops": data.shops.len() }),
    )
}

fn s_items(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let tag = a.opt_str("tag")?;
    let data = crate::inventory::data(tx);
    let list: Vec<&ItemDef> = data
        .items
        .values()
        .filter(|i| tag.is_none_or(|t| i.tags.iter().any(|x| x == t)))
        .collect();
    Ok(serde_json::to_value(list).unwrap_or(Value::Null))
}

fn s_shops(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let data = crate::inventory::data(tx);
    Ok(serde_json::to_value(data.shops.values().collect::<Vec<_>>()).unwrap_or(Value::Null))
}

fn s_sources(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let data = crate::inventory::data(tx);
    Ok(json!({ "root": data.root.display().to_string(), "files": data.sources }))
}

/// Ajoute ou remplace une définition dans un fichier de données (créé s'il manque), et
/// la rend active tout de suite.
fn define(
    tx: &mut Tx<'_>,
    a: &Args<'_>,
    edit: impl FnOnce(&mut DataFile) -> String,
) -> GameResult<Value> {
    let rel = a.str("file")?.to_owned();
    let root = crate::inventory::data(tx).root;
    let path = safe_data_path(&root, &rel)?;
    let mut file = match std::fs::read_to_string(&path) {
        Ok(text) => serde_json::from_str::<DataFile>(&text).map_err(|e| GameplayError::Data {
            path: rel.clone(),
            message: format!("JSON invalide : {e}"),
        })?,
        Err(_) => DataFile {
            version: DATA_VERSION,
            ..DataFile::default()
        },
    };
    let what = edit(&mut file);
    let mut check = GameData::new(root);
    check.merge(file.clone(), &rel)?;
    let text = serde_json::to_string_pretty(&file).unwrap_or_default();
    data_mut(tx).merge(file, &rel)?;
    tx.write_file(path, format!("{text}\n").into_bytes());
    Ok(json!({ "file": rel, "defined": what }))
}

fn s_define_item(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let item: ItemDef = a.parse("item", "objet {id, name, max_stack, value, weight, tags}")?;
    define(tx, a, move |f| {
        let id = item.id.clone();
        f.items.retain(|i| i.id != item.id);
        f.items.push(item);
        id
    })
}

fn s_define_recipe(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let recipe: RecipeDef =
        a.parse("recipe", "recette {id, inputs, outputs, duration, station}")?;
    let data = crate::inventory::data(tx);
    for s in recipe.inputs.iter().chain(&recipe.outputs) {
        data.item(&s.item)?;
    }
    define(tx, a, move |f| {
        let id = recipe.id.clone();
        f.recipes.retain(|r| r.id != recipe.id);
        f.recipes.push(recipe);
        id
    })
}

fn s_events(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let since = a.u64_or("since", 0)?;
    let kind = a.opt_str("kind")?;
    let limit = a.u64_or("limit", 100)?.min(1000) as usize;
    let Some(events) = tx.resource::<GameEvents>() else {
        return Ok(json!({ "last": 0, "events": [] }));
    };
    let list: Vec<_> = events
        .since(since)
        .filter(|e| kind.is_none_or(|k| e.kind == k))
        .take(limit)
        .collect();
    Ok(json!({ "last": events.last_seq(), "events": list }))
}

macro_rules! define_fn {
    ($name:ident, $ty:ty, $arg:literal, $field:ident, $expected:literal) => {
        fn $name(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
            let def: $ty = a.parse($arg, $expected)?;
            define(tx, a, move |f| {
                let id = def.id.clone();
                f.$field.retain(|x| x.id != def.id);
                f.$field.push(def);
                id
            })
        }
    };
}

define_fn!(
    s_define_quest,
    QuestDef,
    "quest",
    quests,
    "quête {id, name, requires, excludes, objectives, rewards, turn_in}"
);
define_fn!(
    s_define_dialogue,
    DialogueDef,
    "dialogue",
    dialogues,
    "dialogue {id, start, nodes}"
);
define_fn!(
    s_define_skill,
    SkillDef,
    "skill",
    skills,
    "compétence {id, name, max_level, xp_base}"
);
define_fn!(
    s_define_job,
    JobDef,
    "job",
    jobs,
    "métier {id, name, skill, min_level, salary, pay_every, xp_per_pay}"
);

fn s_emit(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind = a.str("kind")?.to_owned();
    let data = a
        .value("data")
        .cloned()
        .unwrap_or(Value::Object(serde_json::Map::new()));
    tx.emit(&kind, data);
    Ok(json!({ "emitted": kind }))
}

/// Services des données.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "data",
            "load",
            Data,
            "Charge (ou recharge) un fichier de définitions JSON relatif au dossier des ressources, ex. inventaire/data/objets.json. Sections : version, items, recipes, shops…",
            [req("path", "string", "fichier .json")],
            s_load
        ),
        service!(
            "data",
            "sources",
            Read,
            "Fichiers de définitions chargés.",
            [],
            s_sources
        ),
        service!(
            "data",
            "items",
            Read,
            "Objets définis (id, nom, pile max, valeur, poids, étiquettes) ; filtre `tag` facultatif.",
            [opt("tag", "string", "étiquette")],
            s_items
        ),
        service!(
            "data",
            "shops",
            Read,
            "Modèles de boutiques définis.",
            [],
            s_shops
        ),
        service!(
            "data",
            "define_item",
            Data,
            "Crée ou remplace un objet dans un fichier de définitions (créé s'il manque) ; actif tout de suite. Ex. item = {\"id\": \"pomme\", \"name\": \"Pomme\", \"max_stack\": 20, \"value\": 3, \"tags\": [\"nourriture\"]}.",
            [
                req("file", "string", "fichier .json relatif aux ressources"),
                req("item", "object", "définition de l'objet")
            ],
            s_define_item
        ),
        service!(
            "data",
            "define_recipe",
            Data,
            "Crée ou remplace une recette. Ex. recipe = {\"id\": \"planches\", \"inputs\": [{\"item\": \"bois\", \"count\": 1}], \"outputs\": [{\"item\": \"planche\", \"count\": 4}], \"duration\": 2, \"station\": \"etabli\"}.",
            [
                req("file", "string", "fichier .json relatif aux ressources"),
                req("recipe", "object", "définition de la recette")
            ],
            s_define_recipe
        ),
        service!(
            "data",
            "define_quest",
            Data,
            "Crée ou remplace une quête. Objectifs : kind = collect (objet), craft (recette), kill (genre d'ennemi, évènement killed {killer, kind}), talk (« dialogue/nœud »), event (genre d'évènement), flag. Embranchement : `excludes` = quêtes incompatibles. Ex. {\"id\": \"loups\", \"requires\": [\"arrivee\"], \"objectives\": [{\"id\": \"tuer\", \"kind\": \"kill\", \"target\": \"loup\", \"count\": 3}], \"rewards\": {\"coins\": 20, \"xp\": [{\"skill\": \"chasse\", \"xp\": 50}]}}.",
            [
                req("file", "string", "fichier .json relatif aux ressources"),
                req("quest", "object", "définition de la quête")
            ],
            s_define_quest
        ),
        service!(
            "data",
            "define_dialogue",
            Data,
            "Crée ou remplace un dialogue : {id, start, nodes: [{id, speaker, text, actions, choices: [{text, next, conditions, actions}]}]}. Conditions : quest_done, not_quest_done, quest_active, quest_available, has_item {item, count}, skill {skill, level}, flag, not_flag. Actions : start_quest, turn_in, set_flag, give_item {item, count}, take_item, give_coins, join_job.",
            [
                req("file", "string", "fichier .json relatif aux ressources"),
                req("dialogue", "object", "définition du dialogue")
            ],
            s_define_dialogue
        ),
        service!(
            "data",
            "define_skill",
            Data,
            "Crée ou remplace une compétence {id, name, max_level, xp_base}.",
            [
                req("file", "string", "fichier .json relatif aux ressources"),
                req("skill", "object", "définition de la compétence")
            ],
            s_define_skill
        ),
        service!(
            "data",
            "define_job",
            Data,
            "Crée ou remplace un métier {id, name, skill, min_level, salary, pay_every (s), xp_per_pay}.",
            [
                req("file", "string", "fichier .json relatif aux ressources"),
                req("job", "object", "définition du métier")
            ],
            s_define_job
        ),
        service!(
            "events",
            "emit",
            Write,
            "Publie un évènement de gameplay (ex. kind = \"killed\", data = {killer = id, kind = \"loup\"}) : les quêtes et l'IA le voient.",
            [
                req("kind", "string", "genre"),
                opt("data", "object", "détails")
            ],
            s_emit
        ),
        service!(
            "events",
            "since",
            Read,
            "Évènements de gameplay (objet fabriqué, échange, achat…) de numéro > `since`. Renvoie `last` à repasser au prochain appel.",
            [
                opt("since", "integer", "dernier numéro déjà lu"),
                opt("kind", "string", "genre d'évènement"),
                opt("limit", "integer", "nombre maximal (défaut 100)")
            ],
            s_events
        ),
    ]
}
