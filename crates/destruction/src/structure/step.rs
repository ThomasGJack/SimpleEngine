//! À chaque tick, après la physique : charges posées, équilibre des bâtiments, ruptures, et
//! chute de ce qui ne tient plus.
//!
//! Un bâtiment immobile et sans charge nouvelle ne coûte que la lecture de ses contacts.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use glam::{DMat3, DVec3, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_ecs::change_detection::{DetectChanges, Tick};
use se_ecs::entity::Entity;
use se_ecs::query::{QueryState, With, Without};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{Heat, Model3d, RealMaterial, Transform3d};
use se_matter::Library;
use se_physics::rapier3d::prelude as rp;
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, Physics3d, Physics3dConfig, QueryFilter3d, RigidBody3d,
};

use super::bent;
use super::blast::{Wave, equivalent_force, inertia};
use super::law::{CONCRETE_ROTATION, Law, Mode};
use super::matrix::Six;
use super::model::{Building, Outcome};
use super::shape::{Block3, Part, TOUCH, plane_between};
use crate::burden::Burden;
use crate::components::{
    Anchors, Breakable, Crack, CrackKind, CrackLook, Cut, DestructionSettings, Fissure, Fissures,
    Rubble, Straight, StructurePart, StructureWear,
};
use crate::step::{
    BreakReport, Fallen, Frame, Ruins, break_up, forget, loosen, matter_name, modified, settings,
    sound_loose, with_ruins,
};
use crate::strength::{Failure, Impact};

/// Travail d'un tick, en blocs de matrice : au-delà, le calcul continue au tick suivant. Le
/// résultat ne dépend pas de la vitesse de la machine.
const WORK: usize = 60_000;
/// Pas de calcul d'un même bâtiment dans un tick.
const ROUNDS: usize = 8;
/// Frottement d'un élément posé sur un autre (béton, bois, acier : 0,4 à 0,6, EN 1992-1-1).
const FRICTION: f64 = 0.5;
/// Durée la plus longue (ticks) pendant laquelle un souffle attend l'équilibre d'un bâtiment.
const WAVE_TICKS: u32 = 20;
/// Part d'une nouvelle charge prise à chaque tick : le solveur de contacts tremble un peu.
const FOLLOW: f64 = 0.35;
/// Ticks pendant lesquels un contact doit durer pour être une charge. Un heurt plus bref n'a que
/// son énergie, jugée avec les chocs : le compter comme un poids posé le grossirait.
const LASTING: usize = 4;
/// Au-dessus de cette vitesse (m/s), un contact est un choc, jugé ailleurs.
const SETTLED: f32 = 0.5;
/// Jeu laissé autour d'un élément qui se détache (m).
const PLAY: f32 = 0.01;
/// Écart de résistance qui demande un nouveau calcul.
const STRENGTH_STEP: f32 = 0.02;
/// Pli (rad) à partir duquel la forme d'un élément change à l'écran.
const VISIBLE: f64 = 0.01;

/// Poussée extérieure sur un élément porteur.
#[derive(Debug, Clone, Copy)]
struct Push {
    entity: Entity,
    point: DVec3,
    force: DVec3,
    /// Ticks restants.
    ticks: u32,
    /// Souffle d'une explosion : gardé jusqu'à ce que l'équilibre soit trouvé, puis retiré.
    wave: bool,
}

struct Known {
    stamp: [Tick; 5],
    strength: f32,
    held: usize,
    part: Part,
    /// Charge des contacts, lissée, par cellule.
    load: Vec<Six>,
    /// Contacts des derniers ticks, un tableau de cellules par tick.
    recent: [Vec<Six>; LASTING],
    /// Dernière usure écrite : une autre vient d'une réparation ou d'une annulation.
    wear: Tick,
    /// Usure à relire.
    healed: bool,
    /// Le souffle en cours le chasse de ses appuis.
    kicked: bool,
}

struct Entry {
    entities: Vec<Entity>,
    building: Building,
    fresh: bool,
}

/// Compteurs des structures.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize)]
pub struct StructureStats {
    /// Bâtiments.
    pub buildings: usize,
    /// Éléments porteurs.
    pub parts: usize,
    /// Joints encore bons.
    pub links: usize,
    /// Bâtiments encore en calcul.
    pub busy: usize,
    /// Éléments tombés depuis le début.
    pub fallen: usize,
}

/// Bâtiments de la scène (ressource). Tout se reconstruit à partir de l'ECS.
#[derive(Resource, Default)]
pub struct Structures {
    parts: BTreeMap<Entity, Known>,
    entries: Vec<Entry>,
    laws: HashMap<String, Result<Arc<Law>, String>>,
    decor: BTreeMap<Entity, Block3>,
    decor_seen: Option<Tick>,
    pushes: Vec<Push>,
    blasts: Vec<(Vec3, f64)>,
    fallen: usize,
    problems: Vec<(Entity, String)>,
}

/// État d'un élément porteur, pour les outils.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PartState {
    /// Part de sa résistance employée par le joint le plus chargé.
    pub used: f64,
    /// Ce qui céderait en premier.
    pub weakest: Mode,
    /// Effort normal le plus fort (N), compression négative.
    pub axial: f64,
    /// Moment le plus fort (N·m).
    pub moment: f64,
    /// Charge posée dessus, sans son poids (kg).
    pub carried_kg: f64,
    /// Poids propre (kg).
    pub mass_kg: f64,
    /// Plus grand déplacement calculé (m).
    pub sag: f64,
    /// Joints rompus et pliés.
    pub broken_links: usize,
    /// Plis et rotules.
    pub hinges: usize,
    /// Joints qui le tiennent encore.
    pub links: usize,
}

impl Structures {
    /// Compteurs.
    #[must_use]
    pub fn stats(&self) -> StructureStats {
        StructureStats {
            buildings: self.entries.len(),
            parts: self.parts.len(),
            links: self
                .entries
                .iter()
                .flat_map(|e| &e.building.links)
                .filter(|l| !l.broken)
                .count(),
            busy: self
                .entries
                .iter()
                .filter(|e| !e.building.settled())
                .count(),
            fallen: self.fallen,
        }
    }

    /// Éléments qui ne peuvent pas porter, avec le remède.
    pub fn problems(&self) -> impl Iterator<Item = (Entity, &str)> {
        self.problems.iter().map(|(e, t)| (*e, t.as_str()))
    }

    /// Entités du bâtiment de `entity`.
    #[must_use]
    pub fn building_of(&self, entity: Entity) -> Option<&[Entity]> {
        self.entries
            .iter()
            .find(|e| e.entities.contains(&entity))
            .map(|e| e.entities.as_slice())
    }

    /// Bâtiments : les entités de chacun.
    pub fn buildings(&self) -> impl Iterator<Item = &[Entity]> {
        self.entries.iter().map(|e| e.entities.as_slice())
    }

