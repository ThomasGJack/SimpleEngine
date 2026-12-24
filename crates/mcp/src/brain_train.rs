//! Outils MCP de l'apprentissage des mini IA (phase 67) : `brain_set_reward`,
//! `brain_record_demo`, `brain_train`, `brain_train_status`, `brain_stop`, `brain_eval`,
//! `brain_compare`, `brain_freeze`.
//!
//! L'entraînement tourne en arrière-plan (ressource `BrainTrainer`) sans bloquer le
//! moteur ; les fichiers (`.sebrain`, récompense Luau, démonstrations, poids gelés) sont
//! écrits par `Command::WriteFile` : annulables et journalisés.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use glam::{Vec2, Vec3};
use se_brain::{
    Action, ActionTarget, Brain, BrainSpec, BrainTrainer, BrainVars, DEMO_VERSION, DemoFile,
    EVAL_SEED_OFFSET, LuauReward, Network, Sample, TrainJob, TrainingSpec, decide_now, evaluate,
    export_brain, load_brain,
};
use se_command::{Command, EntityId};
use se_ecs::{Name, Transform3d};
use se_nav::NavAgent;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// État d'un PNJ avant une décision : position, destination et vitesse du NavAgent,
/// variables.
type Before = (Vec3, Option<Vec3>, Option<f32>, BTreeMap<String, f32>);

/// Cartes d'évaluation par défaut.
const EVAL_MAPS: u32 = 100;

