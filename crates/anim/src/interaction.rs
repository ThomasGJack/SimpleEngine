//! Interactions à deux (ex. poignée de main), décidées par le serveur.
//!
//! Le serveur pose un composant [`Interaction`] sur les deux personnages (outil MCP
//! `anim_start_interaction`, script, commande) ; le pas fixe ([`step_interactions`]) les place
//! face à face, fixe le tick de départ commun et les garde immobiles jusqu'à la fin, puis
//! retire le composant. Répliqué aux clients : chacun calcule le temps du clip à partir du
//! tick de départ ([`sync_interaction_clock`]), donc les deux personnages jouent le même
//! instant sur tous les écrans. L'IK de la main droite amène les deux mains au point de
//! prise ([`apply_hand_ik`]).

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use se_command::EntityId;
use se_ecs::Transform3d;
use serde::{Deserialize, Serialize};

use crate::ik::two_bone_ik;
use crate::pose::LocalPose;
use crate::retarget::standard_name;
use crate::skeleton::Skeleton;

/// Type et clip par défaut : poignée de main.
pub const HANDSHAKE: &str = "poignee_de_main";

fn handshake() -> String {
    HANDSHAKE.to_owned()
}
fn default_duration() -> f32 {
    3.0
}
fn default_distance() -> f32 {
    0.65
}
fn default_grip_height() -> f32 {
    1.1
}

/// Composant « Interaction ».
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Interaction {
    /// ID stable (`EntityId`) du partenaire, qui porte la même interaction en retour.
    pub partner: u64,
    /// `NetId` du partenaire (rempli par le serveur réseau pour les clients).
    #[serde(default)]
    pub partner_net: Option<u32>,
    /// Type (ex. « poignee_de_main »).
    #[serde(default = "handshake")]
    pub kind: String,
    /// Clip joué par les deux personnages.
    #[serde(default = "handshake")]
    pub clip: String,
    /// Durée (s) ; le composant est retiré ensuite.
    #[serde(default = "default_duration")]
    pub duration: f32,
    /// Distance entre les deux personnages (m).
    #[serde(default = "default_distance")]
    pub distance: f32,
    /// Hauteur du point de prise au-dessus des pieds (m).
    #[serde(default = "default_grip_height")]
    pub grip_height: f32,
    /// Tick serveur du début (0 = pas encore placé ; calculé).
    #[serde(default)]
    pub start_tick: u64,
    /// Fréquence des ticks du serveur (calculé), pour convertir les ticks en secondes.
    #[serde(default)]
    pub tick_rate: f32,
    /// Temps écoulé (s) ; calculé localement par chaque machine, jamais envoyé.
    #[serde(default)]
    pub time: f32,
    /// Place de ce personnage : x, y, z, lacet en degrés (calculé).
    #[serde(default)]
    pub place: Option<[f32; 4]>,
    /// Point de prise des mains, en monde (calculé).
    #[serde(default)]
    pub grip: Option<[f32; 3]>,
}

impl Interaction {
    /// Poignée de main avec `partner`.
    #[must_use]
    pub fn handshake(partner: u64) -> Self {
        Self {
            partner,
            partner_net: None,
            kind: handshake(),
            clip: handshake(),
            duration: default_duration(),
            distance: default_distance(),
            grip_height: default_grip_height(),
            start_tick: 0,
            tick_rate: 0.0,
            time: 0.0,
            place: None,
            grip: None,
        }
    }

    /// `true` une fois placée par le serveur.
    #[must_use]
    pub fn started(&self) -> bool {
        self.start_tick > 0 && self.place.is_some()
    }

    /// Temps de l'interaction au tick serveur `tick` (fractionnaire).
    #[must_use]
    pub fn time_at(&self, tick: f64) -> f32 {
        if self.tick_rate <= 0.0 {
            return 0.0;
        }
        (((tick - self.start_tick as f64) / f64::from(self.tick_rate)) as f32).max(0.0)
    }

    /// Poids de l'IK des mains (fondu de 0,4 s au début et à la fin).
    #[must_use]
    pub fn hand_weight(&self) -> f32 {
        (self.time / 0.4)
            .min((self.duration - self.time) / 0.4)
            .clamp(0.0, 1.0)
    }
}

/// Lacet (degrés, convention de `Transform3d`) qui tourne l'avant des modèles (−Z) vers `dir`.
#[must_use]
pub fn yaw_facing(dir: Vec3) -> f32 {
    (-dir.x).atan2(-dir.z).to_degrees()
}

