//! Outils MCP de la navigation à étages (phase 137) : `nav_tower_create`, `nav_link_add`,
//! `nav_door_add`, `nav_door_set`, `nav_elevator_add`, `crowd_goto`.
//!
//! Tout est fait d'entités ordinaires créées par `Command` : un undo retire l'immeuble, la
//! porte ou l'échelle, et le navmesh se répare au tick suivant.

use glam::Vec3;
use se_command::{Command, EntityId};
use se_ecs::{SerializedComponents, Transform3d};
use se_nav::{DoorMotion, NavAgent, NavDoor, NavElevator, NavLink, NavLinkKind, NavWorld};
use se_populate::{Tower, TowerParams};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::populate::arg_f32;
use crate::tools::object;
use crate::{Permission, ToolContent, ToolDef, ToolHints};

/// Position `[x, z]` ou `[x, y, z]`.
pub(crate) fn position_schema() -> Value {
    json!({ "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 })
}

/// Position donnée par l'IA : `y` absent si elle n'a donné que `[x, z]`.
pub(crate) fn arg_position(
    args: &Map<String, Value>,
    key: &str,
) -> Result<Option<(Vec3, bool)>, String> {
    let Some(v) = args.get(key).filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    let numbers: Option<Vec<f32>> = v.as_array().and_then(|a| {
        a.iter()
            .map(|x| x.as_f64().map(|f| f as f32))
            .collect::<Option<Vec<_>>>()
    });
    match numbers.as_deref() {
        Some([x, z]) => Ok(Some((Vec3::new(*x, 0.0, *z), false))),
        Some([x, y, z]) => Ok(Some((Vec3::new(*x, *y, *z), true))),
        _ => Err(format!(
            "argument « {key} » : [x, y, z] (ou [x, z] au niveau du sol) attendu, reçu {v}"
        )),
    }
}

pub(crate) fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "nav_tower_create",
            description: "Crée un immeuble à étages où les PNJ marchent vraiment : dalles, escalier, ascenseur, cloisons, portes qui s'ouvrent toutes seules, façades ouvertes. `position` [x, y, z] (centre au sol), `yaw` (degrés, entrée vers −Z à 0), `size` [largeur, profondeur] (défaut [16, 14]), `floors` = étages au-dessus du rez-de-chaussée (défaut 5), `floor_height` (3 m), `stairs`, `elevator`, `rooms` (défaut true), `elevator_capacity` (8). Renvoie la hauteur et le centre de la grande pièce de chaque étage. Ensuite : nav_build, crowd_spawn, crowd_goto. Annulable d'un undo.",
            schema: object(
                json!({
                    "position": position_schema(),
                    "yaw": { "type": "number" },
                    "size": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "floors": { "type": "integer", "minimum": 1, "maximum": 60 },
                    "floor_height": { "type": "number", "minimum": 2.6, "maximum": 6 },
                    "stairs": { "type": "boolean" },
                    "elevator": { "type": "boolean" },
                    "rooms": { "type": "boolean" },
                    "elevator_capacity": { "type": "integer", "minimum": 1, "maximum": 64 }
                }),
                &[],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "nav_link_add",
            description: "Relie deux endroits que la marche ne relie pas : `kind` « ladder » (échelle, barreaux visibles), « jump » (saut balistique, vers le haut, le bas ou par-dessus un vide), « climb » (paroi, arbre, corde ; `over` : hauteur du mur à passer par-dessus) ou « swim » (eau à traverser à la nage, d'une berge à l'autre). Un objet `Climbable` se grimpe sans passage à poser. `from` et `to` [x, y, z] : pieds de l'agent au départ et à l'arrivée. `one_way` (défaut false), `speed` (m/s : échelle 0,6, paroi 0,17, nage 1, par défaut), `max_radius` (agents plus larges refusés, 0 = tous). Les chemins l'empruntent dès le tick suivant. Annulable.",
            schema: object(
                json!({
                    "kind": { "type": "string", "enum": ["ladder", "jump", "climb", "swim"] },
                    "over": { "type": "number", "minimum": 0 },
                    "from": position_schema(),
                    "to": position_schema(),
                    "one_way": { "type": "boolean" },
                    "speed": { "type": "number", "exclusiveMinimum": 0 },
                    "max_radius": { "type": "number", "minimum": 0 },
                    "name": { "type": "string" }
                }),
                &["kind", "from", "to"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "nav_door_add",
            description: "Pose une porte dans une ouverture : les PNJ l'ouvrent en arrivant, attendent qu'elle s'efface, elle se referme derrière eux. `position` [x, y, z] : milieu du seuil, au sol. `yaw` : 0 = porte le long de X. `width` (1 m), `height` (2,1 m), `motion` « slide » (coulissante, défaut) ou « swing » (battante : le PNJ la pousse de la main, elle s'ouvre en s'éloignant de lui), `locked` : verrouillée, c'est un mur et les chemins la contournent. Annulable.",
            schema: object(
                json!({
                    "position": position_schema(),
                    "yaw": { "type": "number" },
                    "width": { "type": "number", "exclusiveMinimum": 0 },
                    "height": { "type": "number", "exclusiveMinimum": 0 },
                    "motion": { "type": "string", "enum": ["slide", "swing"] },
                    "locked": { "type": "boolean" },
                    "name": { "type": "string" }
                }),
                &["position"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "nav_door_set",
            description: "Change une porte NavDoor existante (`id`) : `locked` true ou false (verrouillée, elle devient un mur pour la navigation), `open: true` l'ouvre (elle se referme ensuite seule, sauf avec `stay: true`), `open: false` la ferme. En jeu, un joueur l'ouvre et la ferme avec E. Annulable.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 0 },
                    "locked": { "type": "boolean" },
                    "open": { "type": "boolean" },
                    "stay": { "type": "boolean" }
                }),
                &["id"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "nav_elevator_add",
            description: "Ajoute un ascenseur : une cabine qui dessert `stops` (hauteurs du sol en mètres, au moins 2, de bas en haut) en `position` [x, z]. Les PNJ attendent devant (côté −Z, tourné par `yaw`), montent dans l'ordre, descendent à leur étage, et prennent l'escalier s'il y a trop de monde. `size` [largeur, profondeur] de la cabine (défaut [2, 2]), `capacity` (8), `speed` (1,6 m/s). Il faut un trou dans les dalles à cet endroit et un sol devant la porte à chaque arrêt. Annulable.",
            schema: object(
                json!({
                    "position": position_schema(),
                    "stops": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 100 },
                    "yaw": { "type": "number" },
                    "size": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "capacity": { "type": "integer", "minimum": 1, "maximum": 64 },
                    "speed": { "type": "number", "exclusiveMinimum": 0 },
                    "name": { "type": "string" }
                }),
                &["position", "stops"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "crowd_goto",
            description: "Envoie des PNJ (NavAgent) à une destination, à n'importe quel étage : `destination` [x, y, z] (y = hauteur du sol visé). Chacun reçoit sa place dans un rectangle de demi-tailles `spread` [x, z] (défaut selon le nombre). `ids` : seulement ceux-là, sinon tous. `abilities` {ladders, jumps, elevators, climbs, swims} : ce qu'ils ont le droit d'emprunter. Ils ne se promènent plus ensuite. Suivre avec crowd_status. Annulable.",
            schema: object(
                json!({
                    "destination": position_schema(),
                    "spread": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 },
                    "ids": { "type": "array", "items": { "type": "integer" } },
                    "abilities": { "type": "object" }
                }),
                &["destination"],
            ),
            permission: Permission::Scenes,
            hints: ToolHints::SET,
        },
    ]
}

pub(crate) fn cube_if_missing(root: &std::path::Path) -> Option<Command> {
    let path = root.join(se_building::CUBE_MODEL);
    (!path.exists()).then(|| Command::WriteFile {
        path: path.to_string_lossy().into_owned(),
        contents: Some(se_building::cube_glb()),
    })
}

pub(crate) fn create(components: SerializedComponents) -> Command {
    Command::CreateEntity {
        id: None,
        components,
        scene_order: None,
    }
}

/// Boîte affichée par le cube unité.
pub(crate) fn box_entity(
    name: &str,
    center: Vec3,
    yaw: f32,
    size: Vec3,
    tint: [f32; 4],
) -> SerializedComponents {
    let mut c = SerializedComponents::new();
    c.insert("Name".into(), json!(name));
    c.insert(
        "Transform3d".into(),
        json!({"translation": center, "rotation": [0.0, yaw, 0.0], "scale": size}),
    );
    c.insert(
        "Model3d".into(),
        json!({"model": se_building::CUBE_MODEL, "tint": tint}),
    );
    c
}

pub(crate) fn text_arg<'a>(args: &'a Map<String, Value>, key: &str, default: &'a str) -> &'a str {
    args.get(key).and_then(Value::as_str).unwrap_or(default)
}

fn pair_arg(args: &Map<String, Value>, key: &str) -> Result<Option<[f32; 2]>, String> {
    args.get(key)
        .filter(|v| !v.is_null())
        .map(|v| {
            serde_json::from_value(v.clone())
                .map_err(|_| format!("argument « {key} » : [x, z] attendu, reçu {v}"))
        })
        .transpose()
}

pub(crate) fn reply(value: &Value, text: String) -> Out {
    Ok((
        vec![json_text(value), ToolContent::Text(text.clone())],
        text,
    ))
}

/// Longueur maximale d'une échelle ou d'un saut (m).
const MAX_LINK_LENGTH: f32 = 200.0;

impl ToolContext<'_> {
    /// Hauteur du sol sous une position donnée sans `y`.
    fn on_ground(&self, (p, has_y): (Vec3, bool)) -> Vec3 {
        if has_y {
            return p;
        }
        let y = self
            .engine
            .world
            .get_resource::<NavWorld>()
            .map_or(0.0, |n| n.mesh.height(glam::Vec2::new(p.x, p.z)));
        Vec3::new(p.x, y, p.z)
    }

    pub(crate) fn required_position(
        &self,
        args: &Map<String, Value>,
        key: &str,
    ) -> Result<Vec3, String> {
        arg_position(args, key)?
            .map(|p| self.on_ground(p))
            .ok_or_else(|| format!("argument « {key} » manquant ([x, y, z] attendu)"))
    }

    pub(crate) fn install_levels(&mut self) -> Result<(), String> {
        crate::populate::install_populate(self.engine).map_err(|e| e.to_string())?;
        // Le serveur et l'éditeur ont déjà la physique 3D ; un outil seul, non.
        if !self.engine.registry.contains("Collider3d") {
            se_physics::register_physics3d_components(&mut self.engine.registry)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    fn nav_tower_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_levels()?;
        let mut fields = args.clone();
        fields.remove("position");
        let mut params: TowerParams = serde_json::from_value(Value::Object(fields))
            .map_err(|e| format!("réglages de l'immeuble invalides : {e}"))?;
        if let Some(p) = arg_position(args, "position")? {
            params.position = self.on_ground(p);
        }
        let tower = Tower::generate(params).map_err(|e| e.to_string())?;
        let mut commands: Vec<Command> = cube_if_missing(self.assets_root).into_iter().collect();
        for part in &tower.parts {
            let c = part.components(se_building::CUBE_MODEL);
            commands.push(create(c.into_iter().collect()));
        }
        let count = tower.parts.len();
        self.execute(
            client,
            "nav_tower_create",
            Command::Batch {
                label: format!("immeuble de {} étages", tower.params.floors),
                commands,
            },
        )?;
        let floors: Vec<Value> = (0..=tower.params.floors)
            .map(|k| json!({"floor": k, "y": tower.floor_y(k), "room_center": tower.room(k)}))
            .collect();
        let value = json!({
            "entities": count,
            "floors": floors,
            "room_half": tower.room_half(),
            "entrance": tower.world(glam::Vec2::new(0.0, -tower.params.size.y * 0.5 - 1.5), 0),
        });
        reply(
            &value,
            format!(
                "immeuble créé : rez-de-chaussée + {} étages, {count} pièces. Suite : nav_build (zone autour de l'immeuble), crowd_spawn, puis crowd_goto vers « room_center » d'un étage",
                tower.params.floors
            ),
        )
    }

    /// Passages dont un bout n'est pas sur le navmesh, après synchronisation.
    fn link_warning(&mut self, id: Option<u64>) -> Option<String> {
        se_nav::nav_sync_obstacles(&mut self.engine.world);
        let Some(nav) = self.engine.world.get_resource::<NavWorld>() else {
            return Some("pas encore de navmesh : appelez nav_build".to_owned());
        };
        let broken = nav.mesh.broken_links();
        let link = broken.iter().find(|l| Some(l.key) == id)?;
        let missing = |p: Vec3| {
            nav.mesh
                .locate(p, 1.0)
                .is_none_or(|n| (n.height - p.y).abs() > 1.0)
        };
        let end = if missing(link.from) {
            link.from
        } else {
            link.to
        };
        let floors = nav.mesh.floors(glam::Vec2::new(end.x, end.z));
        Some(format!(
            "attention : aucun sol marchable à moins de 1 m de [{:.1}, {:.1}, {:.1}] (sols à cet endroit : {floors:?}) ; ce passage ne sert pas encore",
            end.x, end.y, end.z
        ))
    }

    fn nav_link_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_levels()?;
        let kind = match text_arg(args, "kind", "") {
            "ladder" => NavLinkKind::Ladder,
            "jump" => NavLinkKind::Jump,
            "climb" => NavLinkKind::Climb,
            "swim" => NavLinkKind::Swim,
            other => {
                return Err(format!(
                    "argument « kind » : « ladder », « jump », « climb » ou « swim » attendu, reçu « {other} » (ascenseur : nav_elevator_add)"
                ));
            }
        };
        let from = self.required_position(args, "from")?;
        let to = self.required_position(args, "to")?;
        // Les barreaux sont des entités : une échelle sans fin épuiserait la mémoire.
        if (to - from).length() > MAX_LINK_LENGTH {
            return Err(format!(
                "passage de {:.0} m entre « from » et « to » : {MAX_LINK_LENGTH} m au plus",
                (to - from).length()
            ));
        }
        let d = NavLink::default();
        let link = NavLink {
            kind,
            to: to - from,
            bidirectional: args.get("one_way").and_then(Value::as_bool) != Some(true),
            speed: arg_f32(
                args,
                "speed",
                match kind {
                    NavLinkKind::Climb => se_physics::WALL_SPEED,
                    NavLinkKind::Swim => 1.0,
                    _ => d.speed,
                },
            ),
            max_radius: arg_f32(args, "max_radius", 0.0),
            over: arg_f32(args, "over", 0.0),
        };
        let name = text_arg(
            args,
            "name",
            match kind {
                NavLinkKind::Ladder => "échelle",
                NavLinkKind::Climb => "escalade",
                NavLinkKind::Swim => "nage",
                _ => "saut",
            },
        )
        .to_owned();
        let mut commands: Vec<Command> = Vec::new();
        let mut c = SerializedComponents::new();
        c.insert("Name".into(), json!(name));
        c.insert("Transform3d".into(), json!({"translation": from}));
        c.insert("NavLink".into(), json!(link));
        if kind == NavLinkKind::Ladder {
            commands.extend(cube_if_missing(self.assets_root));
            // Montants et barreaux, entre l'agent et le mur.
            let (low, high) = if to.y >= from.y {
                (from, to)
            } else {
                (to, from)
            };
            let side = Vec3::new(high.x - low.x, 0.0, high.z - low.z).normalize_or(Vec3::NEG_Z);
            let base = low + side * 0.32;
            let across = side.cross(Vec3::Y);
            let yaw = (-across.z).atan2(across.x).to_degrees();
            let height = high.y - low.y + 0.9;
            let steel = [0.35, 0.36, 0.4, 1.0];
            for s in [-0.24_f32, 0.24] {
                let center = base + across * s + Vec3::Y * height * 0.5;
                let size = Vec3::new(0.05, height, 0.05);
                commands.push(create(box_entity("montant", center, yaw, size, steel)));
            }
            let rungs = ((high.y - low.y) / 0.3).floor() as u32;
            for i in 1..=rungs {
                let center = base + Vec3::Y * 0.3 * i as f32;
                let size = Vec3::new(0.48, 0.035, 0.035);
                commands.push(create(box_entity("barreau", center, yaw, size, steel)));
            }
        }
        // En dernier : l'identifiant renvoyé est celui du passage.
        commands.push(create(c));
        let out = self.execute(
            client,
            "nav_link_add",
            Command::Batch {
                label: name.clone(),
                commands,
            },
        )?;
        let id = self.last_with::<NavLink>().or(out["id"].as_u64());
        let warning = self.link_warning(id);
        let mut text = format!("{name} posé(e) de {from} à {to}");
        if let Some(w) = &warning {
            text = format!("{text} ; {w}");
        }
        reply(&json!({"id": id, "warning": warning}), text)
    }

    /// Dernière entité créée qui porte le composant `C`.
    fn last_with<C: se_ecs::component::Component>(&mut self) -> Option<u64> {
        self.engine
            .world
            .query_filtered::<&EntityId, se_ecs::query::With<C>>()
            .iter(&self.engine.world)
            .map(|id| id.0)
            .max()
    }

    fn nav_door_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_levels()?;
        let base = self.required_position(args, "position")?;
        let (w, h) = (arg_f32(args, "width", 1.0), arg_f32(args, "height", 2.1));
        if !(w > 0.2 && w < 20.0 && h > 0.2 && h < 20.0) {
            return Err(format!(
                "« width » = {w}, « height » = {h} : entre 0,2 et 20 m attendu"
            ));
        }
        let motion = match text_arg(args, "motion", "slide") {
            "slide" => DoorMotion::Slide,
            "swing" => DoorMotion::Swing,
            other => {
                return Err(format!(
                    "argument « motion » : « slide » ou « swing » attendu, reçu « {other} »"
                ));
            }
        };
        let half = Vec3::new(w * 0.5, h * 0.5, 0.03);
        let door = NavDoor {
            half_extents: half,
            motion,
            locked: args.get("locked").and_then(Value::as_bool) == Some(true),
            ..NavDoor::default()
        };
        let mut c = box_entity(
            text_arg(args, "name", "porte"),
            base + Vec3::Y * half.y,
            arg_f32(args, "yaw", 0.0),
            half * 2.0,
            [0.5, 0.3, 0.16, 1.0],
        );
        let collider = json!({"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}});
        c.insert("Collider3d".into(), collider);
        c.insert("RigidBody3d".into(), json!({"kind": "kinematic"}));
        c.insert("NavDoor".into(), json!(door));
        let mut commands: Vec<Command> = cube_if_missing(self.assets_root).into_iter().collect();
        commands.push(create(c));
        self.execute(
            client,
            "nav_door_add",
            Command::Batch {
                label: "porte".to_owned(),
                commands,
            },
        )?;
        se_nav::nav_sync_obstacles(&mut self.engine.world);
        let id = self.last_with::<NavDoor>();
        reply(
            &json!({"id": id, "locked": door.locked}),
            format!(
                "porte de {w:.1} × {h:.1} m posée en {base}{}",
                if door.locked { ", verrouillée" } else { "" }
            ),
        )
    }

    fn nav_door_set(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_levels()?;
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("argument « id » manquant (entité NavDoor)")?;
        let mut q = self.engine.world.query::<(&EntityId, &NavDoor)>();
        let doors: Vec<(u64, NavDoor)> = q
            .iter(&self.engine.world)
            .map(|(id, d)| (id.0, *d))
            .collect();
        let Some((_, mut door)) = doors.iter().find(|(d, _)| *d == id).copied() else {
            let mut ids: Vec<u64> = doors.iter().map(|(d, _)| *d).collect();
            ids.sort_unstable();
            return Err(format!("porte {id} introuvable ; portes : {ids:?}"));
        };
        if let Some(locked) = args.get("locked").and_then(Value::as_bool) {
            door.locked = locked;
        }
        let flag = |key: &str| args.get(key).and_then(Value::as_bool);
        if let Some(open) = flag("open") {
            door.set_open(open && flag("stay") == Some(true));
            door.request = open;
        }
        self.execute(
            client,
            "nav_door_set",
            Command::SetComponent {
                id: EntityId(id),
                name: "NavDoor".into(),
                value: json!(door),
            },
        )?;
        se_nav::nav_sync_obstacles(&mut self.engine.world);
        reply(
            &json!({"id": id, "locked": door.locked, "opening": door.request}),
            format!(
                "porte {id} : {}{}",
                if door.locked {
                    "verrouillée"
                } else {
                    "déverrouillée"
                },
                if door.request {
                    ", ouverture demandée"
                } else {
                    ""
                }
            ),
        )
    }

    fn nav_elevator_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_levels()?;
        let (position, _) =
            arg_position(args, "position")?.ok_or("argument « position » manquant ([x, z])")?;
        let stops: Vec<f32> = args
            .get("stops")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .ok_or("argument « stops » : liste de hauteurs en mètres attendue, ex. [0, 3, 6]")?;
        if stops.len() < 2 || stops.windows(2).any(|w| w[1] - w[0] < 0.5) {
            return Err(format!(
                "« stops » = {stops:?} : au moins 2 hauteurs croissantes, espacées de 0,5 m ou plus"
            ));
        }
        let size = pair_arg(args, "size")?.unwrap_or([2.0, 2.0]);
        if !(size[0] >= 0.8 && size[1] >= 0.8) {
            return Err(format!(
                "« size » = {size:?} : au moins 0,8 m de côté attendu"
            ));
        }
        let d = NavElevator::default();
        let elevator = NavElevator {
            half_extents: glam::Vec2::new(size[0], size[1]) * 0.5,
            floor_offset: 0.05,
            speed: arg_f32(args, "speed", d.speed),
            capacity: args
                .get("capacity")
                .and_then(Value::as_u64)
                .map_or(d.capacity, |c| c.clamp(1, 64) as u32),
            stops: stops.clone(),
            ..d
        };
        let mut c = box_entity(
            text_arg(args, "name", "ascenseur"),
            Vec3::new(position.x, stops[0] - 0.05, position.z),
            arg_f32(args, "yaw", 0.0),
            Vec3::new(size[0], 0.1, size[1]),
            [0.95, 0.55, 0.15, 1.0],
        );
        let collider = json!({"shape": {"box": {"half_extents": [0.5, 0.5, 0.5]}}});
        c.insert("Collider3d".into(), collider);
        c.insert("RigidBody3d".into(), json!({"kind": "kinematic"}));
        c.insert("NavElevator".into(), json!(elevator));
        let mut commands: Vec<Command> = cube_if_missing(self.assets_root).into_iter().collect();
        commands.push(create(c));
        self.execute(
            client,
            "nav_elevator_add",
            Command::Batch {
                label: "ascenseur".to_owned(),
                commands,
            },
        )?;
        let id = self.last_with::<NavElevator>();
        let warning = self.link_warning(id);
        let mut text = format!("ascenseur posé, {} arrêts", stops.len());
        if let Some(w) = &warning {
            text = format!("{text} ; {w}");
        }
        reply(&json!({"id": id, "stops": stops, "warning": warning}), text)
    }

    fn crowd_goto(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_levels()?;
        let to = self.required_position(args, "destination")?;
        let ids: Option<Vec<u64>> = args
            .get("ids")
            .cloned()
            .map(|v| serde_json::from_value(v).map_err(|e| format!("argument « ids » : {e}")))
            .transpose()?;
        let mut q = self.engine.world.query::<(
            &EntityId,
            &NavAgent,
            Option<&Transform3d>,
            Option<&se_nav::NavWander>,
        )>();
        let mut found: Vec<(u64, NavAgent, bool)> = q
            .iter(&self.engine.world)
            .filter(|(id, ..)| ids.as_ref().is_none_or(|l| l.contains(&id.0)))
            .map(|(id, a, _, w)| (id.0, a.clone(), w.is_some()))
            .collect();
        found.sort_by_key(|(id, ..)| *id);
        if found.is_empty() {
            return Err("aucun PNJ (NavAgent) à envoyer : crowd_spawn en crée".to_owned());
        }
        let n = found.len();
        let side = (n as f32).sqrt().ceil();
        let spread = pair_arg(args, "spread")?.unwrap_or([side * 0.4, side * 0.4]);
        let Some(nav) = self.engine.world.get_resource::<NavWorld>() else {
            return Err("navmesh absent : appelez d'abord nav_build".to_owned());
        };
        let abilities = args
            .get("abilities")
            .cloned()
            .map(|v| serde_json::from_value(v).map_err(|e| format!("« abilities » : {e}")))
            .transpose()?;
        let Some(center) = nav
            .mesh
            .locate(to, 4.0)
            .filter(|p| (p.height - to.y).abs() < 1.0)
        else {
            return Err(format!(
                "aucun sol marchable près de {to} ; sols à cet endroit : {:?}",
                nav.mesh.floors(glam::Vec2::new(to.x, to.z))
            ));
        };
        let mut commands = Vec::new();
        for (i, (id, mut agent, wanders)) in found.into_iter().enumerate() {
            let at = |k: usize, half: f32| {
                if side <= 1.0 {
                    0.0
                } else {
                    (k as f32 / (side - 1.0) * 2.0 - 1.0) * half
                }
            };
            let columns = side as usize;
            let place = to + Vec3::new(at(i % columns, spread[0]), 0.0, at(i / columns, spread[1]));
            let place = nav
                .mesh
                .locate(place, 3.0)
                .filter(|p| (p.height - center.height).abs() < 1.0)
                .unwrap_or(center);
            agent.destination = Some(place.world());
            agent.arrive_radius = agent.arrive_radius.min(0.6);
            if let Some(a) = abilities {
                agent.abilities = a;
            }
            commands.push(Command::SetComponent {
                id: EntityId(id),
                name: "NavAgent".into(),
                value: json!(agent),
            });
            if wanders {
                commands.push(Command::RemoveComponent {
                    id: EntityId(id),
                    name: "NavWander".into(),
                });
            }
        }
        self.execute(
            client,
            "crowd_goto",
            Command::Batch {
                label: format!("{n} PNJ en route"),
                commands,
            },
        )?;
        reply(
            &json!({"sent": n, "destination": center.world()}),
            format!(
                "{n} PNJ envoyés en {} ; run / step puis crowd_status",
                center.world()
            ),
        )
    }

    /// Outils de ce module ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_nav_levels(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "nav_tower_create" => self.nav_tower_create(client, args),
            "nav_link_add" => self.nav_link_add(client, args),
            "nav_door_add" => self.nav_door_add(client, args),
            "nav_door_set" => self.nav_door_set(client, args),
            "nav_elevator_add" => self.nav_elevator_add(client, args),
            "crowd_goto" => self.crowd_goto(client, args),
            _ => return self.call_action(client, tool, args),
        })
    }
}
