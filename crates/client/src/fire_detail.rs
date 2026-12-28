//! Phase 191 : finesse de chaque feu, choisie par le socle du détail variable (phase 184).
//!
//! Un feu lointain, ou un feu de trop pour le temps de l'image, se calcule sur moins de cellules :
//! il garde sa hauteur, sa lumière et sa fumée, car sa grille suit toujours la taille du feu. La
//! chaleur, elle, vient de `se_heat` et n'en dépend jamais.

use std::collections::HashMap;

use glam::{DVec3, Vec3};
use se_detail::{Detail, Eye, Law, Need, Pool, Spec, SystemId, ZoneId, with_detail};
use se_ecs::world::World;
use se_render::{Camera3d, VolumeSystem, fire_length};

/// Finesse de chaque niveau, rapportée à celle de la qualité de l'image.
const LEVELS: [f32; 3] = [0.5, 0.7, 1.0];
/// Coût d'un feu au niveau le plus grossier (ms, machine de référence) : dixième de l'écart mesuré
/// par `banc_feu -- cout high` sur une RTX 5070 Ti en 1080p.
const REFERENCE_MS: f32 = 0.25;
/// Écart de l'image d'un feu, en parts de sa plus petite longueur calculée : une flamme est floue.
const BLUR: f32 = 0.5;

/// Zones des feux de l'image d'avant.
#[derive(se_ecs::resource::Resource, Debug, Default)]
struct FireZones(HashMap<u64, ZoneId>);

fn join(detail: &mut Detail) -> SystemId {
    detail.find("fires").unwrap_or_else(|| {
        // Travail : trois dimensions de cellules, un peu moins car la fumée est déjà grossière.
        let law = Law::table(LEVELS.map(|l| (LEVELS[0] / l, (l / LEVELS[0]).powf(2.5))));
        detail.join(
            Spec::new("fires", "feux et fumées", Pool::Gpu, law)
                .group("effects")
                .eases("finesse des flammes")
                .reference(REFERENCE_MS),
        )
    })
}

/// Choisit la finesse des feux de `volumes`, vus par `cameras` dans une image de `size` pixels ;
/// leurs places sont mesurées depuis `origin`.
pub(crate) fn share(
    world: &mut World,
    volumes: &mut [VolumeSystem],
    (cameras, origin): (&[Camera3d], DVec3),
    (size, dt): ((u32, u32), f32),
) {
    let mut known = world.remove_resource::<FireZones>().unwrap_or_default().0;
    if volumes.is_empty() && known.is_empty() {
        return;
    }
    let eyes: Vec<Eye> = cameras
        .iter()
        .map(|c| {
            let at = origin + c.position.as_dvec3();
            let ahead = c.target - c.position;
            Eye::new(at, ahead, c.fov_y, size.0 as f32, size.1 as f32)
        })
        .collect();
    with_detail(world, |_, detail| {
        let system = join(detail);
        let zones = detail.zones_mut(system);
        known.retain(|key, zone| {
            let keep = volumes.iter().any(|v| v.key == *key);
            if !keep {
                zones.remove(*zone);
            }
            keep
        });
        // Une explosion est brève et garde sa grille régulière.
        let flames = |v: &&mut VolumeSystem| v.params.heat_kw > 0.0 && v.params.burst_kg <= 0.0;
        for v in volumes.iter_mut().filter(flames) {
            let zone = *known.entry(v.key).or_insert_with(|| zones.add());
            let length = fire_length(v.params.heat_kw);
            let half = v.params.size * 0.5;
            let middle = origin + (v.position + Vec3::Y * half.y).as_dvec3();
            let blur = BLUR * length / se_render::COARSEST_FINENESS;
            let seen = eyes.iter().map(|e| e.pixels(middle, half.length(), blur));
            zones.set(
                zone,
                Need {
                    error: seen.fold(0.0, f32::max),
                    work: 1.0,
                },
            );
            zones.place(zone, middle, half);
        }
        detail.plan_system(system, dt);
        let zones = detail.zones(system);
        for v in volumes.iter_mut().filter(flames) {
            if let Some(zone) = known.get(&v.key) {
                let level = usize::from(zones.level(*zone)).min(LEVELS.len() - 1);
                v.params.detail = LEVELS[level];
            }
        }
    });
    world.insert_resource(FireZones(known));
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use se_render::VolumeParams;

    fn fires(away: f32) -> Vec<VolumeSystem> {
        (0..10)
            .map(|i| VolumeSystem {
                key: i,
                position: Vec3::new(i as f32 - 5.0, 0.0, -away),
                params: VolumeParams {
                    heat_kw: 60.0,
                    size: Vec3::new(1.8, 2.8, 1.8),
                    ..VolumeParams::default()
                },
            })
            .collect()
    }

    #[test]
    fn a_far_fire_is_coarser_and_a_tight_budget_eases_them_all() {
        let mut world = World::new();
        world.insert_resource(Detail::default());
        let camera = Camera3d::look_at(Vec3::Y, Vec3::new(0.0, 1.0, -10.0));
        let mut levels = |away: f32| {
            let mut list = fires(away);
            for _ in 0..60 {
                let view = (&[camera][..], DVec3::ZERO);
                share(&mut world, &mut list, view, ((1920, 1080), 1.0 / 60.0));
            }
            let fine = list.iter().map(|v| v.params.detail).fold(0.0, f32::max);
            (fine, world.resource::<FireZones>().0.len())
        };
        assert_eq!(levels(6.0), (1.0, 10));
        assert_eq!(levels(150.0), (LEVELS[0], 10));
        let mut none = Vec::new();
        let view = (&[camera][..], DVec3::ZERO);
        share(&mut world, &mut none, view, ((1920, 1080), 1.0 / 60.0));
        assert!(world.resource::<FireZones>().0.is_empty());
    }
}
