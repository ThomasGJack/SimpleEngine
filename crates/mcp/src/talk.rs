//! Outils MCP des dialogues IA maison (phase 68) : `talk_set_persona`, `talk_add_lore`,
//! `talk_generate_dataset`, `talk_train`, `talk_status`, `talk_save`, `talk_eval`,
//! `talk_test`.
//!
//! Préfixe `talk_` : `dialogue_` appartient déjà aux dialogues écrits (phase 49).
//! L'affinage tourne en arrière-plan ; les fichiers sont écrits par `Command::WriteFile`
//! (annulables, journalisés).

use std::collections::BTreeMap;

use bevy_ecs::resource::Resource;
use se_brain::talk::data::{Exchange, Split, Topic, persona_dataset};
use se_brain::talk::ecs::{TalkLibrary, TalkLore, TalkNpc, install_talk_engine, talk_ask};
use se_brain::talk::eval::evaluate;
use se_brain::talk::file::{TalkSpec, export_talk, load_talk, read_talk_spec};
use se_brain::talk::iterate::{IterateOptions, TalkJob, eval_lexicon, eval_set};
use se_brain::talk::world::{Intent, LoreFact, Persona, QuestInfo};
use se_command::{Command, EntityId};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

type TrainEntry = (String, Persona, se_brain::talk::world::TalkWorld, TalkJob);

/// Affinages en cours ou terminés, par modèle.
#[derive(Resource, Default)]
pub(crate) struct TalkTrainer {
    /// Modèle → (modèle de départ, fiche, monde, affinage).
    jobs: BTreeMap<String, TrainEntry>,
}

