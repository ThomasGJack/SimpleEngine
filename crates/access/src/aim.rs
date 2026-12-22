//! Aide à la visée : la visée ralentit sur une cible et s'en rapproche.
//!
//! Le jeu n'a rien à prévoir : il marque ses cibles avec `AimTarget`, lit la visée dans ses
//! actions comme d'habitude, et le moteur corrige le mouvement avant de le lui donner. L'aide
//! reste du côté du joueur : le serveur décide toujours si le tir touche.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{AimTarget, Camera3d, PlayerView, Transform3d};
use se_physics::Physics3d;

/// Au-delà, une cible n'est plus aidée (m).
const RANGE: f32 = 80.0;
/// Écart entre la visée et le bord de la cible au-delà duquel rien n'est aidé (degrés).
const CONE: f32 = 12.0;
/// Vitesse de rapprochement à pleine aide (degrés par seconde).
const PULL: f32 = 90.0;
/// Ralentissement sur la cible à pleine aide (part de la vitesse enlevée).
const FRICTION: f32 = 0.65;
/// À partir de cette force, la visée va vers la cible même sans toucher à la visée.
const ALONE: f32 = 0.75;

/// Correction de visée pour une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AimHelp {
    /// Cible aidée.
    pub target: Entity,
    /// Part de la vitesse de visée gardée (1 = pas de ralentissement).
    pub speed: f32,
    /// Écart de la visée à la cible (degrés, droite et haut positifs).
    pub offset: [f32; 2],
    /// Rayon apparent de la cible (degrés).
    pub radius: f32,
}

impl AimHelp {
    /// Mouvement de visée corrigé (degrés, droite et haut positifs) pour `dt` secondes.
    #[must_use]
    pub fn apply(&self, motion: [f32; 2], strength: f32, dt: f32) -> [f32; 2] {
        let moving = motion.iter().any(|m| m.abs() > 1e-4);
        let mut out = motion.map(|m| m * self.speed);
        if !moving && strength < ALONE {
            return out;
        }
        let distance = self.offset[0].hypot(self.offset[1]);
        if distance < 1e-4 {
            return out;
        }
        // Plus vite près de la cible, et jamais au-delà de son centre.
        let near = 1.0 - ((distance - self.radius).max(0.0) / CONE).min(1.0);
        let step = (PULL * strength * near * dt.max(0.0)).min(distance);
        for (o, offset) in out.iter_mut().zip(self.offset) {
            *o += offset / distance * step;
        }
        out
    }
}

/// Aide pour le joueur `player` (à partir de 1) : la cible visible la plus proche de sa visée.
/// `None` : aucune cible, ou pas de caméra 3D.
#[must_use]
pub fn aim_help(world: &World, player: u8, strength: f32) -> Option<AimHelp> {
    if strength <= 0.0 {
        return None;
    }
    let (camera, eye) = camera_of(world, player)?;
    let (from, forward) = (eye.translation, eye.forward());
    let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(forward);
    let mut best: Option<(f32, AimHelp)> = None;
    for e in world.iter_entities() {
        let (Some(target), Some(at)) = (e.get::<AimTarget>(), e.get::<Transform3d>()) else {
            continue;
        };
        if !target.enabled || e.id() == camera {
            continue;
        }
        let to = at.translation + Vec3::from(target.offset) - from;
        let distance = to.length();
        let ahead = to.dot(forward);
        if distance < 0.05 || distance > RANGE || ahead <= 0.0 {
            continue;
        }
        // Lacet et tangage à ajouter pour viser le centre.
        let yaw = to.dot(right).atan2(ahead).to_degrees();
        let pitch = to.dot(up).atan2(ahead.hypot(to.dot(right))).to_degrees();
        let radius = (target.radius.max(0.0) / distance).atan().to_degrees();
        let gap = (yaw.hypot(pitch) - radius).max(0.0);
        if gap > CONE || best.as_ref().is_some_and(|(g, _)| *g <= gap) {
            continue;
        }
        if hidden(world, from, to, target.radius, e.id()) {
            continue;
        }
        let help = AimHelp {
            target: e.id(),
            speed: if gap <= 0.0 {
                1.0 - FRICTION * strength
            } else {
                1.0
            },
            offset: [yaw, pitch],
            radius,
        };
        best = Some((gap, help));
    }
    best.map(|(_, help)| help)
}

