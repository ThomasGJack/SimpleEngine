//! Formes de collision dessinées par-dessus les modèles (touche F9, menu Affichage de l'éditeur,
//! outil MCP `physics_show`) : on voit où un choc a vraiment lieu.
//!
//! Bleu : décor. Orange : véhicules. Vert : ce qui bouge. Violet : zones traversables. Rouge :
//! glissières et obstacles d'une course.
//!
//! Dessine aussi les zones de la simulation à détail variable ([`DetailView`]), sur demande.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use anyhow::Result;
use glam::{Mat4, Vec3};
use se_core::PreviousTransform3d;
use se_detail::{Detail, DetailView};
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::prelude::With;
use se_ecs::world::World;
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer, CollisionView, RigidBody3d};
use se_race::ground::RaceGround;
use se_race::settings::RaceGame;
use se_race::solid::BAND;
use se_race::systems::RaceWorld;
use se_render::{
    GpuContext, MaterialData, MaterialOverride, MeshData, ModelData, ModelId, ModelInstance,
    Renderer3d, ShadingModel, Vertex3d,
};
use se_vehicle::{Ground, VehicleHull};

use crate::view3d::Scene3d;

/// Formes dessinées au plus, les plus proches d'abord.
const MAX_SHOWN: usize = 400;
/// Au-delà (m), rien n'est dessiné.
const REACH: f64 = 150.0;
/// Demi-épaisseur des arêtes (m).
const EDGE: f32 = 0.006;
/// Deux faces à moins de 8° l'une de l'autre n'ont pas d'arête entre elles.
const FLAT: f32 = 0.99;
/// Opacité des faces.
const FILL: f32 = 0.22;

const SCENERY: [f32; 3] = [0.05, 0.35, 1.0];
const VEHICLE: [f32; 3] = [1.0, 0.3, 0.02];
const MOVING: [f32; 3] = [0.05, 0.8, 0.15];
const ZONE: [f32; 3] = [0.6, 0.1, 0.9];
const RACE: [f32; 3] = [1.0, 0.03, 0.05];

/// Faces et arêtes d'une forme, chargées sur le GPU.
#[derive(Clone, Copy)]
struct Shown {
    faces: ModelId,
    edges: ModelId,
}

struct Known {
    collider: Collider3d,
    scale: Vec3,
    shown: Option<Shown>,
}

/// Formes déjà envoyées au GPU.
#[derive(Default)]
pub struct CollisionViews {
    known: HashMap<Entity, Known>,
    race: Option<(Arc<RaceGround>, Shown)>,
    /// Boîte d'un mètre, pour les zones de détail.
    zone: Option<Shown>,
    free: Vec<ModelId>,
}

impl CollisionViews {
    /// Ajoute à la scène les formes et les zones de détail dont l'affichage est demandé.
    ///
    /// # Errors
    /// Géométrie refusée par le GPU.
    pub(crate) fn extract(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        view: (Option<Vec3>, f32),
    ) -> Result<()> {
        self.zones(scene, world, (gpu, &mut *three))?;
        self.shapes(scene, world, (gpu, three), view)
    }

