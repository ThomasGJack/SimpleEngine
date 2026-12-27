//! Ce que fait chaque roue d'une voiture de la scène (phase 182) : charge, débattement, dérive,
//! glissement, vitesse et angle.
//!
//! Les mesures se déduisent de l'état de la voiture et du sol, au moment où on les demande : elles
//! ne coûtent rien quand personne ne regarde, et rien de plus ne passe sur le réseau.

use glam::{DVec3, Vec2, Vec3};
use se_ecs::entity::Entity;
use se_ecs::prelude::{Resource, With, Without};
use se_ecs::world::World;
use serde::Serialize;

use crate::components::{Vehicle, VehicleAi, VehicleControls};
use crate::ground::{AtLevel, Ground};
use crate::net::ShownDrive;
use crate::params::VehicleParams;
use crate::real::corner::{WheelReading, readings};
use crate::real::state::{CarState, WHEELS};
use crate::real::{RealCarParams, reference::Comparison};
use crate::solid::WorldGround;
use crate::state::VehicleState;

/// Pas auquel se lit une roue (s) : celui du serveur.
const TICK: f32 = 0.05;
/// Braquage sous lequel une roue va droit (rad) : son axe ne coupe plus rien de visible.
const STRAIGHT: f32 = 0.02;

/// `true` : le rendu dessine la charge sous chaque roue et les axes de braquage.
#[derive(Resource, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WheelView(pub bool);

impl WheelView {
    /// Affichage demandé dans ce monde ?
    #[must_use]
    pub fn is_on(world: &World) -> bool {
        world.get_resource::<Self>().is_some_and(|v| v.0)
    }

    /// Montre les charges, ou les cache.
    pub fn toggle(world: &mut World) {
        let on = Self::is_on(world);
        world.insert_resource(Self(!on));
    }
}

/// Une roue, dans les unités du tableau de référence.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct WheelReport {
    pub wheel: &'static str,
    /// Charge sur le sol, et la même voiture arrêtée sur sol plat (N).
    pub load_n: f32,
    pub rest_n: f32,
    /// Débattement depuis le repos (mm), positif quand le ressort s'écrase.
    pub travel_mm: f32,
    /// Dérive (degrés), positive vers la droite.
    pub slip_angle_deg: f32,
    /// Glissement (%) : 0 elle roule, −100 bloquée, positif elle patine.
    pub slip_percent: f32,
    /// Vitesse de la bande de roulement (km/h).
    pub speed_kmh: f32,
    /// Braquage (degrés), positif à gauche.
    pub angle_deg: f32,
    /// Part de l'adhérence utilisée (%).
    pub grip_used_percent: f32,
}

/// Noms des roues, dans l'ordre des mesures.
pub const WHEEL_LABELS: [&str; WHEELS] = [
    "avant gauche",
    "avant droite",
    "arrière gauche",
    "arrière droite",
];

impl WheelReport {
    /// Les quatre roues de la voiture `p`.
    #[must_use]
    pub fn all(p: &RealCarParams, read: &[WheelReading; WHEELS]) -> [Self; WHEELS] {
        std::array::from_fn(|i| {
            let r = &read[i];
            Self {
                wheel: WHEEL_LABELS[i],
                load_n: r.load,
                rest_n: r.rest,
                travel_mm: r.travel * 1000.0,
                slip_angle_deg: r.slip_angle.to_degrees(),
                slip_percent: r.slip_ratio * 100.0,
                speed_kmh: r.spin * p.wheel_radius * 3.6,
                angle_deg: r.steer.to_degrees(),
                grip_used_percent: r.used * 100.0,
            }
        })
    }
}

/// Secousse (0 à 1) que sent dans ses mains la personne qui conduit ici : méplat, hernie, pneu
/// éclaté ou jante nue de sa voiture, si elle roule sur pneus mesurés.
#[must_use]
pub fn felt_shake(world: &mut World) -> f32 {
    let shown = world.get_resource::<ShownDrive>().and_then(|d| d.0);
    let (entity, state) = if let Some(own) = shown {
        own
    } else {
        // Jeu solo : la voiture que quelqu'un commande, si elle est seule.
        let mut driven = world
            .query_filtered::<(Entity, &VehicleState), (With<VehicleControls>, Without<VehicleAi>)>(
            );
        let mut all = driven.iter(world);
        match (all.next(), all.next()) {
            (Some((entity, state)), None) => (entity, *state),
            _ => return 0.0,
        }
    };
    let car = (world.get::<Vehicle>(entity)).and_then(|v| v.params.real_car());
    if !car.is_some_and(RealCarParams::has_measured_tyres) {
        return 0.0;
    }
    shake_of(&state.car)
}

