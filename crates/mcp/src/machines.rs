//! Phase 209 : outils MCP des machines (engrenages, courroies, treuils, vérins, moteurs).
//!
//! Une phrase donne une machine qui marche ; une pièce posée se cale contre une autre ; une pièce
//! remplacée repousse ses voisines ; et la machine dit pourquoi elle ralentit.

use glam::{DQuat, DVec3, EulerRot, Vec3};
use se_command::{Command, EntityId, assign_ids};
use se_ecs::{LinkKind, MachinePart, Name, PartKind, PartLink, Transform3d, find_entity};
use se_machine::build::{Loose, check};
use se_machine::contact::Place;
use se_machine::recipes::{PARTS, Recipe, build, part_of};
use se_machine::{Fault, Machines, Piece, Plant, snap};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::nav_levels::position_schema;
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

/// Noms des outils de ce module.
pub(crate) const TOOLS: &[&str] = &[
    "machine_create",
    "machine_part",
    "machine_set",
    "machine_snap",
    "machine_state",
];

/// Machines décrites au plus par `machine_state` sans `id`.
const MOST: usize = 50;

pub(crate) fn defs() -> Vec<ToolDef> {
    let id = json!({ "type": "integer", "minimum": 1 });
    let kinds: Vec<&str> = PARTS.iter().map(|p| p.0).collect();
    let links = [
        "shaft",
        "mesh",
        "belt",
        "crossed_belt",
        "chain",
        "rod",
        "cam",
        "nut",
        "hose",
    ];
    let way =
        json!({ "type": "array", "items": { "type": "number" }, "minItems": 3, "maxItems": 3 });
    let sizes = json!({ "type": "object",
        "description": "Mesures à la place des usuelles : teeth, module, width, radius, watts, rpm…" });
    vec![
        ToolDef {
            name: "machine_create",
            description: "Construit une vraie machine qui marche tout de suite, d'après une phrase : « un moulin à eau qui fait tourner une scie », « un moteur électrique et un treuil », « une grue ». Sources : moulin à eau, roue dans une rivière, moulin à vent, moteur électrique, moteur thermique, manivelle. Travaux : scie, scie droite (bielle), meule, treuil, ventilateur, dynamo. Machines entières : grue (moufle à 4 brins, bascule si trop chargée), vérin hydraulique, horloge de 20 roues, engrenages 12, 36, 60. Rapports, dents et courroies sont calculés pour la puissance. Renvoie chaque pièce, son ID et son rôle. Un seul undo enlève tout.",
            schema: object(
                json!({
                    "what": { "type": "string", "description": "La machine, en une phrase" },
                    "position": position_schema(),
                    "yaw": { "type": "number", "description": "Orientation (°)" }
                }),
                &["what"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "machine_part",
            description: "Ajoute une pièce de machine. Avec `to` (une pièce existante), elle se pose toute seule à la bonne distance et se relie : dents contre dents, sur le même arbre, par courroie, chaîne, bielle, came, écrou ou tuyau (`by`, sinon le lien naturel). `side` : direction où la poser ([1, 0, 0] à droite ; le long de l'axe pour un même arbre). Un engrenage prend le module de sa voisine. Sans `to`, donner `position`. `size` : ses mesures. Renvoie son rapport de vitesse et ce qui ne va pas dans le montage. Annulable.",
            schema: object(
                json!({
                    "kind": { "type": "string", "enum": kinds },
                    "size": sizes,
                    "to": id,
                    "by": { "type": "string", "enum": links },
                    "side": way,
                    "position": position_schema(),
                    "name": { "type": "string" },
                    "material": { "type": "string", "description": "Matière de la bibliothèque (acier par défaut)" }
                }),
                &["kind"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "machine_set",
            description: "Règle ou remplace la pièce `id`. `size` : mesures et commandes à changer (moteur `on` de -1 à 1, `throttle`, manivelle `turn`, frein `on`, distributeur `open`, roue à eau `flow`, outil `load`, engrenage `teeth`…). `kind` : la remplace par une autre pièce. Si elle change de taille, ses voisines s'écartent pour que les dents se prennent encore. `repair` : remet à neuf une pièce cassée. `unbreakable`. `rope` : corde (rope_create) enroulée par un tambour. `moves` : objet dont la charnière ou la glissière (joint_set) suit cette pièce. Annulable.",
            schema: object(
                json!({
                    "id": id,
                    "size": sizes,
                    "kind": { "type": "string", "enum": kinds },
                    "material": { "type": "string" },
                    "repair": { "type": "boolean" },
                    "unbreakable": { "type": "boolean" },
                    "rope": id,
                    "moves": id
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "machine_snap",
            description: "Cale les pièces mal posées : rapproche ou écarte celles dont les dents ou les arbres ne se rencontrent pas tout à fait, chacune avec ce qu'elle a sur son arbre. Avec `id` et `to`, pose la pièce `id` contre `to`, du côté où elle est déjà. Renvoie ce qui a bougé et ce qui reste à corriger, expliqué. Annulable.",
            schema: object(json!({ "id": id, "to": id }), &[]),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "machine_state",
            description: "Mesure les machines et répond à « pourquoi elle ralentit ? » (`why`) : vitesse, rapport, couple ou force, limite de rupture et puissance de chaque pièce, énergie reçue, utile et perdue, pression et température de l'huile, montages impossibles avec le remède. `id` : une pièce de la machine voulue ; sinon toutes. La partie doit tourner (run ou step). Lecture seule.",
            schema: object(json!({ "id": id }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

fn arg<T: DeserializeOwned>(args: &Map<String, Value>, key: &str) -> Result<Option<T>, String> {
    args.get(key)
        .filter(|v| !v.is_null())
        .map(|v| serde_json::from_value(v.clone()).map_err(|e| format!("argument « {key} » : {e}")))
        .transpose()
}

/// Trois chiffres utiles.
fn round(x: f64) -> f64 {
    if x == 0.0 || !x.is_finite() {
        return if x.is_finite() { x } else { 0.0 };
    }
    let scale = 10_f64.powi(3 - x.abs().log10().ceil() as i32);
    (x * scale).round() / scale
}

fn degrees(q: DQuat) -> Vec3 {
    let (y, x, z) = q.as_quat().to_euler(EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

fn faults(list: &[Fault]) -> Value {
    list.iter()
        .map(|f| json!({ "parts": f.parts, "problem": f.text, "snap": f.fix.is_some() }))
        .collect()
}

/// Déplace la pièce `id` de `by` mètres.
fn shift(world: &mut se_ecs::world::World, id: EntityId, by: DVec3) -> Option<Command> {
    let entity = find_entity(world, id)?;
    let mut t = *world.get::<Transform3d>(entity)?;
    t.set_position(t.position() + by);
    Some(Command::SetComponent {
        id,
        name: "Transform3d".into(),
        value: serde_json::to_value(t).ok()?,
    })
}

/// Une pièce, sa mesure écrite et sa place.
fn piece<'a>(list: &'a [Piece], id: EntityId) -> Result<(&'a Piece, Place), String> {
    let found = list.iter().find(|p| p.id == id);
    let Some(found) = found else {
        let ids: Vec<String> = list.iter().take(30).map(|p| p.id.0.to_string()).collect();
        return Err(if ids.is_empty() {
            format!(
                "{} n'est pas une pièce de machine, et la scène n'en a pas : machine_create",
                id.0
            )
        } else {
            format!(
                "{} n'est pas une pièce de machine ; existantes : {}",
                id.0,
                ids.join(", ")
            )
        });
    };
    let place = (found.place).ok_or_else(|| format!("{} n'a pas de place (Transform3d)", id.0))?;
    Ok((found, place))
}

impl ToolContext<'_> {
    pub(crate) fn call_machines(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "machine_create" => self.machine_create(client, args),
            "machine_part" => self.machine_part(client, args),
            "machine_set" => self.machine_set(client, args),
            "machine_snap" => self.machine_snap(client, args),
            "machine_state" => self.machine_state(args),
            _ => return None,
        })
    }

    /// Montages impossibles, même en pause.
    fn machine_faults(&mut self) -> Value {
        let list = se_machine::pieces(&mut self.engine.world);
        faults(&Plant::build(list, &Loose::new()).faults)
    }

    fn machine_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let what: String = arg(args, "what")?.ok_or("argument « what » manquant")?;
        let recipe = Recipe::parse(&what)?;
        self.install_physics_components()?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let at = match args.get("position").filter(|v| !v.is_null()) {
            Some(_) => self.required_position(args, "position")?,
            None => Vec3::ZERO,
        };
        let yaw = arg::<f64>(args, "yaw")?.unwrap_or(0.0).to_radians();
        let list = build(recipe, at.as_dvec3(), yaw, &mut || self.next_id());
        let parts: Vec<Value> = (list.iter())
            .filter(|(_, c)| {
                ["MachinePart", "Rope", "RigidBody3d"]
                    .iter()
                    .any(|k| c.contains_key(*k))
            })
            .map(|(id, c)| {
                let kind = (c.get("MachinePart"))
                    .and_then(|p| p.get("part")?.as_object()?.keys().next().cloned());
                json!({ "id": id, "name": c.get("Name"), "kind": kind })
            })
            .collect();
        let first = parts.first().map_or(Value::Null, |p| p["id"].clone());
        let commands = list
            .into_iter()
            .map(|(id, components)| Command::CreateEntity {
                id: Some(id),
                components: components.into_iter().collect(),
                scene_order: None,
            })
            .collect();
        let label = recipe.label();
        self.execute(
            client,
            "machine_create",
            Command::Batch {
                label: label.to_owned(),
                commands,
            },
        )?;
        let motor = parts
            .iter()
            .find(|p| p["kind"] == "motor")
            .map(|p| p["id"].clone());
        let mut how = json!({
            "mesurer": "machine_state {id} une fois la partie lancée (run ou step)",
            "remplacer": "machine_set {id, size: {teeth: 48}}",
        });
        if recipe == Recipe::Crane {
            how["lever"] =
                json!({ "tool": "machine_set", "args": { "id": motor, "size": { "on": 1 } } });
            how["descendre"] = json!({ "on": -1 });
        }
        let value = json!({
            "machine": label,
            "source": first,
            "parts": parts,
            "problems": self.machine_faults(),
            "how": how,
        });
        Ok((vec![json_text(&value)], format!("{label} : prêt")))
    }

    fn machine_part(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let kind: String = arg(args, "kind")?.ok_or("argument « kind » manquant")?;
        let mut size: Map<String, Value> = arg(args, "size")?.unwrap_or_default();
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let list = se_machine::pieces(&mut self.engine.world);
        let to = arg::<u64>(args, "to")?.map(EntityId);
        let neighbour = to.map(|to| piece(&list, to)).transpose()?;
        // Deux dentures n'ont qu'un module, deux pignons qu'un pas.
        for (key, kinds) in [
            ("module", &["gear", "bevel", "worm", "rack"][..]),
            ("pitch", &["sprocket"]),
        ] {
            if let Some((other, _)) = &neighbour
                && kinds.contains(&kind.as_str())
                && let Ok(spec) = serde_json::to_value(&other.spec.part)
                && let Some(value) = spec.as_object().and_then(|o| o.values().next()?.get(key))
            {
                size.entry(key).or_insert_with(|| value.clone());
            }
        }
        let part = part_of(&kind, &size)?;
        let by: Option<LinkKind> = arg(args, "by")?;
        let side = arg::<[f64; 3]>(args, "side")?.map(DVec3::from_array);
        let position = match args.get("position").filter(|v| !v.is_null()) {
            Some(_) => Some(self.required_position(args, "position")?.as_dvec3()),
            None => None,
        };
        let mut spec = MachinePart::new(part);
        spec.material = arg(args, "material")?;
        let (at, turn) = match (to, &neighbour) {
            (Some(to), Some((other, place))) => {
                let by = by.or_else(|| snap::usual_link(&spec.part, &other.spec.part));
                let toward = side
                    .or_else(|| Some(position? - place.at))
                    .unwrap_or(match by {
                        Some(LinkKind::Shaft) => place.axis,
                        _ => place.along,
                    });
                let put = snap::beside(&spec.part, (&other.spec.part, place), by, toward)?;
                if let Some(by) = put.by {
                    spec.links.push(PartLink::new(to, by));
                }
                (put.at, put.turn)
            }
            _ => {
                let at = position.ok_or("donner `to` (une pièce) ou `position` ([x, y, z])")?;
                (at, DQuat::IDENTITY)
            }
        };
        let id = self.next_id();
        let label = spec.part.label();
        let name = arg::<String>(args, "name")?.unwrap_or_else(|| label.to_owned());
        let mut t = Transform3d {
            rotation: degrees(turn),
            ..Transform3d::default()
        };
        t.set_position(at);
        let mut components = se_ecs::SerializedComponents::new();
        for (key, value) in [
            ("Name", json!(name)),
            ("Transform3d", json!(t)),
            ("MachinePart", json!(spec)),
        ] {
            components.insert(key.into(), value);
        }
        let command = Command::CreateEntity {
            id: Some(id),
            components,
            scene_order: None,
        };
        self.execute(client, "machine_part", command)?;
        let value = self.machine_placed(id, at);
        Ok((vec![json_text(&value)], format!("{label} {} posé", id.0)))
    }

    /// Une pièce qu'on vient de poser ou de régler : son rapport, et le montage.
    fn machine_placed(&mut self, id: EntityId, at: DVec3) -> Value {
        let plant = Plant::build(se_machine::pieces(&mut self.engine.world), &Loose::new());
        let report = (plant.machines.iter())
            .find(|m| m.rank_of(id).is_some())
            .map(se_machine::Machine::report);
        let part = (report.as_ref()).and_then(|r| r.parts.iter().find(|p| p.id == id));
        json!({
            "id": id,
            "position": at.to_array().map(round),
            "ratio_to_source": part.and_then(|p| p.ratio).map(round),
            "machine_parts": report.as_ref().map_or(1, |r| r.parts.len()),
            "problems": faults(&plant.faults),
        })
    }

    fn machine_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let id =
            EntityId(arg(args, "id")?.ok_or("argument « id » manquant (machine_state les liste)")?);
        let list = se_machine::pieces(&mut self.engine.world);
        let (old, place) = piece(&list, id)?;
        let mut spec = old.spec.clone();
        let size: Map<String, Value> = arg(args, "size")?.unwrap_or_default();
        if let Some(kind) = arg::<String>(args, "kind")? {
            spec.part = part_of(&kind, &size)?;
        } else if !size.is_empty() {
            let mut value = serde_json::to_value(&spec.part).map_err(|e| e.to_string())?;
            if let Some(own) = value.as_object_mut().and_then(|o| o.values_mut().next())
                && let Some(own) = own.as_object_mut()
            {
                own.extend(size);
            }
            spec.part =
                serde_json::from_value(value).map_err(|e| format!("{} : {e}", old.called()))?;
            check(&spec.part)?;
        }
        if let Some(rope) = arg::<u64>(args, "rope")? {
            let PartKind::Drum { rope: own, .. } = &mut spec.part else {
                return Err(format!(
                    "{} n'enroule pas de corde : il faut un tambour (drum)",
                    old.called()
                ));
            };
            *own = Some(EntityId(rope));
        }
        spec.moves = arg::<u64>(args, "moves")?.map(EntityId).or(spec.moves);
        spec.material = arg(args, "material")?.or(spec.material);
        spec.unbreakable = arg(args, "unbreakable")?.unwrap_or(spec.unbreakable);
        let mut commands = Vec::new();
        if arg::<bool>(args, "repair")?.unwrap_or(false) {
            spec.broken = false;
            let world = &mut self.engine.world;
            // Les dents sautées sont comptées dans l'état : une pièce neuve n'en a pas.
            if find_entity(world, id)
                .is_some_and(|e| world.get::<se_ecs::MachineState>(e).is_some())
            {
                commands.push(Command::RemoveComponent {
                    id,
                    name: "MachineState".into(),
                });
            }
        }
        let mut moves = Vec::new();
        if (spec.part.pitch_radius() - old.spec.part.pitch_radius()).abs() > 1e-6 {
            moves = snap::resize(&list, id, &spec.part);
        }
        let world = &mut self.engine.world;
        commands.extend(moves.iter().filter_map(|(id, by)| shift(world, *id, *by)));
        let value = serde_json::to_value(&spec).map_err(|e| e.to_string())?;
        commands.push(Command::SetComponent {
            id,
            name: "MachinePart".into(),
            value,
        });
        let label = spec.part.label();
        // Une scie remplacée par une meule ne s'appelle plus « scie », ni une roue de 36 agrandie.
        let world = &mut self.engine.world;
        let named = find_entity(world, id).and_then(|e| world.get::<Name>(e));
        let renamed = match (&old.spec.part, &spec.part) {
            (PartKind::Gear { teeth: a, .. }, PartKind::Gear { teeth: b, .. }) => {
                [format!("roue de {a}"), format!("roue de {b}")]
            }
            (a, b) => [a.label().to_owned(), b.label().to_owned()],
        };
        if named.is_some_and(|n| n.0 == renamed[0]) && renamed[0] != renamed[1] {
            commands.push(Command::SetComponent {
                id,
                name: "Name".into(),
                value: json!(renamed[1]),
            });
        }
        self.execute(
            client,
            "machine_set",
            Command::Batch {
                label: format!("régler {label}"),
                commands,
            },
        )?;
        let own = (moves.iter().find(|(i, _)| *i == id)).map_or(DVec3::ZERO, |(_, by)| *by);
        let mut value = self.machine_placed(id, place.at + own);
        value["part"] = json!(spec.part);
        value["moved"] = moves.iter().map(|(id, _)| json!(id)).collect();
        Ok((vec![json_text(&value)], format!("{label} {} réglé", id.0)))
    }

    fn machine_snap(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let list = se_machine::pieces(&mut self.engine.world);
        let id = arg::<u64>(args, "id")?.map(EntityId);
        let to = arg::<u64>(args, "to")?.map(EntityId);
        let mut commands = Vec::new();
        let mut moved = Vec::new();
        match (id, to) {
            (Some(id), Some(to)) => {
                let (own, at) = piece(&list, id)?;
                let (other, place) = piece(&list, to)?;
                let by = (own.spec.links.iter().find(|l| l.to == to)).map(|l| l.by);
                let put = snap::beside(
                    &own.spec.part,
                    (&other.spec.part, &place),
                    by,
                    at.at - place.at,
                )?;
                let world = &mut self.engine.world;
                let entity = find_entity(world, id).ok_or("pièce disparue")?;
                let mut t = world
                    .get::<Transform3d>(entity)
                    .copied()
                    .unwrap_or_default();
                t.set_position(put.at);
                t.rotation = degrees(put.turn);
                commands.push(Command::SetComponent {
                    id,
                    name: "Transform3d".into(),
                    value: json!(t),
                });
                if let (None, Some(by)) = (by, put.by) {
                    let mut spec = own.spec.clone();
                    spec.links.push(PartLink::new(to, by));
                    commands.push(Command::SetComponent {
                        id,
                        name: "MachinePart".into(),
                        value: json!(spec),
                    });
                }
                moved.push((id, put.at - at.at));
            }
            (None, Some(_)) => return Err("`to` va avec `id`, la pièce à poser contre elle".into()),
            (only, None) => {
                if let Some(id) = only {
                    piece(&list, id)?;
                }
                let world = &mut self.engine.world;
                for (id, by) in snap::settle(list) {
                    if only.is_none_or(|o| o == id) {
                        commands.extend(shift(world, id, by));
                        moved.push((id, by));
                    }
                }
            }
        }
        if !commands.is_empty() {
            self.execute(
                client,
                "machine_snap",
                Command::Batch {
                    label: "caler les pièces".into(),
                    commands,
                },
            )?;
        }
        let text = format!("{} pièces calées", moved.len());
        let moved: Vec<Value> = (moved.iter())
            .map(|(id, by)| json!({ "id": id, "moved_m": by.to_array().map(round) }))
            .collect();
        let value = json!({ "moved": moved, "problems": self.machine_faults() });
        Ok((vec![json_text(&value)], text))
    }

    fn machine_state(&mut self, args: &Map<String, Value>) -> Out {
        let id = arg::<u64>(args, "id")?.map(EntityId);
        let list = se_machine::pieces(&mut self.engine.world);
        if let Some(id) = id {
            piece(&list, id)?;
        }
        let running = (self.engine.world.get_resource::<Machines>())
            .is_some_and(|m| !m.all().is_empty() || !m.faults().is_empty());
        // Sans partie lancée, ou en pause après un changement, le montage se vérifie quand même.
        let still = (!running || self.run.paused).then(|| Plant::build(list, &Loose::new()));
        let world = &self.engine.world;
        let live = world.get_resource::<Machines>();
        let (all, bad) = match (&still, live) {
            (Some(p), Some(m)) if running => (m.all(), &p.faults[..]),
            (Some(p), _) => (&p.machines[..], &p.faults[..]),
            (None, Some(m)) => (m.all(), m.faults()),
            _ => (&[][..], &[][..]),
        };
        let machines: Vec<Value> = all
            .iter()
            .filter(|m| id.is_none_or(|id| m.rank_of(id).is_some()))
            .take(MOST)
            .map(|m| {
                let r = m.report();
                let parts: Vec<Value> = r
                    .parts
                    .iter()
                    .map(|p| {
                        let mut v = json!({
                            "id": p.id,
                            "name": p.name,
                            "kind": p.kind,
                            "effort": round(p.effort),
                            "watts": round(p.watts),
                        });
                        let mut put = |key: &str, x: Option<Value>| {
                            if let Some(x) = x {
                                v[key] = x;
                            }
                        };
                        put("rpm", p.rpm.map(|x| json!(round(x))));
                        put("speed_and_place", p.sliding.map(|x| json!(x.map(round))));
                        put("ratio_to_source", p.ratio.map(|x| json!(round(x))));
                        put("breaks_at", p.breaks_at.map(|x| json!(round(x))));
                        put(
                            "oil_bar_celsius_spilled",
                            p.oil.map(|x| json!(x.map(round))),
                        );
                        put("note", p.note.clone().map(Value::from));
                        v
                    })
                    .collect();
                json!({
                    "why": r.why,
                    "pace_percent": (r.pace * 100.0).round(),
                    "watts": { "received": round(r.watts[0]), "useful": round(r.watts[1]),
                               "lost": round(r.watts[2]) },
                    "stopped": r.asleep,
                    "parts": parts,
                })
            })
            .collect();
        let text = (machines.first())
            .and_then(|m| m["why"].as_str())
            .unwrap_or("aucune machine : machine_create")
            .to_owned();
        let mut value = json!({
            "machines": machines,
            "problems": faults(bad),
            "units": "effort : N·m pour une pièce qui tourne, N pour une pièce qui coulisse",
        });
        if !running {
            for m in value["machines"].as_array_mut().into_iter().flatten() {
                m["why"] = json!("elle n'a pas encore tourné");
            }
            value["warning"] = json!("la partie n'a pas encore tourné : run ou step, puis relire");
        }
        Ok((vec![json_text(&value)], text))
    }
}
