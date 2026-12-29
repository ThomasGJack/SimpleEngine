//! Phase 161 : les gouttes, prêtes à dessiner. Une seule peau lisse enveloppe celles qui se
//! touchent (Zhu et Bridson, 2005), découpée sur une trame aussi fine qu'elles.

use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec3, IVec3, Vec2, Vec3};
use se_core::CellMap;
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_liquid::bulk::Skin;
use se_liquid::{Droplet, LiquidDrops, SkinDresser, ThreadPoint};
use se_render::{FlowMesh, FlowVertex, fold_normal};

use crate::flow_view::{FlowPicture, move_by};

/// Portée d'une goutte sur la trame, et rayon de sa peau, en côtés de cube de même volume.
const REACH: f32 = 1.6;
const SKIN: f32 = 0.55;
/// Poids total sous lequel deux gouttes voisines ne sont pas encore réunies.
const JOINED: f32 = 0.5;
/// Pas de la trame, en côtés.
const MESH: f32 = 0.55;
/// Étalement le plus large d'une goutte posée loin des autres, et celui d'une goutte seule : un
/// film plus mince que les gouttes du calcul reste d'un seul tenant.
const SPREAD: f32 = 3.4;
const ALONE: f32 = 1.8;
/// Au-delà de ce nombre de gouttes, la trame est moins fine.
const MANY: usize = 2000;
/// Côté d'un bloc de la trame.
const SIDE: i32 = 8;
const NODES: usize = (SIDE * SIDE * SIDE) as usize;

/// Point de la trame : poids, puis position, vitesse et côté moyens (pas encore divisés).
#[derive(Clone, Copy, Default)]
struct Node {
    weight: f32,
    at: Vec3,
    velocity: Vec3,
    side: f32,
    age: f32,
    /// Normale du sol, allongée par l'étalement au-delà de 1.
    film: Vec3,
}

/// Goutte telle qu'elle se dessine : aplatie sur ce qui la porte.
struct Bead {
    drop: Droplet,
    film: Vec3,
}

/// Aplatit les gouttes posées là où elles sont trop écartées pour se toucher.
fn flatten(drops: &[Droplet]) -> Vec<Bead> {
    let widest = drops.iter().map(|d| d.volume).fold(1e-12, f32::max).cbrt();
    let cell = SPREAD * widest;
    let key = |p: Vec3| (p / cell).floor().as_ivec3();
    let mut near: CellMap<IVec3, Vec<Vec3>> = CellMap::default();
    for d in drops {
        near.entry(key(d.at)).or_default().push(d.at);
    }
    se_core::par_map(drops, 64, |_, d| {
        let mut bead = Bead {
            drop: *d,
            film: Vec3::ZERO,
        };
        if d.rests == Vec3::ZERO {
            return bead;
        }
        let side = d.volume.cbrt();
        // Les quatre plus proches disent l'écart entre gouttes.
        let mut gaps = [f32::MAX; 4];
        let home = key(d.at);
        for c in 0..27 {
            let cell = home + IVec3::new(c % 3 - 1, c / 3 % 3 - 1, c / 9 - 1);
            for other in near.get(&cell).into_iter().flatten() {
                let gap = other.distance(d.at);
                if gap > 1e-6 && gap < gaps[3] {
                    gaps[3] = gap;
                    gaps.sort_unstable_by(f32::total_cmp);
                }
            }
        }
        let known: Vec<f32> = (gaps.into_iter())
            .filter(|g| *g < 1.6 * SPREAD * side)
            .collect();
        let spread = if known.len() < 2 {
            ALONE
        } else {
            (known.iter().sum::<f32>() / known.len() as f32 / side).clamp(1.0, SPREAD)
        };
        if spread > 1.05 {
            bead.film = d.rests * (spread - 1.0);
            // Le même volume sur plus de surface : le dessus s'abaisse, le bas entre dans le sol.
            bead.drop.at -= d.rests * SKIN * side * (1.0 - 1.0 / (spread * spread));
        }
        bead
    })
}

