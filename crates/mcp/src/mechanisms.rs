//! `mechanism_create` (phase 116) : une porte, un pont de corde, une grue ou une corde en un
//! appel. Rien de spécial n'est caché dedans : des entités ordinaires, reliées par des
//! articulations que `joint_set` règle ensuite.

use glam::{Quat, Vec3};
use se_command::{Command, EntityId, IdAllocator, assign_ids};
use se_ecs::SerializedComponents;
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, ToolContext, json_text};
use crate::nav_levels::{cube_if_missing, position_schema};
use crate::tools::object;
use crate::{Permission, ToolDef, ToolHints};

const KINDS: [&str; 4] = ["door", "rope_bridge", "crane", "rope"];

/// Densités (kg/m³) : chêne, chanvre, et acier creux d'une charpente de grue.
const OAK: f32 = 700.0;
const HEMP: f32 = 1400.0;
const FRAME: f32 = 800.0;

const WOOD: [f32; 4] = [0.36, 0.21, 0.1, 1.0];
const CORD: [f32; 4] = [0.5, 0.38, 0.2, 1.0];
const YELLOW: [f32; 4] = [0.85, 0.55, 0.05, 1.0];
const STEEL: [f32; 4] = [0.2, 0.21, 0.23, 1.0];

/// Entités qu'un mécanisme peut créer au plus.
const MAX_PARTS: f32 = 400.0;

pub(crate) fn def() -> ToolDef {
    let positive =
        |what: &str| json!({ "type": "number", "exclusiveMinimum": 0, "description": what });
    ToolDef {
        name: "mechanism_create",
        description: "Crée un mécanisme qui marche tout de suite. `door` : porte battante sur gonds (`position` au milieu du seuil, `yaw`, `width` 0,9, `height` 2,1). `rope_bridge` : pont de planches et de cordes entre `from` et `to` (`width` 1,5, `sag` : creux au milieu, 6 % de la longueur par défaut). `crane` : grue à flèche tournante, chariot et crochet au bout d'un câble (`position`, `yaw`, `height` 8, `reach` 8). `rope` : corde de morceaux articulés pendue à `from`, attachée aussi à `to` si on le donne (`length`) ; pour attacher ou lever un objet, une vraie corde : rope_create ; pour un pont suspendu à câbles : bridge_create. Renvoie l'ID de chaque partie et la façon de la commander avec joint_set. Un seul undo enlève tout.",
        schema: object(
            json!({
                "kind": { "type": "string", "enum": KINDS },
                "position": position_schema(),
                "from": position_schema(),
                "to": position_schema(),
                "yaw": { "type": "number", "description": "Orientation (°) ; 0 = le long de X" },
                "width": positive("Largeur (m)"),
                "height": positive("Hauteur (m)"),
                "reach": positive("Portée de la grue (m)"),
                "sag": positive("Creux du pont au milieu (m)"),
                "length": positive("Longueur de la corde (m)"),
                "break_force": positive("Force (N) qui casse une corde du pont ou la corde")
            }),
            &["kind"],
        ),
        permission: Permission::Scenes,
        hints: ToolHints::CHANGE,
    }
}

/// Boîte d'un mécanisme.
struct Part {
    id: EntityId,
    center: Vec3,
    turn: Quat,
    size: Vec3,
    components: SerializedComponents,
    links: Vec<Value>,
}

/// Mécanisme en construction.
struct Kit {
    alloc: IdAllocator,
    parts: Vec<Part>,
    lines: Vec<SerializedComponents>,
}

