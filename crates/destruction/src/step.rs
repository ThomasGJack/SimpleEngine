//! Casse en jeu : avant la physique, les chocs du tick ; après, les charges posées et l'état des
//! morceaux.
//!
//! Un choc est vu **avant** le pas de physique : l'objet est déjà en morceaux quand le corps
//! l'atteint, et c'est le solveur qui partage la quantité de mouvement entre eux. Il n'y a donc
//! aucune vitesse inventée.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use glam::{DVec3, Quat, Vec3};
use se_audio::contact::{BodySpec, Broken, Burst, Outline, SoundParts, Support, WorldSounds};
use se_command::{EntityId, MatterLibrary, Signal, Signals};
use se_core::{Engine, FixedStep};
use se_ecs::change_detection::{DetectChanges, DetectChangesMut, Tick};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{Heat, Material3d, Model3d, RealMaterial, Transform3d, local_origin};
use se_liquid::{Basins, Solid};
use se_matter::{Library, Property};
use se_physics::convert::{from_exact, from_q, from_v, pose_at, pose_of, single, v};
use se_physics::rapier3d::parry::query::ShapeCastOptions;
use se_physics::rapier3d::prelude as rp;
use se_physics::{
    BodyKind, BulletImpacts, Collider3d, ColliderShape3d, CollisionLayer, CollisionMask,
    KinematicMass, Physics3d, Physics3dConfig, RigidBody3d,
};
use serde::Serialize;

use crate::burden::Burden;
use crate::components::{
    Anchors, Breakable, CrackKind, CrackLook, Cut, DestructionSettings, Fissure, Fissures,
    LooseShard, Rubble, RubbleShards, StructurePart,
};
use crate::fissure::Growth;
use crate::geometry::Convex;
use crate::lab::{dice, fatigue};
use crate::pattern::{Pattern, Shard, half_extents, thinnest};
use crate::strength::{Blow, Brittle, DEFAULT_YOUNG, Failure, Impact, Resistance};

/// Sous cette vitesse d'approche (m/s), c'est une charge posée, pas un choc.
const TOUCH: f32 = 0.5;
/// Un morceau détaché est un peu plus petit que son logement : il en sort sans coincer.
const SHRINK: f32 = 0.985;
/// Un corps cinématique (véhicule) s'arrête lui-même devant un mur : la casse regarde plus
/// loin que son contrôle de collision.
const LOOKAHEAD_TICKS: f32 = 2.5;
/// Au-delà (m/s), un corps cinématique a été téléporté.
const TELEPORT: f32 = 250.0;
/// Ticks de suite au-dessus de la charge de rupture avant de céder : une impulsion isolée du
/// solveur ne casse rien.
const OVERLOAD_TICKS: u8 = 3;
/// Un morceau est au repos s'il reste à moins de 6 mm de la même place, bords compris…
const STAY: f32 = 0.006;
/// … pendant ce nombre de ticks, doublé pour un gros morceau, qui bascule plus lentement.
const STAY_TICKS: u8 = 10;
/// Dans un tas, un morceau pincé peut ramper sans fin de quelques centimètres : le calcul n'a pas
/// le frottement d'un vrai angle qui mord. Plus il remue longtemps sans tomber (ticks), plus la
/// place où il compte pour posé s'élargit, jusqu'à ce nombre de fois [`STAY`].
const CREEP: (f32, f32) = (20.0, 8.0);
/// Un appui qui bouge de plus de 1 cm ou de 5° libère ce qu'il portait.
const SUPPORT: (f32, f32) = (0.01, 0.999);
/// … sauf s'il le touche encore et n'a fait que ramper : moins de 5 cm et de 10°. Sans cela, un
/// seul éclat qui tremble remet tout son tas en mouvement, de proche en proche.
const SLIDE: (f32, f32) = (0.05, 0.996);
/// Un morceau calé qui tremble sans quitter cette place ([`SLIDE`]) pendant ce nombre de ticks ne
/// va nulle part : le calcul le renvoie d'un appui à l'autre, un vrai gravat serait arrêté.
const WEDGED: u16 = 60;
/// Un morceau enfoncé de plus que cela (m) dans un voisin n'est pas figé là, ou repart : figé, il
/// le presserait comme un coin, de bien plus que son poids.
const SUNK: f64 = 0.01;
/// Un morceau tombé si bas a quitté la scène.
const ABYSS: f32 = -2000.0;
/// Un morceau plus loin que cela de son objet (m) disparaît : le réseau ne décrit pas plus loin.
const FAR: f32 = 127.0;
/// Morceaux d'un mur soufflé avec beaucoup d'autres, au moins.
const FEWEST: usize = 16;
/// Vitesse (m/s) sous laquelle l'air ne freine plus un morceau.
const BREEZE: f32 = 1.0;
/// Au-delà de cette vitesse (m/s), un projectile traverse une vitre avant qu'elle bouge.
const SHOT: f32 = 100.0;
/// Cassures gardées pour les outils.
const HISTORY: usize = 32;

/// Une cassure, telle que les outils la montrent.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BreakReport {
    /// Objet.
    pub id: Option<EntityId>,
    /// Ce qui l'a frappé.
    pub by: Option<EntityId>,
    /// `impact`, `load`, ou ce qui a cédé dans une structure : `bending`, `tension`,
    /// `compression`, `shear`, `buckling`, `bent` (plié sans rompre), `lost_support`.
    pub cause: &'static str,
    /// Point (monde).
    pub point: Vec3,
    /// Force atteinte (N).
    pub force: f32,
    /// Vitesse d'approche (m/s).
    pub speed: f32,
    /// Énergie du choc (J).
    pub energy: f32,
    /// Énergie prise à ce qui frappe (J).
    pub absorbed: f32,
    /// Énergie dépensée à ouvrir les fissures (J).
    pub cracks: f32,
    /// Morceaux de l'objet.
    pub pieces: usize,
    /// Morceaux détachés par ce choc.
    pub detached: usize,
}

/// Compteurs de la scène.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct RuinStats {
    /// Objets brisés.
    pub rubbles: usize,
    /// Morceaux encore en place.
    pub held: usize,
    /// Morceaux détachés.
    pub loose: usize,
    /// Dont en mouvement.
    pub moving: usize,
    /// Morceaux retirés par le budget.
    pub removed: usize,
}

/// Repos d'un morceau détaché.
///
/// Des plaques de quelques millimètres empilées oscillent dans le solveur, sur place et de
/// moins d'un dixième de millimètre, à une vitesse qui les empêcherait de s'endormir. C'est
/// donc leur déplacement qui dit si elles bougent ; au repos, elles deviennent fixes jusqu'à
/// ce qu'un choc ou la perte d'un appui les libère.
#[derive(Clone, Default)]
struct Rest {
    place: DVec3,
    turn: Quat,
    ticks: u8,
    /// Ticks de suite passés à remuer lentement, sans tomber. Voir [`CREEP`].
    slow: u16,
    /// Pose et ticks passés sans s'en éloigner de plus de [`SLIDE`]. Voir [`WEDGED`].
    around: (DVec3, Quat, u16),
    /// Appuis au moment où le morceau s'est figé, avec leur place.
    supports: Option<Vec<(rp::ColliderHandle, DVec3, Quat)>>,
    /// Déjà posé quand l'état a été remis (partie reprise, annulation) : figé là où il est, ses
    /// appuis sont cherchés après le premier pas de calcul.
    laid: bool,
}

/// Formes de collision d'un morceau : en place, puis détaché (un peu plus petit). `None` pour un
/// éclat trop mince pour avoir un volume.
struct Hulls {
    held: Option<rp::SharedShape>,
    /// Avec sa masse pour une densité de 1.
    loose: Option<(rp::SharedShape, rp::MassProperties)>,
}

/// Morceaux découpés en un tick après lesquels le reste attend le suivant : une vitre.
const CUT_PER_TICK: usize = 200;

/// Morceaux dont un même cœur calcule les formes d'affilée : en dessous, réveiller un autre cœur
/// coûte plus qu'il ne fait gagner.
const HULLS_PER_TASK: usize = 16;

/// Forme de collision d'un morceau. Ses faces sont connues depuis la découpe : l'enveloppe de ses
/// sommets n'est cherchée que si l'arrondi les a mal refermées.
fn hull(shape: &Convex) -> Option<rp::SharedShape> {
    let closed = shape.closed_mesh().and_then(|(points, sides)| {
        let points = points.iter().map(|p| v(*p)).collect();
        rp::SharedShape::convex_mesh(points, &sides)
    });
    closed.or_else(|| {
        let points: Vec<rp::Vector> = shape.points().iter().map(|p| v(*p)).collect();
        rp::SharedShape::convex_hull(&points)
    })
}

/// Les formes de tous les morceaux, réparties entre les cœurs : c'est le plus long d'une casse.
fn hulls(pattern: &Pattern) -> Vec<Hulls> {
    se_core::par_map(&pattern.shards, HULLS_PER_TASK, |_, shard| {
        let held = hull(&shard.shape);
        let loose = held.as_ref().and_then(|held| {
            let small = held.as_convex_polyhedron()?.clone();
            let small = small.scaled(v(Vec3::splat(SHRINK)))?;
            let unit = rp::Shape::mass_properties(&small, 1.0);
            Some((rp::SharedShape::new(small), unit))
        });
        Hulls { held, loose }
    })
}

/// Corps physiques d'un objet brisé.
pub(crate) struct Live {
    pub(crate) pattern: Arc<Pattern>,
    hulls: Arc<Vec<Hulls>>,
    /// Point du monde d'où les positions des morceaux sont mesurées ([`LooseShard::position`]).
    origin: DVec3,
    /// Corps de chaque morceau détaché.
    bodies: Vec<Option<rp::RigidBodyHandle>>,
    /// Vitesse (m/s) de chaque morceau avant le pas de calcul.
    pace: Vec<f32>,
    /// Ticks depuis lesquels une miette ne fait que tourner sur place.
    calm: Vec<u8>,
    pub(crate) held: Vec<bool>,
    rest: Vec<Rest>,
    /// Dernières modifications connues : tout autre changement vient d'ailleurs (annulation,
    /// éditeur) et demande de reconstruire.
    seen: [Tick; 3],
}

/// Cache de la destruction (ressource). Tout se reconstruit à partir de l'ECS.
#[derive(Resource, Default)]
pub struct Ruins {
    pub(crate) live: BTreeMap<Entity, Live>,
    /// Requête des objets brisés, gardée d'un tick à l'autre.
    broken: Option<QueryState<Entity, With<Rubble>>>,
    matter: HashMap<String, Result<Brittle, String>>,
    pub(crate) library: Option<Library>,
    overload: HashMap<Entity, u8>,
    /// Fissuration de chaque matière, par épaisseur (mm).
    growth: HashMap<(String, u32), Arc<Growth>>,
    /// Plus forte part de la charge de rupture depuis la dernière décharge.
    peaks: HashMap<Entity, f32>,
    /// Morceaux découpés pendant ce tick.
    cut: usize,
    met: HashSet<Entity>,
    /// Objets brisés déjà annoncés aux scripts.
    announced: HashSet<Entity>,
    problems: BTreeMap<Entity, (Option<EntityId>, String)>,
    history: VecDeque<BreakReport>,
    /// Chocs demandés par d'autres systèmes (tirs, explosions, scripts).
    strikes: Vec<(Entity, Option<Entity>, Impact)>,
    /// Ondes de choc arrivées sur des objets.
    blows: Vec<(Entity, Option<Entity>, Blow)>,
    tick: u64,
    stats: RuinStats,
    pub(crate) registry: se_ecs::ComponentRegistry,
}

impl Ruins {
    /// `true` la première fois qu'un objet casse : les scripts ne reçoivent qu'un `on_break`,
    /// même si la brèche s'agrandit ensuite. Un objet réparé peut être annoncé de nouveau.
    pub(crate) fn announce(&mut self, entity: Entity) -> bool {
        self.announced.insert(entity)
    }

    /// Dernières cassures, de la plus ancienne à la plus récente.
    pub fn history(&self) -> impl Iterator<Item = &BreakReport> {
        self.history.iter()
    }

    /// Objets cassables qui ne peuvent pas l'être, avec le remède.
    pub fn problems(&self) -> impl Iterator<Item = (Option<EntityId>, &str)> {
        self.problems
            .values()
            .map(|(id, text)| (*id, text.as_str()))
    }

    /// Compteurs.
    #[must_use]
    pub fn stats(&self) -> RuinStats {
        self.stats
    }

    /// Frappe `target` au prochain tick (balle, explosion, coup). Sans effet s'il n'est pas
    /// cassable.
    pub fn strike(&mut self, target: Entity, by: Option<Entity>, impact: Impact) {
        self.strikes.push((target, by, impact));
    }

    /// Fait passer une onde de choc sur `target` au prochain tick. Sans effet s'il n'est pas
    /// cassable.
    pub fn blow(&mut self, target: Entity, by: Option<Entity>, blow: Blow) {
        self.blows.push((target, by, blow));
    }

    /// Morceaux d'un objet brisé.
    #[must_use]
    pub fn pattern(&self, entity: Entity) -> Option<&Arc<Pattern>> {
        self.live.get(&entity).map(|l| &l.pattern)
    }

    fn refresh_library(&mut self, world: &World) {
        let changed = world
            .get_resource_ref::<MatterLibrary>()
            .is_some_and(|l| l.is_changed());
        if self.library.is_none() || changed {
            self.matter.clear();
            self.library = MatterLibrary::of(world).ok();
        }
    }

    fn brittle(&mut self, name: &str) -> Result<Brittle, String> {
        if let Some(known) = self.matter.get(name) {
            return known.clone();
        }
        let found = match &self.library {
            Some(library) => Brittle::of(library, name),
            None => Err("bibliothèque de matériaux illisible".to_owned()),
        };
        self.matter.insert(name.to_owned(), found.clone());
        found
    }

