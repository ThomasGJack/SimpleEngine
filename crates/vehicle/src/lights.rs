//! Feux d'un véhicule à roues : phares, clignotants, feux de frein et de recul.
//!
//! Le serveur décide ([`update`], à chaque pas de conduite) ; les clients reçoivent
//! [`VehicleLights`] et les dessinent. Les phares automatiques s'allument à la nuit : c'est
//! l'affichage qui regarde le soleil.

use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_net::MoveInput;
use serde::{Deserialize, Serialize};

use crate::components::Vehicle;
use crate::controls::{BUTTON_INDICATOR_LEFT, BUTTON_INDICATOR_RIGHT, BUTTON_LIGHTS};
use crate::params::{VehicleKind, VehicleParams};
use crate::state::VehicleState;

/// Réglage des phares.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Beam {
    /// Feux de croisement quand il fait sombre.
    #[default]
    Auto,
    /// Éteints.
    Off,
    /// Feux de croisement.
    Low,
    /// Pleins phares.
    High,
}

impl Beam {
    /// Réglage suivant du bouton : chaque appui change quelque chose à l'image, de jour comme
    /// de nuit.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            Self::Auto => Self::High,
            Self::High => Self::Off,
            Self::Off => Self::Low,
            Self::Low => Self::Auto,
        }
    }
}

/// Clignotants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Turn {
    /// Éteints.
    #[default]
    None,
    /// À gauche.
    Left,
    /// À droite.
    Right,
    /// Feux de détresse.
    Hazard,
}

/// Feux d'un véhicule. Répliqué ; absent : garé, tout est éteint.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleLights {
    /// Phares.
    pub beam: Beam,
    /// Clignotants.
    pub turn: Turn,
    /// Contact mis : quelqu'un la conduit (calculé à chaque pas). Une voiture garée garde ses
    /// phares automatiques et son tableau de bord éteints.
    pub running: bool,
    /// Le conducteur freine (calculé à chaque pas).
    pub brake: bool,
    /// Marche arrière (calculée à chaque pas).
    pub reverse: bool,
}

/// Mémoire du tableau de commande (serveur, non sérialisée).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Switches {
    /// Boutons tenus au pas précédent.
    held: u8,
    /// Le volant a tourné du côté du clignotant : il s'éteindra au retour.
    turning: bool,
}

/// Volant tourné (rad aux roues) : le virage annoncé a commencé.
const TURNING: f32 = 0.12;
/// Volant revenu droit.
const STRAIGHT: f32 = 0.03;
/// Vitesse (m/s) sous laquelle freiner devient reculer.
const CREEP: f32 = 0.4;

/// Ce véhicule a des feux de route.
#[must_use]
pub fn has_lights(params: &VehicleParams) -> bool {
    matches!(params.kind(), VehicleKind::Car | VehicleKind::Moto)
}

impl VehicleLights {
    /// Feux après un pas de conduite. `state` : le véhicule après ce pas.
    fn after(mut self, switches: &mut Switches, input: MoveInput, state: &VehicleState) -> Self {
        const SIDES: u8 = BUTTON_INDICATOR_LEFT | BUTTON_INDICATOR_RIGHT;
        let pushed = input.buttons & !switches.held;
        switches.held = input.buttons;
        if pushed & BUTTON_LIGHTS != 0 {
            self.beam = self.beam.next();
        }
        if pushed & SIDES != 0 {
            let asked = if input.buttons & SIDES == SIDES {
                Turn::Hazard
            } else if pushed & BUTTON_INDICATOR_LEFT != 0 {
                Turn::Left
            } else {
                Turn::Right
            };
            self.turn = if self.turn == asked {
                Turn::None
            } else {
                asked
            };
            switches.turning = false;
        }
        // Le volant rend le clignotant, comme sur une vraie voiture (+ = à gauche).
        let toward = match self.turn {
            Turn::Left => state.steer,
            Turn::Right => -state.steer,
            Turn::None | Turn::Hazard => 0.0,
        };
        if toward > TURNING {
            switches.turning = true;
        } else if switches.turning && toward < STRAIGHT {
            switches.turning = false;
            self.turn = Turn::None;
        }
        // La pédale du milieu freine en avant et fait reculer à l'arrêt.
        self.brake = (input.y < 0 && state.speed > CREEP) || (input.y > 0 && state.speed < -CREEP);
        self.reverse = state.speed < -0.05 || (input.y < 0 && state.speed <= CREEP);
        if state.car.asked != 0 {
            // Boîte manuelle : la pédale freine toujours, le levier dit la marche arrière.
            self.brake = input.y < 0;
            self.reverse = state.car.gear < 0;
        }
        self
    }
}

