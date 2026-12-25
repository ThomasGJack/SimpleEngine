//! Pluie à l'écran (phase 194) : envoie au rendu l'eau au sol autour de la caméra et ce que
//! lèvent les roues.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use glam::{DVec2, DVec3, Vec2};
use se_core::interpolated_transform3d;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_render::{GroundTile, GroundWater, MAX_WET_WHEELS, WetWheel};
use se_vehicle::puddles::{TILE, puddle_system, wheel_places};
use se_vehicle::state::FLAG_GROUNDED;
use se_vehicle::{Puddles, TyreEffects, Vehicle, VehicleState};

/// Carrés montrés autour de celui de la caméra.
const AROUND: i32 = 1;
/// Un carré déjà montré n'est pas renvoyé plus souvent.
const REFRESH: Duration = Duration::from_millis(200);
/// Sans tick du jeu pendant ce temps, l'affichage tient l'eau à jour (éditeur, pause, en ligne).
const IDLE: Duration = Duration::from_millis(200);
/// Au plus, passages pour une image isolée : chacun lit un carré de décor.
const PATIENCE: usize = 60;
/// Distance (m) à laquelle une gerbe se voit encore.
const SPRAY_REACH: f64 = 90.0;
/// Largeur (m) de la bande de roulement.
const TREAD: f32 = 0.2;

/// Eau envoyée au rendu, gardée d'une image à l'autre.
#[derive(Debug, Default)]
pub(crate) struct RainView {
    shown: HashMap<[i32; 2], (GroundTile, Instant)>,
    /// Dernier passage vu, et quand.
    turns: u64,
    since: Option<Instant>,
    /// Le jeu n'avance pas : l'affichage s'en charge.
    alone: bool,
}

impl RainView {
    /// Complète `water` autour de `eye`. `continuous` : l'image suit la précédente ; sinon tout
    /// est calculé avant de rendre la main.
    pub(crate) fn pour(
        &mut self,
        world: &mut World,
        water: &mut GroundWater,
        (eye, origin): (DVec3, DVec3),
        (alpha, continuous): (f32, bool),
    ) {
        let at = DVec2::new(eye.x, eye.z);
        world.get_resource_or_init::<Puddles>().watch(at);
        let home = (at / TILE).floor().as_ivec2();
        let places: Vec<[i32; 2]> = (-AROUND..=AROUND)
            .flat_map(|z| (-AROUND..=AROUND).map(move |x| [home.x + x, home.y + z]))
            .collect();
        if continuous {
            self.keep_time(world);
        } else {
            self.shown.clear();
            for _ in 0..PATIENCE {
                puddle_system(world);
                let known = world.get_resource::<Puddles>();
                let left = |p: &Puddles| p.near(at).count() < places.len();
                if !known.is_some_and(|p| !p.is_idle() && left(p)) {
                    break;
                }
            }
        }
        let Some(puddles) = world.get_resource::<Puddles>() else {
            self.shown.clear();
            return;
        };
        self.shown.retain(|place, _| places.contains(place));
        let now = Instant::now();
        for (corner, revision) in puddles.near(at) {
            let place = (corner / TILE).round().as_ivec2().to_array();
            let old = self.shown.get(&place);
            let fresh = old.is_some_and(|(t, when)| {
                t.revision == revision || now.duration_since(*when) < REFRESH
            });
            if fresh || !places.contains(&place) {
                continue;
            }
            let Some(texels) = puddles.texels(corner) else {
                continue;
            };
            let tile = GroundTile {
                place,
                revision,
                texels: Arc::new(texels),
            };
            let new = self.shown.insert(place, (tile, now)).is_none();
            // Un carré par image suffit, sauf quand la caméra arrive.
            if continuous && !new {
                break;
            }
        }
        water.tiles = self.shown.values().map(|(t, _)| t.clone()).collect();
        water.wheels = wheels(world, (eye, origin), alpha);
    }

    /// Fait avancer l'eau quand le jeu ne le fait pas.
    fn keep_time(&mut self, world: &mut World) {
        let turns = world.get_resource::<Puddles>().map_or(0, Puddles::turns);
        let now = Instant::now();
        if turns != self.turns || self.since.is_none() {
            self.alone = false;
            self.since = Some(now);
        } else if self.since.is_some_and(|t| now.duration_since(t) > IDLE) {
            self.alone = true;
        }
        if self.alone {
            puddle_system(world);
        }
        self.turns = world.get_resource::<Puddles>().map_or(0, Puddles::turns);
    }
}

/// Roues proches qui lèvent de l'eau, les plus proches d'abord.
fn wheels(world: &mut World, (eye, origin): (DVec3, DVec3), alpha: f32) -> Vec<WetWheel> {
    let cars: Vec<Entity> = world
        .query_filtered::<Entity, With<Vehicle>>()
        .iter(world)
        .collect();
    let Some(puddles) = world.get_resource::<Puddles>() else {
        return Vec::new();
    };
    let mut out: Vec<(f64, WetWheel)> = Vec::new();
    for car in cars {
        let entity = world.entity(car);
        let (Some(vehicle), Some(state), Some(place)) = (
            entity.get::<Vehicle>(),
            entity.get::<VehicleState>(),
            interpolated_transform3d(&entity, alpha),
        ) else {
            continue;
        };
        let speed = Vec2::new(state.velocity.x, state.velocity.z);
        let gap = place.position().distance(eye);
        if gap > SPRAY_REACH || speed.length() < 1.5 || !state.has(FLAG_GROUNDED) {
            continue;
        }
        let shown = (entity.get::<TyreEffects>().copied())
            .unwrap_or_default()
            .safe()
            .dust;
        for (at, radius) in wheel_places(&vehicle.params) {
            let foot = place.position() + (place.quat() * at).as_dvec3();
            let Some(under) = puddles.at(foot + DVec3::Y * 0.2) else {
                continue;
            };
            let (mist, sheet) = WetWheel::flows(TREAD, speed.length(), under.film, under.depth);
            let (mist, sheet) = (mist * shown, sheet * shown);
            if mist + sheet > 1e-6 {
                out.push((
                    foot.distance(eye),
                    WetWheel {
                        place: (foot - origin).as_vec3(),
                        velocity: speed,
                        radius,
                        mist,
                        sheet,
                    },
                ));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.truncate(MAX_WET_WHEELS);
    out.into_iter().map(|(_, w)| w).collect()
}
