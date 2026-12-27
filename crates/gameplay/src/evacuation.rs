//! Phase 203 : remplir un lieu, déclencher l'alarme, lire ce qui s'est passé. Fonctions
//! `crowd.venue`, `crowd.exit`, `crowd.fill`, `crowd.alarm`, `crowd.evacuation`, `crowd.map` ;
//! le mouvement est dans `se_nav` (foule serrée).
//!
//! C'est un outil de jeu : ses temps servent à régler un niveau, jamais la sécurité d'un vrai
//! bâtiment.

use std::collections::BTreeSet;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_ecs::{Animator, CrowdLook, Model3d, Name, Transform3d};
use se_nav::{
    CrowdSettings, ExitState, NavAlarm, NavConfig, NavExit, NavMesh, NavPress, NavWorld, PressMap,
    PressSpot, PressState, Rng, build_nav_world, nav_sync_obstacles,
};
use se_physics::{Collider3d, ColliderShape3d};
use serde_json::{Value, json};

use crate::lives::town::WALL_MODEL;
use crate::service::{Args, ServiceDef, opt};
use crate::tx::{GameComponent, Staged, Tx, staged};
use crate::{GameResult, GameplayError, service};

/// Modèle des gens : fourni avec le moteur, dessiné par le rendu de foule.
pub const CROWD_MODEL: &str = "models/personnage_lod0.glb";
/// Personnes au plus par remplissage.
const MAX_PEOPLE: u64 = 5000;
/// Écart entre deux places (m) : un fauteuil.
const SEAT_M: f32 = 0.6;
/// Une rangée de gradins : profondeur et hauteur (m).
const ROW: Vec2 = Vec2::new(0.8, 0.3);
/// Garde-corps au bord des couloirs : épaisseur, et hauteur au-dessus du dernier rang (m).
const RAIL: Vec2 = Vec2::new(0.1, 1.0);
/// Allée au pied des gradins (m).
const LANE_M: f32 = 2.5;
/// Mur : hauteur et épaisseur (m).
const WALL: Vec2 = Vec2::new(3.0, 0.3);
/// Point de rassemblement, devant chaque sortie (m).
const RALLY_M: f32 = 14.0;
/// Rappel joint à chaque mesure.
const NOTICE: &str = "Repère de jeu : ne remplace pas l'étude de sécurité d'un vrai bâtiment.";

impl GameComponent for NavPress {
    const NAME: &'static str = "NavPress";
}
impl GameComponent for NavExit {
    const NAME: &'static str = "NavExit";
}
impl GameComponent for NavAlarm {
    const NAME: &'static str = "NavAlarm";
}
impl GameComponent for CrowdLook {
    const NAME: &'static str = "CrowdLook";
}
impl GameComponent for se_anim::CrowdGait {
    const NAME: &'static str = "CrowdGait";
}
impl GameComponent for Animator {
    const NAME: &'static str = "Animator";
}

