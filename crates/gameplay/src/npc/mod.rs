//! PNJ et directeur IA (phase 54) : cerveaux par arbre de comportement, utility AI ou GOAP,
//! routines horaires, niveau de détail d'IA (LOD : les PNJ loin des joueurs pensent moins
//! souvent mais rattrapent le temps écoulé), mémoire conversationnelle pour un LLM externe,
//! directeur d'évènements piloté par la tension.

mod brain;
mod director;
mod memory;

pub use brain::{
    BrainKind, BtNode, CmpOp, Consideration, Curve, GOAP_MAX_DEPTH, GoapGoal, NpcActionDef,
    NpcBrainDef, RoutineSlot, UtilityOption, VarCondition, eval_bt, eval_utility, plan_goap,
};
pub use director::{Director, DirectorEventDef, NpcVarEffect, tension_of};
pub use memory::{MEMORY_CAPACITY, MemoryEntry, NpcMemory};

use std::collections::BTreeMap;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::FixedStep;
use se_core::SimLod;
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With, Without};
use se_ecs::resource::Resource;
use se_ecs::world::{Mut, World};
use se_ecs::{Name, Transform, Transform3d};
use se_nav::{NavAgent, NavState, NavWorld};
use se_script::Player;
use se_senses::{Landmarks, Mood, Perception, Senses};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::inventory::data;
use crate::lives::Resident;
use crate::service::{Args, ServiceDef, opt, req};
use crate::survival::DayCycle;
use crate::tx::{GameComponent, Tx, staged};
use crate::{GameData, GameEvent, GameEvents, GameResult, GameplayError, Rng, service};

/// Distance (m) sous laquelle un PNJ est au niveau de détail 0.
pub const LOD0_RANGE: f32 = 50.0;
/// Distance (m) sous laquelle un PNJ est au niveau 1.
pub const LOD1_RANGE: f32 = 150.0;
/// Intervalle de réflexion par niveau de détail (s).
pub const THINK_INTERVAL: [f32; 3] = [0.25, 1.0, 5.0];
/// PNJ créés au plus par `npc.spawn_many`.
pub const SPAWN_MANY_MAX: u64 = 20_000;
/// Secondes entre deux décisions du directeur.
pub const DIRECTOR_PERIOD: f32 = 5.0;

/// PNJ.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Npc {
    /// Cerveau (`npc_brains`).
    pub brain: String,
    /// Variables (0 à 100).
    #[serde(default)]
    pub vars: BTreeMap<String, f32>,
    /// Action en cours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Secondes d'action restantes (une fois sur place).
    #[serde(default)]
    pub action_left: f32,
    /// Destination au sol : (x, y) en 2D, (x, z) en 3D.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<Vec2>,
    /// Plan GOAP restant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<String>,
    /// Niveau de détail (0 proche, 2 lointain).
    #[serde(default = "far")]
    pub lod: u8,
    /// Secondes avant la prochaine réflexion.
    #[serde(default)]
    pub next_think: f32,
    /// Secondes écoulées depuis la dernière réflexion (rattrapées à la suivante).
    #[serde(default)]
    pub since: f32,
    /// Actions terminées.
    #[serde(default)]
    pub done: u64,
}

fn far() -> u8 {
    2
}

impl GameComponent for Npc {
    const NAME: &'static str = "Npc";
}

/// Lieu fréquenté par les PNJ (taverne, forge, lit…), désigné par `goto` dans les actions.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NpcPlace {
    /// Étiquette.
    pub tag: String,
}

impl GameComponent for NpcPlace {
    const NAME: &'static str = "NpcPlace";
}

/// Entité qui rapproche les PNJ du niveau de détail 0, comme les joueurs (`Player`) : caméra,
/// point d'intérêt.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NpcObserver {}

impl GameComponent for NpcObserver {
    const NAME: &'static str = "NpcObserver";
}

/// Statistiques de la simulation des PNJ (non sauvegardées).
#[derive(Resource, Debug, Clone, Default, Serialize)]
pub struct NpcStats {
    /// PNJ simulés au dernier tick.
    pub npcs: u64,
    /// PNJ par niveau de détail.
    pub lod: [u64; 3],
    /// Réflexions au total.
    pub thinks: u64,
    /// Actions terminées par cerveau.
    pub done_by_brain: BTreeMap<String, u64>,
    /// Actions terminées par action.
    pub done_by_action: BTreeMap<String, u64>,
}

fn hour_of(world: &mut World) -> f32 {
    DayCycle::now(world).map_or(12.0, |c| c.hour())
}