fn model_prop() -> Value {
    json!({ "type": "string", "description": "modèle de dialogue, ex. talk/forgeron.setalk" })
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "talk_set_persona",
            description: "Donne une fiche de dialogue IA aux PNJ `ids` (composant TalkNpc) : `model` (.setalk), `persona` = {name, role, home, traits [..], shop [{item, price}], quests [identifiants de quêtes qu'il propose], banned_words [..], max_tokens}. La fiche est lue dans l'ECS à chaque réponse. Annulable.",
            schema: object(
                json!({
                    "ids": { "type": "array", "items": { "type": "integer", "minimum": 1 } },
                    "model": model_prop(),
                    "persona": { "type": "object" }
                }),
                &["ids", "model", "persona"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "talk_add_lore",
            description: "Ajoute (ou remplace, même `id`) des faits du lore `facts` [{id, text}] et des quêtes `quests` [{id, title, summary}] au monde connu des PNJ (ressource TalkLore) et à la section [world] du modèle `model` (TOML réécrit, poids inchangés). Les faits utiles sont placés dans le contexte à chaque question : le PNJ recopie le vrai au lieu d'inventer. Annulable pour le fichier.",
            schema: object(
                json!({
                    "model": model_prop(),
                    "facts": { "type": "array", "items": { "type": "object" } },
                    "quests": { "type": "array", "items": { "type": "object" } }
                }),
                &["model"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "talk_generate_dataset",
            description: "Écrit un jeu de données de dialogue (JSON, `out` en .json) pour le PNJ du modèle `model` : `count` échanges générés par le moteur à partir de sa fiche et de son lore (salut, identité, lore, sujet inconnu, achat, travail, accepter, insulte, au revoir), plus les `examples` écrits par l'IA [{topic, question, answer, intent: {action: aucune|donner_quete|vendre|refuser, quete?, objet?}, fact?}]. À passer ensuite à talk_train `dataset`. `confirm: true` pour écraser. Annulable.",
            schema: object(
                json!({
                    "model": model_prop(),
                    "out": { "type": "string" },
                    "count": { "type": "integer", "minimum": 0, "maximum": 100000 },
                    "examples": { "type": "array", "items": { "type": "object" } },
                    "confirm": { "type": "boolean" }
                }),
                &["model", "out"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "talk_train",
            description: "Affine en arrière-plan le modèle de dialogue `model` (ou, s'il n'existe pas encore, le modèle de base `base`, ex. talk/base.setalk) sur la fiche `persona` (défaut : celle du modèle) et le lore du modèle, en `iterations` itérations (défaut 3) : génération d'exemples → entraînement (`steps` par itération) → évaluation automatique sur des tournures jamais vues → renfort des catégories ratées. `dataset` ajoute un jeu de talk_generate_dataset. Suivre : talk_status ; garder : talk_save.",
            schema: object(
                json!({
                    "model": model_prop(),
                    "base": { "type": "string" },
                    "persona": { "type": "object" },
                    "dataset": { "type": "string" },
                    "iterations": { "type": "integer", "minimum": 1, "maximum": 50 },
                    "examples": { "type": "integer", "minimum": 10, "maximum": 100000 },
                    "steps": { "type": "integer", "minimum": 1, "maximum": 100000 }
                }),
                &["model"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "talk_status",
            description: "Avancement des affinages (tous, ou celui de `model`) : itération, état, courbe de perte, note de chaque version et catégories renforcées, dernière évaluation par catégorie. `stop: true` arrête (la meilleure version reste disponible pour talk_save). Lecture seule sauf `stop`.",
            schema: object(
                json!({ "model": model_prop(), "stop": { "type": "boolean" } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "talk_save",
            description: "Garde la meilleure version de l'affinage de `model` : écrit .setalk (fiche, lore, historique des versions notées) et .setalk.bin (tokeniseur + poids i8, empreinte), puis les PNJ qui l'utilisent répondent avec tout de suite. Écrase : `confirm: true` obligatoire. Annulable.",
            schema: object(
                json!({ "model": model_prop(), "confirm": { "type": "boolean" } }),
                &["model"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "talk_eval",
            description: "Évalue le modèle `model` sur `count` questions jamais vues (défaut 60) de sa fiche : note sur 1, intentions justes, réponses ancrées (fait du lore repris, bon prix, aveu d'ignorance), absence de contradiction (nombres et noms propres présents dans le contexte), par catégorie, avec les pires exemples. Lecture seule.",
            schema: object(
                json!({ "model": model_prop(), "count": { "type": "integer", "minimum": 1, "maximum": 1000 } }),
                &["model"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "talk_test",
            description: "Fait dire `text` par le joueur `player` (entité, défaut 1) au PNJ `npc` (porteur de TalkNpc) : réponse générée et ancrée sur le monde, intention proposée et intention retenue par le serveur (ou refusée, avec la raison), temps jusqu'à la première phrase, mots par seconde. Met à jour la mémoire courte du PNJ (comme en jeu). Si la réponse vient des dialogues écrits, `source` = ecrit et `reason` dit pourquoi.",
            schema: object(
                json!({
                    "npc": { "type": "integer", "minimum": 1 },
                    "player": { "type": "integer", "minimum": 1 },
                    "text": { "type": "string" }
                }),
                &["npc", "text"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
    ]
}

fn parse<T: serde::de::DeserializeOwned>(v: &Value, what: &str, fields: &str) -> Result<T, String> {
    serde_json::from_value(v.clone())
        .map_err(|e| format!("« {what} » invalide : {e} ; champs : {fields}"))
}

const PERSONA_FIELDS: &str =
    "name, role, home, traits, shop [{item, price}], quests, banned_words, max_tokens";

impl ToolContext<'_> {
    fn talk_install(&mut self) -> Result<(), String> {
        install_talk_engine(self.engine, self.assets_root).map_err(|e| e.to_string())
    }

    fn talk_forget(&mut self, rel: &str) {
        if let Some(mut lib) = self.engine.world.get_resource_mut::<TalkLibrary>() {
            lib.forget(rel);
        }
    }

    fn talk_set_persona(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.talk_install()?;
        let rel = arg_str(args, "model")?.to_owned();
        safe_path(self.assets_root, &rel, "setalk")?;
        let persona: Persona = parse(
            args.get("persona").unwrap_or(&Value::Null),
            "persona",
            PERSONA_FIELDS,
        )?;
        if persona.name.trim().is_empty() {
            return Err("persona.name vide : donnez un nom au PNJ".to_owned());
        }
        let ids: Vec<u64> = args
            .get("ids")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_u64)
                    .filter(|i| *i >= 1)
                    .collect()
            })
            .unwrap_or_default();
        if ids.is_empty() {
            return Err("argument « ids » vide (identifiants d'entités ≥ 1)".to_owned());
        }
        let value = serde_json::to_value(TalkNpc {
            model: rel.clone(),
            persona: persona.clone(),
            written: Vec::new(),
        })
        .map_err(|e| e.to_string())?;
        let commands = ids
            .iter()
            .map(|id| Command::SetComponent {
                id: EntityId(*id),
                name: "TalkNpc".to_owned(),
                value: value.clone(),
            })
            .collect();
        self.execute(
            client,
            "talk_set_persona",
            Command::Batch {
                label: format!(
                    "fiche de dialogue « {} » sur {} PNJ",
                    persona.name,
                    ids.len()
                ),
                commands,
            },
        )?;
        Ok((
            vec![json_text(
                &json!({ "model": rel, "ids": ids, "persona": persona }),
            )],
            format!("fiche « {} » donnée à {} PNJ", persona.name, ids.len()),
        ))
    }

    fn talk_add_lore(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.talk_install()?;
        let rel = arg_str(args, "model")?.to_owned();
        let path = safe_path(self.assets_root, &rel, "setalk")?;
        let facts: Vec<LoreFact> = match args.get("facts") {
            Some(v) => parse(v, "facts", "[{id, text}]")?,
            None => Vec::new(),
        };
        let quests: Vec<QuestInfo> = match args.get("quests") {
            Some(v) => parse(v, "quests", "[{id, title, summary}]")?,
            None => Vec::new(),
        };
        if facts.is_empty() && quests.is_empty() {
            return Err("rien à ajouter : donnez « facts » et/ou « quests »".to_owned());
        }
        let mut spec = read_talk_spec(self.assets_root, &rel).map_err(|e| e.to_string())?;
        for f in &facts {
            if f.text.trim().is_empty() {
                return Err(format!("fait « {} » sans texte", f.id));
            }
            spec.world.lore.retain(|x| x.id != f.id);
            spec.world.lore.push(f.clone());
        }
        for q in &quests {
            spec.world.quests.retain(|x| x.id != q.id);
            spec.world.quests.push(q.clone());
        }
        let text = toml::to_string_pretty(&spec).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "talk_add_lore",
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(text.into_bytes()),
            },
        )?;
        // Le monde en jeu suit le fichier.
        let world = spec.world.clone();
        let mut lore = self
            .engine
            .world
            .get_resource_or_insert_with(TalkLore::default);
        for f in world.lore {
            lore.0.lore.retain(|x| x.id != f.id);
            lore.0.lore.push(f);
        }
        for q in world.quests {
            lore.0.quests.retain(|x| x.id != q.id);
            lore.0.quests.push(q);
        }
        let out = json!({
            "model": rel,
            "lore": spec.world.lore.len(),
            "quests": spec.world.quests.iter().map(|q| q.id.clone()).collect::<Vec<_>>(),
        });
        Ok((
            vec![json_text(&out)],
            format!(
                "{} faits et {} quêtes ajoutés à « {rel} »",
                facts.len(),
                quests.len()
            ),
        ))
    }

    fn talk_generate_dataset(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "model")?.to_owned();
        let out_rel = arg_str(args, "out")?.to_owned();
        let out_path = safe_path(self.assets_root, &out_rel, "json")?;
        if out_path.exists() && !confirmed(args) {
            return Err(format!(
                "« {out_rel} » existe déjà : ajoutez « confirm: true » pour l'écraser"
            ));
        }
        let spec = read_talk_spec(self.assets_root, &rel).map_err(|e| e.to_string())?;
        if spec.persona.name.is_empty() {
            return Err(format!(
                "« {rel} » n'a pas de fiche de PNJ (persona) : lancez d'abord talk_train avec « persona »"
            ));
        }
        let count = args.get("count").and_then(Value::as_u64).unwrap_or(500) as usize;
        let mut data = persona_dataset(&spec.persona, &spec.world, count, 11, Split::Train, &[]);
        let mut added = 0;
        if let Some(list) = args.get("examples").and_then(Value::as_array) {
            for (i, e) in list.iter().enumerate() {
                let q = e.get("question").and_then(Value::as_str);
                let a = e.get("answer").and_then(Value::as_str);
                let (Some(q), Some(a)) = (q, a) else {
                    return Err(format!(
                        "examples[{i}] : « question » et « answer » attendus"
                    ));
                };
                let intent: Intent = match e.get("intent") {
                    Some(v) => parse(
                        v,
                        "intent",
                        "{action: aucune|donner_quete|vendre|refuser, quete?, objet?}",
                    )?,
                    None => Intent::Aucune,
                };
                let topic: Topic = match e.get("topic") {
                    Some(v) => parse(
                        v,
                        "topic",
                        "salut, identite, lore, inconnu, achat, travail, accepter, insulte, au_revoir",
                    )?,
                    None => Topic::Salut,
                };
                data.push(Exchange {
                    topic,
                    persona: spec.persona.clone(),
                    world: spec.world.clone(),
                    memory: vec![],
                    question: q.to_owned(),
                    answer: a.to_owned(),
                    intent,
                    fact: e.get("fact").and_then(Value::as_str).map(str::to_owned),
                });
                added += 1;
            }
        }
        let text = serde_json::to_string_pretty(&json!({ "version": 1, "examples": data }))
            .map_err(|e| e.to_string())?;
        self.execute(
            client,
            "talk_generate_dataset",
            Command::WriteFile {
                path: out_path.display().to_string(),
                contents: Some(text.into_bytes()),
            },
        )?;
        let mut per: BTreeMap<String, usize> = BTreeMap::new();
        for e in &data {
            *per.entry(format!("{:?}", e.topic).to_lowercase())
                .or_default() += 1;
        }
        let sample: Vec<Value> = data
            .iter()
            .take(5)
            .map(|e| json!({ "question": e.question, "answer": e.answer, "intent": e.intent }))
            .collect();
        let out = json!({ "out": out_rel, "examples": data.len(), "from_ai": added, "by_topic": per, "sample": sample });
        Ok((
            vec![json_text(&out)],
            format!("{} échanges écrits dans « {out_rel} »", data.len()),
        ))
    }

    fn talk_train(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "model")?.to_owned();
        safe_path(self.assets_root, &rel, "setalk")?;
        if let Some((_, _, _, job)) = self.talk_trainer().jobs.get(&rel)
            && !job.is_finished()
        {
            return Err(format!(
                "« {rel} » est déjà en affinage : talk_status ou talk_status {{stop: true}}"
            ));
        }
        let exists = self.assets_root.join(&rel).exists();
        let from = if exists {
            rel.clone()
        } else {
            let base = args.get("base").and_then(Value::as_str).ok_or_else(|| {
                format!("« {rel} » n'existe pas encore : donnez « base » (modèle de base, ex. talk/base.setalk)")
            })?;
            safe_path(self.assets_root, base, "setalk")?;
            base.to_owned()
        };
        let (spec, talker) = load_talk(self.assets_root, &from).map_err(|e| e.to_string())?;
        let persona: Persona = match args.get("persona") {
            Some(v) => parse(v, "persona", PERSONA_FIELDS)?,
            None => spec.persona.clone(),
        };
        if persona.name.is_empty() {
            return Err(
                "aucune fiche de PNJ : donnez « persona » {name, role, home, traits, shop, quests}"
                    .to_owned(),
            );
        }
        let mut world = spec.world.clone();
        if let Some(l) = self.engine.world.get_resource::<TalkLore>() {
            for f in &l.0.lore {
                if !world.lore.iter().any(|x| x.id == f.id) {
                    world.lore.push(f.clone());
                }
            }
            for q in &l.0.quests {
                if !world.quests.iter().any(|x| x.id == q.id) {
                    world.quests.push(q.clone());
                }
            }
        }
        let mut extra = Vec::new();
        if let Some(d) = args.get("dataset").and_then(Value::as_str) {
            let p = safe_path(self.assets_root, d, "json")?;
            let text = std::fs::read_to_string(&p)
                .map_err(|e| format!("jeu de données « {d} » illisible : {e}"))?;
            let v: Value = serde_json::from_str(&text)
                .map_err(|e| format!("« {d} » : JSON invalide : {e}"))?;
            extra = parse(
                v.get("examples").unwrap_or(&Value::Null),
                "examples",
                "voir talk_generate_dataset",
            )?;
        }
        let mut o = IterateOptions::default();
        if let Some(n) = args.get("iterations").and_then(Value::as_u64) {
            o.iterations = n as usize;
        }
        if let Some(n) = args.get("examples").and_then(Value::as_u64) {
            o.examples = n as usize;
        }
        if let Some(n) = args.get("steps").and_then(Value::as_u64) {
            o.steps = n as usize;
        }
        let base_name = if exists {
            spec.base.clone()
        } else {
            from.clone()
        };
        let job = TalkJob::start(talker, persona.clone(), world.clone(), extra, o.clone());
        self.talk_trainer()
            .jobs
            .insert(rel.clone(), (base_name, persona.clone(), world, job));
        let out = json!({
            "model": rel,
            "from": from,
            "persona": persona.name,
            "options": o,
            "hint": "Suivre : talk_status ; garder la meilleure version : talk_save {confirm: true}.",
        });
        Ok((
            vec![json_text(&out)],
            format!("affinage de « {rel} » lancé"),
        ))
    }

    fn talk_trainer(&mut self) -> bevy_ecs::world::Mut<'_, TalkTrainer> {
        self.engine
            .world
            .get_resource_or_insert_with(TalkTrainer::default)
    }

    fn talk_status(&mut self, args: &Map<String, Value>) -> Out {
        let only = args.get("model").and_then(Value::as_str).map(str::to_owned);
        let stop = args.get("stop").and_then(Value::as_bool).unwrap_or(false);
        let trainer = self.talk_trainer();
        if let Some(m) = &only
            && !trainer.jobs.contains_key(m)
        {
            let known: Vec<String> = trainer.jobs.keys().cloned().collect();
            return Err(format!(
                "aucun affinage pour « {m} » ; affinages : {}",
                if known.is_empty() {
                    "aucun".into()
                } else {
                    known.join(", ")
                }
            ));
        }
        let mut out = Vec::new();
        for (name, (_, _, _, job)) in &trainer.jobs {
            if only.as_ref().is_some_and(|m| m != name) {
                continue;
            }
            if stop {
                job.stop();
            }
            let p = job.progress();
            let by_topic = p.last_eval.as_ref().map(|e| e.by_topic.clone());
            out.push(json!({
                "model": name,
                "state": if job.is_finished() { "done" } else { "running" },
                "iteration": p.iteration,
                "status": p.status,
                "versions": p.versions,
                "last_score_by_topic": by_topic,
                "curve": p.curve.iter().step_by((p.curve.len() / 40).max(1)).collect::<Vec<_>>(),
            }));
        }
        let n = out.len();
        Ok((
            vec![json_text(&json!({ "jobs": out }))],
            format!("{n} affinages"),
        ))
    }

    fn talk_save(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "model")?.to_owned();
        let path = safe_path(self.assets_root, &rel, "setalk")?;
        if !confirmed(args) {
            return Err(format!(
                "talk_save écrase « {rel} » : ajoutez « confirm: true »"
            ));
        }
        let (base, persona, world, result, versions) = {
            let mut trainer = self.talk_trainer();
            let Some((base, persona, world, job)) = trainer.jobs.get_mut(&rel) else {
                return Err(format!("aucun affinage pour « {rel} » : lancez talk_train"));
            };
            if !job.is_finished() {
                return Err(format!(
                    "l'affinage de « {rel} » tourne encore : attendez ou talk_status {{stop: true}}"
                ));
            }
            let (base, persona, world) = (base.clone(), persona.clone(), world.clone());
            let versions = job.progress().versions;
            let result = job
                .result()
                .cloned()
                .ok_or("l'affinage a échoué (fil interrompu)")?;
            (base, persona, world, result, versions)
        };
        let from = if path.exists() {
            rel.clone()
        } else {
            base.clone()
        };
        let old = read_talk_spec(self.assets_root, &from).map_err(|e| e.to_string())?;
        let name = std::path::Path::new(&rel)
            .file_stem()
            .map_or_else(|| "modele".to_owned(), |s| s.to_string_lossy().into_owned());
        let mut history = if path.exists() {
            old.history.clone()
        } else {
            Vec::new()
        };
        let start = history.last().map_or(0, |v| v.version);
        history.extend(versions.into_iter().filter(|v| v.version > 0).map(|mut v| {
            v.version += start;
            v
        }));
        let mut spec = TalkSpec {
            name,
            base,
            weights: String::new(),
            persona,
            world,
            history,
            ..old
        };
        if let Some(p) = args.get("persona") {
            spec.persona = parse(p, "persona", PERSONA_FIELDS)?;
        }
        let (text, bytes) =
            export_talk(&mut spec, &result.talker, &rel).map_err(|e| e.to_string())?;
        let wpath = path.with_file_name(&spec.weights);
        self.execute(
            client,
            "talk_save",
            Command::Batch {
                label: format!("modèle de dialogue « {rel} »"),
                commands: vec![
                    Command::WriteFile {
                        path: wpath.display().to_string(),
                        contents: Some(bytes),
                    },
                    Command::WriteFile {
                        path: path.display().to_string(),
                        contents: Some(text.into_bytes()),
                    },
                ],
            },
        )?;
        self.talk_forget(&rel);
        let out = json!({ "model": rel, "score": result.eval.score, "history": spec.history, "params": result.talker.model.config.param_count() });
        Ok((
            vec![json_text(&out)],
            format!("« {rel} » enregistré (note {:.2})", result.eval.score),
        ))
    }

    fn talk_eval(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "model")?.to_owned();
        safe_path(self.assets_root, &rel, "setalk")?;
        let (spec, talker) = load_talk(self.assets_root, &rel).map_err(|e| e.to_string())?;
        if spec.persona.name.is_empty() {
            return Err(format!(
                "« {rel} » n'a pas de fiche de PNJ : affinez-le d'abord (talk_train)"
            ));
        }
        let count = args.get("count").and_then(Value::as_u64).unwrap_or(60) as usize;
        let set = eval_set(&spec.persona, &spec.world, count, 7);
        let ev = evaluate(&talker, &set, &eval_lexicon(&spec.persona, &spec.world));
        let mut worst = ev.items.clone();
        worst.sort_by(|a, b| a.score.total_cmp(&b.score));
        worst.truncate(8);
        let out = json!({
            "model": rel,
            "score": ev.score,
            "intents": ev.intents,
            "grounded": ev.grounded,
            "consistent": ev.consistent,
            "by_topic": ev.by_topic,
            "worst": worst,
        });
        Ok((
            vec![json_text(&out)],
            format!("« {rel} » : note {:.2}", ev.score),
        ))
    }

    fn talk_test(&mut self, args: &Map<String, Value>) -> Out {
        self.talk_install()?;
        let npc = args
            .get("npc")
            .and_then(Value::as_u64)
            .ok_or("argument « npc » manquant")?;
        let player = args.get("player").and_then(Value::as_u64).unwrap_or(1);
        let text = arg_str(args, "text")?.to_owned();
        let a = talk_ask(
            &mut self.engine.world,
            EntityId(npc),
            EntityId(player),
            &text,
        )?;
        let summary = if a.text.is_empty() {
            format!("repli : {}", a.reason)
        } else {
            a.text.clone()
        };
        Ok((vec![json_text(&json!(a))], summary))
    }

    pub(crate) fn call_talk(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "talk_set_persona" => self.talk_set_persona(client, args),
            "talk_add_lore" => self.talk_add_lore(client, args),
            "talk_generate_dataset" => self.talk_generate_dataset(client, args),
            "talk_train" => self.talk_train(args),
            "talk_status" => self.talk_status(args),
            "talk_save" => self.talk_save(client, args),
            "talk_eval" => self.talk_eval(args),
            "talk_test" => self.talk_test(args),
            _ => return None,
        })
    }
}