/// Services de l'évacuation, dans l'espace `crowd`.
pub(crate) fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "crowd",
            "venue",
            Write,
            "Construit un lieu à remplir : une salle fermée (`room`) ou un stade avec ses gradins (`stadium`), sol, murs et sorties compris. Ensuite : crowd.fill, puis crowd.alarm.",
            [
                opt("kind", "string", "« room » (défaut) ou « stadium »"),
                opt("x", "number", "centre X"),
                opt("z", "number", "centre Z"),
                opt(
                    "width",
                    "number",
                    "largeur de la salle, ou du terrain du stade (m, défaut 25 ou 40)"
                ),
                opt("depth", "number", "profondeur (m, défaut 25 ou 24)"),
                opt("rows", "integer", "rangées de gradins (stade, défaut 10)"),
                opt(
                    "exits",
                    "integer",
                    "sorties, réparties sur les côtés (défaut 4)"
                ),
                opt(
                    "exit_width",
                    "number",
                    "largeur d'une sortie (m, défaut 1,2)"
                )
            ],
            s_venue
        ),
        service!(
            "crowd",
            "exit",
            Write,
            "Pose une sortie au milieu d'une ouverture, ou change une sortie : largeur, ouverte, fermée (tout le monde le sait) ou bloquée (on le découvre en arrivant devant).",
            [
                opt("exit", "integer", "ID d'une sortie à changer"),
                opt("x", "number", "position X du milieu de l'ouverture"),
                opt("y", "number", "hauteur du sol"),
                opt("z", "number", "position Z"),
                opt(
                    "yaw",
                    "number",
                    "degrés ; 0 : le passage s'étend le long de X"
                ),
                opt("width", "number", "largeur du passage (m)"),
                opt("state", "string", "« open », « closed » ou « blocked »"),
                opt("main", "boolean", "connue de tous (l'entrée principale)"),
                opt(
                    "rally",
                    "array",
                    "[x, y, z] où vont les gens une fois dehors"
                )
            ],
            s_exit
        ),
        service!(
            "crowd",
            "fill",
            Write,
            "Remplit un lieu de gens qui prennent de la place, se touchent et se poussent. Sans zone : entre les sorties, les gradins d'abord. Chacun connaît une sortie, le plus souvent la plus proche.",
            [
                opt(
                    "count",
                    "integer",
                    "nombre de personnes (défaut 500, au plus 5000)"
                ),
                opt("min", "array", "[x, z] un coin de la zone"),
                opt("max", "array", "[x, z] l'autre coin"),
                opt(
                    "guides",
                    "integer",
                    "guides en orange : ils montrent la bonne sortie (défaut 0)"
                ),
                opt("seed", "integer", "tirage (défaut 1)")
            ],
            s_fill
        ),
        service!(
            "crowd",
            "alarm",
            Write,
            "Déclenche l'alarme : chacun réagit, choisit une sortie et y va. Rien d'autre à régler. `active = false` l'arrête.",
            [
                opt("active", "boolean", "défaut vrai"),
                opt(
                    "hurry",
                    "number",
                    "empressement : 0 calme, 0,3 pressé (défaut), 1 panique"
                ),
                opt(
                    "reaction",
                    "number",
                    "temps de réaction moyen (s, défaut 4)"
                )
            ],
            s_alarm
        ),
        service!(
            "crowd",
            "evacuation",
            Read,
            "Où en est l'évacuation : temps écoulé, gens dehors, temps de sortie de la moitié, de 95 % et de tous, débit de chaque sortie, chutes, blessés, endroit le plus serré. Repère de jeu, pas une étude de sécurité.",
            [],
            s_evacuation
        ),
        service!(
            "crowd",
            "map",
            Read,
            "Carte de la foule, mètre carré par mètre carré : densité et pression, maintenant et au pire, des plus dangereux aux moins serrés.",
            [
                opt(
                    "level",
                    "string",
                    "niveau minimal : « dense » (défaut), « risky », « harmful » ou « free »"
                ),
                opt("limit", "integer", "cases au plus (défaut 100)")
            ],
            s_map
        ),
    ]
}

fn number(a: &Args<'_>, name: &str, default: f32, low: f32, high: f32) -> GameResult<f32> {
    let v = a.f64_or(name, f64::from(default))? as f32;
    if (low..=high).contains(&v) {
        Ok(v)
    } else {
        Err(GameplayError::arg(
            name,
            &format!("un nombre de {low} à {high}"),
        ))
    }
}

fn position(a: &Args<'_>, name: &str) -> GameResult<Option<Vec3>> {
    match a.value(name) {
        Some(v) if !v.is_null() => a.parse(name, "une position [x, y, z]").map(Some),
        _ => Ok(None),
    }
}

/// Un bloc visible et solide, du sol à `top`.
fn block(name: &str, min: Vec2, max: Vec2, low: f32, top: f32, tint: [f32; 4]) -> Block {
    let (c, size) = ((min + max) * 0.5, max - min);
    Block {
        name: name.to_owned(),
        at: Transform3d {
            translation: Vec3::new(c.x, (low + top) * 0.5, c.y),
            scale: Vec3::new(size.x, top - low, size.y),
            ..Transform3d::default()
        },
        tint,
    }
}

struct Block {
    name: String,
    at: Transform3d,
    tint: [f32; 4],
}

impl Block {
    fn parts(self, solid: bool) -> Vec<Box<dyn Staged>> {
        let mut parts = vec![
            staged(Name(self.name)),
            staged(self.at),
            staged(Model3d {
                tint: self.tint,
                ..Model3d::new(WALL_MODEL)
            }),
        ];
        if solid {
            parts.push(staged(Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            })));
        }
        parts
    }
}

