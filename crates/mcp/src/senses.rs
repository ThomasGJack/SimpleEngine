//! Outils MCP des sens des PNJ (phase 138) : `senses_guard_create`, `senses_set`,
//! `senses_get`, `senses_noise`, `senses_probe`.
//!
//! Créer et régler passe par `Command` (annulable). `senses_noise` dépose un bruit, qui ne
//! laisse rien dans la scène ; `senses_get` et `senses_probe` ne modifient rien.

use bevy_ecs::entity::Entity;
use glam::Vec3;
use se_command::{Command, EntityId, Noise, Noises, SOUND_DB, entity_by_id};
use se_ecs::{Name, SerializedComponents};
use se_nav::{NavAgent, NavWorld};
use se_senses::{
    Body, Perception, Senses, SensesStats, audible_range, hear, look, place_names, senses_threshold,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_id, json_text};
use crate::nav_levels::{arg_position, position_schema};
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Cerveau fourni avec le moteur : ronde, vérification des bruits, poursuite, fouille.
const GUARD_BRAIN: &str = "sentinelle";

/// Réglages communs à `senses_guard_create` et `senses_set`.
fn settings_schema() -> Map<String, Value> {
    let schema = json!({
        "range": { "type": "number", "minimum": 0, "maximum": 1000 },
        "angle": { "type": "number", "minimum": 0, "maximum": 360 },
        "close_range": { "type": "number", "minimum": 0 },
        "notice_seconds": { "type": "number", "minimum": 0 },
        "eye_height": { "type": "number", "minimum": 0 },
        "hearing": { "type": "boolean" },
        "gaze": { "type": "boolean" },
        "acuity": { "type": "number", "minimum": -100, "maximum": 100 },
        "memory_seconds": { "type": "number", "minimum": 0 },
        "detects": { "type": "array", "items": { "type": "string" } },
        "patrol": { "type": "array", "items": position_schema() }
    });
    match schema {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn with_settings(extra: Value) -> Value {
    let mut all = settings_schema();
    if let Value::Object(extra) = extra {
        all.extend(extra);
    }
    Value::Object(all)
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "senses_guard_create",
            description: "Crée un garde complet en un appel : il fait sa ronde, va voir quand il entend un bruit, poursuit le joueur qu'il voit, le cherche quand il le perd derrière un mur, puis abandonne et reprend son poste. `position` [x, y, z] (pieds), `yaw` (degrés, 0 = regarde vers −Z), `patrol` : points de ronde. Tous les réglages de senses_set sont acceptés. Il réagit aux entités qui portent `Player`. Il lui faut un navmesh (nav_build) pour contourner les murs, et des murs avec `Collider3d` pour ne pas voir à travers. Suivre avec senses_get. Annulable.",
            schema: object(
                with_settings(json!({
                    "position": position_schema(),
                    "yaw": { "type": "number" },
                    "name": { "type": "string" },
                    "model": { "type": "string" },
                    "brain": { "type": "string" }
                })),
                &["position"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "senses_set",
            description: "Donne la vue, l'ouïe et une mémoire à une entité (composant Senses), ou règle les siennes ; seuls les réglages donnés changent. `range` portée de vue (25 m), `angle` champ de vision total (120°), `close_range` présence sentie même dans le dos (1,5 m), `notice_seconds` temps pour repérer (0,5 s), `eye_height` hauteur des yeux, `hearing` false = sourd, `gaze` false = ne tourne pas la tête vers ce qu'il perçoit, `acuity` finesse d'oreille en dB (10 = chien de garde, −10 = dur d'oreille), `memory_seconds` durée de recherche avant d'abandonner (15 s), `detects` composants guettés ([\"Player\"]), `patrol` points de ronde. `remove: true` retire les sens. Annulable.",
            schema: object(
                with_settings(json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "remove": { "type": "boolean" }
                })),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "senses_get",
            description: "Ce que les PNJ perçoivent. Sans `id` : tous les PNJ qui ont des sens, leur état d'esprit (calm, curious, alert, searching) et les derniers bruits du jeu. Avec `id` : réglages, souvenirs (qui, vu ou entendu, où, depuis quand), certitude, endroit fouillé, endroits déjà fouillés, poste. Lecture seule.",
            schema: object(json!({ "id": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "senses_noise",
            description: "Fait un bruit que les PNJ entendent au tick suivant (rien n'est joué) et dit qui l'entendra, avec le niveau reçu. `position` [x, y, z], ou `id` de l'entité qui le fait. `loudness` en dB à 1 m : chuchotement 30, pas 50, conversation 60 (défaut), cri 85, coup de feu 140. `kind` : mot libre reçu par on_hear. Pour qu'un objet fasse du bruit tout seul : composant NoiseMaker (steps, stride, impact).",
            schema: object(
                json!({
                    "position": position_schema(),
                    "id": { "type": "integer", "minimum": 1 },
                    "loudness": { "type": "number", "minimum": 0, "maximum": 200 },
                    "kind": { "type": "string" }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "senses_probe",
            description: "Explique pourquoi un PNJ (`id`) voit ou ne voit pas, entend ou n'entend pas une autre entité (`target`) en ce moment : distance, angle, part visible, obstacle qui cache la vue, niveau sonore reçu en dB, perte due aux murs, détour par une porte. `loudness` : niveau du bruit essayé (défaut 50, un pas). Lecture seule.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "target": { "type": "integer", "minimum": 1 },
                    "loudness": { "type": "number", "minimum": 0, "maximum": 200 }
                }),
                &["id", "target"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn reply(value: &Value, text: String) -> Out {
    Ok((
        vec![json_text(value), ToolContent::Text(text.clone())],
        text,
    ))
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn rounded(v: Vec3) -> [f64; 3] {
    v.to_array().map(round)
}

/// Applique les réglages donnés par l'IA sur `senses`.
fn apply(senses: &mut Senses, args: &Map<String, Value>) -> Result<(), String> {
    let number = |key: &str| -> Result<Option<f32>, String> {
        args.get(key)
            .filter(|v| !v.is_null())
            .map(|v| {
                v.as_f64()
                    .map(|n| n as f32)
                    .filter(|n| n.is_finite())
                    .ok_or_else(|| format!("argument « {key} » : nombre attendu, reçu {v}"))
            })
            .transpose()
    };
    let within = |key: &str, max: f32| -> Result<Option<f32>, String> {
        match number(key)? {
            Some(n) if !(0.0..=max).contains(&n) => Err(format!(
                "argument « {key} » = {n} : entre 0 et {max} attendu"
            )),
            n => Ok(n),
        }
    };
    let sight = &mut senses.sight;
    for (key, max, field) in [
        ("range", 1000.0, &mut sight.range),
        ("angle", 360.0, &mut sight.angle),
        ("close_range", 100.0, &mut sight.close_range),
        ("notice_seconds", 60.0, &mut sight.notice_seconds),
        ("memory_seconds", 3600.0, &mut senses.memory_seconds),
    ] {
        if let Some(n) = within(key, max)? {
            *field = n;
        }
    }
    if let Some(n) = within("eye_height", 100.0)? {
        sight.eye_height = Some(n);
    }
    if let Some(n) = number("acuity")? {
        senses.hearing.acuity = n.clamp(-100.0, 100.0);
    }
    if let Some(on) = args.get("hearing").and_then(Value::as_bool) {
        senses.hearing.enabled = on;
    }
    if let Some(on) = args.get("gaze").and_then(Value::as_bool) {
        senses.gaze = on;
    }
    if let Some(v) = args.get("detects").filter(|v| !v.is_null()) {
        senses.detects = serde_json::from_value(v.clone())
            .map_err(|_| format!("argument « detects » : liste de noms attendue, reçu {v}"))?;
    }
    if let Some(v) = args.get("patrol").filter(|v| !v.is_null()) {
        let points = v
            .as_array()
            .ok_or("argument « patrol » : liste de points attendue")?;
        senses.patrol.clear();
        for p in points {
            let one = Map::from_iter([("patrol".to_owned(), p.clone())]);
            if let Some((p, _)) = arg_position(&one, "patrol")? {
                senses.patrol.push(p);
            }
        }
    }
    Ok(())
}

/// Hauteurs du sol pour les points donnés sans `y`.
fn ground(nav: Option<&NavWorld>, p: Vec3) -> Vec3 {
    let y = nav.map_or(p.y, |n| n.mesh.height(glam::Vec2::new(p.x, p.z)));
    Vec3::new(p.x, y, p.z)
}

impl ToolContext<'_> {
    fn install_senses(&mut self) -> Result<(), String> {
        let registry = &mut self.engine.registry;
        // Le client, le serveur et l'éditeur ont déjà tout ; un outil seul, non.
        if !registry.contains("Player") {
            se_script::register_script_component(registry).map_err(|e| e.to_string())?;
        }
        if !registry.contains("Collider3d") {
            se_physics::register_physics3d_components(registry).map_err(|e| e.to_string())?;
        }
        se_nav::register_nav_components(registry).map_err(|e| e.to_string())?;
        se_senses::install(self.engine).map_err(|e| e.to_string())
    }

    /// Refuse un composant guetté inconnu, avec la liste de ceux qui existent.
    fn check_detects(&self, senses: &Senses) -> Result<(), String> {
        match senses
            .detects
            .iter()
            .find(|n| !self.engine.registry.contains(n))
        {
            Some(unknown) => Err(format!(
                "argument « detects » : composant « {unknown} » inconnu ; composants existants : {}",
                self.engine.registry.names().join(", ")
            )),
            None => Ok(()),
        }
    }

    fn find_perceiver(&mut self, id: EntityId) -> Result<(Entity, Senses), String> {
        let e = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let senses =
            self.engine.world.get::<Senses>(e).cloned().ok_or_else(|| {
                format!("l'entité {id} n'a pas de sens : senses_set lui en donne")
            })?;
        Ok((e, senses))
    }

    fn senses_guard_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_senses()?;
        let (position, has_y) =
            arg_position(args, "position")?.ok_or("argument « position » manquant ([x, y, z])")?;
        let nav = self.engine.world.get_resource::<NavWorld>();
        let position = if has_y {
            position
        } else {
            ground(nav, position)
        };
        let mut senses = Senses::default();
        apply(&mut senses, args)?;
        self.check_detects(&senses)?;
        let text = |key: &str, default: &str| {
            args.get(key)
                .and_then(Value::as_str)
                .unwrap_or(default)
                .to_owned()
        };
        let brain = text("brain", GUARD_BRAIN);
        let data = self
            .engine
            .world
            .get_resource::<se_gameplay::GameData>()
            .ok_or(
                "le gameplay n'est pas installé dans cette application : pas de cerveau de PNJ",
            )?;
        if !data.npc_brains.contains_key(&brain) {
            let known: Vec<&str> = data.npc_brains.keys().map(String::as_str).collect();
            return Err(format!(
                "cerveau « {brain} » inconnu ; cerveaux existants : {}",
                known.join(", ")
            ));
        }
        let name = text("name", "garde");
        let yaw = args.get("yaw").and_then(Value::as_f64).unwrap_or(0.0);
        let agent = NavAgent {
            arrive_radius: 0.6,
            ..NavAgent::default()
        };
        let components: SerializedComponents = [
            ("Name", json!(name)),
            (
                "Transform3d",
                json!({ "translation": position, "rotation": [0.0, yaw, 0.0] }),
            ),
            (
                "Model3d",
                json!({ "model": text("model", crate::nav::NPC_MODEL), "tint": [0.25, 0.35, 0.75, 1.0] }),
            ),
            ("Senses", json!(senses)),
            ("NavAgent", json!(agent)),
            ("Npc", json!({ "brain": brain })),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .collect();
        let mut commands = crate::populate::missing_default_models(self.assets_root);
        commands.push(Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        });
        self.execute(
            client,
            "senses_guard_create",
            Command::Batch {
                label: format!("garde « {name} »"),
                commands,
            },
        )?;
        let world = &mut self.engine.world;
        let id = world
            .query_filtered::<&EntityId, bevy_ecs::query::With<Senses>>()
            .iter(world)
            .max()
            .copied();
        let mut warnings = Vec::new();
        match world.get_resource::<NavWorld>() {
            None => warnings.push("pas de navmesh : il marchera en ligne droite (nav_build)"),
            Some(n) if !n.mesh.is_walkable(glam::Vec2::new(position.x, position.z)) => {
                warnings.push("il n'est pas posé sur un sol marchable du navmesh");
            }
            Some(_) => {}
        }
        let players = world
            .query::<&se_script::Player>()
            .iter(world)
            .next()
            .is_some();
        if senses.detects.iter().any(|d| d == "Player") && !players {
            warnings
                .push("aucune entité ne porte Player pour l'instant : il n'aura personne à voir");
        }
        reply(
            &json!({ "id": id, "position": rounded(position), "senses": senses, "warnings": warnings }),
            format!(
                "garde « {name} » posté en {position}{}",
                warnings
                    .iter()
                    .map(|w| format!(" ; attention : {w}"))
                    .collect::<String>()
            ),
        )
    }

    fn senses_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_senses()?;
        let id = arg_id(args)?;
        let e = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
        let current = self.engine.world.get::<Senses>(e).cloned();
        if args.get("remove").and_then(Value::as_bool) == Some(true) {
            if current.is_none() {
                return Err(format!("l'entité {id} n'a pas de sens à retirer"));
            }
            let mut commands = vec![Command::RemoveComponent {
                id,
                name: "Senses".into(),
            }];
            if self.engine.world.get::<Perception>(e).is_some() {
                commands.push(Command::RemoveComponent {
                    id,
                    name: "Perception".into(),
                });
            }
            self.execute(
                client,
                "senses_set",
                Command::Batch {
                    label: "sens retirés".into(),
                    commands,
                },
            )?;
            return reply(
                &json!({ "id": id, "senses": null }),
                format!("entité {id} : sens retirés"),
            );
        }
        let mut senses = current.unwrap_or_default();
        apply(&mut senses, args)?;
        self.check_detects(&senses)?;
        self.execute(
            client,
            "senses_set",
            Command::SetComponent {
                id,
                name: "Senses".into(),
                value: json!(senses),
            },
        )?;
        reply(
            &json!({ "id": id, "senses": senses }),
            format!(
                "entité {id} : voit à {} m sur {}°, cherche {} s avant d'abandonner",
                senses.sight.range, senses.sight.angle, senses.memory_seconds
            ),
        )
    }

    fn senses_get(&mut self, args: &Map<String, Value>) -> Out {
        self.install_senses()?;
        if args.get("id").is_some_and(|v| !v.is_null()) {
            let id = arg_id(args)?;
            let (e, senses) = self.find_perceiver(id)?;
            let p = self
                .engine
                .world
                .get::<Perception>(e)
                .cloned()
                .unwrap_or_default();
            let percepts: Vec<Value> = p
                .percepts
                .iter()
                .map(|q| {
                    json!({
                        "entity": q.entity, "by": q.by, "kind": q.kind,
                        "position": rounded(q.position), "seconds_ago": round(q.age.min(1e6)),
                        "visible": q.visible, "noticed": round(q.notice),
                    })
                })
                .collect();
            let places: Map<String, Value> = place_names()
                .iter()
                .map(|(n, _)| {
                    let place = p.place(n, Some(&senses)).map(rounded);
                    ((*n).to_owned(), json!(place))
                })
                .collect();
            let searched: Vec<_> = p.searched.iter().map(|s| rounded(*s)).collect();
            let value = json!({
                "id": id, "mood": p.mood, "certainty": round(p.certainty),
                "percepts": percepts, "places": places, "searched": searched,
                "searching_seconds": round(p.patience),
                "position": Body::of(&self.engine.world, e).map(|b| rounded(b.feet)),
                "senses": senses,
            });
            return reply(
                &value,
                format!(
                    "entité {id} : {}, certitude {:.0} %",
                    p.mood.name(),
                    p.certainty * 100.0
                ),
            );
        }
        let world = &mut self.engine.world;
        let mut q = world.query::<(
            Entity,
            &EntityId,
            &Senses,
            Option<&Name>,
            Option<&Perception>,
        )>();
        let mut rows: Vec<(EntityId, Value)> = q
            .iter(world)
            .map(|(_, id, _, name, p)| {
                let mood = p.map_or("calm", |p| p.mood.name());
                let target = p.and_then(|p| p.focus()).and_then(|f| f.entity);
                (
                    *id,
                    json!({ "id": id, "name": name.map(|n| &n.0), "mood": mood, "target": target }),
                )
            })
            .collect();
        rows.sort_by_key(|r| r.0);
        let total = rows.len();
        let wary = rows.iter().filter(|r| r.1["mood"] != "calm").count();
        // Les plus agités d'abord : une foule de gardes calmes n'apprend rien.
        rows.sort_by_key(|r| r.1["mood"] == "calm");
        let npcs: Vec<Value> = rows.into_iter().take(50).map(|r| r.1).collect();
        let noises: Vec<Value> = world
            .get_resource::<Noises>()
            .map(|n| {
                n.recent()
                    .rev()
                    .take(10)
                    .map(|n| json!({ "kind": n.kind, "loudness": round(n.loudness), "position": rounded(n.position), "source": n.source }))
                    .collect()
            })
            .unwrap_or_default();
        let stats = world
            .get_resource::<SensesStats>()
            .cloned()
            .unwrap_or_default();
        reply(
            &json!({ "total": total, "wary": wary, "npcs": npcs, "recent_noises": noises, "stats": stats }),
            format!("{total} PNJ avec des sens, {wary} sur leurs gardes"),
        )
    }

    fn senses_noise(&mut self, args: &Map<String, Value>) -> Out {
        self.install_senses()?;
        let source = args
            .get("id")
            .filter(|v| !v.is_null())
            .map(|_| arg_id(args))
            .transpose()?;
        let mut flat = false;
        let mut position = arg_position(args, "position")?.map(|(p, has_y)| {
            if has_y {
                p
            } else {
                ground(self.engine.world.get_resource::<NavWorld>(), p)
            }
        });
        let mut maker = None;
        if let Some(id) = source {
            let e = entity_by_id(&mut self.engine.world, id).map_err(|e| e.to_string())?;
            let body = Body::of(&self.engine.world, e)
                .ok_or_else(|| format!("l'entité {id} n'a pas de position"))?;
            position.get_or_insert(body.feet);
            flat = body.flat;
            maker = Some(e);
        }
        let position = position
            .ok_or("donnez « position » [x, y, z] ou « id » (l'entité qui fait le bruit)")?;
        let loudness = args
            .get("loudness")
            .and_then(Value::as_f64)
            .map_or(SOUND_DB, |n| n as f32);
        if !(0.0..=200.0).contains(&loudness) {
            return Err(format!(
                "argument « loudness » = {loudness} : entre 0 et 200 dB attendu"
            ));
        }
        let kind = args.get("kind").and_then(Value::as_str).unwrap_or("noise");
        let noise = Noise {
            position,
            loudness,
            kind: kind.to_owned(),
            source,
            flat,
        };
        // Qui l'entendra, avec le même calcul que la partie.
        let world = &mut self.engine.world;
        let acoustics = se_audio::collect_acoustics(world).0;
        let mut q = world.query::<(Entity, &EntityId, &Senses)>();
        let mut ears: Vec<(EntityId, Entity, Senses)> = q
            .iter(world)
            .filter(|(e, _, s)| s.hearing.enabled && Some(*e) != maker)
            .map(|(e, id, s)| (*id, e, s.clone()))
            .collect();
        ears.sort_by_key(|e| e.0);
        let mut heard = Vec::new();
        for (id, e, senses) in ears {
            let Some(body) = Body::of(world, e).filter(|b| b.flat == flat) else {
                continue;
            };
            let floor = senses_threshold(&senses);
            let ear = body.eye(senses.sight.eye_height);
            let h = hear(world, &acoustics, e, ear, &noise, maker, floor);
            if h.level >= floor {
                heard.push(json!({ "id": id, "level_db": round(h.level), "distance": round(h.distance), "through_walls": h.wall_loss > 0.0 }));
            }
        }
        world
            .get_resource_or_insert_with(Noises::default)
            .push(noise);
        let reach = audible_range(loudness, senses_threshold(&Senses::default()));
        let n = heard.len();
        heard.truncate(50);
        reply(
            &json!({ "position": rounded(position), "loudness": loudness, "open_air_range": round(reach), "heard_by": n, "listeners": heard }),
            format!(
                "bruit « {kind} » de {loudness} dB : {n} PNJ l'entendront au prochain tick (run ou step)"
            ),
        )
    }

    fn senses_probe(&mut self, args: &Map<String, Value>) -> Out {
        self.install_senses()?;
        let id = arg_id(args)?;
        let (e, senses) = self.find_perceiver(id)?;
        let target_id = args
            .get("target")
            .and_then(Value::as_u64)
            .filter(|n| *n >= 1)
            .map(EntityId)
            .ok_or("argument « target » manquant (ID de l'entité à voir)")?;
        let world = &mut self.engine.world;
        let target = entity_by_id(world, target_id).map_err(|e| e.to_string())?;
        // Des murs créés à l'instant ne sont pas encore dans le monde physique.
        let body = |e: Entity, id: EntityId| {
            Body::of(world, e).ok_or_else(|| {
                format!("l'entité {id} n'a pas de position (Transform ou Transform3d)")
            })
        };
        let (viewer, seen) = (body(e, id)?, body(target, target_id)?);
        let detects = senses
            .detects
            .iter()
            .any(|n| self.engine.registry.has(world, target, n));
        let l = look(world, &senses.sight, &viewer, &seen);
        let blocker = l.blocker.map(|b| {
            json!({ "id": world.get::<EntityId>(b), "name": world.get::<Name>(b).map(|n| n.0.clone()) })
        });
        let loudness = args
            .get("loudness")
            .and_then(Value::as_f64)
            .map_or(se_senses::STEP_DB, |n| n as f32);
        let noise = Noise {
            position: seen.feet,
            loudness,
            kind: String::new(),
            source: Some(target_id),
            flat: seen.flat,
        };
        let acoustics = se_audio::collect_acoustics(world).0;
        let floor = senses_threshold(&senses);
        let ear = viewer.eye(senses.sight.eye_height);
        let h = hear(world, &acoustics, e, ear, &noise, Some(target), 0.0);
        let why = if !detects {
            format!(
                "ne guette pas cette entité : elle ne porte aucun de ces composants : {}",
                senses.detects.join(", ")
            )
        } else if !l.in_range {
            format!(
                "trop loin : {:.1} m, portée {} m",
                l.distance, senses.sight.range
            )
        } else if !l.in_view {
            format!(
                "hors du champ de vision : à {:.0}° de son regard, il voit à {:.0}° de chaque côté",
                l.angle,
                senses.sight.angle * 0.5
            )
        } else if l.visible <= 0.0 {
            "caché par un obstacle".to_owned()
        } else {
            format!("visible à {:.0} %", l.visible * 100.0)
        };
        let sees = detects && l.visible > 0.0;
        let hears = senses.hearing.enabled && h.level >= floor;
        reply(
            &json!({
                "sees": sees,
                "sight": { "why": why, "distance": round(l.distance), "angle": round(l.angle), "visible": round(l.visible), "blocker": blocker },
                "hears": hears,
                "hearing": { "loudness_db": loudness, "level_db": round(h.level), "threshold_db": round(floor), "wall_loss_db": round(h.wall_loss), "detour_m": h.detour.map(round) },
            }),
            format!(
                "vue : {why} ; ouïe : {:.0} dB reçus pour un seuil de {floor:.0} dB, {}",
                h.level,
                if hears { "entendu" } else { "pas entendu" }
            ),
        )
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_senses(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "senses_guard_create" => self.senses_guard_create(client, args),
            "senses_set" => self.senses_set(client, args),
            "senses_get" => self.senses_get(args),
            "senses_noise" => self.senses_noise(args),
            "senses_probe" => self.senses_probe(args),
            _ => return None,
        })
    }
}
