//! Outils MCP de l'animation avancée (phase 31) : graphes `.seanimgraph`, paramètres,
//! émotes, ragdoll, IK des pieds, interactions à deux, retargeting ; ragdoll actif
//! (phase 33 bis) : `ragdoll_push`, `ragdoll_trip`, `ragdoll_settings`, `ragdoll_state` ;
//! Allure, motion matching (phase 79) : `allure_move`, `allure_state`, `allure_database`.
//!
//! Toute modification passe par `Command` (annulable, journal IA) : `WriteFile` pour les
//! graphes, `SetComponent` pour les composants.

use bevy_ecs::entity::Entity;
use se_anim::{
    ActiveRagdoll, Allure, AnimAssets, AnimGraph, AnimGraphAsset, BoneMap, Emote, FootIk,
    Interaction, MotionDbCache, Ragdoll, entity_joint_positions,
};
use se_command::{Command, EntityId, assign_ids, entity_by_id};
use se_ecs::Model3d;
use serde_json::{Map, Value, json};

use crate::ToolHints;
use crate::bridge::ToolContent;
use crate::config::Permission;
use crate::dispatch::{Out, ToolContext, arg_str, confirmed, json_text, safe_path};
use crate::tools::{ToolDef, object};

fn id_prop(what: &str) -> Value {
    json!({ "type": "integer", "minimum": 1, "description": what })
}