/// Un côté du lieu : direction vers l'extérieur, direction le long du mur, distance du mur au
/// centre et demi-longueur du mur.
struct Side {
    out: Vec2,
    along: Vec2,
    reach: f32,
    half: f32,
}

impl Side {
    /// Coins du rectangle qui va de `a` à `b` le long du mur, et de `near` à `far` vers dehors.
    fn rect(&self, center: Vec2, a: f32, b: f32, near: f32, far: f32) -> (Vec2, Vec2) {
        let p = center + self.along * a + self.out * near;
        let q = center + self.along * b + self.out * far;
        (p.min(q), p.max(q))
    }
}

/// Coupe `-half..half` autour des ouvertures : les morceaux pleins.
fn pieces(half: f32, gaps: &[f32], gap: f32) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut from = -half;
    for g in gaps {
        out.push((from, g - gap * 0.5));
        from = g + gap * 0.5;
    }
    out.push((from, half));
    out.retain(|(a, b)| b - a > 0.05);
    out
}

fn s_venue(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind = a.opt_str("kind")?.unwrap_or("room").to_owned();
    let stadium = match kind.as_str() {
        "room" => false,
        "stadium" => true,
        _ => {
            return Err(GameplayError::arg(
                "kind",
                "« room » (salle) ou « stadium » (stade)",
            ));
        }
    };
    let center = Vec2::new(
        number(a, "x", 0.0, -1e5, 1e5)?,
        number(a, "z", 0.0, -1e5, 1e5)?,
    );
    let size = Vec2::new(
        number(a, "width", if stadium { 40.0 } else { 25.0 }, 4.0, 200.0)?,
        number(a, "depth", if stadium { 24.0 } else { 25.0 }, 4.0, 200.0)?,
    );
    let rows = if stadium {
        a.u64_or("rows", 10)?.clamp(1, 40) as u32
    } else {
        0
    };
    let exits = a.u64_or("exits", 4)?.clamp(1, 24) as usize;
    let door = number(a, "exit_width", 1.2, 0.6, 10.0)?;
    let inner = size * 0.5 + if stadium { LANE_M } else { 0.0 };
    let outer = inner + rows as f32 * ROW.x;
    let sides = [
        (Vec2::Y, Vec2::X, outer.y, outer.x),
        (Vec2::X, Vec2::Y, outer.x, outer.y),
        (Vec2::NEG_Y, Vec2::X, outer.y, outer.x),
        (Vec2::NEG_X, Vec2::Y, outer.x, outer.y),
    ]
    .map(|(out, along, reach, half)| Side {
        out,
        along,
        reach,
        half,
    });
    let mut blocks = Vec::new();
    let mut ids = Vec::new();
    let wall_top = rows as f32 * ROW.y + WALL.x;
    for (k, side) in sides.iter().enumerate() {
        // Les sorties font le tour : la cinquième revient sur le premier côté.
        let n = (exits + 3 - k) / 4;
        let gaps: Vec<f32> = (0..n)
            .map(|i| ((i as f32 + 0.5) / n as f32 * 2.0 - 1.0) * side.half * 0.98)
            .collect();
        if gaps.windows(2).any(|w| w[1] - w[0] < door + 1.5) || door + 1.0 > side.half * 2.0 {
            return Err(GameplayError::arg(
                "exits",
                "moins de sorties, ou un lieu plus grand : elles se touchent",
            ));
        }
        for (from, to) in pieces(side.half + WALL.y, &gaps, door) {
            let (min, max) = side.rect(center, from, to, side.reach, side.reach + WALL.y);
            blocks.push(block(
                "mur",
                min,
                max,
                0.0,
                wall_top,
                [0.72, 0.7, 0.67, 1.0],
            ));
        }
        // Gradins : un couloir plus large que la porte les traverse au niveau du sol.
        for r in 0..rows {
            let near = side.reach - outer.x + inner.x + r as f32 * ROW.x;
            let top = (r + 1) as f32 * ROW.y;
            // Aux angles, un côté sur deux prend le coin.
            let half = side.half - (rows - r) as f32 * ROW.x + if k % 2 == 0 { ROW.x } else { 0.0 };
            let shade = if r % 2 == 0 { 0.5 } else { 0.58 };
            for (from, to) in pieces(half, &gaps, door + 1.2) {
                let (min, max) = side.rect(center, from, to, near, near + ROW.x);
                let tint = [shade * 0.75, shade * 0.85, shade, 1.0];
                blocks.push(block("gradin", min, max, 0.0, top, tint));
            }
        }
        // Le long du couloir, un garde-corps : on descend jusqu'en bas pour y entrer.
        if rows > 0 {
            let near = side.reach - outer.x + inner.x;
            for edge in gaps
                .iter()
                .flat_map(|g| [-1.0, 1.0].map(|s| g + s * (door + 1.2 + RAIL.x) * 0.5))
            {
                let (min, max) = side.rect(
                    center,
                    edge - RAIL.x * 0.5,
                    edge + RAIL.x * 0.5,
                    near,
                    side.reach,
                );
                let top = rows as f32 * ROW.y + RAIL.y;
                blocks.push(block(
                    "garde-corps",
                    min,
                    max,
                    0.0,
                    top,
                    [0.62, 0.64, 0.68, 1.0],
                ));
            }
        }
        for g in gaps {
            let at = center + side.along * g + side.out * (side.reach + WALL.y * 0.5);
            let rally = center + side.along * g + side.out * (side.reach + RALLY_M);
            let id = tx.create(vec![
                staged(Name(format!("sortie {}", ids.len() + 1))),
                staged(Transform3d {
                    translation: Vec3::new(at.x, 0.0, at.y),
                    rotation: Vec3::new(0.0, if k % 2 == 0 { 0.0 } else { 90.0 }, 0.0),
                    ..Transform3d::default()
                }),
                staged(NavExit {
                    width: door,
                    rally: Some(Vec3::new(rally.x, 0.0, rally.y)),
                    ..NavExit::default()
                }),
            ]);
            ids.push(id);
        }
    }
    let solid = blocks.len();
    for b in blocks {
        tx.create(b.parts(true));
    }
    let edge = outer + RALLY_M * 1.7;
    let ground = block(
        "sol",
        center - edge,
        center + edge,
        -0.2,
        -0.005,
        [0.42, 0.44, 0.42, 1.0],
    );
    tx.create(ground.parts(false));
    if stadium {
        let pitch = block(
            "terrain",
            center - size * 0.5,
            center + size * 0.5,
            -0.1,
            0.01,
            [0.2, 0.42, 0.16, 1.0],
        );
        tx.create(pitch.parts(false));
    }
    Ok(json!({
        "kind": kind,
        "exits": ids,
        "blocks": solid,
        "min": (center - outer).to_array(),
        "max": (center + outer).to_array(),
    }))
}

