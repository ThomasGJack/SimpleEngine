//! Corps mous : objets déformables calculés par éléments finis (matériau néo-hookéen de Rapier)
//! d'après le module d'Young, le coefficient de Poisson et la densité réels de leur matière.
//!
//! Les liquides agissent par leur pression sur la peau : poussée d'Archimède, écrasement en
//! profondeur et traînée viennent de la même intégrale.

use std::collections::BTreeMap;

use glam::{DVec3, Vec3};
use se_command::{EntityId, MatterLibrary};
use se_core::{Engine, FixedStep};
use se_detail::{Detail, Law, Need, Pool, Spec, SystemId, ZoneId, touch_error, with_detail};
use se_ecs::change_detection::Tick;
use se_ecs::entity::Entity;
use se_ecs::query::{QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{RealMaterial, Transform3d, local_origin};
use se_liquid::Basins;
use se_matter::{Library, Property};
use se_physics::convert::{exact, from_exact, from_v as g, single, v};
use se_physics::rapier3d::prelude as rp;
use se_physics::{ColliderShape3d, CollisionLayer, CollisionMask, Physics3d, Physics3dConfig};
use serde::Serialize;

use crate::components::{SoftBody, SoftShape};
use crate::soft_mesh::SoftMesh;
use crate::step::modified;

/// Matière prise quand un corps mou n'en a pas.
pub const DEFAULT_SOFT_MATTER: &str = "flexible_foam";
/// Au-delà (Pa), un objet ne se déforme plus à l'œil nu : c'est un solide ordinaire.
pub const STIFFEST: f32 = 1.0e9;
/// En dessous (Pa), il coule sous son poids.
const SOFTEST: f32 = 200.0;
/// Des tétraèdres simples se bloquent près de l'incompressible.
const POISSON_MAX: f32 = 0.45;
/// Part de la pression dynamique prise par chaque côté de l'objet : donne une traînée de 0,5
/// pour une boule et de 1 pour un cube.
const SIDE_DRAG: f32 = 0.5;
/// Masse d'eau entraînée, en part du volume plongé.
const ADDED_MASS: f32 = 0.5;
/// Sous cette vitesse (m/s), un corps mou dans l'eau peut s'endormir.
const STILL: f32 = 0.01;
const ABYSS: f32 = -2000.0;

/// Nom du système dans le socle du détail variable.
pub const DETAIL_NAME: &str = "soft_bodies";
/// Déformation (ou rotation, en radians) qu'une cellule peut prendre avant d'être recalculée, du
/// niveau le plus grossier au calcul complet. En dessous, sa force suit sa tangente. L'avant-dernier
/// est celui d'office : au double, un bloc posé sur un autre finit en moyenne 10 mm trop loin.
const SLACK: [f32; 6] = [0.25, 0.12, 0.06, 0.03, 0.0075, 0.0];
/// Sous-pas ajoutés au plus pendant un choc, à chaque niveau : le rebond y perd en exactitude.
const IMPACT: [u8; 6] = [0, 1, 2, 4, 4, 4];
/// Travail de chaque niveau pendant un choc, relevé par `banc_corps_mous --double`.
const WORK: [f32; 6] = [1.0, 1.12, 1.2, 1.32, 1.6, 2.4];
/// Ce que coûte un corps qui touche quelque chose, en multiple du même corps en vol : posé ou qui
/// roule doucement, puis en plein choc.
const TOUCHING: [f32; 2] = [2.5, 4.3];
/// Part gardée d'un tick à l'autre : un corps qui rebondit ne rend pas son temps à chaque envol.
const CALMING: f32 = 0.85;
/// Écart de forme admis (m) : un cinquième de millimètre, qui laisse la place finale d'une balle dans
/// ce que vaut le calcul complet lui-même.
const TOUCH: f32 = 0.0002;
/// Temps d'une cellule éveillée par tick au niveau le plus grossier, sur la machine de référence
/// (ms).
const CELL_MS: f32 = 0.0008;

/// Grandeurs physiques d'un corps mou.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SoftMatter {
    /// Module d'Young (Pa).
    pub young: f32,
    /// Coefficient de Poisson.
    pub poisson: f32,
    /// Densité (kg/m³).
    pub density: f32,
}

