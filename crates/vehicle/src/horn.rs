//! Avertisseur des véhicules : chacun a le sien, d'après ce qu'il est, et le conducteur appuie
//! dessus. Le son est calculé par [`se_audio::horn`].
//!
//! Le serveur écrit l'appui dans [`VehicleEquipment::horn`], que tous les joueurs reçoivent ; un
//! [`Horn`] posé sur le véhicule remplace celui qu'on lui déduit.

use std::sync::{Arc, LazyLock};

use se_audio::{HORN_PRESETS, Horn, HornDrive};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With, Without};
use se_ecs::world::World;

use crate::VehicleEquipment;
use crate::components::{Vehicle, VehicleControls};
use crate::machine::Core;
use crate::params::VehicleKind;

/// Le conducteur appuie sur l'avertisseur (jamais envoyé ni enregistré). Chez un joueur en ligne,
/// celui de son propre véhicule n'attend pas la réponse du serveur.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct HornPress(bool);

/// Poids (kg) à partir duquel un véhicule de route a l'avertisseur à air d'un camion.
const HEAVY: f32 = 5000.0;

/// Puissance (W) d'un bon cycliste : en dessous, il n'y a pas de moteur.
const PEDALS: f32 = 1000.0;

/// Nom de l'avertisseur d'usine de `vehicle`, `None` s'il n'en a pas.
#[must_use]
pub fn horn_name(vehicle: &Vehicle) -> Option<&'static str> {
    let params = &vehicle.params;
    let length = params.length();
    let built = params.built();
    let mass = built.map_or(0.0, |b| b.masses.mass);
    let heavy = mass > HEAVY;
    // À pédales ou à voile : pas de batterie, pas d'avertisseur.
    let powered = match built.map(|b| &b.core) {
        Some(Core::Machine(m)) => m.power > PEDALS,
        _ => true,
    };
    match params.kind() {
        VehicleKind::Car if heavy => Some("camion"),
        VehicleKind::Car if !powered => None,
        VehicleKind::Car if length < 2.5 => Some("scooter"),
        VehicleKind::Car if length < 3.9 => Some("petite_voiture"),
        VehicleKind::Car => Some("voiture"),
        VehicleKind::Moto if powered => Some("scooter"),
        VehicleKind::Train => Some("train"),
        VehicleKind::Boat | VehicleKind::Submarine if length > 40.0 => Some("paquebot"),
        VehicleKind::Boat if heavy => Some("camion"),
        VehicleKind::Boat if powered => Some("petite_voiture"),
        _ => None,
    }
}

/// Avertisseurs d'usine, faits une fois pour toutes : ils sont relus à chaque image.
static FACTORY: LazyLock<Vec<(&'static str, Arc<Horn>)>> = LazyLock::new(|| {
    let made = |(name, _): &(&'static str, &str)| Some((*name, Arc::new(Horn::preset(name).ok()?)));
    HORN_PRESETS.iter().filter_map(made).collect()
});

fn factory(vehicle: &Vehicle) -> Option<&'static Arc<Horn>> {
    let name = horn_name(vehicle)?;
    FACTORY.iter().find(|(n, _)| *n == name).map(|(_, h)| h)
}

/// Avertisseur d'usine de `vehicle`.
#[must_use]
pub fn horn_of(vehicle: &Vehicle) -> Option<Horn> {
    factory(vehicle).map(|h| Horn::clone(h))
}

/// Le conducteur de `vehicle` tient l'avertisseur, ou non.
pub(crate) fn press(world: &mut World, vehicle: Entity, held: bool) {
    let before = world.get::<HornPress>(vehicle).is_some();
    if held == before {
        return;
    }
    let own = world.get::<VehicleEquipment>(vehicle).cloned();
    let Ok(mut e) = world.get_entity_mut(vehicle) else {
        return;
    };
    e.insert(VehicleEquipment {
        horn: held,
        ..own.unwrap_or_default()
    });
    if held {
        e.insert(HornPress(true));
    } else {
        e.remove::<HornPress>();
    }
}

/// Joueur en ligne : son propre avertisseur, celui de `vehicle`, s'entend dès l'appui.
pub fn foresee_horn(world: &mut World, vehicle: Option<Entity>, held: bool) {
    let left: Vec<Entity> = world
        .query_filtered::<Entity, With<HornPress>>()
        .iter(world)
        .filter(|e| Some(*e) != vehicle)
        .collect();
    for entity in left {
        world.entity_mut(entity).remove::<HornPress>();
    }
    if let Some(vehicle) = vehicle
        && world.get::<HornPress>(vehicle) != Some(&HornPress(held))
        && let Ok(mut e) = world.get_entity_mut(vehicle)
    {
        e.insert(HornPress(held));
    }
}

