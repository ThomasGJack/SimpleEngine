//! Composants ECS des véhicules (sérialisables, enregistrés pour les scènes et le MCP).
//!
//! L'état vit dans l'ECS (règle d'or n° 1) : `Vehicle` (sorte + paramètres, répliqué),
//! `VehicleState` (physique), `Seats` (occupants), `Seated` (sur le passager),
//! `VehicleControls` (entrée locale ou MCP), `VehicleAi` (bot conducteur).

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_ecs::component::Component;
use se_ecs::{ComponentRegistry, EcsError};
use se_net::MoveInput;
use serde::{Deserialize, Serialize};

use crate::cabin::Cabin;
use crate::damage::{BlackBox, VehicleDamage, VehicleDebris, VehicleShell};
use crate::error::VehicleError;
use crate::hull::VehicleHull;
use crate::land::rail::RailTrack;
use crate::land::state::Rigging;
use crate::params::{VehicleKind, VehicleParams};
use crate::state::VehicleState;

/// Un véhicule ou une monture : sorte et paramètres physiques. Répliqué vers les clients
/// (le conducteur en a besoin pour prédire), envoyé à l'apparition puis à chaque changement.
///
/// Les paramètres sont vérifiés à la lecture ([`VehicleParams::validate`]) : une scène, un
/// mod ou le réseau ne peuvent pas créer un véhicule qui casse la physique.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "RawVehicle")]
pub struct Vehicle {
    /// Nom du type (`.sevehicle`) d'où il vient, vide si créé à la main.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub type_name: String,
    /// Paramètres : `{"car": {…}}`, `{"plane": {…}}`…
    pub params: VehicleParams,
    /// Nombre de places, conducteur compris (0 = valeur par défaut de la sorte).
    #[serde(default)]
    pub seats: u8,
    /// Habitacle : sièges, toit et volant, là où le calcul ne tombe pas juste sur le modèle.
    #[serde(default, skip_serializing_if = "Cabin::is_default")]
    pub cabin: Cabin,
}

/// [`Vehicle`] tel qu'il est écrit, avant vérification.
#[derive(Deserialize)]
struct RawVehicle {
    #[serde(default)]
    type_name: String,
    params: VehicleParams,
    #[serde(default)]
    seats: u8,
    #[serde(default)]
    cabin: Cabin,
}

impl TryFrom<RawVehicle> for Vehicle {
    type Error = VehicleError;

    fn try_from(raw: RawVehicle) -> Result<Self, VehicleError> {
        raw.params.validate()?;
        raw.cabin.validate()?;
        Ok(Self {
            type_name: raw.type_name,
            params: raw.params,
            seats: raw.seats,
            cabin: raw.cabin,
        })
    }
}

impl Vehicle {
    /// Véhicule de `kind` aux paramètres par défaut.
    #[must_use]
    pub fn new(kind: VehicleKind) -> Self {
        Self {
            type_name: String::new(),
            params: VehicleParams::default_for(kind),
            seats: 0,
            cabin: Cabin::default(),
        }
    }

    /// Sorte.
    #[must_use]
    pub fn kind(&self) -> VehicleKind {
        self.params.kind()
    }

    /// Nombre de places effectif.
    #[must_use]
    pub fn seat_count(&self) -> usize {
        if self.seats == 0 {
            self.kind().default_seats()
        } else {
            usize::from(self.seats)
        }
    }
}

/// Occupants d'un véhicule : `occupants[0]` est le conducteur. `null` = place libre.
#[derive(Component, Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Seats {
    /// Une case par place.
    pub occupants: Vec<Option<EntityId>>,
}

impl Seats {
    /// `n` places libres.
    #[must_use]
    pub fn empty(n: usize) -> Self {
        Self {
            occupants: vec![None; n],
        }
    }

    /// Conducteur.
    #[must_use]
    pub fn driver(&self) -> Option<EntityId> {
        self.occupants.first().copied().flatten()
    }

    /// Indices des places libres.
    #[must_use]
    pub fn free(&self) -> Vec<usize> {
        self.occupants
            .iter()
            .enumerate()
            .filter(|(_, o)| o.is_none())
            .map(|(i, _)| i)
            .collect()
    }

    /// Nombre d'occupants.
    #[must_use]
    pub fn count(&self) -> usize {
        self.occupants.iter().flatten().count()
    }
}

/// Posé sur une entité assise dans un véhicule (conducteur si `seat == 0`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seated {
    /// Véhicule.
    pub vehicle: EntityId,
    /// Place (0 = conducteur).
    pub seat: u8,
}

/// Entrée de conduite locale (jeu solo, éditeur, outil MCP) : mêmes axes et boutons que
/// l'entrée réseau (voir [`crate::controls`]). Sans ce composant ni conducteur, un véhicule
/// reçoit une entrée neutre (il ralentit et s'arrête ; un avion plane).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct VehicleControls {
    /// Braquage / roulis / rotation : −1, 0, 1 (+1 = droite).
    pub steer: i8,
    /// Gaz / tangage / avancer : −1, 0, 1.
    pub throttle: i8,
    /// Boutons (bits de [`crate::controls`]).
    pub buttons: u8,
    /// Avertisseur tenu.
    pub horn: bool,
}

impl VehicleControls {
    /// Entrée réseau équivalente.
    #[must_use]
    pub fn input(self) -> MoveInput {
        MoveInput::new(self.steer, self.throttle)
            .with_buttons(self.buttons)
            .with_horn(self.horn)
    }
}

/// Mouvement imposé de l'extérieur (trajet `se_trail` rejoué, cinématique) : le pas fixe
/// des véhicules laisse l'entité telle quelle (ni physique, ni bot) tant que ce marqueur
/// est présent. Jamais sauvegardé : posé et retiré par le système qui pilote l'entité.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScriptedMotion;