    fn young(&self, name: Option<&str>) -> f32 {
        name.and_then(|n| {
            let m = self.library.as_ref()?.material(n).ok()?;
            Some(m.value(Property::YoungModulus)? as f32 * 1e9)
        })
        .unwrap_or(DEFAULT_YOUNG)
    }

    pub(crate) fn problem(&mut self, world: &World, entity: Entity, text: String) {
        let id = world.get::<EntityId>(entity).copied();
        self.problems.insert(entity, (id, text));
    }

    /// Fissuration de `material` sur `thick` mètres d'épaisseur.
    fn growth_of(&mut self, material: &str, thick: f64) -> Arc<Growth> {
        let key = (material.to_owned(), (thick * 1e3).round() as u32);
        if let Some(known) = self.growth.get(&key) {
            return known.clone();
        }
        let library = self.library.as_ref();
        let found =
            Arc::new(library.map_or_else(Growth::default, |l| Growth::of(l, material, thick)));
        self.growth.insert(key, found.clone());
        found
    }

    pub(crate) fn note(&mut self, report: BreakReport) {
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(report);
    }
}

/// Matière prise quand un objet cassable n'en a pas.
const DEFAULT_MATTER: &str = "concrete";

/// Résistance actuelle d'un objet cassable ou déjà fissuré, avec la forme et la pose de son
/// solide.
///
/// # Errors
/// Ce qui empêche l'objet de casser, avec le remède.
pub fn resistance_of(world: &World, entity: Entity) -> Result<Resistance, String> {
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let name = matter_name(world, entity);
    let brittle = Brittle::of(&library, &name)?;
    solid(world, entity)?;
    resistance(world, entity, brittle).ok_or_else(|| {
        "il manque un « Collider3d » ou un « Breakable » (outil destruction_object)".to_owned()
    })
}

/// Refuse une simple surface : sans épaisseur, elle n'a ni masse ni morceaux.
fn solid(world: &World, entity: Entity) -> Result<(), String> {
    match world.get::<Collider3d>(entity) {
        Some(c) if c.shape.is_surface() => Err(
            "une forme « mesh » n'a pas d'épaisseur et ne se brise pas ; choisir box, sphere, \
             capsule, cylinder, convex ou compound"
                .to_owned(),
        ),
        _ => Ok(()),
    }
}

pub(crate) fn matter_name(world: &World, entity: Entity) -> String {
    world
        .get::<RealMaterial>(entity)
        .map_or_else(|| DEFAULT_MATTER.to_owned(), |m| m.material.clone())
}

fn resistance(world: &World, entity: Entity, matter: Brittle) -> Option<Resistance> {
    let rebar = world.get::<StructurePart>(entity).map_or(0.0, |p| p.rebar);
    let matter = if rebar > 0.0 {
        matter.reinforced(rebar)
    } else {
        matter
    };
    // Le feu et la chaleur (phase 154) retirent une part de la résistance, sans toucher au
    // réglage : un acier qui refroidit la retrouve.
    let heated = world.get::<Heat>(entity).map_or(1.0, |h| h.strength);
    if let Some(rubble) = world.get::<Rubble>(entity) {
        let mut rubble = rubble.clone();
        rubble.strength *= heated;
        return Some(Resistance::cracked(matter, &rubble));
    }
    let breakable = world.get::<Breakable>(entity)?;
    let frame = Frame::of(world, entity)?;
    let mut breakable = breakable.clone();
    breakable.strength *= heated;
    if frame.kind != BodyKind::Fixed {
        breakable.anchors = Anchors::None;
    }
    Some(Resistance::whole(
        matter,
        half_extents(&frame.shape),
        &breakable,
    ))
}

/// Solide d'un objet dans le monde.
#[derive(Debug, Clone)]
pub(crate) struct Frame {
    pub(crate) shape: ColliderShape3d,
    pub(crate) offset: Vec3,
    pub(crate) center: Vec3,
    /// Point du monde d'où sont mesurés les morceaux ([`LooseShard::position`]), et le centre
    /// vu de là.
    pub(crate) origin: DVec3,
    pub(crate) local_center: Vec3,
    pub(crate) rotation: Quat,
    velocity: Vec3,
    spin: Vec3,
    pub(crate) kind: BodyKind,
    density: f32,
    friction: f32,
}

impl Frame {
    pub(crate) fn of(world: &World, entity: Entity) -> Option<Self> {
        let t = world.get::<Transform3d>(entity)?;
        let rotation = t.quat();
        let origin = local_origin(t.position());
        let local = t.seen_from(origin).translation;
        if let Some(r) = world.get::<Rubble>(entity) {
            return Some(Self {
                shape: r.shape.clone(),
                offset: r.offset,
                center: t.translation + rotation * r.offset,
                origin,
                local_center: local + rotation * r.offset,
                rotation,
                velocity: Vec3::ZERO,
                spin: Vec3::ZERO,
                kind: BodyKind::Fixed,
                density: r.density,
                friction: r.friction,
            });
        }
        let c = world.get::<Collider3d>(entity)?;
        let offset = c.offset * t.scale;
        let body = world.get::<RigidBody3d>(entity);
        Some(Self {
            shape: c.shape.scaled(t.scale),
            offset,
            center: t.translation + rotation * offset,
            origin,
            local_center: local + rotation * offset,
            rotation,
            velocity: body.map_or(Vec3::ZERO, |b| b.velocity),
            spin: body.map_or(Vec3::ZERO, |b| b.angular_velocity),
            kind: body.map_or(BodyKind::Fixed, |b| b.kind),
            density: c.density,
            friction: c.friction,
        })
    }

    /// Place dans le monde d'un point de l'objet, sans arrondi loin du centre.
    pub(crate) fn place_of(&self, local: Vec3) -> DVec3 {
        self.origin + (self.local_center + self.rotation * local).as_dvec3()
    }

    fn velocity_at(&self, p: Vec3) -> Vec3 {
        self.velocity + self.spin.cross(p - self.center)
    }

    /// Direction d'épaisseur d'une plaque (monde).
    fn axis(&self) -> Vec3 {
        let mut axis = Vec3::ZERO;
        axis[thinnest(half_extents(&self.shape))] = 1.0;
        self.rotation * axis
    }

    fn mass(&self) -> f32 {
        self.density * self.shape.volume()
    }
}

/// Rayon de courbure de ce qui touche (m). Le coin d'une boîte n'est pas une pointe : le quart
/// de son petit côté.
fn contact_radius(shape: &ColliderShape3d) -> f32 {
    match shape {
        ColliderShape3d::Sphere { radius } | ColliderShape3d::Capsule { radius, .. } => *radius,
        _ => 0.5 * shape.half_size().min_element(),
    }
}

/// Tout ce qui peut casser ou l'est déjà.
type AnyBreakable = Or<(With<Breakable>, With<Rubble>)>;

/// Installe la destruction autour de la physique 3D. À appeler à la place de
/// [`se_physics::add_physics3d_systems`], après [`se_liquid::install_liquids`].
pub fn install_physics_with_destruction(engine: &mut Engine, config: Physics3dConfig) {
    let first = !engine.world.contains_resource::<Ruins>();
    if first {
        let registry = engine.registry.clone();
        engine.world.init_resource::<BulletImpacts>();
        engine.world.insert_resource(Ruins {
            registry,
            ..Ruins::default()
        });
        engine
            .world
            .get_resource_or_insert_with(se_core::SessionHooks::default)
            .reset("destruction", |world, _| {
                let registry = world
                    .get_resource::<Ruins>()
                    .map(|r| r.registry.clone())
                    .unwrap_or_default();
                world.insert_resource(Ruins {
                    registry,
                    ..Ruins::default()
                });
            });
        engine.add_fixed_systems(
            before_physics
                .after(se_liquid::liquid_step)
                .before(se_physics::physics3d_step),
        );
    }
    if first {
        crate::soft::install(engine);
    }
    se_physics::add_physics3d_systems(engine, config);
    if first {
        engine.add_fixed_systems(after_physics.after(se_physics::physics3d_step));
        engine.add_fixed_systems(crate::lab::bench_step.before(before_physics));
        crate::structure::install(engine);
        crate::ground::install(engine);
        engine.add_fixed_systems(crate::soft::after_physics.after(se_physics::physics3d_step));
    }
}

/// Réglages de la scène. `query` est gardée d'un tick à l'autre plutôt que refaite à chaque fois.
pub(crate) fn settings(
    world: &World,
    query: &mut QueryState<&'static DestructionSettings>,
) -> DestructionSettings {
    query.iter(world).next().copied().unwrap_or_default()
}

/// Donne `run` accès à la physique et au cache, sortis du monde.
pub(crate) fn with_ruins(
    world: &mut World,
    run: impl FnOnce(&mut World, &mut Physics3d, &mut Ruins),
) {
    world.resource_scope(|world, mut ruins: Mut<Ruins>| {
        if world.contains_resource::<Physics3d>() {
            world.resource_scope(|world, mut physics: Mut<Physics3d>| {
                run(world, &mut physics, &mut ruins);
            });
        }
    });
}

/// Module d'Young du plomb chemisé de cuivre d'une balle (Pa).
const BULLET_YOUNG: f32 = 1.6e10;

/// Ajoute aux chocs du tick les balles qui ont touché un objet cassable ou brisé.
fn take_bullets(world: &mut World, ruins: &mut Ruins) {
    let Some(mut bullets) = world
        .get_resource_mut::<BulletImpacts>()
        .filter(|b| !b.0.is_empty())
    else {
        return;
    };
    let shots = std::mem::take(&mut bullets.0);
    // Les véhicules lisent les leurs.
    let kept = |b: &&se_physics::BulletImpact| world.get::<KinematicMass>(b.entity).is_some();
    let theirs = shots.iter().filter(kept).copied().collect();
    world.insert_resource(BulletImpacts(theirs));
    for b in shots {
        if world.get::<Breakable>(b.entity).is_some() || world.get::<Rubble>(b.entity).is_some() {
            let impact = Impact {
                point: b.point,
                direction: b.direction,
                speed: b.speed,
                mass: b.mass,
                radius: b.radius,
                young: BULLET_YOUNG,
            };
            ruins.strike(b.entity, Some(b.shooter), impact);
        }
    }
}

