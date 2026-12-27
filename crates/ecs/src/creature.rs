//! Pose d'une créature qui marche par la physique (phase 177) : ce que le serveur envoie, et ce que
//! chaque machine en garde pour montrer un mouvement continu. Le calcul est dans `se_creature`.

use std::collections::VecDeque;

use glam::Quat;
use serde::{Deserialize, Serialize};

use crate::component::Component;
use crate::lifecycle::HookContext;
use crate::resource::Resource;
use crate::world::{DeferredWorld, World};

/// Poses gardées : le retard d'affichage d'un client en réseau, avec de la marge.
const KEPT: usize = 12;

/// Rotation de chaque os d'une créature à un tick. Écrite par le serveur, seulement quand elle
/// bouge ; la place et l'orientation du tronc sont dans `Transform3d`.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct CreaturePose {
    /// Tick de cette pose.
    pub tick: u64,
    /// Rotations compactées ([`CreaturePose::turns`]).
    pub joints: String,
}

impl CreaturePose {
    /// Compacte des rotations, dans l'ordre des os du modèle, sans le tronc.
    #[must_use]
    pub fn pack(turns: &[Quat]) -> String {
        use base64::Engine as _;
        // Trois nombres de 16 bits par os : une erreur d'un dix-millième de tour au plus.
        let bytes: Vec<u8> = turns
            .iter()
            .flat_map(|q| {
                let q = if q.w < 0.0 { -*q } else { *q };
                [q.x, q.y, q.z]
            })
            .flat_map(|c| ((c.clamp(-1.0, 1.0) * 32_000.0).round() as i16).to_le_bytes())
            .collect();
        base64::engine::general_purpose::STANDARD_NO_PAD.encode(bytes)
    }

    /// Rotation de chaque os, dans l'ordre du modèle, sans le tronc. Vide si le texte est abîmé.
    #[must_use]
    pub fn turns(&self) -> Vec<Quat> {
        use base64::Engine as _;
        let Ok(bytes) = base64::engine::general_purpose::STANDARD_NO_PAD.decode(&self.joints)
        else {
            return Vec::new();
        };
        let (bones, _) = bytes.as_chunks::<6>();
        bones
            .iter()
            .map(|b| {
                let [x, y, z] =
                    [0, 2, 4].map(|k| f32::from(i16::from_le_bytes([b[k], b[k + 1]])) / 32_000.0);
                let w = (1.0 - x * x - y * y - z * z).max(0.0).sqrt();
                Quat::from_xyzw(x, y, z, w).normalize()
            })
            .collect()
    }
}

/// Tick affiché par un client en réseau, avec sa fraction. Absent, l'image montre un instant entre
/// les deux derniers ticks.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Default)]
pub struct ShownTick(pub f64);

/// Dernières poses d'une créature, tenues par chaque machine dès que [`CreaturePose`] est écrite.
#[derive(Component, Debug, Clone, PartialEq, Default)]
pub struct CreatureTrail {
    poses: VecDeque<(u64, Vec<Quat>)>,
}

impl CreatureTrail {
    fn push(&mut self, pose: &CreaturePose) {
        // Une partie reprise ou un autre serveur : l'horloge est repartie.
        if self.poses.back().is_some_and(|(t, _)| *t > pose.tick) {
            self.poses.clear();
        }
        self.poses.retain(|(t, _)| *t != pose.tick);
        if self.poses.len() >= KEPT {
            self.poses.pop_front();
        }
        self.poses.push_back((pose.tick, pose.turns()));
    }

    /// Rotations à l'instant `tick`. Une pose vaut jusqu'au tick qui précède la suivante : rien
    /// n'est envoyé tant que la créature est immobile.
    #[must_use]
    pub fn at(&self, tick: f64) -> Vec<Quat> {
        let next = self.poses.iter().position(|(t, _)| *t as f64 >= tick);
        let Some(next) = next else {
            return self.poses.back().map(|p| p.1.clone()).unwrap_or_default();
        };
        let (after, to) = &self.poses[next];
        let share = (tick - (*after as f64 - 1.0)).clamp(0.0, 1.0) as f32;
        match next.checked_sub(1).map(|i| &self.poses[i]) {
            Some((_, from)) if from.len() == to.len() => from
                .iter()
                .zip(to)
                .map(|(a, b)| a.slerp(*b, share))
                .collect(),
            _ => to.clone(),
        }
    }
}

/// À appeler sur un monde neuf : tient les [`CreatureTrail`] à jour.
pub fn follow_creature_poses(world: &mut World) {
    fn note(mut world: DeferredWorld<'_>, ctx: HookContext) {
        let Some(pose) = world.get::<CreaturePose>(ctx.entity).cloned() else {
            return;
        };
        if let Some(mut trail) = world.get_mut::<CreatureTrail>(ctx.entity) {
            trail.push(&pose);
        } else {
            let mut trail = CreatureTrail::default();
            trail.push(&pose);
            world.commands().entity(ctx.entity).insert(trail);
        }
    }
    world
        .register_component_hooks::<CreaturePose>()
        .on_insert(note);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose(tick: u64, angle: f32) -> CreaturePose {
        CreaturePose {
            tick,
            joints: CreaturePose::pack(&[
                Quat::from_rotation_x(angle),
                Quat::from_rotation_z(-angle),
            ]),
        }
    }

    #[test]
    fn a_pose_survives_the_trip() {
        for angle in [-3.1_f32, -1.0, 0.0, 0.4, 2.9] {
            let turns = pose(1, angle).turns();
            assert_eq!(turns.len(), 2);
            assert!(
                turns[0].angle_between(Quat::from_rotation_x(angle)) < 0.01,
                "{angle}"
            );
        }
        let broken = CreaturePose {
            tick: 0,
            joints: "é".to_owned(),
        };
        assert!(broken.turns().is_empty());
    }

    #[test]
    fn a_still_creature_starts_moving_only_at_its_next_pose() {
        let mut trail = CreatureTrail::default();
        trail.push(&pose(10, 0.0));
        trail.push(&pose(50, 1.0));
        let angle = |tick: f64| trail.at(tick)[0].angle_between(Quat::IDENTITY);
        assert!(angle(30.0) < 0.01);
        assert!((angle(49.5) - 0.5).abs() < 0.01);
        assert!((angle(60.0) - 1.0).abs() < 0.01);
    }
}
