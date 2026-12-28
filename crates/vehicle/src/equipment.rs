//! Équipement d'une voiture : portières, vitres, capot, coffre, essuie-glaces, boîte manuelle,
//! boutons, et vues pour comprendre sa mécanique.
//!
//! Le jeu (script, éditeur, MCP) écrit ce qu'il veut dans [`VehicleEquipment`] ; chaque machine
//! l'anime à une vitesse réaliste ([`crate::mechanism`]). Seules la boîte de vitesses et les aides
//! changent la conduite : le serveur les recopie dans l'état de la voiture à chaque pas.

pub mod tools;

use std::collections::BTreeMap;

use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_net::MoveInput;
use serde::{Deserialize, Serialize};

use crate::controls::BUTTON_AIDS;
use crate::params::VehicleParams;
use crate::real::state::{ENGINE_CUT, NEUTRAL};

/// Vitesse la plus lente de la mécanique au ralenti (part de la vitesse réelle).
pub const SLOWEST: f32 = 0.001;
/// Boutons enfoncés retenus au plus.
pub const MAX_SWITCHES: usize = 64;

/// Balayage du pare-brise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Wipers {
    /// À l'arrêt, en bas de la vitre.
    Off,
    /// Un passage de temps en temps.
    Pause,
    /// Lents.
    Slow,
    /// Rapides.
    Fast,
    /// Un capteur de pluie choisit.
    #[default]
    Auto,
}

impl Wipers {
    /// Balayage sous `rain` mm/h : le réglage, ou ce que choisit le capteur.
    #[must_use]
    pub fn under(self, rain: f32) -> Self {
        match self {
            Self::Auto if rain < 0.2 => Self::Off,
            Self::Auto if rain < 3.0 => Self::Pause,
            Self::Auto if rain < 15.0 => Self::Slow,
            Self::Auto => Self::Fast,
            own => own,
        }
    }
}

/// Boîte de vitesses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gearbox {
    /// Le moteur choisit le rapport ; freiner à l'arrêt fait reculer.
    #[default]
    Automatic,
    /// [`VehicleEquipment::gear`] décide ; la pédale de frein ne fait que freiner.
    Manual,
}

/// Équipement d'une voiture. Répliqué ; absent : tout est fermé, boîte automatique.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleEquipment {
    /// Portières : avant gauche, avant droite, arrière gauche, arrière droite (0 fermée, 1 ouverte).
    pub doors: [f32; 4],
    /// Vitres, dans le même ordre (0 fermée, 1 descendue).
    pub windows: [f32; 4],
    /// Capot (0 à 1).
    pub hood: f32,
    /// Coffre ou hayon (0 à 1).
    pub trunk: f32,
    /// Essuie-glaces avant.
    pub wipers: Wipers,
    /// Essuie-glace de la lunette.
    pub rear_wiper: bool,
    /// Frein à main serré à l'écran.
    pub parking_brake: bool,
    /// Aides à la conduite : antiblocage, antipatinage, correcteur de trajectoire, et volant au
    /// clavier retenu à ce que les pneus tiennent. Coupées, une propulsion part en tête-à-queue si
    /// l'on accélère trop en virage.
    pub aids: bool,
    /// Boîte de vitesses.
    pub gearbox: Gearbox,
    /// Rapport demandé à la boîte manuelle : −1 marche arrière, 0 point mort, 1 à 8.
    pub gear: i8,
    /// Moteur en marche. Coupé, la voiture roule sur son élan.
    pub engine: bool,
    /// L'avertisseur sonne.
    pub horn: bool,
    /// Boutons enfoncés, par leur nom dans le modèle (`interior.button_sport` : « sport »).
    pub switches: Vec<String>,
    /// Boutons qui tournent (`interior.knob_volume` : « volume »), de 0 à 1.
    pub knobs: BTreeMap<String, f32>,
    /// Carrosserie et carters transparents, pour voir la mécanique.
    pub cutaway: bool,
    /// Vitesse de la mécanique à l'écran : 1 réelle, 0.01 cent fois plus lente.
    pub slow_motion: f32,
}

impl Default for VehicleEquipment {
    fn default() -> Self {
        Self {
            doors: [0.0; 4],
            windows: [0.0; 4],
            hood: 0.0,
            trunk: 0.0,
            wipers: Wipers::Auto,
            rear_wiper: false,
            parking_brake: false,
            aids: true,
            gearbox: Gearbox::Automatic,
            gear: 0,
            engine: true,
            horn: false,
            switches: Vec::new(),
            knobs: BTreeMap::new(),
            cutaway: false,
            slow_motion: 1.0,
        }
    }
}

