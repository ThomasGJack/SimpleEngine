//! Outils MCP des mini IA (phase 66) : `brain_create`, `brain_get`, `brain_set_senses`,
//! `brain_set_actions`, `brain_attach`, `brain_run`, `brain_status`.
//!
//! Les fichiers (`.sebrain` + `.sebrain.bin`) sont écrits par `Command::WriteFile` et le
//! composant `Brain` posé par `Command::SetComponent` : tout est annulable et journalisé.

use std::collections::BTreeSet;
use std::path::Path;

use se_brain::{
    Action, Activation, Brain, BrainLibrary, BrainSpec, BrainStats, Lod, NetKind, Network,
    Precision, SEBRAIN_VERSION, Sense, decide_now, default_weights_name, export_brain,
    install_brains, load_brain,
};
use se_command::{Command, EntityId};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Décisions renvoyées au plus par `brain_run`.
const MAX_RUN: usize = 50;

fn senses_schema() -> Value {
    json!({
        "type": "array",
        "description": "Sens (entrées), objets avec « kind » : target {target, scale} (3 entrées : direction x, z et distance), nav_distance {target, scale} (1, distance de marche sur le navmesh), nav_direction {target} (2, direction à suivre sur le navmesh), rays {count, range} (count, espace libre autour), nearby {radius, of: npcs|players} (3), var {name, scale} (1, valeur du composant BrainVars), clock {period_s} (2), bias (1). Une cible est un nom d'entité (Name) ou un point [x, y, z].",
        "items": { "type": "object", "properties": { "kind": { "type": "string", "enum": Sense::KINDS } }, "required": ["kind"] }
    })
}