/// Pas fixe côté serveur : place les paires, avance le temps, retire les interactions
/// finies ou orphelines. `tick` : tick en cours ; `rate` : ticks par seconde.
pub fn step_interactions(world: &mut World, tick: u64, rate: f32) {
    let mut query = world.query::<(Entity, &EntityId, &Interaction, &Transform3d)>();
    let mut all: Vec<(Entity, u64, Interaction, Transform3d)> = query
        .iter(world)
        .map(|(e, id, i, t)| (e, id.0, i.clone(), *t))
        .collect();
    if all.is_empty() {
        return;
    }
    all.sort_by_key(|(_, id, _, _)| *id);
    let index_of = |id: u64, all: &[(Entity, u64, Interaction, Transform3d)]| {
        all.binary_search_by_key(&id, |(_, i, _, _)| *i).ok()
    };
    let mut remove: Vec<Entity> = Vec::new();
    let mut updates: Vec<(Entity, Interaction, Transform3d)> = Vec::new();
    for a in 0..all.len() {
        let (ea, ida, ia, ta) = &all[a];
        let Some(b) = index_of(ia.partner, &all).filter(|b| *b != a) else {
            remove.push(*ea);
            continue;
        };
        let (eb, idb, ib, tb) = &all[b];
        if ib.partner != *ida {
            remove.push(*ea);
            continue;
        }
        if ida > idb {
            continue; // la paire est traitée par le plus petit ID
        }
        let (mut ia, mut ib, mut ta, mut tb) = (ia.clone(), ib.clone(), *ta, *tb);
        if !(ia.started() && ib.started()) {
            let (pa, pb) = (ta.translation, tb.translation);
            let mut dir = (pb - pa) * Vec3::new(1.0, 0.0, 1.0);
            dir = dir.try_normalize().unwrap_or(Vec3::NEG_Z);
            let mid = (pa + pb) * 0.5;
            let half = ia.distance.max(0.2) * 0.5;
            let qa = Vec3::new(mid.x - dir.x * half, pa.y, mid.z - dir.z * half);
            let qb = Vec3::new(mid.x + dir.x * half, pb.y, mid.z + dir.z * half);
            let grip = Vec3::new(mid.x, (pa.y + pb.y) * 0.5 + ia.grip_height, mid.z);
            for (i, place, facing) in [(&mut ia, qa, dir), (&mut ib, qb, -dir)] {
                i.start_tick = tick + 1;
                i.tick_rate = rate;
                i.place = Some([place.x, place.y, place.z, yaw_facing(facing)]);
                i.grip = Some(grip.to_array());
                i.duration = ia_duration(i.duration);
            }
            // Les deux jouent la même durée (celle du premier).
            ib.duration = ia.duration;
        }
        for (i, t) in [(&mut ia, &mut ta), (&mut ib, &mut tb)] {
            // État à la fin de ce tick = tick réseau `tick + 1` (celui des instantanés).
            i.time = i.time_at((tick + 1) as f64);
            if let Some([x, y, z, yaw]) = i.place {
                t.translation = Vec3::new(x, y, z);
                t.rotation.y = yaw;
            }
        }
        if ia.time >= ia.duration {
            remove.push(*ea);
            remove.push(*eb);
        } else {
            updates.push((*ea, ia, ta));
            updates.push((*eb, ib, tb));
        }
    }
    for (e, i, t) in updates {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            if entity.get::<Interaction>() != Some(&i) {
                entity.insert(i);
            }
            if entity.get::<Transform3d>() != Some(&t) {
                entity.insert(t);
            }
        }
    }
    remove.sort();
    remove.dedup();
    for e in remove {
        if let Ok(mut entity) = world.get_entity_mut(e) {
            entity.remove::<Interaction>();
        }
    }
}

fn ia_duration(d: f32) -> f32 {
    if d.is_finite() && d > 0.0 {
        d
    } else {
        default_duration()
    }
}

/// Côté client : temps des interactions d'après le tick serveur affiché (`server_tick`,
/// fractionnaire, le même pour tous les personnages à l'écran).
pub fn sync_interaction_clock(world: &mut World, server_tick: f64) {
    let mut query = world.query::<&mut Interaction>();
    for mut i in query.iter_mut(world) {
        let t = i.time_at(server_tick);
        if (i.time - t).abs() > f32::EPSILON {
            i.time = t;
        }
    }
}