    /// État de l'élément `entity`.
    #[must_use]
    pub fn state(&self, entity: Entity) -> Option<PartState> {
        let known = self.parts.get(&entity)?;
        let (entry, p) = self.find(entity)?;
        let b = &entry.building;
        let own = b.first[p]..b.first[p] + known.part.cells();
        let mut out = PartState {
            used: 0.0,
            weakest: Mode::Bending,
            axial: 0.0,
            moment: 0.0,
            carried_kg: known.part.load
                + known.load.iter().map(|l| -l[1]).sum::<f64>().max(0.0) / 9.81,
            mass_kg: known.part.mass(),
            sag: b.moves[own.clone()]
                .iter()
                .map(|m| (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt())
                .fold(0.0, f64::max),
            broken_links: 0,
            hinges: 0,
            links: 0,
        };
        for l in &b.links {
            if !own.contains(&l.a) && !l.b.is_some_and(|b| own.contains(&b)) {
                continue;
            }
            if l.broken {
                out.broken_links += 1;
                continue;
            }
            out.links += 1;
            out.hinges += usize::from(l.turn > 1e-3);
            // Une rotule reste à sa limite sans céder ; un appui posé ne « s'emploie » pas.
            if !l.resting() && l.demand.worst() > out.used {
                out.used = l.demand.worst();
                out.weakest = l.demand.worst_mode();
            }
            if l.forces.axial.abs() > out.axial.abs() {
                out.axial = l.forces.axial;
            }
            out.moment = out
                .moment
                .max(l.forces.bending[0].abs())
                .max(l.forces.bending[1].abs());
        }
        Some(out)
    }

    fn find(&self, entity: Entity) -> Option<(&Entry, usize)> {
        self.entries.iter().find_map(|e| {
            let p = e.entities.iter().position(|x| *x == entity)?;
            Some((e, p))
        })
    }

    /// Pousse un élément pendant `ticks`, en un point (monde), en newtons.
    pub fn push(&mut self, entity: Entity, point: DVec3, force: Vec3, ticks: u32) {
        self.pushes.push(Push {
            entity,
            point,
            force: force.as_dvec3(),
            ticks,
            wave: false,
        });
    }

    /// Explosion de `tnt` kg de TNT au prochain tick (se_gas en fait partir une pour chaque onde
    /// de choc).
    pub fn explode(&mut self, at: Vec3, tnt: f64) {
        self.blasts.push((at, tnt));
    }

    fn law(&mut self, library: &Library, name: &str) -> Result<Arc<Law>, String> {
        self.laws
            .entry(name.to_owned())
            .or_insert_with(|| Law::of(library, name).map(Arc::new))
            .clone()
    }
}

/// `true` si `entity` est un élément porteur en place (entier ou en partie brisé).
pub fn bearing(world: &World, entity: Entity) -> bool {
    let Ok(e) = world.get_entity(entity) else {
        return false;
    };
    if !e.contains::<StructurePart>() || e.contains::<Fallen>() {
        return false;
    }
    if let Some(r) = e.get::<Rubble>() {
        return !r.movable && r.anchors != Anchors::None;
    }
    e.get::<RigidBody3d>()
        .is_none_or(|b| b.kind == BodyKind::Fixed)
}

/// `true` si l'élément est d'un métal qui plie au lieu de se briser.
pub(crate) fn bends(world: &World, library: Option<&Library>, entity: Entity) -> bool {
    world.get::<StructurePart>(entity).is_some()
        && library
            .and_then(|l| l.material(&matter_name(world, entity)).ok())
            .is_some_and(|m| {
                m.family == "metal" && !m.id.starts_with("cast_iron_gjl") && m.id != "cast_iron"
            })
}

/// Ajoute le calcul des structures après la physique et la casse.
pub(crate) fn install(engine: &mut Engine) {
    engine.world.init_resource::<Structures>();
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("structures", |world, _| {
            world.insert_resource(Structures::default());
        });
    engine.add_fixed_systems(structure_step.after(crate::step::after_physics));
}

/// Système exclusif : un tick des structures.
pub fn structure_step(
    world: &mut World,
    any: &mut QueryState<(), With<StructurePart>>,
    limits: &mut QueryState<&'static DestructionSettings>,
) {
    if any.query(world).is_empty() {
        if world
            .get_resource::<Structures>()
            .is_some_and(|s| !s.parts.is_empty() || !s.entries.is_empty())
        {
            world.insert_resource(Structures::default());
        }
        return;
    }
    let gravity = world
        .get_resource::<Physics3dConfig>()
        .map_or(se_physics::DEFAULT_GRAVITY_3D, |c| c.gravity);
    let limits = settings(world, limits);
    world.resource_scope(|world, mut all: se_ecs::world::Mut<Structures>| {
        with_ruins(world, |world, physics, ruins| {
            refresh(world, physics, ruins, &mut all);
            solve(world, physics, ruins, &mut all, gravity, &limits);
        });
    });
}

fn block_of(frame: &Frame) -> Option<Block3> {
    let ColliderShape3d::Box { half_extents } = &frame.shape else {
        return None;
    };
    Some(Block3 {
        center: frame.place_of(Vec3::ZERO),
        turn: DMat3::from_quat(frame.rotation.as_dquat()),
        half: half_extents.as_dvec3(),
    })
}

fn stamps(world: &World, entity: Entity) -> [Tick; 5] {
    let bent = world
        .get::<StructureWear>(entity)
        .is_some_and(|w| w.straight.is_some());
    [
        modified::<Transform3d>(world, entity),
        // La forme d'un élément plié suit le calcul : elle ne le relance pas.
        if bent {
            Tick::new(0)
        } else {
            modified::<Collider3d>(world, entity)
        },
        modified::<RealMaterial>(world, entity),
        modified::<StructurePart>(world, entity),
        if world.get::<Rubble>(entity).is_some() {
            Tick::new(1)
        } else {
            Tick::new(0)
        },
    ]
}

/// Cellule de chaque morceau d'un élément brisé.
fn cell_of_shards(world: &World, ruins: &Ruins, entity: Entity, part: &Part) -> Vec<usize> {
    let (Some(live), Some(frame)) = (ruins.live.get(&entity), Frame::of(world, entity)) else {
        return Vec::new();
    };
    let sliced = world
        .get::<Rubble>(entity)
        .is_some_and(|r| matches!(r.cut, Cut::Slices(_)));
    if sliced && live.pattern.shards.len() == part.cells() {
        return (0..part.cells()).collect();
    }
    live.pattern
        .shards
        .iter()
        .map(|s| part.cell_at(frame.place_of(s.center)))
        .collect()
}

/// Relit un élément depuis l'ECS.
fn read_part(
    world: &World,
    ruins: &Ruins,
    all: &mut Structures,
    entity: Entity,
) -> Result<Part, String> {
    let settings = world
        .get::<StructurePart>(entity)
        .cloned()
        .unwrap_or_default();
    let frame = Frame::of(world, entity)
        .ok_or("élément porteur sans « Collider3d » : lui donner une forme box")?;
    let straight = world
        .get::<StructureWear>(entity)
        .and_then(|w| w.straight.clone());
    let block = match straight {
        Some(s) => {
            let t = world
                .get::<Transform3d>(entity)
                .copied()
                .unwrap_or_default();
            Block3 {
                center: t.position() + (frame.rotation * s.offset).as_dvec3(),
                turn: DMat3::from_quat(frame.rotation.as_dquat()),
                half: s.half.as_dvec3(),
            }
        }
        None => block_of(&frame)
            .ok_or("un élément porteur est une boîte (« box ») : poteau, poutre, dalle ou mur")?,
    };
    let library = ruins
        .library
        .as_ref()
        .ok_or("bibliothèque de matériaux illisible")?;
    let law = all.law(library, &matter_name(world, entity))?;
    let (strength, joint, shell) =
        match (world.get::<Breakable>(entity), world.get::<Rubble>(entity)) {
            (Some(b), _) => (b.strength, b.joint, b.shell),
            (_, Some(r)) => (r.strength, r.joint, r.shell),
            _ => return Err("élément porteur sans « Breakable » (outil structure_part)".to_owned()),
        };
    let mut part = Part {
        block,
        law,
        shell: shell.map(f64::from),
        rebar: f64::from(settings.rebar),
        tie: f64::from(settings.tie.unwrap_or(settings.rebar)),
        joint: joint.map(|j| f64::from(j) * 1e6),
        resting: settings.resting,
        strength: f64::from(strength * heated(world, entity)),
        load: f64::from(settings.load),
        share: Vec::new(),
    };
    if let Some(live) = ruins.live.get(&entity) {
        let cells = cell_of_shards(world, ruins, entity, &part);
        let n = part.cells();
        let (mut whole, mut held) = (vec![0.0_f64; n], vec![0.0_f64; n]);
        for ((s, c), h) in live.pattern.shards.iter().zip(&cells).zip(&live.held) {
            whole[*c] += f64::from(s.volume);
            if *h {
                held[*c] += f64::from(s.volume);
            }
        }
        part.share = whole
            .iter()
            .zip(&held)
            .map(|(w, h)| if *w > 0.0 { h / w } else { 0.0 })
            .collect();
    }
    Ok(part)
}

fn strength_of(world: &World, entity: Entity) -> f32 {
    let own = world
        .get::<Breakable>(entity)
        .map(|b| b.strength)
        .or_else(|| world.get::<Rubble>(entity).map(|r| r.strength))
        .unwrap_or(1.0);
    own * heated(world, entity)
}

/// Part de résistance que la chaleur et le feu laissent (phase 154) : un acier la retrouve en
/// refroidissant.
fn heated(world: &World, entity: Entity) -> f32 {
    world.get::<Heat>(entity).map_or(1.0, |h| h.strength)
}

fn box_around(b: &Block3) -> (DVec3, DVec3) {
    let r = DVec3::new(b.reach(DVec3::X), b.reach(DVec3::Y), b.reach(DVec3::Z))
        + DVec3::splat(2.0 * TOUCH);
    (b.center - r, b.center + r)
}

fn overlap(a: &(DVec3, DVec3), b: &(DVec3, DVec3)) -> bool {
    a.0.cmple(b.1).all() && b.0.cmple(a.1).all()
}

/// Décor fixe en forme de boîte ; renvoie les zones où il a changé.
fn read_decor(world: &mut World, all: &mut Structures) -> Vec<(DVec3, DVec3)> {
    let now = world.change_tick();
    let seen = all.decor_seen.replace(now);
    let mut query = world.query_filtered::<(
        Entity,
        se_ecs::world::Ref<Transform3d>,
        se_ecs::world::Ref<Collider3d>,
        Option<&RigidBody3d>,
    ), (Without<StructurePart>, Without<Breakable>)>();
    let mut present = HashSet::new();
    let mut changed = Vec::new();
    for (entity, t, c, body) in query.iter(world) {
        if c.sensor || body.is_some_and(|b| b.kind != BodyKind::Fixed) {
            continue;
        }
        let ColliderShape3d::Box { .. } = &c.shape else {
            continue;
        };
        present.insert(entity);
        let fresh = |tick: Tick| seen.is_none_or(|s| tick.is_newer_than(s, now));
        if all.decor.contains_key(&entity) && !fresh(t.last_changed()) && !fresh(c.last_changed()) {
            continue;
        }
        let ColliderShape3d::Box { half_extents } = c.shape.scaled(t.scale) else {
            continue;
        };
        let block = Block3 {
            center: t.position() + (t.quat() * (c.offset * t.scale)).as_dvec3(),
            turn: DMat3::from_quat(t.quat().as_dquat()),
            half: half_extents.as_dvec3(),
        };
        if all.decor.get(&entity) != Some(&block) {
            changed.extend(all.decor.get(&entity).map(box_around));
            changed.push(box_around(&block));
            all.decor.insert(entity, block);
        }
    }
    all.decor.retain(|e, block| {
        let keep = present.contains(e);
        if !keep {
            changed.push(box_around(block));
        }
        keep
    });
    world.increment_change_tick();
    changed
}

/// Met les bâtiments à jour : éléments ajoutés, retirés, abîmés ou déplacés.
fn refresh(world: &mut World, physics: &Physics3d, ruins: &Ruins, all: &mut Structures) {
    let moved = read_decor(world, all);
    let mut query = world.query_filtered::<Entity, With<StructurePart>>();
    let mut present: Vec<Entity> = query.iter(world).filter(|e| bearing(world, *e)).collect();
    present.sort_unstable();
    let mut dirty: HashSet<Entity> = HashSet::new();
    all.problems.clear();
    all.parts
        .retain(|e, _| present.binary_search(e).is_ok() || !dirty.insert(*e));
    for entity in present {
        let stamp = stamps(world, entity);
        let strength = strength_of(world, entity);
        let held = ruins
            .live
            .get(&entity)
            .map_or(usize::MAX, |l| l.held.iter().filter(|h| **h).count());
        if all.parts.get(&entity).is_some_and(|k| {
            k.stamp == stamp
                && k.held == held
                && k.wear == modified::<StructureWear>(world, entity)
                && ((k.strength - strength).abs() < STRENGTH_STEP || k.strength == strength)
        }) {
            continue;
        }
        match read_part(world, ruins, all, entity) {
            Ok(part) => {
                let wear = modified::<StructureWear>(world, entity);
                let old = all.parts.remove(&entity);
                let healed = old.as_ref().is_some_and(|k| k.wear != wear);
                let kicked = old.as_ref().is_some_and(|k| k.kicked);
                let (load, recent) = old
                    .filter(|k| k.load.len() == part.cells())
                    .map(|k| (k.load, k.recent))
                    .unwrap_or_else(|| (vec![[0.0; 6]; part.cells()], Default::default()));
                let known = Known {
                    stamp,
                    strength,
                    held,
                    part,
                    load,
                    recent,
                    wear,
                    healed,
                    kicked,
                };
                all.parts.insert(entity, known);
            }
            Err(text) => {
                all.parts.remove(&entity);
                all.problems.push((entity, text));
            }
        }
        dirty.insert(entity);
    }
    let boxes: BTreeMap<Entity, (DVec3, DVec3)> = all
        .parts
        .iter()
        .map(|(e, k)| (*e, box_around(&k.part.block)))
        .filter(|_| !dirty.is_empty() || !moved.is_empty())
        .collect();
    for zone in &moved {
        dirty.extend(
            boxes
                .iter()
                .filter(|(_, b)| overlap(b, zone))
                .map(|(e, _)| *e),
        );
    }
    if !dirty.is_empty() {
        regroup(world, physics, all, &dirty, &boxes);
    }
}

/// Refait les groupes d'éléments qui se touchent, et recalcule ceux qui ont changé.
fn regroup(
    world: &World,
    physics: &Physics3d,
    all: &mut Structures,
    dirty: &HashSet<Entity>,
    boxes: &BTreeMap<Entity, (DVec3, DVec3)>,
) {
    let mut row: Vec<(Entity, (DVec3, DVec3))> = boxes.iter().map(|(e, b)| (*e, *b)).collect();
    row.sort_by(|a, b| a.1.0.x.total_cmp(&b.1.0.x).then(a.0.cmp(&b.0)));
    let mut parent: Vec<usize> = (0..row.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }
    for i in 0..row.len() {
        for j in i + 1..row.len() {
            if row[j].1.0.x > row[i].1.1.x {
                break;
            }
            if overlap(&row[i].1, &row[j].1)
                && plane_between(
                    &all.parts[&row[i].0].part.block,
                    &all.parts[&row[j].0].part.block,
                )
                .is_some()
            {
                let (a, b) = (root(&mut parent, i), root(&mut parent, j));
                parent[a.max(b)] = a.min(b);
            }
        }
    }
    let mut groups: BTreeMap<usize, Vec<Entity>> = BTreeMap::new();
    for (i, (entity, _)) in row.iter().enumerate() {
        groups
            .entry(root(&mut parent, i))
            .or_default()
            .push(*entity);
    }
    // Même ordre sur toutes les machines et après un rechargement.
    let id = |e: &Entity| (world.get::<EntityId>(*e).map_or(u64::MAX, |i| i.0), *e);
    let mut groups: Vec<Vec<Entity>> = groups
        .into_values()
        .map(|mut g| {
            g.sort_by_key(id);
            g
        })
        .collect();
    groups.sort_by_key(|g| g.first().map(id));
    let mut old = std::mem::take(&mut all.entries);
    for entities in groups {
        let same = old
            .iter()
            .position(|e| e.entities == entities && !entities.iter().any(|x| dirty.contains(x)));
        if let Some(i) = same {
            all.entries.push(old.swap_remove(i));
            continue;
        }
        let parts: Vec<Part> = entities.iter().map(|e| all.parts[e].part.clone()).collect();
        let around = entities
            .iter()
            .map(|e| boxes[e])
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
            .unwrap_or_default();
        let decor: Vec<Block3> = all
            .decor
            .values()
            .filter(|b| overlap(&box_around(b), &around))
            .copied()
            .collect();
        let ground = |foot: DVec3| {
            let from = foot.as_vec3() + Vec3::Y * 0.05;
            let filter = QueryFilter3d {
                fixed_only: true,
                ..QueryFilter3d::solid_ground()
            };
            entities
                .iter()
                .find(|e| {
                    let b = &boxes[*e];
                    foot.cmpge(b.0).all() && foot.cmple(b.1).all()
                })
                .and_then(|e| physics.ground_below(from, 0.12, &filter.excluding(*e)))
                .is_some_and(|hit| world.get::<StructurePart>(hit.entity).is_none())
        };
        let mut building = Building::new(&parts, &decor, &ground);
        let mut fresh = true;
        for o in old
            .iter()
            .filter(|o| o.entities.iter().any(|e| entities.contains(e)))
        {
            building.inherit(&o.building);
            fresh = false;
        }
        for (p, entity) in entities.iter().enumerate() {
            let Some(known) = all.parts.get_mut(entity) else {
                continue;
            };
            let healed = std::mem::take(&mut known.healed);
            if healed {
                building.heal(&(building.first[p]..building.first[p] + known.part.cells()));
            }
            if let Some(wear) = world
                .get::<StructureWear>(*entity)
                .filter(|_| healed || fresh)
            {
                for c in &wear.cracks {
                    building.mark(c.at.as_dvec3(), f64::from(c.soft), c.bend.as_dvec3());
                }
            }
        }
        all.entries.push(Entry {
            entities,
            building,
            fresh,
        });
    }
}

/// Ce qui, dans les contacts, a duré : la plus petite force des derniers ticks.
fn lasting(recent: &mut [Vec<Six>; LASTING], now: Vec<Six>) -> Vec<Six> {
    recent.rotate_right(1);
    recent[0] = now;
    let mut out = recent[0].clone();
    for older in &recent[1..] {
        for (i, cell) in out.iter_mut().enumerate() {
            let past = older.get(i).copied().unwrap_or([0.0; 6]);
            for (v, p) in cell.iter_mut().zip(past) {
                *v = if *v * p <= 0.0 {
                    0.0
                } else if p.abs() < v.abs() {
                    p
                } else {
                    *v
                };
            }
        }
    }
    out
}

/// Poids des objets posés sur un élément entier, par cellule.
fn contact_loads(physics: &Physics3d, entity: Entity, part: &Part) -> Vec<Six> {
    let mut out = vec![[0.0; 6]; part.cells()];
    let Some(own) = physics.collider_of(entity) else {
        return out;
    };
    let world = physics.rapier();
    let h = world.integration_parameters.dt;
    if h <= 0.0 {
        return out;
    }
    let mut burden = Burden::new(world);
    for pair in world.contact_pairs_with(own) {
        let first = pair.collider1 == own;
        let other = if first {
            pair.collider2
        } else {
            pair.collider1
        };
        let impulse = pair.total_impulse();
        let sign = if first { -1.0 } else { 1.0 };
        let force = DVec3::new(impulse.x, impulse.y, impulse.z) * (sign / h);
        let Some(rigid) = pair.rigid().filter(|_| force != DVec3::ZERO) else {
            continue;
        };
        let Some(pose) = world
            .colliders
            .get(pair.collider1)
            .map(rp::Collider::position)
        else {
            continue;
        };
        let mover = world
            .colliders
            .get(other)
            .and_then(rp::Collider::parent)
            .and_then(|b| world.bodies.get(b));
        let mut points = Vec::new();
        let mut struck = false;
        for m in rigid.solver_manifolds() {
            for p in &m.points {
                let at = *pose * p.local_p1;
                struck |=
                    mover.is_some_and(|b| b.velocity_at_point(at).length() > f64::from(SETTLED));
                let at = DVec3::new(at.x, at.y, at.z);
                points.push((at, p.data.impulse));
            }
        }
        let total: f64 = points.iter().map(|p| p.1).sum();
        if struck || total <= 0.0 {
            continue;
        }
        let force = force * burden.share(own, other, force.length());
        for (at, weight) in points {
            add_force(&mut out, part, at, force * (weight / total));
        }
    }
    out
}

fn add_force(loads: &mut [Six], part: &Part, at: DVec3, force: DVec3) {
    let i = part.cell_at(at);
    let turn = (at - part.cell(i).center).cross(force);
    for (slot, v) in loads[i]
        .iter_mut()
        .zip([force.x, force.y, force.z, turn.x, turn.y, turn.z])
    {
        *slot += v;
    }
}

/// `true` si l'élan `kick` (N·s) d'un souffle chasse `part` de ses appuis posés. La force
/// équivalente dit ce qui casse, pas ce qui bouge : coincé sous une charge, un poteau ne part que
/// si son élan le fait glisser de la moitié de son épaisseur malgré le frottement.
fn leaves_its_supports(entries: &[Entry], entity: Entity, part: &Part, kick: DVec3) -> bool {
    let mass = part.mass().max(1e-3);
    // Vers le bas, il s'appuie davantage.
    let kick = kick.with_y(kick.y.max(0.0)).length();
    let squeeze = entries.iter().find_map(|e| {
        let p = e.entities.iter().position(|x| *x == entity)?;
        let first = e.building.first[p];
        Some(e.building.squeeze(&(first..first + part.cells())))
    });
    match squeeze {
        Some(squeeze) if squeeze > 2.0 * mass * 9.81 => {
            let slide = part.block.half.min_element();
            kick * kick / (2.0 * mass) > FRICTION * squeeze * slide
        }
        // Rien ne le coince : c'est la bascule qui décide, plus loin.
        _ => kick / mass > 0.2,
    }
}

/// Poussées du tick, souffle des explosions compris.
fn take_pushes(all: &mut Structures) -> Vec<Push> {
    let mut kicked = Vec::new();
    for (at, tnt) in std::mem::take(&mut all.blasts) {
        let at = at.as_dvec3();
        for (entity, known) in &all.parts {
            let part = &known.part;
            let mut kick = DVec3::ZERO;
            for i in 0..part.cells() {
                let cell = part.cell(i);
                let away = cell.center - at;
                let distance = away.length();
                let wave = Wave::of_tnt(tnt, distance);
                if wave.peak < 500.0 {
                    continue;
                }
                let to = away / distance.max(1e-6);
                // Chaque face tournée vers l'explosion reçoit la pression selon son angle.
                for k in 0..3 {
                    let n = cell.turn.col(k);
                    let facing = to.dot(n);
                    let area = 4.0 * cell.half[(k + 1) % 3] * cell.half[(k + 2) % 3];
                    kick += n * (facing * wave.impulse * wave.reflected() / wave.peak * area);
                    let force = equivalent_force(part, &wave, area, (k, n * facing));
                    if force > 0.0 {
                        all.pushes.push(Push {
                            entity: *entity,
                            point: cell.center,
                            force: n * (facing * force),
                            ticks: WAVE_TICKS,
                            wave: true,
                        });
                    }
                }
            }
            if kick != DVec3::ZERO && leaves_its_supports(&all.entries, *entity, part, kick) {
                kicked.push(*entity);
            }
        }
    }
    for entity in kicked {
        if let Some(known) = all.parts.get_mut(&entity) {
            known.kicked = true;
        }
    }
    let out = all.pushes.clone();
    for p in &mut all.pushes {
        p.ticks = p.ticks.saturating_sub(1);
    }
    all.pushes.retain(|p| p.ticks > 0);
    out
}

fn solve(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    all: &mut Structures,
    gravity: Vec3,
    limits: &DestructionSettings,
) {
    let pushes = take_pushes(all);
    let mut work = 0;
    // Ce qui cherche encore son équilibre : le souffle y reste appliqué.
    let mut restless: Vec<Entity> = Vec::new();
    for index in 0..all.entries.len() {
        // L'entrée sort de la liste le temps du calcul : les ruptures relisent les éléments.
        let mut entry = std::mem::take(&mut all.entries[index].building);
        let entities = all.entries[index].entities.clone();
        let mut loads: Vec<Six> = entry
            .cells
            .iter()
            .map(|c| {
                let f = gravity.as_dvec3() * c.mass;
                [f.x, f.y, f.z, 0.0, 0.0, 0.0]
            })
            .collect();
        for (p, entity) in entities.iter().enumerate() {
            let Some(known) = all.parts.get_mut(entity) else {
                continue;
            };
            let now = lasting(
                &mut known.recent,
                contact_loads(physics, *entity, &known.part),
            );
            let first = entry.first[p];
            for (i, (old, new)) in known.load.iter_mut().zip(&now).enumerate() {
                for k in 0..6 {
                    old[k] += FOLLOW * (new[k] - old[k]);
                    if new[k] == 0.0 && old[k].abs() < 1.0 {
                        old[k] = 0.0;
                    }
                    loads[first + i][k] += old[k];
                }
            }
            for push in pushes.iter().filter(|p| p.entity == *entity) {
                let cells = known.part.cells();
                add_force(
                    &mut loads[first..first + cells],
                    &known.part,
                    push.point,
                    push.force,
                );
            }
        }
        entry.set_loads(loads);
        let blown = pushes
            .iter()
            .any(|p| p.wave && entities.contains(&p.entity));
        let still: Vec<bool> = entities
            .iter()
            .map(|e| blown && all.parts.get(e).is_some_and(|k| !k.kicked))
            .collect();
        let owner: Vec<usize> = entry.cells.iter().map(|c| c.part).collect();
        entry.hold(&|cell| still[owner[cell]]);
        entry.brace(blown.then(|| {
            let of = |c: &super::model::Cell| {
                let known = all.parts.get(&entities[c.part]);
                known.map_or(0.0, |k| inertia(&k.part, c.mass))
            };
            entry.cells.iter().map(of).collect()
        }));
        let mut broke = Vec::new();
        let was_settled = entry.settled();
        // Un souffle casse tout de suite : le petit bâtiment trouve son équilibre dans le tick.
        let rounds = if blown { 8 * ROUNDS } else { ROUNDS };
        for _ in 0..rounds {
            if entry.settled() || work > WORK {
                break;
            }
            let outcome = entry.step();
            work += entry.blocks().max(entry.cells.len());
            match outcome {
                Outcome::Stable => break,
                Outcome::Busy => {}
                Outcome::Broke(links) => {
                    broke = links;
                    break;
                }
            }
        }
        if !entry.settled() || !broke.is_empty() {
            restless.extend(&entities);
        }
        all.entries[index].building = entry;
        let first_time = std::mem::take(&mut all.entries[index].fresh);
        if !broke.is_empty() || first_time || !was_settled && all.entries[index].building.settled()
        {
            aftermath(world, physics, ruins, all, limits, (index, &broke, None));
        }
    }
    all.pushes
        .retain(|p| !p.wave || restless.contains(&p.entity));
    if !all.pushes.iter().any(|p| p.wave) {
        all.parts.values_mut().for_each(|k| k.kicked = false);
    }
}

fn cause(mode: Mode) -> &'static str {
    match mode {
        Mode::Bending => "bending",
        Mode::Tension => "tension",
        Mode::Compression => "compression",
        Mode::Shear => "shear",
        Mode::Buckling => "buckling",
    }
}

