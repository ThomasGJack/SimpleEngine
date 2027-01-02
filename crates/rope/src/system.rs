//! Des composants au calcul, et retour.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use glam::{DVec3, Vec3};
use se_command::MatterLibrary;
use se_core::{Engine, FixedStep};
use se_ecs::change_detection::{DetectChanges, Tick};
use se_ecs::entity::Entity;
use se_ecs::query::{Changed, Or, QueryState, With};
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::{Mut, World};
use se_ecs::{EntityId, Pulley, Rope, RopeLine, RopeState, Transform3d, find_entity};
use se_physics::{Collider3d, KinematicMass, Physics3d, RigidBody3d};
use se_wind::WindField;
use serde::Serialize;

use crate::live::{Anchor, Form, Live, Sheave, Strand, Tug, rank};
use crate::matter::RopeMatter;
use crate::mesh::Grain;
use crate::reeve::{Reeve, Wheel};
use crate::web::{Chain, Hold, Law};

/// Brins d'une corde au repos, au plus fin et au plus grossier.
const PIECES: f64 = 16.0;
/// Le vent réveille une corde quand il la pousse de cette part de son poids.
const BREEZE: f64 = 0.04;
/// Une corde endormie regarde ses attaches et le vent un tick sur tant.
const LISTEN: usize = 4;
/// Une corde impossible à construire est réessayée un tick sur tant.
const RETRY: usize = 20;
/// Une corde plus courte que la distance de ses bouts part tendue de cet allongement au plus.
const SNUG: f64 = 1e-4;

/// Corde connue du calcul.
struct Known {
    rope: Rope,
    seen: [Tick; 3],
    strand: usize,
    /// Objets tenus : premier bout, second bout, puis poulies.
    held: Vec<Option<Entity>>,
    /// Dernière forme montrée, et ticks écoulés depuis.
    shown: Vec<Vec<DVec3>>,
    age: u32,
    /// Endormie, et sa forme de repos est déjà dans l'ECS.
    stored: bool,
}

/// Cordes de la scène (ressource). Tout se reconstruit à partir de l'ECS.
#[derive(Resource, Default)]
pub struct Ropes {
    live: Arc<Mutex<Live>>,
    known: BTreeMap<Entity, Known>,
    problems: BTreeMap<Entity, String>,
    tick: usize,
    /// Durée du dernier tick : préparation et retour (ms).
    pub around_ms: f32,
}

/// Mesures d'une corde.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RopeReport {
    /// Longueur sans effort (m).
    pub length: f32,
    /// Tension aux deux bouts (N).
    pub ends_newtons: [f32; 2],
    /// Plus forte tension le long de la corde (N).
    pub most_newtons: f32,
    /// Tension qui la casse (N), à l'état neuf.
    pub breaks_at_newtons: f32,
    /// Part de la section encore entière au point le plus usé ; 0 : coupée.
    pub whole: f32,
    /// Tension d'un bout à l'autre : place (monde, m) et effort (N).
    pub along: Vec<([f32; 3], f32)>,
    /// Points posés sur un solide.
    pub touching: usize,
    /// Endroits où elle appuie sur une autre corde, ou sur elle-même.
    pub crossing: usize,
    /// Points du calcul.
    pub points: usize,
    /// Immobile : ne coûte plus rien.
    pub asleep: bool,
}

impl Ropes {
    /// Cordes qui ne peuvent pas marcher, avec le remède.
    pub fn problems(&self) -> impl Iterator<Item = (Entity, &str)> {
        self.problems.iter().map(|(e, t)| (*e, t.as_str()))
    }

    /// Nombre de cordes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.known.len()
    }

    /// `true` s'il n'y en a aucune.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.known.is_empty()
    }

    /// Points × passages du dernier tick, pas de calcul, cordes éveillées.
    #[must_use]
    pub fn effort(&self) -> (u64, u32, usize) {
        let live = self.lock();
        let awake = live.strands.iter().filter(|s| !s.asleep).count();
        (live.work, live.steps, awake)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Durée du calcul au dernier tick : préparation, équilibre, retour (ms).
    #[must_use]
    pub fn spent_ms(&self) -> [f32; 3] {
        self.lock().spent
    }

    /// Mesures de la corde `entity`.
    #[must_use]
    pub fn report(&self, entity: Entity) -> Option<RopeReport> {
        let known = self.known.get(&entity)?;
        let live = self.lock();
        let s = live.strands.get(known.strand)?;
        let mut along = Vec::new();
        let (mut touching, mut points, mut whole) = (0, 2, 1.0_f64);
        match &s.form {
            Form::Chain(c) => {
                points = c.nodes.len();
                touching = c.nodes.iter().filter(|n| n.touches()).count();
                for seg in &c.segments {
                    whole = whole.min(seg.whole);
                    let [a, b] = seg.ends.map(|e| c.nodes[e as usize].at);
                    along.push((a.midpoint(b).as_vec3().to_array(), seg.tension as f32));
                }
            }
            Form::Reeve(r, _) => {
                whole = r.whole;
                for (p, t) in r.points.as_chunks::<2>().0.iter().zip(&r.tension) {
                    along.push((p[0].midpoint(p[1]).as_vec3().to_array(), *t as f32));
                }
            }
        }
        Some(RopeReport {
            length: s.rest() as f32,
            ends_newtons: {
                let [a, b] = s.pulls.map(|p| p as f32);
                if s.turned { [b, a] } else { [a, b] }
            },
            most_newtons: s.tension() as f32,
            breaks_at_newtons: s.law.strength as f32,
            whole: whole as f32,
            along,
            touching,
            crossing: s.knots.iter().filter(|k| k.1.at.push > 0.0).count(),
            points,
            asleep: s.asleep,
        })
    }
}