/// Système exclusif : chocs du tick à venir.
pub fn before_physics(
    world: &mut World,
    any: &mut QueryState<(), AnyBreakable>,
    limits: &mut QueryState<&'static DestructionSettings>,
) {
    if any.query(world).is_empty() {
        // `peek` d'abord : un monde sans destruction ne doit rien écrire.
        if world.get_resource::<Ruins>().is_some_and(|r| {
            !r.live.is_empty()
                || !r.problems.is_empty()
                || !r.strikes.is_empty()
                || !r.blows.is_empty()
        }) {
            with_ruins(world, |world, physics, ruins| {
                sync(world, physics, ruins);
                ruins.problems.clear();
                ruins.strikes.clear();
                ruins.blows.clear();
                ruins.stats = RuinStats::default();
            });
        }
        if world
            .get_resource::<BulletImpacts>()
            .is_some_and(|b| !b.0.is_empty())
        {
            let mut bullets = world.remove_resource::<BulletImpacts>().unwrap_or_default();
            bullets
                .0
                .retain(|b| world.get::<KinematicMass>(b.entity).is_some());
            world.insert_resource(bullets);
        }
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let limits = settings(world, limits);
    with_ruins(world, |world, physics, ruins| {
        ruins.tick += 1;
        ruins.cut = 0;
        ruins.refresh_library(world);
        ruins.problems.clear();
        sync(world, physics, ruins);
        take_bullets(world, ruins);
        for (target, by, impact) in std::mem::take(&mut ruins.strikes) {
            let done = apply_strike(world, physics, ruins, &limits, (target, by, None), &impact);
            if let Some((failure, _)) = done {
                carry(physics, ruins, target, &impact, &failure);
            }
        }
        // Une explosion brise tout au même tick : des morceaux plus gros valent mieux que des
        // murs qui s'effacent aussitôt pour tenir dans le budget.
        let share = limits.max_debris as usize / ruins.blows.len().max(1);
        let blast = DestructionSettings {
            max_pieces: limits.max_pieces.min(share.clamp(FEWEST, 1000) as u16),
            ..limits
        };
        // L'onde met du temps à arriver : au-delà d'un certain nombre d'éclats, les objets
        // suivants cassent au tick d'après.
        let mut blows = std::mem::take(&mut ruins.blows).into_iter();
        while ruins.cut < CUT_PER_TICK
            && let Some((target, by, blow)) = blows.next()
        {
            apply_blow(world, physics, ruins, &blast, (target, by), &blow);
        }
        ruins.blows.extend(blows);
        predict(world, physics, ruins, &limits, dt, gravity);
        // Avant le pas : les morceaux en trop ne doivent pas être simulés, même un tick.
        enforce_budget(world, physics, ruins, limits.max_debris as usize);
        push_shards(world, physics, ruins, dt, gravity);
        if gravity != Vec3::ZERO {
            slow_in_air(world, physics, ruins, dt);
        }
        for live in ruins.live.values_mut() {
            for (pace, handle) in live.pace.iter_mut().zip(&live.bodies) {
                let body = handle.and_then(|h| physics.rapier().bodies.get(h));
                *pace = body.map_or(0.0, |b| single(b.linvel().length()));
            }
        }
    });
}

pub(crate) fn modified<T: Component>(world: &World, entity: Entity) -> Tick {
    world
        .entity(entity)
        .get_ref::<T>()
        .map_or(Tick::new(0), |r| r.last_changed())
}

fn stamps(world: &World, entity: Entity) -> [Tick; 3] {
    [
        modified::<Rubble>(world, entity),
        modified::<RubbleShards>(world, entity),
        modified::<Transform3d>(world, entity),
    ]
}

/// Aligne les corps physiques sur les composants (chargement, annulation, suppression).
fn sync(world: &mut World, physics: &mut Physics3d, ruins: &mut Ruins) {
    let gone: Vec<Entity> = ruins
        .live
        .keys()
        .copied()
        .filter(|e| {
            world
                .get_entity(*e)
                .map_or(true, |e| !e.contains::<Rubble>())
        })
        .collect();
    for entity in gone {
        drop_live(physics, ruins, entity);
    }
    ruins.announced.retain(|e| {
        world
            .get_entity(*e)
            .is_ok_and(|e| e.contains::<Rubble>() || e.contains::<Fallen>())
    });
    let mut query = (ruins.broken.take()).unwrap_or_else(|| world.query_filtered());
    let mut stale: Vec<Entity> = query
        .iter(world)
        .filter(|e| {
            ruins
                .live
                .get(e)
                .is_none_or(|l| l.seen != stamps(world, *e))
        })
        .collect();
    ruins.broken = Some(query);
    stale.sort_unstable();
    // Au chargement d'une ville, tous les gravats se découpent au même tick : un par cœur.
    let mut uncut: Vec<(Entity, Rubble)> = stale
        .iter()
        .filter(|e| known_pattern(world, ruins, **e).is_none())
        .filter_map(|e| Some((*e, world.get::<Rubble>(*e)?.clone())))
        .collect();
    let mut cut = se_core::par_map(&uncut, 1, |_, (_, rubble)| Pattern::new(rubble))
        .into_iter()
        .zip(uncut.drain(..).map(|(e, _)| e))
        .peekable();
    for entity in stale {
        // Il est arrivé déjà brisé (scène chargée, annulation) : rien ne vient de casser.
        ruins.announced.insert(entity);
        let pattern = cut
            .next_if(|(_, e)| *e == entity)
            .map(|(pattern, _)| Arc::new(pattern));
        rebuild(world, physics, ruins, entity, pattern);
    }
}

/// Découpe déjà faite de `entity` : elle ne change pas quand seuls les morceaux ont bougé.
fn known_pattern(world: &World, ruins: &Ruins, entity: Entity) -> Option<Arc<Pattern>> {
    let live = ruins.live.get(&entity)?;
    (live.seen[0] == modified::<Rubble>(world, entity)).then(|| live.pattern.clone())
}

/// Découpe de l'objet brisé `entity`, dont l'état est `rubble` : celle que le calcul a déjà
/// faite si elle est à jour, sinon une neuve.
#[must_use]
pub fn pattern_of(world: &World, entity: Entity, rubble: &Rubble) -> Arc<Pattern> {
    world
        .get_resource::<Ruins>()
        .and_then(|ruins| known_pattern(world, ruins, entity))
        .unwrap_or_else(|| Arc::new(Pattern::new(rubble)))
}

fn drop_live(physics: &mut Physics3d, ruins: &mut Ruins, entity: Entity) {
    if let Some(live) = ruins.live.remove(&entity) {
        for handle in live.bodies.into_iter().flatten() {
            physics.remove_part(handle);
        }
        physics.remove_statics(entity);
    }
}

/// `pattern` : sa découpe, si elle vient d'être calculée.
fn rebuild(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    entity: Entity,
    pattern: Option<Arc<Pattern>>,
) {
    let Some(rubble) = world.get::<Rubble>(entity).cloned() else {
        return;
    };
    let known = known_pattern(world, ruins, entity)
        .and_then(|p| Some((p, ruins.live.get(&entity)?.hulls.clone())));
    let (pattern, hulls) = known.unwrap_or_else(|| {
        let pattern = pattern.unwrap_or_else(|| Arc::new(Pattern::new(&rubble)));
        let hulls = Arc::new(hulls(&pattern));
        ruins.cut += hulls.len();
        (pattern, hulls)
    });
    drop_live(physics, ruins, entity);
    let Some(frame) = Frame::of(world, entity) else {
        return;
    };
    if world.get::<RubbleShards>(entity).is_none() {
        world.entity_mut(entity).insert(RubbleShards::default());
    }
    let shards = world
        .get::<RubbleShards>(entity)
        .cloned()
        .unwrap_or_default();
    let n = pattern.shards.len();
    let sleepy = sleepy(world);
    let mut live = Live {
        bodies: vec![None; n],
        pace: vec![0.0; n],
        calm: vec![0; n],
        held: (0..n).map(|i| shards.held(i)).collect(),
        rest: vec![Rest::default(); n],
        seen: stamps(world, entity),
        origin: frame.origin,
        pattern,
        hulls,
    };
    for i in 0..n {
        if live.held[i] {
            hold(physics, entity, &frame, (&live.pattern, &live.hulls), i);
        }
    }
    for s in &shards.loose {
        let i = usize::from(s.shard);
        if i < n && s.position.is_finite() {
            let handle = release(physics, entity, &frame, (&live.pattern, &live.hulls), s);
            live.bodies[i] = Some(handle);
            if s.resting
                && sleepy
                && let Some(body) = physics.rapier_mut().bodies.get_mut(handle)
            {
                body.set_body_type(rp::RigidBodyType::Fixed, false);
                live.rest[i].laid = true;
            }
        }
    }
    let material = matter_name(world, entity);
    let parts = live
        .pattern
        .shards
        .iter()
        .map(|s| sounding_shard(&material, s, frame.density))
        .collect();
    world.entity_mut(entity).insert(SoundParts(parts));
    ruins.live.insert(entity, live);
}

/// Éclat tel que le son le voit : une boîte de même volume, l'épaisseur d'une plaque gardée.
fn sounding_shard(material: &str, shard: &Shard, density: f32) -> BodySpec {
    let (low, high) = shard.shape.bounds();
    let mut size = (high - low).max(Vec3::splat(1e-3));
    let fill = (shard.volume / size.element_product())
        .clamp(0.01, 1.0)
        .sqrt();
    let thin = size.min_element();
    let kept = size.to_array().iter().position(|s| *s <= thin);
    for (i, side) in size.as_mut().iter_mut().enumerate() {
        if Some(i) != kept {
            *side = (*side * fill).max(1e-3);
        }
    }
    BodySpec {
        material: material.to_owned(),
        outline: Outline::Box(size),
        mass: Some((density * shard.volume).max(1e-4)),
        wall: None,
        support: Support::Dropped,
        fill: 0.0,
    }
}

/// Fait entendre les morceaux `freed` d'un élément porteur que la structure vient de lâcher.
pub(crate) fn sound_loose(
    world: &mut World,
    ruins: &mut Ruins,
    entity: Entity,
    point: Vec3,
    freed: &[usize],
) {
    if !world.contains_resource::<WorldSounds>() {
        return;
    }
    if let Some(resistance) = known_resistance(world, ruins, entity) {
        sound_break(world, ruins, entity, (&resistance, point, freed));
    }
}

/// Fait entendre la casse : les morceaux `freed` viennent de se détacher de `entity`.
fn sound_break(
    world: &mut World,
    ruins: &Ruins,
    entity: Entity,
    (resistance, point, freed): (&Resistance, Vec3, &[usize]),
) {
    let (Some(live), true) = (
        ruins.live.get(&entity),
        world.contains_resource::<WorldSounds>(),
    ) else {
        return;
    };
    let shards = &live.pattern.shards;
    let volume: f32 = freed.iter().map(|&i| shards[i].volume).sum();
    let mean = volume / freed.len().max(1) as f32;
    let away = |i: usize| (shards[i].volume - mean).abs();
    let Some(typical) = freed
        .iter()
        .copied()
        .min_by(|&a, &b| away(a).total_cmp(&away(b)))
    else {
        return;
    };
    let Some(shard) = world
        .get::<SoundParts>(entity)
        .and_then(|p| p.0.get(typical))
        .cloned()
    else {
        return;
    };
    let whole = BodySpec {
        outline: Outline::Box(2.0 * live.pattern.half),
        mass: None,
        ..shard.clone()
    };
    let burst = Burst {
        pieces: freed.len() as u32,
        energy: resistance.released(volume),
    };
    world.resource_mut::<WorldSounds>().break_apart(Broken {
        entity,
        position: point,
        shard,
        whole,
        burst,
    });
}

/// Pose le morceau `i`, encore en place, dans le décor fixe.
fn hold(
    physics: &mut Physics3d,
    entity: Entity,
    frame: &Frame,
    (pattern, hulls): (&Pattern, &[Hulls]),
    i: usize,
) {
    // Un éclat trop mince pour avoir un volume n'arrête rien.
    let Some(hull) = &hulls[i].held else {
        return;
    };
    let place = pose_at(frame.place_of(pattern.shards[i].center), frame.rotation);
    let part = rp::ColliderBuilder::new(hull.clone())
        .position(place)
        .friction(frame.friction.into())
        .restitution(0.0)
        .collision_groups(CollisionMask::ALL.groups(CollisionLayer::Object));
    physics.insert_built_static(entity, i as u64, part);
}

/// Rayon (m) d'un petit éclat, et vitesse de sa pointe (m/s) sous laquelle il est posé : il est
/// si léger que le solveur peut le faire trembler sur place sans fin.
const SPLINTER: f32 = 0.25;
const TREMBLE: f32 = 0.2;
/// Jeu (m) laissé entre un morceau posé et son appui.
const UNDER: f32 = 0.02;
/// Rayon d'une miette (m), et ticks passés à tourner sur place après lesquels elle est posée.
const CRUMB: (f32, u8) = (0.05, 20);

/// Un morceau anguleux qui remue dans un tas s'use sur ses voisins : sous cette vitesse (m/s, sa
/// pointe comprise), il perd cette part de sa vitesse et de sa rotation par seconde. Sans cela,
/// un gros tas tremble longtemps. En l'air, rien ne le freine.
const GRIND: (f32, f32, f32) = (1.0, 9.0, 18.0);
/// Passes de calcul en plus pour les contacts d'un morceau : une dalle de plusieurs tonnes calée
/// sur des miettes demande plus de précision qu'une caisse au sol.
const PILE: usize = 8;

/// Crée le corps d'un morceau détaché.
fn release(
    physics: &mut Physics3d,
    entity: Entity,
    frame: &Frame,
    (pattern, hulls): (&Pattern, &[Hulls]),
    state: &LooseShard,
) -> rp::RigidBodyHandle {
    let index = usize::from(state.shard);
    let shard = &pattern.shards[index];
    let q = state.rotation;
    let body = rp::RigidBodyBuilder::dynamic()
        .pose(pose_at(
            frame.origin + state.position.as_dvec3(),
            Quat::from_array(q),
        ))
        .linvel(v(state.velocity))
        .angvel(v(state.spin))
        // Un éclat de vitre est plus mince que ce qu'il parcourt en un sous-pas.
        .soft_ccd_prediction(shard.radius.min(0.3).into())
        .additional_solver_iterations(PILE)
        .sleeping(state.resting);
    let collider = hulls[index]
        .loose
        .clone()
        .map(|(shape, unit)| rp::ColliderBuilder::new(shape).unit_mass(unit))
        .unwrap_or_else(|| rp::ColliderBuilder::ball((0.3 * shard.radius).into()))
        .mass((frame.density * shard.volume).into())
        .friction(frame.friction.into())
        .collision_groups(CollisionMask::ALL.groups(CollisionLayer::Debris));
    let handle = physics.insert_part(entity, u64::from(state.shard), body, collider);
    if shard.radius < SPLINTER
        && let Some(body) = physics.rapier_mut().bodies.get_mut(handle)
    {
        body.activation_mut().normalized_linear_threshold = TREMBLE.into();
    }
    handle
}

/// Corps qui peut casser quelque chose pendant ce tick.
struct Striker {
    entity: Entity,
    /// Morceau d'un objet brisé.
    shard: Option<usize>,
    shape: rp::SharedShape,
    center: Vec3,
    rotation: Quat,
    velocity: Vec3,
    spin: Vec3,
    delta: Vec3,
    mass: f32,
    radius: f32,
    size: f32,
    young: f32,
    /// Peut aussi se casser lui-même.
    fragile: bool,
    dynamic: bool,
    /// Corps cinématique qui a une vraie masse : un véhicule.
    heavy: bool,
}

fn collect_strikers(
    world: &mut World,
    physics: &Physics3d,
    ruins: &Ruins,
    dt: f32,
    gravity: Vec3,
) -> Vec<Striker> {
    let mut out = Vec::new();
    let mut query = world.query::<(
        Entity,
        &Transform3d,
        &RigidBody3d,
        &Collider3d,
        Option<&RealMaterial>,
        Option<&Breakable>,
        Option<&KinematicMass>,
    )>();
    for (entity, t, body, c, matter, breakable, heavy) in query.iter(world) {
        if c.sensor || body.kind == BodyKind::Fixed {
            continue;
        }
        let rotation = t.quat();
        let mut center = t.translation + rotation * (c.offset * t.scale);
        let (velocity, delta) = if body.kind == BodyKind::Dynamic {
            let v = body.velocity;
            if v.length_squared() < TOUCH * TOUCH && body.angular_velocity == Vec3::ZERO {
                continue;
            }
            (v, v * dt + gravity * (0.5 * body.gravity_scale * dt * dt))
        } else {
            // Déjà déplacé dans l'ECS : la physique est encore à la place d'avant.
            let Some(before) = physics
                .collider_of(entity)
                .and_then(|h| physics.rapier().colliders.get(h))
                .map(|c| c.position().translation)
            else {
                continue;
            };
            let before = from_exact(before);
            let moved = t.position() + (rotation * (c.offset * t.scale)).as_dvec3() - before;
            let v = moved.as_vec3() / dt;
            center = before.as_vec3();
            (v, v * (dt * LOOKAHEAD_TICKS))
        };
        let speed = velocity.length();
        if speed < TOUCH || speed > TELEPORT && body.kind == BodyKind::Kinematic {
            continue;
        }
        let shape = c.shape.scaled(t.scale);
        let Some(solid) = shape.shared() else {
            continue;
        };
        out.push(Striker {
            entity,
            shard: None,
            shape: solid,
            center,
            rotation,
            velocity,
            spin: body.angular_velocity,
            delta,
            mass: heavy.map_or(c.density * shape.volume(), |m| m.0),
            radius: contact_radius(&shape),
            size: half_extents(&shape).length(),
            young: if c.layer == CollisionLayer::Character {
                // Chair et os : module moyen d'un corps qui percute de l'épaule.
                1e6
            } else {
                ruins.young(matter.map(|m| m.material.as_str()))
            },
            fragile: breakable.is_some(),
            dynamic: body.kind == BodyKind::Dynamic,
            heavy: heavy.is_some() && body.kind == BodyKind::Kinematic,
        });
    }
    for (entity, live) in &ruins.live {
        let young = ruins.young(
            world
                .get::<RealMaterial>(*entity)
                .map(|m| m.material.as_str()),
        );
        for (i, handle) in live.bodies.iter().enumerate() {
            let Some(body) = handle.and_then(|h| physics.rapier().bodies.get(h)) else {
                continue;
            };
            let velocity = from_v(body.linvel());
            if body.is_sleeping()
                || !body.is_dynamic()
                || velocity.length_squared() < 4.0 * TOUCH * TOUCH
            {
                continue;
            }
            let Some(shape) = body
                .colliders()
                .first()
                .and_then(|h| physics.rapier().colliders.get(*h))
            else {
                continue;
            };
            let (p, w, r) = (body.translation(), body.angvel(), body.rotation());
            let size = live.pattern.shards[i].radius;
            out.push(Striker {
                entity: *entity,
                shard: Some(i),
                shape: shape.shared_shape().clone(),
                center: from_v(p),
                rotation: from_q(*r),
                velocity,
                spin: from_v(w),
                delta: velocity * dt + gravity * (0.5 * dt * dt),
                mass: single(body.mass()),
                radius: 0.25 * size,
                size,
                young,
                fragile: false,
                dynamic: true,
                heavy: false,
            });
        }
    }
    out.sort_by_key(|s| {
        let id = world.get::<EntityId>(s.entity).map_or(u64::MAX, |i| i.0);
        (id, s.entity.to_bits(), s.shard)
    });
    out
}

/// Premier contact d'un corps pendant le tick.
struct Hit {
    entity: Entity,
    shard: Option<usize>,
    point: Vec3,
    normal: Vec3,
    layer_debris: bool,
}

fn cast(
    physics: &Physics3d,
    s: &Striker,
    reach: f32,
    accept: &dyn Fn(Entity, &rp::Collider) -> bool,
) -> Option<(f32, Hit)> {
    let own = |c: &rp::Collider| {
        let data = c.user_data;
        data as u64 == s.entity.to_bits()
            && s.shard
                .is_none_or(|i| (data >> 64) as usize == i && c.parent().is_some())
    };
    let predicate = |_: rp::ColliderHandle, c: &rp::Collider| {
        !own(c) && accept(Entity::from_bits(c.user_data as u64), c)
    };
    let pose = pose_of(s.center, s.rotation);
    let delta = s.delta * reach;
    let options = ShapeCastOptions {
        max_time_of_impact: 1.0,
        stop_at_penetration: false,
        ..ShapeCastOptions::default()
    };
    let filter = rp::QueryFilter::default()
        .exclude_sensors()
        .predicate(&predicate);
    let (handle, hit) = physics
        .rapier()
        .cast_shape(&pose, v(delta), &*s.shape, options, filter)?;
    let collider = physics.rapier().colliders.get(handle)?;
    let (entity, part) = physics.part_of_collider(handle)?;
    let debris = CollisionMask::ALL
        .groups(CollisionLayer::Debris)
        .memberships;
    Some((
        reach * single(hit.time_of_impact),
        Hit {
            entity,
            shard: collider.parent().is_none().then_some(part as usize),
            point: from_v(hit.witness1),
            normal: from_v(hit.normal1),
            layer_debris: collider.collision_groups().memberships == debris,
        },
    ))
}

/// Donne tout de suite un corps aux objets cassables qui viennent d'apparaître : une balle
/// tirée dans le même tick doit déjà les voir.
fn welcome(world: &mut World, physics: &mut Physics3d, ruins: &mut Ruins) {
    let mut query = world.query_filtered::<Entity, With<Breakable>>();
    let mut new = false;
    for entity in query.iter(world) {
        // Un objet refusé par la physique n'est présenté qu'une fois.
        if physics.collider_of(entity).is_none() {
            new |= ruins.met.insert(entity);
        }
    }
    if new {
        physics.mirror(world);
    }
}

/// Cherche les chocs du tick et casse ce qui doit l'être.
fn predict(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    limits: &DestructionSettings,
    dt: f32,
    gravity: Vec3,
) {
    welcome(world, physics, ruins);
    // Une balle peut traverser plusieurs vitres dans le même tick.
    for _ in 0..4 {
        let strikers = collect_strikers(world, physics, ruins, dt, gravity);
        if strikers.is_empty() {
            return;
        }
        let mut whole: HashSet<Entity> = HashSet::new();
        let mut query = world.query_filtered::<Entity, With<Breakable>>();
        whole.extend(query.iter(world));
        let mut broke = false;
        for s in &strikers {
            // Assez d'éclats pour ce tick : ceux qui volent frapperont la suite au prochain. Une
            // voiture, elle, passe à travers sans attendre.
            if !s.heavy && ruins.cut >= CUT_PER_TICK {
                continue;
            }
            let target = |e: Entity, c: &rp::Collider| {
                whole.contains(&e)
                    || s.shard.is_none() && c.parent().is_none() && ruins.live.contains_key(&e)
            };
            // Un objet solide s'arrête sur n'importe quoi, les autres ne comptent que devant
            // quelque chose de cassable.
            let found = if s.fragile {
                cast(physics, s, 1.0, &|_, _| true)
            } else {
                cast(physics, s, 1.0, &target).filter(|(t, hit)| {
                    // Deux planches à la même distance ne se cachent pas l'une l'autre, et un
                    // piéton poussé par une voiture ne protège pas le mur.
                    let person = CollisionMask::ALL
                        .groups(CollisionLayer::Character)
                        .memberships;
                    let blocks = |e: Entity, c: &rp::Collider| {
                        e != hit.entity
                            && !target(e, c)
                            && c.collision_groups().memberships != person
                            && c.parent().is_none_or(|b| {
                                physics
                                    .rapier()
                                    .bodies
                                    .get(b)
                                    .is_some_and(|b| !b.is_dynamic())
                            })
                    };
                    cast(physics, s, *t, &blocks).is_none()
                })
            };
            let Some((_, hit)) = found else {
                continue;
            };
            broke |= collide(world, physics, ruins, limits, s, &hit);
        }
        if !broke {
            return;
        }
        physics.refresh_queries();
    }
}

/// Masse que sent un choc de direction `way` à la distance `arm` du centre d'un corps libre
/// (repère du corps, boîte de demi-tailles `half`) : 1/m + (r × n)·I⁻¹·(r × n), inversé.
fn felt_mass(mass: f32, half: Vec3, arm: Vec3, way: Vec3) -> f32 {
    let q = half * half;
    let inertia = Vec3::new(q.y + q.z, q.x + q.z, q.x + q.y) * (mass / 3.0);
    let lever = arm.cross(way);
    let turning = (lever * lever / inertia.max(Vec3::splat(f32::MIN_POSITIVE))).element_sum();
    1.0 / (1.0 / mass.max(f32::MIN_POSITIVE) + turning)
}

/// Rayon (m) du disque de même aire que la surface où `s` et `f` se font face le long de
/// `normal`. Un coin compte pour toute la largeur de l'objet : c'est un majorant.
fn overlap(s: &Striker, f: &Frame, normal: Vec3) -> f32 {
    let Some(solid) = f.shape.shared() else {
        return f32::MAX;
    };
    // Les côtés de l'objet touché, à plat sur le contact.
    let across = [Vec3::X, Vec3::Y, Vec3::Z]
        .map(|a| f.rotation * a)
        .into_iter()
        .min_by(|a, b| a.dot(normal).abs().total_cmp(&b.dot(normal).abs()))
        .and_then(|a| a.reject_from(normal).try_normalize())
        .unwrap_or_else(|| normal.any_orthonormal_vector());
    let along = normal.cross(across);
    let span = |shape: &rp::SharedShape, center: Vec3, turn: Quat, axis: Vec3| {
        let reach = |way: Vec3| {
            let local = turn.inverse() * way;
            let Some(map) = shape.as_support_map() else {
                return f32::MAX;
            };
            let p = map.local_support_point(v(local));
            from_v(p).dot(local)
        };
        let middle = center.dot(axis);
        (middle - reach(-axis), middle + reach(axis))
    };
    let shared = |axis: Vec3| {
        let a = span(&s.shape, s.center, s.rotation, axis);
        let b = span(&solid, f.center, f.rotation, axis);
        (a.1.min(b.1) - a.0.max(b.0)).max(0.001)
    };
    (shared(across) * shared(along) / std::f32::consts::PI).sqrt()
}

/// Un choc entre `s` et ce qu'il va toucher : l'un, l'autre ou les deux cassent.
fn collide(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    limits: &DestructionSettings,
    s: &Striker,
    hit: &Hit,
) -> bool {
    let other = Frame::of(world, hit.entity);
    let theirs = other
        .as_ref()
        .map_or(Vec3::ZERO, |f| f.velocity_at(hit.point));
    let ours = s.velocity + s.spin.cross(hit.point - s.center);
    let approach = (ours - theirs).dot(-hit.normal);
    if approach < TOUCH {
        return false;
    }
    let free = other
        .as_ref()
        .filter(|f| f.kind == BodyKind::Dynamic)
        .map(|f| {
            let arm = f.rotation.inverse() * (hit.point - f.center);
            let way = f.rotation.inverse() * hit.normal;
            felt_mass(f.mass(), half_extents(&f.shape), arm, way)
        });
    // Un corps libre touché loin de son centre pivote : seule une part de sa masse pousse.
    let weight = if s.dynamic {
        let bounds = s.shape.compute_local_aabb().half_extents();
        let half = from_v(bounds);
        let back = s.rotation.inverse();
        let (arm, way) = (back * (hit.point - s.center), back * hit.normal);
        felt_mass(s.mass, half, arm, way)
    } else {
        s.mass
    };
    // Deux solides qui ne se croisent que de quelques centimètres s'écornent.
    let bite = other
        .as_ref()
        .map_or(f32::MAX, |f| overlap(s, f, hit.normal));
    let mass = |a: f32| free.map_or(a, |b| a * b / (a + b).max(f32::MIN_POSITIVE));
    let mut broke = false;
    let own = (s.fragile && world.get::<Breakable>(s.entity).is_some()).then(|| {
        let radius = other.as_ref().map_or(1.0, |f| contact_radius(&f.shape));
        Impact {
            point: hit.point,
            direction: hit.normal,
            speed: approach,
            mass: mass(weight),
            // Sur un sol plat, c'est la courbure de l'objet qui compte.
            radius: radius.min(s.radius.max(0.01)).min(bite),
            young: ruins.young(
                world
                    .get::<RealMaterial>(hit.entity)
                    .map(|m| m.material.as_str()),
            ),
        }
    });
    let given = Impact {
        point: hit.point,
        direction: -hit.normal,
        speed: approach,
        mass: mass(weight),
        radius: s.radius.min(bite),
        young: s.young,
    };
    // La force est la même des deux côtés : le plus faible casse, et elle s'arrête là.
    if let Some(own) = &own
        && !hit.layer_debris
        && let Some(theirs) = holds_up_to(world, ruins, hit.entity, &given)
        && holds_up_to(world, ruins, s.entity, own).is_some_and(|ours| ours < theirs)
    {
        let on = (s.entity, Some(hit.entity), None);
        if apply_strike(world, physics, ruins, limits, on, own).is_some() {
            return true;
        }
    }
    if !hit.layer_debris {
        let on = (hit.entity, Some(s.entity), hit.shard);
        let done = apply_strike(world, physics, ruins, limits, on, &given);
        if let Some((failure, center)) = done {
            broke = true;
            let left = 1.0 - failure.absorbed / failure.energy.max(f32::MIN_POSITIVE);
            // Il lui reste de l'élan : il passe, et emporte ce qui est devant lui.
            if left > 0.5 && !s.fragile {
                sweep_out(world, physics, ruins, hit.entity, center, s.size);
            }
            if s.dynamic && s.shard.is_none() {
                slow_down(world, s.entity, hit.normal, approach, left);
            } else if s.heavy {
                // Une voiture est menée par son propre calcul : elle reçoit l'élan perdu.
                let lost = approach * (1.0 - left.clamp(0.0, 1.0).sqrt());
                let impulse = hit.normal * (lost * s.mass);
                physics.give_reaction(s.entity, impulse, hit.point.as_dvec3());
            }
        }
    }
    if let Some(own) = &own {
        let on = (s.entity, Some(hit.entity), None);
        broke |= apply_strike(world, physics, ruins, limits, on, own).is_some();
    }
    broke
}

/// Retire au corps qui frappe l'énergie prise par l'objet avant de céder.
fn slow_down(world: &mut World, entity: Entity, normal: Vec3, approach: f32, left: f32) {
    if let Some(mut body) = world.get_mut::<RigidBody3d>(entity) {
        body.velocity += normal * (approach * (1.0 - left.clamp(0.0, 1.0).sqrt()));
    }
}

/// Calcule l'effet d'un choc sur `target` et le brise s'il le faut. Renvoie la rupture et le
/// point touché.
fn apply_strike(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    limits: &DestructionSettings,
    (target, by, shard): (Entity, Option<Entity>, Option<usize>),
    impact: &Impact,
) -> Option<(Failure, Vec3)> {
    if world.get_entity(target).is_err() {
        return None;
    }
    if crate::structure::bends(world, ruins.library.as_ref(), target) {
        let failure = crate::structure::fold(world, physics, ruins, limits, (target, by), impact)?;
        return Some((failure, impact.point));
    }
    let Judged {
        resistance,
        used,
        local,
        height,
    } = judge(world, ruins, target, impact)?;
    let failure = match used.hit(impact, height) {
        Some(failure) => failure,
        None => tire(world, target, (&used, local, impact, height))?,
    };
    if crate::structure::withstands(world, target, impact) {
        return None;
    }
    if let Some(kept) = star(world, target, (&used, &failure, local, impact)) {
        report(
            world,
            ruins,
            (target, by, "cracked"),
            (&kept, impact.point, impact.speed, 0),
        );
        return Some((kept, impact.point));
    }
    let failure = if resistance.matter().laminated {
        // Le film est percé juste autour de ce qui passe.
        Failure {
            radius: 1.2 * impact.radius,
            ..failure
        }
    } else {
        failure
    };
    let mut detached = shatter(
        world,
        physics,
        ruins,
        limits,
        target,
        (&resistance, &failure, local, shard),
    );
    if impact.speed < SHOT {
        detached += drop_splinters(world, physics, ruins, target);
    }
    report(
        world,
        ruins,
        (target, by, "impact"),
        (&failure, impact.point, impact.speed, detached),
    );
    Some((failure, impact.point))
}

/// Sens d'un choc dans le repère de l'objet.
fn inward(world: &World, entity: Entity, direction: Vec3) -> Vec3 {
    let turn = world
        .get::<Transform3d>(entity)
        .map_or(Quat::IDENTITY, Transform3d::quat);
    (turn.inverse() * direction).normalize_or_zero()
}

fn fissures_of(world: &World, entity: Entity, family: &str) -> Fissures {
    let known = world.get::<Fissures>(entity).cloned();
    known.unwrap_or_else(|| Fissures {
        texture: CrackLook::of_family(family),
        ..Fissures::default()
    })
}

/// Un choc trop faible use l'objet et y laisse une fissure ; à force, il cède.
fn tire(
    world: &mut World,
    target: Entity,
    (used, local, impact, height): (&Resistance, Vec3, &Impact, f32),
) -> Option<Failure> {
    let half = half_extents(&Frame::of(world, target)?.shape);
    // Ce qui est déjà en morceaux s'use par ses morceaux.
    world.get::<Breakable>(target)?;
    let ratio = used.strain_of(impact, height);
    let family = used.matter().family.as_str();
    // Au-delà de 1, le choc a la force de casser l'objet mais pas l'énergie d'ouvrir une fissure.
    // Un élément porteur est jugé avec son bâtiment.
    if ratio >= 1.0
        || fatigue::cycles(family, ratio) > 1e6
        || crate::structure::bearing(world, target)
    {
        return None;
    }
    let mut state = fissures_of(world, target, &used.matter().family);
    state.wear = fatigue::wear(family, ratio, f64::from(state.wear)) as f32;
    let worn = state.wear;
    if family != "glass" {
        state.grow(
            Fissure {
                at: local,
                push: inward(world, target, impact.direction),
                reach: 0.5 * worn * half.max_element(),
                depth: worn,
                kind: kind_of(used, half),
            },
            half.max_element(),
        );
    }
    world.entity_mut(target).insert(state);
    (worn >= 1.0).then(|| used.worn_out(impact))
}

/// Une plaque large se fissure en étoile, une pièce longue par le travers.
fn kind_of(resistance: &Resistance, half: Vec3) -> CrackKind {
    let long = half.max_element();
    let wide = half.element_sum() - long - half.min_element();
    if resistance.is_plate() && long < 2.5 * wide {
        CrackKind::Star
    } else {
        CrackKind::Line
    }
}

/// Un verre feuilleté se fissure en étoile et reste en place tant que son film n'est pas percé.
/// Renvoie la rupture, toute l'énergie prise ; `None` : l'objet part en morceaux.
fn star(
    world: &mut World,
    target: Entity,
    (used, failure, local, impact): (&Resistance, &Failure, Vec3, &Impact),
) -> Option<Failure> {
    if !used.matter().laminated {
        return None;
    }
    world.get::<Breakable>(target)?;
    let frame = Frame::of(world, target)?;
    if failure.energy > Resistance::film(impact.radius) && frame.kind == BodyKind::Fixed {
        return None;
    }
    let half = half_extents(&frame.shape);
    let mut state = fissures_of(world, target, &used.matter().family);
    state.grow(
        Fissure {
            at: local,
            push: inward(world, target, impact.direction),
            // Une fissure du verre court jusqu'au bord.
            reach: 1.4 * half.max_element(),
            depth: 1.0,
            kind: CrackKind::Star,
        },
        0.4 * half.max_element(),
    );
    world.entity_mut(target).insert(state);
    Some(Failure {
        absorbed: failure.energy,
        ..*failure
    })
}

/// Fissure d'une charge posée : `ratio` fois la charge de rupture. L'objet s'use quand la
/// charge s'en va. Renvoie `true` s'il est usé jusqu'à rompre.
fn strain(
    world: &mut World,
    ruins: &mut Ruins,
    entity: Entity,
    resistance: &Resistance,
    (ratio, local, push): (f32, Vec3, Vec3),
) -> bool {
    let peak = ruins.peaks.get(&entity).copied().unwrap_or(0.0);
    let family = resistance.matter().family.as_str();
    if ratio < 0.5 * peak {
        // Déchargé : un aller-retour de plus.
        ruins.peaks.remove(&entity);
        if fatigue::cycles(family, f64::from(peak.min(0.999))) < 1e6 {
            let mut state = fissures_of(world, entity, family);
            state.wear =
                fatigue::wear(family, f64::from(peak.min(0.999)), f64::from(state.wear)) as f32;
            let done = state.wear >= 1.0;
            world.entity_mut(entity).insert(state);
            return done;
        }
        return false;
    }
    if ratio <= 1.01 * peak || ratio < 0.3 {
        return false;
    }
    ruins.peaks.insert(entity, ratio);
    let depth = ruins
        .growth_of(&matter_name(world, entity), resistance.thickness())
        .at(ratio);
    if depth <= 0.0 {
        return false;
    }
    let Some(frame) = Frame::of(world, entity) else {
        return false;
    };
    let half = half_extents(&frame.shape);
    let upright = resistance.stands_on_foot();
    let at = if upright {
        // Un mur tenu par le bas s'ouvre à son pied.
        Vec3::new(local.x, -0.98 * half.y, local.z)
    } else {
        local
    };
    let mut state = fissures_of(world, entity, family);
    let kind = kind_of(resistance, half);
    let wide = half.element_sum() - half.max_element() - half.min_element();
    let reach = match kind {
        CrackKind::Star => 1.5 * depth * half.max_element(),
        CrackKind::Line => (5.0 * depth * wide).max(0.05 * wide),
    };
    if state.grow(
        Fissure {
            at,
            push,
            reach,
            depth,
            kind,
        },
        half.max_element(),
    ) {
        world.entity_mut(entity).insert(state);
    }
    false
}

/// Résistance d'un objet au point d'un choc.
struct Judged {
    resistance: Resistance,
    /// La même, sur la tranche si le choc vient de là.
    used: Resistance,
    /// Point du choc dans l'objet, et sa hauteur au-dessus du pied.
    local: Vec3,
    height: f32,
}

fn judge(world: &World, ruins: &mut Ruins, target: Entity, impact: &Impact) -> Option<Judged> {
    let frame = Frame::of(world, target)?;
    let resistance = known_resistance(world, ruins, target)?;
    let facing = impact.direction.normalize_or_zero().dot(frame.axis()).abs();
    let local = frame.rotation.inverse() * (impact.point - frame.center);
    let used = if facing > 0.5 {
        resistance.clone()
    } else {
        resistance.edgewise()
    };
    Some(Judged {
        height: (local.y + half_extents(&frame.shape).y).max(0.0),
        resistance,
        used,
        local,
    })
}

/// Force de contact (N) qui brise `target` sous ce choc.
fn holds_up_to(world: &World, ruins: &mut Ruins, target: Entity, impact: &Impact) -> Option<f64> {
    let j = judge(world, ruins, target, impact)?;
    let (_, contact) = j.used.impact_force(impact);
    Some(j.used.breaking_force(contact, f64::from(j.height)))
}

/// Fait passer une onde de choc sur un objet : il tient, ou ses morceaux partent avec l'onde.
fn apply_blow(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    limits: &DestructionSettings,
    (target, by): (Entity, Option<Entity>),
    blow: &Blow,
) {
    if world.get_entity(target).is_err() {
        return;
    }
    let Some(frame) = Frame::of(world, target) else {
        return;
    };
    let Some(resistance) = known_resistance(world, ruins, target) else {
        return;
    };
    let direction = blow.direction.normalize_or_zero();
    // De face, l'onde se réfléchit ; par la tranche, elle glisse le long de la plaque.
    let facing = if resistance.is_plate() {
        direction.dot(frame.axis()).abs()
    } else {
        1.0
    };
    let pressure = blow.pressure + (blow.reflected - blow.pressure) * facing * facing;
    let pressure = f64::from(pressure * facing);
    let impulse = pressure * f64::from(blow.duration);
    let Some(failure) = resistance.blast(pressure, impulse) else {
        return;
    };
    let local = frame.rotation.inverse() * (blow.point - frame.center);
    let detached = shatter(
        world,
        physics,
        ruins,
        limits,
        target,
        (&resistance, &failure, local, None),
    );
    let speed = resistance.thrown(impulse) as f32;
    report(
        world,
        ruins,
        (target, by, "blast"),
        (&failure, blow.point, speed, detached),
    );
    let Some(live) = ruins.live.get(&target) else {
        return;
    };
    let push = direction * speed;
    let bodies = &mut physics.rapier_mut().bodies;
    for handle in live.bodies.iter().flatten() {
        if let Some(body) = bodies.get_mut(*handle) {
            let velocity = body.linvel() + v(push);
            body.set_linvel(velocity, true);
        }
    }
}

fn known_resistance(world: &World, ruins: &mut Ruins, target: Entity) -> Option<Resistance> {
    if world.get::<Breakable>(target).is_none() && world.get::<Rubble>(target).is_none() {
        return None;
    }
    if crate::structure::bends(world, ruins.library.as_ref(), target) {
        return None;
    }
    let matter = solid(world, target).and_then(|()| ruins.brittle(&matter_name(world, target)));
    match matter {
        Ok(matter) => resistance(world, target, matter),
        Err(e) => {
            ruins.problem(world, target, e);
            None
        }
    }
}

fn report(
    world: &mut World,
    ruins: &mut Ruins,
    (target, by, cause): (Entity, Option<Entity>, &'static str),
    (failure, point, speed, detached): (&Failure, Vec3, f32, usize),
) {
    let id = world.get::<EntityId>(target).copied();
    let by = by.and_then(|e| world.get::<EntityId>(e).copied());
    let pieces = ruins.live.get(&target).map_or(0, |l| l.held.len());
    let opened = ruins
        .live
        .get(&target)
        .map_or(0.0, |l| f64::from(l.pattern.crack_area()));
    let opened = ruins
        .brittle(&matter_name(world, target))
        .map_or(0.0, |m| m.running() * opened);
    ruins.note(BreakReport {
        id,
        by,
        cause,
        point,
        force: failure.force,
        speed,
        energy: failure.energy,
        absorbed: failure.absorbed,
        cracks: opened as f32,
        pieces,
        detached,
    });
    if let (Some(entity), Some(mut signals)) = (id, world.get_resource_mut::<Signals>())
        && ruins.announce(target)
    {
        signals.push(Signal::Break {
            entity,
            by,
            pieces: pieces as u32,
            position: point.to_array(),
            energy: failure.energy,
        });
    }
}

/// Une vitre ordinaire étoilée ne tient plus que par son cadre : ce qui ne le touche pas tombe.
/// Une balle, trop brève pour la secouer, n'y laisse qu'un trou.
fn drop_splinters(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    entity: Entity,
) -> usize {
    let radial = world
        .get::<Rubble>(entity)
        .is_some_and(|r| r.cut == Cut::Radial && r.shell.is_none());
    let laminated = ruins
        .brittle(&matter_name(world, entity))
        .is_ok_and(|m| m.laminated);
    let (Some(frame), Some(live)) = (Frame::of(world, entity), ruins.live.get(&entity)) else {
        return 0;
    };
    if !radial || laminated || crate::structure::bearing(world, entity) {
        return 0;
    }
    let shards = live.pattern.shards.iter().zip(&live.held).enumerate();
    let free: Vec<usize> = shards
        .filter(|(_, (s, held))| **held && !s.anchored)
        .map(|(i, _)| i)
        .collect();
    loosen(world, physics, ruins, entity, &frame, free).len()
}

/// Brise un objet entier, ou agrandit la brèche d'un objet déjà brisé. Renvoie le nombre de
/// morceaux détachés.
fn shatter(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    limits: &DestructionSettings,
    entity: Entity,
    (resistance, failure, local, shard): (&Resistance, &Failure, Vec3, Option<usize>),
) -> usize {
    let Some(frame) = Frame::of(world, entity) else {
        return 0;
    };
    if let Some(breakable) = world.get::<Breakable>(entity) {
        let max = limits.max_pieces.clamp(2, crate::pattern::MAX_PIECES);
        let matter = resistance.matter();
        let (cut, natural) = if matter.temper > 0.0 {
            let count = dice::counted(matter.temper, matter.young, matter.poisson);
            let area = f64::from(frame.shape.volume()) / resistance.thickness();
            let square = dice::COUNTING_SQUARE * dice::COUNTING_SQUARE;
            let all = (count * area / square).min(1e6) as u32;
            (
                Cut::Dice(count.clamp(1.0, 5000.0) as u16),
                all.min(u32::from(max)) as u16,
            )
        } else {
            (
                Cut::of_family(&matter.family, [1; 3]),
                resistance.shards(failure, max),
            )
        };
        let pieces = breakable.pieces.unwrap_or(natural).clamp(2, max);
        break_up(world, physics, ruins, entity, &frame, (pieces, local, cut));
        let free = world
            .get::<Rubble>(entity)
            .is_none_or(|r| r.anchors == Anchors::None);
        // La trempe se relâche d'un coup : toute la vitre tombe en dés.
        let whole = free || matches!(cut, Cut::Dice(_));
        let reach = if whole { f32::MAX } else { failure.radius };
        let freed = detach(world, physics, ruins, entity, &frame, (local, reach, None));
        let at = frame.center + frame.rotation * local;
        sound_break(world, ruins, entity, (resistance, at, &freed));
        freed.len()
    } else {
        let reach = failure.radius.min(half_extents(&frame.shape).length());
        let freed = detach(world, physics, ruins, entity, &frame, (local, reach, shard));
        let at = frame.center + frame.rotation * local;
        sound_break(world, ruins, entity, (resistance, at, &freed));
        freed.len()
    }
}

/// Lâche tous les morceaux d'un objet qui vient de rompre d'un coup.
pub(crate) fn let_go(world: &mut World, entity: Entity) {
    with_ruins(world, |world, physics, ruins| {
        ruins.refresh_library(world);
        rebuild(world, physics, ruins, entity, None);
        let (Some(frame), Some(live)) = (Frame::of(world, entity), ruins.live.get(&entity)) else {
            return;
        };
        let all = (0..live.held.len()).collect();
        let freed = loosen(world, physics, ruins, entity, &frame, all);
        ruins.announced.insert(entity);
        if let Some(resistance) = known_resistance(world, ruins, entity) {
            sound_break(world, ruins, entity, (&resistance, frame.center, &freed));
        }
    });
}

/// Remplace un objet entier par ses morceaux, tous encore en place.
pub(crate) fn break_up(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    entity: Entity,
    frame: &Frame,
    (pieces, local, cut): (u16, Vec3, Cut),
) {
    let Some(breakable) = world.get::<Breakable>(entity).cloned() else {
        return;
    };
    let bearing = crate::structure::bearing(world, entity);
    let straight = world
        .get::<crate::components::StructureWear>(entity)
        .and_then(|w| w.straight.clone());
    let rubble = Rubble {
        shape: frame.shape.clone(),
        offset: frame.offset,
        pieces,
        origin: local.to_array(),
        seed: breakable.seed,
        shell: breakable.shell.filter(|_| !matches!(cut, Cut::Slices(_))),
        anchors: match (frame.kind == BodyKind::Fixed, breakable.anchors) {
            (false, _) => Anchors::None,
            // Un élément porteur tient par ses joints.
            (true, Anchors::None) if bearing => Anchors::Bottom,
            (true, anchors) => anchors,
        },
        strength: breakable.strength,
        joint: breakable.joint,
        density: frame.density,
        friction: frame.friction,
        broken_at: ruins.tick,
        tint: world
            .get::<Model3d>(entity)
            .map(|m| m.tint)
            .or(straight.as_ref().map(|s| s.tint))
            .unwrap_or([1.0; 4]),
        model: world
            .get::<Model3d>(entity)
            .map(|m| m.model.clone())
            .or(straight.and_then(|s| s.model)),
        movable: frame.kind == BodyKind::Dynamic && !world.entity(entity).contains::<Fallen>(),
        cut,
        grain: breakable.grain,
        rebar: world.get::<StructurePart>(entity).map_or(0.0, |p| p.rebar),
    };
    let mut rubble = rubble;
    if rubble.shell.is_some()
        && let Ok(matter) = ruins.brittle(&matter_name(world, entity))
    {
        // La boîte creuse avait la masse volumique moyenne ; ses éclats ont celle de la matière.
        rubble.density = matter.density as f32;
    }
    let look = look_of(world, ruins, entity);
    let mut e = world.entity_mut(entity);
    e.remove::<(Breakable, Collider3d, RigidBody3d, Model3d, Fissures)>();
    // Sinon l'objet entier cache encore ce qu'il y a derrière lui jusqu'au prochain pas.
    physics.withdraw(entity);
    // Un mur en morceaux n'étouffe plus les sons, et ce n'est plus une pièce de construction.
    forget(
        &ruins.registry,
        &mut e,
        &["AudioOccluder", "BuildPiece", "Door", "NavObstacle"],
    );
    e.insert((rubble, RubbleShards::default()));
    if let Some(look) = look {
        e.insert(look);
    }
    rebuild(world, physics, ruins, entity, None);
    ruins.overload.remove(&entity);
}

/// Retire des composants d'autres crates, connus par leur nom.
pub(crate) fn forget(
    registry: &se_ecs::ComponentRegistry,
    e: &mut se_ecs::world::EntityWorldMut<'_>,
    names: &[&str],
) {
    for name in names {
        if registry.contains(name) {
            let _ = registry.remove(e, name);
        }
    }
}

/// Élément porteur tombé d'un seul tenant : ce qu'il était, pour le remettre en place.
#[derive(Component, Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fallen {
    /// Place d'origine.
    pub place: Transform3d,
    /// Forme de collision d'origine.
    pub shape: ColliderShape3d,
    /// Densité d'origine (kg/m³).
    pub density: f32,
}

/// Aspect d'un objet que rien ne décrit à part son modèle : celui de sa matière.
fn look_of(world: &World, ruins: &Ruins, entity: Entity) -> Option<Material3d> {
    if world.get::<Material3d>(entity).is_some() {
        return None;
    }
    let real = world.get::<RealMaterial>(entity)?;
    let library = ruins.library.as_ref()?;
    let plan = se_matter::plan_object(
        library,
        &serde_json::Map::new(),
        &real.material,
        Some(&real.finish),
        real.wet,
    )
    .ok()?;
    let (_, value) = plan
        .components
        .into_iter()
        .find(|(name, _)| *name == "Material3d")?;
    serde_json::from_value(value).ok()
}

/// Élan donné par un choc que personne ne simule (balle de fusil, `destruction_hit`) : une fois
/// l'objet rompu, le projectile emporte les morceaux devant lui (choc mou).
fn carry(
    physics: &mut Physics3d,
    ruins: &Ruins,
    target: Entity,
    impact: &Impact,
    failure: &Failure,
) {
    let Some(live) = ruins.live.get(&target) else {
        return;
    };
    let direction = impact.direction.normalize_or_zero();
    let left = 1.0 - (failure.absorbed / failure.energy.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0);
    let bodies = &mut physics.rapier_mut().bodies;
    let near = |i: usize, p: rp::Vector| {
        let away = (from_v(p) - impact.point).reject_from_normalized(direction);
        away.length() - 0.7 * live.pattern.shards[i].radius
    };
    let mut path: Vec<(f32, rp::RigidBodyHandle)> = live
        .bodies
        .iter()
        .enumerate()
        .filter_map(|(i, h)| Some((near(i, bodies.get((*h)?)?.translation()), (*h)?)))
        .collect();
    path.sort_by(|a, b| a.0.total_cmp(&b.0));
    // Le morceau touché, et tous ceux que le projectile rencontre.
    let count = path.iter().take_while(|(d, _)| *d < impact.radius).count();
    path.truncate(count.max(1));
    let mass: f32 = path
        .iter()
        .filter_map(|(_, h)| Some(single(bodies.get(*h)?.mass())))
        .sum();
    let speed = impact.speed * left.sqrt() * impact.mass / (impact.mass + mass).max(1e-6);
    let push = direction * speed;
    for (_, h) in path {
        if let Some(body) = bodies.get_mut(h) {
            let v = body.linvel() + v(push);
            body.set_linvel(v, true);
        }
    }
}

/// Emporte tous les morceaux sur lesquels un corps de rayon `size` passe.
fn sweep_out(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    entity: Entity,
    point: Vec3,
    size: f32,
) {
    let (Some(frame), Some(live)) = (Frame::of(world, entity), ruins.live.get(&entity)) else {
        return;
    };
    let local = frame.rotation.inverse() * (point - frame.center);
    let pattern = live.pattern.clone();
    let hit = |i: &usize| live.held[*i] && pattern.shards[*i].distance(local) < size;
    let free: Vec<usize> = (0..pattern.shards.len()).filter(hit).collect();
    free_with_unsupported(world, physics, ruins, entity, &frame, free);
}

/// Détache `free` et ce qui ne tient plus à rien sans eux.
fn free_with_unsupported(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    entity: Entity,
    frame: &Frame,
    mut free: Vec<usize>,
) -> Vec<usize> {
    let Some(live) = ruins.live.get(&entity) else {
        return Vec::new();
    };
    // Les morceaux d'un élément porteur tiennent par ses joints : la structure en décide.
    if !crate::structure::bearing(world, entity) {
        let held = |i: usize| live.held[i] && !free.contains(&i);
        let falling = live.pattern.unsupported(held);
        free.extend(falling);
    }
    loosen(world, physics, ruins, entity, frame, free)
}

/// Détache les morceaux à moins de `reach` de `local`, puis ceux qui ne tiennent plus à rien.
fn detach(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    entity: Entity,
    frame: &Frame,
    (local, reach, struck): (Vec3, f32, Option<usize>),
) -> Vec<usize> {
    let Some(live) = ruins.live.get_mut(&entity) else {
        return Vec::new();
    };
    let pattern = live.pattern.clone();
    // Une écharde qui passe sous la charge cède, même si son milieu est loin.
    let cut = world
        .get::<Rubble>(entity)
        .map_or((Cut::Blocks, None), |r| (r.cut, r.grain));
    let metric = crate::pattern::metric(cut, 2.0 * half_extents(&frame.shape));
    let away = |i: usize| ((pattern.shards[i].center - local) * metric).length_squared();
    let mut free: Vec<usize> = (0..pattern.shards.len())
        .filter(|&i| live.held[i] && (Some(i) == struck || away(i) <= reach * reach))
        .collect();
    if free.is_empty() {
        // Le morceau le plus proche du choc cède toujours.
        free.extend(
            (0..pattern.shards.len())
                .filter(|&i| live.held[i])
                .min_by(|&a, &b| away(a).total_cmp(&away(b))),
        );
    }
    free_with_unsupported(world, physics, ruins, entity, frame, free)
}

/// Détache les morceaux `free`, encore en place, d'un objet brisé. Renvoie leurs numéros.
pub(crate) fn loosen(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    entity: Entity,
    frame: &Frame,
    mut free: Vec<usize>,
) -> Vec<usize> {
    let Some(live) = ruins.live.get_mut(&entity) else {
        return Vec::new();
    };
    let pattern = live.pattern.clone();
    free.sort_unstable();
    free.dedup();
    free.retain(|i| std::mem::take(&mut live.held[*i]));
    let q = frame.rotation;
    let mut new = Vec::with_capacity(free.len());
    for &i in &free {
        let seat = q * pattern.shards[i].center;
        let state = LooseShard {
            shard: i as u16,
            position: frame.local_center + seat,
            rotation: q.to_array(),
            velocity: frame.velocity + frame.spin.cross(seat),
            spin: frame.spin,
            resting: false,
        };
        physics.remove_static(entity, i as u64);
        live.bodies[i] = Some(release(
            physics,
            entity,
            frame,
            (&pattern, &live.hulls),
            &state,
        ));
        new.push(state);
    }
    if let Some(mut shards) = world.get_mut::<RubbleShards>(entity) {
        shards.loose.extend(new);
        shards.loose.sort_unstable_by_key(|s| s.shard);
    }
    live.seen = stamps(world, entity);
    free
}

/// Freine les morceaux en vol : `v / (1 + k v dt)` est la solution exacte de `dv/dt = −k v²`.
fn slow_in_air(world: &World, physics: &mut Physics3d, ruins: &Ruins, dt: f32) {
    let bodies = &mut physics.rapier_mut().bodies;
    for (entity, live) in &ruins.live {
        let Some(density) = world.get::<Rubble>(*entity).map(|r| r.density) else {
            continue;
        };
        for (shard, handle) in live.pattern.shards.iter().zip(&live.bodies) {
            let Some(body) = handle.and_then(|h| bodies.get_mut(h)) else {
                continue;
            };
            let speed = single(body.linvel().length());
            if speed < BREEZE || body.is_sleeping() || !body.is_dynamic() {
                continue;
            }
            let kept = 1.0 / (1.0 + shard.drag(density) * speed * dt);
            body.set_linvel(body.linvel() * f64::from(kept), false);
        }
    }
}

/// Poussée des liquides sur les morceaux détachés.
fn push_shards(world: &World, physics: &mut Physics3d, ruins: &Ruins, dt: f32, gravity: Vec3) {
    let Some(basins) = world.get_resource::<Basins>().filter(|b| !b.is_empty()) else {
        return;
    };
    let bodies = &mut physics.rapier_mut().bodies;
    for live in ruins.live.values() {
        for (i, handle) in live.bodies.iter().enumerate() {
            let Some(body) = handle.and_then(|h| bodies.get_mut(h)) else {
                continue;
            };
            let shard = &live.pattern.shards[i];
            let at = from_v(body.translation());
            if body.is_sleeping() || !body.is_dynamic() || !basins.near(at, shard.radius) {
                continue;
            }
            let q = from_q(*body.rotation());
            let (lo, hi) = shard.shape.bounds();
            let solid = Solid::convex(
                shard.shape.placed(Vec3::ZERO, q),
                at,
                q,
                0.5 * (hi - lo),
                shard.volume,
            );
            let motion = (from_v(body.linvel()), from_v(body.angvel()));
            if let Some(push) = basins.push(&solid, single(body.mass()), motion, gravity, dt) {
                body.add_force(v(push.force), push.settling);
                body.add_torque(v(push.torque), push.settling);
            }
        }
    }
}

/// Système exclusif : charges posées, état des morceaux et budget.
pub fn after_physics(
    world: &mut World,
    any: &mut QueryState<(), AnyBreakable>,
    limits: &mut QueryState<&'static DestructionSettings>,
) {
    if any.query(world).is_empty() {
        return;
    }
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let limits = settings(world, limits);
    with_ruins(world, |world, physics, ruins| {
        hold_back(physics, ruins);
        settle(world, physics, ruins);
        read_shards(world, physics, ruins);
        check_loads(world, physics, ruins, &limits, gravity);
        enforce_budget(world, physics, ruins, limits.max_debris as usize);
        count(physics, ruins, world);
    });
}

fn place(pose: &rp::Pose) -> (DVec3, Quat) {
    (from_exact(pose.translation), from_q(pose.rotation))
}

fn moved((p, q): (DVec3, Quat), (at, turn): (DVec3, Quat), (far, cosine): (f32, f32)) -> bool {
    p.distance_squared(at) > f64::from(far * far) || q.dot(turn).abs() < cosine
}

/// Un morceau pincé entre deux masses jaillit comme un noyau : le calcul le sort du solide où il
/// est pris, bien plus vite que rien ne l'a poussé. Il garde au plus sa vitesse d'avant, le
/// double de celle de ce qui le touche, et cette marge (m/s).
const SQUIRT: f32 = 3.0;

fn hold_back(physics: &mut Physics3d, ruins: &Ruins) {
    let mut slowed: Vec<(rp::RigidBodyHandle, f32)> = Vec::new();
    for live in ruins.live.values() {
        for (handle, before) in live.bodies.iter().zip(&live.pace) {
            let Some((handle, body)) =
                handle.and_then(|h| Some((h, physics.rapier().bodies.get(h)?)))
            else {
                continue;
            };
            let speed = single(body.linvel().length());
            if speed <= before + SQUIRT {
                continue;
            }
            let Some(&own) = body.colliders().first() else {
                continue;
            };
            let speed_of = |c: rp::ColliderHandle| {
                if let Some((entity, part)) = physics.part_of_collider(c)
                    && let Some(other) = ruins.live.get(&entity)
                {
                    return other.pace.get(part as usize).copied().unwrap_or(0.0);
                }
                let world = physics.rapier();
                let parent = world.colliders.get(c).and_then(rp::Collider::parent);
                let body = parent.and_then(|b| world.bodies.get(b));
                body.map_or(0.0, |b| single(b.linvel().length()))
            };
            let pushed = physics
                .rapier()
                .contact_pairs_with(own)
                .map(|p| {
                    speed_of(if p.collider1 == own {
                        p.collider2
                    } else {
                        p.collider1
                    })
                })
                .fold(0.0_f32, f32::max);
            let most = before + 2.0 * pushed + SQUIRT;
            if speed > most {
                slowed.push((handle, most / speed));
            }
        }
    }
    for (handle, share) in slowed {
        if let Some(body) = physics.rapier_mut().bodies.get_mut(handle) {
            body.set_linvel(body.linvel() * f64::from(share), false);
            body.set_angvel(body.angvel() * f64::from(share), false);
        }
    }
}

/// Freine les morceaux qui remuent dans un tas. Voir [`GRIND`].
fn grind(physics: &mut Physics3d, live: &Live) {
    for (handle, shard) in live.bodies.iter().zip(&live.pattern.shards) {
        let world = physics.rapier_mut();
        let Some(body) = handle.and_then(|h| world.bodies.get(h)) else {
            continue;
        };
        if body.is_sleeping() || !body.is_dynamic() {
            continue;
        }
        let pace = single(body.linvel().length()) + single(body.angvel().length()) * shard.radius;
        let held = pace < GRIND.0
            && body.colliders().first().is_some_and(|c| {
                world
                    .contact_pairs_with(*c)
                    .any(|pair| pair.total_impulse_magnitude() > 0.0)
            });
        let (slide, turn) = if held { (GRIND.1, GRIND.2) } else { (0.0, 0.0) };
        if body.linear_damping() != f64::from(slide)
            && let Some(body) = handle.and_then(|h| world.bodies.get_mut(h))
        {
            body.set_linear_damping(slide.into());
            body.set_angular_damping(turn.into());
        }
    }
}

fn sleepy(world: &World) -> bool {
    world
        .get_resource::<Physics3dConfig>()
        .is_none_or(|c| c.sleep)
}

/// Solides juste sous un morceau ou contre ses côtés : ceux qu'il touche s'il bouge de [`UNDER`]
/// vers eux. Un morceau calé de travers ne tient parfois que par le côté.
fn around(physics: &Physics3d, own: rp::ColliderHandle) -> Vec<(rp::ColliderHandle, DVec3, Quat)> {
    let world = physics.rapier();
    let Some(c) = world.colliders.get(own) else {
        return Vec::new();
    };
    let filter = rp::QueryFilter::default()
        .exclude_collider(own)
        .exclude_sensors()
        .groups(c.collision_groups());
    let step = f64::from(UNDER);
    let mut found: Vec<(rp::ColliderHandle, DVec3, Quat)> = Vec::new();
    for (x, y, z) in [
        (0.0, -step, 0.0),
        (step, 0.0, 0.0),
        (-step, 0.0, 0.0),
        (0.0, 0.0, step),
        (0.0, 0.0, -step),
    ] {
        let mut at = *c.position();
        at.translation += rp::Vector::new(x, y, z);
        for (handle, other) in world.intersect_shape(at, c.shape(), filter) {
            if !found.iter().any(|(h, ..)| *h == handle) {
                let (p, q) = place(other.position());
                found.push((handle, p, q));
            }
        }
    }
    found
}

/// Part de sa vitesse que `striker` donne à un morceau de masse `mass` (kg) en l'emportant avec
/// lui : 1 pour ce que rien n'arrête (véhicule mû par le jeu), presque 0 pour un éclat contre une
/// dalle.
fn weight_against(physics: &Physics3d, striker: rp::ColliderHandle, mass: f64) -> f32 {
    let world = physics.rapier();
    let body = world
        .colliders
        .get(striker)
        .and_then(rp::Collider::parent)
        .and_then(|b| world.bodies.get(b))
        .filter(|b| b.is_dynamic());
    body.map_or(1.0, |b| single(b.mass() / (b.mass() + mass).max(1e-9)))
}

/// Solides qui portent ou calent un morceau : ceux qui le touchent, sans ce qui repose sur lui.
fn holding(physics: &Physics3d, own: rp::ColliderHandle) -> Vec<rp::ColliderHandle> {
    physics
        .rapier()
        .contact_pairs_with(own)
        .filter_map(|pair| {
            // La normale va du premier solide vers le second.
            let (other, side) = if pair.collider1 == own {
                (pair.collider2, -1.0)
            } else {
                (pair.collider1, 1.0)
            };
            let (mut push, mut up) = (0.0, 0.0);
            for m in pair.manifolds() {
                let impulse: rp::Real = m.points.iter().map(|p| p.data.impulse).sum();
                push += impulse;
                up += side * m.data.normal.y * impulse;
            }
            (push > 0.0 && up > -0.5 * push).then_some(other)
        })
        .collect()
}

/// Écart (m) entre un morceau et un solide, négatif s'ils se recouvrent. `None` au-delà de
/// [`UNDER`].
fn gap(physics: &Physics3d, own: rp::ColliderHandle, solid: &rp::Collider) -> Option<f64> {
    let c = physics.rapier().colliders.get(own)?;
    se_physics::rapier3d::parry::query::contact(
        c.position(),
        c.shape(),
        solid.position(),
        solid.shape(),
        f64::from(UNDER),
    )
    .ok()
    .flatten()
    .map(|c| c.dist)
}

/// `solid` porte-t-il encore le morceau, sans s'y enfoncer ? Jamais vrai d'un plateau mû par le
/// jeu (ascenseur, porte) : ce qu'il porte repart dès qu'il bouge.
fn still_under(physics: &Physics3d, own: rp::ColliderHandle, solid: &rp::Collider) -> bool {
    let driven = solid
        .parent()
        .and_then(|b| physics.rapier().bodies.get(b))
        .is_some_and(rp::RigidBody::is_kinematic);
    !driven && gap(physics, own, solid).is_some_and(|d| d > -SUNK)
}

/// Fige les morceaux qui ne vont plus nulle part et libère ceux qui perdent un appui ou
/// reçoivent un choc. Voir [`Rest`].
fn settle(world: &World, physics: &mut Physics3d, ruins: &mut Ruins) {
    if !sleepy(world) {
        return;
    }
    let basins = world.get_resource::<Basins>().filter(|b| !b.is_empty());
    let speed_of = |physics: &Physics3d, c: rp::ColliderHandle| {
        physics
            .rapier()
            .colliders
            .get(c)
            .and_then(rp::Collider::parent)
            .and_then(|b| physics.rapier().bodies.get(b))
            .filter(|b| !b.is_sleeping() && !b.is_fixed())
            .map_or(0.0, |b| single(b.linvel().length()))
    };
    for live in ruins.live.values_mut() {
        grind(physics, live);
        for (i, (handle, rest)) in live.bodies.iter().zip(&mut live.rest).enumerate() {
            let Some((handle, body)) =
                handle.and_then(|h| Some((h, physics.rapier().bodies.get(h)?)))
            else {
                continue;
            };
            let Some(&own) = body.colliders().first() else {
                continue;
            };
            let touching = || {
                physics
                    .rapier()
                    .contact_pairs_with(own)
                    .filter(|pair| pair.total_impulse_magnitude() > 0.0)
                    .map(|pair| {
                        if pair.collider1 == own {
                            pair.collider2
                        } else {
                            pair.collider1
                        }
                    })
            };
            if std::mem::take(&mut rest.laid) {
                rest.supports = Some(around(physics, own));
            }
            if let Some(supports) = &rest.supports {
                let lost = supports.is_empty()
                    || supports.iter().any(|(c, at, turn)| {
                        physics.rapier().colliders.get(*c).is_none_or(|solid| {
                            let now = place(solid.position());
                            moved(now, (*at, *turn), SUPPORT)
                                && (moved(now, (*at, *turn), SLIDE)
                                    || !still_under(physics, own, solid))
                        })
                    });
                let struck = |c| {
                    let speed = speed_of(physics, c);
                    speed > TOUCH && speed * weight_against(physics, c, body.mass()) > 0.5 * TOUCH
                };
                if lost || touching().any(struck) {
                    rest.supports = None;
                    rest.ticks = 0;
                    rest.around.2 = 0;
                    if let Some(body) = physics.rapier_mut().bodies.get_mut(handle) {
                        body.set_body_type(rp::RigidBodyType::Dynamic, true);
                    }
                }
                continue;
            }
            if body.is_sleeping() {
                continue;
            }
            let now = place(body.position());
            let radius = live.pattern.shards[i].radius;
            let pace = single(body.linvel().length()) + single(body.angvel().length()) * radius;
            rest.slow = if pace < GRIND.0 {
                rest.slow.saturating_add(1)
            } else {
                0
            };
            let wide = (1.0 + f32::from(rest.slow) / CREEP.0).min(CREEP.1);
            let half_angle = (0.5 * STAY / radius).min(0.028) * wide;
            // Développement du cosinus : même résultat sur toutes les machines.
            let limits = (STAY * wide, 1.0 - 0.5 * half_angle * half_angle);
            if moved(now, (rest.around.0, rest.around.1), SLIDE) {
                rest.around = (now.0, now.1, 0);
            }
            rest.around.2 = rest.around.2.saturating_add(1);
            let wedged = rest.around.2 >= WEDGED;
            if !wedged && moved(now, (rest.place, rest.turn), limits) {
                (rest.place, rest.turn) = now;
                rest.ticks = 0;
                continue;
            }
            rest.ticks = rest.ticks.saturating_add(1);
            let needed = if radius < 0.3 {
                STAY_TICKS
            } else {
                2 * STAY_TICKS
            };
            if (rest.ticks < needed && !wedged)
                || basins.is_some_and(|b| b.near(now.0.as_vec3(), 1.0))
            {
                continue;
            }
            let supports: Vec<rp::ColliderHandle> = holding(physics, own);
            if supports.is_empty() || supports.iter().any(|c| speed_of(physics, *c) > TOUCH) {
                continue;
            }
            let sunk = |c: rp::ColliderHandle| {
                let solid = physics.rapier().colliders.get(c);
                let mobile = |s: &&rp::Collider| {
                    let body = s.parent().and_then(|b| physics.rapier().bodies.get(b));
                    body.is_some_and(rp::RigidBody::is_dynamic)
                };
                solid
                    .filter(mobile)
                    .and_then(|s| gap(physics, own, s))
                    .is_some_and(|d| d < -SUNK)
            };
            if rest.ticks < needed && rest.around.2 < 2 * WEDGED && touching().any(sunk) {
                continue;
            }
            rest.supports = Some(
                supports
                    .into_iter()
                    .filter_map(|c| {
                        let (p, q) = place(physics.rapier().colliders.get(c)?.position());
                        Some((c, p, q))
                    })
                    .collect(),
            );
            if let Some(body) = physics.rapier_mut().bodies.get_mut(handle) {
                body.set_linvel(rp::Vector::ZERO, false);
                body.set_angvel(rp::Vector::ZERO, false);
                body.set_body_type(rp::RigidBodyType::Fixed, false);
            }
        }
    }
}

/// Recopie la pose des morceaux dans l'ECS.
fn read_shards(world: &mut World, physics: &mut Physics3d, ruins: &mut Ruins) {
    let bodies = &mut physics.rapier_mut().bodies;
    for (entity, live) in &mut ruins.live {
        let Some(mut shards) = world.get_mut::<RubbleShards>(*entity) else {
            continue;
        };
        let mut changed = false;
        for s in &mut shards.bypass_change_detection().loose {
            let handle = live.bodies.get(usize::from(s.shard)).copied().flatten();
            let Some(body) = handle.and_then(|h| bodies.get_mut(h)) else {
                continue;
            };
            body.reset_forces(false);
            body.reset_torques(false);
            let i = usize::from(s.shard);
            if live.pattern.shards[i].radius < CRUMB.0 && !body.is_sleeping() {
                let slow = single(body.linvel().length()) < 0.5 * TREMBLE;
                live.calm[i] = if slow { live.calm[i] + 1 } else { 0 };
                if live.calm[i] >= CRUMB.1 {
                    live.calm[i] = 0;
                    body.sleep();
                }
            }
            let resting = body.is_sleeping() || !body.is_dynamic();
            if resting && s.resting {
                continue;
            }
            changed = true;
            s.position = (from_exact(body.translation()) - live.origin).as_vec3();
            s.rotation = from_q(*body.rotation()).to_array();
            s.velocity = from_v(body.linvel());
            s.spin = from_v(body.angvel());
            s.resting = resting;
        }
        if changed {
            shards.set_changed();
        }
        live.seen = stamps(world, *entity);
    }
}

/// Charge qu'un contact met sur un objet.
#[derive(Debug, Clone, Copy, Default)]
struct Load {
    force: Vec3,
    point: Vec3,
    spread: f32,
}

/// Poids et poussées sur `entity`, hors chocs : un corps qui arrive vite est déjà jugé avant.
fn load_on(physics: &Physics3d, entity: Entity, dynamic: bool) -> Option<Load> {
    let own = physics.collider_of(entity)?;
    let world = physics.rapier();
    let h = single(world.integration_parameters.dt);
    if h <= 0.0 {
        return None;
    }
    let speed = |c: rp::ColliderHandle, at: rp::Vector| {
        world
            .colliders
            .get(c)
            .and_then(rp::Collider::parent)
            .and_then(|b| world.bodies.get(b))
            .map_or(rp::Vector::ZERO, |b| b.velocity_at_point(at))
    };
    let mut total = Load::default();
    let mut points: Vec<(Vec3, f32)> = Vec::new();
    let mut burden = Burden::new(world);
    // Le plus fort appui tel que mesuré, et ce que des morceaux posés pressent de trop.
    let (mut measured, mut wedge) = (Vec3::ZERO, Vec3::ZERO);
    for pair in world.contact_pairs_with(own) {
        let first = pair.collider1 == own;
        let other = if first {
            pair.collider2
        } else {
            pair.collider1
        };
        let impulse = pair.total_impulse();
        // La normale va du premier vers le second.
        let sign = if first { -1.0 } else { 1.0 };
        let force = from_v(impulse) * (sign / h);
        if force == Vec3::ZERO {
            continue;
        }
        let Some(pose) = world
            .colliders
            .get(pair.collider1)
            .map(rp::Collider::position)
        else {
            continue;
        };
        let Some(rigid) = pair.rigid() else {
            continue;
        };
        let mut here: Vec<(Vec3, f32)> = Vec::new();
        for m in rigid.solver_manifolds() {
            for p in &m.points {
                let at = *pose * p.local_p1;
                if single((speed(other, at) - speed(own, at)).length()) > TOUCH {
                    here.clear();
                    break;
                }
                here.push((from_v(at), single(p.data.impulse)));
            }
        }
        if here.is_empty() {
            continue;
        }
        let raw = force;
        let force = force * single(burden.share(own, other, f64::from(force.length())));
        if dynamic {
            if raw.dot(from_v(world.gravity)) > 0.0 {
                wedge += raw * single(burden.excess(other, f64::from(raw.length())));
            }
            // Un objet mobile est pris entre ses appuis : c'est le plus fort qui compte.
            if force.length_squared() > total.force.length_squared() {
                total.force = force;
                measured = raw;
                points = here;
            }
        } else {
            total.force += force;
            points.extend(here);
        }
    }
    let weight: f32 = points.iter().map(|p| p.1).sum();
    if weight <= 0.0 {
        return None;
    }
    // L'appui d'en face renvoie aussi ce trop-plein : il ne vient d'aucun poids.
    if wedge != Vec3::ZERO {
        let real = measured.length() + wedge.dot(measured.normalize_or_zero()).min(0.0);
        total.force = total.force.clamp_length_max(real.max(0.0));
    }
    total.point = points.iter().map(|(p, w)| *p * *w).sum::<Vec3>() / weight;
    total.spread = points
        .iter()
        .map(|(p, w)| p.distance_squared(total.point) * w / weight)
        .sum::<f32>()
        .sqrt();
    Some(total)
}

fn check_loads(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    limits: &DestructionSettings,
    gravity: Vec3,
) {
    let mut query = world.query_filtered::<Entity, With<Breakable>>();
    let mut all: Vec<Entity> = query.iter(world).collect();
    all.sort_unstable();
    let mut broke = false;
    for entity in all {
        // Un élément porteur est jugé avec son bâtiment.
        if crate::structure::bearing(world, entity) {
            continue;
        }
        if crate::structure::bends(world, ruins.library.as_ref(), entity) {
            continue;
        }
        let (Some(frame), Some(resistance)) = (
            Frame::of(world, entity),
            known_resistance(world, ruins, entity),
        ) else {
            if !ruins.problems.contains_key(&entity) {
                ruins.problem(
                    world,
                    entity,
                    "« Breakable » sans « Collider3d » : ajouter une forme de collision".to_owned(),
                );
            }
            continue;
        };
        if resistance.matter().laminated && world.get::<Fissures>(entity).is_some() {
            // Fissuré, il tient par son film.
            continue;
        }
        let load = load_on(physics, entity, frame.kind == BodyKind::Dynamic);
        let axis = frame.axis();
        let top = half_extents(&frame.shape).y;
        let mut strained = None;
        let by_load = load.and_then(|l| {
            let across = l.force.dot(axis).abs();
            let along = (l.force - axis * l.force.dot(axis)).length();
            let local = frame.rotation.inverse() * (l.point - frame.center);
            let height = (local.y + top).max(0.0);
            let share = |r: &Resistance, force: f32| {
                force / r.breaking_force(f64::from(l.spread), f64::from(height)) as f32
            };
            let ratio = share(&resistance, across).max(share(&resistance.edgewise(), along));
            let push = (frame.rotation.inverse() * l.force).normalize_or_zero();
            strained = Some((ratio, local, push));
            resistance
                .load(across, l.spread, height)
                .or_else(|| resistance.edgewise().load(along, l.spread, height))
                .map(|f| (f, l.point, local))
        });
        let failure = by_load.or_else(|| {
            let facing = gravity.normalize_or_zero().dot(axis).abs();
            (frame.kind == BodyKind::Fixed && resistance.crumbles(gravity.length(), facing)).then(
                || {
                    let failure = Failure {
                        force: frame.mass() * gravity.length(),
                        radius: f32::MAX,
                        energy: 0.0,
                        absorbed: 0.0,
                        crushed: 0.0,
                    };
                    (failure, frame.center, Vec3::ZERO)
                },
            )
        });
        let (ratio, spot, push) = strained.unwrap_or_default();
        let tired = (strained.is_some() || ruins.peaks.contains_key(&entity))
            && strain(world, ruins, entity, &resistance, (ratio, spot, push));
        let failure = failure.or_else(|| {
            tired.then(|| {
                let failure = Failure {
                    force: 0.0,
                    radius: 0.5 * half_extents(&frame.shape).max_element(),
                    energy: 0.0,
                    absorbed: 0.0,
                    crushed: 0.0,
                };
                (failure, frame.center, Vec3::ZERO)
            })
        });
        let Some((failure, point, local)) = failure else {
            ruins.overload.remove(&entity);
            continue;
        };
        let ticks = ruins.overload.entry(entity).or_insert(0);
        *ticks += 1;
        if *ticks < OVERLOAD_TICKS && !tired {
            continue;
        }
        if resistance.matter().laminated {
            let impact = Impact {
                point,
                direction: frame.rotation * push,
                speed: 0.0,
                mass: 0.0,
                radius: 1.0,
                young: DEFAULT_YOUNG,
            };
            if let Some(kept) = star(world, entity, (&resistance, &failure, local, &impact)) {
                report(
                    world,
                    ruins,
                    (entity, None, "cracked"),
                    (&kept, point, 0.0, 0),
                );
                continue;
            }
        }
        let detached = shatter(
            world,
            physics,
            ruins,
            limits,
            entity,
            (&resistance, &failure, local, None),
        );
        report(
            world,
            ruins,
            (entity, None, if tired { "fatigue" } else { "load" }),
            (&failure, point, 0.0, detached),
        );
        broke = true;
    }
    ruins
        .peaks
        .retain(|e, _| world.get::<Breakable>(*e).is_some());
    if broke {
        physics.refresh_queries();
    }
}

/// Retire les morceaux en trop : d'abord les plus anciens au repos, puis les plus anciens.
fn enforce_budget(world: &mut World, physics: &mut Physics3d, ruins: &mut Ruins, max: usize) {
    let mut all: Vec<(bool, bool, u64, u16, Entity)> = Vec::new();
    for entity in ruins.live.keys() {
        let (Some(rubble), Some(shards)) = (
            world.get::<Rubble>(*entity),
            world.get::<RubbleShards>(*entity),
        ) else {
            continue;
        };
        let center = world.get::<Transform3d>(*entity).map(|t| {
            let at = t.position();
            (at - local_origin(at)).as_vec3()
        });
        all.extend(shards.loose.iter().map(|s| {
            let away = (s.position - center.unwrap_or_default()).abs();
            let lost = !away.is_finite() || away.max_element() > FAR || s.position.y < ABYSS;
            (!lost, !s.resting, rubble.broken_at, s.shard, *entity)
        }));
    }
    let lost = all.iter().filter(|s| !s.0).count();
    let excess = all.len().saturating_sub(max).max(lost);
    if excess == 0 {
        return;
    }
    all.sort_unstable();
    let mut by_entity: BTreeMap<Entity, Vec<u16>> = BTreeMap::new();
    for (.., shard, entity) in all.into_iter().take(excess) {
        by_entity.entry(entity).or_default().push(shard);
    }
    for (entity, gone) in by_entity {
        let Some(live) = ruins.live.get_mut(&entity) else {
            continue;
        };
        for i in &gone {
            if let Some(handle) = live.bodies[usize::from(*i)].take() {
                physics.remove_part(handle);
            }
        }
        if let Some(mut shards) = world.get_mut::<RubbleShards>(entity) {
            shards.loose.retain(|s| !gone.contains(&s.shard));
            shards.gone.extend(gone);
            shards.gone.sort_unstable();
        }
        live.seen = stamps(world, entity);
    }
}

fn count(physics: &Physics3d, ruins: &mut Ruins, world: &World) {
    let mut s = RuinStats {
        rubbles: ruins.live.len(),
        ..RuinStats::default()
    };
    for (entity, live) in &ruins.live {
        s.held += live.held.iter().filter(|h| **h).count();
        for handle in live.bodies.iter().flatten() {
            s.loose += 1;
            let awake = physics.rapier().bodies.get(*handle);
            s.moving += usize::from(awake.is_some_and(|b| b.is_dynamic() && !b.is_sleeping()));
        }
        s.removed += world
            .get::<RubbleShards>(*entity)
            .map_or(0, |r| r.gone.len());
    }
    ruins.stats = s;
}

/// Affaiblit un objet (chaleur, eau, usure) : `strength` devient la part de résistance qui
/// reste, sans jamais remonter. Il cède de lui-même quand la charge posée dessus ou son poids
/// dépasse ce qu'il peut encore porter. Renvoie `false` si l'objet n'est pas cassable.
pub fn weaken(world: &mut World, entity: Entity, strength: f32) -> bool {
    let strength = strength.clamp(0.0, 1.0);
    let Ok(mut e) = world.get_entity_mut(entity) else {
        return false;
    };
    if let Some(mut b) = e.get_mut::<Breakable>() {
        if strength < b.strength {
            b.strength = strength;
        }
        return true;
    }
    if let Some(mut r) = e.get_mut::<Rubble>() {
        if strength < r.strength {
            r.strength = strength;
        }
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::components::Cut;

    #[test]
    fn the_faces_of_a_cut_give_the_same_solid_as_the_hull_of_its_points() {
        let (mut closed, mut all) = (0, 0);
        for (cut, half) in [
            (Cut::Radial, Vec3::new(0.6, 0.7, 0.003)),
            (Cut::Dice(60), Vec3::new(0.6, 0.7, 0.003)),
            (Cut::Splinters, Vec3::new(0.75, 0.015, 0.1)),
            (Cut::Blocks, Vec3::new(1.5, 1.1, 0.1)),
        ] {
            for seed in 0..40 {
                let pattern = Pattern::new(&Rubble {
                    shape: ColliderShape3d::Box { half_extents: half },
                    seed,
                    cut,
                    ..crate::pattern::tests::wall(40)
                });
                for shard in &pattern.shards {
                    all += 1;
                    closed += usize::from(shard.shape.closed_mesh().is_some());
                    let points: Vec<_> = shard.shape.points().iter().map(|p| v(*p)).collect();
                    let known = hull(&shard.shape).unwrap();
                    let sought = rp::SharedShape::convex_hull(&points).unwrap();
                    let (known, sought) = (known.mass_properties(1.0), sought.mass_properties(1.0));
                    let gap = known.mass() / sought.mass() - 1.0;
                    assert!(gap.abs() < 1e-4, "{cut:?}, graine {seed} : {gap}");
                    let gap = known.local_com.distance(sought.local_com);
                    assert!(gap < 1e-5, "{cut:?}, graine {seed} : {gap} m");
                }
            }
        }
        println!("{closed} morceaux fermés sur {all}");
        assert!(closed * 100 > all * 90, "{closed} sur {all}");
    }
}