/// Écart à l'axe d'une goutte, ramené à ce qu'il serait si elle était ronde.
fn rounded(away: Vec3, film: Vec3) -> Vec3 {
    let wide = film.length();
    if wide < 1e-3 {
        return away;
    }
    let up = film / wide;
    let along = up * away.dot(up);
    along + (away - along) / (1.0 + wide)
}

/// Trame autour des gouttes : seuls les blocs qu'elles touchent existent.
struct Grid {
    step: f32,
    /// Place de chaque bloc dans `nodes`.
    blocks: CellMap<IVec3, u32>,
    /// Blocs dans l'ordre de leur position.
    order: Vec<IVec3>,
    nodes: Vec<Box<[Node; NODES]>>,
}

fn split(node: IVec3) -> (IVec3, usize) {
    let block = node.div_euclid(IVec3::splat(SIDE));
    let l = node - block * SIDE;
    (block, (l.x + SIDE * (l.y + SIDE * l.z)) as usize)
}

impl Grid {
    fn new(beads: &[Bead], step: f32) -> Self {
        // Points de la trame qu'une goutte peut toucher.
        let bounds = |b: &Bead| {
            let reach = (REACH * b.drop.volume.cbrt()).max(step);
            let far = reach * (1.0 + b.film.length());
            let low = ((b.drop.at - far) / step).ceil().as_ivec3();
            (reach, low, ((b.drop.at + far) / step).floor().as_ivec3())
        };
        let mut near: CellMap<IVec3, Vec<u32>> = CellMap::default();
        for (i, bead) in beads.iter().enumerate() {
            let (_, low, high) = bounds(bead);
            let (low, high) = (split(low).0, split(high).0);
            for z in low.z..=high.z {
                for y in low.y..=high.y {
                    for x in low.x..=high.x {
                        let list = near.entry(IVec3::new(x, y, z)).or_default();
                        list.push(i as u32);
                    }
                }
            }
        }
        let mut parts: Vec<(IVec3, Vec<u32>)> = near.into_iter().collect();
        parts.sort_unstable_by_key(|(block, _)| block.to_array());
        // Chaque bloc additionne ses gouttes dans leur ordre : même somme quel que soit le fil.
        let nodes = se_core::par_map(&parts, 4, |_, (block, list)| {
            let mut nodes = Box::new([Node::default(); NODES]);
            let mut empty = true;
            let (first, last) = (*block * SIDE, *block * SIDE + (SIDE - 1));
            for i in list {
                let bead = &beads[*i as usize];
                let Bead { drop, film } = bead;
                let side = drop.volume.cbrt();
                let (reach, low, high) = bounds(bead);
                let (low, high) = (low.max(first), high.min(last));
                for z in low.z..=high.z {
                    for y in low.y..=high.y {
                        for x in low.x..=high.x {
                            let node = IVec3::new(x, y, z);
                            let away =
                                rounded(node.as_vec3() * step - drop.at, *film).length_squared();
                            let w = 1.0 - away / (reach * reach);
                            if w <= 0.0 {
                                continue;
                            }
                            let w = w * w * w;
                            let l = node - first;
                            let n = &mut nodes[(l.x + SIDE * (l.y + SIDE * l.z)) as usize];
                            n.weight += w;
                            n.at += drop.at * w;
                            n.velocity += drop.velocity * w;
                            n.side += side * w;
                            n.age += drop.age * w;
                            n.film += *film * w;
                            empty = false;
                        }
                    }
                }
            }
            (!empty).then_some(nodes)
        });
        let mut grid = Self {
            step,
            blocks: CellMap::default(),
            order: Vec::new(),
            nodes: Vec::new(),
        };
        for ((block, _), nodes) in parts.into_iter().zip(nodes) {
            if let Some(nodes) = nodes {
                grid.blocks.insert(block, grid.nodes.len() as u32);
                grid.order.push(block);
                grid.nodes.push(nodes);
            }
        }
        grid
    }