/// Corde vue de son treuil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reel {
    /// Tension au premier bout (N).
    pub tension: f64,
    /// Longueur déroulée (m).
    pub length: f64,
    /// Longueurs permises (m).
    pub limits: [f64; 2],
}

impl Ropes {
    /// La corde au tambour d'une machine (phase 209).
    #[must_use]
    pub fn reel(&self, rope: Entity) -> Option<Reel> {
        let strand = self.known.get(&rope)?.strand;
        let live = self.lock();
        let s = live.strands.get(strand)?;
        Some(Reel {
            tension: s.pulls[usize::from(s.turned)],
            length: s.rest(),
            limits: s.winch_limits,
        })
    }

    /// Enroule (négatif) ou déroule la corde à `speed` m/s jusqu'au prochain appel, sans toucher à
    /// son composant.
    pub fn wind(&self, rope: Entity, speed: f64) {
        let Some(strand) = self.known.get(&rope).map(|k| k.strand) else {
            return;
        };
        let mut live = self.lock();
        if let Some(s) = live.strands.get_mut(strand)
            && s.winch != speed
        {
            s.winch = speed;
            s.wake();
            live.stale = true;
        }
    }
}

/// Installe les deux systèmes, autour de la physique.
pub fn install_ropes(engine: &mut Engine) {
    if engine.world.contains_resource::<Ropes>() {
        return;
    }
    engine.world.insert_resource(Ropes::default());
    engine
        .world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .reset("ropes", |world, _| {
            world.insert_resource(Ropes::default());
        });
    engine.add_fixed_systems(ropes_before_physics.before(se_physics::physics3d_step));
    engine.add_fixed_systems(ropes_after_physics.after(se_physics::physics3d_step));
    crate::spans::install(engine);
}

fn with_ropes(world: &mut World, run: impl FnOnce(&mut World, &mut Physics3d, &mut Ropes)) {
    world.resource_scope(|world, mut ropes: Mut<Ropes>| {
        if world.contains_resource::<Physics3d>() {
            world.resource_scope(|world, mut physics: Mut<Physics3d>| {
                run(world, &mut physics, &mut ropes);
            });
        }
    });
}

fn changed<T: se_ecs::component::Component>(world: &World, entity: Entity) -> Tick {
    world
        .get_entity(entity)
        .ok()
        .and_then(|e| e.get_ref::<T>().map(|r| r.last_changed()))
        .unwrap_or(Tick::new(0))
}

fn stamps(world: &World, entity: Entity) -> [Tick; 3] {
    [
        changed::<Rope>(world, entity),
        changed::<RopeState>(world, entity),
        changed::<Transform3d>(world, entity),
    ]
}

/// Point d'un objet dans le monde.
fn point_of(world: &World, entity: Entity, anchor: Vec3) -> DVec3 {
    world.get::<Transform3d>(entity).map_or(DVec3::ZERO, |t| {
        t.position() + (t.quat() * (anchor * t.scale)).as_dvec3()
    })
}

/// Attache d'un bout sur `target`, ou sur l'objet mobile qui le porte (poulie posée sur une caisse,
/// crochet d'une voiture).
fn anchor_on(world: &World, physics: &Physics3d, target: Entity, anchor: Vec3) -> Anchor {
    let rapier = physics.rapier();
    let body = |e: Entity| {
        physics
            .collider_of(e)
            .and_then(|c| rapier.colliders.get(c)?.parent())
            .filter(|b| rapier.bodies.get(*b).is_some_and(|b| !b.is_fixed()))
    };
    if let Some(b) = body(target) {
        let scale = world
            .get::<Transform3d>(target)
            .map_or(Vec3::ONE, |t| t.scale);
        return Anchor::Body(b, (anchor * scale).as_dvec3());
    }
    let point = point_of(world, target, anchor);
    let mut above = se_ecs::parent_of(world, target);
    for _ in 0..16 {
        let Some(e) = above else { break };
        if let (Some(b), Some(t)) = (body(e), world.get::<Transform3d>(e)) {
            let local = t.quat().as_dquat().inverse() * (point - t.position());
            return Anchor::Body(b, local);
        }
        above = se_ecs::parent_of(world, e);
    }
    Anchor::World(point, DVec3::ZERO)
}