fn shake_of(car: &CarState) -> f32 {
    // Écart au rond (mm) d'un pneu en lambeaux.
    const TORN: f32 = 10.0;
    let felt = (0..WHEELS).map(|i| {
        let (mm, hertz) = car.rubber.shake(i, car.wheel_speed[i]);
        let mm = if car.is_burst(i) { TORN } else { mm };
        // En dessous d'un tour par seconde, on compte les coups ; le volant est au train avant.
        let share = if i < 2 { 1.0 } else { 0.6 };
        share * (mm / 6.0).min(1.0) * (hertz / 4.0).min(1.0)
    });
    felt.fold(0.0, f32::max)
}

/// Roues de la voiture `entity`, mesurées sur le sol de la scène.
#[derive(Debug, Clone, Copy)]
pub struct Wheels {
    /// Réglages de la voiture, usure des pièces comprise.
    pub params: RealCarParams,
    pub state: VehicleState,
    /// Repère des points de contact.
    pub origin: DVec3,
    pub wheels: [WheelReading; WHEELS],
}

impl Wheels {
    /// Mesure les roues de `entity` ; `None` si ce n'est pas une voiture réaliste.
    #[must_use]
    pub fn read(world: &World, entity: Entity) -> Option<Self> {
        let state = *world.get::<VehicleState>(entity)?;
        Self::read_at(world, entity, &state)
    }

    /// Comme [`Self::read`], pour une voiture dans l'état `state` (prédiction en ligne).
    #[must_use]
    pub fn read_at(world: &World, entity: Entity, state: &VehicleState) -> Option<Self> {
        let vehicle = world.get::<Vehicle>(entity)?;
        let state = *state;
        let mut params = *vehicle.params.real_car()?;
        if let VehicleParams::Built(b) = &vehicle.params {
            params = b.worn_car(&params, &state.machine.health);
        }
        let ground = WorldGround::around(world, Some(entity), state.exact()).for_step(
            &state,
            vehicle.params.length(),
            TICK,
        );
        let origin = ground.origin();
        let near = state.seen_from(origin);
        let level = AtLevel {
            ground: &ground,
            level: near.position.y,
        };
        Some(Self {
            wheels: readings(&params, &near, &level, TICK),
            params,
            state,
            origin,
        })
    }

    /// Point autour duquel tourne la voiture (x, z dans [`Self::origin`]), là où les axes des
    /// roues avant coupent celui de l'essieu arrière, un par roue avant. `None` : elle va droit.
    #[must_use]
    pub fn turn_centers(&self) -> Option<[Vec2; 2]> {
        let near = self.state.seen_from(self.origin);
        let (sin, cos) = near.yaw.sin_cos();
        // Repère de la caisse, à plat : `ahead` vers l'avant, `left` vers la gauche.
        let ahead = Vec2::new(-sin, -cos);
        let left = Vec2::new(-cos, sin);
        let p = &self.params;
        let rear = Vec2::new(near.position.x, near.position.z) - ahead * (0.5 * p.wheelbase);
        let mut centers = [Vec2::ZERO; 2];
        for (i, center) in centers.iter_mut().enumerate() {
            let angle = self.wheels[i].steer;
            if angle.abs() < STRAIGHT {
                return None;
            }
            let side = if i == 0 { 0.5 } else { -0.5 } * p.track;
            *center = rear + left * (side + p.wheelbase / angle.tan());
        }
        Some(centers)
    }

    /// Point de contact de la roue `i`, dans [`Self::origin`].
    #[must_use]
    pub fn contact(&self, i: usize) -> Vec3 {
        self.wheels[i].contact
    }
}

/// Tableau de comparaison de la voiture `params` avec la vidéo de référence.
///
/// # Errors
/// Véhicule sans quatre roues réalistes.
pub fn compare_to_reference(params: &VehicleParams) -> Result<Comparison, String> {
    let car = params
        .real_car()
        .ok_or("seule une voiture réaliste, ou une voiture en pièces, se compare à la référence")?;
    Ok(crate::real::reference::compare(car, false))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_flat_spot_is_felt_only_while_rolling() {
        let mut car = CarState::default();
        assert_eq!(shake_of(&car), 0.0);
        car.rubber.hurt(0, None, Some(3.0));
        assert_eq!(shake_of(&car), 0.0);
        car.wheel_speed = [60.0; WHEELS];
        assert!((shake_of(&car) - 0.5).abs() < 0.01);
        car.burst = 1;
        assert_eq!(shake_of(&car), 1.0);
    }
}