/// Bot conducteur (côté serveur) : va de point en point au hasard dans sa zone, de façon
/// déterministe (graine). Sert à la montée en charge et à peupler le monde.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VehicleAi {
    /// État du générateur pseudo-aléatoire (jamais 0).
    pub rng: u64,
    /// Coin minimal de la zone (x, z).
    pub area_min: Vec2,
    /// Coin maximal de la zone (x, z).
    pub area_max: Vec2,
    /// Point visé (x, z).
    pub target: Vec2,
    /// Avion : altitude de croisière (m).
    pub cruise_altitude: f32,
    /// Ticks depuis le dernier point visé (abandon si bloqué).
    pub ticks: u32,
}

impl Default for VehicleAi {
    fn default() -> Self {
        Self {
            rng: 0x9E37_79B9_7F4A_7C15,
            area_min: Vec2::splat(-100.0),
            area_max: Vec2::splat(100.0),
            target: Vec2::ZERO,
            cruise_altitude: 120.0,
            ticks: 0,
        }
    }
}

/// Front montant des boutons d'un joueur (côté serveur, non sérialisé).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputEdge(pub u8);

/// Suivi des commandes reçues d'un conducteur en ligne (côté serveur, non sérialisé). Quand sa
/// connexion se tait, le véhicule continue seul au lieu de rester figé en plein vol ; les pas
/// faits sans lui sont repris sur les commandes en retard, qui ne donnent donc pas de temps en
/// plus.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DriverLink {
    /// Une commande a déjà fait avancer le véhicule pendant ce tick.
    pub(crate) stepped: bool,
    /// Ticks de suite sans commande.
    pub(crate) silent: u32,
    /// Pas faits sans le conducteur, pas encore repris.
    pub(crate) owed: u32,
}

/// Position locale (repère du véhicule, −Z = avant) des pieds du passager de la place `seat`.
#[must_use]
pub fn seat_offset(params: &VehicleParams, seat: usize) -> Vec3 {
    let row = (seat / 2) as f32;
    let side = if seat.is_multiple_of(2) { -1.0 } else { 1.0 };
    match params {
        VehicleParams::Car(p) => Vec3::new(side * 0.4, -p.ride_height + 0.15, 0.1 + row * 0.9),
        // Cabine d'un camion : à l'avant, une seule rangée devant la caisse.
        VehicleParams::RealCar(p) if p.is_truck() => Vec3::new(
            side * p.width * 0.26,
            p.wheel_radius * 0.75 + 0.2 - p.ride_height,
            p.length * (0.17 - 0.5) + row * 0.6,
        ),
        VehicleParams::RealCar(p) => Vec3::new(side * 0.4, -p.ride_height + 0.15, 0.1 + row * 0.9),
        VehicleParams::Moto(_) => Vec3::new(0.0, 0.15, 0.1 + seat as f32 * 0.5),
        VehicleParams::Boat(p) => Vec3::new(side * 0.5, 0.1, p.length * 0.15 - row * 1.2),
        VehicleParams::Plane(_) => Vec3::new(0.0, -0.2, -0.6 + seat as f32 * 1.0),
        VehicleParams::Built(b) => b.seat(seat),
        VehicleParams::Horse(p) => Vec3::new(0.0, p.saddle_height - 0.9, 0.1 + seat as f32 * 0.5),
    }
}

/// Enregistre les composants « Vehicle », « VehicleState », « Seats », « Seated »,
/// « VehicleControls », « VehicleAi », « VehicleRigging », « VehicleLights »,
/// « VehicleEquipment », « VehicleMechanics », « VehicleGears », « EngineHeat »,
/// « VehicleHull », « VehicleDamage », « VehicleShell », « VehicleDebris », « BlackBox » et
/// « RailTrack ». Sans effet s'ils le sont déjà.
///
/// # Errors
/// Nom déjà pris par un autre composant.
pub fn register_vehicle_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("Vehicle") {
        return Ok(());
    }
    registry.register::<Vehicle>("Vehicle")?;
    registry.register::<VehicleState>("VehicleState")?;
    registry.register::<Seats>("Seats")?;
    registry.register::<Seated>("Seated")?;
    registry.link_entities("Seats", |v, map| {
        for place in se_ecs::each(v.get_mut("occupants")) {
            se_ecs::link_id(Some(place), map);
        }
    });
    registry.link_entities("Seated", |v, map| {
        se_ecs::link_id_or_zero(v.get_mut("vehicle"), map);
    });
    registry.register::<VehicleControls>("VehicleControls")?;
    registry.register::<VehicleAi>("VehicleAi")?;
    registry.register::<crate::EngineHeat>("EngineHeat")?;
    registry.register::<Rigging>("VehicleRigging")?;
    registry.register::<crate::lights::VehicleLights>("VehicleLights")?;
    registry.register::<crate::equipment::VehicleEquipment>("VehicleEquipment")?;
    registry.register::<crate::mechanics::VehicleMechanics>("VehicleMechanics")?;
    registry.register::<crate::mechanics::VehicleGears>("VehicleGears")?;
    registry.register::<VehicleHull>("VehicleHull")?;
    registry.register::<VehicleDamage>("VehicleDamage")?;
    registry.register::<VehicleShell>("VehicleShell")?;
    registry.register::<VehicleDebris>("VehicleDebris")?;
    registry.link_entities("VehicleDebris", |v, map| {
        se_ecs::link_id(v.get_mut("owner"), map);
    });
    registry.register::<BlackBox>("BlackBox")?;
    registry.register::<RailTrack>("RailTrack")?;
    registry.register::<crate::skid::TyreEffects>("TyreEffects")?;
    Ok(())
}
