//! Blocs tombés des falaises : la forme vient des fissures de la roche, la taille suit la loi des
//! éboulements, la place vient d'une vraie chute. Une fois posés, ils font partie du décor solide.

use std::collections::BTreeMap;

use glam::{Quat, Vec2, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Transform3d, degrees_from_quat};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig, RigidBody3d,
    StaticCollider3d, StaticShape3d,
};
use serde::{Deserialize, Serialize};

use super::{Rock, Subsoil};
use crate::mesh::TerrainMesh;
use crate::noise::Rng;
use crate::{Heightmap, exact};

/// Formes différentes par roche.
pub const SHAPES: u8 = 8;
/// Blocs au plus par terrain.
pub const MOST: usize = 12_000;

/// Un bloc posé. Une ligne de texte dans le fichier : `roche forme taille x y z qx qy qz qw`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Boulder {
    /// Roche.
    pub rock: Rock,
    /// Forme, de 0 à [`SHAPES`] − 1.
    pub shape: u8,
    /// Longueur (m).
    pub size: f32,
    /// Centre (m).
    pub at: Vec3,
    /// Orientation.
    pub turn: Quat,
}

impl From<Boulder> for String {
    fn from(b: Boulder) -> Self {
        let name = Rock::ALL
            .iter()
            .position(|r| *r == b.rock)
            .map_or("", |k| NAMES[k]);
        let (p, q) = (b.at, b.turn);
        // Au millimètre près.
        format!(
            "{name} {} {:.3} {:.3} {:.3} {:.3} {:.4} {:.4} {:.4} {:.4}",
            b.shape, b.size, p.x, p.y, p.z, q.x, q.y, q.z, q.w
        )
    }
}

/// Noms des roches dans le fichier, dans l'ordre de [`Rock::ALL`].
const NAMES: [&str; 7] = [
    "granite",
    "basalt",
    "limestone",
    "chalk",
    "sandstone",
    "shale",
    "sand",
];

impl TryFrom<String> for Boulder {
    type Error = String;

    fn try_from(line: String) -> Result<Self, String> {
        let bad = || {
            format!(
                "bloc « {line} » illisible ; attendu : roche forme taille x y z qx qy qz qw, roche \
                 parmi {}",
                NAMES.join(", ")
            )
        };
        let mut words = line.split_whitespace();
        let name = words.next().ok_or_else(bad)?;
        let rock = NAMES.iter().position(|n| *n == name).ok_or_else(bad)?;
        let shape: u8 = words.next().and_then(|w| w.parse().ok()).ok_or_else(bad)?;
        let numbers: Vec<f32> = words
            .map(|w| w.parse::<f32>().ok().filter(|v| v.is_finite()))
            .collect::<Option<_>>()
            .ok_or_else(bad)?;
        let [size, x, y, z, a, b, c, d] = numbers[..] else {
            return Err(bad());
        };
        let turn = Quat::from_xyzw(a, b, c, d);
        if !(0.01..=100.0).contains(&size) || turn.length_squared() < 0.5 {
            return Err(bad());
        }
        Ok(Self {
            rock: Rock::ALL[rock],
            shape: shape % SHAPES,
            size,
            at: Vec3::new(x, y, z),
            turn: turn.normalize(),
        })
    }
}

/// Forme convexe d'un bloc de 1 m de long, centrée sur son centre de gravité approché.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stone {
    /// Faces planes, sommets dans le sens direct vus de dehors.
    pub faces: Vec<Vec<Vec3>>,
}