/// Un objet sans corps, déplacé par un script : la corde suit son trajet depuis `old`.
fn trail(mut next: Anchor, old: Anchor, dt: f64) -> Anchor {
    if let (Anchor::World(p, v), Anchor::World(old, _)) = (&mut next, old) {
        let step = p.distance(old);
        if step < 2.0 {
            *v = if step > 1e-6 {
                (*p - old) / dt
            } else {
                DVec3::ZERO
            };
            *p = old;
        }
    }
    next
}

/// Relève les poulies d'un palan : l'objet qui en porte une n'a parfois de corps qu'après le
/// premier pas, ou change de porteur. Rend `true` si une poulie a changé d'attache.
fn turn_wheels(
    world: &World,
    physics: &Physics3d,
    s: &mut Strand,
    held: &[Option<Entity>],
    dt: f64,
) -> bool {
    let turned = s.turned;
    let Form::Reeve(reeve, sheaves) = &mut s.form else {
        return false;
    };
    let count = sheaves.len();
    let mut changed = false;
    for (i, target) in held.iter().skip(2).enumerate().take(count) {
        let slot = if turned { count - 1 - i } else { i };
        let Some(target) = *target else { continue };
        let (Some(pulley), Some(t)) = (
            world.get::<Pulley>(target),
            world.get::<Transform3d>(target),
        ) else {
            continue;
        };
        let next = trail(
            anchor_on(world, physics, target, pulley.center),
            sheaves[slot].anchor,
            dt,
        );
        if next == sheaves[slot].anchor {
            continue;
        }
        let axis = t.quat().as_dquat() * pulley.axis.as_dvec3().normalize_or(DVec3::Z);
        reeve.wheels[slot].axis = match next {
            Anchor::Body(b, _) => physics.rapier().bodies.get(b).map_or(axis, |b| {
                crate::solid::turn(b.position().rotation).inverse() * axis
            }),
            _ => axis,
        };
        // La place d'une poulie sur un même corps ne bouge qu'aux arrondis près.
        let same = matches!((next, sheaves[slot].anchor),
            (Anchor::Body(a, p), Anchor::Body(b, q)) if a == b && p.distance(q) < 0.001);
        if !same {
            sheaves[slot].anchor = next;
            changed = true;
        }
    }
    changed
}

/// Plus longue corde calculée (m) : au-delà des plus longs câbles de téléphérique.
const LONGEST: f64 = 10_000.0;

/// Loi d'une corde.
///
/// # Errors
/// Réglage impossible, avec le remède.
pub fn law_of(rope: &Rope, library: &se_matter::Library) -> Result<Law, String> {
    let d = rope.diameter.unwrap_or(rope.kind.usual());
    if !d.is_finite() || !(0.0005..=1.0).contains(&d) {
        return Err(format!(
            "diameter = {d} m : attendu entre 0.0005 et 1 (pour une {}, {} d'habitude)",
            rope.kind.label(),
            rope.kind.usual()
        ));
    }
    let material = rope.material.as_deref().map(|m| (library, m));
    let mut law = rope.kind.law(f64::from(d), material)?;
    if let Some(f) = rope.friction {
        if !f.is_finite() || !(0.0..=3.0).contains(&f) {
            return Err(format!("friction = {f} : attendu entre 0 et 3"));
        }
        law.friction = f64::from(f);
    }
    law.most = law.strength * if rope.unbreakable { 30.0 } else { 10.0 };
    Ok(law)
}

/// Points de départ : la chaînette de longueur `length` entre `a` et `b`, déjà en équilibre.
fn drape(a: DVec3, b: DVec3, length: f64) -> Vec<DVec3> {
    let span = a.distance(b);
    let slack = (length - span).max(0.0);
    if slack <= 1e-3 * length {
        return (0..=4).map(|i| a.lerp(b, f64::from(i) / 4.0)).collect();
    }
    let pieces = PIECES as usize;
    let at = |i: usize| length * i as f64 / pieces as f64;
    let flat = DVec3::new(b.x - a.x, 0.0, b.z - a.z);
    let (away, rise) = (flat.length(), b.y - a.y);
    if away < 0.05 * length {
        // Deux bouts l'un au-dessus de l'autre : la corde fait une boucle étroite.
        let aside = flat.normalize_or(DVec3::X) * (0.02 * length);
        let low = 0.5 * (length - rise);
        return (0..=pieces)
            .map(|i| {
                let s = at(i);
                let y = if s < low { -s } else { s - 2.0 * low };
                let t = i as f64 / pieces as f64;
                a + flat * t + DVec3::Y * y + aside * (4.0 * t * (1.0 - t))
            })
            .collect();
    }
    // sinh(u) / u = √(L² − v²) / d, puis la chaînette y = c · cosh((x − x₀) / c).
    let ratio = (length * length - rise * rise).max(0.0).sqrt() / away;
    let (mut below, mut above) = (1e-6, 20.0);
    for _ in 0..60 {
        let u = 0.5 * (below + above);
        if f64::sinh(u) / u < ratio {
            below = u;
        } else {
            above = u;
        }
    }
    let c = away / (below + above);
    let start = c * ((rise / length).atanh()) - 0.5 * away;
    let foot = c * (start / c).sinh();
    (0..=pieces)
        .map(|i| {
            let x = c * ((foot + at(i)) / c).asinh();
            let y = c * ((x / c).cosh() - (start / c).cosh());
            a + flat * ((x - start) / away) + DVec3::Y * y
        })
        .collect()
}