fn degrees(q: Quat) -> Vec3 {
    let (y, x, z) = q.to_euler(glam::EulerRot::YXZ);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

/// Entité affichée par le cube unité.
fn cube(name: &str, center: Vec3, turn: Quat, size: Vec3, tint: [f32; 4]) -> SerializedComponents {
    [
        ("Name".to_owned(), json!(name)),
        (
            "Transform3d".to_owned(),
            json!({ "translation": center, "rotation": degrees(turn), "scale": size }),
        ),
        (
            "Model3d".to_owned(),
            json!({ "model": se_building::CUBE_MODEL, "tint": tint }),
        ),
    ]
    .into_iter()
    .collect()
}

impl Kit {
    /// Ajoute une boîte solide. `density` nulle : immobile.
    fn part(
        &mut self,
        name: &str,
        center: Vec3,
        turn: Quat,
        size: Vec3,
        density: f32,
        tint: [f32; 4],
    ) -> usize {
        let mut components = cube(name, center, turn, size, tint);
        let mut collider = json!({ "shape": { "box": { "half_extents": [0.5, 0.5, 0.5] } } });
        if density > 0.0 {
            collider["density"] = json!(density);
            components.insert("RigidBody3d".into(), json!({}));
        }
        components.insert("Collider3d".into(), collider);
        self.parts.push(Part {
            id: self.alloc.allocate(),
            center,
            turn,
            size,
            components,
            links: Vec::new(),
        });
        self.parts.len() - 1
    }

    fn local(&self, part: usize, at: Vec3) -> Vec3 {
        let p = &self.parts[part];
        p.turn.inverse() * (at - p.center) / p.size
    }

    /// Relie `part` à `to` (le monde sans lui) ; `at` et `to_at` sont des points du monde.
    fn link(&mut self, part: usize, to: Option<usize>, at: Vec3, to_at: Vec3, mut settings: Value) {
        settings["anchor"] = json!(self.local(part, at));
        settings["to_anchor"] = json!(to.map_or(to_at, |t| self.local(t, to_at)));
        if let Some(to) = to {
            settings["to"] = json!(self.parts[to].id);
        }
        self.parts[part].links.push(settings);
    }

    /// Rend visible la dernière articulation de `part`.
    fn cable(&mut self, part: usize, name: &str, thickness: f32, tint: [f32; 4]) {
        let p = &self.parts[part];
        let mut c = cube(name, p.center, Quat::IDENTITY, Vec3::splat(thickness), tint);
        let index = p.links.len().saturating_sub(1);
        c.insert(
            "JointLine".into(),
            json!({ "joint": p.id, "index": index, "thickness": thickness }),
        );
        self.lines.push(c);
    }

    fn id(&self, part: usize) -> EntityId {
        self.parts[part].id
    }

    fn commands(self) -> Vec<Command> {
        let parts = self.parts.into_iter().map(|mut p| {
            if !p.links.is_empty() {
                p.components
                    .insert("Joints3d".into(), json!({ "links": p.links }));
            }
            Command::CreateEntity {
                id: Some(p.id),
                components: p.components,
                scene_order: None,
            }
        });
        let lines = self
            .lines
            .into_iter()
            .map(|components| Command::CreateEntity {
                id: None,
                components,
                scene_order: None,
            });
        parts.chain(lines).collect()
    }
}

/// Nombre donné par l'IA, ou rien.
fn number(args: &Map<String, Value>, key: &str) -> Result<Option<f32>, String> {
    match args.get(key).filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(v) => v
            .as_f64()
            .map(|f| Some(f as f32))
            .ok_or_else(|| format!("argument « {key} » : nombre attendu, reçu {v}")),
    }
}

fn size(
    args: &Map<String, Value>,
    key: &str,
    default: f32,
    low: f32,
    high: f32,
) -> Result<f32, String> {
    let v = number(args, key)?.unwrap_or(default);
    if (low..=high).contains(&v) {
        Ok(v)
    } else {
        Err(format!("« {key} » = {v} m (entre {low} et {high})"))
    }
}

fn door(kit: &mut Kit, foot: Vec3, turn: Quat, args: &Map<String, Value>) -> Result<Value, String> {
    let width = size(args, "width", 0.9, 0.3, 10.0)?;
    let height = size(args, "height", 2.1, 0.5, 10.0)?;
    // Un centimètre de jeu au sol : le panneau ne frotte pas.
    let center = foot + Vec3::Y * (height * 0.5 + 0.01);
    let panel = kit.part(
        "porte",
        center,
        turn,
        Vec3::new(width, height, 0.045),
        OAK,
        WOOD,
    );
    let hinge = center - turn * Vec3::X * (width * 0.5);
    let settings = json!({ "kind": "hinge", "limits": [-110, 110], "friction": 0.5 });
    kit.link(panel, None, hinge, hinge, settings);
    Ok(json!({
        "door": kit.id(panel),
        "how": "la pousser suffit ; l'ouvrir : joint_set motor {\"position\": 90} ; la libérer : motor null",
    }))
}