/// Donne au son l'avertisseur de chaque véhicule. `hush` : tout se tait.
pub(crate) fn update_horns(world: &mut World, hush: bool) {
    let silenced: Vec<Entity> = if hush {
        let mut query = world.query_filtered::<Entity, With<HornDrive>>();
        query.iter(world).collect()
    } else {
        let mut query = world.query_filtered::<Entity, (With<HornDrive>, Without<Vehicle>)>();
        query.iter(world).collect()
    };
    for entity in silenced {
        world.entity_mut(entity).remove::<HornDrive>();
    }
    if hush {
        return;
    }
    let vehicles: Vec<Entity> = world
        .query_filtered::<Entity, (
            With<Vehicle>,
            Or<(
                With<Horn>,
                With<HornPress>,
                With<VehicleControls>,
                With<VehicleEquipment>,
            )>,
        )>()
        .iter(world)
        .collect();
    for entity in vehicles {
        let own = world.get::<Horn>(entity);
        let pressed = world.get::<HornPress>(entity).map(|p| p.0);
        let held = own.is_some_and(|h| h.sounding)
            || pressed.unwrap_or_else(|| {
                world
                    .get::<VehicleEquipment>(entity)
                    .is_some_and(|e| e.horn)
            });
        let old = world.get::<HornDrive>(entity);
        // Conduit : son avertisseur s'accorde d'avance, avant le premier appui.
        let driven = pressed.is_some() || world.get::<VehicleControls>(entity).is_some();
        if !held && !driven && own.is_none() && old.is_none() {
            continue;
        }
        let design = match own {
            // Le même qu'à l'image d'avant : on garde celui qui sonne.
            Some(own) => {
                let own = own.safe();
                let same = old.filter(|old| *old.design == own);
                Some(same.map_or_else(|| Arc::new(own), |old| old.design.clone()))
            }
            None => world.get::<Vehicle>(entity).and_then(factory).cloned(),
        };
        let Some(design) = design else {
            if old.is_some() {
                world.entity_mut(entity).remove::<HornDrive>();
            }
            continue;
        };
        let drive = HornDrive { design, held };
        if world.get::<HornDrive>(entity) != Some(&drive) {
            world.entity_mut(entity).insert(drive);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::VehicleParams;
    use crate::components::VehicleControls;
    use se_ecs::Transform3d;

    #[test]
    fn each_vehicle_has_the_horn_it_should() {
        let of = |kind| horn_name(&Vehicle::new(kind));
        assert_eq!(of(VehicleKind::Car), Some("voiture"));
        assert_eq!(of(VehicleKind::Moto), Some("scooter"));
        assert_eq!(of(VehicleKind::Horse), None);
        for kind in [VehicleKind::Car, VehicleKind::Moto, VehicleKind::Boat] {
            assert!(horn_of(&Vehicle::new(kind)).is_some(), "{kind:?}");
        }
    }

    #[test]
    fn built_vehicles_honk_like_the_real_ones() {
        for (phrase, name) in [
            ("un camion", Some("camion")),
            ("un train", Some("train")),
            ("un cargo", Some("paquebot")),
            ("une citadine", Some("petite_voiture")),
            ("un quad", Some("scooter")),
            ("un vélo", None),
            ("un avion de ligne", None),
        ] {
            let design = crate::workshop::describe(phrase).unwrap().design;
            let built = Vehicle {
                params: VehicleParams::Built(Arc::new(design.assemble().unwrap())),
                ..Vehicle::new(VehicleKind::Car)
            };
            assert_eq!(horn_name(&built), name, "{phrase}");
        }
    }

    #[test]
    fn the_driver_presses_and_releases_the_horn() {
        let mut world = World::new();
        let car = world
            .spawn((Vehicle::new(VehicleKind::Car), Transform3d::IDENTITY))
            .id();
        update_horns(&mut world, false);
        assert!(world.get::<HornDrive>(car).is_none(), "garée : rien");
        world.entity_mut(car).insert(VehicleControls::default());
        update_horns(&mut world, false);
        assert!(
            !world.get::<HornDrive>(car).unwrap().held,
            "conduite : prêt"
        );

        press(&mut world, car, true);
        update_horns(&mut world, false);
        assert!(world.get::<HornDrive>(car).unwrap().held);
        press(&mut world, car, false);
        update_horns(&mut world, false);
        assert!(!world.get::<HornDrive>(car).unwrap().held);
        assert!(!world.get::<VehicleEquipment>(car).unwrap().horn);

        // Un script le fait sonner : un conducteur qui n'y touche pas ne le coupe pas.
        world.get_mut::<VehicleEquipment>(car).unwrap().horn = true;
        press(&mut world, car, false);
        update_horns(&mut world, false);
        assert!(world.get::<HornDrive>(car).unwrap().held);
        update_horns(&mut world, true);
        assert!(
            world.get::<HornDrive>(car).is_none(),
            "en pause, tout se tait"
        );
    }
}