fn s_exit(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let known = a.opt_id("exit")?;
    let (mut exit, mut at) = match known {
        Some(id) => (
            tx.require::<NavExit>(id, "crowd.exit sans `exit` en pose une")?,
            tx.get::<Transform3d>(id)?.unwrap_or_default(),
        ),
        None => (NavExit::default(), Transform3d::default()),
    };
    if known.is_none() && (a.value("x").is_none() || a.value("z").is_none()) {
        return Err(GameplayError::arg(
            "x",
            "une position (x, z), ou `exit` pour changer une sortie",
        ));
    }
    let t = at.translation;
    at.translation = Vec3::new(
        number(a, "x", t.x, -1e5, 1e5)?,
        number(a, "y", t.y, -1e4, 1e4)?,
        number(a, "z", t.z, -1e5, 1e5)?,
    );
    at.rotation.y = number(a, "yaw", at.rotation.y, -360.0, 360.0)?;
    exit.width = number(a, "width", exit.width, 0.5, 50.0)?;
    exit.main = a.bool_or("main", exit.main)?;
    if let Some(state) = a.opt_str("state")? {
        exit.state = match state {
            "open" => ExitState::Open,
            "closed" => ExitState::Closed,
            "blocked" => ExitState::Blocked,
            _ => {
                return Err(GameplayError::arg(
                    "state",
                    "« open », « closed » ou « blocked »",
                ));
            }
        };
    }
    if let Some(rally) = position(a, "rally")? {
        exit.rally = Some(rally);
    }
    let result = json!({ "width": exit.width, "state": exit.state, "main": exit.main });
    let id = match known {
        Some(id) => {
            tx.set(id, at)?;
            tx.set(id, exit)?;
            id
        }
        None => tx.create(vec![
            staged(Name("sortie".into())),
            staged(at),
            staged(exit),
        ]),
    };
    Ok(
        json!({ "exit": id, "width": result["width"], "state": result["state"], "main": result["main"] }),
    )
}