/// Lieu connu des PNJ : position, et monde 2D ou 3D.
type Spot = (Vec3, bool);

fn spot(flat: Option<&Transform>, deep: Option<&Transform3d>) -> Option<Spot> {
    match (deep, flat) {
        (Some(t), _) => Some((t.translation, false)),
        (None, Some(t)) => Some((t.translation.extend(0.0), true)),
        (None, None) => None,
    }
}

/// Coordonnées au sol : (x, y) en 2D, (x, z) en 3D.
fn ground((p, flat): Spot) -> Vec2 {
    if flat {
        p.truncate()
    } else {
        Vec2::new(p.x, p.z)
    }
}

/// Corps d'un PNJ : `Transform` (2D, ligne droite) ou `Transform3d` (3D, par le navmesh s'il
/// existe).
struct Legs<'a> {
    flat: Option<Mut<'a, Transform>>,
    deep: Option<Mut<'a, Transform3d>>,
    agent: Option<Mut<'a, NavAgent>>,
}

impl Legs<'_> {
    fn spot(&self) -> Spot {
        spot(self.flat.as_deref(), self.deep.as_deref()).unwrap_or((Vec3::ZERO, true))
    }

    /// Avance vers `target` ; `true` à l'arrivée.
    fn walk(&mut self, target: Vec2, dist: f32) -> bool {
        if let Some(agent) = &self.agent {
            // La navigation marche à sa place : fini quand elle a rendu la destination.
            return agent.destination.is_none() || agent.state == NavState::Unreachable;
        }
        if let Some(t) = &mut self.deep {
            // Mesuré depuis lui : un petit pas compte aussi très loin du centre du monde.
            let at = t.position();
            let d = Vec2::new(
                (f64::from(target.x) - at.x) as f32,
                (f64::from(target.y) - at.z) as f32,
            );
            let mut step = Vec2::ZERO;
            let done = step_towards(&mut step, d, dist);
            t.translate(Vec3::new(step.x, 0.0, step.y));
            if d.length() > 1e-3 {
                t.rotation = Vec3::new(0.0, (-d.x).atan2(-d.y).to_degrees(), 0.0);
            }
            return done;
        }
        self.flat
            .as_mut()
            .is_some_and(|t| step_towards(&mut t.translation, target, dist))
    }

    /// Donne (ou retire) sa destination à la navigation.
    fn head_to(&mut self, goal: Option<Vec3>, speed: f32) {
        if let Some(agent) = &mut self.agent {
            if agent.destination.is_none() && goal.is_none() {
                return;
            }
            agent.destination = goal;
            if goal.is_some() {
                agent.speed = speed;
                if agent.state == NavState::Unreachable {
                    agent.state = NavState::Waiting;
                }
            }
        }
    }
}

/// Écrit une variable, sans allouer quand elle existe déjà (à chaque tick, pour chaque PNJ) ;
/// rend l'ancienne valeur.
pub(crate) fn set_var(npc: &mut Npc, name: &str, value: f32) -> Option<f32> {
    if let Some(v) = npc.vars.get_mut(name) {
        return Some(std::mem::replace(v, value));
    }
    npc.vars.insert(name.to_owned(), value)
}

/// Variables données par les sens ; `true` si l'état d'esprit vient de changer.
fn feel(npc: &mut Npc, p: &Perception, here: Vec3) -> bool {
    let on = |b: bool| if b { 100.0 } else { 0.0 };
    let mut changed = false;
    for (name, value) in [
        ("sees", on(p.mood == Mood::Alert)),
        ("hears", on(p.mood == Mood::Curious)),
        ("searches", on(p.mood == Mood::Searching)),
    ] {
        // Absente : première perception, rien à interrompre si tout est calme.
        let before = set_var(npc, name, value).unwrap_or(0.0);
        changed |= (before - value).abs() > f32::EPSILON;
    }
    let distance = p
        .focus()
        .map_or(100.0, |f| f.position.distance(here).min(100.0));
    set_var(npc, "certainty", p.certainty * 100.0);
    set_var(npc, "distance", distance);
    changed
}