/// Répercute l'état d'un bâtiment sur l'ECS : fissures, plis, morceaux et chutes.
fn aftermath(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    all: &mut Structures,
    limits: &DestructionSettings,
    (index, broke, by): (usize, &[(usize, Mode)], Option<Entity>),
) {
    let entry = &all.entries[index];
    let b = &entry.building;
    for (p, entity) in entry.entities.iter().enumerate() {
        if let Some(known) = all.parts.get_mut(entity) {
            write_wear(
                world,
                b,
                *entity,
                &(b.first[p]..b.first[p] + known.part.cells()),
            );
            known.wear = modified::<StructureWear>(world, *entity);
        }
    }
    let loose = b.unsupported();
    let by = by.and_then(|e| world.get::<EntityId>(e).copied());
    let entities = entry.entities.clone();
    let mut events: Vec<(Entity, BreakReport)> = Vec::new();
    let mut fallen = 0;
    for (p, entity) in entities.iter().enumerate() {
        let Some(known) = all.parts.get(entity) else {
            continue;
        };
        let part = &known.part;
        let own = b.first[p]..b.first[p] + part.cells();
        let mine =
            |l: &super::model::Link| own.contains(&l.a) || l.b.is_some_and(|b| own.contains(&b));
        let cut = broke
            .iter()
            .find(|(i, _)| b.links[*i].inner && own.contains(&b.links[*i].a));
        let falls: Vec<bool> = loose[own.clone()]
            .iter()
            .enumerate()
            .map(|(i, l)| *l && part.share_of(i) > 0.0)
            .collect();
        let any = falls.iter().any(|f| *f);
        let whole = world.get::<Rubble>(*entity).is_none();
        let metal = part.law.bends();
        let reason = broke
            .iter()
            .find(|(i, _)| mine(&b.links[*i]))
            .map(|(i, mode)| (b.links[*i].point.as_vec3(), cause(*mode)));
        let report =
            |detached: usize, pieces: usize, cause: &'static str, point: Vec3| BreakReport {
                id: world.get::<EntityId>(*entity).copied(),
                by,
                cause,
                point,
                force: (part.mass() * 9.81) as f32,
                speed: 0.0,
                energy: 0.0,
                absorbed: 0.0,
                cracks: 0.0,
                pieces,
                detached,
            };
        if whole && cut.is_none() && falls.iter().all(|f| *f) {
            // Il part d'un seul tenant, et se brisera en touchant le sol.
            let (point, why) = reason.unwrap_or((part.block.center.as_vec3(), "lost_support"));
            events.push((*entity, report(1, 1, why, point)));
            drop_whole(world, ruins, *entity, part);
            physics.withdraw(*entity);
            fallen += 1;
            continue;
        }
        if metal && whole && cut.is_none() && !any {
            if bent::largest_bend(b, p, part) > VISIBLE {
                show_bend(world, b, p, *entity, part);
            }
            continue;
        }
        if !any && cut.is_none() {
            if !whole {
                tidy(world, physics, ruins, b, *entity, &own);
            }
            continue;
        }
        let Some(frame) = Frame::of(world, *entity) else {
            continue;
        };
        let (point, why) = reason.unwrap_or((part.block.center.as_vec3(), "lost_support"));
        if whole {
            let family = part.law.family.as_str();
            let grid = part.grid().map(|n| n as u8);
            let style = Cut::of_family(if metal { "metal" } else { family }, grid);
            let pieces = if metal {
                part.cells() as u16
            } else {
                world
                    .get::<Breakable>(*entity)
                    .and_then(|b| b.pieces)
                    .unwrap_or_else(|| chunks(part))
                    .min(limits.max_pieces)
            };
            let local = frame.rotation.inverse() * (point - frame.center);
            break_up(
                world,
                physics,
                ruins,
                *entity,
                &frame,
                (pieces, local, style),
            );
            if metal && let Some(mut r) = world.get_mut::<Rubble>(*entity) {
                // Un tube ne pèse que ses parois.
                let solid = f64::from(r.shape.volume()).max(1e-9);
                let density = (part.mass() / solid) as f32;
                if (r.density - density).abs() > 1.0 {
                    r.density = density;
                }
            }
        }
        let cells = cell_of_shards(world, ruins, *entity, part);
        let near = cut.map(|(i, _)| {
            let l = &b.links[*i];
            (l.point, l.frame[0], 0.6 * part.block.half.min_element())
        });
        let free: Vec<usize> = ruins.live.get(entity).map_or_else(Vec::new, |live| {
            let place = |i: usize| frame.place_of(live.pattern.shards[i].center);
            (0..live.pattern.shards.len())
                .filter(|&i| {
                    falls.get(cells[i]).copied().unwrap_or(false)
                        // La matière éclate au droit de la rupture.
                        || !metal
                            && near.is_some_and(|(at, n, reach)| {
                                (place(i) - at).dot(n).abs() < reach
                                    && (place(i) - at).length() < 4.0 * reach
                            })
                })
                .collect()
        });
        let freed = loosen(world, physics, ruins, *entity, &frame, free);
        sound_loose(world, ruins, *entity, point, &freed);
        let detached = freed.len();
        tidy(world, physics, ruins, b, *entity, &own);
        let pieces = ruins.live.get(entity).map_or(0, |l| l.held.len());
        if detached > 0 {
            let id = world.get::<EntityId>(*entity).copied();
            events.push((
                *entity,
                BreakReport {
                    id,
                    by,
                    cause: why,
                    point,
                    force: (part.mass() * 9.81) as f32,
                    speed: 0.0,
                    energy: 0.0,
                    absorbed: 0.0,
                    cracks: 0.0,
                    pieces,
                    detached,
                },
            ));
        }
    }
    all.fallen += fallen;
    for (entity, report) in events {
        if ruins.announce(entity) {
            signal(world, &report);
        }
        ruins.note(report);
    }
}

