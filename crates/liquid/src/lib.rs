//! Liquides réels en mouvement (phase 153) : flottaison, traînée, cuves et objets mouillés.
//!
//! Rien n'est réglé à la main : la poussée vient de la densité du liquide et du volume
//! réellement immergé, la traînée et l'écoulement de sa viscosité (données de `se_matter`).
//!
//! Le système tourne **avant** la physique 3D et lui donne des forces ([`ExternalForce3d`]) :
//! contacts, joints et sommeil restent à `rapier3d`. L'état vit dans l'ECS ([`se_ecs::Water`],
//! [`se_ecs::LiquidTank`], [`se_ecs::WetFilm`]) ; [`LiquidReport`] ne sert qu'à l'observer.
//!
//! Limites : la surface est plane (les vagues affichées ne portent pas les objets, phase 161),
//! les liquides d'une cuve se superposent sans se mélanger, et la tension de surface ne retient
//! pas les gouttes à la sortie d'un tube.

mod authoring;
mod body;
mod geometry;
mod tank;
mod wetting;

use std::collections::BTreeMap;

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Or, QueryState, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;
use glam::{Quat, Vec3};
use se_core::{Engine, FixedStep};
use se_ecs::{ComponentRegistry, EntityId, LiquidTank, Transform3d, Water, WetFilm};
use se_matter::{Fluid, Library, PipeFlow};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, ExternalForce3d, Physics3dConfig, Polyhedron,
    RigidBody3d,
};
use serde::Serialize;

pub use authoring::{
    OutletRequest, Plan, Pour, SurfaceRequest, TankRequest, describe_optics, describe_state,
    surface_command, tank_command,
};
pub use body::{Immersion, LiquidSlice, apply_liquid};
pub use geometry::{Cut, Solid};
pub use tank::{TankChange, step_tank};

/// Vitesses (m/s, rad/s) sous lesquelles un objet plongé est immobile.
const STILL: (f32, f32) = (0.002, 0.005);

/// Objet touché par un liquide au dernier tick.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct WetBody {
    /// Objet.
    pub id: Option<EntityId>,
    /// Étendue d'eau ou cuve.
    pub inside: Option<EntityId>,
    /// Part du volume sous la surface, de 0 à 1.
    pub submerged: f32,
    /// Densité de l'objet (kg/m³).
    pub density: f32,
    /// Poussée d'Archimède (N).
    pub buoyancy: f32,
    /// Vitesse (m/s).
    pub speed: f32,
}

/// Écoulement d'une cuve au dernier tick.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TankFlow {
    /// Cuve.
    pub id: Option<EntityId>,
    /// Liquide qui sort.
    pub liquid: String,
    /// Écoulement dans le tube.
    pub flow: PipeFlow,
}

/// Ressource d'observation, refaite à chaque tick.
#[derive(Resource, Debug, Clone, Default, PartialEq, Serialize)]
pub struct LiquidReport {
    /// Objets au contact d'un liquide.
    pub bodies: Vec<WetBody>,
    /// Cuves qui coulent.
    pub flows: Vec<TankFlow>,
    /// Liquides demandés mais introuvables, avec le remède.
    pub problems: Vec<String>,
}

/// Bibliothèque et fluides déjà lus, plus le registre pour changer la matière d'un objet.
#[derive(Resource, Default)]
struct Cache {
    registry: ComponentRegistry,
    library: Option<Library>,
    fluids: BTreeMap<String, Result<Fluid, String>>,
    shapes: Shapes,
}

/// Solides déjà calculés des formes sans formule directe : refaits si la forme ou l'échelle
/// change.
type Shapes = BTreeMap<Entity, (ColliderShape3d, Vec3, Option<Polyhedron>)>;

impl Cache {
    fn refresh(&mut self, world: &World) {
        let changed = world
            .get_resource_ref::<se_command::MatterLibrary>()
            .is_some_and(|l| bevy_ecs::change_detection::DetectChanges::is_changed(&l));
        if self.library.is_none() || changed {
            self.fluids.clear();
            self.library = se_command::MatterLibrary::of(world).ok();
        }
    }