fn path_prop() -> Value {
    json!({ "type": "string", "description": "cerveau, ex. brains/porteur.sebrain" })
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "brain_set_reward",
            description: "Règle l'entraînement d'un cerveau (section [training] du .sebrain) : `training` = {algorithm es|ppo|imitation, goals (buts dans l'ordre : noms d'entité ou [x,y,z] ; l'index du but courant est la variable « but »), goal_radius, area [x,z], obstacles [min,max], obstacle_size, players (joueurs qui se promènent), episode_s, maps, seed, generations, population, sigma, learning_rate, max_minutes, demos, threads} (seuls les champs donnés changent). `reward_source` : script Luau `function reward(before, after) return nombre end` (champs x, z, goal, goals, dist, reached, blocked, tick, done), écrit dans `training.reward` (défaut <cerveau>.reward.luau ; `confirm: true` pour écraser) et vérifié. Sans script : récompense par défaut (progrès vers le but, bonus par but, pénalité de collision). Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "training": { "type": "object" },
                    "reward_source": { "type": "string" },
                    "confirm": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "brain_record_demo",
            description: "Enregistre des démonstrations (.sedemo, JSON) pour l'imitation : fait tourner le jeu `ticks` ticks (défaut 200) pendant que les entités `ids` (qui portent le cerveau `path`, mis en pause le temps de l'enregistrement) sont pilotées par un script ou le joueur ; à chaque décision, garde ce que le cerveau aurait perçu et ce qui a été fait (déplacement réel pour steer, destination du NavAgent pour move_to, vitesse du NavAgent pour speed, variables BrainVars du même nom pour choice / flag / value). `confirm: true` pour écraser `demo`. Ajouter ensuite le fichier à training.demos. Annulable.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "demo": { "type": "string", "description": "ex. brains/demos/porteur.sedemo" },
                    "ids": { "type": "array", "items": { "type": "integer", "minimum": 1 } },
                    "ticks": { "type": "integer", "minimum": 1, "maximum": 100000 },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "demo", "ids"],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "brain_train",
            description: "Lance l'entraînement du cerveau `path` en arrière-plan selon sa section [training] (brain_set_reward) : terrains headless accélérés, cartes générées, mêmes sens et actions qu'en jeu. `generations` / `max_minutes` surchargent les réglages. Suivre avec brain_train_status, arrêter avec brain_stop, garder le résultat avec brain_freeze. Le cerveau en jeu ne change pas tant qu'il n'est pas gelé.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "generations": { "type": "integer", "minimum": 1 },
                    "max_minutes": { "type": "number", "exclusiveMinimum": 0 }
                }),
                &["path"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "brain_train_status",
            description: "Avancement des entraînements (tous, ou celui de `path`) : état (running, done, stopped, failed), génération, courbe d'apprentissage (récompense moyenne, récompense et taux de réussite du cerveau courant), meilleur taux de réussite, accélération par rapport au temps réel, message d'erreur. Lecture seule.",
            schema: object(json!({ "path": path_prop() }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "brain_stop",
            description: "Arrête l'entraînement de `path` ; le meilleur cerveau trouvé jusque-là reste disponible pour brain_eval / brain_freeze.",
            schema: object(json!({ "path": path_prop() }), &["path"]),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "brain_eval",
            description: "Évalue un cerveau sur `maps` cartes jamais vues à l'entraînement (défaut 100) : taux de réussite, récompense moyenne, durée moyenne, temps bloqué. `trained: true` évalue le résultat de l'entraînement (pas encore gelé) au lieu du fichier. Lecture seule.",
            schema: object(
                json!({
                    "path": path_prop(),
                    "maps": { "type": "integer", "minimum": 1, "maximum": 1000 },
                    "trained": { "type": "boolean" }
                }),
                &["path"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "brain_compare",
            description: "Compare deux cerveaux (`a`, `b` : chemins .sebrain ; `a` peut être comparé à son propre entraînement avec `b` absent) sur les mêmes `maps` cartes jamais vues (terrain de `a`) : rapports côte à côte et gagnant (avant / après, A/B). Lecture seule.",
            schema: object(
                json!({
                    "a": path_prop(),
                    "b": path_prop(),
                    "maps": { "type": "integer", "minimum": 1, "maximum": 1000 }
                }),
                &["a"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "brain_freeze",
            description: "Gèle le résultat de l'entraînement de `path` dans le cerveau : réécrit .sebrain et .sebrain.bin (quantifiés selon `precision` du cerveau, empreinte mise à jour), puis les PNJ qui le portent l'utilisent tout de suite. Écrase les poids actuels : `confirm: true` obligatoire. Annulable.",
            schema: object(
                json!({ "path": path_prop(), "confirm": { "type": "boolean" } }),
                &["path"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
    ]
}

/// Fusionne `patch` (objet JSON partiel) dans `base`.
fn merge_training(base: &TrainingSpec, patch: Option<&Value>) -> Result<TrainingSpec, String> {
    let mut value = serde_json::to_value(base).map_err(|e| e.to_string())?;
    if let (Some(Value::Object(p)), Value::Object(v)) = (patch, &mut value) {
        for (k, x) in p {
            v.insert(k.clone(), x.clone());
        }
    }
    serde_json::from_value(value).map_err(|e| {
        format!("argument « training » invalide : {e} ; champs : algorithm, goals, goal_radius, area, obstacles, obstacle_size, players, episode_s, maps, seed, generations, population, sigma, learning_rate, max_minutes, reward, demos, threads")
    })
}

fn default_reward_name(rel: &str) -> String {
    let p = Path::new(rel);
    let stem = p.file_stem().map_or_else(
        || "cerveau".to_owned(),
        |s| s.to_string_lossy().into_owned(),
    );
    let name = format!("{stem}.reward.luau");
    p.parent()
        .filter(|d| !d.as_os_str().is_empty())
        .map_or(name.clone(), |d| format!("{}/{name}", d.display()))
}

fn report_json(r: &se_brain::EvalReport) -> Value {
    json!({
        "episodes": r.episodes,
        "success_rate": r.success_rate,
        "mean_reward": r.mean_reward,
        "mean_ticks": r.mean_ticks,
        "mean_blocked": r.mean_blocked,
    })
}

impl ToolContext<'_> {
    fn trainer(&mut self) -> bevy_ecs::world::Mut<'_, BrainTrainer> {
        self.engine
            .world
            .get_resource_or_insert_with(BrainTrainer::default)
    }

    fn jobs_list(&mut self) -> String {
        let names: Vec<String> = self.trainer().jobs.keys().cloned().collect();
        if names.is_empty() {
            "aucun".to_owned()
        } else {
            names.join(", ")
        }
    }

    /// Réseau entraîné de `rel` (attend la fin s'il vient de finir).
    fn trained_net(&mut self, rel: &str) -> Result<Network, String> {
        let list = self.jobs_list();
        let mut trainer = self.trainer();
        let job = trainer.jobs.get_mut(rel).ok_or_else(|| {
            format!(
                "aucun entraînement pour « {rel} » (entraînements : {list}) ; lancez brain_train"
            )
        })?;
        if !job.is_finished() {
            return Err(format!(
                "l'entraînement de « {rel} » tourne encore (génération {}) : attendez ou brain_stop",
                job.progress().generation
            ));
        }
        job.result()
    }

    fn brain_set_reward(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let path = safe_path(self.assets_root, &rel, "sebrain")?;
        let mut spec = self.read_spec(&rel)?;
        let mut training = merge_training(
            &spec.training.clone().unwrap_or_default(),
            args.get("training"),
        )?;
        let mut commands = Vec::new();
        if let Some(src) = args.get("reward_source").and_then(Value::as_str) {
            if training.reward.is_empty() {
                training.reward = default_reward_name(&rel);
            }
            LuauReward::load(src, &training.reward)?;
            let rpath = safe_path(self.assets_root, &training.reward, "luau")?;
            if rpath.exists() && !confirmed(args) {
                return Err(format!(
                    "« {} » existe déjà : ajoutez « confirm: true » pour l'écraser",
                    training.reward
                ));
            }
            commands.push(Command::WriteFile {
                path: rpath.display().to_string(),
                contents: Some(src.as_bytes().to_vec()),
            });
        } else if !training.reward.is_empty() {
            let rpath = safe_path(self.assets_root, &training.reward, "luau")?;
            let src = std::fs::read_to_string(&rpath)
                .map_err(|e| format!("récompense « {} » illisible : {e}", training.reward))?;
            LuauReward::load(&src, &training.reward)?;
        }
        if training.goals.is_empty() {
            return Err("training.goals vide : donnez les buts dans l'ordre (ex. [\"Puits\", \"Village\"] ou [[10, 0, 5]])".to_owned());
        }
        spec.training = Some(training.clone());
        spec.validate().map_err(|e| e.to_string())?;
        let text = spec.to_toml().map_err(|e| e.to_string())?;
        commands.push(Command::WriteFile {
            path: path.display().to_string(),
            contents: Some(text.into_bytes()),
        });
        self.execute(
            client,
            "brain_set_reward",
            Command::Batch {
                label: format!("entraînement de « {rel} »"),
                commands,
            },
        )?;
        self.forget_brain(&rel);
        let out = json!({
            "path": rel,
            "training": training,
            "hint": "Lancer : brain_train {path} ; suivre : brain_train_status.",
        });
        Ok((
            vec![json_text(&out)],
            format!("entraînement de « {rel} » réglé"),
        ))
    }

    fn brain_record_demo(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.brain_install()?;
        let rel = arg_str(args, "path")?.to_owned();
        let demo_rel = arg_str(args, "demo")?.to_owned();
        let demo_path = safe_path(self.assets_root, &demo_rel, "sedemo")?;
        if demo_path.exists() && !confirmed(args) {
            return Err(format!(
                "« {demo_rel} » existe déjà : ajoutez « confirm: true » pour l'écraser"
            ));
        }
        let spec = self.read_spec(&rel)?;
        let ids: BTreeSet<EntityId> = args
            .get("ids")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).map(EntityId).collect())
            .unwrap_or_default();
        if ids.is_empty() {
            return Err(
                "argument « ids » vide : donnez les entités pilotées à enregistrer".to_owned(),
            );
        }
        let ticks = args.get("ticks").and_then(Value::as_u64).unwrap_or(200);
        let dt = self.engine.step().as_secs_f32();
        let interval = ((1.0 / dt / spec.rate_hz).round() as u64).max(1);
        // Pause des cerveaux enregistrés : ils perçoivent, le script ou le joueur agit.
        let mut paused = Vec::new();
        {
            let world = &mut self.engine.world;
            let mut q = world.query::<(&EntityId, &mut Brain)>();
            for (id, mut b) in q.iter_mut(world) {
                if ids.contains(id) {
                    if b.brain != rel {
                        return Err(format!(
                            "entité {} : porte le cerveau « {} », pas « {rel} » (brain_attach d'abord)",
                            id.0, b.brain
                        ));
                    }
                    paused.push((*id, b.enabled));
                    b.enabled = false;
                }
            }
        }
        let missing: Vec<u64> = ids
            .iter()
            .filter(|i| !paused.iter().any(|(p, _)| p == *i))
            .map(|i| i.0)
            .collect();
        let result = if missing.is_empty() {
            self.record_loop(&spec, &ids, ticks, interval, dt)
        } else {
            Err(format!(
                "entités sans cerveau : {missing:?} ; ajoutez-le avec brain_attach {{ids, path: \"{rel}\"}}"
            ))
        };
        {
            let world = &mut self.engine.world;
            let mut q = world.query::<(&EntityId, &mut Brain)>();
            for (id, mut b) in q.iter_mut(world) {
                if let Some((_, was)) = paused.iter().find(|(p, _)| p == id) {
                    b.enabled = *was;
                }
            }
        }
        let samples = result?;
        let count = samples.len();
        let file = DemoFile {
            version: DEMO_VERSION,
            brain: rel.clone(),
            samples,
        };
        let text = serde_json::to_string(&file).map_err(|e| e.to_string())?;
        self.execute(
            client,
            "brain_record_demo",
            Command::WriteFile {
                path: demo_path.display().to_string(),
                contents: Some(text.into_bytes()),
            },
        )?;
        let out = json!({
            "demo": demo_rel,
            "samples": count,
            "hint": "Imiter : brain_set_reward {path, training: {algorithm: \"imitation\", demos: [demo]}} puis brain_train.",
        });
        Ok((
            vec![json_text(&out)],
            format!("{count} exemples enregistrés dans « {demo_rel} »"),
        ))
    }

    fn record_loop(
        &mut self,
        spec: &BrainSpec,
        ids: &BTreeSet<EntityId>,
        ticks: u64,
        interval: u64,
        dt: f32,
    ) -> Result<Vec<Sample>, String> {
        let mut samples = Vec::new();
        let named: BTreeMap<String, Vec3> = {
            let world = &mut self.engine.world;
            let mut q = world.query::<(&Name, &Transform3d)>();
            q.iter(world)
                .map(|(n, t)| (n.0.clone(), t.translation))
                .collect()
        };
        let mut done = 0;
        let mut decided = 0usize;
        while done < ticks {
            let decisions = decide_now(&mut self.engine.world, Some(ids));
            decided += decisions.len();
            let before: Vec<Before> = decisions
                .iter()
                .map(|d| {
                    let w = &self.engine.world;
                    let pos = w
                        .get::<Transform3d>(d.entity)
                        .map_or(Vec3::ZERO, |t| t.translation);
                    let agent = w.get::<NavAgent>(d.entity);
                    let vars = w
                        .get::<BrainVars>(d.entity)
                        .map(|v| v.values.iter().map(|(k, x)| (k.clone(), *x)).collect())
                        .unwrap_or_default();
                    (
                        pos,
                        agent.and_then(|a| a.destination),
                        agent.map(|a| a.speed),
                        vars,
                    )
                })
                .collect();
            let steps = interval.min(ticks - done);
            for _ in 0..steps {
                self.engine.tick();
            }
            done += steps;
            for (d, (pos, dest, speed, vars)) in decisions.iter().zip(before) {
                let after = self
                    .engine
                    .world
                    .get::<Transform3d>(d.entity)
                    .map_or(pos, |t| t.translation);
                let mut targets = Vec::with_capacity(spec.actions.len());
                for a in &spec.actions {
                    let t = match a {
                        Action::Steer { speed: max } => {
                            let moved = Vec2::new(after.x - pos.x, after.z - pos.z);
                            let v = moved / (max * dt * steps as f32).max(1e-6);
                            let v = if v.length() > 1.0 { v.normalize() } else { v };
                            Some(ActionTarget::Steer(v.to_array()))
                        }
                        Action::MoveTo { targets: options } => dest.and_then(|g| {
                            options
                                .iter()
                                .enumerate()
                                .filter_map(|(i, t)| {
                                    let p = match t {
                                        se_brain::Target::Named(n) => named.get(n).copied(),
                                        se_brain::Target::Point(p) => Some(Vec3::from_array(*p)),
                                        se_brain::Target::Step { .. } => None,
                                    }?;
                                    Some((i, p.distance_squared(g)))
                                })
                                .min_by(|a, b| a.1.total_cmp(&b.1))
                                .map(|(i, _)| ActionTarget::Index(i))
                        }),
                        Action::Speed { .. } => speed.map(ActionTarget::Value),
                        Action::Choice { name, options } => vars.get(name).map(|v| {
                            ActionTarget::Index(
                                (v.max(0.0).round() as usize).min(options.len() - 1),
                            )
                        }),
                        Action::Flag { name } => {
                            vars.get(name).map(|v| ActionTarget::Flag(*v > 0.5))
                        }
                        Action::Value { name, .. } => {
                            vars.get(name).copied().map(ActionTarget::Value)
                        }
                    };
                    match t {
                        Some(t) => targets.push(t),
                        None => break,
                    }
                }
                if targets.len() == spec.actions.len() {
                    samples.push(Sample {
                        inputs: d.inputs.clone(),
                        targets,
                    });
                }
            }
        }
        if samples.is_empty() {
            if decided == 0 {
                let errors = self
                    .engine
                    .world
                    .get_resource::<se_brain::BrainStats>()
                    .map(|s| s.errors.join(" ; "))
                    .unwrap_or_default();
                return Err(format!(
                    "aucune décision : le cerveau n'a pas pu décider ({errors})"
                ));
            }
            return Err("aucun exemple complet : pour move_to il faut un NavAgent avec une destination, pour choice / flag / value une variable BrainVars du même nom".to_owned());
        }
        Ok(samples)
    }

    fn brain_train(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let loaded = load_brain(self.assets_root, &rel).map_err(|e| e.to_string())?;
        let mut spec = loaded.spec.clone();
        let mut training = spec.training.clone().ok_or_else(|| {
            format!("cerveau « {rel} » sans section [training] : réglez-la avec brain_set_reward (buts, terrain, récompense)")
        })?;
        if let Some(g) = args.get("generations").and_then(Value::as_u64) {
            training.generations = g as u32;
        }
        if let Some(m) = args.get("max_minutes").and_then(Value::as_f64) {
            training.max_minutes = m as f32;
        }
        spec.training = Some(training.clone());
        if let Some(job) = self.trainer().jobs.get(&rel)
            && !job.is_finished()
        {
            return Err(format!(
                "« {rel} » s'entraîne déjà (génération {}) : brain_stop d'abord",
                job.progress().generation
            ));
        }
        let job = TrainJob::start(&rel, spec, self.assets_root.to_path_buf(), loaded.net);
        self.trainer().jobs.insert(rel.clone(), job);
        let out = json!({
            "path": rel,
            "algorithm": training.algorithm,
            "generations": training.generations,
            "max_minutes": training.max_minutes,
            "hint": "Suivre : brain_train_status ; arrêter : brain_stop ; garder : brain_freeze.",
        });
        Ok((
            vec![json_text(&out)],
            format!("entraînement de « {rel} » lancé"),
        ))
    }

    fn brain_train_status(&mut self, args: &Map<String, Value>) -> Out {
        let only = args.get("path").and_then(Value::as_str).map(str::to_owned);
        let list = self.jobs_list();
        let trainer = self.trainer();
        if let Some(p) = &only
            && !trainer.jobs.contains_key(p)
        {
            return Err(format!(
                "aucun entraînement pour « {p} » (entraînements : {list})"
            ));
        }
        let jobs: Vec<Value> = trainer
            .jobs
            .iter()
            .filter(|(k, _)| only.as_ref().is_none_or(|o| o == *k))
            .map(|(k, j)| json!({ "path": k, "progress": j.progress() }))
            .collect();
        let n = jobs.len();
        Ok((
            vec![json_text(&json!({ "jobs": jobs }))],
            format!("{n} entraînement(s)"),
        ))
    }

    fn brain_stop(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let list = self.jobs_list();
        let trainer = self.trainer();
        let job = trainer
            .jobs
            .get(&rel)
            .ok_or_else(|| format!("aucun entraînement pour « {rel} » (entraînements : {list})"))?;
        job.stop();
        Ok((
            vec![json_text(&json!({ "path": rel, "stopping": true }))],
            format!("arrêt demandé pour « {rel} »"),
        ))
    }

    fn eval_net(
        &mut self,
        rel: &str,
        trained: bool,
        spec_from: Option<&BrainSpec>,
        maps: u32,
    ) -> Result<se_brain::EvalReport, String> {
        let loaded = load_brain(self.assets_root, rel).map_err(|e| e.to_string())?;
        let mut spec = loaded.spec.clone();
        if let Some(other) = spec_from {
            spec.training.clone_from(&other.training);
        }
        if spec.training.is_none() {
            return Err(format!(
                "cerveau « {rel} » sans section [training] : terrain d'évaluation inconnu (brain_set_reward)"
            ));
        }
        let net = if trained {
            self.trained_net(rel)?
        } else {
            loaded.net
        };
        evaluate(&spec, self.assets_root, &net, EVAL_SEED_OFFSET, maps)
    }

    fn brain_eval(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let maps = args
            .get("maps")
            .and_then(Value::as_u64)
            .map_or(EVAL_MAPS, |m| m as u32);
        let trained = args
            .get("trained")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let r = self.eval_net(&rel, trained, None, maps)?;
        let pct = r.success_rate * 100.0;
        Ok((
            vec![json_text(
                &json!({ "path": rel, "trained": trained, "report": report_json(&r) }),
            )],
            format!("« {rel} » : {pct:.0} % de réussite sur {maps} cartes jamais vues"),
        ))
    }

    fn brain_compare(&mut self, args: &Map<String, Value>) -> Out {
        let a = arg_str(args, "a")?.to_owned();
        let maps = args
            .get("maps")
            .and_then(Value::as_u64)
            .map_or(EVAL_MAPS, |m| m as u32);
        let spec_a = self.read_spec(&a)?;
        let ra = self.eval_net(&a, false, None, maps)?;
        let (label_b, rb) = match args.get("b").and_then(Value::as_str) {
            Some(b) => (b.to_owned(), self.eval_net(b, false, Some(&spec_a), maps)?),
            None => (
                format!("{a} (entraîné)"),
                self.eval_net(&a, true, None, maps)?,
            ),
        };
        let winner = if (rb.success_rate, rb.mean_reward) > (ra.success_rate, ra.mean_reward) {
            label_b.clone()
        } else {
            a.clone()
        };
        let out = json!({
            "maps": maps,
            "a": { "brain": a, "report": report_json(&ra) },
            "b": { "brain": label_b, "report": report_json(&rb) },
            "winner": winner,
        });
        Ok((
            vec![json_text(&out)],
            format!(
                "A {:.0} % contre B {:.0} % : gagnant « {winner} »",
                ra.success_rate * 100.0,
                rb.success_rate * 100.0
            ),
        ))
    }

    fn brain_freeze(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        if !confirmed(args) {
            return Err(format!(
                "brain_freeze remplace les poids de « {rel} » par ceux de l'entraînement : ajoutez « confirm: true »"
            ));
        }
        let path = safe_path(self.assets_root, &rel, "sebrain")?;
        let net = self.trained_net(&rel)?;
        let mut spec = self.read_spec(&rel)?;
        let (text, bytes) = export_brain(&mut spec, &net, &rel).map_err(|e| e.to_string())?;
        let weights = path.with_file_name(&spec.weights);
        let size = bytes.len();
        self.execute(
            client,
            "brain_freeze",
            Command::Batch {
                label: format!("gel de « {rel} »"),
                commands: vec![
                    Command::WriteFile {
                        path: path.display().to_string(),
                        contents: Some(text.into_bytes()),
                    },
                    Command::WriteFile {
                        path: weights.display().to_string(),
                        contents: Some(bytes),
                    },
                ],
            },
        )?;
        self.forget_brain(&rel);
        let out = json!({ "path": rel, "weights": spec.weights, "weights_bytes": size, "precision": spec.precision });
        Ok((
            vec![json_text(&out)],
            format!("« {rel} » gelé ({size} octets de poids)"),
        ))
    }

    pub(crate) fn call_brain_train(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "brain_set_reward" => self.brain_set_reward(client, args),
            "brain_record_demo" => self.brain_record_demo(client, args),
            "brain_train" => self.brain_train(args),
            "brain_train_status" => self.brain_train_status(args),
            "brain_stop" => self.brain_stop(args),
            "brain_eval" => self.brain_eval(args),
            "brain_compare" => self.brain_compare(args),
            "brain_freeze" => self.brain_freeze(client, args),
            _ => return None,
        })
    }
}