struct Built {
    strand: Strand,
    held: Vec<Option<Entity>>,
}

fn build(
    world: &mut World,
    physics: &Physics3d,
    entity: Entity,
    rope: &Rope,
    library: &se_matter::Library,
) -> Result<Built, String> {
    let law = law_of(rope, library)?;
    let base = world
        .get::<Transform3d>(entity)
        .map_or(DVec3::ZERO, Transform3d::position);
    let mut held = Vec::new();
    let mut find = |world: &mut World, id: Option<EntityId>, what: &str| match id {
        None => {
            held.push(None);
            Ok(None)
        }
        Some(id) => {
            let found = find_entity(world, id).filter(|e| world.get::<Transform3d>(*e).is_some());
            // Attaché à un porteur dans ce même tick : le lien n'est pas encore établi.
            if found.is_some_and(|e| {
                world.get::<se_ecs::Parent>(e).is_some() && se_ecs::parent_of(world, e).is_none()
            }) {
                se_ecs::propagate_attachments(world);
            }
            held.push(found);
            found.map(Some).ok_or_else(|| {
                format!(
                    "{what} = {} : aucun objet 3D ne porte cet ID ; donner l'ID d'un objet de la \
                     scène, ou le retirer pour fixer ce bout au monde",
                    id.0
                )
            })
        }
    };
    let ends = [
        (rope.from, rope.from_anchor, rope.from_free, "from"),
        (rope.to, rope.to_anchor, rope.to_free, "to"),
    ];
    let mut places = [base; 2];
    let mut anchors = [Anchor::Free; 2];
    let mut owners = [None; 2];
    for (k, (id, anchor, free, what)) in ends.into_iter().enumerate() {
        match find(world, id, what)? {
            Some(target) => {
                places[k] = point_of(world, target, anchor);
                anchors[k] = anchor_on(world, physics, target, anchor);
                owners[k] = Some(target.to_bits());
            }
            None => {
                places[k] = base + anchor.as_dvec3();
                anchors[k] = Anchor::World(places[k], DVec3::ZERO);
            }
        }
        if free {
            (anchors[k], owners[k]) = (Anchor::Free, None);
        }
    }
    let mut wheels = Vec::new();
    for id in &rope.via {
        let Some(target) = find(world, Some(*id), "via")? else {
            continue;
        };
        let pulley = *world.get::<Pulley>(target).ok_or_else(|| {
            format!(
                "via : l'objet {} n'est pas une poulie ; lui ajouter le composant « Pulley »",
                id.0
            )
        })?;
        let t = *world
            .get::<Transform3d>(target)
            .ok_or("poulie sans place")?;
        wheels.push((
            pulley,
            point_of(world, target, pulley.center),
            anchor_on(world, physics, target, pulley.center),
            t.quat().as_dquat() * pulley.axis.as_dvec3().normalize_or(DVec3::Z),
        ));
    }
    if (rope.length).is_some_and(|l| !l.is_finite() || l <= 0.0 || f64::from(l) > LONGEST) {
        return Err(format!(
            "length : attendu un nombre de mètres supérieur à 0, au plus {LONGEST}"
        ));
    }
    // Un bout à des milliards de mètres occuperait le calcul sans fin.
    let stops: Vec<DVec3> = std::iter::once(places[0])
        .chain(wheels.iter().map(|w| w.1))
        .chain(std::iter::once(places[1]))
        .collect();
    let span: f64 = stops.windows(2).map(|w| w[0].distance(w[1])).sum();
    if !span.is_finite() || span > LONGEST {
        return Err(format!(
            "les deux bouts sont à {span:.0} m l'un de l'autre, au plus {LONGEST} : rapprocher \
             from_anchor et to_anchor, donnés en mètres"
        ));
    }
    let state = world.get::<RopeState>(entity).cloned().unwrap_or_default();
    let mut strand = if wheels.is_empty() {
        let kept = state.rests.len() > 1 && state.points.len() == state.rests.len() + 1;
        let mut chain = if kept {
            resume(&state, base, law)
        } else {
            let span = places[0].distance(places[1]);
            let length = rope.length.map_or(span * (1.0 - SNUG), f64::from).max(0.02);
            // Trop courte, elle tire dès le départ ; ce qui dépasse la rupture n'aurait pas de sens.
            Chain::line(&drape(places[0], places[1], length), law, Some(length))
        };
        chain.renew();
        Strand::new(entity, Form::Chain(chain), law, anchors)
    } else {
        reeved((&state, base), rope, law, places, anchors, &wheels, physics)?
    };
    strand.owners = if strand.turned {
        [owners[1], owners[0]]
    } else {
        owners
    };
    strand.unbreakable = rope.unbreakable;
    strand.grain = Grain {
        longest: (strand.rest() / 3.0).clamp(0.15, 12.0),
        shortest: (0.5 * strand.rest() / PIECES).max(0.03),
    };
    tune(&mut strand, rope);
    strand.asleep = state.resting;
    strand.bounds();
    Ok(Built { strand, held })
}

