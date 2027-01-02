//! Phase 153 : aspect des liquides de la scène, calculé une fois par liquide depuis la
//! bibliothèque de matériaux.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::{Quat, Vec2, Vec3};
use se_command::MatterLibrary;
use se_core::interpolated_transform3d;
use se_ecs::change_detection::{DetectChanges, Tick};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{LiquidTank, Sea, Wake, Water, WaterKind};
use se_liquid::TankRipples;
use se_matter::{Library, Property};
use se_render::{
    FlowMesh, FlowVertex, FlowingSurface, LampShape, LiquidLook, PointLight, SeaView, TankLayer,
    TankSurface, WakeField, WakeTable, WakeTrail, WaterSurface,
};
use se_vehicle::wake;

use crate::flow_view::FlowPicture;

/// Couleur d'un liquide absent de la bibliothèque (nom mal écrit, mod retiré).
const UNKNOWN: Vec3 = Vec3::new(0.02, 0.09, 0.14);

/// Panneaux de lumière dans la longueur d'une coulée brûlante.
const LAMPS_ACROSS: f32 = 4.0;
/// Portée de sa lumière (m).
const LAVA_REACH: f32 = 25.0;
/// Viscosité au-delà de laquelle un liquide ne mousse plus (Pa·s) : dix fois l'eau.
const THIN: f64 = 0.01;

/// Aspects déjà calculés, par nom de liquide, et s'il mousse ; et la version de la bibliothèque qui
/// les a donnés. Hors d'un système, `is_changed` répondrait toujours oui.
#[derive(Resource, Default)]
struct Looks(HashMap<String, (LiquidLook, bool)>, Option<Tick>);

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
        let _ = se_core::beside::spawn("sillage", wake::table);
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

/// Instant affiché.
#[derive(Clone, Copy)]
pub(crate) struct ViewClock {
    /// Place entre les deux derniers ticks.
    pub alpha: f32,
    /// Horloge des vagues (s).
    pub seconds: f64,
    /// Temps de l'image, que lisent les shaders (s).
    pub image: f32,
}

/// Étendues et cuves prêtes à dessiner ; les positions sont celles de l'image.
pub(crate) fn surfaces(
    world: &mut World,
    waters: Vec<(Entity, Water, Vec3, f32)>,
    tanks: Vec<(Entity, LiquidTank, Vec3)>,
    clock: ViewClock,
    flows: Vec<FlowPicture>,
    lamps: &mut Vec<PointLight>,
) -> (Vec<WaterSurface>, Vec<TankSurface>) {
    if waters.is_empty() && tanks.is_empty() && flows.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let alpha = clock.alpha;
    let has_sea = |(e, ..): &(Entity, _, _, _)| world.get::<Sea>(*e).is_some();
    if waters.iter().any(has_sea) {
        se_liquid::prepare_seas(world);
    }
    let trails = if waters.is_empty() {
        Vec::new()
    } else {
        trails(world, alpha)
    };
    let version = (world.get_resource_ref::<MatterLibrary>()).map(|l| l.last_changed());
    let mut looks = world.remove_resource::<Looks>().unwrap_or_default();
    if looks.1 != version {
        looks.0.clear();
        looks.1 = version;
        // Jeu en pause, rien d'autre n'avance l'horloge : une bibliothèque relue doit se voir.
        world.increment_change_tick();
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
        .map(|(entity, water, center, ice)| WaterSurface {
            ice,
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
            flowing: None,
            sea: se_liquid::sea_now(world, entity, clock.seconds).map(|now| SeaView {
                now: Arc::new(now),
                time: clock.image,
            }),
        })
        .collect();
    let moving = world.get_resource::<TankRipples>();
    let tanks = tanks
        .into_iter()
        .map(|(entity, tank, base)| TankSurface {
            ripples: moving
                .and_then(|r| r.heights(entity, alpha))
                .unwrap_or_default(),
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
            sea: None,
            wakes: None,
            ice: 0.0,
            center: flow.center.with_y(surface),
            size: flow.size,
            river: true,
            wave_height: 0.0,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// L'aspect d'un liquide est calculé une fois, et refait seulement si la bibliothèque change.
    #[test]
    fn a_look_is_computed_once() {
        let mut world = World::new();
        let library = Library::builtin().unwrap();
        world.insert_resource(MatterLibrary(library.clone()));
        let foams = |world: &mut World| {
            let flow = FlowPicture {
                liquid: "water".into(),
                drops: true,
                meshes: Vec::new(),
                center: Vec3::ZERO,
                size: Vec2::ONE,
                lag: 0.0,
                here: None,
            };
            let clock = ViewClock {
                alpha: 1.0,
                seconds: 0.0,
                image: 0.0,
            };
            let shown = surfaces(
                world,
                Vec::new(),
                Vec::new(),
                clock,
                vec![flow],
                &mut Vec::new(),
            );
            shown.0[0].flowing.as_ref().unwrap().foams
        };
        assert!(foams(&mut world));
        // Une marque dans l'aspect gardé : elle reste tant que rien n'est recalculé.
        let mut looks = world.resource_mut::<Looks>();
        looks.0.get_mut("water").unwrap().1 = false;
        assert!(!foams(&mut world), "aspect recalculé à chaque image");
        world.insert_resource(MatterLibrary(library.clone()));
        assert!(foams(&mut world), "nouvelle bibliothèque ignorée");
    }
}