    fn node(&self, at: IVec3) -> Node {
        let (block, i) = split(at);
        (self.blocks.get(&block)).map_or(Node::default(), |b| self.nodes[*b as usize][i])
    }

    /// Distance à la peau : négative dans le liquide.
    fn distance(&self, at: IVec3, node: &Node) -> f32 {
        if node.weight <= 1e-6 {
            return self.step;
        }
        let side = node.side / node.weight;
        let center = node.at / node.weight;
        let away = at.as_vec3() * self.step - center;
        let skin = rounded(away, node.film / node.weight).length() - SKIN * side;
        skin.max((JOINED - node.weight) * side)
    }

    /// Arêtes du bloc `block`, le `at`-ième, que la peau traverse : les quatre cases autour de
    /// chacune forment un carré. `true` : le liquide est au début de l'arête.
    fn crossed(&self, at: usize, block: IVec3) -> Vec<([IVec3; 4], bool)> {
        let mut out = Vec::new();
        let own = &self.nodes[at];
        let inside: [bool; NODES] = std::array::from_fn(|i| {
            let (i, node) = (i as i32, &own[i]);
            let l = IVec3::new(i % SIDE, i / SIDE % SIDE, i / (SIDE * SIDE));
            self.distance(block * SIDE + l, node) < 0.0
        });
        // Les blocs suivants sur chaque axe : une seule recherche pour toutes leurs arêtes.
        let beside = IVec3::AXES.map(|along| {
            let next = self.blocks.get(&(block + along));
            next.map(|b| &self.nodes[*b as usize])
        });
        let strides = [1, SIDE as usize, (SIDE * SIDE) as usize];
        for (i, here) in inside.into_iter().enumerate() {
            let n = i as i32;
            let l = IVec3::new(n % SIDE, n / SIDE % SIDE, n / (SIDE * SIDE));
            let node = block * SIDE + l;
            for axis in 0..3 {
                let there = if l[axis] + 1 < SIDE {
                    inside[i + strides[axis]]
                } else {
                    let place = i - (SIDE as usize - 1) * strides[axis];
                    beside[axis]
                        .is_some_and(|b| self.distance(node + IVec3::AXES[axis], &b[place]) < 0.0)
                };
                if here != there {
                    let (u, v) = (IVec3::AXES[(axis + 1) % 3], IVec3::AXES[(axis + 2) % 3]);
                    out.push(([node - u - v, node - v, node, node - u], here));
                }
            }
        }
        out
    }
}

/// Coins d'une case, dans l'ordre x, y, z.
fn corner(i: i32) -> IVec3 {
    IVec3::new(i & 1, i >> 1 & 1, i >> 2 & 1)
}

/// Peau des gouttes, en un ou plusieurs maillages.
fn skin(drops: &[Droplet]) -> Vec<Arc<FlowMesh>> {
    if drops.is_empty() {
        return Vec::new();
    }
    let side = (drops.iter().map(|d| d.volume).sum::<f32>() / drops.len() as f32).cbrt();
    let coarse = (drops.len() as f32 / MANY as f32).cbrt().max(1.0);
    let (alone, close) = apart(flatten(drops));
    let mut out = balls(&alone);
    if close.is_empty() {
        return out;
    }
    let grid = Grid::new(&close, side * MESH * coarse);
    // Hauteur de liquide à la verticale de chaque point : ce que la lumière traverse.
    let mut columns: CellMap<(i32, i32), f32> = CellMap::default();
    let wide = 2.0 * side;
    for Bead { drop: d, .. } in &close {
        let key = (
            (d.at.x / wide).floor() as i32,
            (d.at.z / wide).floor() as i32,
        );
        *columns.entry(key).or_default() += d.volume / (wide * wide);
    }
    let quads = se_core::par_map(&grid.order, 2, |at, block| grid.crossed(at, *block));
    // Les sommets, numérotés dans l'ordre où ils servent, sont placés ensuite tous ensemble.
    let mut places: CellMap<IVec3, u16> = CellMap::default();
    let (mut cells, mut indices) = (Vec::new(), Vec::new());
    let mut finish = |cells: &mut Vec<IVec3>, indices: &mut Vec<u16>| {
        let place = |_: usize, cell: &IVec3| vertex(&grid, *cell, side, wide, &columns);
        out.push(Arc::new(FlowMesh {
            vertices: se_core::par_map(cells, 128, place),
            indices: std::mem::take(indices),
        }));
        cells.clear();
    };
    for quads in quads {
        if cells.len() > usize::from(u16::MAX) - 4 * NODES {
            finish(&mut cells, &mut indices);
            places.clear();
        }
        for (around, here) in quads {
            let [a, b, c, d] = around.map(|cell| {
                *places.entry(cell).or_insert_with(|| {
                    cells.push(cell);
                    (cells.len() - 1) as u16
                })
            });
            if here {
                indices.extend([a, b, c, a, c, d]);
            } else {
                indices.extend([a, c, b, a, d, c]);
            }
        }
    }
    finish(&mut cells, &mut indices);
    out
}

