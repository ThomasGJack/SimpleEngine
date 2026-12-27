//! Phase 177 : outils MCP des créatures qui apprennent à marcher.
//!
//! Une phrase ou un croquis donne un corps articulé ; une leçon en arrière-plan lui apprend à
//! marcher et à se relever ; l'examen se lit dans `creature_state`.

use glam::Vec3;
use se_command::{Command, EntityId, IdAllocator, assign_ids};
use se_creature::school::{Desk, Page};
use se_creature::{
    Brains, CreatureBody, CreatureWalk, Creatures, Described, Lessons, describe, draw,
    install_creatures, skin, state_json,
};
use se_ecs::{Transform3d, find_entity};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, arg_id, json_text};
use crate::nav_levels::{box_entity, create, cube_if_missing, position_schema};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "creature_create",
    "creature_train",
    "creature_order",
    "creature_push",
    "creature_state",
];

/// Dossier des modèles et des cerveaux, sous les assets.
const FOLDER: &str = "creatures";
/// Leçon par défaut (min) : un bipède apprend l'équilibre, les autres se perfectionnent.
const MINUTES: [f32; 2] = [6.0, 2.0];
/// Bousculade par défaut, en part de √(g·L).
const SHOVE: f32 = se_creature::school::SHOCK;

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1 });
    let vector =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let minutes = json!({ "type": "number", "minimum": 0, "maximum": 60,
        "description": "Durée au plus (min)" });
    vec![
        ToolDef {
            name: "creature_create",
            description: "Crée une créature qui marche toute seule, par la physique, sans animation enregistrée. `text` la décrit : « une araignée à six pattes, lourde devant », « un chien à trois pattes », « une autruche de 2 m ». Ou `drawing` : un croquis de profil, liste de traits de points [x, y] comme sur une image (y vers le bas) : un ovale fermé pour le tronc, un trait par patte vue (elle en vaut deux), une tête, une queue ; `height` = hauteur du dos (m). 2 à 12 pattes. Os, masses et muscles plausibles, peau comprise. Elle sait déjà se tenir et avancer, et s'exerce aussitôt en arrière-plan `minutes` (6 pour deux pattes, 2 sinon ; 0 : pas de leçon). `goal` : où aller. `position` : point du sol ; une scène vide reçoit un sol. Ensuite : creature_order, creature_state. Annulable.",
            schema: object(
                json!({
                    "text": { "type": "string", "maxLength": 500 },
                    "drawing": { "type": "array", "maxItems": 40, "items": {
                        "type": "array", "minItems": 2, "maxItems": 500, "items": {
                            "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 } } },
                    "height": { "type": "number", "minimum": 0.05, "maximum": 30 },
                    "name": { "type": "string", "maxLength": 80 },
                    "position": position_schema(),
                    "yaw": { "type": "number", "description": "Degrés ; 0 : tournée vers −Z" },
                    "goal": position_schema(),
                    "minutes": minutes,
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "creature_train",
            description: "Entraîne la créature `id` en arrière-plan sur des terrains bosselés avec des chocs, puis lui fait passer un examen (20 m de bosses, choc de côté, promenade avec arrêts et virages, relevé, dix essais chacun). `minutes` au plus ; elle s'arrête dès que c'est acquis ; 0 : l'examen seul. Repart de ce qu'elle sait ; `from_scratch` : tout réapprendre. `stop` : arrêter en gardant le meilleur. Une leçon à la fois, les autres attendent. Suivre avec creature_state. L'enregistrement de la scène garde ses cerveaux. Annulable : les cerveaux d'avant reviennent.",
            schema: object(
                json!({
                    "id": id,
                    "minutes": minutes,
                    "from_scratch": { "type": "boolean" },
                    "stop": { "type": "boolean" },
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "creature_order",
            description: "Dit à la créature `id` où aller : `goal` [x, y, z], `follow` (id d'une entité à suivre) ou `speed` (m/s, vers l'avant ; négatif : reculer) avec `turn` (rad/s, positif vers la gauche) et `aside` (m/s, vers la droite). `stop` : distance d'arrêt (m). Rien d'autre que `id` : elle s'arrête. Elle ne contourne pas les murs. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "goal": position_schema(),
                    "follow": id,
                    "speed": { "type": "number", "minimum": -20, "maximum": 20 },
                    "turn": { "type": "number", "minimum": -10, "maximum": 10 },
                    "aside": { "type": "number", "minimum": -20, "maximum": 20 },
                    "stop": { "type": "number", "minimum": 0 },
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "creature_push",
            description: "Bouscule la créature `id` pour voir si elle tient : `velocity` [x, y, z] (m/s) s'ajoute d'un coup à la vitesse de tout son corps (défaut : une bourrade de côté à sa taille). La partie doit tourner ; lire ensuite creature_state.",
            schema: object(json!({ "id": id, "velocity": vector }), &["id"]),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "creature_state",
            description: "État d'une créature (`id`) ou de toutes : debout, tombée ou en train de se relever, vitesse, chemin, chutes, corps (pattes, masse, allure de voyage), leçon en cours et résultat de l'examen (`crossed` : parcours finis sur `tries`, `recovered` : debout après un choc, `strolls` : attentes et virages sans tomber, `rises` : relevés réussis), et ce qui l'empêche de vivre. Donne aussi le temps de cerveau du dernier tick. Lecture seule.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Argument lisible, ou l'explication.
fn arg<T: DeserializeOwned>(args: &Map<String, Value>, key: &str) -> Result<Option<T>, String> {
    args.get(key)
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("argument « {key} » : {e}")))
        .transpose()
}

/// Écriture annulable des cerveaux avec lesquels une leçon commence.
fn brain_files(desk: &Desk, brains: &Brains) -> Result<Vec<Command>, String> {
    let write = |(path, bytes): Page| Command::WriteFile {
        path: path.to_string_lossy().into_owned(),
        contents: Some(bytes),
    };
    Ok(desk.pages(brains)?.into_iter().map(write).collect())
}

/// Nom de fichier tiré du nom d'une créature : lettres sans accent, chiffres et tirets.
fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            'à' | 'â' | 'ä' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' => out.push('i'),
            'ô' | 'ö' => out.push('o'),
            'ù' | 'û' | 'ü' => out.push('u'),
            'ç' => out.push('c'),
            _ if !out.is_empty() && !out.ends_with('-') => out.push('-'),
            _ => {}
        }
    }
    let out = out.trim_end_matches('-');
    let short: String = out.chars().take(40).collect();
    if short.is_empty() {
        "creature".into()
    } else {
        short
    }
}

fn round(x: f32) -> f64 {
    (f64::from(x) * 100.0).round() / 100.0
}

impl ToolContext<'_> {
    pub(crate) fn call_creatures(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "creature_create" => self.creature_create(client, args),
            "creature_train" => self.creature_train(client, args),
            "creature_order" => self.creature_order(client, args),
            "creature_push" => self.creature_push(args),
            "creature_state" => self.creature_state(args),
            _ => return None,
        })
    }

    /// Le client, le serveur et l'éditeur ont déjà tout ; un outil seul, non.
    fn install_creatures(&mut self) -> Result<(), String> {
        self.install_physics_components()?;
        if !self.engine.world.contains_resource::<Creatures>() {
            install_creatures(self.engine, self.assets_root).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Nom libre pour les fichiers d'une créature.
    fn creature_file(&self, name: &str) -> String {
        let base = slug(name);
        let free = |n: &str| {
            ["glb", "marche.sebrain"]
                .iter()
                .all(|e| !self.assets_root.join(format!("{FOLDER}/{n}.{e}")).exists())
        };
        let mut file = base.clone();
        let mut k = 1;
        while !free(&file) {
            k += 1;
            file = format!("{base}-{k}");
        }
        file
    }

    fn creature_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_creatures()?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let text: String = arg(args, "text")?.unwrap_or_default();
        let height: Option<f32> = arg(args, "height")?;
        let Described {
            mut plan,
            understood,
        } = match arg::<Vec<Vec<[f32; 2]>>>(args, "drawing")? {
            Some(strokes) => draw(&strokes, height, &text),
            None if text.trim().is_empty() => {
                return Err(
                    "décrire la créature dans `text` (« une araignée à six pattes ») ou la dessiner dans `drawing`"
                        .into(),
                );
            }
            None => {
                let text = match height {
                    Some(h) => format!("{text}, {h} m de haut"),
                    None => text,
                };
                describe(&text)
            }
        }
        .map_err(|e| e.to_string())?;
        if let Some(name) = arg::<String>(args, "name")?.filter(|n| !n.trim().is_empty()) {
            plan.name = name;
        }
        let minutes = arg::<f32>(args, "minutes")?
            .unwrap_or(MINUTES[usize::from(plan.legs.len() > 2)])
            .clamp(0.0, 60.0);
        let ground = if args.contains_key("position") {
            self.required_position(args, "position")?
        } else {
            Vec3::ZERO
        };
        let goal = args
            .contains_key("goal")
            .then(|| self.required_position(args, "goal"))
            .transpose()?;
        let yaw = arg::<f32>(args, "yaw")?.unwrap_or(0.0);

        let file = self.creature_file(&plan.name);
        let model = format!("{FOLDER}/{file}.glb");
        let mut body = CreatureBody {
            plan,
            walk: None,
            rise: None,
        };
        let brains = self
            .engine
            .world
            .resource_mut::<Creatures>()
            .brains(&body)?;
        let desk = Desk {
            root: self.assets_root.to_path_buf(),
            walk: format!("{FOLDER}/{file}.marche.sebrain"),
            rise: format!("{FOLDER}/{file}.releve.sebrain"),
        };
        if minutes > 0.0 {
            body.walk = Some(desk.walk.clone());
            body.rise = Some(desk.rise.clone());
        }
        let plan = &body.plan;
        let place = ground + Vec3::Y * plan.stand_height();
        let mut components = se_ecs::SerializedComponents::new();
        components.insert("Name".into(), json!(plan.name));
        components.insert(
            "Transform3d".into(),
            json!({ "translation": place, "rotation": [0.0, yaw, 0.0] }),
        );
        components.insert("Model3d".into(), json!({ "model": model }));
        let to_json = |v: serde_json::Result<Value>| v.map_err(|e| e.to_string());
        components.insert("CreatureBody".into(), to_json(serde_json::to_value(&body))?);
        if goal.is_some() {
            let walk = CreatureWalk {
                goal,
                ..CreatureWalk::default()
            };
            components.insert("CreatureWalk".into(), to_json(serde_json::to_value(walk))?);
        }
        let id = {
            let world = &mut self.engine.world;
            let mut alloc = world
                .get_resource::<IdAllocator>()
                .copied()
                .unwrap_or_default();
            let id = alloc.allocate();
            world.insert_resource(alloc);
            id
        };
        let mut commands = Vec::new();
        if minutes > 0.0 {
            // Les cerveaux doivent exister avant la créature qui les porte.
            commands.extend(brain_files(&desk, &brains)?);
        }
        let bare = self.bare();
        if bare {
            commands.extend(cube_if_missing(self.assets_root));
            let mut floor = box_entity(
                "Sol",
                ground - Vec3::Y * 0.5,
                0.0,
                Vec3::new(80.0, 1.0, 80.0),
                [0.32, 0.36, 0.26, 1.0],
            );
            floor.insert(
                "Collider3d".into(),
                json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } }),
            );
            commands.push(create(floor));
        }
        commands.extend([
            Command::WriteFile {
                path: self.assets_root.join(&model).to_string_lossy().into_owned(),
                contents: Some(skin::glb(plan)),
            },
            Command::CreateEntity {
                id: Some(id),
                components,
                scene_order: None,
            },
        ]);
        let label = format!("Créature « {} »", plan.name);
        self.execute(
            client,
            "creature_create",
            Command::Batch {
                label: label.clone(),
                commands,
            },
        )?;
        if minutes > 0.0 {
            self.engine
                .world
                .get_resource_or_insert_with(Lessons::default)
                .enroll(id, plan.clone(), brains, minutes, desk)?;
        }
        let value = json!({
            "id": id,
            "name": plan.name,
            "understood": understood,
            "legs": plan.legs.len(),
            "mass_kg": round(plan.mass),
            "hips_m": round(plan.leg_length()),
            "cruise_speed": round(plan.cruise_speed()),
            "model": model,
            "lesson_minutes": minutes,
            "floor_added": bare,
            "how": {
                "marcher": "creature_order {id, goal: [x, y, z]}",
                "suivre la leçon": "creature_state {id}",
                "bousculer": "creature_push {id}, la partie lancée (run)",
            },
        });
        Ok((
            vec![json_text(&value)],
            format!("{label} : {} pattes, {:.1} kg", plan.legs.len(), plan.mass),
        ))
    }

    /// `true` si rien, dans la scène, ne peut porter une créature.
    fn bare(&mut self) -> bool {
        let world = &mut self.engine.world;
        let mut solids = world.query::<&se_physics::Collider3d>();
        let mut lands = world.query::<&se_terrain::TerrainComponent>();
        solids.iter(world).next().is_none() && lands.iter(world).next().is_none()
    }

    /// La créature `id`, ou la liste de celles qui existent.
    fn creature(&mut self, id: EntityId) -> Result<(se_ecs::entity::Entity, CreatureBody), String> {
        // Le message d'erreur est celui de l'état.
        state_json(&mut self.engine.world, &json!(id.0))?;
        let world = &mut self.engine.world;
        let entity = find_entity(world, id).ok_or("créature disparue")?;
        let body = world
            .get::<CreatureBody>(entity)
            .cloned()
            .ok_or("créature disparue")?;
        Ok((entity, body))
    }

    fn creature_train(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_creatures()?;
        let id = arg_id(args)?;
        let (_, mut body) = self.creature(id)?;
        if arg::<bool>(args, "stop")?.unwrap_or(false) {
            let had = self
                .engine
                .world
                .get_resource_mut::<Lessons>()
                .is_some_and(|mut l| l.stop(id));
            let text = if had {
                "leçon arrêtée ; le meilleur cerveau est gardé"
            } else {
                "aucune leçon en cours pour cette créature"
            };
            return Ok((
                vec![json_text(&json!({ "id": id, "result": text }))],
                text.into(),
            ));
        }
        let plan = body.plan.clone();
        let minutes = arg::<f32>(args, "minutes")?
            .unwrap_or(MINUTES[usize::from(plan.legs.len() > 2)])
            .clamp(0.0, 60.0);
        let fresh = arg::<bool>(args, "from_scratch")?.unwrap_or(false);
        let known = body.clone();
        if body.walk.is_none() || body.rise.is_none() {
            let file = self.creature_file(&plan.name);
            body.walk = Some(format!("{FOLDER}/{file}.marche.sebrain"));
            body.rise = Some(format!("{FOLDER}/{file}.releve.sebrain"));
        }
        let desk = Desk {
            root: self.assets_root.to_path_buf(),
            walk: body.walk.clone().unwrap_or_default(),
            rise: body.rise.clone().unwrap_or_default(),
        };
        // La leçon en cours ne touche plus aux fichiers que la nouvelle reprend.
        if let Some(mut lessons) = self.engine.world.get_resource_mut::<Lessons>() {
            lessons.abandon(id);
        }
        let brains = if fresh {
            se_creature::untaught()
        } else {
            self.engine
                .world
                .resource_mut::<Creatures>()
                .brains(&known)?
        };
        // Annuler rend les cerveaux d'avant la leçon, et l'arrête.
        let mut commands = brain_files(&desk, &brains)?;
        if body != known {
            commands.push(Command::SetComponent {
                id,
                name: "CreatureBody".into(),
                value: serde_json::to_value(&body).map_err(|e| e.to_string())?,
            });
        }
        self.execute(
            client,
            "creature_train",
            Command::Batch {
                label: format!("Leçon de « {} »", plan.name),
                commands,
            },
        )?;
        let place = {
            let mut lessons = self
                .engine
                .world
                .get_resource_or_insert_with(Lessons::default);
            lessons.enroll(id, plan, brains, minutes, desk)?;
            lessons.place(id)
        };
        let text = match place {
            Some(n) => format!("leçon de {minutes} min au plus, {n}ᵉ dans la file"),
            None => format!("leçon de {minutes} min au plus, commencée"),
        };
        Ok((
            vec![json_text(
                &json!({ "id": id, "result": text, "suivre": "creature_state {id}" }),
            )],
            text,
        ))
    }

    fn creature_order(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_creatures()?;
        let id = arg_id(args)?;
        self.creature(id)?;
        let follow = arg::<u64>(args, "follow")?.map(EntityId);
        if let Some(target) = follow {
            if target == id {
                return Err("une créature ne peut pas se suivre elle-même".into());
            }
            let world = &mut self.engine.world;
            if find_entity(world, target).is_none_or(|e| world.get::<Transform3d>(e).is_none()) {
                return Err(format!("l'entité {} à suivre n'existe pas en 3D", target.0));
            }
        }
        let walk = CreatureWalk {
            goal: args
                .contains_key("goal")
                .then(|| self.required_position(args, "goal"))
                .transpose()?,
            follow,
            speed: arg(args, "speed")?.unwrap_or_default(),
            turn: arg(args, "turn")?.unwrap_or_default(),
            aside: arg(args, "aside")?.unwrap_or_default(),
            stop: arg(args, "stop")?.unwrap_or_default(),
        };
        self.execute(
            client,
            "creature_order",
            Command::SetComponent {
                id,
                name: "CreatureWalk".into(),
                value: serde_json::to_value(walk).map_err(|e| e.to_string())?,
            },
        )?;
        let text = match (walk.follow, walk.goal) {
            (Some(target), _) => format!("elle suit {}", target.0),
            (None, Some(goal)) => format!("elle va en ({:.1}, {:.1})", goal.x, goal.z),
            _ if walk == CreatureWalk::default() => "elle s'arrête".into(),
            _ => format!("elle avance à {} m/s", walk.speed),
        };
        Ok((vec![json_text(&json!({ "id": id, "result": text }))], text))
    }

    fn creature_push(&mut self, args: &Map<String, Value>) -> Out {
        self.install_creatures()?;
        let id = arg_id(args)?;
        let (_, body) = self.creature(id)?;
        let kick = arg::<Vec3>(args, "velocity")?
            .unwrap_or_else(|| Vec3::X * SHOVE * (9.81 * body.plan.leg_length()).sqrt());
        if !kick.is_finite() || kick.length() > 50.0 {
            return Err("`velocity` : trois nombres, 50 m/s au plus".into());
        }
        let done = se_creature::push(&mut self.engine.world, id, kick);
        if !done {
            return Err(
                "elle n'a pas encore de corps dans la physique : lancer la partie (run ou step)"
                    .into(),
            );
        }
        let text = format!("poussée de {:.2} m/s", kick.length());
        Ok((
            vec![json_text(
                &json!({ "id": id, "velocity": kick, "suite": "step puis creature_state {id}" }),
            )],
            text,
        ))
    }

    fn creature_state(&mut self, args: &Map<String, Value>) -> Out {
        self.install_creatures()?;
        let brain_ms = self
            .engine
            .world
            .get_resource::<Creatures>()
            .map_or(0.0, |c| c.brain_ms);
        if args.contains_key("id") {
            let id = arg_id(args)?;
            let mut value = state_json(&mut self.engine.world, &json!(id.0))?;
            value["brain_ms"] = json!(round(brain_ms));
            let text = value["stance"].as_str().unwrap_or_default().to_owned();
            return Ok((vec![json_text(&value)], text));
        }
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let world = &mut self.engine.world;
        let mut query = world.query_filtered::<&EntityId, se_ecs::query::With<CreatureBody>>();
        let mut ids: Vec<EntityId> = query.iter(world).copied().collect();
        ids.sort_unstable();
        let mut list = Vec::new();
        for id in ids.iter().take(100) {
            let mut value = state_json(world, &json!(id.0))?;
            value["id"] = json!(id);
            list.push(value);
        }
        let text = format!("{} créature(s)", ids.len());
        Ok((
            vec![json_text(
                &json!({ "count": ids.len(), "brain_ms": round(brain_ms), "creatures": list }),
            )],
            text,
        ))
    }
}