fn signal(world: &mut World, report: &BreakReport) {
    if let (Some(entity), Some(mut signals)) =
        (report.id, world.get_resource_mut::<se_command::Signals>())
    {
        signals.push(se_command::Signal::Break {
            entity,
            by: report.by,
            pieces: report.pieces as u32,
            position: report.point.to_array(),
            energy: report.energy,
        });
    }
}

/// Morceaux d'un élément qui se rompt : des blocs un peu plus gros que son épaisseur.
fn chunks(part: &Part) -> u16 {
    let size = part.block.half * 2.0;
    let edge = (1.5 * size.min_element()).max(0.15 * size.max_element());
    let mut n = 1.0;
    for k in 0..3 {
        n *= (size[k] / edge).max(1.0);
    }
    (n as u16).clamp(8, 80)
}

/// Garde les fissures et les plis dans l'ECS.
fn write_wear(world: &mut World, b: &Building, entity: Entity, own: &std::ops::Range<usize>) {
    let cracks: Vec<Crack> = b
        .links
        .iter()
        .filter(|l| own.contains(&l.a) && (l.broken || l.turn > 1e-3))
        .map(|l| Crack {
            at: l.point.as_vec3(),
            soft: if l.broken { 0.0 } else { l.soft[0] as f32 },
            bend: l.bend.as_vec3(),
        })
        .collect();
    let old = world.get::<StructureWear>(entity);
    if old.map_or(cracks.is_empty(), |w| w.cracks == cracks) {
        return;
    }
    let straight = old.and_then(|w| w.straight.clone());
    show_cracks(world, entity, &cracks);
    world
        .entity_mut(entity)
        .insert(StructureWear { cracks, straight });
}

