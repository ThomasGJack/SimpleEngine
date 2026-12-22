//! Un objet découpé en cellules égales.

use std::collections::HashMap;

use bevy_ecs::entity::Entity;
use glam::{DVec3, Quat, Vec3};
use se_ecs::Transform3d;
use se_physics::{Collider3d, ColliderShape3d, Polyhedron};

/// Plus petite cellule (m) : en dessous, le calcul coûte sans rien montrer de plus.
const FINEST: f64 = 0.01;
/// Nombre de cellules visé, et maximum pour un grand objet.
const CELLS: usize = 64;
const MOST_CELLS: usize = 512;
/// Un grand objet garde des cellules d'au plus cette taille tant qu'il en reste.
const COARSE: f64 = 0.25;

/// Boîte posée dans le monde. Une sphère ou une capsule devient la boîte de même volume, avec
/// sa vraie surface.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    /// Entité.
    pub entity: Entity,
    /// Centre (monde).
    pub center: Vec3,
    /// Le même, exact : loin du centre du monde, `center` est arrondi à 8 mm, plus que l'écart
    /// entre deux objets qui se touchent (phase 113).
    pub place: DVec3,
    /// Orientation.
    pub rotation: Quat,
    /// Demi-tailles (m).
    pub half: Vec3,
    /// Vraie surface divisée par celle de la boîte.
    pub area_ratio: f64,
}

impl Block {
    /// Demi-hauteur, une fois l'objet tourné (m).
    #[must_use]
    pub fn half_height(&self) -> f32 {
        (0..3)
            .map(|i| (self.rotation * (Vec3::AXES[i] * self.half[i])).y.abs())
            .sum()
    }

    /// Boîte d'un objet ; sans collision, un cube de la taille de son échelle.
    #[must_use]
    pub fn new(entity: Entity, t: &Transform3d, collider: Option<&Collider3d>) -> Self {
        let body = collider.and_then(|c| match c.shape {
            ColliderShape3d::Convex { .. }
            | ColliderShape3d::Mesh { .. }
            | ColliderShape3d::Compound { .. } => c.shape.polyhedron(t.scale),
            _ => None,
        });
        Self::with_body(entity, t, collider, body.as_ref())
    }

    /// Comme [`Self::new`], avec le solide déjà calculé des formes à facettes.
    fn with_body(
        entity: Entity,
        t: &Transform3d,
        collider: Option<&Collider3d>,
        body: Option<&Polyhedron>,
    ) -> Self {
        let scale = t.scale.abs();
        let (half, area_ratio) = match collider.map(|c| &c.shape) {
            Some(ColliderShape3d::Box { half_extents }) => (*half_extents * scale, 1.0),
            Some(ColliderShape3d::Sphere { radius }) => {
                let r = radius * scale.max_element();
                // Cube de même volume : arête (4π/3)^(1/3) r.
                (Vec3::splat(r * 0.805_996), 0.805_996)
            }
            Some(ColliderShape3d::Capsule {
                half_height,
                radius,
            }) => {
                let r = radius * scale.x.max(scale.z);
                let side = r * 0.886_227;
                let height = half_height * scale.y + r * 2.0 / 3.0;
                let real = std::f32::consts::TAU * r * (2.0 * half_height * scale.y + 2.0 * r);
                let flat = 8.0 * side * side + 16.0 * side * height;
                (Vec3::new(side, height, side), f64::from(real / flat))
            }
            Some(ColliderShape3d::Cylinder {
                half_height,
                radius,
            }) => {
                let r = radius * scale.x.max(scale.z);
                let side = r * 0.886_227;
                let height = half_height * scale.y;
                let real = std::f32::consts::TAU * r * (2.0 * height + r);
                let flat = 8.0 * side * side + 16.0 * side * height;
                (Vec3::new(side, height, side), f64::from(real / flat))
            }
            Some(shape) => {
                let (low, high) = bounds(shape, scale);
                same_volume((high - low) / 2.0, body)
            }
            None => (scale / 2.0, 1.0),
        };
        let turn = t.quat();
        let offset = collider.map_or(Vec3::ZERO, |c| c.offset * t.scale)
            + body.map_or(Vec3::ZERO, |b| b.center);
        let place = t.position() + (turn * offset).as_dvec3();
        Self {
            entity,
            center: place.as_vec3(),
            place,
            rotation: turn,
            half: half.max(Vec3::splat(1e-4)),
            area_ratio,
        }
    }

    /// Même boîte, mesurée depuis le point `origin` du monde : près de lui, `center` est fin.
    #[must_use]
    pub fn seen_from(&self, origin: DVec3) -> Self {
        let place = self.place - origin;
        Self {
            center: place.as_vec3(),
            place,
            ..*self
        }
    }

    /// Point du monde dans le repère de l'objet (m).
    #[must_use]
    pub fn local(&self, point: Vec3) -> Vec3 {
        self.rotation.inverse() * (point - self.center)
    }