impl SoftMatter {
    /// Grandeurs de `body` dans la matière `name`.
    ///
    /// # Errors
    /// Matière inconnue ou trop rigide, avec le remède.
    pub fn of(library: &Library, name: &str, body: &SoftBody) -> Result<Self, String> {
        let m = library.material(name).map_err(|e| e.to_string())?;
        let value = |p| m.value(p).map(|v| v as f32);
        let young = match body.young {
            Some(mpa) => mpa * 1e6,
            None => {
                value(Property::YoungModulus).ok_or_else(|| {
                    format!(
                        "« {name} » n'a pas de module d'Young connu : donner « young » (MPa ; \
                     gelée 0.01, mousse 0.5, caoutchouc 5)"
                    )
                })? * 1e9
            }
        } * body.strength.clamp(0.01, 1.0);
        if !young.is_finite() || young > STIFFEST {
            return Err(format!(
                "« {name} » est trop rigide pour se déformer à l'œil nu ({:.0} GPa) : choisir \
                 une matière souple (flexible_foam, rubber, silicone_rubber, neoprene, cork…), \
                 donner « young » (MPa), ou le rendre cassable avec destruction_object",
                young / 1e9
            ));
        }
        let poisson = body
            .poisson
            .or_else(|| value(Property::PoissonRatio))
            .unwrap_or(0.3);
        let density = body
            .density
            .or_else(|| value(Property::Density))
            .unwrap_or(100.0);
        Ok(Self {
            young: young.max(SOFTEST),
            poisson: poisson.clamp(0.0, POISSON_MAX),
            density: density.max(1.0),
        })
    }
}

/// Résistance au roulement d'un corps rond : à chaque tour, la zone écrasée rend moins qu'elle
/// n'a pris. Force `α (3/16) (a / R) N` pour une perte `α` (Greenwood, Minshall et Tabor, 1961),
/// avec `a` le rayon de contact de Hertz, `a³ = 3 N R (1 - ν²) / (4 E)`.
#[derive(Debug, Clone, Copy)]
struct Rolling {
    radius: f32,
    /// `3 R (1 - ν²) / (4 E)`.
    give: f32,
    /// `α × 3/16`.
    loss: f32,
}

impl Rolling {
    fn of(body: &SoftBody, matter: &SoftMatter, scale: Vec3) -> Option<Self> {
        let radius = match body.shape {
            ColliderShape3d::Sphere { radius } => radius * scale.abs().max_element(),
            ColliderShape3d::Capsule { radius, .. } | ColliderShape3d::Cylinder { radius, .. } => {
                radius * scale.x.abs().max(scale.z.abs())
            }
            _ => return None,
        };
        (radius > 0.0).then(|| Self {
            radius,
            give: 0.75 * radius * (1.0 - matter.poisson * matter.poisson) / matter.young,
            loss: body.damping.clamp(0.0, 1.0) * 3.0 / 16.0,
        })
    }

    /// Moment (N·m) qui freine le roulement sous la charge `load` (N).
    fn moment(&self, load: f32) -> f32 {
        let patch = (self.give * load).cbrt().min(self.radius);
        self.loss * patch * load
    }
}

struct Live {
    mesh: SoftMesh,
    handle: rp::SoftBodyHandle,
    /// Point du monde d'où les points sont mesurés.
    origin: DVec3,
    /// Volume déplacé et masse, pour l'eau.
    mass: f32,
    /// Ce qui freine un corps rond ; `None` pour une boîte, qui glisse ou bascule.
    rolling: Option<Rolling>,
    seen: [Tick; 4],
    /// Place dans le socle du détail variable.
    zone: Option<ZoneId>,
    /// Écart de forme (m) au niveau le plus grossier.
    gap: f32,
    /// Travail d'une cellule au dernier tick, un vol valant 1.
    effort: f32,
}

/// Cache des corps mous (ressource). Tout se reconstruit à partir de l'ECS.
#[derive(Resource, Default)]
pub struct Softs {
    live: BTreeMap<Entity, Live>,
    problems: BTreeMap<Entity, (Option<EntityId>, String)>,
    /// Zones du socle à rendre.
    left: Vec<ZoneId>,
}

impl Softs {
    /// Corps mous qui ne peuvent pas marcher, avec le remède.
    pub fn problems(&self) -> impl Iterator<Item = (Option<EntityId>, &str)> {
        self.problems.values().map(|(id, t)| (*id, t.as_str()))
    }

