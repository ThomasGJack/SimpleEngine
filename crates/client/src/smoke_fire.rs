//! Phase 123 : fumée, feu et explosions de l'ECS → moteur de rendu.
//!
//! `SmokeFire` → [`VolumeSystem`], départ des effets ([`EffectClock`]), objets solides et sol
//! que la fumée contourne et où les étincelles rebondissent, mesures publiées dans
//! [`SmokeFireReports`].

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::Without;
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use se_ecs::{
    EffectPreview, EffectStart, Heat, SmokeFire, SmokeFireReport, SmokeFireReports, SparksReport,
    Transform3d, VegetationFire, WildfireView,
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

/// Énergie (kJ) d'un gramme du combustible simulé par le rendu.
const FUEL_KJ_PER_GRAM: f32 = se_render::FUEL_HEAT * 1e-6;

/// Durée d'affichage de la fumée d'un feu éteint (s).
const LAST_SMOKE: f32 = 30.0;

/// Volumes de l'image d'avant, avec l'instant où le feu s'est éteint. Changer le rayon ou la
/// zone relance le gaz, alors qu'un feu réel change de puissance sans cesse : on les garde.
#[derive(bevy_ecs::resource::Resource, Debug, Default)]
struct ShownFires(HashMap<u64, (VolumeSystem, Option<f32>)>);

/// Volumes au plus pour un incendie : le rendu en simule huit à la fois.
const FRONT: usize = 6;

/// Foyer de la simulation de chaleur (phase 154).
#[derive(Debug, Clone, Copy)]
struct Hearth {
    key: u64,
    position: Vec3,
    /// Rayon de la partie en flammes (m).
    radius: f32,
    /// Puissance (kW).
    power: f32,
    /// Suie et vapeur (g/s).
    soot: f32,
    steam: f32,
    /// Front d'un incendie de végétation : chaque foyer garde sa place le long du front.
    plants: bool,
}

impl Hearth {
    fn of(entity: Entity, heat: &Heat, t: &Transform3d) -> Option<Self> {
        let steam = if heat.burning() {
            0.0
        } else {
            heat.steam * 1e3
        };
        if !(heat.burning() || steam > 0.05) || !t.translation.is_finite() {
            return None;
        }
        let turn = glam::Mat3::from_quat(t.quat());
        // Boîte de la partie en flammes dans le monde.
        let half = turn.x_axis.abs() * heat.extent[0]
            + turn.y_axis.abs() * heat.extent[1]
            + turn.z_axis.abs() * heat.extent[2];
        let center = t.translation + turn * Vec3::from(heat.seat);
        // À plat, les flammes partent du dessus ; sinon, du bas de la partie en feu.
        let up = if half.y < 0.5 * half.x.min(half.z) {
            half.y + 0.02
        } else {
            -0.7 * half.y
        };
        Some(Self {
            key: entity.to_bits(),
            position: center + Vec3::Y * up,
            radius: (4.0 * half.x * half.z / std::f32::consts::PI).sqrt(),
            power: heat.power * 1e-3,
            soot: heat.soot * 1e3,
            steam,
            plants: false,
        })
    }

    /// Foyer de l'incendie qui parcourt la plantation `entity`.
    fn of_plants(entity: Entity, fire: &VegetationFire) -> Self {
        Self {
            key: entity.to_bits(),
            position: Vec3::from(fire.at) + Vec3::Y * 0.1,
            radius: fire.radius,
            power: fire.power,
            // 15 g de suie par kg d'herbe ou d'aiguilles brûlées (18 600 kJ/kg).
            soot: fire.power / 18_600.0 * 15.0,
            steam: 0.0,
            plants: true,
        }
    }

    fn joins(&self, other: &Self) -> bool {
        !(self.plants && other.plants)
            && (self.power > 0.0) == (other.power > 0.0)
            && self.position.distance(other.position) < self.radius + other.radius + 0.4
    }

    /// Deux foyers voisins font un seul feu.
    fn merge(&mut self, other: &Self) {
        let share = |h: &Self| h.power + h.steam;
        let part = share(other) / (share(self) + share(other)).max(1e-6);
        let apart = self.position.distance(other.position);
        self.position = self.position.lerp(other.position, part);
        self.radius = self.radius.hypot(other.radius).max(apart / 2.0);
        self.power += other.power;
        self.soot += other.soot;
        self.steam += other.steam;
    }

    fn effect(&self) -> SmokeFire {
        let mut fire = SmokeFire {
            power: self.power,
            smoke: self.steam,
            // Une vapeur est blanche ; la suie d'un feu, elle, est calculée.
            smoke_color: [0.92; 3],
            smoke_temperature: 100.0,
            prewarm: Some(0.0),
            ..SmokeFire::default()
        };
        if self.power > 0.0 {
            fire.soot = (self.soot * FUEL_KJ_PER_GRAM / self.power).clamp(0.0, 0.4);
            fire.smoke_color = SmokeFire::default().smoke_color;
        }
        fire.radius = Some(self.radius.max(0.6 * fire.effective_radius()));
        fire
    }
}

/// Foyers affichés d'un incendie, au plus [`FRONT`] : un long front est découpé en tronçons de
/// plus en plus grands, toujours aux mêmes places du monde.
fn front(entity: Entity, fires: &[VegetationFire]) -> Vec<Hearth> {
    let mut side = 12.0f32;
    loop {
        let mut parts: BTreeMap<(i32, i32), Hearth> = BTreeMap::new();
        for f in fires {
            let place = |v: f32| (v / side).floor() as i32;
            let cell = (place(f.at[0]), place(f.at[2]));
            let one = Hearth::of_plants(entity, f);
            match parts.get_mut(&cell) {
                Some(h) => h.merge(&one),
                None => {
                    parts.insert(cell, one);
                }
            }
        }
        if parts.len() <= FRONT || side > 10_000.0 {
            return parts
                .into_iter()
                .map(|((i, k), h)| Hearth {
                    // Le bit de poids fort sépare ces clés de celles des objets.
                    key: (entity.to_bits().rotate_left(40) ^ side.to_bits() as u64)
                        .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                        .wrapping_add((i as u32 as u64) << 32 | k as u32 as u64)
                        | 1 << 63,
                    ..h
                })
                .collect();
        }
        side *= 2.0;
    }
}

/// Flammes, fumée et vapeur des objets chauds de la scène (phase 154). Les foyers voisins sont
/// réunis : le rendu ne simule que quelques volumes à la fois.
pub(crate) fn heat_volumes(world: &mut World, wind: Vec3, time: f32) -> Vec<VolumeSystem> {
    let mut query = world.query_filtered::<(Entity, &Heat, &Transform3d), Without<SmokeFire>>();
    let mut hearths: Vec<Hearth> = query
        .iter(world)
        .filter_map(|(entity, heat, t)| Hearth::of(entity, heat, t))
        .collect();
    let mut plants = world.query::<(Entity, &WildfireView)>();
    for (entity, view) in plants.iter(world) {
        hearths.extend(front(entity, &view.fires));
    }
    let shown = world.remove_resource::<ShownFires>();
    if hearths.is_empty() && shown.is_none() {
        return Vec::new();
    }
    hearths.sort_by(|a, b| b.power.total_cmp(&a.power).then(a.key.cmp(&b.key)));
    let field = world.get_resource::<se_wind::WindField>().cloned();
    let mut shown = shown.unwrap_or_default().0;
    let mut fires: Vec<Hearth> = Vec::new();
    for h in hearths {
        match fires.iter_mut().find(|f| f.joins(&h)) {
            Some(fire) => {
                fire.merge(&h);
                // Un feu déjà affiché garde sa fumée quand un voisin prend plus fort que lui.
                if !shown.contains_key(&fire.key) && shown.contains_key(&h.key) {
                    fire.key = h.key;
                }
            }
            None => fires.push(h),
        }
    }
    // Un feu éteint garde sa fumée le temps qu'elle se dissipe.
    shown.retain(|key, (system, stop)| {
        if fires.iter().any(|f| f.key == *key) {
            return true;
        }
        let stop = *stop.get_or_insert(time);
        system.params.duration = stop.max(0.05);
        (stop..stop + LAST_SMOKE).contains(&time)
    });
    for f in &fires {
        let mut fire = f.effect();
        let (radius, size) = (fire.effective_radius(), fire.effective_size());
        let fits = |kept: f32, need: f32| need <= kept && need > 0.15 * kept;
        let kept = shown
            .get(&f.key)
            .map(|(v, _)| (v.params.radius, v.params.size.to_array()))
            .filter(|(r, s)| fits(*r, radius) && fits(s[1], size[1]) && fits(s[0], size[0]));
        // De la marge pour grandir.
        let (radius, size) = kept.unwrap_or((radius * 1.2, size.map(|s| s * 1.3)));
        // Le vent du lieu : une flamme à l'abri d'un mur monte droit.
        let wind = field
            .as_ref()
            .map_or(wind, |w| w.mean_at(f.position + Vec3::Y * 2.0));
        (fire.radius, fire.size) = (Some(radius), Some(size));
        if let Some(system) = volume_system((f.key, f.position), &fire, (0.0, None), wind) {
            shown.insert(f.key, (system, None));
        }
    }
    let mut volumes: Vec<VolumeSystem> = shown.values().map(|(v, _)| *v).collect();
    volumes.sort_by_key(|v| v.key);
    if !shown.is_empty() {
        world.insert_resource(ShownFires(shown));
    }
    volumes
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
    let origin = scene.origin;
    // Un objet qui contient la source (bûches, bidon, voiture en feu) ne l'étouffe pas.
    let useful = |o: &Obstacle| {
        zones
            .iter()
            .any(|(_, c, r)| o.center.distance(*c) < r + o.radius())
            && !zones.iter().any(|(_, c, _)| o.distance(*c) < -0.02)
    };
    let mut obstacles = Vec::new();
    let mut parts = Vec::new();
    let mut solid = std::collections::HashSet::new();
    let mut colliders = world.query::<(Entity, &Collider3d, &se_ecs::Transform3d)>();
    for (entity, collider, transform) in colliders.iter(world) {
        // Un maillage peut être creux : c'est alors le modèle qui dit s'il remplit sa boîte.
        if !collider.shape.is_surface() || collider.sensor {
            solid.insert(entity);
        }
        if collider.sensor {
            continue;
        }
        let transform = transform.seen_from(origin);
        let scale = transform.scale.abs();
        let rotation = transform.quat();
        let center = transform.translation + rotation * (collider.offset * scale);
        parts.clear();
        shape_obstacles(&collider.shape, (center, rotation), scale, &mut parts);
        obstacles.extend(parts.iter().copied().filter(&useful));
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
        .map(|terrain| ground_patches(terrain, &zones, origin.as_vec3()))
        .unwrap_or_default();
    (obstacles, grounds)
}

/// Volumes pleins d'une forme de collision, à l'échelle `scale` ; `at` place le centre de la
/// forme. Une forme sans équivalent simple est approchée par une boîte.
fn shape_obstacles(
    shape: &ColliderShape3d,
    (center, rotation): (Vec3, Quat),
    scale: Vec3,
    out: &mut Vec<Obstacle>,
) {
    let mut push = |center, shape| {
        out.push(Obstacle {
            center,
            rotation,
            shape,
        });
    };
    let across = scale.x.max(scale.z);
    match shape {
        ColliderShape3d::Box { half_extents } => {
            push(center, ObstacleShape::Box(*half_extents * scale));
        }
        ColliderShape3d::Sphere { radius } => {
            push(center, ObstacleShape::Sphere(radius * scale.max_element()));
        }
        ColliderShape3d::Capsule {
            half_height,
            radius,
        } => push(
            center,
            ObstacleShape::Capsule {
                half_height: half_height * scale.y,
                radius: radius * across,
            },
        ),
        ColliderShape3d::Cylinder {
            half_height,
            radius,
        } => {
            // Même hauteur et même section.
            let side = radius * std::f32::consts::PI.sqrt() * 0.5;
            push(
                center,
                ObstacleShape::Box(Vec3::new(side, *half_height, side) * scale),
            );
        }
        ColliderShape3d::Convex { .. } => {
            let (min, max) = shape.bounds();
            push(
                center + rotation * ((min + max) * 0.5 * scale),
                ObstacleShape::Box((max - min) * 0.5 * scale),
            );
        }
        // Une surface peut être creuse (maison) : voir `gather_solids`.
        ColliderShape3d::Mesh { .. } => {}
        ColliderShape3d::Compound { parts } => {
            for part in parts.iter() {
                let place = (
                    center + rotation * (part.offset * scale),
                    rotation * part.quat(),
                );
                shape_obstacles(&part.shape, place, scale, out);
            }
        }
    }
}

/// Sol sous les effets ; `origin` : place dans le monde du point d'où sont mesurées les zones.
fn ground_patches(
    terrain: &se_terrain::TerrainSolids,
    zones: &[Zone],
    origin: Vec3,
) -> Vec<GroundPatch> {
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
                let height = terrain.ground_below(x + origin.x, above, z + origin.z);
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

    #[test]
    fn neighbouring_fires_become_one_and_keep_their_shape() {
        let mut world = World::new();
        let heat = |kw: f32| Heat {
            power: kw * 1e3,
            soot: kw * 1e-6,
            extent: [0.6, 0.015, 0.4],
            ..Heat::default()
        };
        let at = |x: f32| Transform3d::from_xyz(x, 0.75, 0.0);
        let table = world.spawn((heat(300.0), at(0.0))).id();
        world.spawn((heat(100.0), at(0.8)));
        world.spawn((heat(100.0), at(30.0)));
        world.spawn((Heat::default(), at(1.0)));
        let key = table.to_bits();
        let show = |world: &mut World, time: f32| {
            let fires = heat_volumes(world, Vec3::ZERO, time);
            assert!(fires.len() <= 2, "{fires:?}");
            fires.into_iter().find(|v| v.key == key)
        };
        let fire = show(&mut world, 1.0).unwrap();
        assert_eq!(fire.params.heat_kw, 400.0);
        assert!((fire.position.x - 0.2).abs() < 1e-3 && fire.position.y > 0.76);
        // Un feu qui faiblit garde sa zone, même quand un voisin prend plus fort que lui.
        world.entity_mut(table).insert(heat(60.0));
        let later = show(&mut world, 2.0).unwrap();
        assert!((later.params.heat_kw - 160.0).abs() < 0.01);
        assert_eq!(later.params.radius, fire.params.radius);
        assert_eq!(later.params.size, fire.params.size);
        // Tout s'éteint : la fumée reste un moment, puis disparaît.
        let mut query = world.query::<&mut Heat>();
        query.iter_mut(&mut world).for_each(|mut h| h.power = 0.0);
        assert_eq!(show(&mut world, 3.0).unwrap().params.duration, 3.0);
        assert_eq!(show(&mut world, 20.0).unwrap().params.duration, 3.0);
        assert!(show(&mut world, 40.0).is_none());
        // Mouillée et encore chaude, la table donne de la vapeur.
        world.get_mut::<Heat>(table).unwrap().steam = 0.005;
        let steam = show(&mut world, 41.0).unwrap().params;
        assert_eq!((steam.heat_kw, steam.smoke_rate), (0.0, 5.0));
    }

    #[test]
    fn colliders_stop_the_smoke_at_their_real_size() {
        let at = Vec3::new(1.0, 2.0, 3.0);
        let of = |json: &str, scale| {
            let shape: ColliderShape3d = serde_json::from_str(json).unwrap();
            let mut out = Vec::new();
            shape_obstacles(&shape, (at, Quat::IDENTITY), scale, &mut out);
            out
        };
        let unit = r#"{"box": {"half_extents": [0.5, 0.5, 0.5]}}"#;
        let wall = of(unit, Vec3::new(4.0, 3.0, 0.4));
        assert_eq!(wall[0].shape, ObstacleShape::Box(Vec3::new(2.0, 1.5, 0.2)));
        let barrel = of(
            r#"{"cylinder": {"half_height": 0.45, "radius": 0.3}}"#,
            Vec3::ONE,
        );
        assert!(barrel[0].distance(at) < -0.2 && barrel[0].distance(at + Vec3::X * 0.4) > 0.0);
        // Une chaise : deux morceaux, décalés à l'échelle.
        let chair = of(
            &format!(
                r#"{{"compound": {{"parts": [{{"shape": {unit}}}, {{"shape": {unit}, "offset": [0, 1, 0]}}]}}}}"#
            ),
            Vec3::splat(2.0),
        );
        assert_eq!(chair.len(), 2);
        assert_eq!(chair[1].center, at + Vec3::Y * 2.0);
    }
}