    /// Point de `other`, donné depuis son centre (axes du monde), dans le repère de cet objet (m).
    #[must_use]
    pub fn local_of(&self, other: &Self, from_center: Vec3) -> Vec3 {
        let between = (other.place - self.place).as_vec3();
        self.rotation.inverse() * (between + from_center)
    }

    /// Point de l'objet (m) dans le monde.
    #[must_use]
    pub fn world(&self, local: Vec3) -> Vec3 {
        self.center + self.rotation * local
    }

    /// Rayon de la sphère qui l'entoure.
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.half.length()
    }
}

/// Face d'une cellule à l'air libre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Side {
    /// Cellule.
    pub cell: usize,
    /// Axe (0 : X, 1 : Y, 2 : Z).
    pub axis: usize,
    /// Côté positif de l'axe.
    pub positive: bool,
}

/// Découpage régulier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// Cellules sur chaque axe.
    pub cells: [usize; 3],
    /// Taille d'une cellule (m).
    pub step: [f64; 3],
}

/// Boîte aux proportions de `half` et au volume du solide ; ses creux deviennent de la surface.
fn same_volume(half: Vec3, body: Option<&Polyhedron>) -> (Vec3, f64) {
    let Some(body) = body else {
        return (half, 1.0);
    };
    let half = half.max(Vec3::splat(1e-4));
    let half = half * (body.volume / (8.0 * half.element_product())).cbrt();
    let real: f32 = body
        .faces
        .iter()
        .map(|[a, b, c]| (*b - *a).cross(*c - *a).length() / 2.0)
        .sum();
    let flat = 8.0 * (half.x * half.y + half.y * half.z + half.z * half.x);
    (half, f64::from(real / flat).max(0.1))
}

/// Coins opposés d'une forme à l'échelle `scale`, dans le repère de l'objet.
fn bounds(shape: &ColliderShape3d, scale: Vec3) -> (Vec3, Vec3) {
    let around = |points: &mut dyn Iterator<Item = Vec3>| {
        points.fold((Vec3::MAX, Vec3::MIN), |(low, high), p| {
            (low.min(p), high.max(p))
        })
    };
    let half = match shape {
        ColliderShape3d::Box { half_extents } => *half_extents,
        ColliderShape3d::Sphere { radius } => Vec3::splat(*radius),
        ColliderShape3d::Capsule {
            half_height,
            radius,
        } => Vec3::new(*radius, half_height + radius, *radius),
        ColliderShape3d::Cylinder {
            half_height,
            radius,
        } => Vec3::new(*radius, *half_height, *radius),
        ColliderShape3d::Convex { points }
        | ColliderShape3d::Mesh {
            vertices: points, ..
        } => return around(&mut points.iter().map(|p| *p * scale)),
        ColliderShape3d::Compound { parts } => {
            return around(&mut parts.iter().flat_map(|part| {
                let turn = Transform3d {
                    rotation: part.rotation,
                    ..Transform3d::default()
                }
                .quat();
                let (low, high) = bounds(&part.shape, Vec3::ONE);
                (0..8).map(move |i| {
                    let pick = |axis: usize| if i >> axis & 1 == 0 { low } else { high }[axis];
                    (part.offset + turn * Vec3::new(pick(0), pick(1), pick(2))) * scale
                })
            }));
        }
    };
    (-half * scale, half * scale)
}

/// Dernière forme connue de chaque objet, avec son solide à facettes : une enveloppe convexe
/// est trop chère à refaire à chaque pas. Un objet qui se brise perd son `Collider3d` ; ses
/// débris continuent de chauffer et de brûler à sa place.
#[derive(Debug, Default)]
pub(crate) struct Shapes(HashMap<Entity, (Collider3d, Vec3, Option<Polyhedron>)>);

impl Shapes {
    /// [`Block::new`], sans refaire un solide inchangé.
    pub(crate) fn block(
        &mut self,
        entity: Entity,
        t: &Transform3d,
        collider: Option<&Collider3d>,
    ) -> Block {
        if let Some(c) = collider
            && !self
                .0
                .get(&entity)
                .is_some_and(|(known, scale, _)| known == c && *scale == t.scale)
        {
            let facets = matches!(
                c.shape,
                ColliderShape3d::Convex { .. }
                    | ColliderShape3d::Mesh { .. }
                    | ColliderShape3d::Compound { .. }
            );
            let body = facets.then(|| c.shape.polyhedron(t.scale)).flatten();
            self.0.insert(entity, (c.clone(), t.scale, body));
        }
        let known = self.0.get(&entity);
        let collider = collider.or(known.map(|k| &k.0));
        Block::with_body(entity, t, collider, known.and_then(|k| k.2.as_ref()))
    }

    /// Oublie les objets disparus.
    pub(crate) fn retain(&mut self, alive: impl Fn(Entity) -> bool) {
        self.0.retain(|e, _| alive(*e));
    }
}