fn tune(strand: &mut Strand, rope: &Rope) {
    strand.winch = f64::from(rope.winch);
    strand.winch_limits = [
        f64::from(rope.winch_min.max(0.05)),
        if rope.winch_max > 0.0 {
            f64::from(rope.winch_max)
        } else {
            f64::MAX
        },
    ];
}

fn resume(state: &RopeState, base: DVec3, law: Law) -> Chain {
    let at: Vec<DVec3> = state.points.iter().map(|p| base + p.as_dvec3()).collect();
    let mut chain = Chain::line(&at, law, None);
    for (s, rest) in chain.segments.iter_mut().zip(&state.rests) {
        s.rest = f64::from(*rest).max(1e-5);
    }
    for (s, whole) in chain.segments.iter_mut().zip(&state.wholes) {
        s.whole = f64::from(*whole);
    }
    for (n, v) in chain.nodes.iter_mut().zip(&state.velocities) {
        n.velocity = v.as_dvec3();
    }
    chain
}

type Passed = (Pulley, DVec3, Anchor, DVec3);

fn reeved(
    (state, base): (&RopeState, DVec3),
    rope: &Rope,
    law: Law,
    places: [DVec3; 2],
    anchors: [Anchor; 2],
    wheels: &[Passed],
    physics: &Physics3d,
) -> Result<Strand, String> {
    if rope.from_free || rope.to_free {
        return Err("une corde qui passe par des poulies doit être attachée aux deux bouts".into());
    }
    let mut path = vec![places[0]];
    path.extend(wheels.iter().map(|w| w.1));
    path.push(places[1]);
    let still = |p: DVec3| Hold::World(p, DVec3::ZERO);
    let list: Vec<Wheel> = wheels
        .iter()
        .enumerate()
        .map(|(i, (pulley, center, anchor, axis))| {
            let turned = match anchor {
                Anchor::Body(b, _) => physics.rapier().bodies.get(*b).map_or(*axis, |b| {
                    crate::solid::turn(b.position().rotation).inverse() * *axis
                }),
                _ => *axis,
            };
            Wheel {
                hold: still(*center),
                axis: turned,
                radius: f64::from(pulley.radius.max(0.005)) + law.radius,
                side: Wheel::side(path[i], path[i + 1], path[i + 2], *axis),
                friction: -f64::from(pulley.efficiency.clamp(0.2, 1.0)).ln() / std::f64::consts::PI,
                tangents: [*center; 2],
                center: *center,
                turned: *axis,
            }
        })
        .collect();
    // La longueur se mesure avec les axes du monde, avant que les corps ne les portent.
    let mut flat = Reeve::new(places.map(still), list.clone(), law, 1.0);
    for (w, (.., axis)) in flat.wheels.iter_mut().zip(wheels) {
        w.axis = *axis;
    }
    let snug = crate::web::Web::default().reeved_length(&flat);
    let kept = state.rests.first().filter(|_| state.rests.len() == 1);
    let rest = kept
        .copied()
        .or(rope.length)
        .map_or(snug * (1.0 - SNUG), f64::from);
    let mut reeve = Reeve::new(places.map(still), list, law, rest);
    if let Some(whole) = state.wholes.first().filter(|_| state.wholes.len() == 1) {
        reeve.whole = f64::from(*whole);
    }
    reeve.points = path
        .iter()
        .flat_map(|p| [*p, *p])
        .skip(1)
        .take(2 * wheels.len() + 2)
        .collect();
    // Les bras de levier viennent des attaches, relues à chaque sous-pas.
    let mut sheaves = wheels
        .iter()
        .map(|(_, _, anchor, _)| Sheave { anchor: *anchor })
        .collect::<Vec<Sheave>>();
    // Le treuil est au premier bout ; dans le palan, il enroule au second.
    reeve.turn_round();
    sheaves.reverse();
    let [a, b] = anchors;
    let form = if state.rests.len() > 1 && state.points.len() == state.rests.len() + 1 {
        // Déjà cassée dans la partie reprise.
        Form::Chain(resume(state, base, law))
    } else {
        Form::Reeve(reeve, sheaves)
    };
    let mut strand = Strand::new(Entity::PLACEHOLDER, form, law, [b, a]);
    strand.turned = true;
    Ok(strand)
}