/// Fissures visibles des joints abîmés d'un élément qui ne plie pas.
fn show_cracks(world: &mut World, entity: Entity, cracks: &[Crack]) {
    let Some(t) = world.get::<Transform3d>(entity).copied() else {
        return;
    };
    if world.get::<Breakable>(entity).is_none() || bends_here(world, entity) {
        return;
    }
    let Some(half) = world
        .get::<Collider3d>(entity)
        .map(|c| crate::half_extents(&c.shape.scaled(t.scale)))
    else {
        return;
    };
    let back = t.quat().inverse();
    let down = back * Vec3::NEG_Y;
    let wood = world
        .get::<RealMaterial>(entity)
        .zip(se_command::MatterLibrary::of(world).ok())
        .and_then(|(m, l)| Some(l.material(&m.material).ok()?.family == "wood"));
    let mut state = Fissures {
        texture: CrackLook::of_family(if wood == Some(true) {
            "wood"
        } else {
            "concrete"
        }),
        ..Fissures::default()
    };
    // Par huitièmes : un effondrement abîme des centaines de joints à chaque pas, et chaque
    // changement part à tous les joueurs.
    let depth = |c: &Crack| ((1.0 - c.soft) * 8.0).floor() / 8.0;
    for c in cracks.iter().filter(|c| depth(c) > 0.0) {
        state.grow(
            Fissure {
                at: back * (c.at - t.translation),
                push: down,
                reach: 2.0 * half.max_element(),
                depth: depth(c),
                kind: CrackKind::Line,
            },
            0.5 * half.max_element(),
        );
    }
    if state.cracks.is_empty() {
        world.entity_mut(entity).remove::<Fissures>();
    } else if world.get::<Fissures>(entity) != Some(&state) {
        world.entity_mut(entity).insert(state);
    }
}

