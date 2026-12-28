//! Ce que l'usure doit savoir d'un objet du monde : sa matière, sa boîte et son abri.

use glam::{DVec3, Vec3};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{
    EntityId, Environment, Model3d, Name, RealMaterial, Tarnish, Transform3d, Water, WaterKind,
    Wear, WearPlace, WearSettings,
};
use se_matter::Library;
use se_physics::{Collider3d, CollisionMask, Physics3d, QueryFilter3d, RayQuery3d};
use se_vehicle::damage::VehicleShell;
use se_vehicle::{Vehicle, VehicleHull};

use crate::age::{Shelter, Site};
use crate::laws::{self, Air, CAR_PAINT};

/// Épaisseur d'une tôle de carrosserie (mm).
pub const BODY_SHEET: f32 = 0.8;

/// Boîte d'un objet dans son repère, avant l'échelle : sa collision, ou les dimensions du
/// véhicule. `None` : à deviner d'après son modèle.
#[must_use]
pub fn bounds(world: &World, entity: Entity) -> Option<(Vec3, Vec3)> {
    let whole =
        |(a, b): &(Vec3, Vec3)| a.is_finite() && b.is_finite() && (*b - *a).max_element() > 1e-3;
    if let Some(vehicle) = world.get::<Vehicle>(entity) {
        let hull = world.get::<VehicleHull>(entity).map(VehicleHull::bounds);
        return hull
            .filter(whole)
            .or_else(|| Some(se_vehicle::damage::step::body_box(&vehicle.params)));
    }
    if let Some(c) = world.get::<Collider3d>(entity).filter(|c| !c.sensor) {
        let (a, b) = c.shape.bounds();
        return Some((a + c.offset, b + c.offset)).filter(whole);
    }
    // Formes du moteur (`@cube`…) : un mètre de côté.
    world
        .get::<Model3d>(entity)
        .filter(|m| m.model.starts_with('@'))
        .map(|_| (Vec3::splat(-0.5), Vec3::splat(0.5)))
}

/// Dureté (MPa) de la matière d'un objet, sans sa peinture.
#[must_use]
pub fn hardness(world: &World, library: &Library, entity: Entity) -> Option<f64> {
    if world.get::<Vehicle>(entity).is_some() {
        return shell_hardness(world, library, entity);
    }
    let real = world.get::<RealMaterial>(entity)?;
    laws::hardness(library.material(&real.material).ok()?)
}

fn shell_hardness(world: &World, library: &Library, entity: Entity) -> Option<f64> {
    let id = world
        .get::<VehicleShell>(entity)
        .map_or("steel", |s| s.material.as_str());
    laws::hardness(library.material(id).ok()?)
}

