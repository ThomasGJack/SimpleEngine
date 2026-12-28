//! Foulée (phase 190) : marcher et courir comme une personne, à toutes les vitesses et à toutes
//! les tailles, sans pied qui glisse.
//!
//! Le composant [`Stride`] suffit : le jeu déplace l'entité comme il veut, le corps suit.
//!
//! - **Cadence, foulée, durée des appuis** : lois tirées de mesures de marche et de course,
//!   ramenées à la longueur des jambes ([`cadence`], [`duty`]).
//! - **Pieds** : chaque appui est une place fixe dans le monde. Le pied y roule du talon à la
//!   pointe sans glisser, puis vole vers la place suivante, choisie d'après la vitesse et la
//!   rotation du corps, et posée à plat sur la marche ou la pente qui s'y trouve.
//! - **Corps** : un cycle de marche et un cycle de course captés sur une vraie personne
//!   ([`ModelGait`]) ; en course le centre de masse tombe à 9,81 m/s². Le corps se penche pour
//!   accélérer, freiner et tourner, et ses jambes amortissent une réception.
//!
//! L'état ([`StrideState`]) est calculé par chaque machine d'après le mouvement qu'elle
//! affiche : rien ne voyage sur le réseau, et les pieds des autres joueurs ne glissent pas non
//! plus. Il avance à pas fixe ; le rendu rejoue le pas en cours jusqu'à l'instant affiché.

mod cycle;
mod pose;
mod state;
mod system;

use std::f32::consts::PI;

use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde::{Deserialize, Serialize};

pub(crate) use cycle::HUMAN;
pub use cycle::{GaitCache, ModelGait};
pub use pose::stride_pose;
pub(crate) use state::Placed;
pub use state::{FootPlace, StrideState};
pub(crate) use system::{standing_now, step_strides};

/// Vitesse où l'on passe de la marche à la course (m/s, taille de référence) : nombre de
/// Froude 0,5 (Kram 1997, Hreljac 1995), début et fin du passage.
const TO_RUN: [f32; 2] = [1.95, 2.3];
/// Hauteur gravie par pas dans un escalier (m) : la personne de référence y fait 66 pas par
/// minute à 0,31 m/s.
const CLIMB: f32 = 0.235;

fn yes() -> bool {
    true
}

fn one() -> f32 {
    1.0
}

/// Composant « Stride » : le personnage marche, court, tourne et monte les marches comme une
/// personne. Le jeu déplace l'entité ; les pieds et le corps suivent.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stride {
    /// Actif.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Inclinaison du corps quand il accélère, freine et tourne : 1 = naturelle, 0 = droit.
    #[serde(default = "one")]
    pub lean: f32,
}

impl Default for Stride {
    fn default() -> Self {
        Self {
            enabled: true,
            lean: 1.0,
        }
    }
}

/// Foulée à donner au personnage de `entity` pour qu'il marche au lieu de glisser : `None` s'il en
/// a une, si une animation l'occupe déjà ou si son modèle n'a pas de jambes.
#[must_use]
pub fn stride_for(world: &World, entity: Entity) -> Option<Stride> {
    let model = &world.get::<se_ecs::Model3d>(entity)?.model;
    if world.get::<Stride>(entity).is_some()
        || world.get::<se_ecs::Animator>(entity).is_some()
        || world.get::<crate::AnimGraph>(entity).is_some()
    {
        return None;
    }
    let assets = world.get_resource::<crate::AnimAssets>()?;
    let legs = world.get_resource::<GaitCache>()?.get(assets, model);
    legs.is_ok().then(Stride::default)
}

fn smoothstep(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Vitesse équivalente d'une personne de la taille de référence (même nombre de Froude).
fn reference_speed(speed: f32, size: f32) -> f32 {
    speed / size.max(1e-3).sqrt()
}

/// 0 en marche, 1 en course, à `speed` m/s pour un corps de taille `size` (longueur de jambe
/// rapportée à [`crate::gait::REFERENCE_LEG`]).
#[must_use]
pub fn running(speed: f32, size: f32) -> f32 {
    smoothstep((reference_speed(speed, size) - TO_RUN[0]) / (TO_RUN[1] - TO_RUN[0]))
}

/// Pas par minute d'une personne à `speed` m/s. Marche : longueur de pas et cadence gardent le
/// même rapport (0,0064 m par pas/min : Sekiya et Nagasaki 1998). Course : la foulée s'allonge
/// surtout, la cadence monte peu.
#[must_use]
pub fn cadence(speed: f32, size: f32) -> f32 {
    let v = reference_speed(speed, size).max(0.0);
    let (walk, run) = (cadence_of(false, v), cadence_of(true, v));
    (walk + (run - walk) * running(speed, size)) / size.max(1e-3).sqrt()
}

fn cadence_of(run: bool, v: f32) -> f32 {
    if run {
        148.5 * (v / 2.75).max(0.1).powf(0.25)
    } else {
        102.0 * (v / 1.11).sqrt()
    }
}

/// Part du cycle où chaque pied porte. Marche : 63 % à 1,11 m/s, un peu plus en allant moins
/// vite. Course : 31 % à 2,75 m/s, l'appui raccourcit avec la vitesse (0,16 s à 6 m/s, comme Weyand 2000).
#[must_use]
pub fn duty(speed: f32, size: f32) -> f32 {
    let v = reference_speed(speed, size).max(0.0);
    let (walk, run) = (duty_of(false, v), duty_of(true, v));
    walk + (run - walk) * running(speed, size)
}

fn duty_of(run: bool, v: f32) -> f32 {
    if run {
        let contact = 0.25 * (2.75 / v.max(1.0)).powf(0.6);
        (contact * cadence_of(true, v) / 120.0).clamp(0.15, 0.4)
    } else {
        (0.63 - 0.08 * (v - 1.11)).clamp(0.56, 0.72)
    }
}

/// Ce que le milieu de l'appui avance, en course, quand l'appui s'allonge (m, taille de
/// référence) : la jambe s'étend autant vers l'avant que vers l'arrière.
fn forefoot(v: f32) -> f32 {
    let contact = |v: f32| 2.0 * v * 60.0 / cadence_of(true, v) * duty_of(true, v);
    (contact(v) - contact(2.75)).max(0.0) * 0.3
}

/// Angle ramené entre −π et π.
fn wrap(angle: f32) -> f32 {
    (angle + PI).rem_euclid(2.0 * PI) - PI
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laws_match_the_reference_person() {
        assert!((cadence(1.11, 1.0) - 102.0).abs() < 1.0);
        assert!((cadence(2.75, 1.0) - 149.0).abs() < 1.0);
        assert!((duty(1.11, 1.0) - 0.63).abs() < 0.01);
        assert!((duty(2.75, 1.0) - 0.31).abs() < 0.01);
        assert!(running(1.6, 1.0) < 0.01 && running(2.5, 1.0) > 0.99);
        // Un enfant fait plus de pas, plus courts, à la même vitesse.
        assert!(cadence(1.0, 0.65) > cadence(1.0, 1.0) * 1.1);
    }
}