/// Change la forme d'un élément de métal selon ses plis.
fn show_bend(world: &mut World, b: &Building, p: usize, entity: Entity, part: &Part) {
    let Some(t) = world.get::<Transform3d>(entity).copied() else {
        return;
    };
    let poses = bent::poses(b, p, part);
    let back = t.quat().inverse().as_dquat();
    let scale = t.scale.abs().max(Vec3::splat(1e-6));
    let shape = bent::shape(part, &poses, &|p| {
        (back * (p - t.position())).as_vec3() / scale
    });
    let Some(collider) = world.get::<Collider3d>(entity) else {
        return;
    };
    if collider.shape == shape {
        return;
    }
    let solid = f64::from(shape.scaled(t.scale).volume()).max(1e-9);
    let collider = Collider3d {
        shape,
        offset: Vec3::ZERO,
        density: (part.mass() / solid) as f32,
        ..collider.clone()
    };
    let mut wear = world
        .get::<StructureWear>(entity)
        .cloned()
        .unwrap_or_default();
    if wear.straight.is_none() {
        let model = world.get::<Model3d>(entity);
        wear.straight = Some(Straight {
            half: part.block.half.as_vec3(),
            offset: (back * (part.block.center - t.position())).as_vec3(),
            model: model.map(|m| m.model.clone()),
            tint: model.map_or([1.0; 4], |m| m.tint),
        });
    }
    // Sans modèle, l'objet se dessine d'après sa forme de collision.
    world
        .entity_mut(entity)
        .insert((wear, collider))
        .remove::<Model3d>();
}