    /// Maillage au repos d'un corps mou.
    #[must_use]
    pub fn mesh(&self, entity: Entity) -> Option<&SoftMesh> {
        self.live.get(&entity).map(|l| &l.mesh)
    }

    /// Corps physique d'un corps mou.
    #[must_use]
    pub fn handle(&self, entity: Entity) -> Option<rp::SoftBodyHandle> {
        self.live.get(&entity).map(|l| l.handle)
    }

    /// Nombre de corps mous.
    #[must_use]
    pub fn len(&self) -> usize {
        self.live.len()
    }

    /// `true` s'il n'y en a aucun.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.live.is_empty()
    }
}

/// Installe les deux systèmes, autour de la physique.
pub(crate) fn install(engine: &mut Engine) {
    se_detail::install_detail(engine);
    // Dès maintenant : une limite se pose avant le premier objet mou.
    with_detail(&mut engine.world, |_, detail| joined(detail));
    engine.world.insert_resource(Softs::default());
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("soft_bodies", |world, _| {
            world.insert_resource(Softs::default());
            with_detail(world, |_, detail| {
                if let Some(system) = detail.find(DETAIL_NAME) {
                    detail.zones_mut(system).clear();
                }
            });
        });
    engine.add_fixed_systems(
        before_physics
            .after(se_liquid::liquid_step)
            .before(se_physics::physics3d_step),
    );
}

fn stamps(world: &World, entity: Entity) -> [Tick; 4] {
    [
        modified::<SoftBody>(world, entity),
        modified::<RealMaterial>(world, entity),
        modified::<SoftShape>(world, entity),
        modified::<Transform3d>(world, entity),
    ]
}

fn with_softs(world: &mut World, run: impl FnOnce(&mut World, &mut Physics3d, &mut Softs)) {
    world.resource_scope(|world, mut softs: Mut<Softs>| {
        if world.contains_resource::<Physics3d>() {
            world.resource_scope(|world, mut physics: Mut<Physics3d>| {
                run(world, &mut physics, &mut softs);
            });
        }
    });
}

/// Système exclusif : aligne les corps physiques sur les composants et applique les liquides.
pub fn before_physics(world: &mut World, any: &mut QueryState<Entity, With<SoftBody>>) {
    let entities: Vec<Entity> = any.query(world).iter().collect();
    if entities.is_empty()
        && world
            .get_resource::<Softs>()
            .is_none_or(|s| s.live.is_empty() && s.problems.is_empty())
    {
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    with_softs(world, |world, physics, softs| {
        sync(world, physics, softs, entities);
        share(world, physics, softs, dt);
        soak(world, physics, softs, dt, gravity);
        roll(physics, softs, dt, gravity);
    });
}

fn sync(world: &mut World, physics: &mut Physics3d, softs: &mut Softs, mut entities: Vec<Entity>) {
    entities.sort_unstable();
    let kept = |e: &Entity| entities.binary_search(e).is_ok();
    softs.problems.retain(|e, _| kept(e));
    let left = &mut softs.left;
    softs.live.retain(|e, live| {
        let keep = kept(e);
        if !keep {
            left.extend(live.zone);
            physics.remove_soft(live.handle);
        }
        keep
    });
    for entity in entities {
        let now = stamps(world, entity);
        let old = softs.live.get(&entity).map(|l| l.seen);
        if old == Some(now) {
            continue;
        }
        // Déplacé à la main sans toucher aux points : il repart au repos à sa nouvelle place.
        let fresh = old.is_some_and(|o| o[2] == now[2] && o != now);
        if let Some(live) = softs.live.remove(&entity) {
            softs.left.extend(live.zone);
            physics.remove_soft(live.handle);
        }
        softs.problems.remove(&entity);
        match build(world, physics, entity, fresh) {
            Ok(live) => {
                softs.live.insert(entity, live);
            }
            Err(text) => {
                let id = world.get::<EntityId>(entity).copied();
                softs.problems.insert(entity, (id, text));
            }
        }
    }
}

/// Plus grand côté d'un nuage de points.
fn extent(points: &[Vec3]) -> f32 {
    let (low, high) = points.iter().fold(
        (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)),
        |(low, high), p| (low.min(*p), high.max(*p)),
    );
    (high - low).max_element().max(0.0)
}