    fn fluid(&mut self, name: &str) -> Result<Fluid, String> {
        if let Some(known) = self.fluids.get(name) {
            return known.clone();
        }
        let found = self
            .library
            .as_ref()
            .ok_or_else(|| "bibliothèque de matériaux illisible".to_owned())
            .and_then(|l| l.fluid(name).map_err(|e| e.to_string()));
        self.fluids.insert(name.to_owned(), found.clone());
        found
    }
}

/// Une étendue d'eau ou une cuve, prête pour le calcul.
struct Basin {
    id: Option<EntityId>,
    center: Vec3,
    half: [f32; 2],
    bottom: f32,
    /// Hauteur maximale où un objet est encore « dans » ce bassin.
    top: f32,
    tank: bool,
    /// Du fond vers la surface : (haut de la couche, nom du liquide, fluide).
    layers: Vec<(f32, Fluid)>,
    current: Vec3,
}

/// Liquides de la scène au dernier tick, pour les corps qui ne sont pas des entités simples
/// (débris, corps mous).
#[derive(Resource, Default)]
pub struct Basins(Vec<Basin>);

/// Liquide trouvé à un endroit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pool<'a> {
    /// Rang du bassin : deux points du même bassin baignent dans la même eau.
    pub index: usize,
    /// Identifiant du liquide.
    pub liquid: &'a str,
    /// Étendue d'eau posée sur le sol ; `false` : cuve, isolée de la terre.
    pub earthed: bool,
}

/// Ce qu'un liquide fait à un solide.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Push {
    /// Force au centre de masse (N), poids exclu.
    pub force: Vec3,
    /// Couple (N·m).
    pub torque: Vec3,
    /// Le corps bouge encore : à garder éveillé.
    pub settling: bool,
    /// Part du volume plongée (0 à 1).
    pub submerged: f32,
}

impl Basins {
    /// `true` s'il n'y a aucun liquide.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// `true` si `p` peut toucher un liquide (à `margin` mètres près).
    #[must_use]
    pub fn near(&self, p: Vec3, margin: f32) -> bool {
        self.0
            .iter()
            .any(|b| b.holds(p) && b.layers.last().is_some_and(|(top, _)| p.y - margin <= *top))
    }

    /// Poussée et traînée sur un solide de masse `mass`, `None` hors de l'eau.
    #[must_use]
    pub fn push(
        &self,
        solid: &Solid,
        mass: f32,
        (velocity, spin): (Vec3, Vec3),
        gravity: Vec3,
        dt: f32,
    ) -> Option<Push> {
        let basin = self.0.iter().find(|b| b.holds(solid.center))?;
        let slices = slices(solid, basin);
        if slices.is_empty() {
            return None;
        }
        let body = RigidBody3d {
            velocity,
            angular_velocity: spin,
            ..RigidBody3d::new(BodyKind::Dynamic)
        };
        let submerged: f32 = slices.iter().map(|s| s.cut.volume).sum();
        let (force, torque) = apply_liquid(
            &body,
            &Immersion {
                solid,
                mass,
                slices: &slices,
                current: basin.current,
                gravity,
            },
            dt,
        );
        Some(Push {
            force,
            torque,
            settling: velocity.length() > STILL.0
                || spin.length() > STILL.1
                || basin.current != Vec3::ZERO,
            submerged: (submerged / solid.volume).min(1.0),
        })
    }

    /// Pression du liquide au point `p` (Pa), au-dessus de celle de l'air : le poids de la
    /// colonne au-dessus, couche par couche. `None` hors du liquide.
    #[must_use]
    pub fn pressure(&self, p: Vec3, gravity: f32) -> Option<f32> {
        let basin = self.0.iter().find(|b| b.holds(p))?;
        let mut from = p.y;
        let mut total = 0.0;
        for (top, fluid) in &basin.layers {
            if *top > from {
                total += (top - from) * fluid.density as f32;
                from = *top;
            }
        }
        (total > 0.0).then_some(total * gravity)
    }

