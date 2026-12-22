//! Phase 123 : fumée, feu et explosions de l'ECS → moteur de rendu.
//!
//! `SmokeFire` → [`VolumeSystem`], départ des effets ([`EffectClock`]), objets solides et sol
//! que la fumée contourne et où les étincelles rebondissent, mesures publiées dans
//! [`SmokeFireReports`].

use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_ecs::{
    EffectPreview, EffectStart, SmokeFire, SmokeFireReport, SmokeFireReports, SparksReport,
};
use se_physics::{Collider3d, ColliderShape3d};
use se_render::{
    GROUND_PATCH_SIDE, GpuContext, GroundPatch, Obstacle, ObstacleShape, Renderer3d, VolumeParams,
    VolumeSystem,
};

/// Départ des effets dans l'image, et vent de la scène.
pub(crate) struct EffectClock {
    preview: Option<EffectPreview>,
    /// Vent de l'`Environment` (m/s).
    pub(crate) wind: Vec3,
}

impl EffectClock {
    pub(crate) fn new(world: &mut World) -> Self {
        let wind = world
            .query::<&se_ecs::Environment>()
            .iter(world)
            .next()
            .map_or(Vec3::ZERO, |e| Vec3::new(e.wind[0], 0.0, e.wind[1]));
        Self {
            preview: world.get_resource::<EffectPreview>().copied(),
            wind,
        }
    }

    /// L'image montre-t-elle `entity` à un âge demandé ?
    pub(crate) fn shows(&self, entity: Entity) -> bool {
        self.preview.is_some_and(|p| p.entity == entity)
    }

    /// Instant où l'effet a commencé, pour une image à l'instant `time`.
    pub(crate) fn start(&self, entity: Entity, start: Option<&EffectStart>, time: f32) -> f32 {
        match self.preview {
            Some(p) if p.entity == entity => time - p.age,
            // Une partie relancée remet le temps à zéro.
            _ => start.map_or(0.0, |s| s.start).min(time),
        }
    }
}

/// Volume du rendu pour `fire` ; `None` s'il n'émet rien ou n'a jamais été allumé.
pub(crate) fn volume_system(
    (key, position): (u64, Vec3),
    fire: &SmokeFire,
    (start, burned): (f32, Option<f32>),
    wind: Vec3,
) -> Option<VolumeSystem> {
    let positive = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let (heat_kw, burst_kg) = (positive(fire.power), positive(fire.burst));
    let smoke_rate = positive(fire.smoke);
    if heat_kw + burst_kg + smoke_rate <= 0.0 || burned == Some(0.0) {
        return None;
    }
    let prewarm = fire.effective_prewarm(start);
    let duration = match burned.map(|b| b + prewarm) {
        Some(burned) if fire.duration > 0.0 => fire.duration.min(burned),
        Some(burned) => burned,
        None => positive(fire.duration),
    };
    Some(VolumeSystem {
        key,
        position,
        params: VolumeParams {
            size: Vec3::from(fire.effective_size()),
            resolution: 0,
            radius: fire.effective_radius(),
            heat_kw,
            burst_kg,
            soot_yield: fire.soot,
            smoke_rate,
            smoke_temperature: fire.smoke_temperature,
            albedo: Vec3::from(fire.smoke_color),
            wind: fire.wind.map_or(wind, Vec3::from),
            turbulence: fire.turbulence,
            brightness: fire.brightness,
            ground: fire.on_ground,
            light: fire.light,
            light_shadows: fire.shadows,
            start,
            prewarm,
            duration,
            // Éteint : plus de répétition.
            repeat: if burned.is_some() {
                0.0
            } else {
                positive(fire.repeat)
            },
            seed: fire.seed,
        },
    })
}

/// Zone d'un effet : `(clé, centre, rayon)`.
type Zone = (u64, Vec3, f32);

/// Obstacles proches des effets de `scene` et sol du terrain sous eux.
pub(crate) fn gather_solids(
    scene: &crate::view3d::Scene3d,
    world: &mut World,
    three: &Renderer3d,
) -> (Vec<Obstacle>, Vec<GroundPatch>) {
    let mut zones: Vec<Zone> = scene
        .volumes
        .iter()
        .map(|v| (v.key, v.position, v.params.size.length()))
        .collect();
    zones.extend(
        scene
            .particles
            .iter()
            .filter(|p| p.params.collide)
            .map(|p| {
                (
                    p.key,
                    p.transform.w_axis.truncate(),
                    p.params.reach().min(60.0),
                )
            }),
    );
    if zones.is_empty() {
        return (Vec::new(), Vec::new());
    }
    // Un objet qui contient la source (bûches, bidon, voiture en feu) ne l'étouffe pas.
    let useful = |o: &Obstacle| {
        zones
            .iter()
            .any(|(_, c, r)| o.center.distance(*c) < r + o.radius())
            && !zones.iter().any(|(_, c, _)| o.distance(*c) < -0.02)
    };
    let mut obstacles = Vec::new();
    let mut solid = std::collections::HashSet::new();
    let mut colliders = world.query::<(Entity, &Collider3d, &se_ecs::Transform3d)>();
    for (entity, collider, transform) in colliders.iter(world) {
        solid.insert(entity);
        if collider.sensor {
            continue;
        }
        let o = collider_obstacle(collider, transform);
        if useful(&o) {
            obstacles.push(o);
        }
    }
    // Sans collision réglée, un modèle plein arrête quand même la fumée.
    for (entity, instance) in scene.entities.iter().zip(&scene.instances) {
        if solid.contains(entity) {
            continue;
        }
        let at = instance.transform.w_axis.truncate();
        let Some((min, max)) = three.solid_box(instance.model) else {
            continue;
        };
        let (scale, rotation, _) = instance.transform.to_scale_rotation_translation();
        let half = (max - min) * 0.5 * scale.abs();
        if !zones
            .iter()
            .any(|(_, c, r)| at.distance(*c) < r + 2.0 * half.length() + max.length())
        {
            continue;
        }
        let o = Obstacle {
            center: instance.transform.transform_point3((min + max) * 0.5),
            rotation,
            // Un panneau sans épaisseur laisserait passer le gaz.
            shape: ObstacleShape::Box(half.max(Vec3::splat(0.01))),
        };
        if useful(&o) {
            obstacles.push(o);
        }
    }
    let grounds = world
        .get_resource::<se_terrain::TerrainSolids>()
        .map(|terrain| ground_patches(terrain, &zones))
        .unwrap_or_default();
    (obstacles, grounds)
}