/// Système à pas fixe : niveaux de détail, déplacements, réflexions des PNJ.
pub fn npc_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let hour = hour_of(world);
    let data = world
        .get_resource::<GameData>()
        .cloned()
        .unwrap_or_default();
    equip(world);
    let mut q = world.query_filtered::<
        (Option<&Transform>, Option<&Transform3d>),
        Or<(With<NpcObserver>, With<Player>)>,
    >();
    let observers: Vec<Vec2> = q
        .iter(world)
        .filter_map(|(f, d)| spot(f, d).map(ground))
        .collect();
    let mut q = world.query::<(&NpcPlace, Option<&Transform>, Option<&Transform3d>)>();
    let mut places: BTreeMap<String, Vec<Spot>> = BTreeMap::new();
    for (p, f, d) in q.iter(world) {
        if let Some(s) = spot(f, d) {
            places.entry(p.tag.clone()).or_default().push(s);
        }
    }
    let mut stats = world.remove_resource::<NpcStats>().unwrap_or_default();
    stats.npcs = 0;
    stats.lod = [0; 3];
    let r0 = LOD0_RANGE * LOD0_RANGE;
    let r1 = LOD1_RANGE * LOD1_RANGE;
    let mut q = world.query::<(
        &EntityId,
        &mut Npc,
        Option<&mut Transform>,
        Option<&mut Transform3d>,
        Option<&mut NavAgent>,
        Option<&Perception>,
        Option<&Senses>,
        Option<&Landmarks>,
        Option<&Resident>,
    )>();
    for (id, mut npc, flat, deep, agent, perception, senses, landmarks, resident) in
        q.iter_mut(world)
    {
        let mut legs = Legs { flat, deep, agent };
        if resident.is_some_and(|r| r.dead) {
            legs.head_to(None, 0.0);
            continue;
        }
        stats.npcs += 1;
        let wary = perception.is_some_and(|p| p.mood != Mood::Calm);
        // Niveau de détail : recalculé une fois par seconde, réparti sur les 20 ticks.
        if id.0 % 20 == tick % 20 {
            let pos = ground(legs.spot());
            let d = observers
                .iter()
                .map(|o| o.distance_squared(pos))
                .fold(f32::MAX, f32::min);
            let lod = if d < r0 || wary {
                0
            } else if d < r1 {
                1
            } else {
                2
            };
            if lod != npc.lod {
                npc.lod = lod;
                npc.next_think = npc.next_think.min(THINK_INTERVAL[lod as usize]);
            }
        }
        if let Some(p) = perception
            && feel(&mut npc, p, legs.spot().0)
        {
            // Il voit, entend ou perd quelqu'un : ce qu'il faisait ne compte plus.
            npc.action = None;
            npc.target = None;
            npc.plan.clear();
            npc.next_think = 0.0;
            legs.head_to(None, 0.0);
            if wary {
                npc.lod = 0;
            }
        }
        stats.lod[usize::from(npc.lod.min(2))] += 1;
        let Some(def) = data.npc_brains.get(&npc.brain) else {
            continue;
        };
        npc.since += dt;
        let speed = npc
            .action
            .as_ref()
            .and_then(|a| data.npc_actions.get(a)?.speed)
            .unwrap_or(def.speed);
        // Les PNJ proches marchent tick par tick ; les lointains avancent à chaque réflexion.
        if npc.lod < 2
            && let Some(target) = npc.target
            && legs.walk(target, speed * dt)
        {
            npc.target = None;
        }
        npc.next_think -= dt;
        if npc.next_think > 0.0 {
            continue;
        }
        let interval = THINK_INTERVAL[usize::from(npc.lod.min(2))];
        npc.next_think += interval;
        if npc.next_think <= 0.0 {
            // Première réflexion : étaler les PNJ sur l'intervalle.
            npc.next_think = interval * ((id.0 % 97) as f32 / 97.0) + dt;
        }
        let since = std::mem::take(&mut npc.since);
        stats.thinks += 1;
        if npc.lod == 2
            && let Some(target) = npc.target
            && legs.walk(target, speed * since)
        {
            npc.target = None;
        }
        let around = Around {
            data: &data,
            places: &places,
            perception,
            senses,
            landmarks,
            hour,
        };
        think(&mut npc, &mut legs, def, &around, since, &mut stats);
    }
    world.insert_resource(stats);
}

/// En 3D, un PNJ à cerveau marche avec la navigation dès qu'un navmesh existe.
fn equip(world: &mut World) {
    if !world.contains_resource::<NavWorld>() {
        return;
    }
    let mut q = world.query_filtered::<Entity, (With<Npc>, With<Transform3d>, Without<NavAgent>)>();
    let bare: Vec<Entity> = q.iter(world).collect();
    for e in bare {
        let mut e = world.entity_mut(e);
        e.insert(NavAgent {
            arrive_radius: 0.6,
            ..NavAgent::default()
        });
        // Une ville entière : loin des joueurs, on marche à pas plus rares.
        if e.contains::<Resident>()
            && !e.contains::<SimLod>()
            && let Some(id) = e.get::<EntityId>().copied()
        {
            e.insert(SimLod::with_phase(id.0));
        }
    }
}