/// Points d'une parabole de creux `sag` entre `from` et `to`, espacés le long de la courbe.
struct Curve {
    points: Vec<(f32, Vec3)>,
}

impl Curve {
    const STEPS: usize = 2000;

    fn new(from: Vec3, to: Vec3, sag: f32) -> Self {
        let mut points = Vec::with_capacity(Self::STEPS + 1);
        let (mut length, mut last) = (0.0, from);
        for i in 0..=Self::STEPS {
            let t = i as f32 / Self::STEPS as f32;
            let p = from.lerp(to, t) - Vec3::Y * (4.0 * sag * t * (1.0 - t));
            length += p.distance(last);
            last = p;
            points.push((length, p));
        }
        Self { points }
    }

    fn length(&self) -> f32 {
        self.points.last().map_or(0.0, |p| p.0)
    }

    fn at(&self, s: f32) -> Vec3 {
        let i = self
            .points
            .partition_point(|p| p.0 < s)
            .clamp(1, self.points.len() - 1);
        let ((a, p), (b, q)) = (self.points[i - 1], self.points[i]);
        p.lerp(q, ((s - a) / (b - a).max(1e-9)).clamp(0.0, 1.0))
    }
}

fn break_force(args: &Map<String, Value>, settings: &mut Value) -> Result<(), String> {
    if let Some(force) = number(args, "break_force")? {
        settings["break_force"] = json!(force);
    }
    Ok(())
}

fn rope_bridge(
    kit: &mut Kit,
    from: Vec3,
    to: Vec3,
    args: &Map<String, Value>,
) -> Result<Value, String> {
    const DEPTH: f32 = 0.25;
    const THICK: f32 = 0.05;
    let span = from.distance(to);
    if (to - from).with_y(0.0).length() < 1.0 {
        return Err("pont trop court : `from` et `to` à moins d'un mètre à l'horizontale".into());
    }
    let width = size(args, "width", 1.5, 0.4, 10.0)?;
    let sag = size(args, "sag", span * 0.06, span * 0.01, span * 0.5)?;
    let curve = Curve::new(from, to, sag);
    let planks = ((curve.length() - 0.06) / (DEPTH + 0.06)).round().max(1.0);
    if planks > MAX_PARTS {
        return Err(format!(
            "pont de {span:.0} m : {planks} planches (au plus {MAX_PARTS}) ; faire deux ponts et un appui au milieu"
        ));
    }
    let gap = (curve.length() - planks * DEPTH) / (planks + 1.0);
    let side = (to - from).cross(Vec3::Y).normalize() * (width * 0.5 - 0.05);
    let mut cord = json!({ "kind": "rope" });
    break_force(args, &mut cord)?;
    let mut ends = Vec::new();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let count = planks as usize;
    for i in 0..count {
        let start = gap + i as f32 * (DEPTH + gap);
        let (a, b) = (curve.at(start), curve.at(start + DEPTH));
        let along = (b - a).normalize();
        // X de la planche en travers du pont, Z dans le sens de la marche.
        let across = side.normalize();
        let turn = Quat::from_mat3(&glam::Mat3::from_cols(across, along.cross(across), along));
        let plank = kit.part(
            &format!("planche {}", i + 1),
            (a + b) * 0.5,
            turn,
            Vec3::new(width, THICK, DEPTH),
            OAK,
            WOOD,
        );
        // Les fibres qui frottent calment le pont en quelques secondes.
        if let Some(body) = kit.parts[plank].components.get_mut("RigidBody3d") {
            body["linear_damping"] = json!(0.3);
            body["angular_damping"] = json!(0.3);
        }
        let half = along * (DEPTH * 0.5);
        let center = (a + b) * 0.5;
        let (to, far) = match i.checked_sub(1) {
            None => (None, from),
            Some(_) => (Some(ends[i - 1]), curve.at(start - gap)),
        };
        for s in [side, -side] {
            let (near, far) = (center - half + s, far + s);
            let mut cord = cord.clone();
            cord["length"] = json!(near.distance(far).max(0.01));
            kit.link(plank, to, near, far, cord);
            kit.cable(plank, "corde du pont", 0.04, CORD);
        }
        if i + 1 == count {
            for s in [side, -side] {
                let (near, far) = (center + half + s, curve.at(curve.length()) + s);
                let mut cord = cord.clone();
                cord["length"] = json!(near.distance(far).max(0.01));
                kit.link(plank, None, near, far, cord);
                kit.cable(plank, "corde du pont", 0.04, CORD);
            }
        }
        ends.push(plank);
    }
    Ok(json!({
        "planks": ends.iter().map(|p| kit.id(*p)).collect::<Vec<_>>(),
        "how": "on marche dessus tout de suite ; joint_remove sur une planche coupe ses cordes",
    }))
}

