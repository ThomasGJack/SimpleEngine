//! Des composants au calcul, et retour : eau, vent, courant, cordes et objets menés.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use glam::{DVec3, Vec3};
use se_command::MatterLibrary;
use se_core::{Engine, FixedStep, Tick};
use se_ecs::entity::Entity;
use se_ecs::query::{Changed, Or, QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{
    Electric, EntityId, MachineMotion, MachinePart, MachineState, MachineTurn, Name, PartKind,
    Power, Transform3d, find_entity,
};
use se_liquid::Basins;
use se_matter::Property;
use se_physics::{JointKind, Joints3d, Physics3d};
use se_rope::Ropes;
use se_wind::WindField;

use crate::build::{Fault, Loose, Piece, Plant};
use crate::contact::Place;
use crate::laws::{OAK, STEEL, Stuff};
use crate::machine::Machine;
use crate::why::MachineReport;

/// Une machine endormie regarde l'eau, le vent et sa charge un tick sur tant.
const LISTEN: u64 = 10;
/// Écart (rad, ou m) à ce que chacun déduit, au-delà duquel le mouvement est renvoyé.
const DRIFT: f64 = 0.004;
/// L'état durable est rangé dans l'ECS un tick sur tant.
const KEEP: u64 = 40;
/// Une grande roue est en bois si rien n'est dit (rayon, m).
const WOODEN: f32 = 0.6;
/// Longueur d'un vérin rentré, en part de sa course : de sa base à l'œil de sa tige.
pub const CLOSED: f64 = 1.3;

/// Objet mené par une pièce.
#[derive(Debug, Clone, Copy)]
struct Lead {
    target: Entity,
    id: EntityId,
    index: usize,
    hinge: bool,
    /// Place de l'articulation quand la pièce est à zéro, et sens ; pour un vérin sur une
    /// charnière, longueur de sa base à l'œil de la tige quand il est rentré.
    offset: Option<f64>,
    sign: f64,
    hook: Option<Vec3>,
    /// Vitesse et accélération demandées au tick précédent.
    last: [f64; 2],
}

/// Une machine dans la scène.
#[derive(Debug, Default)]
struct Spot {
    entities: Vec<Entity>,
    /// Pièces qui demandent quelque chose au monde.
    fed: Vec<usize>,
    ropes: Vec<(usize, Option<Entity>)>,
    leads: Vec<(usize, Option<Lead>)>,
    /// Plus grande vitesse d'une pièce, par rotation, pour une rotation de 1 rad/s.
    reach: Vec<f64>,
    sent: MachineMotion,
    kept: bool,
}

/// Machines de la scène (ressource). Tout se reconstruit à partir de l'ECS.
#[derive(Resource, Default)]
pub struct Machines {
    plant: Plant,
    spots: Vec<Spot>,
    index: HashMap<Entity, (usize, usize)>,
    loose: Loose,
    tick: u64,
    /// Montages refaits depuis le début.
    pub builds: u64,
    /// Durée du dernier tick (ms).
    pub spent_ms: f32,
}

impl Machines {
    /// Montages qui ne peuvent pas marcher, avec le remède.
    #[must_use]
    pub fn faults(&self) -> &[Fault] {
        &self.plant.faults
    }

    /// Machines en service.
    #[must_use]
    pub fn all(&self) -> &[Machine] {
        &self.plant.machines
    }

    /// La machine dont `entity` est une pièce, et son rang dedans.
    #[must_use]
    pub fn of(&self, entity: Entity) -> Option<(&Machine, usize)> {
        let (m, i) = self.index.get(&entity)?;
        Some((self.plant.machines.get(*m)?, *i))
    }

    /// Compte rendu de la machine de `entity`.
    #[must_use]
    pub fn report(&self, entity: Entity) -> Option<MachineReport> {
        self.of(entity).map(|(m, _)| m.report())
    }

    /// Machines qui tournent en ce moment.
    #[must_use]
    pub fn awake(&self) -> usize {
        self.plant.machines.iter().filter(|m| !m.asleep()).count()
    }
}

/// Installe le système, avant les cordes et la physique.
pub fn install_machines(engine: &mut Engine) {
    if engine.world.contains_resource::<Machines>() {
        return;
    }
    engine.world.insert_resource(Machines::default());
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("machines", |world, _| {
            world.insert_resource(Machines::default());
        });
    engine.add_fixed_systems(
        machines_step
            .before(se_rope::ropes_before_physics)
            .before(se_physics::physics3d_step),
    );
}

/// Repère d'une pièce.
#[must_use]
pub fn place_of(t: &Transform3d) -> Place {
    let q = t.quat().as_dquat();
    Place {
        at: t.position(),
        axis: q * DVec3::Z,
        along: q * DVec3::X,
    }
}

/// Matière d'une pièce : la sienne, ou bois pour les grandes roues et acier pour le reste.
fn stuff_of(spec: &MachinePart, library: Option<&se_matter::Library>) -> Stuff {
    let usual = match spec.part {
        PartKind::WaterWheel { .. } | PartKind::Windmill { .. } => OAK,
        PartKind::Gear { .. } if spec.part.pitch_radius() > WOODEN => OAK,
        _ => STEEL,
    };
    let Some(found) = (spec.material.as_deref()).and_then(|m| library?.material(m).ok()) else {
        return usual;
    };
    Stuff {
        density: found.value(Property::Density).unwrap_or(usual.density),
        yields: (found.value(Property::YieldStrength)).map_or(usual.yields, |mpa| mpa * 1e6),
    }
}

/// Toutes les pièces de la scène, même quand rien ne tourne.
#[must_use]
pub fn pieces(world: &mut World) -> Vec<Piece> {
    let mut query = world.query_filtered::<Entity, With<MachinePart>>();
    let entities: Vec<Entity> = query.iter(world).collect();
    match world.get_resource::<Machines>() {
        Some(m) => m.pieces(world, &entities).1,
        None => Machines::default().pieces(world, &entities).1,
    }
}

type Moved = Or<(Changed<MachinePart>, Changed<Transform3d>)>;
type Touched = QueryState<Entity, (With<MachinePart>, Moved)>;

/// Système exclusif : fait tourner toutes les machines d'un tick.
pub fn machines_step(
    world: &mut World,
    all: &mut QueryState<Entity, With<MachinePart>>,
    touched: &mut Touched,
) {
    let count = all.iter(world).count();
    if count == 0 && (world.get_resource::<Machines>()).is_none_or(|m| m.plant.machines.is_empty())
    {
        return;
    }
    let started = web_time::Instant::now();
    let touched: Vec<Entity> = touched.iter(world).collect();
    world.resource_scope(|world, mut m: Mut<Machines>| {
        let m = &mut *m;
        if count != m.index.len() || m.changed(world, &touched) {
            let entities: Vec<Entity> = all.iter(world).collect();
            m.rebuild(world, &entities);
        }
        m.tick += 1;
        let h = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
        let now = world.get_resource::<Tick>().map_or(0, |t| t.0) + 1;
        let again = m.advance(world, f64::from(h), now);
        if again {
            let entities: Vec<Entity> = all.iter(world).collect();
            m.rebuild(world, &entities);
        }
        m.spent_ms = started.elapsed().as_secs_f32() * 1000.0;
    });
}

impl Machines {
    /// Applique les réglages changés. `true` : le montage a changé, il faut tout reprendre.
    fn changed(&mut self, world: &World, touched: &[Entity]) -> bool {
        let mut moved: BTreeSet<usize> = BTreeSet::new();
        for e in touched {
            let (Some((k, i)), Some(spec)) =
                (self.index.get(e).copied(), world.get::<MachinePart>(*e))
            else {
                return true;
            };
            // Une pièce refusée (un engrenage sans dent) n'est dans aucune machine : corrigée, elle
            // peut en rejoindre une.
            let Some(machine) = self.plant.machines.get_mut(k) else {
                return true;
            };
            let old = &machine.pieces()[i].spec;
            if old != spec {
                let same = old.links == spec.links
                    && old.material == spec.material
                    && old.moves == spec.moves
                    && old.broken == spec.broken
                    && old.unbreakable == spec.unbreakable
                    && !matches!(spec.part, PartKind::Drum { .. });
                if !same || !machine.tune(i, &spec.part) {
                    return true;
                }
            }
            moved.insert(k);
        }
        // Une machine posée sur un camion bouge d'un bloc : son montage reste le même.
        for k in moved {
            let machine = &mut self.plant.machines[k];
            let places: Vec<Option<Place>> = (self.spots[k].entities.iter())
                .map(|e| world.get::<Transform3d>(*e).map(place_of))
                .collect();
            let old: Vec<Option<Place>> = machine.pieces().iter().map(|p| p.place).collect();
            if places == old {
                continue;
            }
            let (Some(a), Some(b)) = (places[0], old[0]) else {
                return true;
            };
            let within = |p: &Place, from: &Place| {
                let d = p.at - from.at;
                let up = from.axis.cross(from.along);
                let local = |v: DVec3| DVec3::new(v.dot(from.along), v.dot(up), v.dot(from.axis));
                (local(d), local(p.axis), local(p.along))
            };
            for (now, before) in places.iter().zip(&old) {
                let (Some(now), Some(before)) = (now, before) else {
                    return true;
                };
                let (p, x, s) = within(now, &a);
                let (q, y, t) = within(before, &b);
                if p.distance_squared(q) > 1e-7
                    || x.distance_squared(y) > 1e-5
                    || s.distance_squared(t) > 1e-5
                {
                    return true;
                }
            }
            for (i, place) in places.into_iter().enumerate() {
                if let Some(place) = place {
                    machine.moved(i, place);
                }
            }
        }
        false
    }

    /// Les pièces de `entities` et leur état, dans l'ordre de leurs numéros.
    fn pieces(&self, world: &World, entities: &[Entity]) -> (Vec<(EntityId, Entity)>, Vec<Piece>) {
        let needs = |e: &Entity| {
            world
                .get::<MachinePart>(*e)
                .is_some_and(|p| p.material.is_some())
        };
        let library = entities
            .iter()
            .any(needs)
            .then(|| MatterLibrary::of(world).ok())
            .flatten();
        let mut list: Vec<(EntityId, Entity)> = entities
            .iter()
            .filter_map(|e| Some((*world.get::<EntityId>(*e)?, *e)))
            .collect();
        list.sort_unstable_by_key(|(id, _)| id.0);
        let pieces = list
            .iter()
            .filter_map(|(id, e)| {
                let spec = world.get::<MachinePart>(*e)?.clone();
                let live = self.of(*e).map(|(m, i)| m.state(i));
                Some(Piece {
                    id: *id,
                    name: world.get::<Name>(*e).map_or(String::new(), |n| n.0.clone()),
                    stuff: stuff_of(&spec, library.as_ref()),
                    place: world.get::<Transform3d>(*e).map(place_of),
                    state: live
                        .or_else(|| world.get::<MachineState>(*e).copied())
                        .unwrap_or_default(),
                    spec,
                })
            })
            .collect();
        (list, pieces)
    }

    fn rebuild(&mut self, world: &mut World, entities: &[Entity]) {
        self.builds += 1;
        let (list, pieces) = self.pieces(world, entities);
        let of: BTreeMap<EntityId, Entity> = list.iter().copied().collect();
        self.loose
            .retain(|(a, b)| of.contains_key(a) && of.contains_key(b));
        let mut plant = Plant::build(pieces, &self.loose);
        let mut index = HashMap::with_capacity(entities.len());
        let mut spots = Vec::with_capacity(plant.machines.len());
        for (k, machine) in plant.machines.iter_mut().enumerate() {
            let entities: Vec<Entity> = (machine.pieces().iter())
                .filter_map(|p| of.get(&p.id).copied())
                .collect();
            if let Some((old, _)) = self.of(entities[0]) {
                machine.inherit(old);
            }
            for (i, e) in entities.iter().enumerate() {
                index.insert(*e, (k, i));
            }
            let mut spot = Spot {
                entities,
                ..Spot::default()
            };
            spot.reach = machine.reaches();
            for i in 0..machine.pieces().len() {
                let spec = &machine.pieces()[i].spec;
                match spec.part {
                    PartKind::Drum { rope, .. } if rope.is_some() => {
                        spot.ropes
                            .push((i, rope.and_then(|r| find_entity(world, r))));
                    }
                    PartKind::Motor { .. }
                    | PartKind::WaterWheel { flow: None, .. }
                    | PartKind::Windmill { .. } => spot.fed.push(i),
                    _ => {}
                }
                if spec.moves.is_some() {
                    let old = (self.index.get(&spot.entities[i]))
                        .and_then(|(m, j)| self.spots.get(*m)?.leads.iter().find(|l| l.0 == *j))
                        .and_then(|l| l.1);
                    let same = old.filter(|l| Some(l.id) == spec.moves);
                    spot.leads.push((i, same));
                }
                let entity = spot.entities[i];
                let turn = machine.turn(i);
                if world.get::<MachineTurn>(entity).copied() != turn {
                    match turn {
                        Some(t) => world.entity_mut(entity).insert(t),
                        None => world.entity_mut(entity).remove::<MachineTurn>(),
                    };
                }
                if i > 0 && world.get::<MachineMotion>(entity).is_some() {
                    world.entity_mut(entity).remove::<MachineMotion>();
                }
            }
            spots.push(spot);
        }
        // Les pièces refusées gardent leur place dans l'index : elles ne comptent dans aucune
        // machine, mais ne font pas tout remonter à chaque tick.
        for (_, e) in &list {
            index.entry(*e).or_insert((usize::MAX, 0));
        }
        for e in entities {
            index.entry(*e).or_insert((usize::MAX, 0));
        }
        (self.plant, self.spots, self.index) = (plant, spots, index);
    }

    /// Un tick de toutes les machines. `true` : des dents ont lâché ou une pièce a cassé.
    fn advance(&mut self, world: &mut World, h: f64, now: u64) -> bool {
        let listen = self.tick.is_multiple_of(LISTEN);
        let mut again = false;
        for (machine, spot) in self.plant.machines.iter_mut().zip(&mut self.spots) {
            if machine.asleep() && !listen {
                continue;
            }
            spot.feed(world, machine);
            let was = machine.asleep();
            machine.step(h);
            if was && machine.asleep() {
                continue;
            }
            spot.drive(world, machine, h);
            if !machine.events.is_empty() {
                let before = self.loose.clone();
                let broken = machine.verdict(&mut self.loose);
                for id in &broken {
                    if let Some(i) = machine.rank_of(*id)
                        && let Some(mut p) = world.get_mut::<MachinePart>(spot.entities[i])
                    {
                        p.broken = true;
                    }
                }
                again |= !broken.is_empty() || before != self.loose;
            }
            spot.show(world, machine, now, h);
            let settled = machine.asleep();
            if (self.tick + spot.entities.len() as u64).is_multiple_of(KEEP)
                || (settled && !spot.kept)
            {
                for (i, e) in spot.entities.iter().enumerate() {
                    let state = machine.state(i);
                    if world.get::<MachineState>(*e) != Some(&state) {
                        world.entity_mut(*e).insert(state);
                    }
                }
            }
            spot.kept = settled;
        }
        again
    }
}

impl Spot {
    /// Lit ce que le monde apporte.
    fn feed(&mut self, world: &mut World, machine: &mut Machine) {
        for i in &self.fed {
            let mut feed = machine.fed(*i);
            let entity = self.entities[*i];
            let Some(place) = machine.pieces()[*i].place else {
                continue;
            };
            match machine.pieces()[*i].spec.part {
                PartKind::Motor { .. } => {
                    if world.get::<Electric>(entity).is_some() {
                        feed.power = world.get::<Power>(entity).map_or(0.0, |p| p.level.into());
                    }
                }
                PartKind::WaterWheel { radius, .. } => {
                    let r = f64::from(radius);
                    let found = world
                        .get_resource::<Basins>()
                        .and_then(|b| b.surface_exactly(place.at));
                    (feed.stream, feed.depth) = found.map_or((0.0, 0.0), |s| {
                        let along = place.axis.cross(DVec3::NEG_Y).normalize_or_zero();
                        let flow = DVec3::new(s.velocity.x.into(), 0.0, s.velocity.y.into());
                        let deep = f64::from(s.surface) - (place.at.y - r);
                        (flow.dot(along), deep.clamp(0.0, 0.5 * r))
                    });
                }
                PartKind::Windmill { .. } => {
                    feed.stream = world
                        .get_resource::<WindField>()
                        .map_or(0.0, |w| w.at(place.at.as_vec3()).as_dvec3().dot(place.axis));
                }
                _ => {}
            }
            machine.feed(*i, feed);
        }
        for (i, rope) in &self.ropes {
            let PartKind::Drum { radius, lines, .. } = machine.pieces()[*i].spec.part else {
                continue;
            };
            let mut feed = machine.fed(*i);
            let reel = rope.and_then(|r| world.get_resource::<Ropes>()?.reel(r));
            if let Some(reel) = reel {
                // La corde rebondit un peu : le tambour sent la moyenne de deux ticks.
                feed.load = 0.5 * (feed.load + reel.tension.max(0.0));
                feed.mass = feed.load / crate::laws::G;
                let turn = f64::from(lines.max(1)) / f64::from(radius);
                let at = machine.place(*i);
                feed.stops = Some([
                    at - (reel.limits[1] - reel.length).max(0.0) * turn,
                    at + (reel.length - reel.limits[0]).max(0.0) * turn,
                ]);
            } else {
                (feed.load, feed.mass, feed.stops) = (0.0, 0.0, None);
            }
            machine.feed(*i, feed);
        }
        for (i, lead) in &mut self.leads {
            if lead.is_none() {
                *lead = hold(world, machine, *i, self.entities[*i]);
            }
            let Some(lead) = lead else { continue };
            let felt = world
                .get_resource_mut::<Physics3d>()
                .and_then(|mut p| p.led_joint(lead.id, lead.index));
            let (Some([_, effort]), Some(way)) = (felt, lead.way(world, machine, *i)) else {
                continue;
            };
            let mut feed = machine.fed(*i);
            let carried = lead.heft(world).unwrap_or(0.0);
            // Ce que demande l'accélération du corps est compté par sa masse, pas par sa charge.
            let push = f64::from(effort) - carried * lead.last[1];
            feed.load = 0.5 * (feed.load + push / way);
            feed.mass = carried / (way * way);
            machine.feed(*i, feed);
        }
    }

    /// Fait tourner treuils et objets menés.
    fn drive(&mut self, world: &mut World, machine: &Machine, h: f64) {
        for (i, rope) in &self.ropes {
            let PartKind::Drum { radius, lines, .. } = machine.pieces()[*i].spec.part else {
                continue;
            };
            if let (Some(rope), Some(ropes)) = (rope, world.get_resource::<Ropes>()) {
                let pull = machine.mean_speed(*i) * f64::from(radius) / f64::from(lines.max(1));
                ropes.wind(*rope, -pull);
            }
        }
        for (i, lead) in &mut self.leads {
            let Some(lead) = lead else { continue };
            let Some(way) = lead.way(world, machine, *i) else {
                continue;
            };
            let place = machine.place(*i);
            let speed = if let (true, true) = (lead.hinge, machine.pieces()[*i].spec.part.slides())
            {
                // Vérin sur une charnière : la longueur visée, par le bras de levier du moment.
                let far = lead.length(world, machine, *i).unwrap_or(0.0);
                let closed = *lead.offset.get_or_insert(far - place);
                (closed + place - far) / h / way
            } else {
                let Some([at, _]) = world
                    .get_resource_mut::<Physics3d>()
                    .and_then(|mut p| p.led_joint(lead.id, lead.index))
                else {
                    continue;
                };
                let offset = *lead.offset.get_or_insert(f64::from(at) - lead.sign * place);
                let mut gap = offset + lead.sign * place - f64::from(at);
                if lead.hinge {
                    gap -= (gap / std::f64::consts::TAU).round() * std::f64::consts::TAU;
                }
                gap / h
            };
            let most = if lead.hinge { 10.0 } else { 20.0 };
            let speed = speed.clamp(-most, most);
            if let Some(mut physics) = world.get_resource_mut::<Physics3d>() {
                physics.lead_joint(lead.id, lead.index, Some([speed as f32, 1e12]));
            }
            lead.last = [speed, (speed - lead.last[0]) / h];
        }
    }

    /// Envoie le mouvement s'il s'écarte de ce que chacun en déduit.
    fn show(&mut self, world: &mut World, machine: &Machine, now: u64, h: f64) {
        let motion = machine.motion(now);
        let stopped = machine.asleep();
        let off = self.sent.turns.len() != motion.turns.len()
            || motion.turns.iter().enumerate().any(|(g, [a, v])| {
                let guess = self.sent.angle(g, now as f64, h);
                (a - guess).abs() * self.reach[g] > DRIFT
                    || (stopped && self.sent.turns[g] != [*a, *v])
            });
        if !off || world.get_entity(self.entities[0]).is_err() {
            return;
        }
        self.sent = motion.clone();
        world.entity_mut(self.entities[0]).insert(motion);
    }
}

/// Cherche l'articulation que mène la pièce `i`.
fn hold(world: &mut World, machine: &Machine, i: usize, entity: Entity) -> Option<Lead> {
    let id = machine.pieces()[i].spec.moves?;
    let target = find_entity(world, id)?;
    let joints = world.get::<Joints3d>(target)?;
    let (index, joint) = (joints.links.iter().enumerate())
        .find(|(_, j)| matches!(j.kind, JointKind::Hinge | JointKind::Slider))?;
    let (hinge, axis) = (joint.kind == JointKind::Hinge, joint.axis);
    let t = *world.get::<Transform3d>(target)?;
    let place = machine.pieces()[i].place?;
    let slides = machine.pieces()[i].spec.part.slides();
    let axis = (t.quat() * axis).as_dvec3();
    let own = if slides { place.along } else { place.axis };
    let mut hook = machine.pieces()[i].spec.hook;
    if slides && hinge && hook.is_none() {
        let far = CLOSED * f64::from(machine.pieces()[i].spec.part.reach()) + machine.place(i);
        let eye = place.at + place.along * far;
        let local = t.quat().inverse() * (eye - t.position()).as_vec3();
        hook = Some(local);
        if let Some(mut spec) = world.get_mut::<MachinePart>(entity) {
            spec.hook = hook;
        }
    }
    Some(Lead {
        target,
        id,
        index,
        hinge,
        offset: None,
        sign: if own.dot(axis) < 0.0 { -1.0 } else { 1.0 },
        hook,
        last: [0.0; 2],
    })
}

impl Lead {
    /// Axe et point de l'articulation, et point tenu par la tige (monde).
    fn frame(&self, world: &World) -> Option<(DVec3, DVec3, DVec3)> {
        let t = world.get::<Transform3d>(self.target)?;
        let joint = world.get::<Joints3d>(self.target)?.links.get(self.index)?;
        let to = |p: Vec3| t.position() + (t.quat() * p).as_dvec3();
        let axis = (t.quat() * joint.axis).as_dvec3().normalize_or(DVec3::X);
        Some((
            axis,
            to(joint.anchor * t.scale),
            to(self.hook.unwrap_or_default()),
        ))
    }

    /// Longueur du vérin, de sa base à l'œil de sa tige.
    fn length(&self, world: &World, machine: &Machine, i: usize) -> Option<f64> {
        let (_, _, eye) = self.frame(world)?;
        Some(eye.distance(machine.pieces()[i].place?.at))
    }

    /// Mouvement de la pièce pour une unité de mouvement de l'articulation.
    fn way(&self, world: &World, machine: &Machine, i: usize) -> Option<f64> {
        if !(self.hinge && machine.pieces()[i].spec.part.slides()) {
            return Some(self.sign);
        }
        let (axis, pivot, eye) = self.frame(world)?;
        let along = (eye - machine.pieces()[i].place?.at).normalize_or_zero();
        let arm = axis.cross(eye - pivot).dot(along);
        // Au point mort, il ne pousse plus rien : on garde un bras d'un centimètre.
        Some(if arm.abs() < 0.01 {
            0.01_f64.copysign(arm)
        } else {
            arm
        })
    }

    /// Masse, ou inertie autour de la charnière.
    fn heft(&self, world: &World) -> Option<f64> {
        let (axis, pivot, _) = self.frame(world)?;
        let [mass, spin] =
            (world.get_resource::<Physics3d>()?).heft(self.target, pivot, axis.as_vec3())?;
        Some(f64::from(if self.hinge { spin } else { mass }))
    }
}