impl Stone {
    fn cube(half: Vec3) -> Self {
        let corner = |k: u8| {
            let side = |bit: u8, v: f32| if k & bit == 0 { -v } else { v };
            Vec3::new(side(1, half.x), side(2, half.y), side(4, half.z))
        };
        let faces = [
            [0, 4, 6, 2],
            [1, 3, 7, 5],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 2, 3, 1],
            [4, 5, 7, 6],
        ];
        Self {
            faces: (faces.iter())
                .map(|f| f.iter().map(|k| corner(*k)).collect())
                .collect(),
        }
    }

    /// Enlève tout ce qui dépasse du plan `p · n = d`.
    fn cut(&mut self, n: Vec3, d: f32) {
        let mut rim: Vec<Vec3> = Vec::new();
        let mut faces = Vec::with_capacity(self.faces.len() + 1);
        for face in &self.faces {
            let mut kept = Vec::with_capacity(face.len() + 1);
            for (k, a) in face.iter().enumerate() {
                let b = face[(k + 1) % face.len()];
                let (da, db) = (a.dot(n) - d, b.dot(n) - d);
                if da <= 0.0 {
                    kept.push(*a);
                }
                if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                    let p = *a + (b - *a) * (da / (da - db));
                    kept.push(p);
                    rim.push(p);
                }
            }
            if kept.len() >= 3 {
                faces.push(kept);
            }
        }
        if rim.len() >= 3 {
            let middle = rim.iter().sum::<Vec3>() / rim.len() as f32;
            let u = n.any_orthonormal_vector();
            let v = n.cross(u);
            let around = |p: &Vec3| {
                let q = *p - middle;
                exact::atan2(q.dot(v), q.dot(u))
            };
            rim.sort_by(|a, b| around(a).total_cmp(&around(b)));
            rim.dedup_by(|a, b| a.distance_squared(*b) < 1e-10);
            if rim.len() >= 3 {
                faces.push(rim);
            }
        }
        self.faces = faces;
    }

    /// Sommets, sans doublons.
    #[must_use]
    pub fn points(&self) -> Vec<Vec3> {
        let mut out: Vec<Vec3> = Vec::new();
        for p in self.faces.iter().flatten() {
            if !out.iter().any(|q| q.distance_squared(*p) < 1e-6) {
                out.push(*p);
            }
        }
        out
    }

    /// Ses trois plus grandes faces : normale vers le dehors et distance au centre.
    fn seats(&self) -> Vec<(Vec3, f32)> {
        let mut out: Vec<(f32, Vec3, f32)> = (self.faces.iter())
            .map(|face| {
                let area = (1..face.len() - 1).fold(Vec3::ZERO, |sum, k| {
                    sum + (face[k] - face[0]).cross(face[k + 1] - face[0])
                });
                let n = area.normalize_or(Vec3::NEG_Y);
                (area.length(), n, face[0].dot(n))
            })
            .collect();
        out.sort_by(|a, b| b.0.total_cmp(&a.0));
        out.truncate(3);
        out.into_iter().map(|(_, n, low)| (n, low)).collect()
    }

    /// Point le plus loin dans une direction.
    fn support(&self, n: Vec3) -> f32 {
        (self.faces.iter().flatten()).fold(f32::MIN, |m, p| m.max(p.dot(n)))
    }

    /// Recentre et ramène la plus grande longueur à 1 m.
    fn settle(mut self) -> Self {
        let (mut volume, mut middle) = (0.0f32, Vec3::ZERO);
        for face in &self.faces {
            for k in 1..face.len() - 1 {
                let v = face[0].dot(face[k].cross(face[k + 1]));
                volume += v;
                middle += (face[0] + face[k] + face[k + 1]) * 0.25 * v;
            }
        }
        middle /= volume.max(1e-9);
        let far = (self.faces.iter().flatten()).fold(1e-6f32, |m, p| m.max(p.distance(middle)));
        for p in self.faces.iter_mut().flatten() {
            *p = (*p - middle) * 0.5 / far;
        }
        self
    }
}

/// Rotation telle que `Transform3d` l'écrit.
fn unit(rng: &mut Rng) -> Vec3 {
    let y = rng.next_f32() * 2.0 - 1.0;
    let a = rng.next_f32() * std::f32::consts::TAU;
    let r = (1.0 - y * y).max(0.0).sqrt();
    Vec3::new(r * exact::cos(a), y, r * exact::sin(a))
}