/// Feux de `vehicle` après son pas : boutons du conducteur, frein, recul. `running` : quelqu'un
/// ou quelque chose le conduit.
pub(crate) fn update(world: &mut World, vehicle: Entity, input: MoveInput, running: bool) {
    if !world
        .get::<Vehicle>(vehicle)
        .is_some_and(|v| has_lights(&v.params))
    {
        return;
    }
    let Some(state) = world.get::<VehicleState>(vehicle) else {
        return;
    };
    let old = world.get::<VehicleLights>(vehicle).copied();
    let before = world.get::<Switches>(vehicle).copied().unwrap_or_default();
    let mut switches = before;
    let lights = VehicleLights {
        running,
        ..old.unwrap_or_default().after(&mut switches, input, state)
    };
    let mut e = world.entity_mut(vehicle);
    if switches != before {
        e.insert(switches);
    }
    // Rien n'est envoyé tant que rien ne change.
    if lights != old.unwrap_or_default() {
        e.insert(lights);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(speed: f32, steer: f32) -> VehicleState {
        VehicleState {
            speed,
            steer,
            ..VehicleState::default()
        }
    }

    #[test]
    fn every_press_changes_the_beam() {
        let mut memory = Switches::default();
        let press = MoveInput::new(0, 0).with_buttons(BUTTON_LIGHTS);
        let mut lights = VehicleLights::default();
        let mut seen = vec![lights.beam];
        for _ in 0..4 {
            lights = lights.after(&mut memory, press, &at(0.0, 0.0));
            // Tenu : un seul changement.
            lights = lights.after(&mut memory, press, &at(0.0, 0.0));
            lights = lights.after(&mut memory, MoveInput::default(), &at(0.0, 0.0));
            seen.push(lights.beam);
        }
        assert_eq!(
            seen,
            [Beam::Auto, Beam::High, Beam::Off, Beam::Low, Beam::Auto]
        );
    }

    #[test]
    fn indicators_stop_after_the_turn() {
        let mut memory = Switches::default();
        let left = MoveInput::new(0, 1).with_buttons(BUTTON_INDICATOR_LEFT);
        let none = MoveInput::new(0, 1);
        let mut lights = VehicleLights::default().after(&mut memory, left, &at(10.0, 0.0));
        assert_eq!(lights.turn, Turn::Left);
        for (steer, turn) in [
            (0.0, Turn::Left),
            (-0.3, Turn::Left),
            (0.0, Turn::Left),
            (0.3, Turn::Left),
            (0.1, Turn::Left),
            (0.0, Turn::None),
        ] {
            lights = lights.after(&mut memory, none, &at(10.0, steer));
            assert_eq!(lights.turn, turn, "volant à {steer}");
        }
    }

    #[test]
    fn both_indicators_are_the_hazard_lights() {
        let mut memory = Switches::default();
        let still = at(0.0, 0.0);
        let left = MoveInput::new(0, 0).with_buttons(BUTTON_INDICATOR_LEFT);
        let both =
            MoveInput::new(0, 0).with_buttons(BUTTON_INDICATOR_LEFT | BUTTON_INDICATOR_RIGHT);
        let lights = VehicleLights::default().after(&mut memory, left, &still);
        let lights = lights.after(&mut memory, both, &still);
        assert_eq!(lights.turn, Turn::Hazard);
        let lights = lights.after(&mut memory, MoveInput::default(), &still);
        assert_eq!(lights.turn, Turn::Hazard);
        let lights = lights.after(&mut memory, both, &still);
        assert_eq!(lights.turn, Turn::None);
    }

    #[test]
    fn brake_then_reverse() {
        let mut memory = Switches::default();
        let back = MoveInput::new(0, -1);
        let lights = VehicleLights::default().after(&mut memory, back, &at(12.0, 0.0));
        assert!(lights.brake && !lights.reverse);
        let lights = lights.after(&mut memory, back, &at(-2.0, 0.0));
        assert!(!lights.brake && lights.reverse);
        let lights = lights.after(&mut memory, MoveInput::default(), &at(0.0, 0.0));
        assert_eq!(lights, VehicleLights::default());
    }

    #[test]
    fn written_by_name() {
        let lights: VehicleLights =
            serde_json::from_str(r#"{"beam":"high","turn":"hazard"}"#).unwrap();
        assert_eq!((lights.beam, lights.turn), (Beam::High, Turn::Hazard));
        assert!(serde_json::from_str::<VehicleLights>(r#"{"beam":"plein"}"#).is_err());
    }
}

#[cfg(test)]
mod in_the_world {
    use se_core::Engine;

    use super::*;
    use crate::{Vehicle, VehicleControls};

    #[test]
    fn a_driven_car_shows_its_lights_and_a_parked_one_sends_nothing() {
        let mut engine = Engine::new(20.0).unwrap();
        crate::systems::install(&mut engine).unwrap();
        let car = engine.world.spawn(Vehicle::new(VehicleKind::Car)).id();
        let horse = engine.world.spawn(Vehicle::new(VehicleKind::Horse)).id();
        engine.run_ticks(3);
        assert!(engine.world.get::<VehicleLights>(car).is_none());
        let press = |throttle, buttons| VehicleControls {
            throttle,
            buttons,
            ..VehicleControls::default()
        };
        for e in [car, horse] {
            engine.world.entity_mut(e).insert(press(1, BUTTON_LIGHTS));
        }
        engine.run_ticks(60);
        let seen = *engine.world.get::<VehicleLights>(car).unwrap();
        assert!(seen.running && !seen.brake && seen.beam == Beam::High);
        assert!(engine.world.get::<VehicleLights>(horse).is_none());
        engine.world.entity_mut(car).insert(press(-1, 0));
        engine.run_ticks(2);
        assert!(engine.world.get::<VehicleLights>(car).unwrap().brake);
        engine.run_ticks(200);
        let seen = engine.world.get::<VehicleLights>(car).unwrap();
        assert!(seen.reverse && !seen.brake);
    }
}