/// Part ouverte, saine même si le jeu a écrit n'importe quoi.
#[must_use]
pub fn share(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

impl VehicleEquipment {
    /// Le bouton `name` est enfoncé.
    #[must_use]
    pub fn is_on(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }

    /// Demande à la boîte, telle que la physique la lit ([`crate::CarState::asked`]).
    #[must_use]
    pub fn asked(&self) -> i8 {
        match (self.engine, self.gearbox, self.gear) {
            (false, ..) => ENGINE_CUT,
            (_, Gearbox::Automatic, _) => 0,
            (_, _, 0) => NEUTRAL,
            (_, _, n) => n.clamp(-1, 8),
        }
    }

    /// Vitesse de la mécanique à l'écran.
    #[must_use]
    pub fn pace(&self) -> f32 {
        if self.slow_motion.is_finite() {
            self.slow_motion.clamp(SLOWEST, 1.0)
        } else {
            1.0
        }
    }

    /// Le même, avec des valeurs saines. Dit ce qui ne va pas.
    ///
    /// # Errors
    /// Rapport inconnu ou trop de boutons.
    pub fn checked(mut self) -> Result<Self, String> {
        if !(-1..=8).contains(&self.gear) {
            return Err(format!(
                "rapport {} inconnu : -1 marche arrière, 0 point mort, 1 à 8",
                self.gear
            ));
        }
        if self.switches.len() > MAX_SWITCHES || self.knobs.len() > MAX_SWITCHES {
            return Err(format!("{MAX_SWITCHES} boutons au plus par véhicule"));
        }
        for v in self.doors.iter_mut().chain(&mut self.windows) {
            *v = share(*v);
        }
        self.hood = share(self.hood);
        self.trunk = share(self.trunk);
        self.slow_motion = self.pace();
        self.knobs.values_mut().for_each(|v| *v = share(*v));
        self.switches.sort();
        self.switches.dedup();
        Ok(self)
    }
}

/// Bouton des aides : coupe ou remet celles de `vehicle` quand le conducteur l'enfonce. `held` :
/// boutons tenus au pas précédent.
pub(crate) fn switch_aids(
    world: &mut World,
    vehicle: Entity,
    params: &VehicleParams,
    (input, held): (MoveInput, u8),
) {
    let pressed = input.buttons & !held & BUTTON_AIDS != 0;
    if !pressed || params.real_car().is_none() {
        return;
    }
    let mut own = world
        .get::<VehicleEquipment>(vehicle)
        .cloned()
        .unwrap_or_default();
    own.aids = !own.aids;
    world.entity_mut(vehicle).insert(own);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absent_fields_keep_a_closed_automatic_car() {
        let e: VehicleEquipment = serde_json::from_str(r#"{"windows":[1,0,0,0]}"#).unwrap();
        assert_eq!(e.windows[0], 1.0);
        assert!(e.engine && e.asked() == 0 && e.slow_motion == 1.0);
        assert!(serde_json::from_str::<VehicleEquipment>(r#"{"toit":1}"#).is_err());
    }

    #[test]
    fn the_gearbox_reads_what_was_asked() {
        let manual = |gear| VehicleEquipment {
            gearbox: Gearbox::Manual,
            gear,
            ..VehicleEquipment::default()
        };
        assert_eq!(manual(-1).asked(), -1);
        assert_eq!(manual(0).asked(), NEUTRAL);
        assert_eq!(manual(6).asked(), 6);
        let cut = VehicleEquipment {
            engine: false,
            ..manual(3)
        };
        assert_eq!(cut.asked(), ENGINE_CUT);
        assert!(manual(12).checked().is_err());
    }

    #[test]
    fn wild_values_are_made_sound() {
        let e = VehicleEquipment {
            doors: [f32::NAN, 3.0, -1.0, 0.5],
            slow_motion: 0.0,
            switches: vec!["b".into(), "a".into(), "b".into()],
            ..VehicleEquipment::default()
        }
        .checked()
        .unwrap();
        assert_eq!(e.doors, [0.0, 1.0, 0.0, 0.5]);
        assert_eq!(e.slow_motion, SLOWEST);
        assert_eq!(e.switches, ["a", "b"]);
    }
}