fn collider_obstacle(collider: &Collider3d, t: &se_ecs::Transform3d) -> Obstacle {
    Obstacle {
        center: t.translation,
        rotation: t.quat(),
        shape: match collider.shape {
            ColliderShape3d::Box { half_extents } => ObstacleShape::Box(half_extents),
            ColliderShape3d::Sphere { radius } => ObstacleShape::Sphere(radius),
            ColliderShape3d::Capsule {
                half_height,
                radius,
            } => ObstacleShape::Capsule {
                half_height,
                radius,
            },
        },
    }
}

fn ground_patches(terrain: &se_terrain::TerrainSolids, zones: &[Zone]) -> Vec<GroundPatch> {
    let mut out: Vec<GroundPatch> = Vec::new();
    for (key, center, radius) in zones {
        if out.iter().any(|g| g.key == *key) {
            continue;
        }
        let spacing = 2.0 * radius / (GROUND_PATCH_SIDE - 1) as f32;
        let corner = [center.x - radius, center.z - radius];
        // Sous un pont ou dans une grotte, c'est le sol d'en dessous qui compte.
        let above = center.y + 0.25 * radius;
        let mut found = false;
        let heights: Arc<[f32]> = (0..GROUND_PATCH_SIDE * GROUND_PATCH_SIDE)
            .map(|i| {
                let x = corner[0] + (i % GROUND_PATCH_SIDE) as f32 * spacing;
                let z = corner[1] + (i / GROUND_PATCH_SIDE) as f32 * spacing;
                let height = terrain.ground_below(x, above, z);
                found |= height.is_some();
                height.unwrap_or(-1.0e6)
            })
            .collect();
        if found {
            out.push(GroundPatch {
                key: *key,
                corner,
                spacing,
                heights,
            });
        }
    }
    out
}

/// Publie les mesures des effets de l'image dans le monde.
pub(crate) fn publish(world: &mut World, gpu: &GpuContext, three: &Renderer3d) {
    let list: Vec<_> = three
        .volume_reports()
        .into_iter()
        .map(|(key, r)| {
            (
                Entity::from_bits(key),
                SmokeFireReport {
                    simulated_seconds: r.time,
                    heat_kw: r.heat_release * 1e-3,
                    radiated_kw: r.radiated * 1e-3,
                    smoke_grams: r.smoke * 1e3,
                    flame_height: r.flame_height,
                    flame_tip: r.flame_tip,
                    hottest_celsius: r.hottest - 273.15,
                    rise_speed: r.rise_speed,
                    light: r.light.to_array(),
                    light_position: r.light_position.to_array(),
                    cells: r.cells,
                },
            )
        })
        .collect();
    if !list.is_empty() || world.contains_resource::<SmokeFireReports>() {
        world.insert_resource(SmokeFireReports(list));
    }
    let shown = world.get_resource::<EffectPreview>().map(|p| p.entity);
    if let Some(r) = shown.and_then(|e| three.probe_particles(gpu, e.to_bits())) {
        world.insert_resource(SparksReport {
            alive: r.alive,
            lowest: r.lowest,
            highest: r.highest,
            farthest: r.farthest,
            rebounding: r.rebounding,
            resting: r.resting,
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_fire_put_out_keeps_its_smoke_a_while() {
        let fire = SmokeFire::fire(100.0);
        let at = (1, Vec3::ZERO);
        let on = volume_system(at, &fire, (0.0, None), Vec3::X).unwrap();
        assert_eq!((on.params.duration, on.params.wind), (0.0, Vec3::X));
        // Allumé à 10 s, éteint 6 s plus tard : la source s'arrête à cet âge.
        let off = volume_system(at, &fire, (10.0, Some(6.0)), Vec3::ZERO).unwrap();
        assert_eq!((off.params.duration, off.params.prewarm), (6.0, 0.0));
        assert!(volume_system(at, &fire, (0.0, Some(0.0)), Vec3::ZERO).is_none());
        assert!(volume_system(at, &SmokeFire::default(), (0.0, None), Vec3::ZERO).is_none());
    }
}