/// Forme n° `shape` d'une roche.
#[must_use]
pub fn stone(rock: Rock, shape: u8) -> Stone {
    let mut rng = Rng::new(0x57_0e00 + (rock as u64) * 97 + u64::from(shape));
    let mut any = |low: f32, high: f32| low + (high - low) * rng.next_f32();
    // Dimensions données par les fissures : dalles pour le schiste, cubes pour le granite.
    let half = match rock {
        Rock::Granite => Vec3::new(1.0, any(0.65, 0.9), any(0.7, 1.0)),
        Rock::Basalt => Vec3::new(1.0, any(0.5, 0.75), 1.0),
        Rock::Limestone | Rock::Sandstone => Vec3::new(1.0, any(0.35, 0.65), any(0.6, 0.95)),
        Rock::Chalk => Vec3::new(1.0, any(0.6, 0.85), any(0.7, 1.0)),
        Rock::Shale => Vec3::new(1.0, any(0.12, 0.25), any(0.5, 0.9)),
        Rock::Sand => Vec3::ONE,
    };
    let mut out = if rock == Rock::Basalt && !shape.is_multiple_of(3) {
        // Tronçon d'une colonne à six pans.
        let mut prism = Stone::cube(Vec3::new(2.0, any(0.5, 1.6), 2.0));
        for k in 0..6 {
            let a = std::f32::consts::TAU * (k as f32 + any(-0.12, 0.12)) / 6.0;
            prism.cut(
                Vec3::new(exact::cos(a), 0.0, exact::sin(a)),
                any(0.75, 0.95),
            );
        }
        prism
    } else {
        Stone::cube(half)
    };
    // Cassures : quelques grands éclats en travers.
    let breaks = if rock == Rock::Shale { 3 } else { 5 };
    for _ in 0..breaks {
        let n = unit(&mut rng);
        let reach = out.support(n);
        out.cut(n, reach * (0.72 + 0.2 * rng.next_f32()));
    }
    // Usure : les coins partent d'abord. Un galet en perd plus qu'un éclat frais.
    let round = rock.roundness();
    let chips = 6 + (round * 60.0) as usize;
    for _ in 0..chips {
        let n = unit(&mut rng);
        let reach = out.support(n);
        // Un coin dépasse bien plus qu'une face : on coupe à une part de ce qui dépasse.
        let flat = (half * n.abs()).max_element().max(0.2);
        let extra = (reach - flat).max(0.0);
        out.cut(
            n,
            reach - extra * (0.12 + 0.55 * round) * (0.6 + 0.4 * rng.next_f32()),
        );
    }
    out.settle()
}

/// Toutes les formes d'une roche.
#[must_use]
pub fn stones(rock: Rock) -> Vec<Stone> {
    (0..SHAPES).map(|k| stone(rock, k)).collect()
}