/// Sépare les gouttes qui ne touchent aucune autre.
fn apart(beads: Vec<Bead>) -> (Vec<Bead>, Vec<Bead>) {
    let reach = |b: &Bead| REACH * b.drop.volume.cbrt() * (1.0 + b.film.length());
    let cell = 2.0 * beads.iter().map(reach).fold(1e-6, f32::max);
    let key = |p: Vec3| (p / cell).floor().as_ivec3();
    let mut near: CellMap<IVec3, Vec<(Vec3, f32)>> = CellMap::default();
    for b in &beads {
        (near.entry(key(b.drop.at)).or_default()).push((b.drop.at, reach(b)));
    }
    let touched = |_: usize, b: &Bead| {
        let (home, own) = (key(b.drop.at), reach(b));
        // Elle se trouve elle-même : il en faut une deuxième.
        (0..27)
            .filter_map(|c| near.get(&(home + IVec3::new(c % 3 - 1, c / 3 % 3 - 1, c / 9 - 1))))
            .flatten()
            .filter(|(at, far)| at.distance(b.drop.at) < own + far)
            .nth(1)
            .is_some()
    };
    let touches = se_core::par_map(&beads, 128, touched);
    let (mut close, mut alone) = (Vec::with_capacity(beads.len()), Vec::new());
    for (bead, touches) in beads.into_iter().zip(touches) {
        if touches { &mut close } else { &mut alone }.push(bead);
    }
    (alone, close)
}

/// Tranches et côtés d'une goutte seule.
const RINGS: u16 = 5;
const SIDES: u16 = 8;

/// Gouttes seules : des boules, aplaties sur ce qui les porte.
fn balls(beads: &[Bead]) -> Vec<Arc<FlowMesh>> {
    let each = usize::from((RINGS + 1) * SIDES);
    let most = usize::from(u16::MAX) / each;
    let turn = std::f32::consts::TAU / f32::from(SIDES);
    (beads.chunks(most))
        .map(|beads| {
            let mut mesh = FlowMesh::default();
            for Bead { drop, film } in beads {
                let side = drop.volume.cbrt();
                let up = film.normalize_or(Vec3::Y);
                let (right, front) = up.any_orthonormal_pair();
                let (tall, wide) = (SKIN * side, SKIN * side * (1.0 + film.length()));
                let base = mesh.vertices.len() as u16;
                for ring in 0..=RINGS {
                    let (sin, cos) =
                        (std::f32::consts::PI * f32::from(ring) / f32::from(RINGS)).sin_cos();
                    for k in 0..SIDES {
                        let (s, c) = (turn * f32::from(k)).sin_cos();
                        let flat = (right * c + front * s) * sin;
                        let normal = (flat / wide + up * cos / tall).normalize_or(up);
                        mesh.vertices.push(FlowVertex {
                            position: (drop.at + flat * wide + up * cos * tall).to_array(),
                            slope: fold_normal(normal),
                            flow: [drop.velocity.x, drop.velocity.z],
                            depth: side,
                            rise: drop.velocity.y,
                            foam: drop.age,
                            murk: 0.0,
                        });
                        if ring > 0 {
                            let next = (k + 1) % SIDES;
                            let (a, b) = (base + (ring - 1) * SIDES + k, base + ring * SIDES + k);
                            let (c, d) =
                                (base + (ring - 1) * SIDES + next, base + ring * SIDES + next);
                            mesh.indices.extend([a, b, c, c, b, d]);
                        }
                    }
                }
            }
            Arc::new(mesh)
        })
        .collect()
}