/// Définitions des outils d'animation.
#[must_use]
pub fn anim_tool_defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes};
    vec![
        ToolDef {
            name: "anim_graph_create",
            description: "Crée un graphe d'animation .seanimgraph (machine à états) depuis le modèle « locomotion » : paramètre float « vitesse » (blend 1D repos → marche → course), float « dir_x »/« dir_y » (blend 2D), trigger « saluer ». À modifier ensuite avec anim_graph_set. Annulable.",
            schema: object(
                json!({ "path": { "type": "string", "description": "Chemin .seanimgraph relatif aux assets (ex. anim/joueur.seanimgraph)" },
                        "confirm": { "type": "boolean", "description": "true pour écraser un fichier existant" } }),
                &["path"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "anim_graph_set",
            description: "Écrit un graphe .seanimgraph complet après validation : {version: 1, parameters: {nom: {kind: float|bool|trigger, default}}, entry, states: {nom: {motion: {clip: {name, looping}} | {blend1d: {parameter, children: [{clip, at}]}} | {blend2d: {parameters: [x, y], children: [{clip, at: [x, y]}]}}, speed}}, transitions: [{from (ou \"*\"), to, conditions: [{parameter, op: true|false|>|<|>=|<=, value}], duration, exit_time}]}. Clip « chemin.glb#clip » = clip d'un autre modèle reciblé (Mixamo). Rechargé à chaud. Annulable.",
            schema: object(
                json!({ "path": { "type": "string" },
                        "graph": { "type": "object", "description": "Contenu du graphe" },
                        "model": { "type": "string", "description": "Facultatif : .glb dont les clips sont vérifiés" },
                        "confirm": { "type": "boolean" } }),
                &["path", "graph"],
            ),
            permission: Scenes,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "anim_inspect",
            description: "État d'animation d'une entité : graphe (état, paramètres, fondu), émote, interaction, IK des pieds (appuis, bassin), ragdoll, et position monde de chaque os (vérification après step).",
            schema: object(json!({ "id": id_prop("Entité avec Model3d") }), &["id"]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "anim_set_param",
            description: "Règle un paramètre du graphe d'animation d'une entité (float, bool 0/1, trigger 1 = déclencher). Ajoute le composant AnimGraph avec « graph » si l'entité n'en a pas. Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité"), "name": { "type": "string" }, "value": { "type": "number" },
                        "graph": { "type": "string", "description": "Chemin .seanimgraph si l'entité n'a pas encore d'AnimGraph" } }),
                &["id", "name", "value"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "anim_play_emote",
            description: "Joue une émote (clip ponctuel par-dessus l'animation, fondu d'entrée/sortie, retirée à la fin). Un clip .seclip qui porte un déplacement avance le personnage ; ses événements (hit…) arrivent à leur instant exact (voir anim_events). « mask » : os racines de la couche (ex. [\"torse\"] = haut du corps). Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité"), "clip": { "type": "string" },
                        "mask": { "type": "array", "items": { "type": "string" } },
                        "speed": { "type": "number" } }),
                &["id", "clip"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "anim_events",
            description: "Derniers événements d'animation arrivés en jeu (phase 125) : numéro `seq`, tick, entité, nom, clip, instant exact dans le clip, position et lacet du personnage à cet instant, données ; et les blessures (`wounds`) des événements `hit` : attaquant, cible, dégâts, vie restante. Filtres `id`, `name`, `since` (numéro déjà lu), `limit` (défaut 20).",
            schema: object(
                json!({ "id": id_prop("Entité"), "name": { "type": "string" },
                        "since": { "type": "integer", "minimum": 0 },
                        "limit": { "type": "integer", "minimum": 1, "maximum": 200 } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "anim_memory",
            description: "Mémoire des clips d'animation (phase 126) : clips connus et en mémoire, taille compressée et taille sans compression, plus grand écart de pose mesuré (mm), budget. Les clips sont lus au premier usage ; au-delà du budget, ceux qui ne sont plus joués rendent leur mémoire. « model » : détail clip par clip d'un modèle .glb. « budget_mb » : change le budget jusqu'à l'arrêt du moteur (défaut 64, 24 sur téléphone).",
            schema: object(
                json!({ "model": { "type": "string", "description": "Modèle .glb, ex. models/personnage.glb" },
                        "budget_mb": { "type": "number", "minimum": 1, "maximum": 4096 } }),
                &[],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "anim_ragdoll",
            description: "Active (ou coupe) le ragdoll d'une entité : chute physique déterministe des os depuis la pose actuelle, « impulse » = vitesse initiale [x, y, z] en m/s. Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité"), "active": { "type": "boolean" },
                        "impulse": { "type": "array", "items": { "type": "number" } } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "ragdoll_push",
            description: "Pousse un personnage (ragdoll actif, façon GTA 4) : « velocity » = vitesse donnée [x, y, z] en m/s, « bone » = os touché (vide = tout le corps). Poussée légère : il titube et se rattrape en quelques pas ; forte : il tombe, se protège avec les mains puis se relève. Décidé au serveur, répliqué. Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité"),
                        "velocity": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "bone": { "type": "string" } }),
                &["id", "velocity"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "ragdoll_trip",
            description: "Fait trébucher un personnage (croc-en-jambe) : pieds balayés dans le sens « direction » [x, y, z] (m/s), haut du corps vers l'arrière. Il tombe, se protège puis se relève. Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité"),
                        "direction": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 } }),
                &["id", "direction"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "ragdoll_settings",
            description: "Règle le ragdoll actif d'un personnage (l'ajoute s'il manque) : « strength » tonus (0 pantin, 1 normal, 2 solide), « fall_lean » penché max avant chute (m), « protect » réflexe des mains, « down_time » temps au sol avant relevé (s), « mass » masse du corps (kg, 75 par défaut ; chaque membre en prend sa part anatomique, une armure ou un enfant se règlent ici). Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité"), "strength": { "type": "number", "minimum": 0 },
                        "fall_lean": { "type": "number", "minimum": 0 }, "protect": { "type": "boolean" },
                        "down_time": { "type": "number", "minimum": 0 },
                        "mass": { "type": "number", "minimum": 5, "maximum": 500 } }),
                &["id"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "ragdoll_state",
            description: "État du ragdoll actif d'un personnage : standing / stumbling / falling / down / getting_up, temps dans l'état, nombre de chutes, poids de la physique, réglages.",
            schema: object(json!({ "id": id_prop("Entité") }), &["id"]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "allure_move",
            description: "Allure (motion matching) : donne à un personnage la vitesse voulue « velocity » [x, y, z] (m/s, monde ; [0,0,0] = s'arrêter) et, en option, l'orientation « facing » (lacet en degrés), « strafe » (se déplacer sans tourner), « drive_root » (true : Allure déplace le personnage par son pied d'appui, PNJ ; false : le jeu le déplace, joueurs). Ajoute le composant s'il manque. Le serveur cherche la meilleure pose de la base de mouvements (marche, course, arrêt, virage sans glisser), répliquée à l'identique chez tous les clients. Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité avec Model3d à squelette"),
                        "velocity": { "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 },
                        "facing": { "type": ["number", "null"], "description": "Lacet voulu en degrés (null : regarde où il va)" },
                        "strafe": { "type": "boolean" }, "drive_root": { "type": "boolean" },
                        "turn_rate": { "type": "number", "minimum": 0, "description": "Degrés par seconde (défaut 360)" },
                        "clips": { "type": "array", "items": { "type": "string" }, "description": "Clips de la base (défaut : repos, marche, course, recul présents)" } }),
                &["id", "velocity"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "allure_state",
            description: "État d'Allure d'un personnage : vitesse voulue, clip courant et temps, clip quitté et poids du fondu, nombre de transitions, coût de la dernière recherche, pieds épinglés au sol, position et lacet.",
            schema: object(json!({ "id": id_prop("Entité") }), &["id"]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "allure_database",
            description: "Base de mouvements d'Allure pour un modèle .glb : clips retenus (durée, vitesse propre déduite du pied d'appui), nombre de poses (30 par seconde), caractéristiques comparées (trajectoire à 0,2/0,4/0,6 s, pieds, vitesses des pieds et du bassin).",
            schema: object(
                json!({ "model": { "type": "string", "description": "Ex. models/personnage.glb" },
                        "clips": { "type": "array", "items": { "type": "string" } } }),
                &["model"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "anim_foot_ik",
            description: "Active ou coupe l'IK des pieds d'une entité (pieds posés sur le sol réel, bassin abaissé, pieds plantés sans glissement). Annulable.",
            schema: object(
                json!({ "id": id_prop("Entité"), "enabled": { "type": "boolean" } }),
                &["id", "enabled"],
            ),
            permission: Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "anim_start_interaction",
            description: "Démarre une interaction à deux décidée par le serveur (défaut : poignée de main) : les deux personnages sont placés face à face, jouent le même clip au même tick (répliqué), mains amenées au point de prise par IK, puis libérés. Annulable.",
            schema: object(
                json!({ "a": id_prop("Premier personnage"), "b": id_prop("Second personnage"),
                        "clip": { "type": "string", "description": "Défaut : poignee_de_main" },
                        "duration": { "type": "number" }, "distance": { "type": "number" } }),
                &["a", "b"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "anim_retarget",
            description: "Correspondance d'os entre un modèle source (ex. export Mixamo « mixamorig:* ») et un modèle cible : paires, os non reliés, inversion gauche/droite, échelle. Les clips source s'utilisent ensuite sous le nom « source.glb#clip » (Emote, graphe).",
            schema: object(
                json!({ "source": { "type": "string" }, "target": { "type": "string" } }),
                &["source", "target"],
            ),
            permission: Read,
            hints: ToolHints::READ,
        },
    ]
}

fn arg_id_of(args: &Map<String, Value>, name: &str) -> Result<EntityId, String> {
    args.get(name)
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| format!("argument « {name} » manquant ou invalide (entier ≥ 1 attendu)"))
}

fn to_value<T: serde::Serialize>(value: &T) -> Result<Value, String> {
    serde_json::to_value(value).map_err(|e| e.to_string())
}

impl ToolContext<'_> {
    /// Outils d'animation ; `None` si `tool` n'en est pas un.
    pub(crate) fn call_anim(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "anim_graph_create" => self.anim_graph_write(client, tool, args, true),
            "anim_graph_set" => self.anim_graph_write(client, tool, args, false),
            "anim_inspect" => self.anim_inspect(args),
            "anim_set_param" => self.anim_set_param(client, args),
            "anim_play_emote" => self.anim_play_emote(client, args),
            "anim_events" => self.anim_events(args),
            "anim_memory" => self.anim_memory(args),
            "anim_ragdoll" => self.anim_ragdoll(client, args),
            "anim_foot_ik" => self.anim_foot_ik(client, args),
            "anim_start_interaction" => self.anim_start_interaction(client, args),
            "anim_retarget" => self.anim_retarget(args),
            "ragdoll_push" | "ragdoll_trip" | "ragdoll_settings" => {
                self.ragdoll_write(client, tool, args)
            }
            "ragdoll_state" => self.ragdoll_state(args),
            "allure_move" => self.allure_move(client, args),
            "allure_state" => self.allure_state(args),
            "allure_database" => self.allure_database(args),
            _ => return None,
        })
    }

    /// Cache temporaire sur le dossier d'assets : relit les fichiers (graphe tout juste
    /// écrit, modèle réexporté).
    pub(crate) fn anim_assets(&self) -> AnimAssets {
        AnimAssets::new(self.assets_root)
    }

    pub(crate) fn anim_entity(&mut self, id: EntityId) -> Result<(Entity, String), String> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        if !self.engine.registry.contains("AnimGraph") {
            return Err(
                "animation avancée non installée dans ce moteur (se_anim::install_anim)".into(),
            );
        }
        let world = &mut self.engine.world;
        let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
        let model = world
            .get::<Model3d>(entity)
            .map(|m| m.model.clone())
            .ok_or_else(|| format!("l'entité {id} n'a pas de Model3d (modèle .glb à squelette)"))?;
        Ok((entity, model))
    }

    pub(crate) fn set_component_cmd(
        &mut self,
        client: &str,
        tool: &str,
        id: EntityId,
        name: &str,
        value: Value,
    ) -> Result<Value, String> {
        self.execute(
            client,
            tool,
            Command::SetComponent {
                id,
                name: name.to_owned(),
                value,
            },
        )
    }

    fn anim_memory(&mut self, args: &Map<String, Value>) -> Out {
        const MEGA: f64 = 1024.0 * 1024.0;
        if let Some(mb) = args.get("budget_mb").and_then(Value::as_f64) {
            if !(1.0..=4096.0).contains(&mb) {
                return Err(format!("budget_mb = {mb} : attendu entre 1 et 4096 (Mo)"));
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            se_anim::set_clip_budget((mb * MEGA) as u64);
        }
        let clips = match args.get("model").and_then(Value::as_str) {
            Some(model) => {
                let skeleton = self
                    .anim_assets()
                    .skeleton(model)
                    .map_err(|e| e.to_string())?;
                let list: Vec<Value> = skeleton
                    .clips
                    .iter()
                    .map(|c| {
                        let u = c.keys.usage();
                        json!({ "name": c.name, "duration": c.duration, "loaded": u.loaded,
                                "bytes": u.bytes, "uncompressed_bytes": u.raw_bytes,
                                "error_mm": u.error * 1000.0 })
                    })
                    .collect();
                Some(list)
            }
            None => None,
        };
        let m = se_anim::clip_memory();
        let ratio = (m.bytes > 0).then(|| m.raw_bytes as f64 / m.bytes as f64);
        let text = json_text(
            &json!({ "clips": m.clips, "loaded": m.loaded, "bytes": m.bytes,
                     "uncompressed_bytes": m.raw_bytes, "ratio": ratio,
                     "worst_error_mm": m.worst_error * 1000.0,
                     "budget_mb": m.budget as f64 / MEGA,
                     "loads": m.loads, "unloads": m.unloads, "model_clips": clips }),
        );
        let summary = format!(
            "{} clip(s) en mémoire sur {}, {:.1} Ko",
            m.loaded,
            m.clips,
            m.bytes as f64 / 1024.0
        );
        Ok((vec![text], summary))
    }

    fn anim_graph_write(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
        template: bool,
    ) -> Out {
        let rel = arg_str(args, "path")?;
        let path = safe_path(self.assets_root, rel, se_anim::GRAPH_EXTENSION)?;
        if path.exists() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {rel} » existe déjà. Rappelez {tool} avec \"confirm\": true pour l'écraser"
            ));
        }
        let graph = if template {
            AnimGraphAsset::locomotion_template()
        } else {
            let value = args
                .get("graph")
                .cloned()
                .ok_or("argument « graph » manquant (objet .seanimgraph attendu)")?;
            AnimGraphAsset::from_json(&value.to_string())?
        };
        let mut warnings = Vec::new();
        if let Some(model) = args.get("model").and_then(Value::as_str) {
            let assets = self.anim_assets();
            for clip in graph.clips() {
                if let Err(e) = assets.clip(model, clip) {
                    warnings.push(e.to_string());
                }
            }
        }
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(graph.to_json().into_bytes()),
            },
        )?;
        let summary = format!("graphe « {rel} » écrit ({} états)", graph.states.len());
        let out = json!({
            "path": rel,
            "states": graph.states.keys().collect::<Vec<_>>(),
            "parameters": graph.parameters,
            "clips": graph.clips(),
            "warnings": warnings,
            "hint": "Attacher : set_component AnimGraph {\"graph\": chemin} sur une entité Model3d, puis anim_set_param.",
        });
        Ok((vec![json_text(&out)], summary))
    }

    fn anim_inspect(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let (entity, model) = self.anim_entity(id)?;
        let world = &self.engine.world;
        let joints: Option<Map<String, Value>> = if world.contains_resource::<AnimAssets>() {
            entity_joint_positions(world, entity).map(|j| {
                j.into_iter()
                    .map(|(n, p)| (n, json!([p.x, p.y, p.z])))
                    .collect()
            })
        } else {
            None
        };
        let assets = self.anim_assets();
        let clips: Vec<String> = assets
            .skeleton(&model)
            .map(|s| s.clip_names().into_iter().map(str::to_owned).collect())
            .unwrap_or_default();
        let out = json!({
            "id": id.0,
            "model": model,
            "clips": clips,
            "graph": world.get::<AnimGraph>(entity).map(to_value).transpose()?,
            "emote": world.get::<Emote>(entity).map(to_value).transpose()?,
            "interaction": world.get::<Interaction>(entity).map(to_value).transpose()?,
            "foot_ik": world.get::<FootIk>(entity).map(to_value).transpose()?,
            "ragdoll_active": world.get::<Ragdoll>(entity).map(|r| r.active),
            "joints_world": joints,
        });
        Ok((
            vec![json_text(&out)],
            format!("animation de l'entité {id} lue"),
        ))
    }

    fn anim_set_param(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let name = arg_str(args, "name")?;
        let value = args
            .get("value")
            .and_then(Value::as_f64)
            .ok_or("argument « value » manquant (nombre attendu)")? as f32;
        let (entity, _) = self.anim_entity(id)?;
        let current = self.engine.world.get::<AnimGraph>(entity).cloned();
        let mut graph = match (current, args.get("graph").and_then(Value::as_str)) {
            (Some(g), Some(path)) if g.graph == path => g,
            (_, Some(path)) => AnimGraph::new(path),
            (Some(g), None) => g,
            (None, None) => {
                return Err(format!(
                    "l'entité {id} n'a pas d'AnimGraph ; passer « graph » (chemin .seanimgraph) pour l'ajouter"
                ));
            }
        };
        let asset = self
            .anim_assets()
            .graph(&graph.graph)
            .map_err(|e| e.to_string())?;
        if !asset.parameters.contains_key(name) {
            return Err(format!(
                "paramètre « {name} » inconnu dans « {} » ; paramètres : {}",
                graph.graph,
                asset
                    .parameters
                    .keys()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        graph.params.insert(name.to_owned(), value);
        self.set_component_cmd(client, "anim_set_param", id, "AnimGraph", to_value(&graph)?)?;
        let summary = format!("entité {id} : {name} = {value}");
        Ok((
            vec![json_text(
                &json!({ "summary": summary, "params": graph.params }),
            )],
            summary,
        ))
    }

    fn anim_play_emote(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let clip = arg_str(args, "clip")?;
        let (_, model) = self.anim_entity(id)?;
        let assets = self.anim_assets();
        let found = assets.clip(&model, clip).map_err(|e| e.to_string())?;
        let mut emote = Emote::new(clip);
        if let Some(mask) = args.get("mask").and_then(Value::as_array) {
            emote.mask = mask
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
            let skeleton = assets.skeleton(&model).map_err(|e| e.to_string())?;
            se_anim::BoneMask::from_roots(&skeleton, &emote.mask, &model)
                .map_err(|e| e.to_string())?;
        }
        if let Some(speed) = args.get("speed").and_then(Value::as_f64) {
            emote.speed = speed as f32;
        }
        self.set_component_cmd(client, "anim_play_emote", id, "Emote", to_value(&emote)?)?;
        let summary = format!(
            "entité {id} : émote « {clip} » ({:.2} s)",
            found.duration / emote.speed.max(1e-3)
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn anim_events(&self, args: &Map<String, Value>) -> Out {
        let id = args.get("id").and_then(Value::as_u64);
        let name = args.get("name").and_then(Value::as_str);
        let since = args.get("since").and_then(Value::as_u64).unwrap_or(0);
        let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
        let world = &self.engine.world;
        let journal = world
            .get_resource::<se_anim::AnimEvents>()
            .ok_or("animation non installée dans ce monde")?;
        let last = journal.last_seq();
        let events: Vec<_> = journal.since(since).collect();
        let first = last + 1 - events.len() as u64;
        let mut found: Vec<Value> = events
            .into_iter()
            .zip(first..)
            .filter(|(e, _)| id.is_none_or(|id| e.entity.0 == id))
            .filter(|(e, _)| name.is_none_or(|n| e.event == n))
            .map(|(e, seq)| {
                let mut v = serde_json::to_value(e).unwrap_or_default();
                v["seq"] = json!(seq);
                v
            })
            .collect();
        found.drain(..found.len().saturating_sub(limit));
        let wounds: Vec<_> = world
            .get_resource::<se_combat::MeleeHits>()
            .map(|m| {
                let mut wounds: Vec<_> = m
                    .recent
                    .iter()
                    .filter(|w| id.is_none_or(|id| w.attacker.0 == id || w.target.0 == id))
                    .cloned()
                    .collect();
                wounds.drain(..wounds.len().saturating_sub(limit));
                wounds
            })
            .unwrap_or_default();
        let summary = format!("{} événement(s), {} blessure(s)", found.len(), wounds.len());
        let value = json!({ "last_seq": last, "events": found, "wounds": wounds });
        Ok((vec![ToolContent::Text(value.to_string())], summary))
    }

    fn anim_ragdoll(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        self.anim_entity(id)?;
        let active = args.get("active").and_then(Value::as_bool).unwrap_or(true);
        let mut impulse = [0.0_f32; 3];
        if let Some(v) = args.get("impulse").and_then(Value::as_array) {
            for (slot, x) in impulse.iter_mut().zip(v) {
                *slot = x.as_f64().unwrap_or(0.0) as f32;
            }
        }
        let rag = Ragdoll {
            active,
            ..Ragdoll::with_impulse(impulse)
        };
        self.set_component_cmd(client, "anim_ragdoll", id, "Ragdoll", to_value(&rag)?)?;
        let summary = format!(
            "entité {id} : ragdoll {}",
            if active { "activé" } else { "coupé" }
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn ragdoll_current(&mut self, id: EntityId) -> Result<Option<ActiveRagdoll>, String> {
        let (entity, _) = self.anim_entity(id)?;
        if !self.engine.registry.contains("ActiveRagdoll") {
            return Err("ragdoll actif non installé dans ce moteur (se_anim::install_anim)".into());
        }
        Ok(self.engine.world.get::<ActiveRagdoll>(entity).cloned())
    }

    fn ragdoll_write(&mut self, client: &str, tool: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let mut rag = self.ragdoll_current(id)?.unwrap_or_default();
        let vec3 = |name: &str| -> Result<[f32; 3], String> {
            let v = args
                .get(name)
                .and_then(Value::as_array)
                .filter(|v| v.len() == 3)
                .ok_or_else(|| {
                    format!("argument « {name} » manquant : tableau [x, y, z] en m/s")
                })?;
            let mut out = [0.0_f32; 3];
            for (slot, x) in out.iter_mut().zip(v) {
                *slot = x
                    .as_f64()
                    .ok_or_else(|| format!("« {name} » : nombres attendus"))?
                    as f32;
            }
            Ok(out)
        };
        let summary = match tool {
            "ragdoll_push" => {
                rag.push = vec3("velocity")?;
                rag.push_bone = args
                    .get("bone")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let speed = glam::Vec3::from(rag.push).length();
                format!(
                    "entité {id} poussée à {speed:.2} m/s (état actuel : {})",
                    rag.state.name()
                )
            }
            "ragdoll_trip" => {
                rag.trip = vec3("direction")?;
                format!(
                    "entité {id} : croc-en-jambe (état actuel : {})",
                    rag.state.name()
                )
            }
            _ => {
                let num = |name: &str| args.get(name).and_then(Value::as_f64).map(|x| x as f32);
                if let Some(x) = num("strength") {
                    rag.strength = x.max(0.0);
                }
                if let Some(x) = num("fall_lean") {
                    rag.fall_lean = x.max(0.0);
                }
                if let Some(x) = num("down_time") {
                    rag.down_time = x.max(0.0);
                }
                if let Some(b) = args.get("protect").and_then(Value::as_bool) {
                    rag.protect = b;
                }
                if let Some(x) = num("mass") {
                    rag.mass = x;
                }
                format!(
                    "entité {id} : {} kg, tonus {}, penché max {} m, protection {}, au sol {} s",
                    rag.mass, rag.strength, rag.fall_lean, rag.protect, rag.down_time
                )
            }
        };
        self.set_component_cmd(client, tool, id, "ActiveRagdoll", to_value(&rag)?)?;
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn ragdoll_state(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let Some(rag) = self.ragdoll_current(id)? else {
            return Err(format!(
                "l'entité {id} n'a pas de ragdoll actif ; l'ajouter avec ragdoll_settings"
            ));
        };
        let value = json!({
            "state": rag.state.name(),
            "timer": rag.timer,
            "falls": rag.falls,
            "physics_weight": rag.physics_weight,
            "mass": rag.mass,
            "strength": rag.strength,
            "fall_lean": rag.fall_lean,
            "protect": rag.protect,
            "down_time": rag.down_time,
        });
        let summary = format!(
            "entité {id} : {} depuis {:.2} s, {} chute(s)",
            rag.state.name(),
            rag.timer,
            rag.falls
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn allure_current(&mut self, id: EntityId) -> Result<(Entity, Option<Allure>), String> {
        let (entity, _) = self.anim_entity(id)?;
        if !self.engine.registry.contains("Allure") {
            return Err("Allure non installé dans ce moteur (se_anim::install_anim)".into());
        }
        Ok((entity, self.engine.world.get::<Allure>(entity).cloned()))
    }

    fn allure_move(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let (_, current) = self.allure_current(id)?;
        let mut allure = current.unwrap_or_default();
        let v = args
            .get("velocity")
            .and_then(Value::as_array)
            .filter(|v| v.len() == 3)
            .ok_or("argument « velocity » manquant : tableau [x, y, z] en m/s")?;
        for (slot, x) in allure.velocity.iter_mut().zip(v) {
            *slot = x.as_f64().ok_or("« velocity » : nombres attendus")? as f32;
        }
        match args.get("facing") {
            Some(Value::Null) => allure.facing = None,
            Some(x) => {
                allure.facing =
                    Some(x.as_f64().ok_or("« facing » : nombre (degrés) ou null")? as f32);
            }
            None => {}
        }
        if let Some(b) = args.get("strafe").and_then(Value::as_bool) {
            allure.strafe = b;
        }
        if let Some(b) = args.get("drive_root").and_then(Value::as_bool) {
            allure.drive_root = b;
        }
        if let Some(x) = args.get("turn_rate").and_then(Value::as_f64) {
            allure.turn_rate = (x as f32).max(0.0);
        }
        if let Some(list) = args.get("clips").and_then(Value::as_array) {
            allure.clips = list
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect();
        }
        let speed = glam::Vec3::from(allure.velocity).length();
        self.set_component_cmd(client, "allure_move", id, "Allure", to_value(&allure)?)?;
        let summary = if speed < 0.01 {
            format!(
                "entité {id} : arrêt demandé (clip actuel : {})",
                allure.current_clip()
            )
        } else {
            format!(
                "entité {id} : vitesse voulue {speed:.2} m/s (clip actuel : {})",
                allure.current_clip()
            )
        };
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn allure_state(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let (entity, current) = self.allure_current(id)?;
        let Some(a) = current else {
            return Err(format!(
                "l'entité {id} n'a pas d'Allure ; l'ajouter avec allure_move"
            ));
        };
        let t = self
            .engine
            .world
            .get::<se_ecs::Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        let tick = a.display_tick;
        let time = a.track.current.as_ref().map(|p| p.time_at(tick, a.tick_dt));
        let value = json!({
            "velocity": a.velocity,
            "facing": a.facing,
            "strafe": a.strafe,
            "drive_root": a.drive_root,
            "clip": a.current_clip(),
            "time": time,
            "rate": a.track.current.as_ref().map(|p| p.rate),
            "previous": a.track.previous.as_ref().map(|p| p.clip.clone()),
            "blend_weight": a.blend_weight(&a.track, tick),
            "transitions": a.track.transitions,
            "cost": a.cost,
            "locked_feet": a.locks,
            "position": t.translation.to_array(),
            "yaw": t.rotation.y,
        });
        let summary = format!(
            "entité {id} : clip « {} », {} transition(s), lacet {:.1}°",
            a.current_clip(),
            a.track.transitions,
            t.rotation.y
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn allure_database(&mut self, args: &Map<String, Value>) -> Out {
        let model = arg_str(args, "model")?;
        let clips: Vec<String> = args
            .get("clips")
            .and_then(Value::as_array)
            .map(|l| {
                l.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let db = MotionDbCache::default()
            .get(&self.anim_assets(), model, &clips)
            .map_err(|e| e.to_string())?;
        let list: Vec<Value> = db
            .clips
            .iter()
            .map(|c| {
                json!({ "name": c.name, "duration": c.duration,
                        "velocity": c.velocity.to_array(), "speed": c.velocity.length() })
            })
            .collect();
        let value = json!({
            "model": db.model,
            "clips": list,
            "frames": db.frames.len(),
            "features": se_anim::allure::FEATURES,
            "trajectory_times": se_anim::allure::TRAJECTORY_TIMES,
            "contact_height": db.contact_height,
        });
        let summary = format!(
            "{} : {} clips, {} poses",
            db.model,
            db.clips.len(),
            db.frames.len()
        );
        Ok((vec![json_text(&value)], summary))
    }

    fn anim_foot_ik(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id = arg_id_of(args, "id")?;
        let (entity, _) = self.anim_entity(id)?;
        let enabled = args
            .get("enabled")
            .and_then(Value::as_bool)
            .ok_or("argument « enabled » manquant (booléen attendu)")?;
        let mut fik = self
            .engine
            .world
            .get::<FootIk>(entity)
            .cloned()
            .unwrap_or_default();
        fik.enabled = enabled;
        self.set_component_cmd(client, "anim_foot_ik", id, "FootIk", to_value(&fik)?)?;
        let summary = format!(
            "entité {id} : IK des pieds {}",
            if enabled { "activée" } else { "coupée" }
        );
        Ok((vec![ToolContent::Text(summary.clone())], summary))
    }

    fn anim_start_interaction(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let a = arg_id_of(args, "a")?;
        let b = arg_id_of(args, "b")?;
        if a == b {
            return Err("« a » et « b » doivent être deux entités différentes".into());
        }
        let (_, model_a) = self.anim_entity(a)?;
        self.anim_entity(b)?;
        let make = |partner: EntityId| {
            let mut i = Interaction::handshake(partner.0);
            if let Some(clip) = args.get("clip").and_then(Value::as_str) {
                clip.clone_into(&mut i.clip);
                clip.clone_into(&mut i.kind);
            }
            if let Some(d) = args.get("duration").and_then(Value::as_f64) {
                i.duration = d as f32;
            }
            if let Some(d) = args.get("distance").and_then(Value::as_f64) {
                i.distance = d as f32;
            }
            i
        };
        let (ia, ib) = (make(b), make(a));
        let mut warnings = Vec::new();
        if let Err(e) = self.anim_assets().clip(&model_a, &ia.clip) {
            warnings.push(format!("{e} (pose de repos + IK des mains)"));
        }
        self.execute(
            client,
            "anim_start_interaction",
            Command::Batch {
                label: format!("interaction « {} » entre {a} et {b}", ia.kind),
                commands: vec![
                    Command::SetComponent {
                        id: a,
                        name: "Interaction".into(),
                        value: to_value(&ia)?,
                    },
                    Command::SetComponent {
                        id: b,
                        name: "Interaction".into(),
                        value: to_value(&ib)?,
                    },
                ],
            },
        )?;
        let summary = format!(
            "interaction « {} » entre {a} et {b} : placées face à face au prochain tick, {:.1} s",
            ia.kind, ia.duration
        );
        Ok((
            vec![json_text(
                &json!({ "summary": summary, "warnings": warnings }),
            )],
            summary,
        ))
    }

    fn anim_retarget(&mut self, args: &Map<String, Value>) -> Out {
        let source = arg_str(args, "source")?;
        let target = arg_str(args, "target")?;
        safe_path(self.assets_root, source, "glb")?;
        safe_path(self.assets_root, target, "glb")?;
        let assets = self.anim_assets();
        let s = assets.skeleton(source).map_err(|e| e.to_string())?;
        let t = assets.skeleton(target).map_err(|e| e.to_string())?;
        let map = BoneMap::auto(&s, &t);
        let usable: Vec<String> = s
            .clip_names()
            .iter()
            .map(|c| format!("{source}#{c}"))
            .collect();
        let summary = format!(
            "{} os reliés de « {source} » vers « {target} »",
            map.pairs.len()
        );
        let out = json!({
            "pairs": map.names,
            "mirrored": map.mirrored,
            "scale": map.scale,
            "unmapped_target": map.unmapped_target,
            "clips": usable,
            "summary": summary,
        });
        Ok((vec![json_text(&out)], summary))
    }
}