type Moved = Or<(Changed<Rope>, Changed<RopeState>, Changed<Transform3d>)>;
type Touched = QueryState<(Entity, Option<&'static EntityId>), (With<Rope>, Moved)>;

/// Système exclusif : aligne les cordes du calcul sur les composants.
pub fn ropes_before_physics(
    world: &mut World,
    all: &mut QueryState<(), With<Rope>>,
    touched: &mut Touched,
) {
    let count = all.iter(world).count();
    if count == 0
        && world
            .get_resource::<Ropes>()
            .is_none_or(|r| r.known.is_empty() && r.problems.is_empty())
    {
        return;
    }
    let started = web_time::Instant::now();
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut ropes: Vec<(u64, Entity)> = touched
        .iter(world)
        .map(|(e, id)| (id.map_or(e.to_bits(), |id| id.0), e))
        .collect();
    with_ropes(world, |world, physics, all| {
        if all.tick.is_multiple_of(RETRY) {
            let id = |e: Entity| world.get::<EntityId>(e).map_or(e.to_bits(), |id| id.0);
            ropes.extend(all.problems.keys().map(|e| (id(*e), *e)));
        }
        ropes.sort_unstable();
        ropes.dedup();
        align(world, physics, all, &ropes, count);
        follow(world, physics, all);
        let shared = Arc::clone(&all.live);
        let mut live = all.lock();
        live.begin_tick(f64::from(dt));
        let any = !live.strands.is_empty();
        drop(live);
        if any {
            physics.set_driver(Entity::PLACEHOLDER, Box::new(Tug(shared)));
        } else {
            physics.remove_driver(Entity::PLACEHOLDER);
        }
        all.around_ms = started.elapsed().as_secs_f32() * 1000.0;
    });
}

/// Crée, règle et retire les cordes. `ropes` : celles qui ont changé ; `count` : leur nombre total.
fn align(
    world: &mut World,
    physics: &mut Physics3d,
    all: &mut Ropes,
    ropes: &[(u64, Entity)],
    count: usize,
) {
    let mut mirrored = false;
    let mut library = None;
    for (_, entity) in ropes {
        let seen = stamps(world, *entity);
        let known = all.known.get(entity);
        if known.is_some_and(|k| k.seen == seen) {
            continue;
        }
        let Some(rope) = world.get::<Rope>(*entity).cloned() else {
            continue;
        };
        if let Some(k) = all.known.get_mut(entity)
            && k.seen[1..] == seen[1..]
            && same_but_winch(&k.rope, &rope)
        {
            let (at, length) = (k.strand, rope.length);
            let before = k.rope.length;
            (k.rope, k.seen) = (rope.clone(), seen);
            let mut live = all.lock();
            if let Some(strand) = live.strands.get_mut(at) {
                tune(strand, &rope);
                if length != before
                    && let Some(length) = length
                {
                    strand.stretch_to(f64::from(length));
                }
                strand.wake();
            }
            live.stale = true;
            continue;
        }
        if !mirrored && waits_for_a_body(world, physics, &rope) {
            physics.mirror(world);
            mirrored = true;
        }
        let edited = all
            .known
            .get(entity)
            .is_some_and(|k| k.rope != rope || k.seen[2] != seen[2]);
        if edited && all.known.get(entity).is_some_and(|k| k.seen[1] == seen[1]) {
            // Réglée à la main : elle repart de ses attaches, pas de sa dernière forme.
            if let Some(mut state) = world.get_mut::<RopeState>(*entity) {
                *state = RopeState::default();
            }
        }
        forget(all, *entity);
        // Copiée seulement les jours où une corde change.
        let library = library.get_or_insert_with(|| MatterLibrary::of(world));
        let built = match library {
            Ok(library) => build(world, physics, *entity, &rope, library),
            Err(e) => Err(e.to_string()),
        };
        match built {
            Ok(built) => {
                all.problems.remove(entity);
                let mut live = all.lock();
                let strand = live.strands.len();
                let mut new = built.strand;
                new.entity = *entity;
                live.strands.push(Box::new(new));
                live.stale = true;
                drop(live);
                let seen = stamps(world, *entity);
                all.known.insert(
                    *entity,
                    Known {
                        rope,
                        seen,
                        strand,
                        held: built.held,
                        shown: Vec::new(),
                        age: 0,
                        stored: false,
                    },
                );
            }
            Err(e) => {
                all.problems.insert(*entity, e);
            }
        }
    }
    sweep(world, all, count);
}

/// Retire les cordes qui ne sont plus dans la scène.
fn sweep(world: &World, all: &mut Ropes, count: usize) {
    if all.known.len() + all.problems.len() == count {
        return;
    }
    let here = |e: &Entity| world.get::<Rope>(*e).is_some();
    let gone: Vec<Entity> = all.known.keys().filter(|e| !here(e)).copied().collect();
    for entity in gone {
        forget(all, entity);
    }
    all.problems.retain(|e, _| here(e));
}

fn waits_for_a_body(world: &mut World, physics: &Physics3d, rope: &Rope) -> bool {
    let ids = rope.from.iter().chain(&rope.to).chain(&rope.via);
    for id in ids.copied().collect::<Vec<EntityId>>() {
        if let Some(e) = find_entity(world, id)
            && (world.get::<Collider3d>(e).is_some() || world.get::<RigidBody3d>(e).is_some())
            && physics.collider_of(e).is_none()
        {
            return true;
        }
    }
    false
}

fn same_but_winch(a: &Rope, b: &Rope) -> bool {
    let plain = |r: &Rope| Rope {
        winch: 0.0,
        winch_min: 0.0,
        winch_max: 0.0,
        length: None,
        ..r.clone()
    };
    a.length.is_some() == b.length.is_some() && plain(a) == plain(b)
}

fn forget(all: &mut Ropes, entity: Entity) {
    let Some(known) = all.known.remove(&entity) else {
        return;
    };
    let mut live = all.lock();
    live.strands.swap_remove(known.strand);
    live.stale = true;
    let moved = live.strands.get(known.strand).map(|s| s.entity);
    drop(live);
    if let Some(k) = moved.and_then(|e| all.known.get_mut(&e)) {
        k.strand = known.strand;
    }
}

/// Suit les attaches, les véhicules et le vent.
fn follow(world: &mut World, physics: &Physics3d, all: &mut Ropes) {
    all.tick += 1;
    let tick = all.tick;
    let dt = world
        .get_resource::<FixedStep>()
        .map_or(0.05, |s| f64::from(s.0));
    let wind = world.get_resource::<WindField>().filter(|w| !w.is_calm());
    let mut live = all.live.lock().unwrap_or_else(PoisonError::into_inner);
    live.carts.clear();
    let mut stale = false;
    for known in all.known.values() {
        // Endormie, rien ne la tient et pas de vent : rien à relever.
        if known.stored && wind.is_none() && known.held.iter().all(Option::is_none) {
            continue;
        }
        let Some(s) = live.strands.get_mut(known.strand) else {
            continue;
        };
        let (turned, slept) = (s.turned, s.asleep);
        let anchors = [known.rope.from_anchor, known.rope.to_anchor];
        if !s.asleep || (known.strand + tick).is_multiple_of(LISTEN) {
            for (k, anchor) in anchors.into_iter().enumerate() {
                let Some(target) = known.held.get(k).copied().flatten() else {
                    continue;
                };
                let slot = if turned { 1 - k } else { k };
                if s.ends[slot] == Anchor::Free {
                    continue;
                }
                let next = trail(anchor_on(world, physics, target, anchor), s.ends[slot], dt);
                if next != s.ends[slot] {
                    s.ends[slot] = next;
                    s.wake();
                }
            }
            if turn_wheels(world, physics, s, &known.held, dt) {
                s.wake();
            }
            let drag = |w: DVec3| 0.5 * 1.2 * 1.1 * 2.0 * s.law.radius * w.length_squared();
            let near = |t: f64| s.low.lerp(s.high, t);
            let gust = match (&wind, &s.form) {
                (Some(field), Form::Chain(c)) => {
                    let last = c.nodes.len() - 1;
                    std::array::from_fn(|k| field.at(c.nodes[k * last / 4].at.as_vec3()).as_dvec3())
                }
                (Some(field), Form::Reeve(..)) => [field.at(near(0.5).as_vec3()).as_dvec3(); 5],
                (None, _) => [DVec3::ZERO; 5],
            };
            let most = gust.iter().fold(0.0, |m: f64, w| m.max(drag(*w)));
            let calm = most < BREEZE * s.law.mass * 9.81;
            (s.wind, s.calm) = (gust, calm);
            if !calm && s.asleep && matches!(s.form, Form::Chain(_)) {
                s.wake();
            }
        }
        stale |= slept && !s.asleep;
        if s.asleep {
            continue;
        }
        let bodies: Vec<_> = s
            .ends
            .iter()
            .filter_map(|a| {
                if let Anchor::Body(b, _) = a {
                    Some(*b)
                } else {
                    None
                }
            })
            .collect();
        let held = known.held.iter().flatten();
        for (target, body) in held.flat_map(|t| bodies.iter().map(move |b| (*t, *b))) {
            if let Some(mass) = world.get::<KinematicMass>(target)
                && physics
                    .collider_of(target)
                    .and_then(|c| physics.rapier().colliders.get(c)?.parent())
                    == Some(body)
            {
                let half = world
                    .get::<Collider3d>(target)
                    .map_or(1.0, |c| f64::from(c.shape.bounds().1.max_element()));
                live.carts
                    .insert(rank(body), (f64::from(mass.0), half, target));
            }
        }
    }
    live.stale |= stale;
}

/// Système exclusif : rend l'état, la forme à l'écran et les efforts aux véhicules.
pub(crate) fn ropes_after_physics(world: &mut World) {
    if world.get_resource::<Ropes>().is_none_or(Ropes::is_empty) {
        return;
    }
    let started = web_time::Instant::now();
    with_ropes(world, |world, physics, all| {
        let mut live = all.live.lock().unwrap_or_else(PoisonError::into_inner);
        for (entity, impulse, at) in live.take_owed() {
            physics.give_reaction(entity, impulse.as_vec3(), at);
        }
        for (entity, velocity, spin) in live.settle(physics.rapier_mut()) {
            if let Some(mut body) = world.get_mut::<RigidBody3d>(entity) {
                (body.velocity, body.angular_velocity) = (velocity.as_vec3(), spin.as_vec3());
            }
        }
        for (entity, known) in &mut all.known {
            let Some(s) = live.strands.get_mut(known.strand) else {
                continue;
            };
            if s.asleep && known.stored {
                continue;
            }
            known.stored = s.asleep;
            let base = world
                .get::<Transform3d>(*entity)
                .map_or(DVec3::ZERO, Transform3d::position);
            store(world, *entity, s, base);
            show(world, *entity, known, s, base);
            if s.winch != 0.0 {
                let length = s.rest() as f32;
                if known.rope.length != Some(length)
                    && let Some(mut rope) = world.get_mut::<Rope>(*entity)
                {
                    rope.length = Some(length);
                    known.rope.length = Some(length);
                }
            }
            s.broke = false;
            known.seen = stamps(world, *entity);
        }
        drop(live);
        all.around_ms += started.elapsed().as_secs_f32() * 1000.0;
    });
}

fn store(world: &mut World, entity: Entity, s: &Strand, base: DVec3) {
    if world.get::<RopeState>(entity).is_none() {
        world.entity_mut(entity).insert(RopeState::default());
    }
    let Some(mut state) = world.get_mut::<RopeState>(entity) else {
        return;
    };
    let state = &mut *state;
    state.points.clear();
    state.velocities.clear();
    state.rests.clear();
    state.wholes.clear();
    state.resting = s.asleep;
    match &s.form {
        Form::Chain(c) => {
            state
                .points
                .extend(c.nodes.iter().map(|n| (n.at - base).as_vec3()));
            if !s.asleep {
                state
                    .velocities
                    .extend(c.nodes.iter().map(|n| n.velocity.as_vec3()));
            }
            state.rests.extend(c.segments.iter().map(|s| s.rest as f32));
            state
                .wholes
                .extend(c.segments.iter().map(|s| s.whole as f32));
        }
        Form::Reeve(r, _) => {
            state.rests.push(r.rest as f32);
            state.wholes.push(r.whole as f32);
        }
    }
}

/// Morceaux à dessiner.
fn outline(s: &Strand) -> Vec<Vec<DVec3>> {
    match &s.form {
        Form::Chain(c) => {
            let mut pieces = vec![vec![c.nodes[0].at]];
            for (i, seg) in c.segments.iter().enumerate() {
                let next = c.nodes[i + 1].at;
                if seg.cut() {
                    // Chaque morceau garde un bout du brin rompu.
                    let half = 0.5 * seg.rest;
                    let last = pieces
                        .last_mut()
                        .and_then(|p| p.last().copied())
                        .unwrap_or(next);
                    let stub = |from: DVec3, before: Option<DVec3>| {
                        let way = before.map_or(-DVec3::Y, |b| (from - b).normalize_or(-DVec3::Y));
                        from + way * half
                    };
                    let before = i.checked_sub(1).map(|k| c.nodes[k].at);
                    let after = c.nodes.get(i + 2).map(|n| n.at);
                    if let Some(p) = pieces.last_mut() {
                        p.push(stub(last, before));
                    }
                    pieces.push(vec![stub(next, after)]);
                }
                if let Some(p) = pieces.last_mut() {
                    p.push(next);
                }
            }
            pieces
                .iter()
                .map(|p| lighten(p, 0.15 * s.law.radius + 0.001))
                .collect()
        }
        Form::Reeve(r, _) => vec![r.outline()],
    }
}

/// Retire les points que l'œil ne verrait pas manquer.
fn lighten(points: &[DVec3], gap: f64) -> Vec<DVec3> {
    let mut out = vec![points[0]];
    for i in 1..points.len() - 1 {
        let (Some(a), b, p) = (out.last(), points[i + 1], points[i]) else {
            continue;
        };
        let line = b - *a;
        let off = (p - *a).cross(line).length() / line.length().max(1e-9);
        if off > gap || (p - *a).dot(line) <= 0.0 || line.length() > 12.0 {
            out.push(p);
        }
    }
    out.push(points[points.len() - 1]);
    out
}

fn show(world: &mut World, entity: Entity, known: &mut Known, s: &Strand, base: DVec3) {
    known.age += 1;
    let settled = s.asleep || s.broke || known.shown.is_empty();
    if !settled && known.age < 2 {
        return;
    }
    let pieces = outline(s);
    let gap = (0.4 * s.law.radius).clamp(0.002, 0.01);
    let moved = pieces.len() != known.shown.len()
        || pieces.iter().zip(&known.shown).any(|(new, old)| {
            new.len() != old.len()
                || new
                    .iter()
                    .zip(old)
                    .any(|(a, b)| a.distance_squared(*b) > gap * gap)
        });
    if !moved {
        return;
    }
    let whole = match &s.form {
        Form::Chain(c) => c.segments.iter().fold(1.0, |m: f64, s| m.min(s.whole)),
        Form::Reeve(r, _) => r.whole,
    };
    let coarse = |x: f64| ((x * 20.0).round() / 20.0) as f32;
    let line = RopeLine {
        shape: RopeLine::pack(&pieces, base),
        kind: known.rope.kind,
        diameter: known.rope.diameter.unwrap_or(known.rope.kind.usual()),
        widths: Vec::new(),
        strain: coarse((s.tension() / s.law.strength).min(1.0)),
        whole: coarse(whole),
    };
    (known.shown, known.age) = (pieces, 0);
    world.entity_mut(entity).insert(line);
}
