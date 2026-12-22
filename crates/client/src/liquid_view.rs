//! Phase 153 : aspect des liquides de la scène, calculé une fois par liquide depuis la
//! bibliothèque de matériaux.

use std::collections::HashMap;

use bevy_ecs::change_detection::DetectChanges;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::MatterLibrary;
use se_ecs::{LiquidTank, Water, WaterKind};
use se_matter::Library;
use se_render::{LiquidLook, TankLayer, TankSurface, WaterSurface};

/// Couleur d'un liquide absent de la bibliothèque (nom mal écrit, mod retiré).
const UNKNOWN: Vec3 = Vec3::new(0.02, 0.09, 0.14);

/// Aspects déjà calculés, par nom de liquide.
#[derive(Resource, Default)]
struct Looks(HashMap<String, LiquidLook>);

fn compute(library: Option<&Library>, name: &str) -> LiquidLook {
    let Some(optics) = library.and_then(|l| l.liquid_optics(name).ok()) else {
        return LiquidLook::painted(UNKNOWN);
    };
    let shine = |cosine: f32| optics.reflectance_rgb(f64::from(cosine));
    LiquidLook::new(
        optics.ior as f32,
        |d| optics.transmission(f64::from(d)),
        |d| optics.glow(f64::from(d)),
        optics.is_metal().then_some(&shine),
    )
}

/// Étendues et cuves prêtes à dessiner ; les positions sont celles de l'image.
pub(crate) fn surfaces(
    world: &mut World,
    waters: Vec<(Water, Vec3, f32)>,
    tanks: Vec<(LiquidTank, Vec3)>,
) -> (Vec<WaterSurface>, Vec<TankSurface>) {
    if waters.is_empty() && tanks.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let changed = world
        .get_resource_ref::<MatterLibrary>()
        .is_some_and(|l| l.is_changed());
    let mut looks = world.remove_resource::<Looks>().unwrap_or_default();
    if changed {
        looks.0.clear();
    }
    let mut library = None;
    let mut look = |world: &World, name: &str| -> LiquidLook {
        if let Some(known) = looks.0.get(name) {
            return known.clone();
        }
        let library = library.get_or_insert_with(|| MatterLibrary::of(world).ok());
        let new = compute(library.as_ref(), name);
        looks.0.insert(name.to_owned(), new.clone());
        new
    };
    let waters = waters
        .into_iter()
        .map(|(water, center, ice)| WaterSurface {
            ice,
            center,
            size: Vec2::from(water.size),
            river: water.kind == WaterKind::River,
            wave_height: water.wave_height,
            flow: Vec2::from(water.flow),
            depth: water.depth.max(0.0),
            look: match water.color {
                Some(color) => LiquidLook::painted(Vec3::from(color)),
                None => look(world, &water.liquid),
            },
        })
        .collect();
    let tanks = tanks
        .into_iter()
        .map(|(tank, base)| TankSurface {
            base,
            size: Vec3::from(tank.size),
            layers: tank
                .tops()
                .into_iter()
                .zip(&tank.layers)
                .map(|(top, layer)| TankLayer {
                    top,
                    look: look(world, &layer.liquid),
                })
                .collect(),
            glass: tank.glass,
        })
        .collect();
    world.insert_resource(looks);
    (waters, tanks)
}