/// Côtés d'un filet dessiné.
const ROUND: u16 = 10;

/// Filets en l'air : des tubes lisses, fermés aux deux bouts.
///
/// Entre deux ticks, l'image recule ce qui bouge. Un filet qui va du bec au tas garde sa forme
/// pendant que le liquide y passe : seul un bout libre bouge.
fn tubes(threads: &[Vec<ThreadPoint>], steady: bool) -> Vec<Arc<FlowMesh>> {
    let mut out = Vec::new();
    let mut mesh = FlowMesh::default();
    for thread in threads {
        let Some(last) = thread.last() else { continue };
        let mut line = thread.clone();
        // Le bas s'enfonce un peu dans ce qu'il touche.
        let mut end = *last;
        let gap = match thread.len() {
            0 | 1 => 0.0,
            n => last.at.distance(thread[n - 2].at),
        };
        // Le premier point d'un filet tenu par le bec a l'âge zéro.
        let loose = [thread[0].age > 0.0, !steady].map(|free| if free { 1.0 } else { 0.0 });
        end.at += last.velocity.normalize_or(Vec3::NEG_Y) * gap.max(last.radius * 2.0);
        line.push(end);
        if mesh.vertices.len() + (line.len() + 2) * usize::from(ROUND) > usize::from(u16::MAX) {
            out.push(Arc::new(std::mem::take(&mut mesh)));
        }
        let mut side = Vec3::ZERO;
        for i in 0..line.len() {
            let p = line[i];
            let (before, after) = (line[i.saturating_sub(1)], line[(i + 1).min(line.len() - 1)]);
            let along = (after.at - before.at).normalize_or(Vec3::NEG_Y);
            // Le même repère suit le filet, sans vriller.
            side = side
                .reject_from_normalized(along)
                .try_normalize()
                .unwrap_or_else(|| along.any_orthonormal_vector());
            let other = along.cross(side);
            let smooth = (before.radius + 2.0 * p.radius + after.radius) / 4.0;
            let radius = if i + 1 == line.len() {
                0.3 * smooth
            } else {
                smooth
            };
            let base = mesh.vertices.len() as u16;
            let t = i as f32 / (line.len() - 1) as f32;
            let moves = p.velocity * (loose[0] + (loose[1] - loose[0]) * t);
            for k in 0..ROUND {
                let (sin, cos) =
                    (std::f32::consts::TAU * f32::from(k) / f32::from(ROUND)).sin_cos();
                let out = side * cos + other * sin;
                mesh.vertices.push(FlowVertex {
                    position: (p.at + out * radius).to_array(),
                    slope: fold_normal(out),
                    flow: [moves.x, moves.z],
                    depth: 1.6 * radius,
                    rise: moves.y,
                    // Négatif : un filet, que la lumière traverse comme une lentille.
                    foam: -p.age.max(1e-3),
                    murk: 0.0,
                });
                if i > 0 {
                    let next = (k + 1) % ROUND;
                    let (a, b) = (base - ROUND + k, base - ROUND + next);
                    let (c, d) = (base + k, base + next);
                    mesh.indices.extend([a, b, c, b, d, c]);
                }
            }
            if i == 0 || i + 1 == line.len() {
                for k in 1..ROUND - 1 {
                    let (a, b, c) = (base, base + k, base + k + 1);
                    mesh.indices
                        .extend(if i == 0 { [a, c, b] } else { [a, b, c] });
                }
            }
        }
    }
    if !mesh.vertices.is_empty() {
        out.push(Arc::new(mesh));
    }
    out
}

