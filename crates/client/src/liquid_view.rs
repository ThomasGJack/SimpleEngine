//! Phase 153 : aspect des liquides de la scène, calculé une fois par liquide depuis la
//! bibliothèque de matériaux.

use std::collections::HashMap;

use bevy_ecs::change_detection::DetectChanges;
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::MatterLibrary;
use se_core::interpolated_transform3d;
use se_ecs::{LiquidTank, Wake, Water, WaterKind};
use se_matter::Library;
use se_render::{
    LiquidLook, TankLayer, TankSurface, WakeField, WakeTable, WakeTrail, WaterSurface,
};
use se_vehicle::wake;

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

/// Sillages à l'instant affiché, avec l'altitude de leur bateau.
fn trails(world: &mut World, alpha: f32) -> Vec<(f32, WakeTrail)> {
    let boats: Vec<(Entity, Wake)> = world
        .query::<(Entity, &Wake)>()
        .iter(world)
        .map(|(entity, wake)| (entity, *wake))
        .collect();
    if boats.is_empty() {
        return Vec::new();
    }
    // La table se calcule pendant que le bateau prend de la vitesse.
    static WARM: std::sync::Once = std::sync::Once::new();
    WARM.call_once(|| {
        std::thread::spawn(wake::table);
    });
    boats
        .into_iter()
        .filter(|(_, wake)| wake.reach > 0.1)
        .filter_map(|(entity, mut wake)| {
            if let Ok(entity) = world.get_entity(entity)
                && let Some(shown) = interpolated_transform3d(&entity, alpha)
            {
                wake.position = shown.translation;
            }
            let speed = Vec2::new(wake.velocity.x, wake.velocity.z).length();
            let start = wake::placement(&wake);
            (speed > 0.2).then(|| {
                (
                    wake.position.y,
                    WakeTrail {
                        at: start.at,
                        ahead: start.ahead,
                        curve: start.curve,
                        speed,
                        amplitude: wake::amplitude(wake.volume, speed),
                        layer: wake::layer_of(speed, wake.size.x),
                        reach: wake.reach,
                        length: wake.size.x,
                        width: wake.size.z,
                    },
                )
            })
        })
        .collect()
}

/// Sillages posés sur une étendue d'eau.
fn on_water(trails: &[(f32, WakeTrail)], water: &Water, center: Vec3) -> Option<WakeField> {
    let half = Vec2::from(water.size) / 2.0;
    let trails: Vec<WakeTrail> = trails
        .iter()
        .filter(|(y, t)| {
            let away = (t.at - Vec2::new(center.x, center.z)).abs() - half;
            (y - center.y).abs() < t.length && away.max_element() < t.reach
        })
        .map(|(_, t)| *t)
        .collect();
    (!trails.is_empty()).then(|| WakeField {
        trails,
        table: WakeTable {
            size: [wake::COLUMNS as u32, wake::ROWS as u32, wake::LAYERS as u32],
            extent: wake::EXTENT,
            zoom: wake::ZOOM,
            heights: wake::table(),
        },
    })
}

/// Étendues et cuves prêtes à dessiner ; les positions sont celles de l'image.
pub(crate) fn surfaces(
    world: &mut World,
    waters: Vec<(Water, Vec3)>,
    tanks: Vec<(LiquidTank, Vec3)>,
    alpha: f32,
) -> (Vec<WaterSurface>, Vec<TankSurface>) {
    if waters.is_empty() && tanks.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let trails = if waters.is_empty() {
        Vec::new()
    } else {
        trails(world, alpha)
    };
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
        .map(|(water, center)| WaterSurface {
            center,
            size: Vec2::from(water.size),
            river: water.kind == WaterKind::River,
            wave_height: water.wave_height,
            flow: Vec2::from(water.flow),
            depth: water.depth.max(0.0),
            wakes: on_water(&trails, &water, center),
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