fn crane(
    kit: &mut Kit,
    foot: Vec3,
    turn: Quat,
    args: &Map<String, Value>,
) -> Result<Value, String> {
    let height = size(args, "height", 8.0, 2.0, 80.0)?;
    let reach = size(args, "reach", 8.0, 2.0, 80.0)?;
    let at = |x: f32, y: f32| foot + turn * Vec3::new(x, y, 0.0);
    let mast = kit.part(
        "mât de grue",
        at(0.0, height * 0.5),
        turn,
        Vec3::new(0.5, height, 0.5),
        0.0,
        YELLOW,
    );
    // La flèche dépasse derrière le mât, comme un contrepoids.
    let back = reach * 0.3;
    let top = height + 0.05;
    let jib = kit.part(
        "flèche",
        at((reach - back) * 0.5, top + 0.2),
        turn,
        Vec3::new(reach + back, 0.4, 0.4),
        FRAME,
        YELLOW,
    );
    let pivot = at(0.0, top);
    kit.link(
        jib,
        Some(mast),
        pivot,
        pivot,
        json!({ "kind": "hinge", "motor": { "position": 0, "speed": 15 } }),
    );
    let out = reach * 0.6;
    let trolley = kit.part(
        "chariot",
        at(out, top - 0.15),
        turn,
        Vec3::new(0.5, 0.2, 0.5),
        STEEL_BLOCK,
        STEEL,
    );
    // Le zéro du chariot est l'axe du mât : sa position est la distance au mât.
    kit.link(
        trolley,
        Some(jib),
        at(out, top),
        at(0.0, top),
        json!({
            "kind": "slider", "axis": [1, 0, 0], "limits": [0.8, reach - 0.3],
            "rest": [0, 0, 0], "motor": { "position": out, "speed": 1 }
        }),
    );
    let cable = height * 0.5;
    let hook = kit.part(
        "crochet",
        at(out, top - 0.25 - cable - 0.15),
        turn,
        Vec3::new(0.3, 0.3, 0.3),
        STEEL_BLOCK,
        STEEL,
    );
    // L'air et les poulies freinent le balancement.
    if let Some(body) = kit.parts[hook].components.get_mut("RigidBody3d") {
        body["linear_damping"] = json!(0.15);
        body["angular_damping"] = json!(0.5);
    }
    kit.link(
        hook,
        Some(trolley),
        at(out, top - 0.25 - cable),
        at(out, top - 0.25),
        json!({ "kind": "rope", "length": cable, "motor": { "position": cable, "speed": 1 } }),
    );
    kit.cable(hook, "câble", 0.05, STEEL);
    Ok(json!({
        "mast": kit.id(mast), "jib": kit.id(jib), "trolley": kit.id(trolley), "hook": kit.id(hook),
        "how": {
            "jib": "tourner : joint_set motor {\"position\": 90, \"speed\": 15} (°)",
            "trolley": format!("avancer : joint_set motor {{\"position\": 5, \"speed\": 1}} (m du mât, 0,8 à {:.1})", reach - 0.3),
            "hook": "lever ou descendre : joint_set motor {\"position\": 2, \"speed\": 1} (m de câble)",
            "load": "accrocher : rope_create {from_id: crochet, to_id: charge, kind: \"steel_cable\"} ; lâcher : delete_entity sur ce câble",
        },
    }))
}

/// Masse volumique (kg/m³) du chariot et du crochet.
const STEEL_BLOCK: f32 = 4000.0;