/// Sommet d'une case que la peau traverse : la moyenne des passages sur ses arêtes.
fn vertex(
    grid: &Grid,
    cell: IVec3,
    side: f32,
    wide: f32,
    columns: &CellMap<(i32, i32), f32>,
) -> FlowVertex {
    let mut value = [0.0; 8];
    let (mut velocity, mut age, mut weight) = (Vec3::ZERO, 0.0, 0.0);
    let mut slope = Vec3::ZERO;
    let mut nodes = [Node::default(); 8];
    for (i, value) in value.iter_mut().enumerate() {
        let c = corner(i as i32);
        let node = grid.node(cell + c);
        nodes[i] = node;
        *value = grid.distance(cell + c, &node);
        velocity += node.velocity;
        age += node.age;
        weight += node.weight;
        slope += (c * 2 - 1).as_vec3() * *value;
    }
    let (mut sum, mut count) = (Vec3::ZERO, 0.0);
    for i in 0..8_usize {
        for bit in [1, 2, 4] {
            let j = i | bit;
            if j != i && (value[i] < 0.0) != (value[j] < 0.0) {
                let t = value[i] / (value[i] - value[j]);
                sum += corner(i as i32)
                    .as_vec3()
                    .lerp(corner(j as i32).as_vec3(), t);
                count += 1.0;
            }
        }
    }
    let local = if count > 0.0 {
        sum / count
    } else {
        Vec3::splat(0.5)
    };
    let at = on_skin(
        (cell.as_vec3() + local) * grid.step,
        local,
        &nodes,
        grid.step,
    );
    let velocity = velocity / weight.max(1e-6);
    // Entre les quatre colonnes les plus proches, sans marche.
    let place = Vec2::new(at.x, at.z) / wide - 0.5;
    let first = place.floor();
    let t = place - first;
    let column = |x: i32, z: i32| {
        let key = (first.x as i32 + x, first.y as i32 + z);
        columns.get(&key).copied().unwrap_or(0.0)
    };
    let near = column(0, 0) + (column(1, 0) - column(0, 0)) * t.x;
    let far = column(0, 1) + (column(1, 1) - column(0, 1)) * t.x;
    FlowVertex {
        position: at.to_array(),
        slope: fold_normal(slope.normalize_or(Vec3::Y)),
        flow: [velocity.x, velocity.z],
        depth: (near + (far - near) * t.y).max(0.7 * side),
        rise: velocity.y,
        // Une goutte ne mousse pas : ce champ porte son âge.
        foam: age / weight.max(1e-6),
        murk: 0.0,
    }
}

/// Pose un sommet sur la vraie peau. Une goutte seule ne couvre que quelques points de la trame :
/// sans cela, sa taille changerait du simple au double selon sa place entre eux.
fn on_skin(at: Vec3, local: Vec3, nodes: &[Node; 8], step: f32) -> Vec3 {
    let mut here = Node::default();
    for (i, node) in nodes.iter().enumerate() {
        let c = corner(i as i32).as_vec3();
        let part = (c * local + (1.0 - c) * (1.0 - local)).element_product();
        here.weight += node.weight * part;
        here.at += node.at * part;
        here.side += node.side * part;
        here.film += node.film * part;
    }
    if here.weight <= 1e-6 {
        return at;
    }
    let (center, side) = (here.at / here.weight, here.side / here.weight);
    let away = at - center;
    let round = rounded(away, here.film / here.weight).length();
    // Sur un film, la correction suit la normale de l'ellipsoïde d'assez près.
    let miss = (SKIN * side - round) * (away.length() / round.max(1e-6)).min(1.5);
    // Là où deux gouttes se rejoignent, c'est leur poids qui fait la peau.
    if here.weight < 1.2 * JOINED {
        return at;
    }
    at + away.normalize_or_zero() * miss.clamp(-step, step)
}