/// Choisit les blocs d'un éboulis (`scree`, épaisseur en m) : petits et nombreux en haut, gros et
/// rares au pied, comme dans un vrai pierrier (les gros roulent plus loin).
#[must_use]
pub fn choose(
    map: &Heightmap,
    subsoil: &Subsoil,
    scree: &[f32],
    (seed, water, most): (u32, f32, usize),
) -> Vec<Boulder> {
    let (cols, cell) = (map.cols(), map.spacing());
    let laid: Vec<usize> = (0..scree.len())
        .filter(|at| {
            let (i, j) = (at % cols, at / cols);
            let p = map.sample_pos(i, j);
            scree[*at] > 0.25
                && map.slope_at(p.x, p.y) < REST
                && i > 1
                && j > 1
                && i + 2 < cols
                && j + 2 < map.rows()
                && map.data()[*at] > water - 2.0
        })
        .collect();
    if laid.is_empty() || most == 0 {
        return Vec::new();
    }
    // Près d'un bloc sur deux roule trop loin ou ne trouve pas son appui.
    let most = most * 2;
    // Où il se passe quelque chose : une grille large garde les blocs à distance.
    let mut rng = Rng::new(u64::from(seed) ^ 0xb10c5);
    let wanted = ((laid.len() as f32 * cell * cell / 45.0) as usize).min(most);
    let mut busy: BTreeMap<(i32, i32), Vec<(Vec2, f32)>> = BTreeMap::new();
    let mut seats: BTreeMap<(Rock, u8), Vec<(Vec3, f32)>> = BTreeMap::new();
    let mut out = Vec::with_capacity(wanted);
    for _ in 0..wanted * 3 {
        if out.len() == wanted {
            break;
        }
        let at = laid[(rng.next_f32() * laid.len() as f32) as usize % laid.len()];
        let p = map.sample_pos(at % cols, at / cols)
            + Vec2::new(rng.next_f32() - 0.5, rng.next_f32() - 0.5) * cell;
        let ground = map.height_at(p.x, p.y);
        // La roche vient de plus haut : on remonte la pente jusqu'à la falaise.
        let mut top = p;
        for _ in 0..24 {
            let n = map.normal_at(top.x, top.y);
            let up = Vec2::new(-n.x, -n.z).normalize_or_zero();
            if up == Vec2::ZERO {
                break;
            }
            top += up * cell * 2.0;
        }
        let source = Vec3::new(top.x, map.height_at(top.x, top.y), top.y);
        let rock = subsoil.rock_at(source);
        if rock == Rock::Sand {
            continue;
        }
        // Loi de puissance des volumes d'éboulement : dix fois plus gros, bien plus rare.
        let draw = rng.next_f32().max(1e-4);
        let foot = (1.0 - map.slope_at(p.x, p.y) / 45.0).clamp(0.0, 1.0);
        let most = rock.block() * (1.6 + 3.0 * foot);
        let size = (rock.block() * 0.45 * exact::pow(draw, -0.42)).min(most);
        let key = [p.x, p.y].map(|v| (v / 6.0).floor() as i32);
        let near = (-1..=1).flat_map(|x| (-1..=1).map(move |z| (key[0] + x, key[1] + z)));
        if near
            .filter_map(|k| busy.get(&k))
            .flatten()
            .any(|(q, other)| q.distance(p) < (size + other) * 0.55)
        {
            continue;
        }
        busy.entry((key[0], key[1])).or_default().push((p, size));
        let shape = (rng.next_f32() * f32::from(SHAPES)) as u8 % SHAPES;
        // Un bloc finit sa course sur une de ses grandes faces, dans le sens de la pente.
        let sides = (seats.entry((rock, shape))).or_insert_with(|| stone(rock, shape).seats());
        let (under, low) = sides[(rng.next_f32() * sides.len() as f32) as usize % sides.len()];
        let slope = map.normal_at(p.x, p.y);
        let half = rng.next_f32() * std::f32::consts::PI;
        let axis = slope * exact::sin(half);
        let spin = Quat::from_xyzw(axis.x, axis.y, axis.z, exact::cos(half));
        out.push(Boulder {
            rock,
            shape,
            size,
            at: Vec3::new(p.x, ground, p.y) + slope * (low * size + 0.03),
            turn: (spin * Quat::from_rotation_arc(under, -slope)).normalize(),
        });
    }
    out
}

/// Frottement entre blocs et sol : des arêtes qui se calent les unes dans les autres.
pub const GRIP: f32 = 1.0;
/// Pente (degrés) au-delà de laquelle aucun bloc ne s'arrête.
const REST: f32 = 37.0;
/// Durée de la chute (s) et pas du calcul.
const FALL: f32 = 10.0;
const STEP: f32 = 1.0 / 60.0;

/// Le monde d'un essai : le sol fixe et des blocs qui tombent.
pub struct Quarry {
    /// Monde.
    pub world: World,
    physics: Physics3d,
    config: Physics3dConfig,
    /// Blocs, dans l'ordre donné.
    pub bodies: Vec<Entity>,
}