fn rope(
    kit: &mut Kit,
    from: Vec3,
    to: Option<Vec3>,
    args: &Map<String, Value>,
) -> Result<Value, String> {
    const THICK: f32 = 0.04;
    let least = to.map_or(0.1, |t| t.distance(from));
    let length = size(
        args,
        "length",
        to.map_or(3.0, |_| least * 1.05),
        least.max(0.1),
        100.0,
    )?;
    // Pendue droite, ou en creux jusqu'à avoir la bonne longueur entre ses deux bouts.
    let curve = match to {
        None => Curve::new(from, from - Vec3::Y * length, 0.0),
        Some(to) => {
            let (mut low, mut high) = (0.0, length);
            for _ in 0..24 {
                let mid = (low + high) * 0.5;
                if Curve::new(from, to, mid).length() < length {
                    low = mid;
                } else {
                    high = mid;
                }
            }
            Curve::new(from, to, low)
        }
    };
    let pieces = (length / 0.25).ceil().clamp(1.0, MAX_PARTS);
    let step = curve.length() / pieces;
    let mut joint = json!({ "kind": "ball" });
    break_force(args, &mut joint)?;
    let mut parts: Vec<usize> = Vec::new();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    for i in 0..pieces as usize {
        let (a, b) = (curve.at(i as f32 * step), curve.at((i + 1) as f32 * step));
        let turn = Quat::from_rotation_arc(Vec3::Y, (b - a).normalize());
        let part = kit.part(
            &format!("corde {}", i + 1),
            (a + b) * 0.5,
            turn,
            Vec3::new(THICK, a.distance(b), THICK),
            HEMP,
            CORD,
        );
        kit.link(part, parts.last().copied(), a, a, joint.clone());
        parts.push(part);
    }
    if let (Some(to), Some(last)) = (to, parts.last()) {
        kit.link(*last, None, to, to, joint);
    }
    Ok(json!({
        "pieces": parts.iter().map(|p| kit.id(*p)).collect::<Vec<_>>(),
        "how": "accrocher un objet : joint_create {id: objet, kind: \"ball\", to: dernier morceau, at: son bout}",
    }))
}

impl ToolContext<'_> {
    pub(crate) fn mechanism_create(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.install_physics_components()?;
        let kind = args.get("kind").and_then(Value::as_str).unwrap_or_default();
        let yaw = number(args, "yaw")?.unwrap_or(0.0);
        let turn = Quat::from_rotation_y(yaw.to_radians());
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut kit = Kit {
            alloc: self
                .engine
                .world
                .get_resource::<IdAllocator>()
                .copied()
                .unwrap_or_default(),
            parts: Vec::new(),
            lines: Vec::new(),
        };
        let (mut value, name) = match kind {
            "door" => {
                let foot = self.required_position(args, "position")?;
                (door(&mut kit, foot, turn, args)?, "porte")
            }
            "crane" => {
                let foot = self.required_position(args, "position")?;
                (crane(&mut kit, foot, turn, args)?, "grue")
            }
            "rope_bridge" => {
                let from = self.required_position(args, "from")?;
                let to = self.required_position(args, "to")?;
                (rope_bridge(&mut kit, from, to, args)?, "pont de corde")
            }
            "rope" => {
                let from = self.required_position(args, "from")?;
                let to = match args.get("to").filter(|v| !v.is_null()) {
                    Some(_) => Some(self.required_position(args, "to")?),
                    None => None,
                };
                (rope(&mut kit, from, to, args)?, "corde")
            }
            other => {
                return Err(format!(
                    "« kind » : « {other} » inconnu ; possibles : {}",
                    KINDS.join(", ")
                ));
            }
        };
        let count = kit.parts.len() + kit.lines.len();
        self.engine.world.insert_resource(kit.alloc);
        let mut commands: Vec<Command> = cube_if_missing(self.assets_root).into_iter().collect();
        commands.extend(kit.commands());
        self.execute(
            client,
            "mechanism_create",
            Command::Batch {
                label: name.to_owned(),
                commands,
            },
        )?;
        value["kind"] = json!(kind);
        Ok((
            vec![json_text(&value)],
            format!("{name} : {count} entités ; run pour la voir bouger"),
        ))
    }
}