/// Peau d'un écoulement complet, et les gouttes qui s'en sont détachées.
fn flowing(skin: &Skin) -> Vec<Arc<FlowMesh>> {
    const NONE: u16 = u16::MAX;
    let mut out = Vec::new();
    let mut mesh = FlowMesh::default();
    let mut places = vec![NONE; skin.points.len()];
    let mut taken: Vec<u32> = Vec::new();
    for triangle in skin.triangles.as_chunks::<3>().0 {
        if mesh.vertices.len() + 3 >= usize::from(NONE) {
            out.push(Arc::new(std::mem::take(&mut mesh)));
            for n in taken.drain(..) {
                places[n as usize] = NONE;
            }
        }
        for n in triangle {
            let (place, p) = (&mut places[*n as usize], &skin.points[*n as usize]);
            if *place == NONE {
                *place = mesh.vertices.len() as u16;
                taken.push(*n);
                mesh.vertices.push(FlowVertex {
                    position: p.at.to_array(),
                    slope: fold_normal(p.normal),
                    flow: [p.velocity.x, p.velocity.z],
                    depth: p.thick,
                    rise: p.velocity.y,
                    // Négatif : un filet, que la lumière traverse comme une lentille.
                    foam: if p.thread { -p.age.max(1e-3) } else { p.age },
                    murk: 0.0,
                });
            }
            mesh.indices.push(*place);
        }
    }
    if !mesh.indices.is_empty() {
        out.push(Arc::new(mesh));
    }
    out.extend(self::skin(&skin.loose));
    out
}

struct Kept {
    revision: u32,
    /// Peau de l'écoulement complet dessinée, dans l'ordre du tick.
    slice: usize,
    /// Origine de l'image pour laquelle les peaux sont faites (phase 113).
    origin: DVec3,
    meshes: Vec<Arc<FlowMesh>>,
    seen: bool,
}

/// Peaux gardées d'une image à l'autre.
#[derive(Resource, Default)]
struct Skins(HashMap<Entity, Kept>);

