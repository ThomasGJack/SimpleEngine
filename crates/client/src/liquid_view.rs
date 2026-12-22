//! Phase 153 : aspect des liquides de la scène, calculé une fois par liquide depuis la
//! bibliothèque de matériaux.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bevy_ecs::change_detection::DetectChanges;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use glam::{Quat, Vec2, Vec3};
use se_command::MatterLibrary;
use se_ecs::{LiquidTank, Water, WaterKind};
use se_matter::{Library, Property};
use se_render::{
    FlowMesh, FlowVertex, FlowingSurface, LampShape, LiquidLook, PointLight, TankLayer,
    TankSurface, WaterSurface,
};

use crate::flow_view::FlowPicture;

/// Couleur d'un liquide absent de la bibliothèque (nom mal écrit, mod retiré).
const UNKNOWN: Vec3 = Vec3::new(0.02, 0.09, 0.14);

/// Panneaux de lumière dans la longueur d'une coulée brûlante.
const LAMPS_ACROSS: f32 = 4.0;
/// Portée de sa lumière (m).
const LAVA_REACH: f32 = 25.0;
/// Viscosité au-delà de laquelle un liquide ne mousse plus (Pa·s) : dix fois l'eau.
const THIN: f64 = 0.01;

/// Aspects déjà calculés, par nom de liquide, et s'il mousse.
#[derive(Resource, Default)]
struct Looks(HashMap<String, (LiquidLook, bool)>);

fn compute(library: Option<&Library>, name: &str) -> LiquidLook {
    let Some(optics) = library.and_then(|l| l.liquid_optics(name).ok()) else {
        return LiquidLook::painted(UNKNOWN);
    };
    let shine = |cosine: f32| optics.reflectance_rgb(f64::from(cosine));
    let look = LiquidLook::new(
        optics.ior as f32,
        |d| optics.transmission(f64::from(d)),
        |d| optics.glow(f64::from(d)),
        optics.is_metal().then_some(&shine),
    );
    // Lave et métaux fondus : la densité est donnée à la température où ils coulent.
    let kelvin = library
        .and_then(|l| l.material(name).ok())
        .and_then(|m| m.get(Property::Density))
        .map_or(0.0, |q| q.temperature as f32);
    if kelvin > 700.0 {
        look.at_kelvin(kelvin)
    } else {
        look
    }
}

/// Une coulée brûlante éclaire ce qui l'entoure : un panneau de lumière, tourné vers le haut, par
/// groupe de carreaux.
fn light_up(meshes: &[Arc<FlowMesh>], radiance: Vec3, lamps: &mut Vec<PointLight>) {
    // Boîte, somme des positions et nombre de sommets, par groupe.
    let mut groups: BTreeMap<[i32; 2], (Vec3, Vec3)> = BTreeMap::new();
    let points = || {
        let wet = |v: &&FlowVertex| v.depth > 0.01;
        (meshes.iter()).flat_map(move |m| m.vertices.iter().filter(wet))
    };
    let (low, high) = points().fold((Vec3::MAX, Vec3::MIN), |(low, high), v| {
        let p = Vec3::from(v.position);
        (low.min(p), high.max(p))
    });
    let side = ((high - low).max_element() / LAMPS_ACROSS).max(1.0);
    for v in points() {
        let p = Vec3::from(v.position);
        let key = [(p.x / side).floor() as i32, (p.z / side).floor() as i32];
        let (low, high) = groups.entry(key).or_insert((p, p));
        (*low, *high) = (low.min(p), high.max(p));
    }
    for (low, high) in groups.into_values() {
        let size = high - low;
        if size.x * size.z < 0.01 {
            continue;
        }
        let shape = LampShape::panel(size.x, size.z)
            .oriented(Quat::from_rotation_x(std::f32::consts::FRAC_PI_2));
        lamps.push(PointLight {
            position: ((low + high) / 2.0).with_y(high.y + 0.05),
            color: radiance / radiance.max_element(),
            intensity: radiance.max_element() / shape.radiance(1.0),
            range: LAVA_REACH,
            shadows: false,
            shape,
            modelled: false,
        });
    }
}

/// Étendues et cuves prêtes à dessiner ; les positions sont celles de l'image.
pub(crate) fn surfaces(
    world: &mut World,
    waters: Vec<(Water, Vec3, f32)>,
    tanks: Vec<(LiquidTank, Vec3)>,
    flows: Vec<FlowPicture>,
    lamps: &mut Vec<PointLight>,
) -> (Vec<WaterSurface>, Vec<TankSurface>) {
    if waters.is_empty() && tanks.is_empty() && flows.is_empty() {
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
    let mut looked = |world: &World, name: &str| -> (LiquidLook, bool) {
        if let Some(known) = looks.0.get(name) {
            return known.clone();
        }
        let library = library.get_or_insert_with(|| MatterLibrary::of(world).ok());
        let foams = library
            .as_ref()
            .and_then(|l| l.fluid(name).ok())
            .is_some_and(|f| f.viscosity.value < THIN);
        let new = (compute(library.as_ref(), name), foams);
        looks.0.insert(name.to_owned(), new.clone());
        new
    };
    let mut look = |world: &World, name: &str| looked(world, name).0;
    let mut waters: Vec<WaterSurface> = waters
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
            flowing: None,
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
    for flow in flows {
        let (look, foams) = looked(world, &flow.liquid);
        if let Some(radiance) = look.radiance()
            && !flow.drops
        {
            light_up(&flow.meshes, radiance, lamps);
        }
        let (surface, depth) = flow.here.unwrap_or((flow.center.y, 0.0));
        waters.push(WaterSurface {
            center: flow.center.with_y(surface),
            size: flow.size,
            river: true,
            wave_height: 0.0,
            ice: 0.0,
            flow: Vec2::ZERO,
            depth,
            look,
            flowing: Some(FlowingSurface {
                drops: flow.drops,
                meshes: flow.meshes,
                lag: flow.lag,
                foams,
            }),
        });
    }
    world.insert_resource(looks);
    (waters, tanks)
}