fn step_towards(pos: &mut Vec2, target: Vec2, dist: f32) -> bool {
    let d = target - *pos;
    let len = d.length();
    if len <= dist || len < 1e-4 {
        *pos = target;
        true
    } else {
        *pos += d / len * dist;
        false
    }
}

/// Ce qu'un PNJ peut consulter pour décider.
struct Around<'a> {
    data: &'a GameData,
    places: &'a BTreeMap<String, Vec<Spot>>,
    perception: Option<&'a Perception>,
    senses: Option<&'a Senses>,
    landmarks: Option<&'a Landmarks>,
    hour: f32,
}

impl Around<'_> {
    /// Lieu visé par une action : donné par la vie ou les sens (`@…`), ou le plus proche
    /// portant l'étiquette.
    fn goal(&self, tag: &str, from: Spot) -> Option<Spot> {
        if tag.starts_with('@') {
            if let Some(p) = self.landmarks.and_then(|l| l.0.get(tag)) {
                return Some((*p, from.1));
            }
            let place = self.perception?.place(tag, self.senses)?;
            return Some((place, from.1));
        }
        self.places
            .get(tag)?
            .iter()
            .filter(|s| s.1 == from.1)
            .min_by(|a, b| {
                a.0.distance_squared(from.0)
                    .total_cmp(&b.0.distance_squared(from.0))
            })
            .copied()
    }
}

fn think(
    npc: &mut Npc,
    legs: &mut Legs<'_>,
    def: &NpcBrainDef,
    around: &Around<'_>,
    since: f32,
    stats: &mut NpcStats,
) {
    let (data, hour) = (around.data, around.hour);
    for (k, rate) in &def.drift {
        let v = npc.vars.entry(k.clone()).or_insert(0.0);
        *v = (*v + rate * since).clamp(0.0, 100.0);
    }
    if let Some(action) = npc.action.clone() {
        let doing = data.npc_actions.get(&action);
        if let Some(target) = npc.target {
            // En route ; un lieu donné par les sens peut avoir bougé.
            if let Some(a) = doing
                && let Some(tag) = a.goto.as_deref().filter(|t| t.starts_with('@'))
                && let Some(goal) = around.goal(tag, legs.spot())
                && ground(goal).distance(target) > 0.4
            {
                npc.target = Some(ground(goal));
                legs.head_to(Some(goal.0), a.speed.unwrap_or(def.speed));
            }
            return;
        }
        npc.action_left -= since;
        if npc.action_left > 0.0 {
            return;
        }
        if let Some(a) = doing {
            for (k, d) in &a.effects {
                let v = npc.vars.entry(k.clone()).or_insert(0.0);
                *v = (*v + d).clamp(0.0, 100.0);
            }
            for (k, b) in &a.post {
                npc.vars.insert(k.clone(), if *b { 100.0 } else { 0.0 });
            }
        }
        npc.action = None;
        npc.done += 1;
        *stats.done_by_brain.entry(npc.brain.clone()).or_insert(0) += 1;
        *stats.done_by_action.entry(action).or_insert(0) += 1;
    }
    // Choix : la routine d'abord, puis le cerveau.
    let next = def
        .routine
        .iter()
        .find(|r| r.contains(hour))
        .map(|r| r.action.clone())
        .or_else(|| match def.kind {
            BrainKind::Bt => def.tree.as_ref().and_then(|t| eval_bt(t, &npc.vars, hour)),
            BrainKind::Utility => eval_utility(&def.options, &npc.vars, hour),
            BrainKind::Goap => {
                if npc.plan.is_empty() {
                    npc.plan = plan_goap(&def.goals, &def.actions, &data.npc_actions, &npc.vars);
                }
                if npc.plan.is_empty() {
                    None
                } else {
                    Some(npc.plan.remove(0))
                }
            }
        });
    let Some(next) = next.filter(|n| !n.is_empty()) else {
        return;
    };
    let Some(a) = data.npc_actions.get(&next) else {
        return;
    };
    // Un plan GOAP dont l'étape n'est plus possible est abandonné.
    if !a
        .pre
        .iter()
        .all(|(k, v)| (npc.vars.get(k).copied().unwrap_or(0.0) > 50.0) == *v)
    {
        npc.plan.clear();
        return;
    }
    npc.action = Some(next);
    npc.action_left = a.seconds;
    let goal = a
        .goto
        .as_deref()
        .and_then(|tag| around.goal(tag, legs.spot()));
    npc.target = goal.map(ground);
    legs.head_to(goal.map(|g| g.0), a.speed.unwrap_or(def.speed));
}