impl Quarry {
    /// Pose les blocs sur le sol donné, libres de rouler.
    ///
    /// # Errors
    /// Sol refusé par la physique.
    pub fn new(ground: &[(u64, StaticCollider3d)], blocks: &[Boulder]) -> Result<Self, String> {
        let mut world = World::new();
        let mut registry = ComponentRegistry::default();
        se_physics::register_physics3d_components(&mut registry).map_err(|e| e.to_string())?;
        let mut physics = Physics3d::default();
        let land = world.spawn(Transform3d::default()).id();
        for (key, piece) in ground {
            let mut piece = piece.clone();
            piece.friction = GRIP;
            (physics.insert_static(land, *key, &piece)).map_err(|e| e.to_string())?;
        }
        let mut shapes: BTreeMap<(Rock, u8), Vec<Vec3>> = BTreeMap::new();
        let mut bodies = Vec::with_capacity(blocks.len());
        for block in blocks {
            let points = (shapes.entry((block.rock, block.shape)))
                .or_insert_with(|| stone(block.rock, block.shape).points());
            let mut body = RigidBody3d::new(BodyKind::Dynamic);
            // Un bloc anguleux s'enfonce dans le pierrier et y perd vite son élan.
            body.angular_damping = 12.0;
            body.linear_damping = 1.0;
            let shape = ColliderShape3d::Convex {
                points: points.iter().map(|p| *p * block.size).collect(),
            };
            let mut collider = Collider3d::new(shape);
            collider.friction = GRIP;
            collider.density = 2600.0;
            let place = Transform3d {
                translation: block.at,
                rotation: degrees_from_quat(block.turn),
                ..Transform3d::default()
            };
            bodies.push(world.spawn((place, body, collider)).id());
        }
        Ok(Self {
            world,
            physics,
            config: Physics3dConfig::default(),
            bodies,
        })
    }

    /// Avance d'un pas.
    pub fn step(&mut self) {
        self.physics.step(&mut self.world, STEP, self.config);
    }

    /// Avance de `seconds`.
    pub fn run(&mut self, seconds: f32) {
        for _ in 0..(seconds / STEP).round() as usize {
            self.step();
        }
    }

    /// Place, orientation et vitesse d'un bloc.
    #[must_use]
    pub fn read(&self, k: usize) -> Option<(Vec3, Quat, f32)> {
        let at = self.world.get::<Transform3d>(*self.bodies.get(k)?)?;
        let body = self.world.get::<RigidBody3d>(self.bodies[k])?;
        Some((at.translation, at.quat(), body.velocity.length()))
    }
}

/// Laisse tomber les blocs, puis garde ceux qui ont trouvé leur équilibre, `most` au plus.
///
/// # Errors
/// Sol refusé par la physique.
pub fn drop_all(
    ground: &[(u64, StaticCollider3d)],
    blocks: &[Boulder],
    most: usize,
) -> Result<Vec<Boulder>, String> {
    if blocks.is_empty() {
        return Ok(Vec::new());
    }
    let mut left = blocks.to_vec();
    for seconds in [FALL, 5.0, 3.0] {
        let mut quarry = Quarry::new(ground, &left)?;
        quarry.run(seconds);
        let before: Vec<_> = (0..left.len()).map(|k| quarry.read(k)).collect();
        quarry.run(2.0);
        left = (left.iter().enumerate())
            .filter_map(|(k, block)| {
                let (at, turn, _) = quarry.read(k)?;
                let still = before[k]?.0.distance(at) < 0.002 && at.distance(block.at) < 60.0;
                (still && at.is_finite()).then_some(Boulder { at, turn, ..*block })
            })
            .collect();
    }
    // Le surplus part avant les vérifications : un bloc retiré après laisserait tomber son voisin.
    left.truncate(most);
    // Reprise à zéro, comme si quelqu'un vérifiait : qui bouge s'en va. Son voisin perd peut-être
    // son appui : on revoit les alentours jusqu'à ce qu'ils tiennent, puis l'ensemble.
    for _ in 0..CHECKS {
        let mut gone = restless(ground, &mut left, |_| true)?;
        if gone.is_empty() {
            break;
        }
        while !gone.is_empty() {
            let (inside, outside) = near(&left, &gone);
            if inside.is_empty() {
                break;
            }
            // Ceux du bord ont perdu leurs voisins du dehors : on ne les juge pas.
            let count = inside.len();
            let mut around: Vec<Boulder> = [inside, outside].concat();
            gone = restless(ground, &mut around, |k| k < count)?;
            left.retain(|block| !gone.contains(&block.at));
        }
    }
    Ok(left)
}

/// Laisse les blocs à la physique et retire ceux qui bougent parmi ceux que `judged` désigne.
/// Renvoie leurs places. Un bloc qui n'est pas endormi glisse encore, même d'un millimètre par
/// seconde : en une minute, cela se voit.
fn restless(
    ground: &[(u64, StaticCollider3d)],
    blocks: &mut Vec<Boulder>,
    judged: impl Fn(usize) -> bool,
) -> Result<Vec<Vec3>, String> {
    let mut quarry = Quarry::new(ground, blocks)?;
    quarry.run(8.0);
    let mut gone = Vec::new();
    let mut k = 0;
    blocks.retain(|block| {
        let still = (quarry.read(k))
            .is_some_and(|(at, _, speed)| at.distance(block.at) < 0.008 && speed == 0.0);
        k += 1;
        if !still && judged(k - 1) {
            gone.push(block.at);
        }
        still
    });
    Ok(gone)
}

