//! Ce que porte chaque roue, dessiné sous la voiture (touche F4, outil MCP `vehicle_show`) :
//! une flèche d'autant plus haute que la roue porte, et les axes des roues braquées jusqu'au
//! centre du virage.
//!
//! Couleurs de la vidéo de référence : gris au repos, rouge surchargée, bleu allégée.

use anyhow::Result;
use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::With;
use bevy_ecs::world::World;
use glam::{EulerRot, Mat4, Quat, Vec3};
use se_core::PreviousTransform3d;
use se_ecs::Transform3d;
use se_render::{
    GpuContext, MaterialOverride, ModelId, ModelInstance, Renderer3d, ShadingModel, Vertex3d,
};
use se_vehicle::{Vehicle, WheelView, Wheels};

use crate::collision_view::{model, push};
use crate::view3d::Scene3d;

/// Au-delà (m), rien n'est dessiné.
const REACH: f64 = 60.0;
/// Hauteur d'une flèche (m) pour la charge d'une roue au repos.
const TALL: f32 = 0.55;
/// Écart de la flèche au flanc de la roue (m), pour qu'on la voie de côté.
const BESIDE: f32 = 0.28;
/// Hauteur des axes au-dessus du sol (m).
const LIFT: f32 = 0.03;
/// Rayon le plus grand montré (m) : au-delà, la voiture va presque droit.
const WIDEST: f32 = 40.0;
/// Une roue qui porte tant de fois sa charge de repos est surchargée, ou allégée.
const HEAVY: f32 = 1.25;
const LIGHT: f32 = 0.75;

const REST: [f32; 3] = [0.05, 0.06, 0.07];
const LOADED: [f32; 3] = [0.9, 0.09, 0.01];
const EASED: [f32; 3] = [0.03, 0.17, 0.75];

/// Flèche et trait d'un mètre, chargés une fois.
#[derive(Default)]
pub(crate) struct WheelViews {
    shapes: Option<Shapes>,
}

#[derive(Clone, Copy)]
struct Shapes {
    /// Fût de la flèche, à étirer en hauteur, puis sa pointe.
    shaft: ModelId,
    head: ModelId,
}

