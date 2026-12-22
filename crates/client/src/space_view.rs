//! L'espace à l'image (phase 170) : les astres à l'horizon, le ciel qui noircit en montant.
//!
//! Un astre est bien plus loin que ce que voit la caméra. Il est dessiné plus près et plus petit
//! dans la même proportion : exactement la même image, sans plan lointain à des millions de
//! mètres.

use bevy_ecs::world::World;
use glam::{DMat4, DVec3, Vec3};
use se_space::view::{Horizon, horizons};

use se_render::PlanetBelow;

use crate::view3d::OverlayModel;

/// Distance (m) du plan lointain de la caméra dans l'espace.
pub const FAR: f32 = 20_000.0;
/// Sous cette altitude (m), l'astre d'attache est la scène elle-même.
const FROM: f64 = 5_000.0;

/// Ce qui change à l'image vue de `eye`.
pub struct SpaceView {
    /// Globes à dessiner.
    pub globes: Vec<OverlayModel>,
    /// Astre le plus présent, dessiné avec le ciel.
    pub below: Option<PlanetBelow>,
    /// Part de l'air laissée sous soi, 0 à 1.
    pub vacuum: f32,
    /// La caméra voit plus loin que d'habitude.
    pub far: bool,
    bodies: Vec<Horizon>,
    eye: DVec3,
}

impl SpaceView {
    /// Un astre cache-t-il le soleil, qui se trouve vers `sun` ?
    #[must_use]
    pub fn eclipsed(&self, sun: Vec3) -> bool {
        let sun = sun.as_dvec3();
        self.bodies.iter().any(|b| {
            let to = b.center - self.eye;
            let along = to.dot(sun);
            along > 0.0 && to.length_squared() - along * along < b.radius * b.radius
        })
    }
}

/// Astres vus de `eye`, un point du monde ; `None` si la scène n'a pas d'astres.
pub fn look(world: &mut World, eye: DVec3, alpha: f32) -> Option<SpaceView> {
    let tick = world
        .get_resource::<se_core::Tick>()
        .map_or(0.0, |t| t.0 as f64);
    // Client en réseau : l'heure affichée ; sinon entre les deux derniers ticks.
    let tick = match world.get_resource::<ShownTick>() {
        Some(shown) => shown.0,
        None => tick + f64::from(alpha) - 1.0,
    };
    let bodies = horizons(world, tick);
    if bodies.is_empty() {
        return None;
    }
    let mut out = SpaceView {
        globes: Vec::new(),
        below: None,
        vacuum: 0.0,
        far: false,
        bodies,
        eye,
    };
    // L'astre qui paraît le plus grand est calculé au pixel, avec son air.
    let size = |b: &Horizon| b.radius / b.center.distance(eye).max(1.0);
    let main = (out.bodies.iter())
        .max_by(|a, b| size(a).total_cmp(&size(b)))
        .filter(|b| b.model.starts_with("@planete"))
        .map(|b| b.name.clone());
    for body in &out.bodies {
        let to = body.center - eye;
        let distance = to.length();
        let altitude = distance - body.radius;
        if body.home {
            out.vacuum = if body.air > 0.0 {
                (1.0 - (-altitude.max(0.0) / (body.air * 1.4)).exp()) as f32
            } else {
                1.0
            };
            // Au sol, la transition commence plus haut que les tours et les collines.
            if altitude < 500.0 && body.air > 0.0 {
                out.vacuum = 0.0;
            }
        }
        if main.as_ref() == Some(&body.name) {
            out.below = Some(PlanetBelow {
                center: (to / 1_000.0).as_vec3(),
                radius: (body.radius / 1_000.0) as f32,
                turn: body.turn.as_quat(),
                altitude: (altitude / 1_000.0) as f32,
                air: (body.air / 1_000.0) as f32,
                alive: body.model == "@planete_bleue",
            });
            continue;
        }
        if body.home && altitude < FROM {
            continue;
        }
        let edge = (distance * distance - body.radius * body.radius)
            .max(1.0)
            .sqrt();
        let shrink = f64::from(FAR) * 0.9 / edge.max(f64::from(FAR));
        let place = DMat4::from_scale_rotation_translation(
            DVec3::splat(2.0 * body.radius * shrink),
            body.turn,
            eye + to * shrink,
        );
        out.globes.push(OverlayModel {
            model: body.model.clone(),
            transform: place.as_mat4(),
            tint: [1.0; 4],
        });
    }
    out.far = !out.globes.is_empty();
    Some(out)
}

/// Tick affiché par un client en réseau.
#[derive(bevy_ecs::resource::Resource, Debug, Clone, Copy)]
pub struct ShownTick(pub f64);