/// Fait entrer les corps mous dans le socle du détail variable.
fn joined(detail: &mut Detail) -> SystemId {
    detail.find(DETAIL_NAME).unwrap_or_else(|| {
        let coarse = SLACK[0] * SLACK[0];
        let law = Law::table(SLACK.iter().zip(WORK).map(|(s, w)| (s * s / coarse, w)));
        detail.join(
            Spec::new(DETAIL_NAME, "objets mous", Pool::Game, law)
                .group("physics")
                .eases("précision des forces")
                .reference(CELL_MS),
        )
    })
}

/// Donne à chaque corps mou le niveau que le partage lui accorde. Les besoins sont physiques :
/// l'écart de forme en mètres, le nombre de cellules éveillées.
fn share(world: &mut World, physics: &mut Physics3d, softs: &mut Softs, dt: f32) {
    with_detail(world, |_, detail| {
        let system = joined(detail);
        let zones = detail.zones_mut(system);
        for zone in softs.left.drain(..) {
            zones.remove(zone);
        }
        for live in softs.live.values_mut() {
            let zone = *live.zone.get_or_insert_with(|| zones.add());
            let body = physics.rapier_mut().soft_bodies.get(live.handle);
            let awake = body.is_some_and(|b| !b.is_sleeping());
            let effort = match body.filter(|_| awake) {
                None => 0.0,
                Some(b) if !b.is_touching() => 1.0,
                Some(b) => TOUCHING[usize::from(b.extra_substeps() > 0)],
            };
            live.effort = if awake {
                effort.max(live.effort * CALMING)
            } else {
                0.0
            };
            let need = Need {
                error: touch_error(live.gap, TOUCH),
                work: live.effort * live.mesh.cells.len() as f32,
            };
            zones.set(zone, need);
            if let Some(body) = body.filter(|_| awake || zones.placed(zone).is_none()) {
                let (mut low, mut high) = (DVec3::MAX, DVec3::MIN);
                for p in body.particle_positions() {
                    (low, high) = (low.min(from_exact(p)), high.max(from_exact(p)));
                }
                zones.place(zone, (low + high) * 0.5, ((high - low) * 0.5).as_vec3());
            }
        }
        detail.plan_system(system, dt);
        let zones = detail.zones(system);
        for live in softs.live.values() {
            let level = live
                .zone
                .map_or(SLACK.len() - 1, |z| usize::from(zones.level(z)));
            if let Some(body) = physics.rapier_mut().soft_bodies.get_mut(live.handle) {
                let level = level.min(SLACK.len() - 1);
                body.set_elastic_slack(SLACK[level].into());
                body.set_impact_substeps(IMPACT[level]);
            }
        }
    });
}

fn build(
    world: &mut World,
    physics: &mut Physics3d,
    entity: Entity,
    fresh: bool,
) -> Result<Live, String> {
    let body = world
        .get::<SoftBody>(entity)
        .cloned()
        .ok_or("composant « SoftBody » absent")?;
    let at = world
        .get::<Transform3d>(entity)
        .copied()
        .ok_or("il manque un « Transform3d » au corps mou")?;
    SoftMesh::accepts(&body.shape)?;
    let name = world
        .get::<RealMaterial>(entity)
        .map_or_else(|| DEFAULT_SOFT_MATTER.to_owned(), |m| m.material.clone());
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let matter = SoftMatter::of(&library, &name, &body)?;
    let mesh = SoftMesh::new(&body, at.scale);
    let origin = local_origin(at.position());
    let place = at.seen_from(origin).translation;
    let size = extent(&mesh.points);
    let turn = at.quat();
    let rest: Vec<Vec3> = mesh.points.iter().map(|p| place + turn * *p).collect();
    let loss = body.damping.clamp(0.0, 0.99);
    let material = rp::SoftBodyMaterial {
        young_modulus: matter.young.into(),
        poisson_ratio: matter.poisson.into(),
        // Énergie restante après une oscillation : exp(-4πζ).
        elastic_damping_ratio: f64::from(-(1.0 - loss).ln() / (4.0 * std::f32::consts::PI)),
        ..rp::SoftBodyMaterial::default()
    };
    let masses = mesh.masses(matter.density);
    let mass = masses.iter().sum();
    let mut builder =
        rp::SoftBodyBuilder::new(rest.iter().map(|p| v(*p) + exact(origin)).collect())
            .cells(mesh.cells.clone())
            .cell_model(rp::SoftBodyCellModel::NeoHookean)
            .solver(rp::SoftBodySolver::Fem)
            .material(material)
            .masses(masses.into_iter().map(f64::from).collect())
            .particle_radius((0.01 * mesh.finest()).clamp(0.0005, 0.002).into());
    if body.pinned {
        builder = builder.pinned_particles(mesh.base.iter().copied());
    }
    let surface = rp::ColliderBuilder::ball(1.0)
        .friction(body.friction.into())
        .collision_groups(CollisionMask::ALL.groups(CollisionLayer::Object));
    let handle = physics.insert_soft(entity, builder, surface);

    let shape = world.get::<SoftShape>(entity).filter(|_| !fresh).cloned();
    match shape.filter(|s| s.points.len() == rest.len()) {
        Some(s) => {
            if let Some(b) = physics.rapier_mut().soft_bodies.get_mut(handle) {
                for (i, p) in s.points.iter().enumerate() {
                    b.set_particle_position(i, v(*p) + exact(origin));
                    let speed = s.velocities.get(i).copied().unwrap_or(Vec3::ZERO);
                    b.set_particle_velocity(i, v(speed));
                }
            }
        }
        None => {
            world.entity_mut(entity).insert(SoftShape {
                points: rest,
                velocities: vec![Vec3::ZERO; mesh.points.len()],
                resting: false,
            });
        }
    }
    Ok(Live {
        mesh,
        handle,
        origin,
        mass,
        rolling: Rolling::of(&body, &matter, at.scale),
        seen: stamps(world, entity),
        zone: None,
        gap: 0.5 * SLACK[0] * SLACK[0] * size,
        effort: 0.0,
    })
}