fn actions_schema() -> Value {
    json!({
        "type": "array",
        "description": "Actions (sorties), objets avec « kind » : move_to {targets} (destination du NavAgent), speed {min, max} (vitesse du NavAgent), choice {name, options} (choix lu en Luau), flag {name}, value {name, min, max}.",
        "items": { "type": "object", "properties": { "kind": { "type": "string", "enum": Action::KINDS } }, "required": ["kind"] }
    })
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "brain_create",
            description: "Crée une mini IA Instinct (cerveau) : fichier `path` .sebrain (TOML lisible) + poids .sebrain.bin à côté, poids aléatoires reproductibles (`seed`). `senses` (entrées) et `actions` (sorties) obligatoires ; `hidden` tailles des couches cachées (défaut [32]), `kind` mlp|gru (gru = mémoire courte), `activation` tanh|relu, `precision` i8 (défaut, 4× plus petit) | f32, `rate_hz` décisions par seconde (défaut 20), `lod` {distance, rate_hz} pour ralentir loin des joueurs. `confirm: true` pour écraser. Renvoie le nombre d'entrées, de sorties et de paramètres. Annulable.",
            schema: object(
                json!({
                    "path": { "type": "string", "description": "ex. brains/porteur.sebrain" },
                    "name": { "type": "string" },
                    "senses": senses_schema(),
                    "actions": actions_schema(),
                    "hidden": { "type": "array", "items": { "type": "integer", "minimum": 1, "maximum": se_brain::MAX_LAYER } },
                    "kind": { "type": "string", "enum": ["mlp", "gru"] },
                    "activation": { "type": "string", "enum": ["tanh", "relu"] },
                    "precision": { "type": "string", "enum": ["i8", "f32"] },
                    "rate_hz": { "type": "number", "exclusiveMinimum": 0 },
                    "lod": { "type": "object", "properties": { "distance": { "type": "number" }, "rate_hz": { "type": "number" } } },
                    "seed": { "type": "integer", "minimum": 0 },
                    "confirm": { "type": "boolean" }
                }),
                &["path", "senses", "actions"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "brain_get",
            description: "Lit un cerveau `path` : description complète, plan des entrées (quel sens occupe quelles entrées) et des sorties, paramètres, taille des poids, entités qui l'utilisent. Erreur claire si le fichier est refusé (poids modifiés, forme incohérente). Lecture seule.",
            schema: object(json!({ "path": { "type": "string" } }), &["path"]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "brain_set_senses",
            description: "Remplace les sens (entrées) du cerveau `path`. Le nombre d'entrées change, donc les poids sont refaits (aléatoires, `seed`) : `confirm: true` obligatoire (ce qui a été appris est perdu). Annulable.",
            schema: object(
                json!({ "path": { "type": "string" }, "senses": senses_schema(), "seed": { "type": "integer", "minimum": 0 }, "confirm": { "type": "boolean" } }),
                &["path", "senses"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "brain_set_actions",
            description: "Remplace les actions (sorties) du cerveau `path`. Le nombre de sorties change, donc les poids sont refaits (aléatoires, `seed`) : `confirm: true` obligatoire. Annulable.",
            schema: object(
                json!({ "path": { "type": "string" }, "actions": actions_schema(), "seed": { "type": "integer", "minimum": 0 }, "confirm": { "type": "boolean" } }),
                &["path", "actions"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "brain_attach",
            description: "Donne le cerveau `path` aux entités `ids` (composant Brain ; elles décident ensuite à chaque tick, avec un NavAgent pour se déplacer). `enabled: false` pour le poser en pause. Le cerveau est vérifié avant. Annulable d'un undo.",
            schema: object(
                json!({
                    "ids": { "type": "array", "items": { "type": "integer", "minimum": 1 }, "minItems": 1 },
                    "path": { "type": "string" },
                    "enabled": { "type": "boolean" }
                }),
                &["ids", "path"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "brain_run",
            description: "Fait décider tout de suite les cerveaux des entités `ids` (toutes si absent, 50 au plus dans la réponse), sans rien modifier : renvoie pour chacune ce qu'elle perçoit (valeurs de chaque sens), les sorties brutes et la décision (destination, vitesse, choix). Pour comprendre ou déboguer un comportement. Lecture seule.",
            schema: object(
                json!({ "ids": { "type": "array", "items": { "type": "integer", "minimum": 1 } } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "brain_status",
            description: "État des mini IA Instinct : cerveaux actifs, décisions au dernier tick, en attente (fréquence, niveau de détail), durée du dernier pas (ms), erreurs (cerveau refusé, cible introuvable), cerveaux chargés. Lecture seule.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn parse<T: serde::de::DeserializeOwned>(
    args: &Map<String, Value>,
    name: &str,
    hint: &str,
) -> Result<Option<T>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => serde_json::from_value(v.clone())
            .map(Some)
            .map_err(|e| format!("argument « {name} » invalide : {e} ; {hint}")),
    }
}

fn senses_arg(args: &Map<String, Value>) -> Result<Vec<Sense>, String> {
    parse(
        args,
        "senses",
        &format!("sens possibles : {}", Sense::KINDS.join(", ")),
    )?
    .ok_or_else(|| {
        format!(
            "argument « senses » manquant ; sens possibles : {}",
            Sense::KINDS.join(", ")
        )
    })
}

fn actions_arg(args: &Map<String, Value>) -> Result<Vec<Action>, String> {
    parse(
        args,
        "actions",
        &format!("actions possibles : {}", Action::KINDS.join(", ")),
    )?
    .ok_or_else(|| {
        format!(
            "argument « actions » manquant ; actions possibles : {}",
            Action::KINDS.join(", ")
        )
    })
}

fn seed_arg(args: &Map<String, Value>) -> u64 {
    args.get("seed").and_then(Value::as_u64).unwrap_or(1)
}

/// Plan des entrées : `[{sense, from, to}]`.
fn input_layout(spec: &BrainSpec) -> Vec<Value> {
    let mut at = 0;
    spec.senses
        .iter()
        .map(|s| {
            let from = at;
            at += s.width();
            json!({ "sense": s.kind(), "target": s.target().map(se_brain::Target::label), "from": from, "to": at })
        })
        .collect()
}

fn output_layout(spec: &BrainSpec) -> Vec<Value> {
    let mut at = 0;
    spec.actions
        .iter()
        .map(|a| {
            let from = at;
            at += a.width();
            json!({ "action": a.output_name(), "from": from, "to": at })
        })
        .collect()
}

impl ToolContext<'_> {
    pub(crate) fn brain_install(&mut self) -> Result<(), String> {
        install_brains(self.engine, self.assets_root.to_path_buf()).map_err(|e| e.to_string())
    }

    pub(crate) fn forget_brain(&mut self, rel: &str) {
        if let Some(mut lib) = self.engine.world.get_resource_mut::<BrainLibrary>() {
            lib.forget(rel);
        }
    }

    /// Écrit les deux fichiers d'un cerveau (un seul `Command`, annulable).
    fn write_brain(
        &mut self,
        client: &str,
        tool: &str,
        rel: &str,
        mut spec: BrainSpec,
        seed: u64,
    ) -> Out {
        let path = safe_path(self.assets_root, rel, "sebrain")?;
        if spec.weights.is_empty() {
            spec.weights = default_weights_name(rel);
        }
        spec.validate().map_err(|e| e.to_string())?;
        let net = Network::random(&spec, seed);
        let (text, bytes) = export_brain(&mut spec, &net, rel).map_err(|e| e.to_string())?;
        let weights = path.with_file_name(&spec.weights);
        let params = net.param_count();
        let size = bytes.len();
        self.execute(
            client,
            tool,
            Command::Batch {
                label: format!("cerveau « {rel} »"),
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
        self.forget_brain(rel);
        let out = json!({
            "path": rel,
            "weights": spec.weights,
            "inputs": spec.inputs(),
            "outputs": spec.outputs(),
            "params": params,
            "weights_bytes": size,
            "input_layout": input_layout(&spec),
            "output_layout": output_layout(&spec),
            "hint": "Donner le cerveau à des PNJ : brain_attach {ids, path} (avec un NavAgent pour move_to / speed) ; voir ce qu'ils perçoivent et décident : brain_run.",
        });
        let summary =
            format!("cerveau « {rel} » écrit ({params} paramètres, {size} octets de poids)");
        Ok((vec![json_text(&out)], summary))
    }

    fn brain_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let path = safe_path(self.assets_root, &rel, "sebrain")?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "« {rel} » existe déjà : ajoutez « confirm: true » pour l'écraser (ses poids appris seraient perdus)"
            ));
        }
        let stem = Path::new(&rel).file_stem().map_or_else(
            || "cerveau".to_owned(),
            |s| s.to_string_lossy().into_owned(),
        );
        let spec = BrainSpec {
            version: SEBRAIN_VERSION,
            name: args
                .get("name")
                .and_then(Value::as_str)
                .map_or(stem, str::to_owned),
            kind: parse::<NetKind>(args, "kind", "mlp ou gru")?.unwrap_or_default(),
            hidden: parse::<Vec<usize>>(args, "hidden", "liste d'entiers, ex. [32, 32]")?
                .unwrap_or_else(|| vec![32]),
            activation: parse::<Activation>(args, "activation", "tanh ou relu")?
                .unwrap_or_default(),
            precision: parse::<Precision>(args, "precision", "i8 ou f32")?.unwrap_or_default(),
            rate_hz: args
                .get("rate_hz")
                .and_then(Value::as_f64)
                .map_or(20.0, |v| v as f32),
            lod: parse::<Lod>(args, "lod", "{distance, rate_hz}")?,
            weights: String::new(),
            weights_sha256: String::new(),
            senses: senses_arg(args)?,
            actions: actions_arg(args)?,
            training: None,
        };
        self.write_brain(client, "brain_create", &rel, spec, seed_arg(args))
    }

    pub(crate) fn read_spec(&self, rel: &str) -> Result<BrainSpec, String> {
        let path = safe_path(self.assets_root, rel, "sebrain")?;
        let text = std::fs::read_to_string(&path)
            .map_err(|e| format!("cerveau « {rel} » illisible : {e}"))?;
        BrainSpec::from_toml_str(&text, rel).map_err(|e| e.to_string())
    }

    fn brain_set(&mut self, client: &str, tool: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        let mut spec = self.read_spec(&rel)?;
        if !confirmed(args) {
            return Err(format!(
                "{tool} refait les poids de « {rel} » (ce qui a été appris est perdu) : ajoutez « confirm: true »"
            ));
        }
        if tool == "brain_set_senses" {
            spec.senses = senses_arg(args)?;
        } else {
            spec.actions = actions_arg(args)?;
        }
        self.write_brain(client, tool, &rel, spec, seed_arg(args))
    }

    fn brain_get(&mut self, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?;
        safe_path(self.assets_root, rel, "sebrain")?;
        let brain = load_brain(self.assets_root, rel).map_err(|e| e.to_string())?;
        let mut users: Vec<u64> = {
            let world = &mut self.engine.world;
            let mut q = world.query::<(&EntityId, &Brain)>();
            q.iter(world)
                .filter(|(_, b)| b.brain == rel)
                .map(|(i, _)| i.0)
                .collect()
        };
        users.sort_unstable();
        let out = json!({
            "path": rel,
            "spec": serde_json::to_value(&brain.spec).map_err(|e| e.to_string())?,
            "inputs": brain.spec.inputs(),
            "outputs": brain.spec.outputs(),
            "input_layout": input_layout(&brain.spec),
            "output_layout": output_layout(&brain.spec),
            "params": brain.net.param_count(),
            "memory_size": brain.net.memory_size(),
            "used_by": users,
        });
        Ok((vec![json_text(&out)], format!("cerveau « {rel} » lu")))
    }

    fn brain_attach(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let rel = arg_str(args, "path")?.to_owned();
        safe_path(self.assets_root, &rel, "sebrain")?;
        load_brain(self.assets_root, &rel).map_err(|e| e.to_string())?;
        self.brain_install()?;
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
            return Err(
                "argument « ids » manquant (liste d'identifiants d'entités ≥ 1)".to_owned(),
            );
        }
        let mut brain = Brain::new(rel.clone());
        brain.enabled = args.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        let value = serde_json::to_value(&brain).map_err(|e| e.to_string())?;
        let commands = ids
            .iter()
            .map(|id| Command::SetComponent {
                id: EntityId(*id),
                name: "Brain".to_owned(),
                value: value.clone(),
            })
            .collect();
        self.execute(
            client,
            "brain_attach",
            Command::Batch {
                label: format!("cerveau « {rel} » sur {} entités", ids.len()),
                commands,
            },
        )?;
        self.forget_brain(&rel);
        let summary = format!("cerveau « {rel} » donné à {} entités", ids.len());
        Ok((
            vec![json_text(&json!({ "path": rel, "ids": ids }))],
            summary,
        ))
    }

    fn brain_run(&mut self, args: &Map<String, Value>) -> Out {
        self.brain_install()?;
        let ids: Option<BTreeSet<EntityId>> = args
            .get("ids")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).map(EntityId).collect());
        let decisions = decide_now(&mut self.engine.world, ids.as_ref());
        let errors = self
            .engine
            .world
            .get_resource::<BrainStats>()
            .map(|s| s.errors.clone())
            .unwrap_or_default();
        if decisions.is_empty() {
            return Err(format!(
                "aucune entité avec un cerveau actif{} ; donnez-en un avec brain_attach{}",
                ids.map_or(String::new(), |i| format!(
                    " parmi {:?}",
                    i.iter().map(|x| x.0).collect::<Vec<_>>()
                )),
                if errors.is_empty() {
                    String::new()
                } else {
                    format!(" (erreurs : {})", errors.join(" ; "))
                }
            ));
        }
        let total = decisions.len();
        let list: Vec<Value> = decisions
            .iter()
            .take(MAX_RUN)
            .map(|d| {
                let mut at = 0;
                let senses: Vec<Value> = d
                    .brain
                    .spec
                    .senses
                    .iter()
                    .map(|s| {
                        let v = &d.inputs[at..at + s.width()];
                        at += s.width();
                        json!({ "sense": s.kind(), "target": s.target().map(se_brain::Target::label), "values": v })
                    })
                    .collect();
                let o = d.output();
                json!({
                    "id": d.id.0,
                    "brain": d.brain.path,
                    "senses": senses,
                    "outputs": d.outputs,
                    "choices": o.choices,
                    "values": o.values,
                    "destination": d.destination.map(|v| v.to_array()),
                })
            })
            .collect();
        let out = json!({ "decisions": list, "total": total, "errors": errors });
        Ok((
            vec![json_text(&out)],
            format!("{total} décisions calculées (rien n'a été modifié)"),
        ))
    }

    fn brain_status(&mut self) -> Out {
        self.brain_install()?;
        let world = &self.engine.world;
        let stats = world
            .get_resource::<BrainStats>()
            .cloned()
            .unwrap_or_default();
        let (loaded, failed) =
            world
                .get_resource::<BrainLibrary>()
                .map_or_else(Default::default, |l| {
                    (
                        l.paths().map(str::to_owned).collect::<Vec<_>>(),
                        l.failures().clone(),
                    )
                });
        let out = json!({ "stats": stats, "loaded": loaded, "refused": failed });
        Ok((
            vec![json_text(&out)],
            format!("{} cerveaux actifs", stats.brains),
        ))
    }

    pub(crate) fn call_brain(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "brain_create" => self.brain_create(client, args),
            "brain_get" => self.brain_get(args),
            "brain_set_senses" | "brain_set_actions" => self.brain_set(client, tool, args),
            "brain_attach" => self.brain_attach(client, args),
            "brain_run" => self.brain_run(args),
            "brain_status" => self.brain_status(),
            _ => return None,
        })
    }
}