/// Les sorties et leur place.
fn exits(tx: &mut Tx<'_>) -> GameResult<Vec<(EntityId, NavExit, Transform3d)>> {
    let mut out = Vec::new();
    for id in tx.ids_with::<NavExit>() {
        if let (Some(e), Some(t)) = (tx.get::<NavExit>(id)?, tx.get::<Transform3d>(id)?) {
            out.push((id, e, t));
        }
    }
    Ok(out)
}

/// Navmesh à jour, construit autour de `min`..`max` s'il n'y en a pas.
fn ground(tx: &mut Tx<'_>, min: Vec2, max: Vec2) -> GameResult<()> {
    let world = tx.world_mut();
    if world.get_resource::<NavWorld>().is_none() {
        let config = NavConfig {
            min: (min - 30.0).to_array(),
            max: (max + 30.0).to_array(),
            cell_size: 0.4,
            agent_radius: 0.3,
            ..NavConfig::default()
        };
        build_nav_world(world, config, CrowdSettings::default())
            .map_err(|e| GameplayError::arg("min", &format!("une zone praticable ({e})")))?;
    } else {
        nav_sync_obstacles(world);
    }
    Ok(())
}

/// Pas de la recherche de l'intérieur (m), et cases visitées au plus : 100 × 100 m.
const SCAN_M: f32 = 0.4;
const SCAN_MAX: usize = 62_500;

/// Une case du sol, au pas de [`SCAN_M`].
fn scan_cell(p: Vec2) -> (i32, i32) {
    let c = (p / SCAN_M).floor();
    (c.x as i32, c.y as i32)
}

/// L'intérieur d'un lieu clos : ce qu'on atteint à pied depuis ses sorties sans en franchir
/// aucune. Vide : le lieu est ouvert.
fn interior(mesh: &NavMesh, exits: &[(EntityId, NavExit, Transform3d)]) -> BTreeSet<(i32, i32)> {
    let walkable = |c: (i32, i32)| {
        let p = (Vec2::new(c.0 as f32, c.1 as f32) + 0.5) * SCAN_M;
        if mesh.has_levels() {
            !mesh.floors(p).is_empty()
        } else {
            mesh.is_walkable(p)
        }
    };
    let axis = |t: &Transform3d| {
        let (s, c) = t.rotation.y.to_radians().sin_cos();
        Vec2::new(c, -s)
    };
    let flat = |t: &Transform3d| Vec2::new(t.translation.x, t.translation.z);
    let in_a_door = |c: (i32, i32)| {
        let p = (Vec2::new(c.0 as f32, c.1 as f32) + 0.5) * SCAN_M;
        exits.iter().any(|(_, e, t)| {
            let (d, a) = (p - flat(t), axis(t));
            d.dot(a).abs() < e.width * 0.5 + SCAN_M && d.dot(a.perp()).abs() < SCAN_M
        })
    };
    let mut inside = BTreeSet::new();
    for (_, _, t) in exits {
        for side in [-1.0, 1.0] {
            let start = scan_cell(flat(t) + axis(t).perp() * side * 3.0 * SCAN_M);
            if inside.contains(&start) || !walkable(start) {
                continue;
            }
            let mut seen = BTreeSet::from([start]);
            let mut next = vec![start];
            while let Some((x, z)) = next.pop() {
                for c in [(x + 1, z), (x - 1, z), (x, z + 1), (x, z - 1)] {
                    if walkable(c) && !in_a_door(c) && seen.insert(c) {
                        next.push(c);
                    }
                }
                if seen.len() > SCAN_MAX {
                    break;
                }
            }
            // Dehors, la recherche touche le bord du sol connu.
            let config = mesh.config();
            let (low, high) = (Vec2::from(config.min) + 1.0, Vec2::from(config.max) - 1.0);
            let open = seen.len() > SCAN_MAX
                || seen.iter().any(|c| {
                    let p = Vec2::new(c.0 as f32, c.1 as f32) * SCAN_M;
                    p.cmplt(low).any() || p.cmpgt(high).any()
                });
            if !open {
                inside.extend(seen);
            }
        }
    }
    inside
}