/// Chaîne du bras droit (bras, avant-bras, main) : celui du côté +X (le modèle regarde −Z).
pub(crate) fn right_arm(skeleton: &Skeleton) -> Option<[usize; 3]> {
    let find = |standard: &str| {
        skeleton.node_index(standard).or_else(|| {
            skeleton
                .nodes
                .iter()
                .position(|n| standard_name(&n.name) == Some(standard))
        })
    };
    let rest = LocalPose::rest(skeleton).globals(skeleton, Mat4::IDENTITY);
    ["G", "D"]
        .iter()
        .filter_map(|side| {
            Some([
                find(&format!("bras.{side}"))?,
                find(&format!("avant-bras.{side}"))?,
                find(&format!("main.{side}"))?,
            ])
        })
        .find(|chain| rest.get(chain[2]).is_some_and(|m| m.w_axis.x > 0.0))
}

/// Écart entre les deux mains au point de prise (m) : chaque poignet vise le point de prise
/// décalé de ce demi-écart vers lui.
pub const GRIP_GAP: f32 = 0.06;

/// Amène la main droite au point de prise (léger mouvement de haut en bas à 2 Hz).
pub fn apply_hand_ik(inter: &Interaction, skeleton: &Skeleton, pose: &mut LocalPose, root: Mat4) {
    let (Some(grip), Some(chain)) = (inter.grip, right_arm(skeleton)) else {
        return;
    };
    let weight = inter.hand_weight();
    if weight <= 0.0 {
        return;
    }
    let grip = Vec3::from(grip);
    let me = root.w_axis.truncate();
    let toward = ((grip - me) * Vec3::new(1.0, 0.0, 1.0))
        .try_normalize()
        .unwrap_or(Vec3::NEG_Z);
    let pump = 0.04 * (std::f32::consts::TAU * 2.0 * inter.time).sin();
    let target = grip - toward * (GRIP_GAP * 0.5) + Vec3::Y * pump;
    let globals = pose.globals(skeleton, root);
    let elbow = globals.get(chain[1]).map_or(me, |m| m.w_axis.truncate());
    let right = root.transform_vector3(Vec3::X).normalize_or_zero();
    two_bone_ik(
        skeleton,
        pose,
        root,
        chain,
        target,
        elbow + Vec3::NEG_Y * 0.5 + right * 0.3,
        weight,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yaw_points_model_forward_at_partner() {
        for dir in [Vec3::NEG_Z, Vec3::X, Vec3::new(1.0, 0.0, 1.0).normalize()] {
            let t = Transform3d {
                rotation: Vec3::new(0.0, yaw_facing(dir), 0.0),
                ..Transform3d::IDENTITY
            };
            assert!((t.forward() - dir).length() < 1e-5, "{dir} {}", t.forward());
        }
    }

    #[test]
    fn pair_is_placed_face_to_face_then_removed() {
        let mut world = World::new();
        let a = world
            .spawn((
                EntityId(1),
                Transform3d::from_xyz(0.0, 0.0, 0.0),
                Interaction::handshake(2),
            ))
            .id();
        let b = world
            .spawn((
                EntityId(2),
                Transform3d::from_xyz(3.0, 0.0, 0.0),
                Interaction::handshake(1),
            ))
            .id();
        let lonely = world
            .spawn((
                EntityId(3),
                Transform3d::IDENTITY,
                Interaction::handshake(9),
            ))
            .id();
        step_interactions(&mut world, 10, 20.0);
        assert!(
            world.get::<Interaction>(lonely).is_none(),
            "partenaire absent : retirée"
        );
        let (ia, ib) = (
            world.get::<Interaction>(a).unwrap().clone(),
            world.get::<Interaction>(b).unwrap().clone(),
        );
        assert_eq!((ia.start_tick, ib.start_tick), (11, 11));
        let (ta, tb) = (
            world.get::<Transform3d>(a).unwrap(),
            world.get::<Transform3d>(b).unwrap(),
        );
        assert!((ta.translation - Vec3::new(1.175, 0.0, 0.0)).length() < 1e-5);
        assert!((tb.translation - Vec3::new(1.825, 0.0, 0.0)).length() < 1e-5);
        assert!((ta.forward() - Vec3::X).length() < 1e-5);
        assert!((tb.forward() + Vec3::X).length() < 1e-5);
        assert_eq!(ia.grip, Some([1.5, 1.1, 0.0]));
        // 3 s à 20 Hz → retirée au tick 11 + 60 − 1 (temps de fin de tick).
        for tick in 11..70 {
            step_interactions(&mut world, tick, 20.0);
        }
        assert!(world.get::<Interaction>(a).is_some());
        step_interactions(&mut world, 70, 20.0);
        assert!(world.get::<Interaction>(a).is_none() && world.get::<Interaction>(b).is_none());
    }
}