/// Axe local le plus long d'un objet, sans calculer son volume.
#[must_use]
pub fn long_axis(t: &Transform3d, collider: Option<&Collider3d>) -> usize {
    match collider.map(|c| &c.shape) {
        Some(
            shape @ (ColliderShape3d::Convex { .. }
            | ColliderShape3d::Mesh { .. }
            | ColliderShape3d::Compound { .. }),
        ) => {
            let (low, high) = bounds(shape, t.scale.abs());
            longest((high - low).to_array().map(f64::from))
        }
        _ => {
            let block = Block::with_body(Entity::PLACEHOLDER, t, collider, None);
            longest(block.half.to_array().map(f64::from))
        }
    }
}

impl Grid {
    /// Découpe une boîte de demi-tailles `half` : cellules les plus fines possible, sans que
    /// la chaleur (`diffusivity`, m²/s) puisse en sauter une pendant un pas `dt`.
    #[must_use]
    pub fn new(half: Vec3, diffusivity: f64, dt: f64) -> Self {
        let size = half.to_array().map(|h| 2.0 * f64::from(h));
        let least = FINEST.max(1.1 * (6.0 * diffusivity * dt).sqrt());
        let count = |step: f64| size.map(|s| ((s / step) as usize).max(1));
        let total = |step: f64| count(step).iter().product::<usize>();
        let mut step = least;
        while total(step) > CELLS && (step < COARSE || total(step) > MOST_CELLS) {
            step *= 1.05;
        }
        let cells = count(step);
        Self {
            cells,
            step: [0, 1, 2].map(|i| size[i] / cells[i] as f64),
        }
    }

    /// Nombre de cellules.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cells.iter().product()
    }

    /// Jamais vide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        false
    }

    /// Volume d'une cellule (m³).
    #[must_use]
    pub fn volume(&self) -> f64 {
        self.step.iter().product()
    }

    /// Surface (m²) d'une face perpendiculaire à `axis`.
    #[must_use]
    pub fn area(&self, axis: usize) -> f64 {
        self.volume() / self.step[axis]
    }

    /// Écart entre deux cellules voisines sur `axis`.
    #[must_use]
    pub fn stride(&self, axis: usize) -> usize {
        self.cells[..axis].iter().product()
    }

    /// Place d'une cellule sur chaque axe.
    #[must_use]
    pub fn place(&self, cell: usize) -> [usize; 3] {
        let [x, y, _] = self.cells;
        [cell % x, cell / x % y, cell / (x * y)]
    }

    /// Centre d'une cellule dans le repère de l'objet.
    #[must_use]
    pub fn center(&self, cell: usize) -> Vec3 {
        let p = self.place(cell);
        let at =
            |i: usize| ((p[i] as f64 + 0.5 - self.cells[i] as f64 / 2.0) * self.step[i]) as f32;
        Vec3::new(at(0), at(1), at(2))
    }

    /// Centre d'une face dans le repère de l'objet.
    #[must_use]
    pub fn side_center(&self, side: Side) -> Vec3 {
        self.center(side.cell) + side.normal() * (self.step[side.axis] / 2.0) as f32
    }

    /// Cellule qui contient un point de l'objet, bords compris à `margin` près.
    #[must_use]
    pub fn cell_at(&self, local: Vec3, margin: f32) -> Option<usize> {
        let mut place = [0; 3];
        for (i, slot) in place.iter_mut().enumerate() {
            let size = (self.step[i] * self.cells[i] as f64) as f32;
            if local[i].abs() > size / 2.0 + margin {
                return None;
            }
            let at = (f64::from(local[i] + size / 2.0) / self.step[i]).max(0.0) as usize;
            *slot = at.min(self.cells[i] - 1);
        }
        Some(place[0] + self.cells[0] * (place[1] + self.cells[1] * place[2]))
    }

    /// Faces à l'air libre, toujours dans le même ordre.
    pub fn sides(&self) -> impl Iterator<Item = Side> + '_ {
        (0..3).flat_map(move |axis| {
            [false, true].into_iter().flat_map(move |positive| {
                (0..self.len())
                    .filter(move |cell| {
                        let at = self.place(*cell)[axis];
                        at == if positive { self.cells[axis] - 1 } else { 0 }
                    })
                    .map(move |cell| Side {
                        cell,
                        axis,
                        positive,
                    })
            })
        })
    }

    /// Axe le plus long.
    #[must_use]
    pub fn long_axis(&self) -> usize {
        longest([0, 1, 2].map(|i| self.step[i] * self.cells[i] as f64))
    }
}

/// Plus grande des trois tailles ; à égalité, la première.
fn longest(size: [f64; 3]) -> usize {
    (0..3).fold(0, |best, i| {
        if size[i] > size[best] * 1.0001 {
            i
        } else {
            best
        }
    })
}

impl Side {
    /// Normale vers l'extérieur, dans le repère de l'objet.
    #[must_use]
    pub fn normal(&self) -> Vec3 {
        let mut n = Vec3::ZERO;
        n[self.axis] = if self.positive { 1.0 } else { -1.0 };
        n
    }
}