/// Places libres sur une grille : `(position, gradin)`.
fn seats(mesh: &NavMesh, min: Vec2, max: Vec2, rng: &mut Rng) -> Vec<Vec3> {
    let n = ((max - min) / SEAT_M).floor().max(Vec2::ONE);
    let mut all = Vec::new();
    for z in 0..n.y as u32 {
        for x in 0..n.x as u32 {
            let p = min + (Vec2::new(x as f32, z as f32) + 0.5) * SEAT_M;
            let p = p + Vec2::new(rng.range(-0.05, 0.05), rng.range(-0.05, 0.05));
            all.extend(mesh.floors(p).into_iter().map(|y| Vec3::new(p.x, y, p.y)));
            if !mesh.has_levels() && mesh.is_walkable(p) {
                all.push(Vec3::new(p.x, mesh.height(p), p.y));
            }
        }
    }
    all.dedup_by(|a, b| a.x == b.x && a.z == b.z && (a.y - b.y).abs() < 0.01);
    all
}

fn s_fill(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let count = a.u64_or("count", 500)?.clamp(1, MAX_PEOPLE) as usize;
    let guides = (a.u64_or("guides", 0)? as usize).min(count);
    let mut rng = Rng::new(a.u64_or("seed", 1)?);
    let exits = exits(tx)?;
    let corner = |name: &str| -> GameResult<Option<Vec2>> {
        match a.value(name) {
            Some(v) if !v.is_null() => a.parse(name, "un coin [x, z]").map(Some),
            _ => Ok(None),
        }
    };
    let zone = match (corner("min")?, corner("max")?) {
        (Some(p), Some(q)) => Some((p.min(q), p.max(q))),
        _ => None,
    };
    let flat = |t: &Transform3d| Vec2::new(t.translation.x, t.translation.z);
    let around = zone.or_else(|| {
        let min = exits.iter().map(|e| flat(&e.2)).reduce(Vec2::min)?;
        let max = exits.iter().map(|e| flat(&e.2)).reduce(Vec2::max)?;
        // Une salle s'étend au-delà de ses sorties.
        Some((min - 30.0, max + 30.0))
    });
    let nowhere = || {
        GameplayError::arg(
            "min",
            "deux coins `min` et `max` [x, z] : sans eux, il faut une salle close avec au moins une sortie (crowd.venue en construit une)",
        )
    };
    let (min, max) = around.ok_or_else(nowhere)?;
    if (max - min).min_element() < SEAT_M {
        return Err(GameplayError::arg(
            "max",
            "une zone d'au moins 60 cm de côté",
        ));
    }
    ground(tx, min, max)?;
    let (min, max, inside) = match (zone, tx.resource::<NavWorld>()) {
        (None, Some(nav)) => {
            let inside = interior(&nav.mesh, &exits);
            let at = |c: &(i32, i32)| Vec2::new(c.0 as f32, c.1 as f32) * SCAN_M;
            let min = inside
                .iter()
                .map(at)
                .reduce(Vec2::min)
                .ok_or_else(nowhere)?;
            let max = inside
                .iter()
                .map(at)
                .reduce(Vec2::max)
                .ok_or_else(nowhere)?;
            (min, max + SCAN_M, inside)
        }
        _ => (min, max, BTreeSet::new()),
    };
    let mut taken: Vec<Vec3> = Vec::new();
    for id in tx.ids_with::<NavPress>() {
        taken.extend(tx.get::<Transform3d>(id)?.map(|t| t.translation));
    }
    let mut spots = match tx.resource::<NavWorld>() {
        Some(nav) => seats(&nav.mesh, min, max, &mut rng),
        None => Vec::new(),
    };
    if !inside.is_empty() {
        spots.retain(|s| inside.contains(&scan_cell(Vec2::new(s.x, s.z))));
    }
    taken.sort_by(|a, b| a.x.total_cmp(&b.x));
    spots.retain(|s| {
        let from = taken.partition_point(|t| t.x < s.x - 0.55);
        taken[from..]
            .iter()
            .take_while(|t| t.x < s.x + 0.55)
            .all(|t| t.distance(*s) > 0.55)
    });
    // Des gradins : on les remplit d'abord.
    let low = spots.iter().map(|s| s.y).fold(f32::MAX, f32::min);
    let raised: Vec<Vec3> = spots.iter().filter(|s| s.y > low + 0.2).copied().collect();
    let tiers = raised.len() >= count;
    if tiers {
        spots = raised;
    }
    if spots.is_empty() {
        return Err(GameplayError::arg(
            "min",
            "une zone où l'on peut marcher : aucune place libre trouvée",
        ));
    }
    // Tirage sans remise.
    let people = count.min(spots.len());
    for i in 0..people {
        let j = i + rng.below(spots.len() - i);
        spots.swap(i, j);
    }
    let middle = (min + max) * 0.5;
    let step = (people / guides.max(1)).max(1);
    let gait = tx.resource::<crate::GameplayRegistry>();
    let gait = gait.is_some_and(|r| r.0.contains("CrowdGait"));
    let mut ids = Vec::with_capacity(people);
    for (i, spot) in spots[..people].iter().enumerate() {
        let guide = i % step == step / 2 && i / step < guides;
        let mut near: Vec<(f32, EntityId)> = exits
            .iter()
            .map(|e| (e.2.translation.distance(*spot), e.0))
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Trois sur quatre connaissent la plus proche, les autres celle par où ils sont venus.
        let known = if rng.chance(0.75) || near.len() < 2 {
            near.first()
        } else {
            near.get(1 + rng.below(near.len() - 1))
        };
        let face = middle - Vec2::new(spot.x, spot.z);
        let yaw = if tiers {
            (-face.x).atan2(-face.y)
        } else {
            rng.range(-3.1, 3.1)
        };
        let press = NavPress {
            // Moyenne et écart des marcheurs observés (Weidmann, 1993) : 1,34 ± 0,26 m/s.
            speed: (1.34 + 0.26 * (0..4).map(|_| rng.range(-0.87, 0.87)).sum::<f32>())
                .clamp(0.6, 2.1),
            knows: known.map(|k| k.1.0).into_iter().collect(),
            guide,
            yaw,
            ..NavPress::default()
        };
        let own = rng.next_u64();
        let mut look = CrowdLook::generate(own);
        if guide {
            look.top = Some([1.0, 0.35, 0.02]);
        }
        let mut parts = vec![
            staged(Name(
                if guide { "guide" } else { "personne" }.to_owned() + &format!(" {}", i + 1),
            )),
            staged(Transform3d {
                translation: *spot,
                rotation: Vec3::new(0.0, yaw.to_degrees(), 0.0),
                ..Transform3d::default()
            }),
            staged(Model3d::new(CROWD_MODEL)),
            staged(Animator {
                clip: "repos".into(),
                time: rng.range(0.0, 2.0),
                speed: 1.0,
                looping: true,
            }),
            staged(look),
            staged(press),
        ];
        if gait {
            parts.push(staged(se_anim::CrowdGait::default()));
        }
        ids.push(tx.create(parts));
    }
    Ok(json!({
        "people": people,
        "asked": count,
        "guides": guides,
        "tiers": tiers,
        "first": ids.first(),
        "last": ids.last(),
    }))
}