/// Laisse tomber un élément entier.
fn drop_whole(world: &mut World, ruins: &Ruins, entity: Entity, part: &Part) {
    let registry = ruins.registry.clone();
    let Some(t) = world.get::<Transform3d>(entity).copied() else {
        return;
    };
    let mut origin = None;
    let mut e = world.entity_mut(entity);
    if let Some(mut c) = e.get_mut::<Collider3d>() {
        origin = Some(Fallen {
            place: t,
            shape: c.shape.clone(),
            density: c.density,
        });
        let density = c.density;
        if let ColliderShape3d::Box { half_extents } = &mut c.shape {
            let play = Vec3::splat(PLAY) / t.scale.abs().max(Vec3::splat(1e-6));
            *half_extents = (*half_extents - play).max(*half_extents * 0.5);
        }
        let solid = f64::from(c.shape.scaled(t.scale).volume()).max(1e-9);
        c.density = (part.mass() / solid) as f32;
        if !c.density.is_finite() {
            c.density = density;
        }
    }
    if let Some(mut b) = e.get_mut::<Breakable>() {
        b.anchors = Anchors::None;
    }
    e.remove::<(StructureWear, Fissures)>();
    e.insert(RigidBody3d::new(BodyKind::Dynamic));
    if let Some(origin) = origin {
        e.insert(origin);
    }
    forget(&registry, &mut e, &["BuildPiece", "Door", "NavObstacle"]);
}

/// Détache les morceaux restés en l'air : ils ne sont reliés à aucun joint qui tient.
fn tidy(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    b: &Building,
    entity: Entity,
    own: &std::ops::Range<usize>,
) {
    let (Some(live), Some(frame)) = (ruins.live.get(&entity), Frame::of(world, entity)) else {
        return;
    };
    if live.pattern.shards.iter().all(|s| s.neighbors.is_empty()) {
        return;
    }
    let grips: Vec<&super::model::Link> = b
        .links
        .iter()
        .filter(|l| !l.broken && !l.inner)
        .filter(|l| own.contains(&l.a) || l.b.is_some_and(|b| own.contains(&b)))
        .collect();
    let gripped = |i: usize| {
        let s = &live.pattern.shards[i];
        let points: Vec<DVec3> = s
            .shape
            .points()
            .into_iter()
            .map(|p| frame.place_of(s.center + p))
            .collect();
        grips.iter().any(|l| {
            let reach = [0.05, 0.5 * l.size[0], 0.5 * l.size[1]];
            (0..3).all(|k| {
                let (lo, hi) = points
                    .iter()
                    .map(|p| (*p - l.point).dot(l.frame[k]))
                    .fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
                lo <= reach[k] && hi >= -reach[k]
            })
        })
    };
    let free = live.pattern.unsupported_from(|i| live.held[i], gripped);
    if !free.is_empty() {
        loosen(world, physics, ruins, entity, &frame, free);
    }
}

/// Plie un élément de métal frappé : l'énergie du choc se dépense dans ses rotules
/// plastiques. `None` s'il reste droit.
pub(crate) fn fold(
    world: &mut World,
    physics: &mut Physics3d,
    ruins: &mut Ruins,
    limits: &DestructionSettings,
    (target, by): (Entity, Option<Entity>),
    impact: &Impact,
) -> Option<Failure> {
    let mut all = world.remove_resource::<Structures>()?;
    let out = fold_with(&mut all, target, impact);
    if let Some((_, index, torn)) = &out {
        aftermath(world, physics, ruins, &mut all, limits, (*index, torn, by));
        let id = world.get::<EntityId>(target).copied();
        if torn.is_empty() {
            let report = BreakReport {
                id,
                by: by.and_then(|e| world.get::<EntityId>(e).copied()),
                cause: "bent",
                point: impact.point,
                force: out.as_ref().map_or(0.0, |o| o.0.force),
                speed: impact.speed,
                energy: 0.5 * impact.mass * impact.speed * impact.speed,
                absorbed: 0.0,
                cracks: 0.0,
                pieces: 1,
                detached: 0,
            };
            ruins.note(report);
        }
    }
    world.insert_resource(all);
    out.map(|o| o.0)
}

type Folded = (Failure, usize, Vec<(usize, Mode)>);