/// Pression et traînée des liquides, triangle par triangle de la peau.
fn soak(world: &World, physics: &mut Physics3d, softs: &Softs, dt: f32, gravity: Vec3) {
    let Some(basins) = world.get_resource::<Basins>().filter(|b| !b.is_empty()) else {
        return;
    };
    for live in softs.live.values() {
        let Some(body) = physics.rapier_mut().soft_bodies.get_mut(live.handle) else {
            continue;
        };
        let c = g(body.center_of_mass());
        if body.is_sleeping() || !basins.near(c, live.mesh.points[0].length() * 2.0) {
            continue;
        }
        let n = body.num_particles();
        let origin = exact(live.origin);
        let near = |p: rp::Vector| g(p - origin);
        let world_at = |p: Vec3| g(v(p) + origin);
        // Place à la fin du tick : une poussée calculée sur la place passée ferait osciller
        // l'objet à la surface.
        let at: Vec<Vec3> = (0..n)
            .map(|i| near(body.particle_position(i)) + g(body.particle_velocity(i)) * dt)
            .collect();
        let pressure: Vec<f32> = at
            .iter()
            .map(|p| basins.pressure(world_at(*p), -gravity.y).unwrap_or(0.0))
            .collect();
        let mut force = vec![Vec3::ZERO; n];
        let mut drag = vec![(Vec3::ZERO, 0.0_f32); n];
        for t in &live.mesh.surface {
            let i = t.map(|i| i as usize);
            let normal = (at[i[1]] - at[i[0]]).cross(at[i[2]] - at[i[0]]) * 0.5;
            let p = i.map(|i| pressure[i]);
            let total = p[0] + p[1] + p[2];
            if total <= 0.0 {
                continue;
            }
            let area = normal.length();
            let middle = (at[i[0]] + at[i[1]] + at[i[2]]) / 3.0;
            let wet = p.iter().filter(|p| **p > 0.0).count() as f32 / 3.0;
            let (density, _, current) =
                basins
                    .at(world_at(middle))
                    .unwrap_or((0.0, 0.0, Vec3::ZERO));
            for (k, i) in i.into_iter().enumerate() {
                // Intégrale exacte d'une pression qui varie linéairement sur le triangle.
                force[i] -= normal * (total + p[k]) / 12.0;
                let unit = normal / area.max(1e-9);
                let speed = (g(body.particle_velocity(i)) - current).dot(unit);
                let rate = 0.5 * density * SIDE_DRAG * area * wet / 3.0 * speed.abs();
                drag[i].0 += unit * speed * rate;
                drag[i].1 += rate;
            }
        }
        let lift: Vec3 = force.iter().sum();
        if lift == Vec3::ZERO {
            continue;
        }
        // Masse d'eau entraînée : elle freine le mouvement sans changer l'équilibre.
        let water = ADDED_MASS * lift.length() / gravity.length().max(1e-3);
        let share = live.mass / (live.mass + water);
        let slowed = (lift + gravity * live.mass) * (share - 1.0) / live.mass;
        let moving = (0..n).any(|i| g(body.particle_velocity(i)).length() > STILL);
        for i in 0..n {
            let m = single(body.particles()[i].mass());
            if m <= 0.0 {
                continue;
            }
            let (pull, rate) = drag[i];
            // Traînée implicite : elle ne peut pas inverser la vitesse.
            let pull = pull * share / (1.0 + rate * dt * share / m);
            body.add_particle_force(i, v(force[i] + slowed * m - pull), moving);
        }
    }
}