/// Gouttes de la scène. `alpha` : avancée de l'image entre les deux derniers ticks.
/// Les positions partent de `origin`.
pub(crate) fn pictures(world: &mut World, origin: DVec3, alpha: f32) -> Vec<FlowPicture> {
    let mut query = world.query::<(Entity, &LiquidDrops)>();
    let any = query.iter(world).any(|(_, d)| !d.is_empty());
    let mut skins = world.remove_resource::<Skins>().unwrap_or_default();
    if !any {
        return Vec::new();
    }
    if !world.contains_resource::<SkinDresser>() {
        let dress = |skin: &Skin| -> se_liquid::Dressed { Arc::new(flowing(skin)) };
        world.insert_resource(SkinDresser(Arc::new(dress)));
    }
    let step = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    for kept in skins.0.values_mut() {
        kept.seen = false;
    }
    let mut out = Vec::new();
    for (entity, blob) in query.iter(world) {
        let asleep = blob.is_asleep();
        let behind = if asleep {
            0.0
        } else {
            blob.lag().unwrap_or((1.0 - alpha.clamp(0.0, 1.0)) * step)
        };
        let whole = blob.flowing_skin(behind);
        let Some(middle) = (whole.and_then(|w| w.1.skin.points.first().map(|p| p.at)))
            .or_else(|| whole?.1.skin.loose.first().map(|d| d.at))
            .or_else(|| blob.drops.first().map(|d| d.at))
        else {
            continue;
        };
        let slice = whole.map_or(0, |w| w.0);
        let kept = skins.0.entry(entity).or_insert_with(|| Kept {
            revision: blob.revision().wrapping_sub(1),
            slice,
            origin,
            meshes: Vec::new(),
            seen: true,
        });
        kept.seen = true;
        if kept.revision != blob.revision() || kept.slice != slice {
            let settled: Vec<Droplet> =
                (blob.drops.iter().filter(|d| !d.flying)).copied().collect();
            kept.meshes = skin(&settled);
            kept.meshes.extend(tubes(&blob.threads(), blob.is_steady()));
            if let Some((_, shown, _)) = whole {
                // Le maillage est déjà fait dans le fil du calcul, sauf à la toute première image.
                let ready = shown.dressed.as_ref();
                match ready.and_then(|d| d.downcast_ref::<Vec<Arc<FlowMesh>>>()) {
                    Some(meshes) => kept.meshes.extend(meshes.iter().cloned()),
                    None => kept.meshes.extend(flowing(&shown.skin)),
                }
            }
            kept.origin = DVec3::ZERO;
        }
        let shift = (kept.origin - origin).as_vec3();
        if shift != Vec3::ZERO {
            for mesh in &mut kept.meshes {
                move_by(mesh, shift);
            }
        }
        kept.origin = origin;
        kept.revision = blob.revision();
        kept.slice = slice;
        out.push(FlowPicture {
            liquid: blob.liquid.clone(),
            drops: true,
            meshes: kept.meshes.clone(),
            center: (middle.as_dvec3() - origin).as_vec3(),
            size: Vec2::ONE,
            // Les éclaboussures d'un écoulement complet reculent avec lui : l'écart reste sous une
            // image.
            lag: whole.map_or(behind, |w| w.2),
            here: None,
        });
    }
    skins.0.retain(|_, k| k.seen);
    world.insert_resource(skins);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn volume(meshes: &[Arc<FlowMesh>]) -> f32 {
        let mut six = 0.0;
        // Depuis un sommet : loin du centre du monde, les produits perdraient leurs décimales.
        let from = Vec3::from(meshes[0].vertices[0].position);
        for mesh in meshes {
            for t in mesh.indices.as_chunks::<3>().0 {
                let [a, b, c] =
                    t.map(|i| Vec3::from(mesh.vertices[usize::from(i)].position) - from);
                six += a.dot(b.cross(c));
            }
        }
        six / 6.0
    }

    /// La peau est fermée, tournée vers l'extérieur, et enferme à peu près le volume versé.
    #[test]
    fn the_skin_holds_the_liquid() {
        let mut blob = LiquidDrops::new("water");
        blob.spill(Vec3::new(1.0, 2.0, 3.0), 0.01, Vec3::ZERO);
        let ratio = volume(&skin(&blob.drops)) / 0.01;
        assert!((0.9..1.15).contains(&ratio), "{ratio}");
        // Ni la place d'une goutte sur la trame, ni l'arrondi, ne changent sa taille.
        let far: Vec<Droplet> = (0..40)
            .map(|i| Droplet {
                at: Vec3::new(i as f32, i as f32 * 0.0371, i as f32 * 0.0013),
                velocity: Vec3::ZERO,
                volume: 1e-6,
                ..Droplet::default()
            })
            .collect();
        // Quelques facettes seulement : le solide est inscrit dans la goutte.
        for drop in &far {
            let ratio = volume(&skin(std::slice::from_ref(drop))) / 1e-6;
            assert!((0.15..0.7).contains(&ratio), "{} : {ratio}", drop.at);
        }
    }

    /// Un filet est un tube fermé, tourné vers l'extérieur, de son vrai volume.
    #[test]
    fn a_thread_is_a_closed_tube() {
        let points: Vec<ThreadPoint> = (0..50)
            .map(|i| ThreadPoint {
                at: Vec3::new(0.0, 1.0 - 0.01 * i as f32, 0.0),
                velocity: Vec3::NEG_Y,
                radius: 0.004,
                age: 0.0,
            })
            .collect();
        let real = std::f32::consts::PI * 0.004 * 0.004 * 0.49;
        let ratio = volume(&tubes(&[points], true)) / real;
        assert!((0.9..1.05).contains(&ratio), "{ratio}");
    }
}