/// Système à pas fixe : tension et évènements du directeur.
pub fn director_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let mut q = world.query::<&mut Director>();
    let Some(mut dir) = q.iter_mut(world).next().map(|d| d.clone()) else {
        return;
    };
    if let Some(events) = world.get_resource::<GameEvents>() {
        for e in events.since(dir.cursor) {
            dir.tension += tension_of(&e.kind);
        }
        dir.cursor = events.last_seq();
    }
    dir.tension = (dir.tension - dt).clamp(0.0, 100.0);
    dir.next_decision -= dt;
    let mut fired: Option<DirectorEventDef> = None;
    if dir.next_decision <= 0.0 {
        dir.next_decision = DIRECTOR_PERIOD;
        if !dir.paused {
            let data = world
                .get_resource::<GameData>()
                .cloned()
                .unwrap_or_default();
            let ready: Vec<&DirectorEventDef> = data
                .director_events
                .values()
                .filter(|e| {
                    dir.tension >= e.min_tension
                        && dir.tension <= e.max_tension
                        && dir
                            .last_fired
                            .get(&e.id)
                            .is_none_or(|t| (tick.saturating_sub(*t)) as f32 * dt >= e.cooldown)
                })
                .collect();
            let total: f32 = ready.iter().map(|e| e.weight.max(0.0)).sum();
            if total > 0.0 {
                let mut rng = Rng::new(dir.seed ^ tick);
                let mut roll = rng.unit() as f32 * total;
                for e in ready {
                    roll -= e.weight.max(0.0);
                    if roll <= 0.0 {
                        fired = Some(e.clone());
                        break;
                    }
                }
            }
        }
    }
    if let Some(e) = &fired {
        fire(world, &mut dir, e, tick);
    }
    let mut q = world.query::<&mut Director>();
    if let Some(mut d) = q.iter_mut(world).next() {
        *d = dir;
    }
}

fn fire(world: &mut World, dir: &mut Director, e: &DirectorEventDef, tick: u64) {
    dir.tension = (dir.tension + e.tension).clamp(0.0, 100.0);
    dir.last_fired.insert(e.id.clone(), tick);
    dir.fired = dir.fired.saturating_add(1);
    let mut touched = 0u64;
    if let Some(eff) = &e.npc_var {
        let mut q = world.query::<&mut Npc>();
        for mut n in q.iter_mut(world) {
            if n.brain == eff.brain {
                n.vars.insert(eff.var.clone(), eff.value);
                n.plan.clear();
                touched += 1;
            }
        }
    }
    crate::publish(
        world,
        vec![GameEvent {
            seq: 0,
            tick,
            kind: "director_event".into(),
            data: json!({ "id": e.id, "tension": dir.tension, "npcs": touched }),
        }],
    );
}

// --- Services --------------------------------------------------------------------------

fn new_npc(def: &NpcBrainDef) -> Npc {
    Npc {
        brain: def.id.clone(),
        vars: def.vars.clone(),
        action: None,
        action_left: 0.0,
        target: None,
        plan: Vec::new(),
        lod: 2,
        next_think: 0.0,
        since: 0.0,
        done: 0,
    }
}

/// PNJ aux variables de départ légèrement différentes (±20) : une foule ne bouge pas en bloc.
fn varied(def: &NpcBrainDef, rng: &mut Rng) -> Npc {
    let mut n = new_npc(def);
    for v in n.vars.values_mut() {
        *v = (*v + (rng.unit() as f32 - 0.5) * 40.0).clamp(0.0, 100.0);
    }
    n
}

fn brain_def(tx: &Tx<'_>, brain: &str) -> GameResult<NpcBrainDef> {
    let d = data(tx);
    d.npc_brains
        .get(brain)
        .cloned()
        .ok_or_else(|| GameplayError::unknown("cerveau de PNJ", brain, d.npc_brains.keys()))
}

/// PNJ neuf avec ce cerveau.
pub(crate) fn brain_npc(tx: &Tx<'_>, id: &str) -> GameResult<Npc> {
    Ok(new_npc(&brain_def(tx, id)?))
}

fn s_spawn(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    let def = brain_def(tx, a.str("brain")?)?;
    tx.singleton::<DayCycle>();
    tx.singleton::<Director>();
    tx.set(id, new_npc(&def))?;
    if let Some(p) = a.opt_str("persona")? {
        tx.set(
            id,
            NpcMemory {
                persona: p.to_owned(),
                entries: Vec::new(),
            },
        )?;
    }
    Ok(json!({ "entity": id.0, "brain": def.id }))
}