/// Rotules que forme un choc sur un élément tenu par ses joints.
struct Hinges {
    /// Bâtiment.
    index: usize,
    /// Cellules de l'élément.
    own: std::ops::Range<usize>,
    /// Joints, et leur part de rotation : console, ou poutre tenue des deux bouts.
    joints: Vec<(usize, f64)>,
    /// Somme des moments plastiques, pondérée (N·m).
    resist: f64,
    /// Moment plastique de la première (N·m).
    moment: f64,
    /// Énergie rendue par le ressort de l'élément (J).
    elastic: f64,
    /// Énergie du choc en travers (J), et sa direction.
    energy: f64,
    push: DVec3,
    /// Axe de l'élément, et place du choc le long de cet axe.
    axis: DVec3,
    hit: f64,
}

fn hinges(all: &Structures, target: Entity, impact: &Impact) -> Option<Hinges> {
    let part = &all.parts.get(&target)?.part;
    let index = all
        .entries
        .iter()
        .position(|e| e.entities.contains(&target))?;
    let entry = &all.entries[index];
    let p = entry.entities.iter().position(|e| *e == target)?;
    let b = &entry.building;
    let own = b.first[p]..b.first[p] + part.cells();
    let axis = part.block.turn.col(part.long_axis());
    let along = |q: DVec3| (q - part.block.center).dot(axis);
    let hit = along(impact.point.as_dvec3());
    // Seule la part du choc en travers de la barre la plie.
    let push = impact.direction.as_dvec3();
    let push = push - axis * push.dot(axis);
    let energy =
        0.5 * f64::from(impact.mass) * f64::from(impact.speed).powi(2) * push.length_squared();
    let push = push.try_normalize()?;
    let nearest = |keep: &dyn Fn(&super::model::Link) -> bool| {
        b.links
            .iter()
            .enumerate()
            .filter(|(_, l)| !l.broken && keep(l))
            .filter(|(_, l)| own.contains(&l.a) || l.b.is_some_and(|b| own.contains(&b)))
            .min_by(|(i, x), (j, y)| {
                let d = |l: &super::model::Link| (along(l.point) - hit).abs();
                d(x).total_cmp(&d(y)).then(i.cmp(j))
            })
            .map(|(i, _)| i)
    };
    let low = nearest(&|l| !l.inner && along(l.point) <= hit);
    let high = nearest(&|l| !l.inner && along(l.point) > hit);
    let middle = nearest(&|l| l.inner);
    let joints: Vec<(usize, f64)> = match (low, high, middle) {
        (Some(a), Some(c), Some(m)) => vec![(a, 1.0), (m, -2.0), (c, 1.0)],
        (Some(a), Some(c), None) => vec![(a, 1.0), (c, 1.0)],
        (Some(a), None, _) | (None, Some(a), _) => vec![(a, 1.0)],
        (None, None, _) => return None,
    };
    // La rotule se forme au plus faible : dans l'attache, ou dans la barre juste à côté.
    let bar = if part.law.bends() {
        let (u, v) = part.section(part.long_axis()).plastic();
        u.min(v) * part.law.bending * part.strength
    } else {
        f64::INFINITY
    };
    let moment = |i: usize| b.links[i].plastic_moment().min(bar);
    let resist: f64 = joints.iter().map(|(i, w)| moment(*i) * w.abs()).sum();
    if resist <= 0.0 {
        return None;
    }
    let moment = moment(joints[0].0);
    let length = 2.0 * part.block.half.max_element();
    let inertia = part.section(part.long_axis()).inertia();
    let elastic = moment * moment * length / (6.0 * part.law.young * inertia.0.min(inertia.1));
    Some(Hinges {
        index,
        own,
        joints,
        resist,
        moment,
        elastic,
        energy,
        push,
        axis,
        hit,
    })
}

/// Effet prévu d'un choc sur un élément de métal.
pub(crate) struct Blow {
    /// Énergie en travers, et celle que son ressort rend (J).
    pub(crate) energy: f64,
    pub(crate) elastic: f64,
    /// Pli prévu, et celui où il se déchire (rad).
    pub(crate) turn: f64,
    pub(crate) tears_at: f64,
}

/// `true` si l'entité est un élément porteur en métal.
pub(crate) fn bends_here(world: &World, entity: Entity) -> bool {
    let library = world
        .get_resource::<Ruins>()
        .and_then(|r| r.library.as_ref());
    bends(world, library, entity)
}

pub(crate) fn blow(world: &World, target: Entity, impact: &Impact) -> Option<Blow> {
    let all = world.get_resource::<Structures>()?;
    let h = hinges(all, target, impact)?;
    let links = &all.entries[h.index].building.links;
    let tears = |(i, weight): &(usize, f64)| links[*i].limit().unwrap_or(0.0) / weight.abs();
    Some(Blow {
        energy: h.energy,
        elastic: h.elastic,
        turn: ((h.energy - h.elastic) / h.resist).max(0.0),
        tears_at: h.joints.iter().map(tears).fold(f64::INFINITY, f64::min),
    })
}

/// `true` si les aciers d'un élément en béton armé encaissent le choc : il se fissure, mais
/// ses rotules n'atteignent pas leur rotation de rupture.
pub(crate) fn withstands(world: &World, target: Entity, impact: &Impact) -> bool {
    let Some(all) = world.get_resource::<Structures>() else {
        return false;
    };
    let armed = |k: &Known| k.part.rebar > 0.0 && k.part.share.is_empty();
    all.parts.get(&target).is_some_and(armed)
        && hinges(all, target, impact)
            .is_some_and(|h| h.energy <= h.elastic + h.resist * CONCRETE_ROTATION)
}

fn fold_with(all: &mut Structures, target: Entity, impact: &Impact) -> Option<Folded> {
    let h = hinges(all, target, impact)?;
    if h.energy <= h.elastic {
        return None;
    }
    let center = all.parts.get(&target)?.part.block.center;
    let b = &mut all.entries[h.index].building;
    let along = |q: DVec3| (q - center).dot(h.axis);
    let turn = (h.energy - h.elastic) / h.resist;
    let mut torn = Vec::new();
    for (i, weight) in &h.joints {
        let l = &b.links[*i];
        // Le bras va de la rotule vers le point frappé ; au milieu, le pli est inverse.
        let arm = if *weight < 0.0 || h.hit < along(l.point) {
            -h.axis
        } else {
            h.axis
        };
        let spin = arm.cross(h.push) * (turn * weight.abs());
        // `bend` est la rotation de `b` par rapport à `a`.
        let sign = if l.inner || l.b.is_some_and(|b| h.own.contains(&b)) {
            1.0
        } else {
            -1.0
        };
        if b.fold(*i, spin * sign) {
            torn.push((*i, Mode::Bending));
        }
    }
    let reach = (h.hit - along(b.links[h.joints[0].0].point)).abs().max(0.1);
    // Une barre qui se déchire n'a pris que ce qu'il faut pour cela.
    let taken = if torn.is_empty() {
        h.energy
    } else {
        (h.elastic + h.resist * 0.44).min(h.energy)
    };
    let failure = Failure {
        force: (h.moment / reach) as f32,
        radius: 0.0,
        energy: h.energy as f32,
        absorbed: taken as f32,
        crushed: 0.0,
    };
    Some((failure, h.index, torn))
}