    /// Bassin et liquide au point `p`, pour l'électricité (phase 155).
    #[must_use]
    pub fn pool(&self, p: Vec3) -> Option<Pool<'_>> {
        let index = self.0.iter().position(|b| b.holds(p))?;
        let basin = &self.0[index];
        let (_, fluid) = basin.layers.iter().find(|(top, _)| p.y <= *top)?;
        Some(Pool {
            index,
            liquid: &fluid.id,
            earthed: !basin.tank,
        })
    }

    /// Liquide au point `p` : densité (kg/m³), viscosité (Pa·s) et courant (m/s).
    #[must_use]
    pub fn at(&self, p: Vec3) -> Option<(f32, f32, Vec3)> {
        let basin = self.0.iter().find(|b| b.holds(p))?;
        let (_, fluid) = basin.layers.iter().find(|(top, _)| p.y <= *top)?;
        Some((
            fluid.density as f32,
            fluid.viscosity.value as f32,
            basin.current,
        ))
    }
}

impl Basin {
    fn holds(&self, p: Vec3) -> bool {
        (p.x - self.center.x).abs() <= self.half[0]
            && (p.z - self.center.z).abs() <= self.half[1]
            && p.y >= self.bottom
            && p.y <= self.top
    }
}

/// Poids du liquide au-dessus d'un point.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LiquidDepth {
    /// Liquide autour du point.
    pub liquid: String,
    /// Profondeur sous la surface (m).
    pub depth: f32,
    /// Pression due au liquide seul (Pa), sans l'air du dessus.
    pub pressure: f64,
    /// Hauteur de la surface (m).
    pub surface: f32,
}

/// Pression du liquide en `point`, dans une cuve ou une étendue ; `None` : à l'air.
pub fn liquid_depth(world: &mut World, point: Vec3) -> Option<LiquidDepth> {
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    cache.refresh(world);
    let mut basins = Vec::new();
    collect_basins(world, &mut cache, &mut basins, &mut LiquidReport::default());
    world.insert_resource(cache);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity)
        .y
        .abs();
    let basin = basins.iter().find(|b| b.holds(point))?;
    let mut around = None;
    let mut pressure = 0.0;
    let mut bottom = basin.bottom;
    for (top, fluid) in &basin.layers {
        let above = top - point.y.max(bottom);
        if above > 0.0 {
            around.get_or_insert_with(|| fluid.id.clone());
            pressure += fluid.density * f64::from(above * gravity);
        }
        bottom = *top;
    }
    let surface = basin.layers.last()?.0;
    Some(LiquidDepth {
        liquid: around?,
        depth: surface - point.y,
        pressure,
        surface,
    })
}

/// Installe la simulation des liquides. À appeler juste avant
/// `se_physics::add_physics3d_systems`, une fois les composants du jeu enregistrés.
pub fn install_liquids(engine: &mut Engine) {
    engine.world.insert_resource(Cache {
        registry: engine.registry.clone(),
        ..Cache::default()
    });
    engine.world.insert_resource(LiquidReport::default());
    engine.world.insert_resource(Basins::default());
    engine.add_fixed_systems(liquid_step.before(se_physics::physics3d_step));
}

/// Ce qui demande un calcul : un liquide ou un objet mouillé.
type AnyLiquid = Or<(With<Water>, With<LiquidTank>, With<WetFilm>)>;