    /// Une boîte par zone, dans la couleur de son niveau.
    fn zones(
        &mut self,
        scene: &mut Scene3d,
        world: &World,
        gpu: (&GpuContext, &mut Renderer3d),
    ) -> Result<()> {
        let marks = match world.get_resource::<Detail>() {
            Some(detail) if DetailView::is_on(world) => detail.marks(),
            _ => {
                release(&mut self.free, self.zone.take());
                return Ok(());
            }
        };
        let shown = match self.zone {
            Some(shown) => shown,
            None => {
                let half_extents = Vec3::splat(0.5);
                let unit = ColliderShape3d::Box { half_extents }.triangles(Vec3::ONE);
                let Ok((points, faces)) = unit else {
                    return Ok(());
                };
                let shown = self.upload(gpu, &points, &faces)?;
                self.zone = Some(shown);
                shown
            }
        };
        let eye = scene
            .camera
            .map_or(scene.origin, |c| scene.origin + c.position.as_dvec3());
        let mut near: Vec<_> = marks
            .into_iter()
            .map(|m| (m.middle.distance(eye), m))
            .filter(|(far, _)| *far < REACH)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, mark) in near.into_iter().take(MAX_SHOWN) {
            // Un peu plus grande que l'objet : collée à lui, elle scintillerait.
            let size = mark.half * 2.0 * 1.02 + Vec3::splat(0.02);
            let at = (mark.middle - scene.origin).as_vec3();
            let place = Mat4::from_scale_rotation_translation(size, glam::Quat::IDENTITY, at);
            draw(scene, Entity::PLACEHOLDER, shown, place, mark.color());
        }
        Ok(())
    }

    fn shapes(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        (eye, alpha): (Option<Vec3>, f32),
    ) -> Result<()> {
        if !CollisionView::is_on(world) {
            for (_, old) in self.known.drain() {
                release(&mut self.free, old.shown);
            }
            release(&mut self.free, self.race.take().map(|r| r.1));
            return Ok(());
        }
        let eye = eye
            .or(scene.camera.map(|c| c.position))
            .map(|e| scene.origin + e.as_dvec3());
        let mut near: Vec<(f64, Entity)> = world
            .query::<(
                Entity,
                &Transform3d,
                Option<&Collider3d>,
                Option<&VehicleHull>,
            )>()
            .iter(world)
            .filter(|(.., collider, hull)| collider.is_some() || hull.is_some())
            .map(|(e, t, ..)| (eye.map_or(0.0, |eye| t.position().distance(eye)), e))
            .filter(|(far, _)| *far < REACH)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        near.truncate(MAX_SHOWN);
        let kept: std::collections::HashSet<Entity> = near.iter().map(|n| n.1).collect();
        let free = &mut self.free;
        self.known.retain(|entity, old| {
            let keep = kept.contains(entity);
            if !keep {
                release(free, old.shown);
            }
            keep
        });
        for (_, entity) in near {
            let Some(place) = world.get::<Transform3d>(entity).copied() else {
                continue;
            };
            let place = world
                .get::<PreviousTransform3d>(entity)
                .map_or(place, |p| p.0.lerp(&place, alpha));
            let hull = world.get::<VehicleHull>(entity);
            // En ligne, un véhicule n'arrive qu'avec sa forme.
            let (collider, scale) = match (world.get::<Collider3d>(entity), hull) {
                (Some(own), _) => (own.clone(), place.scale),
                (None, Some(hull)) => (hull.collider((0.0, 0.0)), Vec3::ONE),
                (None, None) => continue,
            };
            let color = if collider.sensor {
                ZONE
            } else if collider.layer == CollisionLayer::Vehicle {
                VEHICLE
            } else if world.get::<RigidBody3d>(entity).is_some() {
                MOVING
            } else {
                SCENERY
            };
            let fresh = self
                .known
                .get(&entity)
                .is_some_and(|k| k.collider == collider && k.scale == scale);
            if !fresh {
                let old = self.known.remove(&entity).and_then(|k| k.shown);
                release(&mut self.free, old);
                // Une forme impossible est déjà signalée par la physique.
                let shown = match collider.shape.triangles(scale) {
                    Ok((mut points, faces)) => {
                        for p in &mut points {
                            *p += collider.offset * scale;
                        }
                        Some(self.upload((gpu, &mut *three), &points, &faces)?)
                    }
                    Err(_) => None,
                };
                self.known.insert(
                    entity,
                    Known {
                        collider,
                        scale,
                        shown,
                    },
                );
            }
            let Some(shown) = self.known.get(&entity).and_then(|k| k.shown) else {
                continue;
            };
            let place = place.seen_from(scene.origin);
            let turn = place.quat();
            let matrix = Mat4::from_rotation_translation(turn, place.translation);
            draw(scene, entity, shown, matrix, color);
        }
        self.race(scene, world, (gpu, three))
    }

    /// Glissières et obstacles d'un jeu de voiture.
    fn race(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        gpu: (&GpuContext, &mut Renderer3d),
    ) -> Result<()> {
        let ground = world.get_resource::<RaceWorld>().map(|w| w.ground.clone());
        let same = match (&self.race, &ground) {
            (Some((old, _)), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if !same {
            release(&mut self.free, self.race.take().map(|r| r.1));
            if let Some(ground) = ground {
                let (points, faces) = race_walls(&ground);
                let shown = self.upload(gpu, &points, &faces)?;
                self.race = Some((ground, shown));
            }
        }
        if let Some((ground, shown)) = &self.race {
            let shift = (ground.track.origin - scene.origin).as_vec3();
            let mut games = world.query_filtered::<Entity, With<RaceGame>>();
            if let Some(game) = games.iter(world).next() {
                draw(scene, game, *shown, Mat4::from_translation(shift), RACE);
            }
        }
        Ok(())
    }

    fn upload(
        &mut self,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        points: &[Vec3],
        faces: &[[u32; 3]],
    ) -> Result<Shown> {
        let mut load = |data: &ModelData| {
            let slot = self.free.pop();
            three.load_dynamic_model(gpu, data, slot)
        };
        Ok(Shown {
            faces: load(&faces_of(points, faces))?,
            edges: load(&edges_of(points, faces))?,
        })
    }
}

fn release(free: &mut Vec<ModelId>, shown: Option<Shown>) {
    free.extend(shown.into_iter().flat_map(|s| [s.faces, s.edges]));
}

fn draw(scene: &mut Scene3d, entity: Entity, shown: Shown, place: Mat4, [r, g, b]: [f32; 3]) {
    for (model, alpha) in [(shown.faces, FILL), (shown.edges, 1.0)] {
        scene.instances.push(ModelInstance {
            material: Some(MaterialOverride {
                shading: ShadingModel::Unlit,
                base_color: [r, g, b, alpha],
                ..MaterialOverride::default()
            }),
            ..ModelInstance::new(model, place)
        });
        scene.entities.push(entity);
    }
}

pub(crate) fn model(vertices: Vec<Vertex3d>) -> ModelData {
    ModelData {
        origin: "collisions".to_owned(),
        meshes: vec![MeshData {
            name: "collisions".to_owned(),
            indices: (0..vertices.len() as u32).collect(),
            vertices,
            material: 0,
            skin: Vec::new(),
            detail: Vec::new(),
            morph_targets: Vec::new(),
        }],
        materials: vec![MaterialData::default()],
        images: Vec::new(),
        notes: Vec::new(),
        lods: Vec::new(),
        skeleton: se_render::Skeleton::default(),
    }
}

fn normal([a, b, c]: [Vec3; 3]) -> Vec3 {
    (b - a).cross(c - a).normalize_or_zero()
}

pub(crate) fn push(out: &mut Vec<Vertex3d>, corners: [Vec3; 3]) {
    let normal = normal(corners).to_array();
    out.extend(corners.map(|p| Vertex3d {
        position: p.to_array(),
        normal,
        uv: [0.0; 2],
    }));
}

fn faces_of(points: &[Vec3], faces: &[[u32; 3]]) -> ModelData {
    let mut out = Vec::with_capacity(faces.len() * 3);
    for face in faces {
        let corners = face.map(|i| points[i as usize]);
        // Posée sur la tôle, la face ne scintille pas avec elle.
        let lift = normal(corners) * EDGE;
        push(&mut out, corners.map(|p| p + lift));
    }
    model(out)
}

/// Arêtes vives d'un maillage, en fines baguettes visibles à travers la tôle qu'elles longent.
fn edges_of(points: &[Vec3], faces: &[[u32; 3]]) -> ModelData {
    // Sommets confondus : même arête, au millimètre près.
    let key = |p: Vec3| (p * 1000.0).round().as_ivec3().to_array();
    let mut edges: BTreeMap<[[i32; 3]; 2], (Vec3, Vec3, Vec<Vec3>)> = BTreeMap::new();
    for face in faces {
        let t = face.map(|i| points[i as usize]);
        let n = normal(t);
        for (a, b) in [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
            let mut ends = [key(a), key(b)];
            ends.sort_unstable();
            edges.entry(ends).or_insert((a, b, Vec::new())).2.push(n);
        }
    }
    let mut out = Vec::new();
    for (a, b, sides) in edges.into_values() {
        if let [m, n] = sides[..]
            && m.dot(n) > FLAT
        {
            continue;
        }
        let along = (b - a).normalize_or_zero();
        if along == Vec3::ZERO {
            continue;
        }
        let (u, v) = along.any_orthonormal_pair();
        let corner = |k: usize| {
            let (sin, cos) = (k as f32 * std::f32::consts::TAU / 3.0).sin_cos();
            (u * cos + v * sin) * EDGE * 1.4
        };
        for k in 0..3 {
            let (p, q) = (corner(k), corner(k + 1));
            push(&mut out, [a + p, a + q, b + q]);
            push(&mut out, [a + p, b + q, b + p]);
        }
    }
    if out.is_empty() {
        // Le GPU refuse un maillage vide.
        push(&mut out, [Vec3::ZERO; 3]);
    }
    model(out)
}

/// Obstacles et glissières de `ground`, dans le repère de la route.
fn race_walls(ground: &RaceGround) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let mut points = Vec::new();
    let mut faces = Vec::new();
    let mut wall = |a: Vec3, b: Vec3| {
        let first = points.len() as u32;
        let up = |p: Vec3, h: f32| p + Vec3::Y * h;
        points.extend([up(a, BAND.0), up(b, BAND.0), up(b, BAND.1), up(a, BAND.1)]);
        faces.push([first, first + 1, first + 2]);
        faces.push([first, first + 2, first + 3]);
    };
    for obstacle in ground.obstacles() {
        let outline = obstacle.outline();
        let level = ground.height(obstacle.center.x, obstacle.center.y);
        for (k, a) in outline.iter().enumerate() {
            let b = outline[(k + 1) % outline.len()];
            wall(Vec3::new(b.x, level, b.y), Vec3::new(a.x, level, a.y));
        }
    }
    if ground.barriers {
        let track = &ground.track;
        for pair in track.samples.windows(2) {
            for side in [-1.0, 1.0] {
                let [a, b] = [&pair[0], &pair[1]].map(|s| {
                    let p = s.at(side * RaceGround::barrier_line(s.half));
                    Vec3::new(p.x, ground.height(p.x, p.z), p.z)
                });
                wall(a, b);
            }
        }
    }
    (points, faces)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_shows_twelve_edges_and_no_diagonal() {
        let half_extents = Vec3::new(1.0, 0.5, 2.0);
        let (points, faces) = ColliderShape3d::Box { half_extents }
            .triangles(Vec3::ONE)
            .unwrap();
        assert_eq!(faces.len(), 12);
        let edges = edges_of(&points, &faces);
        assert_eq!(edges.meshes[0].indices.len(), 12 * 6 * 3);
        let far = points.iter().fold(Vec3::ZERO, |m, p| m.max(p.abs()));
        assert!((far - half_extents).length() < 1e-5);
    }
}