fn s_spawn_many(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let def = brain_def(tx, a.str("brain")?)?;
    let count = a.u64_or("count", 10)?;
    if count == 0 || count > SPAWN_MANY_MAX {
        return Err(GameplayError::arg(
            "count",
            &format!("1 à {SPAWN_MANY_MAX}"),
        ));
    }
    let cx = a.f64_or("x", 0.0)? as f32;
    let cy = a.f64_or("y", 0.0)? as f32;
    let radius = a.f64_or("radius", 50.0)?.max(0.0) as f32;
    tx.singleton::<DayCycle>();
    tx.singleton::<Director>();
    let mut rng = Rng::new(tx.tick() ^ count ^ 0x5EED);
    let mut first = None;
    for i in 0..count {
        // Disque uniforme, déterministe.
        let ang = rng.unit() as f32 * std::f32::consts::TAU;
        let r = radius * (rng.unit() as f32).sqrt();
        let t = Transform {
            translation: Vec2::new(cx + r * ang.cos(), cy + r * ang.sin()),
            rotation: 0.0,
            scale: Vec2::ONE,
        };
        let id = tx.create(vec![
            staged(Name(format!("{}_{i}", def.id))),
            staged(t),
            staged(varied(&def, &mut rng)),
        ]);
        first.get_or_insert(id.0);
    }
    Ok(json!({ "brain": def.id, "count": count, "first": first }))
}

fn s_status(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("npc")?;
    let n = tx.require::<Npc>(id, "npc.spawn")?;
    let pos = match tx.get::<Transform3d>(id)? {
        Some(t) => Some(t.translation.to_array().to_vec()),
        None => tx
            .get::<Transform>(id)?
            .map(|t| t.translation.to_array().to_vec()),
    };
    let mood = tx.get::<Perception>(id)?.map(|p| p.mood.name());
    Ok(
        json!({ "brain": n.brain, "vars": n.vars, "action": n.action, "plan": n.plan, "lod": n.lod,
        "target": n.target.map(|t| [t.x, t.y]), "position": pos, "mood": mood, "done": n.done }),
    )
}

fn s_set_var(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("npc")?;
    let v = a.str("var")?;
    let value = a.f64_or("value", 0.0)?.clamp(0.0, 100.0) as f32;
    let mut n = tx.require::<Npc>(id, "npc.spawn")?;
    n.vars.insert(v.to_owned(), value);
    n.plan.clear();
    n.next_think = 0.0;
    tx.set(id, n)?;
    Ok(json!({ "npc": id.0, "var": v, "value": value }))
}

fn s_observe(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    if a.bool_or("enabled", true)? {
        tx.set(id, NpcObserver {})?;
    } else {
        tx.remove::<NpcObserver>(id)?;
    }
    Ok(json!({ "entity": id.0 }))
}

fn s_place(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let tag = a.str("tag")?;
    let x = a.f64_or("x", 0.0)? as f32;
    let y = a.f64_or("y", 0.0)? as f32;
    let position = match a.value("z").and_then(Value::as_f64) {
        Some(z) => staged(Transform3d {
            translation: Vec3::new(x, y, z as f32),
            ..Transform3d::default()
        }),
        None => staged(Transform {
            translation: Vec2::new(x, y),
            rotation: 0.0,
            scale: Vec2::ONE,
        }),
    };
    let id = tx.create(vec![
        staged(Name(format!("lieu_{tag}"))),
        position,
        staged(NpcPlace {
            tag: tag.to_owned(),
        }),
    ]);
    Ok(json!({ "entity": id.0, "tag": tag }))
}

fn s_stats(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let s = tx.resource::<NpcStats>().cloned().unwrap_or_default();
    Ok(serde_json::to_value(s).unwrap_or(Value::Null))
}

fn memory_of(tx: &mut Tx<'_>, id: EntityId) -> GameResult<NpcMemory> {
    tx.check(id)?;
    Ok(tx.get::<NpcMemory>(id)?.unwrap_or_default())
}

fn s_remember(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("npc")?;
    let text = a.str("text")?;
    let importance = a.u64_or("importance", 5)?.clamp(1, 10) as u8;
    let mut m = memory_of(tx, id)?;
    let tick = tx.tick();
    m.remember(tick, text, importance);
    let n = m.entries.len();
    tx.set(id, m)?;
    Ok(json!({ "npc": id.0, "memories": n }))
}