/// Freine le roulement des corps ronds posés, autour de leur point de contact : la vitesse de
/// roulement et la rotation baissent ensemble, sans faire glisser.
fn roll(physics: &mut Physics3d, softs: &Softs, dt: f32, gravity: Vec3) {
    let up = -gravity.normalize_or_zero();
    let step = single(physics.rapier().integration_parameters.dt).max(1e-4);
    for live in softs.live.values() {
        let Some(rolling) = live.rolling else {
            continue;
        };
        let Some(body) = physics.rapier_mut().soft_bodies.get_mut(live.handle) else {
            continue;
        };
        let load = single(body.contact_load()) / step;
        if body.is_sleeping() || load <= 0.0 {
            continue;
        }
        let center = body.center_of_mass();
        let foot = -up * rolling.radius;
        // Moment cinétique et inertie autour du point de contact.
        let (mut momentum, mut inertia) = (Vec3::ZERO, [Vec3::ZERO; 3]);
        for i in 0..body.num_particles() {
            let m = single(body.particles()[i].mass());
            let arm = g(body.particle_position(i) - center) - foot;
            momentum += m * arm.cross(g(body.particle_velocity(i)));
            for (row, axis) in inertia.iter_mut().zip([Vec3::X, Vec3::Y, Vec3::Z]) {
                *row += m * (axis * arm.length_squared() - arm * arm.dot(axis));
            }
        }
        let inertia = glam::Mat3::from_cols(inertia[0], inertia[1], inertia[2]);
        let spin = inertia.inverse() * momentum;
        let turn = spin - up * spin.dot(up);
        let rate = turn.length();
        if !rate.is_finite() || rate < 1e-6 {
            continue;
        }
        let axis = turn / rate;
        let lost = (rolling.moment(load) * dt / axis.dot(inertia * axis)).min(rate);
        for i in 0..body.num_particles() {
            let m = single(body.particles()[i].mass());
            let arm = g(body.particle_position(i) - center) - foot;
            // Une force et non une vitesse imposée : elle laisse le corps s'endormir.
            body.add_particle_force(i, v((axis * lost).cross(arm) * (-m / dt)), false);
        }
    }
}

/// Système exclusif : recopie les points dans l'ECS.
pub fn after_physics(world: &mut World) {
    if world.get_resource::<Softs>().is_none_or(Softs::is_empty) {
        return;
    }
    with_softs(world, |world, physics, softs| {
        for (entity, live) in &mut softs.live {
            let Some(body) = physics.rapier_mut().soft_bodies.get_mut(live.handle) else {
                continue;
            };
            body.reset_forces(false);
            let resting = body.is_sleeping();
            let Some(mut shape) = world.get_mut::<SoftShape>(*entity) else {
                continue;
            };
            if resting && shape.resting {
                continue;
            }
            shape.resting = resting;
            let center = from_exact(body.center_of_mass());
            if center.is_finite() {
                live.origin = local_origin(center);
            }
            let origin = exact(live.origin);
            shape.points.clear();
            shape
                .points
                .extend(body.particle_positions().map(|p| g(p - origin)));
            shape.velocities.clear();
            shape.velocities.extend(body.particle_velocities().map(g));
            if !center.is_finite() || center.y < f64::from(ABYSS) {
                // Sorti du monde : il ne bouge plus.
                body.set_enabled(false);
                shape.resting = true;
            } else if let Some(mut t) = world.get_mut::<Transform3d>(*entity) {
                t.set_position(center);
            }
            live.seen = stamps(world, *entity);
        }
    });
}