fn s_alarm(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let active = a.bool_or("active", true)?;
    let people = tx.ids_with::<NavPress>().len();
    let exits = exits(tx)?;
    if active && people == 0 {
        return Err(GameplayError::arg(
            "active",
            "des gens à évacuer : crowd.fill remplit le lieu d'abord",
        ));
    }
    if active && exits.iter().all(|e| e.1.state == ExitState::Closed) {
        return Err(GameplayError::arg(
            "active",
            "au moins une sortie ouverte : crowd.exit en pose une",
        ));
    }
    if active {
        ground_for(tx, &exits)?;
    }
    let old = NavAlarm::default();
    let alarm = NavAlarm {
        active,
        hurry: number(a, "hurry", old.hurry, 0.0, 1.0)?,
        reaction: number(a, "reaction", old.reaction, 0.0, 600.0)?,
        ..old
    };
    let id = tx.singleton::<NavAlarm>();
    // Un arrêt garde les mesures.
    let alarm = match tx.get::<NavAlarm>(id)? {
        Some(before) if !active => NavAlarm {
            active: false,
            ..before
        },
        _ => alarm,
    };
    tx.set(id, alarm)?;
    if active {
        for (id, mut exit, _) in exits {
            if exit.out > 0 {
                exit.out = 0;
                tx.set(id, exit)?;
            }
        }
    }
    Ok(json!({ "alarm": id, "active": active, "people": people }))
}