fn s_memories(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("npc")?;
    let m = memory_of(tx, id)?;
    let query = a.opt_str("query")?.unwrap_or("");
    let limit = a.u64_or("limit", 8)? as usize;
    let now = tx.tick();
    Ok(json!({ "persona": m.persona, "memories": m.recall(query, now, limit) }))
}

fn s_talk(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("npc")?;
    let speaker = a.opt_str("speaker")?.unwrap_or("un voyageur").to_owned();
    let text = a.str("text")?;
    let mut m = memory_of(tx, id)?;
    let now = tx.tick();
    let name = tx
        .get::<Name>(id)?
        .map_or_else(|| format!("PNJ {id}"), |n| n.0);
    let action = tx.get::<Npc>(id)?.and_then(|n| n.action);
    let recalled: Vec<String> = m
        .recall(text, now, 6)
        .iter()
        .map(|e| format!("- {}", e.text))
        .collect();
    let prompt = format!(
        "Tu es {name}. {persona}\nEn ce moment : {doing}.\nTes souvenirs utiles :\n{mem}\n{speaker} te dit : « {text} »\nRéponds en une ou deux phrases, en restant dans ton personnage, puis appelle npc_say.",
        persona = if m.persona.is_empty() {
            "Un habitant ordinaire."
        } else {
            &m.persona
        },
        doing = action.as_deref().unwrap_or("rien de particulier"),
        mem = if recalled.is_empty() {
            "(aucun)".to_owned()
        } else {
            recalled.join("\n")
        },
    );
    m.remember(now, &format!("{speaker} m'a dit : {text}"), 4);
    tx.set(id, m)?;
    tx.emit(
        "npc_heard",
        json!({ "npc": id.0, "speaker": speaker, "text": text }),
    );
    Ok(json!({ "npc": id.0, "prompt": prompt, "memories_used": recalled.len() }))
}

fn s_say(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("npc")?;
    let text = a.str("text")?;
    let tone = a.opt_str("emotion")?;
    let mut m = memory_of(tx, id)?;
    let now = tx.tick();
    m.remember(now, &format!("J'ai répondu : {text}"), 3);
    tx.set(id, m)?;
    let seconds = crate::voice::speak(tx, id, text, tone)?;
    tx.emit(
        "npc_said",
        json!({ "npc": id.0, "text": text, "seconds": seconds }),
    );
    Ok(json!({ "npc": id.0, "said": text, "seconds": seconds }))
}

fn s_dir_status(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let id = tx.singleton::<Director>();
    let d = tx.get::<Director>(id)?.unwrap_or_default();
    let events: Vec<String> = data(tx).director_events.keys().cloned().collect();
    Ok(
        json!({ "tension": d.tension, "fired": d.fired, "paused": d.paused, "last_fired": d.last_fired, "events": events }),
    )
}

fn s_dir_set(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = tx.singleton::<Director>();
    let mut d = tx.get::<Director>(id)?.unwrap_or_default();
    if let Some(t) = a.value("tension").and_then(Value::as_f64) {
        d.tension = (t as f32).clamp(0.0, 100.0);
    }
    d.paused = a.bool_or("paused", d.paused)?;
    let out = json!({ "tension": d.tension, "paused": d.paused });
    tx.set(id, d)?;
    Ok(out)
}

fn s_dir_trigger(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let name = a.str("event")?;
    let d = data(tx);
    let e = d
        .director_events
        .get(name)
        .ok_or_else(|| {
            GameplayError::unknown("évènement du directeur", name, d.director_events.keys())
        })?
        .clone();
    let id = tx.singleton::<Director>();
    let mut dir = tx.get::<Director>(id)?.unwrap_or_default();
    let tick = tx.tick();
    dir.tension = (dir.tension + e.tension).clamp(0.0, 100.0);
    dir.last_fired.insert(e.id.clone(), tick);
    dir.fired = dir.fired.saturating_add(1);
    let tension = dir.tension;
    tx.set(id, dir)?;
    let mut touched = 0;
    if let Some(eff) = &e.npc_var {
        for n in tx.ids_with::<Npc>() {
            if let Some(mut npc) = tx.get::<Npc>(n)?
                && npc.brain == eff.brain
            {
                npc.vars.insert(eff.var.clone(), eff.value);
                npc.plan.clear();
                tx.set(n, npc)?;
                touched += 1;
            }
        }
    }
    tx.emit(
        "director_event",
        json!({ "id": e.id, "tension": tension, "npcs": touched, "manual": true }),
    );
    Ok(json!({ "event": e.id, "npcs": touched, "tension": tension }))
}