/// Blocs que le départ de ceux qui étaient en `gone` peut faire bouger, puis ceux qui les calent.
fn near(blocks: &[Boulder], gone: &[Vec3]) -> (Vec<Boulder>, Vec<Boulder>) {
    let far = |b: &Boulder| {
        (gone.iter().map(|at| at.distance_squared(b.at))).fold(f32::INFINITY, f32::min)
    };
    let within = |low: f32, high: f32| {
        let kept = blocks
            .iter()
            .filter(|b| (low * low..high * high).contains(&far(b)));
        kept.copied().collect()
    };
    (within(0.0, SHAKEN), within(SHAKEN, 2.0 * SHAKEN))
}

/// Distance (m) où le départ d'un bloc peut en faire bouger un autre.
const SHAKEN: f32 = 15.0;
/// Vérifications au plus.
const CHECKS: usize = 12;

/// Plus petit bloc qui arrête un joueur (m) ; les cailloux ne sont que dessinés.
pub const SOLID: f32 = 0.5;
/// Première clé des blocs parmi les formes solides d'un terrain.
pub const BLOCK_KEY: u64 = 1 << 41;

/// Formes solides des blocs, posés comme décor fixe.
#[must_use]
pub fn colliders(blocks: &[Boulder]) -> Vec<(u64, StaticCollider3d)> {
    let mut shapes: BTreeMap<(Rock, u8), Vec<Vec3>> = BTreeMap::new();
    (blocks.iter().enumerate())
        .filter(|(_, b)| b.size >= SOLID)
        .map(|(k, b)| {
            let points = (shapes.entry((b.rock, b.shape)))
                .or_insert_with(|| stone(b.rock, b.shape).points());
            let mut piece = StaticCollider3d::new(
                StaticShape3d::Convex {
                    points: points.iter().map(|p| *p * b.size).collect(),
                },
                b.at,
                CollisionLayer::Terrain,
            );
            piece.rotation = b.turn;
            (BLOCK_KEY + k as u64, piece)
        })
        .collect()
}

/// Maillage des blocs donnés, en coordonnées du monde.
#[must_use]
pub fn mesh(blocks: &[Boulder], paint: &super::paint::Paint<'_>) -> TerrainMesh {
    let mut out = TerrainMesh::default();
    let mut shapes: BTreeMap<(Rock, u8), Stone> = BTreeMap::new();
    for (k, b) in blocks.iter().enumerate() {
        let form = (shapes.entry((b.rock, b.shape))).or_insert_with(|| stone(b.rock, b.shape));
        // Un bloc usé n'a plus d'arête nette : ses normales suivent sa rondeur.
        let soft = (b.rock.roundness() - 0.2).clamp(0.0, 0.7);
        let tint = 0.86 + 0.24 * crate::noise::hash_unit(k as i32, i32::from(b.shape), 0x71e7);
        for face in &form.faces {
            let flat = (face[1] - face[0])
                .cross(face[2] - face[0])
                .normalize_or(Vec3::Y);
            let first = out.positions.len() as u32;
            for p in face {
                let n = b.turn * flat.lerp(p.normalize_or(flat), soft).normalize_or(flat);
                let at = b.at + b.turn * (*p * b.size);
                out.positions.push(at.to_array());
                out.normals.push(n.to_array());
                // Ses lits ont basculé avec lui, et chaque bloc vient d'une autre hauteur.
                out.uvs
                    .push([p.y * b.size + k as f32 * 7.31, b.rock.layered()]);
                out.colors
                    .push(super::linear(paint.block(at, n, b.rock, tint)));
            }
            for k in 1..face.len() as u32 - 1 {
                out.indices.extend([first, first + k, first + k + 1]);
            }
        }
    }
    out
}