/// Caméra 3D du joueur : la sienne en écran partagé, sinon la seule de la scène.
fn camera_of(world: &World, player: u8) -> Option<(Entity, Transform3d)> {
    let mut fallback = None;
    for e in world.iter_entities() {
        let (true, Some(at)) = (e.contains::<Camera3d>(), e.get::<Transform3d>()) else {
            continue;
        };
        match e.get::<PlayerView>() {
            Some(view) if view.player == player => return Some((e.id(), *at)),
            Some(_) => {}
            None if player == 1 => {
                fallback.get_or_insert((e.id(), *at));
            }
            None => {}
        }
    }
    fallback
}

/// Un décor fixe cache la cible : l'aide ne doit rien révéler.
fn hidden(world: &World, from: Vec3, to: Vec3, radius: f32, target: Entity) -> bool {
    use se_physics::rapier3d::prelude as rp;
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return false;
    };
    let length = to.length();
    let direction = to / length;
    let ray = rp::Ray::new(
        rp::Vector::new(from.x, from.y, from.z),
        rp::Vector::new(direction.x, direction.y, direction.z),
    );
    let filter = rp::QueryFilter::only_fixed().exclude_sensors();
    physics
        .rapier()
        .cast_ray(&ray, (length - radius).max(0.0), true, filter)
        .is_some_and(|(handle, _)| physics.entity_of_collider(handle) != Some(target))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(target: Vec3) -> (World, Entity) {
        let mut world = World::new();
        world.spawn((Camera3d::default(), Transform3d::default()));
        let id = world
            .spawn((
                AimTarget::default(),
                Transform3d {
                    translation: target,
                    ..Transform3d::default()
                },
            ))
            .id();
        (world, id)
    }

    #[test]
    fn the_nearest_target_ahead_helps() {
        // La caméra regarde vers -Z ; la cible est un peu à droite et au-dessus.
        let (mut world, id) = scene(Vec3::new(1.0, 0.5, -10.0));
        let help = aim_help(&world, 1, 0.5).unwrap();
        assert_eq!(help.target, id);
        assert!(help.offset[0] > 5.0 && help.offset[1] > 2.0, "{help:?}");
        assert!(aim_help(&world, 1, 0.0).is_none());
        assert!(
            aim_help(&world, 2, 0.5).is_none(),
            "pas de caméra du joueur 2"
        );
        // Derrière, trop loin ou trop de côté : rien.
        for far in [
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, -200.0),
            Vec3::new(10.0, 0.0, -10.0),
        ] {
            world.get_mut::<Transform3d>(id).unwrap().translation = far;
            assert!(aim_help(&world, 1, 1.0).is_none(), "{far}");
        }
    }

    #[test]
    fn full_help_aims_alone_and_stops_on_the_target() {
        let (world, _) = scene(Vec3::new(1.0, 0.5, -10.0));
        let mut help = aim_help(&world, 1, 1.0).unwrap();
        for _ in 0..120 {
            let [x, y] = help.apply([0.0; 2], 1.0, 1.0 / 60.0);
            help.offset = [help.offset[0] - x, help.offset[1] - y];
        }
        assert!(help.offset[0].hypot(help.offset[1]) < 0.01, "{help:?}");
        // Une aide légère ne bouge jamais la visée d'elle-même.
        let help = aim_help(&world, 1, 0.4).unwrap();
        assert_eq!(help.apply([0.0; 2], 0.4, 0.1), [0.0; 2]);
        // Sur la cible, la visée ralentit.
        let (world, _) = scene(Vec3::new(0.0, 0.0, -5.0));
        let help = aim_help(&world, 1, 0.5).unwrap();
        assert!(help.speed < 0.7);
        assert!(help.apply([10.0, 0.0], 0.5, 0.0)[0] < 7.0);
    }
}
