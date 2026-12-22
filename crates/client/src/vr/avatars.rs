//! Mains et casque des joueurs VR, dessinés par-dessus leur avatar : chez les autres
//! joueurs (PC ou VR) et, pour les mains, chez le joueur VR lui-même.

use std::collections::HashMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Mat4, Quat, Vec3};
use se_xr::{XrPose, XrRig};

use crate::view3d::OverlayModel;

/// Temps de rattrapage des poses reçues à 20 Hz (s) : le geste reste continu à l'écran.
const SMOOTHING: f32 = 0.06;
/// Écart au-delà duquel une pose est reprise d'un coup (téléportation, m).
const SNAP_DISTANCE: f32 = 1.5;

const VISOR: ([f32; 3], [f32; 4]) = ([0.2, 0.11, 0.1], [0.03, 0.03, 0.04, 1.0]);
const PALM: ([f32; 3], [f32; 4]) = ([0.075, 0.035, 0.1], [0.95, 0.42, 0.12, 1.0]);
const FINGERS: ([f32; 3], [f32; 4]) = ([0.07, 0.028, 0.08], [0.95, 0.55, 0.28, 1.0]);

/// Poses affichées des joueurs VR du monde.
#[derive(Default)]
pub struct XrAvatars {
    shown: HashMap<Entity, XrRig>,
}

fn boxed((size, tint): ([f32; 3], [f32; 4]), transform: Mat4) -> OverlayModel {
    OverlayModel {
        model: "@cube".into(),
        transform: transform * Mat4::from_scale(Vec3::from(size)),
        tint,
    }
}

/// Une main : la paume, et les doigts qui se replient quand la poignée est serrée.
fn hand(pose: &XrPose, closed: bool, out: &mut Vec<OverlayModel>) {
    let palm = pose.matrix();
    out.push(boxed(PALM, palm));
    let bend = if closed { -1.9 } else { -0.15 };
    let fingers = palm
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.05))
        * Mat4::from_quat(Quat::from_rotation_x(bend))
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.04));
    out.push(boxed(FINGERS, fingers));
}

fn follow(shown: &mut XrPose, target: &XrPose, t: f32) {
    if shown.position.distance(target.position) > SNAP_DISTANCE {
        *shown = *target;
        return;
    }
    shown.position = shown.position.lerp(target.position, t);
    shown.orientation = shown.orientation.slerp(target.orientation, t);
}

impl XrAvatars {
    /// Modèles à dessiner cette image. `own` : son propre avatar et ses poses du moment
    /// (sans retard, sans casque devant les yeux).
    pub fn models(
        &mut self,
        world: &mut World,
        own: Option<(Option<Entity>, &XrRig)>,
        dt: f32,
    ) -> Vec<OverlayModel> {
        let mut out = Vec::new();
        let own_entity = own.and_then(|(entity, _)| entity);
        let rigs: Vec<(Entity, XrRig)> = world
            .query::<(Entity, &XrRig)>()
            .iter(world)
            .filter(|(entity, _)| Some(*entity) != own_entity)
            .map(|(entity, rig)| (entity, *rig))
            .collect();
        self.shown
            .retain(|entity, _| rigs.iter().any(|(e, _)| e == entity));
        let t = 1.0 - (-dt / SMOOTHING).exp();
        for (entity, rig) in rigs {
            let shown = self.shown.entry(entity).or_insert(rig);
            follow(&mut shown.head, &rig.head, t);
            for (s, r) in shown.hands.iter_mut().zip(&rig.hands) {
                follow(s, r, t);
            }
            shown.grips = rig.grips;
            let visor = shown.head.matrix() * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.1));
            out.push(boxed(VISOR, visor));
            for (pose, closed) in shown.hands.iter().zip(shown.grips) {
                hand(pose, closed, &mut out);
            }
        }
        if let Some((_, rig)) = own {
            for (pose, closed) in rig.hands.iter().zip(rig.grips) {
                hand(pose, closed, &mut out);
            }
        }
        out
    }
}

/// Repère au sol du point de téléportation visé.
#[must_use]
pub fn teleport_marker(at: Vec3) -> Vec<OverlayModel> {
    let tint = [0.2, 0.9, 1.0, 1.0];
    [
        ([0.5, 0.02, 0.5], Vec3::Y * 0.02),
        ([0.04, 0.6, 0.04], Vec3::Y * 0.3),
    ]
    .map(|(size, offset)| boxed((size, tint), Mat4::from_translation(at + offset)))
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_players_get_a_visor_and_two_hands_and_own_hands_are_immediate() {
        let mut world = World::new();
        let rig = XrRig {
            head: XrPose::at(Vec3::new(0.0, 1.6, 0.0), 0.0),
            ..XrRig::default()
        };
        let remote = world.spawn(rig).id();
        let me = world.spawn(rig).id();
        let mut avatars = XrAvatars::default();
        assert_eq!(avatars.models(&mut world, None, 0.01).len(), 10);
        let mut own = rig;
        own.hands[0].position.x = -0.7;
        let models = avatars.models(&mut world, Some((Some(me), &own)), 0.01);
        assert_eq!(models.len(), 9);
        assert!((models[5].transform.w_axis.x + 0.7).abs() < 1e-6);

        // Geste d'un autre joueur : suivi en douceur ; téléportation : reprise d'un coup.
        world.get_mut::<XrRig>(remote).unwrap().head.position.x = 1.0;
        let x = avatars.models(&mut world, Some((Some(me), &own)), 0.02)[0]
            .transform
            .w_axis
            .x;
        assert!(x > 0.1 && x < 0.9, "{x}");
        world.get_mut::<XrRig>(remote).unwrap().head.position.x = 9.0;
        let x = avatars.models(&mut world, Some((Some(me), &own)), 0.02)[0]
            .transform
            .w_axis
            .x;
        assert!((x - 9.0).abs() < 1e-5, "{x}");
    }
}