/// Tronc de cône de hauteur 1 autour de l'axe Y.
fn cone(low: f32, high: f32) -> Vec<Vertex3d> {
    const SIDES: usize = 16;
    let mut out = Vec::new();
    let ring = |k: usize, r: f32, y: f32| {
        let (sin, cos) = (k as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
        Vec3::new(r * cos, y, r * sin)
    };
    for k in 0..SIDES {
        let [a, b] = [ring(k, low, 0.0), ring(k + 1, low, 0.0)];
        let [c, d] = [ring(k, high, 1.0), ring(k + 1, high, 1.0)];
        push(&mut out, [a, d, b]);
        push(&mut out, [a, c, d]);
        push(&mut out, [a, b, Vec3::ZERO]);
        push(&mut out, [c, Vec3::Y, d]);
    }
    out
}

/// Couleur d'une roue qui porte `share` fois sa charge de repos.
fn color(share: f32) -> [f32; 3] {
    if share > HEAVY {
        LOADED
    } else if share < LIGHT {
        EASED
    } else {
        REST
    }
}

impl WheelViews {
    /// Ajoute charges et axes à la scène, si l'affichage est demandé.
    ///
    /// # Errors
    /// Géométrie refusée par le GPU.
    pub(crate) fn extract(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        alpha: f32,
    ) -> Result<()> {
        if !WheelView::is_on(world) {
            return Ok(());
        }
        let shapes = match self.shapes {
            Some(s) => s,
            None => *self.shapes.insert(Shapes {
                shaft: three.load_dynamic_model(gpu, &model(cone(0.035, 0.035)), None)?,
                head: three.load_dynamic_model(gpu, &model(cone(0.09, 0.0)), None)?,
            }),
        };
        let eye = scene.camera.map(|c| scene.origin + c.position.as_dvec3());
        let mut cars: Vec<(Entity, Transform3d)> = world
            .query_filtered::<(Entity, &Transform3d), With<Vehicle>>()
            .iter(world)
            .filter(|(_, t)| eye.is_none_or(|e| t.position().distance(e) < REACH))
            .map(|(e, t)| (e, *t))
            .collect();
        cars.sort_unstable_by_key(|(e, _)| *e);
        for (entity, now) in cars {
            let Some(read) = Wheels::read(world, entity) else {
                continue;
            };
            // La voiture affichée est entre deux ticks : les mesures la suivent.
            let shown = world
                .get::<PreviousTransform3d>(entity)
                .map_or(now, |p| p.0.lerp(&now, alpha));
            let back = (shown.position() - now.position()).as_vec3();
            let shift = (read.origin - scene.origin).as_vec3() + back;
            let yaw = shown.quat().to_euler(EulerRot::YXZ).0;
            let right = Quat::from_rotation_y(yaw) * Vec3::X;
            for (i, wheel) in read.wheels.iter().enumerate() {
                let share = wheel.load / wheel.rest.max(1.0);
                let tall = TALL * share;
                if tall < 0.02 {
                    continue;
                }
                let side = if i % 2 == 0 { -BESIDE } else { BESIDE };
                let foot = read.contact(i) + shift + right * side;
                let tip = (0.4 * tall).min(0.18);
                let paint = color(share);
                let mut part = |model, at: Vec3, size: Vec3| {
                    let place = Mat4::from_translation(at) * Mat4::from_scale(size);
                    draw(scene, entity, model, place, paint);
                };
                part(shapes.shaft, foot, Vec3::new(1.0, tall - tip, 1.0));
                part(
                    shapes.head,
                    foot + Vec3::Y * (tall - tip),
                    Vec3::new(1.0, tip, 1.0),
                );
            }
            let Some(centers) = read.turn_centers() else {
                continue;
            };
            let contact = |i: usize| read.contact(i) + shift;
            let level = (0..4).map(|i| contact(i).y).sum::<f32>() / 4.0 + LIFT;
            let flat = |p: Vec3| Vec3::new(p.x, level, p.z);
            let place = |c: glam::Vec2| flat(Vec3::new(c.x, 0.0, c.y) + shift);
            let middle = place((centers[0] + centers[1]) * 0.5);
            let rear = flat((contact(2) + contact(3)) * 0.5);
            if middle.distance(rear) > WIDEST {
                continue;
            }
            let axes = [
                (flat(contact(0)), place(centers[0])),
                (flat(contact(1)), place(centers[1])),
                (rear, middle),
            ];
            for (from, to) in axes {
                let along = to - from;
                let long = along.length();
                if long < 0.1 {
                    continue;
                }
                let turn = Quat::from_rotation_arc(Vec3::Y, along / long);
                let size = Vec3::new(0.35, long, 0.35);
                let place = Mat4::from_scale_rotation_translation(size, turn, from);
                draw(scene, entity, shapes.shaft, place, LOADED);
            }
            let dot = Mat4::from_translation(middle) * Mat4::from_scale(Vec3::new(3.0, 0.02, 3.0));
            draw(scene, entity, shapes.shaft, dot, LOADED);
        }
        Ok(())
    }
}

fn draw(scene: &mut Scene3d, entity: Entity, model: ModelId, place: Mat4, [r, g, b]: [f32; 3]) {
    scene.instances.push(ModelInstance {
        material: Some(MaterialOverride {
            shading: ShadingModel::Unlit,
            base_color: [r, g, b, 1.0],
            ..MaterialOverride::default()
        }),
        ..ModelInstance::new(model, place)
    });
    scene.entities.push(entity);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_colour_says_who_carries_the_car() {
        // Virage de la vidéo : 4 600 N dehors, 2 000 N dedans, 3 300 N au repos.
        assert_eq!(color(4600.0 / 3300.0), LOADED);
        assert_eq!(color(2000.0 / 3300.0), EASED);
        assert_eq!(color(1.0), REST);
    }

    #[test]
    fn an_arrow_faces_outward() {
        for face in cone(0.035, 0.035).chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(face[k].position));
            let normal = (b - a).cross(c - a);
            let middle = (a + b + c) / 3.0 - Vec3::Y * 0.5;
            assert!(normal.dot(middle) > 0.0, "{a} {b} {c}");
        }
    }
}