/// Système exclusif : un pas de tous les liquides. Un monde sans liquide ne coûte rien.
pub fn liquid_step(world: &mut World, any: &mut QueryState<(), AnyLiquid>) {
    if any.query(world).is_empty() {
        clear_basins(world);
        clear_report(world);
        return;
    }
    let mut waters = world.query::<(Entity, &Water, &Transform3d)>();
    let mut tanks = world.query::<(Entity, &LiquidTank, &Transform3d)>();
    if waters.iter(world).next().is_none() && tanks.iter(world).next().is_none() {
        wetting::dry(world);
        clear_basins(world);
        clear_report(world);
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let mut report = LiquidReport::default();
    let mut cache = world.remove_resource::<Cache>().unwrap_or_default();
    cache.refresh(world);

    let bodies = collect_bodies(world, &mut cache.shapes);
    let mut basins: Vec<Basin> = Vec::new();
    tank::step_all(world, &mut cache, &bodies, dt, -gravity.y, &mut report);
    collect_basins(world, &mut cache, &mut basins, &mut report);
    let touched = push_bodies(world, &bodies, &basins, dt, gravity, &mut report);
    wetting::soak(world, &cache, &touched);
    report.problems.sort();
    report.problems.dedup();
    world.insert_resource(cache);
    world.insert_resource(Basins(basins));
    wetting::dry(world);
    if world.get_resource::<LiquidReport>() != Some(&report) {
        world.insert_resource(report);
    }
}

fn clear_basins(world: &mut World) {
    if let Some(mut basins) = world.get_resource_mut::<Basins>()
        && !basins.0.is_empty()
    {
        basins.0.clear();
    }
}

fn clear_report(world: &mut World) {
    if world
        .get_resource::<LiquidReport>()
        .is_some_and(|r| *r != LiquidReport::default())
    {
        world.insert_resource(LiquidReport::default());
    }
}

/// Corps susceptible d'être plongé.
struct Candidate {
    entity: Entity,
    id: Option<EntityId>,
    solid: Solid,
    density: f32,
    dynamic: bool,
}

/// Solide du corps, ou `None` si sa forme n'a pas de volume.
fn solid_of(
    shapes: &mut Shapes,
    entity: Entity,
    collider: &Collider3d,
    t: &Transform3d,
) -> Option<Solid> {
    let turn = rotation(t);
    let at = t.translation + turn * (collider.offset * t.scale);
    if let Some(solid) = Solid::new(&collider.shape, at, turn, t.scale) {
        return Some(solid);
    }
    let fresh = shapes
        .get(&entity)
        .is_some_and(|(shape, scale, _)| *shape == collider.shape && *scale == t.scale);
    if !fresh {
        let body = collider.shape.polyhedron(t.scale);
        shapes.insert(entity, (collider.shape.clone(), t.scale, body));
    }
    let body = shapes.get(&entity)?.2.as_ref()?;
    let round = matches!(collider.shape, ColliderShape3d::Cylinder { .. });
    Solid::from_polyhedron(body, at, turn, round)
}

fn collect_bodies(world: &mut World, shapes: &mut Shapes) -> Vec<Candidate> {
    shapes.retain(|e, _| world.get::<Collider3d>(*e).is_some());
    let mut query = world.query::<(
        Entity,
        Option<&EntityId>,
        &RigidBody3d,
        &Collider3d,
        &Transform3d,
    )>();
    let mut bodies: Vec<Candidate> = query
        .iter(world)
        .filter(|(_, _, _, c, t)| !c.sensor && t.translation.is_finite() && c.density > 0.0)
        .filter_map(|(entity, id, body, collider, t)| {
            Some(Candidate {
                entity,
                id: id.copied(),
                solid: solid_of(shapes, entity, collider, t)?,
                density: collider.density,
                dynamic: body.kind == BodyKind::Dynamic,
            })
        })
        .collect();
    // Ordre stable : le même monde donne le même résultat.
    bodies.sort_by_key(|b| (b.id.map_or(u64::MAX, |i| i.0), b.entity));
    bodies
}

fn rotation(t: &Transform3d) -> Quat {
    t.quat()
}

fn collect_basins(
    world: &mut World,
    cache: &mut Cache,
    basins: &mut Vec<Basin>,
    report: &mut LiquidReport,
) {
    let mut tanks = world.query::<(Entity, Option<&EntityId>, &LiquidTank, &Transform3d)>();
    for (_, id, tank, t) in tanks.iter(world) {
        let layers = tank
            .tops()
            .into_iter()
            .zip(&tank.layers)
            .filter_map(|(top, layer)| match cache.fluid(&layer.liquid) {
                Ok(fluid) => Some((t.translation.y + top, fluid)),
                Err(e) => {
                    report.problems.push(e);
                    None
                }
            })
            .collect();
        basins.push(Basin {
            id: id.copied(),
            center: t.translation,
            half: [tank.size[0] / 2.0, tank.size[2] / 2.0],
            bottom: t.translation.y,
            top: t.translation.y + tank.size[1],
            tank: true,
            layers,
            current: Vec3::ZERO,
        });
    }
    let mut waters = world.query::<(Option<&EntityId>, &Water, &Transform3d)>();
    for (id, water, t) in waters.iter(world) {
        match cache.fluid(&water.liquid) {
            Ok(fluid) => basins.push(Basin {
                id: id.copied(),
                center: t.translation,
                half: [water.size[0] / 2.0, water.size[1] / 2.0],
                bottom: t.translation.y - water.depth.max(0.0),
                top: f32::MAX,
                tank: false,
                layers: vec![(t.translation.y, fluid)],
                current: Vec3::new(water.flow[0], 0.0, water.flow[1]),
            }),
            Err(e) => report.problems.push(e),
        }
    }
    // Une cuve posée dans un lac garde son contenu ; entre deux lacs, le plus haut l'emporte.
    basins.sort_by(|a, b| {
        b.tank
            .cmp(&a.tank)
            .then(b.center.y.total_cmp(&a.center.y))
            .then(a.id.cmp(&b.id))
    });
}

fn push_bodies(
    world: &mut World,
    bodies: &[Candidate],
    basins: &[Basin],
    dt: f32,
    gravity: Vec3,
    report: &mut LiquidReport,
) -> Vec<(Entity, String)> {
    let mut touched = Vec::new();
    let mut pushed = Vec::new();
    for body in bodies {
        let center = body.solid.center;
        let Some(basin) = basins.iter().find(|b| b.holds(center)) else {
            continue;
        };
        let slices = slices(&body.solid, basin);
        let Some(outer) = slices.last() else {
            continue;
        };
        touched.push((body.entity, outer.fluid.id.clone()));
        let submerged: f32 = slices.iter().map(|s| s.cut.volume).sum();
        let Some(rigid) = world.get::<RigidBody3d>(body.entity).copied() else {
            continue;
        };
        let state = WetBody {
            id: body.id,
            inside: basin.id,
            submerged: (submerged / body.solid.volume).min(1.0),
            density: body.density,
            buoyancy: slices
                .iter()
                .map(|s| s.fluid.density as f32 * s.cut.volume * gravity.y.abs())
                .sum(),
            speed: rigid.velocity.length(),
        };
        if body.dynamic {
            let immersion = Immersion {
                solid: &body.solid,
                mass: body.density * body.solid.volume,
                slices: &slices,
                current: basin.current,
                gravity,
            };
            let (force, torque) = apply_liquid(&rigid, &immersion, dt);
            let settling = rigid.velocity.length() > STILL.0
                || rigid.angular_velocity.length() > STILL.1
                || basin.current != Vec3::ZERO;
            pushed.push((body.entity, force, torque, settling));
        }
        report.bodies.push(state);
    }
    apply_forces(world, &pushed);
    touched
}

/// Ajoute la poussée du liquide à chaque corps plongé. La physique consomme les forces à chaque
/// pas : un corps sorti de l'eau n'a rien à perdre, et celles du vent restent.
fn apply_forces(world: &mut World, pushed: &[(Entity, Vec3, Vec3, bool)]) {
    for (entity, force, torque, settling) in pushed {
        let Ok(mut entity) = world.get_entity_mut(*entity) else {
            continue;
        };
        if !entity.contains::<ExternalForce3d>() {
            entity.insert(ExternalForce3d::default());
        }
        if let Some(mut external) = entity.get_mut::<ExternalForce3d>() {
            external.add(*force, *torque);
            external.settling |= *settling;
        }
    }
}

/// Part de l'objet dans chaque couche.
fn slices<'a>(solid: &Solid, basin: &'a Basin) -> Vec<LiquidSlice<'a>> {
    let mut lower = Cut::default();
    let mut out = Vec::with_capacity(basin.layers.len());
    for (top, fluid) in &basin.layers {
        let cut = solid.below(*top);
        let slice = cut.minus(lower);
        lower = cut;
        if slice.volume > 1e-6 * solid.volume {
            out.push(LiquidSlice {
                fluid,
                cut: slice,
                surface: *top,
            });
        }
    }
    out
}