fn ground_for(tx: &mut Tx<'_>, exits: &[(EntityId, NavExit, Transform3d)]) -> GameResult<()> {
    let flat = |t: &Transform3d| Vec2::new(t.translation.x, t.translation.z);
    let (mut min, mut max) = (Vec2::MAX, Vec2::MIN);
    for (_, _, at) in exits {
        min = min.min(flat(at));
        max = max.max(flat(at));
    }
    ground(tx, min, max)
}

fn spot_json(s: Option<&PressSpot>) -> Value {
    s.map_or(Value::Null, |s| {
        json!({
            "position": [s.x as f32 + 0.5, s.y, s.z as f32 + 0.5],
            "density": round(s.peak_density),
            "pressure": round(s.peak_squeeze),
            "level": s.worst(),
        })
    })
}

fn round(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn s_evacuation(tx: &mut Tx<'_>, _: &Args<'_>) -> GameResult<Value> {
    let alarm = match tx.ids_with::<NavAlarm>().first() {
        Some(id) => tx.get::<NavAlarm>(*id)?.unwrap_or_default(),
        None => NavAlarm::default(),
    };
    let mut inside = 0;
    for id in tx.ids_with::<NavPress>() {
        inside += usize::from(
            tx.get::<NavPress>(id)?
                .is_some_and(|p| p.state != PressState::Out),
        );
    }
    let exits: Vec<Value> = exits(tx)?
        .into_iter()
        .map(|(id, e, _)| json!({ "exit": id, "width": e.width, "state": e.state, "out": e.out }))
        .collect();
    let time = |t: f32| (t > 0.0).then(|| round(t));
    let map = tx.resource::<PressMap>();
    let areas = map.map_or([0; 3], PressMap::areas);
    let densest = spot_json(map.and_then(PressMap::densest));
    let hardest = spot_json(map.and_then(PressMap::hardest));
    Ok(json!({
        "active": alarm.active,
        "elapsed_s": round(alarm.elapsed),
        "people": alarm.people,
        "inside": inside,
        "out": alarm.out,
        "half_s": time(alarm.times[0]),
        "most_s": time(alarm.times[1]),
        "total_s": time(alarm.times[2]),
        "falls": alarm.falls,
        "hurt": alarm.hurt,
        "exits": exits,
        "densest": densest,
        "hardest": hardest,
        "dense_m2": areas[0],
        "risky_m2": areas[1],
        "harmful_m2": areas[2],
        "note": NOTICE,
    }))
}

fn s_map(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    use se_nav::PressLevel;
    let level = match a.opt_str("level")?.unwrap_or("dense") {
        "free" => PressLevel::Free,
        "dense" => PressLevel::Dense,
        "risky" => PressLevel::Risky,
        "harmful" => PressLevel::Harmful,
        _ => {
            return Err(GameplayError::arg(
                "level",
                "« free », « dense », « risky » ou « harmful »",
            ));
        }
    };
    let limit = a.u64_or("limit", 100)?.clamp(1, 2000) as usize;
    let mut spots: Vec<PressSpot> = tx
        .resource::<PressMap>()
        .map(|m| m.spots().filter(|s| s.worst() >= level).copied().collect())
        .unwrap_or_default();
    spots.sort_by(|a, b| {
        b.worst()
            .cmp(&a.worst())
            .then(b.peak_density.total_cmp(&a.peak_density))
            .then((a.z, a.x).cmp(&(b.z, b.x)))
    });
    let total = spots.len();
    let cells: Vec<Value> = spots
        .iter()
        .take(limit)
        .map(|s| {
            json!({
                "position": [s.x as f32 + 0.5, s.y, s.z as f32 + 0.5],
                "density": round(s.density),
                "pressure": round(s.squeeze),
                "peak_density": round(s.peak_density),
                "peak_pressure": round(s.peak_squeeze),
                "level": s.worst(),
            })
        })
        .collect();
    Ok(json!({ "cells": cells, "total": total, "note": NOTICE }))
}