/// Usure de départ d'un objet neuf : matière et peinture d'après ce qu'il est.
///
/// Un véhicule est une tôle peinte ; un objet en vraie matière est nu ; un autre est jugé d'après
/// son nom (« tracteur », « grange en bois »), faute de mieux.
#[must_use]
pub fn fresh(world: &World, library: &Library, entity: Entity, size: (Vec3, Vec3)) -> Wear {
    let (lo, hi) = size;
    let mut wear = Wear {
        center: ((lo + hi) * 0.5).to_array(),
        size: (hi - lo).max(Vec3::splat(1e-3)).to_array(),
        ..Wear::default()
    };
    let scale = world
        .get::<Transform3d>(entity)
        .map_or(Vec3::ONE, |t| t.scale.abs());
    let thinnest = ((hi - lo) * scale).min_element() * 1000.0;
    let of = |id: &str| library.material(id).map_or(Tarnish::None, laws::tarnish_of);
    if world.get::<Vehicle>(entity).is_some() {
        let shell = world.get::<VehicleShell>(entity);
        wear.tarnish = of(shell.map_or("steel", |s| s.material.as_str()));
        wear.coat = CAR_PAINT;
        wear.wall = BODY_SHEET;
    } else if let Some(real) = world.get::<RealMaterial>(entity) {
        wear.tarnish = of(&real.material);
        wear.wall = thinnest;
        if real.finish == "rusted" {
            // Déjà rouillée : vingt ans de campagne derrière elle.
            let air = Air::of(WearPlace::Countryside);
            wear.dose = (20.0 * laws::dose_per_year(wear.tarnish, &air)) as f32;
        }
    } else {
        let said = [
            world.get::<Name>(entity).map(|n| n.0.as_str()),
            world.get::<Model3d>(entity).map(|m| m.model.as_str()),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
        // Un mot court doit être seul : « car » n'est pas dans « carton ».
        let any = |words: &[&str]| {
            said.split(|c: char| !c.is_alphanumeric()).any(|s| {
                words
                    .iter()
                    .any(|w| s == *w || (w.len() > 4 && s.starts_with(w)))
            })
        };
        if any(&[
            "bois", "wood", "grange", "barn", "cabane", "planche", "tonneau", "cloture",
        ]) {
            wear.tarnish = Tarnish::Wood;
            wear.wall = 20.0;
        } else if any(&[
            "voiture", "car", "tracteur", "tractor", "camion", "truck", "wagon", "bateau", "boat",
            "grue", "crane", "barriere", "tole",
        ]) {
            wear.tarnish = Tarnish::Rust;
            wear.coat = CAR_PAINT;
            wear.wall = BODY_SHEET;
        } else if any(&["acier", "steel", "fer", "iron", "metal", "ancre", "rail"]) {
            wear.tarnish = Tarnish::Rust;
            wear.wall = 4.0;
        }
    }
    wear
}

/// Réglages de la scène.
#[must_use]
pub fn settings(world: &World) -> WearSettings {
    first(world).copied().unwrap_or_default()
}

/// Premier composant de cette sorte dans la scène.
pub(crate) fn first<T: se_ecs::component::Component>(world: &World) -> Option<&T> {
    world.try_query::<&T>()?.iter(world).next()
}

/// Distance (m) à la mer en deçà de laquelle l'air est salé. Le dépôt de sel tombe de moitié en
/// quelques centaines de mètres.
const SEASIDE: f64 = 1000.0;

/// Lieu où se trouve un point.
#[must_use]
pub fn place_at(world: &World, settings: &WearSettings, at: DVec3) -> WearPlace {
    if settings.place != WearPlace::Auto {
        return settings.place;
    }
    let near_sea = world
        .try_query::<(&Water, &Transform3d)>()
        .is_some_and(|mut q| {
            q.iter(world).any(|(w, t)| {
                let sea = w.kind == WaterKind::Ocean
                    && (w.liquid == "seawater" || w.size[0].min(w.size[1]) >= 500.0);
                let gap = |d: f64, side: f32| (d.abs() - f64::from(side) * 0.5).max(0.0);
                let d = t.position() - at;
                sea && gap(d.x, w.size[0]).hypot(gap(d.z, w.size[1])) < SEASIDE
            })
        });
    if near_sea {
        WearPlace::Coast
    } else {
        WearPlace::Countryside
    }
}

/// Ce que voit un objet au-dessus et autour de lui : un toit, une pièce fermée, ou le ciel.
#[must_use]
pub fn shelter_of(physics: Option<&Physics3d>, entity: Entity, from: DVec3) -> Shelter {
    let Some(physics) = physics else {
        return Shelter::Open;
    };
    let filter = QueryFilter3d {
        layers: CollisionMask::default(),
        fixed_only: true,
        exclude: Some(entity),
        origin: from,
        ..QueryFilter3d::default()
    };
    let blocked = |dir: Vec3, max_distance: f32| {
        let ray = RayQuery3d {
            origin: Vec3::ZERO,
            dir,
            max_distance,
        };
        physics.cast_ray(&ray, &filter).is_some()
    };
    if !blocked(Vec3::Y, 60.0) {
        return Shelter::Open;
    }
    let sides = [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z];
    if sides.into_iter().all(|d| blocked(d, 40.0)) {
        Shelter::Indoor
    } else {
        Shelter::Roof
    }
}

/// Où se trouve un objet : air, abri, orientation, vent.
#[must_use]
pub fn site_of(
    world: &World,
    physics: Option<&Physics3d>,
    settings: &WearSettings,
    entity: Entity,
    wear: &Wear,
) -> Site {
    let t = world
        .get::<Transform3d>(entity)
        .copied()
        .unwrap_or_default();
    let top = Vec3::from(wear.center) + Vec3::Y * wear.size[1] * 0.5;
    let from = t.position() + (t.quat() * (top * t.scale) + Vec3::Y * 0.05).as_dvec3();
    let shelter = shelter_of(physics, entity, from);
    let place = place_at(world, settings, t.position());
    let mut site = Site::open(air_of(world, place, shelter));
    site.shelter = shelter;
    site.rotation = t.quat();
    site.speed = f64::from(settings.speed.clamp(0.0, WearSettings::FASTEST));
    if shelter != Shelter::Indoor
        && let Some(env) = first::<Environment>(world)
    {
        site.wind = Vec3::new(env.wind[0], 0.0, env.wind[1]).normalize_or_zero();
    }
    site
}

/// Air d'un lieu sous un abri. Un climat posé dans la scène donne sa température.
#[must_use]
pub fn air_of(world: &World, place: WearPlace, shelter: Shelter) -> Air {
    if shelter == Shelter::Indoor || place == WearPlace::Indoor {
        return Air::of(WearPlace::Indoor);
    }
    let mut air = Air::of(place);
    if let Some(climate) = first::<se_ecs::Climate>(world) {
        air.temperature = f64::from(climate.temperature);
    }
    air
}

/// Objets d'un groupe : l'entité et tout ce qui lui est attaché.
#[must_use]
pub fn group(world: &World, entity: Entity) -> Vec<(EntityId, Entity)> {
    std::iter::once(entity)
        .chain(se_ecs::descendants_of(world, entity))
        .filter_map(|e| Some((*world.get::<EntityId>(e)?, e)))
        .collect()
}