/// Services des PNJ et du directeur.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "npc",
            "spawn",
            Write,
            "Fait d'une entité un PNJ avec un cerveau (`npc_brains` : bt, utility ou goap) ; `persona` en fait un PNJ conversationnel avec mémoire.",
            [
                req("entity", "integer", "ID"),
                req("brain", "string", "cerveau"),
                opt("persona", "string", "personnalité pour le LLM")
            ],
            s_spawn
        ),
        service!(
            "npc",
            "spawn_many",
            Write,
            "Crée `count` PNJ (20 000 au plus) d'un cerveau, répartis dans un disque (x, y, radius), variables de départ variées (±20).",
            [
                req("brain", "string", "cerveau"),
                req("count", "integer", "nombre"),
                opt("x", "number", "centre X"),
                opt("y", "number", "centre Y"),
                opt("radius", "number", "rayon (m, défaut 50)")
            ],
            s_spawn_many
        ),
        service!(
            "npc",
            "status",
            Read,
            "Cerveau, variables, action, plan GOAP, niveau de détail, position, actions terminées.",
            [req("npc", "integer", "PNJ")],
            s_status
        ),
        service!(
            "npc",
            "set_var",
            Write,
            "Pose une variable (0 à 100) et force une nouvelle réflexion.",
            [
                req("npc", "integer", "PNJ"),
                req("var", "string", "variable"),
                req("value", "number", "valeur")
            ],
            s_set_var
        ),
        service!(
            "npc",
            "observe",
            Write,
            "Marque une entité (joueur, caméra) comme observateur : les PNJ proches passent au niveau de détail 0.",
            [
                req("entity", "integer", "ID"),
                opt("enabled", "boolean", "défaut vrai")
            ],
            s_observe
        ),
        service!(
            "npc",
            "place",
            Write,
            "Crée un lieu étiqueté (taverne, forge, lit…) où les actions `goto` envoient les PNJ.",
            [
                req("tag", "string", "étiquette"),
                opt("x", "number", "X"),
                opt("y", "number", "Y"),
                opt("z", "number", "Z, pour un monde 3D")
            ],
            s_place
        ),
        service!(
            "npc",
            "stats",
            Read,
            "Simulation des PNJ : nombre, répartition par niveau de détail, réflexions, actions terminées par cerveau et par action.",
            [],
            s_stats
        ),
        service!(
            "npc",
            "remember",
            Write,
            "Ajoute un souvenir à un PNJ (importance 1 à 10).",
            [
                req("npc", "integer", "PNJ"),
                req("text", "string", "souvenir"),
                opt("importance", "integer", "1 à 10 (défaut 5)")
            ],
            s_remember
        ),
        service!(
            "npc",
            "memories",
            Read,
            "Personnalité et souvenirs les plus pertinents pour `query` (mots communs, importance, récence).",
            [
                req("npc", "integer", "PNJ"),
                opt("query", "string", "sujet"),
                opt("limit", "integer", "nombre (défaut 8)")
            ],
            s_memories
        ),
        service!(
            "npc",
            "talk",
            Write,
            "Parle à un PNJ : il s'en souvient et renvoie le prompt (personnalité, activité, souvenirs) pour que l'IA rédige la réponse, à donner ensuite à npc_say.",
            [
                req("npc", "integer", "PNJ"),
                req("text", "string", "ce qu'on lui dit"),
                opt("speaker", "string", "qui parle")
            ],
            s_talk
        ),
        service!(
            "npc",
            "say",
            Write,
            "Le PNJ prononce la réplique rédigée par l'IA (évènement npc_said) et s'en souvient.",
            [
                req("npc", "integer", "PNJ"),
                req("text", "string", "réplique"),
                opt(
                    "emotion",
                    "string",
                    "jeu du visage (« avec colère puis regrette ») ; absent : d'après les mots"
                )
            ],
            s_say
        ),
        service!(
            "director",
            "status",
            Read,
            "Directeur IA : tension (0 à 100), évènements déclenchés, pause, évènements possibles (`director_events`).",
            [],
            s_dir_status
        ),
        service!(
            "director",
            "set",
            Write,
            "Règle la tension et/ou met le directeur en pause.",
            [
                opt("tension", "number", "0 à 100"),
                opt("paused", "boolean", "pause")
            ],
            s_dir_set
        ),
        service!(
            "director",
            "trigger",
            Write,
            "Déclenche tout de suite un évènement du directeur (effet sur les PNJ compris).",
            [req("event", "string", "évènement")],
            s_dir_trigger
        ),
    ]
}
