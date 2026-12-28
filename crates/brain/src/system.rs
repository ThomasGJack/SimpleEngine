//! Le système des cerveaux : à chaque tick (20 Hz), les PNJ dus perçoivent (sens),
//! décident (réseau) et agissent (actions sur l'ECS), dans l'ordre des `EntityId`.
//!
//! Déterminisme : les décisions d'un tick ne lisent que l'état du début du tick, chaque
//! cerveau est indépendant, et les résultats sont appliqués dans l'ordre des `EntityId`.
//! Le calcul peut donc être réparti sur plusieurs fils sans changer un seul bit.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Instant;

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::{Engine, FixedStep, Tick};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{EcsError, Name, Transform3d};
use se_nav::{FlowField, NavAgent, NavMesh, NavWorld};
use se_senses::{Landmarks, Perception, Senses};
use serde::Serialize;

use crate::component::{
    Brain, BrainFocus, BrainMotor, BrainOutput, BrainVars, register_brain_components,
};
use crate::file::LoadedBrain;
use crate::library::BrainLibrary;
use crate::math::{floor_fast, sigmoid, sin_turn, tanh};
use crate::net::BatchScratch;
use crate::spec::{Action, NearbyOf, Sense, Target};

/// Côté maximal d'une cellule de la grille spatiale des sens `nearby` (m), comme l'AOI ;
/// la grille prend le plus petit rayon `nearby` utilisé s'il est plus petit (foules
/// denses : moins de voisins à examiner).
pub const GRID_CELL: f32 = 50.0;
/// Pas d'échantillonnage des rayons (nombre de points par rayon).
pub const RAY_SAMPLES: usize = 16;
/// Erreurs gardées dans [`BrainStats`].
const MAX_ERRORS: usize = 16;

/// Réglages des cerveaux.
#[derive(Resource, Debug, Clone)]
pub struct BrainSettings {
    /// Fils de calcul (1 = tout sur le fil du moteur).
    pub threads: usize,
    /// En dessous de ce nombre de décisions dans un tick, on reste sur un seul fil.
    pub parallel_min: usize,
    /// Phase 102 : PNJ d'un même cerveau calculés ensemble (inférence groupée, résultat
    /// identique) ; 1 = un par un (défaut : sur les petits réseaux, le regroupement
    /// coûte plus qu'il ne rapporte, mesuré sur le portable).
    pub batch: usize,
    /// Phase 102 : niveau de détail par défaut des cerveaux sans `[lod]` : au-delà de
    /// cette distance (m) de tout joueur (`BrainFocus`), ils décident à `far_rate_hz`.
    /// 0 = désactivé.
    pub far_distance: f32,
    /// Fréquence des décisions lointaines (Hz) pour `far_distance`.
    pub far_rate_hz: f32,
}

impl Default for BrainSettings {
    fn default() -> Self {
        Self {
            threads: 1,
            parallel_min: 256,
            batch: 1,
            far_distance: 0.0,
            far_rate_hz: 2.0,
        }
    }
}

/// Mesures du dernier tick (pour MCP, l'éditeur et les tests de performance).
#[derive(Resource, Debug, Clone, Default, Serialize)]
pub struct BrainStats {
    /// Entités avec un cerveau.
    pub brains: usize,
    /// Décisions prises au dernier tick.
    pub decided: usize,
    /// Cerveaux qui attendaient leur tour (fréquence ou niveau de détail).
    pub waiting: usize,
    /// Cerveaux ralentis par le niveau de détail au dernier tick.
    pub lod_slowed: usize,
    /// Durée du dernier pas (ms) — mesure seulement, n'influence jamais la logique.
    pub last_step_ms: f64,
    /// Décisions depuis le démarrage.
    pub total_decisions: u64,
    /// Dernières erreurs (cerveau illisible, cible introuvable…).
    pub errors: Vec<String>,
}

impl BrainStats {
    fn error(&mut self, e: String) {
        if !self.errors.contains(&e) {
            if self.errors.len() >= MAX_ERRORS {
                self.errors.remove(0);
            }
            self.errors.push(e);
        }
    }
}

/// Caches recalculables (flow fields des sens `nav_distance` / `nav_direction`).
#[derive(Resource, Default)]
struct BrainRuntime {
    mesh_version: u64,
    flows: BTreeMap<(i32, i32), Option<Arc<FlowField>>>,
}

/// Marque : systèmes déjà ajoutés.
#[derive(Resource)]
struct BrainInstalled;

/// Une décision : ce que le cerveau a perçu, calculé et décidé.
#[derive(Debug, Clone)]
pub struct Decision {
    /// Entité ECS.
    pub entity: Entity,
    /// Identifiant stable.
    pub id: EntityId,
    /// Cerveau utilisé (chemin : `brain.path`).
    pub brain: Arc<LoadedBrain>,
    /// Entrées du réseau (sens) — remplies seulement par [`decide_now`].
    pub inputs: Vec<f32>,
    /// Sorties brutes du réseau.
    pub outputs: Vec<f32>,
    /// Tick de la décision.
    pub tick: u64,
    /// Nouvelle mémoire récurrente.
    pub memory: Vec<f32>,
    /// Destination à donner au `NavAgent`.
    pub destination: Option<Vec3>,
    /// Vitesse à donner au `NavAgent`.
    pub speed: Option<f32>,
    /// Déplacement direct (action `steer`), en m/s.
    pub velocity: Option<Vec2>,
}

/// Installe les cerveaux : composants, ressources et système à pas fixe (après la
/// navigation si elle est installée avant). `root` : racine du projet. Sans effet la
/// seconde fois (la racine est mise à jour).
///
/// # Errors
/// Conflit de nom dans le registre des composants.
pub fn install_brains(
    engine: &mut Engine,
    root: impl Into<std::path::PathBuf>,
) -> Result<(), EcsError> {
    register_brain_components(&mut engine.registry)?;
    let root = root.into();
    match engine.world.get_resource_mut::<BrainLibrary>() {
        Some(mut lib) if lib.root != root => *lib = BrainLibrary::new(root),
        Some(_) => {}
        None => {
            engine.world.insert_resource(BrainLibrary::new(root));
        }
    }
    if engine.world.get_resource::<BrainInstalled>().is_none() {
        engine.world.insert_resource(BrainInstalled);
        engine.world.init_resource::<BrainSettings>();
        engine.world.init_resource::<BrainStats>();
        engine.add_fixed_systems((brain_step, brain_move).chain());
    }
    crate::script::install_script_api(&mut engine.world);
    Ok(())
}

/// Système : décisions du tick puis application.
pub fn brain_step(world: &mut World) {
    let start = Instant::now();
    let (decisions, waiting, lod_slowed, brains) = decide_inner(world, None, false);
    let decided = decisions.len();
    apply_decisions(world, decisions);
    let mut stats = world.get_resource_or_insert_with(BrainStats::default);
    stats.brains = brains;
    stats.decided = decided;
    stats.waiting = waiting;
    stats.lod_slowed = lod_slowed;
    stats.total_decisions += decided as u64;
    let spent = start.elapsed();
    stats.last_step_ms = spent.as_secs_f64() * 1000.0;
    let eased = (lod_slowed > 0).then(|| {
        format!("décisions moins fréquentes loin des joueurs (cerveaux ralentis : {lod_slowed})")
    });
    se_detail::announce(world, "brains", "mini IA", spent, eased);
}

/// Fait décider tout de suite les cerveaux de `ids` (tous si `None`), sans tenir compte de
/// leur fréquence ni du niveau de détail, **sans rien modifier** (lecture, pour MCP et le
/// débogage). Appliquer ensuite avec [`apply_decisions`] si voulu.
pub fn decide_now(world: &mut World, ids: Option<&BTreeSet<EntityId>>) -> Vec<Decision> {
    decide_inner(world, ids, true).0
}

struct Row {
    entity: Entity,
    id: EntityId,
    /// Index dans la liste des chemins distincts.
    path: usize,
    pos: Vec3,
    memory: Vec<f32>,
}

/// Hachage rapide (multiplicatif) des cellules de la grille : SipHash est inutilement
/// coûteux pour deux entiers, et l'ordre de parcours n'influence jamais le résultat.
#[derive(Default)]
struct CellHasher(u64);

impl std::hash::Hasher for CellHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }
    fn write_i32(&mut self, v: i32) {
        self.write_u64(u64::from(v as u32));
    }
    fn write_u64(&mut self, v: u64) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x51_7c_c1_b7_27_22_0a_95);
    }
}

type CellMap = HashMap<(i32, i32), Vec<(u64, Vec2)>, std::hash::BuildHasherDefault<CellHasher>>;

struct Grid {
    cell: f32,
    cells: CellMap,
}

impl Grid {
    fn new(cell: f32, points: impl Iterator<Item = (u64, Vec2)>) -> Self {
        let mut grid = Self {
            cell,
            cells: CellMap::default(),
        };
        for (id, p) in points {
            let c = grid.cell_of(p);
            grid.cells.entry(c).or_default().push((id, p));
        }
        grid
    }

    fn cell_of(&self, p: Vec2) -> (i32, i32) {
        (
            floor_fast(p.x / self.cell) as i32,
            floor_fast(p.y / self.cell) as i32,
        )
    }

    /// Nombre de points dans `radius` (hors `exclude`) et décalage vers le plus proche
    /// (égalité départagée par l'identifiant : résultat indépendant de l'ordre).
    fn query(&self, p: Vec2, radius: f32, exclude: u64) -> (usize, Option<(f32, Vec2)>) {
        let reach = (radius / self.cell).ceil() as i32;
        let (cx, cz) = self.cell_of(p);
        let r2 = radius * radius;
        let mut count = 0;
        let mut best: Option<(f32, u64, Vec2)> = None;
        for dx in -reach..=reach {
            for dz in -reach..=reach {
                let Some(list) = self.cells.get(&(cx + dx, cz + dz)) else {
                    continue;
                };
                for &(id, q) in list {
                    if id == exclude {
                        continue;
                    }
                    let d = q - p;
                    let d2 = d.length_squared();
                    if d2 > r2 {
                        continue;
                    }
                    count += 1;
                    if best.is_none_or(|(b2, bid, _)| d2 < b2 || (d2 == b2 && id < bid)) {
                        best = Some((d2, id, d));
                    }
                }
            }
        }
        (count, best.map(|(d2, _, d)| (d2.sqrt(), d)))
    }
}

/// Ce que les sens peuvent lire pendant un tick (lecture seule, partageable entre fils).
struct Ctx<'a> {
    world: &'a World,
    keep_inputs: bool,
    named: &'a BTreeMap<String, Vec3>,
    nav: Option<&'a NavMesh>,
    flows: &'a BTreeMap<(i32, i32), Option<Arc<FlowField>>>,
    npcs: &'a Grid,
    players: &'a Grid,
    time_s: f32,
}

fn flow_key(p: Vec3) -> (i32, i32) {
    ((p.x * 2.0).round() as i32, (p.z * 2.0).round() as i32)
}

/// Où sont les cibles pour un PNJ : entités nommées, et lieux donnés par ses sens.
#[derive(Clone, Copy)]
struct Places<'a> {
    named: &'a BTreeMap<String, Vec3>,
    own: Option<(&'a Perception, Option<&'a Senses>)>,
    landmarks: Option<&'a Landmarks>,
}

impl<'a> Places<'a> {
    fn of(world: &'a World, entity: Entity, named: &'a BTreeMap<String, Vec3>) -> Self {
        let own = world
            .get::<Perception>(entity)
            .map(|p| (p, world.get::<Senses>(entity)));
        Self {
            named,
            own,
            landmarks: world.get::<Landmarks>(entity),
        }
    }
}

fn resolve(target: &Target, places: Places<'_>) -> Option<Vec3> {
    match target {
        Target::Point(p) => Some(Vec3::from_array(*p)),
        Target::Named(n) if target.is_place() => {
            if let Some(p) = places.landmarks.and_then(|l| l.0.get(n)) {
                return Some(*p);
            }
            let (perception, senses) = places.own?;
            perception.place(n, senses)
        }
        Target::Named(n) => places.named.get(n).copied(),
        // Sans variables (action move_to) : la première étape.
        Target::Step { of, .. } => of.first().and_then(|t| resolve(t, places)),
    }
}

fn xz(v: Vec3) -> Vec2 {
    Vec2::new(v.x, v.z)
}

/// Remplit `out` avec les entrées du réseau.
fn sense_inputs(brain: &LoadedBrain, row: &Row, ctx: &Ctx<'_>, out: &mut Vec<f32>) {
    out.clear();
    let here = xz(row.pos);
    let vars = ctx.world.get::<BrainVars>(row.entity);
    let places = Places::of(ctx.world, row.entity, ctx.named);
    let value = |name: &str| {
        vars.and_then(|v| v.values.get(name))
            .copied()
            .unwrap_or(0.0)
    };
    for sense in &brain.spec.senses {
        match sense {
            Sense::Target { target, scale } => match resolve(target.pick(value), places) {
                Some(t) => {
                    let d = xz(t) - here;
                    let dist = d.length();
                    let dir = if dist > 1e-6 { d / dist } else { Vec2::ZERO };
                    out.extend([dir.x, dir.y, (dist / scale).clamp(0.0, 4.0)]);
                }
                None => out.extend([0.0, 0.0, 4.0]),
            },
            Sense::NavDistance { target, scale } => {
                let d = resolve(target.pick(value), places)
                    .and_then(|t| ctx.flows.get(&flow_key(t)).cloned().flatten())
                    .and_then(|f| f.distance(here));
                out.push(d.map_or(1.0, |d| (d / scale).clamp(0.0, 1.0)));
            }
            Sense::NavDirection { target } => {
                let d = resolve(target.pick(value), places)
                    .and_then(|t| ctx.flows.get(&flow_key(t)).cloned().flatten())
                    .and_then(|f| f.direction(here));
                let d = d.unwrap_or(Vec2::ZERO);
                out.extend([d.x, d.y]);
            }
            Sense::Rays { count, range } => match ctx.nav {
                None => out.extend(std::iter::repeat_n(1.0, *count)),
                Some(mesh) => {
                    // Échantillonner plus fin qu'une cellule du navmesh ne sert à rien.
                    let cs = mesh.config().cell_size;
                    let samples = ((range / cs).ceil() as usize).clamp(2, RAY_SAMPLES);
                    let inv = 1.0 / cs;
                    let origin = mesh.origin();
                    let (w, d) = mesh.grid_size();
                    let walkable = |p: Vec2| {
                        let f = (p - origin) * inv;
                        f.x >= 0.0
                            && f.y >= 0.0
                            && f.x < w as f32
                            && f.y < d as f32
                            && mesh.cell_walkable(f.x as i32 as usize, f.y as i32 as usize)
                    };
                    for k in 0..*count {
                        let phase = k as f32 / *count as f32;
                        let dir = Vec2::new(sin_turn(phase + 0.25), sin_turn(phase));
                        let mut free = 1.0;
                        for i in 1..=samples {
                            let t = i as f32 / samples as f32;
                            if !walkable(here + dir * (range * t)) {
                                free = (i - 1) as f32 / samples as f32;
                                break;
                            }
                        }
                        out.push(free);
                    }
                }
            },
            Sense::Nearby { radius, of } => {
                let grid = match of {
                    NearbyOf::Npcs => ctx.npcs,
                    NearbyOf::Players => ctx.players,
                };
                let (count, nearest) = grid.query(here, *radius, row.id.0);
                let (nx, nz) = nearest.map_or((0.0, 0.0), |(dist, d)| {
                    if dist > 1e-6 {
                        let w = 1.0 - dist / radius;
                        (d.x / dist * w, d.y / dist * w)
                    } else {
                        (0.0, 0.0)
                    }
                });
                out.extend([(count.min(32) as f32) / 8.0, nx, nz]);
            }
            Sense::Var { name, scale } => {
                let v = ctx
                    .world
                    .get::<BrainVars>(row.entity)
                    .and_then(|v| v.values.get(name))
                    .copied()
                    .unwrap_or(0.0);
                out.push(v / scale);
            }
            Sense::Clock { period_s } => {
                let phase = ctx.time_s / period_s;
                let phase = phase - floor_fast(phase);
                out.extend([sin_turn(phase), sin_turn(phase + 0.25)]);
            }
            Sense::Perceived { scale } => {
                match places.own.and_then(|(p, _)| Some((p, p.focus()?))) {
                    Some((p, focus)) => {
                        let d = xz(focus.position) - here;
                        let dist = d.length();
                        let dir = if dist > 1e-6 { d / dist } else { Vec2::ZERO };
                        let visible = if focus.visible { 1.0 } else { 0.0 };
                        out.extend([
                            dir.x,
                            dir.y,
                            (dist / scale).clamp(0.0, 4.0),
                            visible,
                            p.certainty,
                        ]);
                    }
                    None => out.extend([0.0, 0.0, 4.0, 0.0, 0.0]),
                }
            }
            Sense::Bias => out.push(1.0),
        }
    }
}

fn argmax(v: &[f32]) -> usize {
    let mut best = 0;
    for (i, x) in v.iter().enumerate() {
        if *x > v[best] {
            best = i;
        }
    }
    best
}

/// Direction d'une action `steer` (longueur ≤ 1).
fn steer_dir(o: &[f32]) -> Vec2 {
    let d = Vec2::new(tanh(o[0]), tanh(o[1]));
    let l = d.length();
    if l > 1.0 { d / l } else { d }
}

/// Destination et vitesse décidées pour le `NavAgent`, et déplacement direct.
fn decode_nav(
    brain: &LoadedBrain,
    outputs: &[f32],
    places: Places<'_>,
) -> (Option<Vec3>, Option<f32>, Option<Vec2>) {
    let (mut dest, mut speed, mut vel) = (None, None, None);
    let mut at = 0;
    for action in &brain.spec.actions {
        let o = &outputs[at..at + action.width()];
        at += action.width();
        match action {
            Action::MoveTo { targets } => dest = resolve(&targets[argmax(o)], places),
            Action::Speed { min, max } => speed = Some(min + (max - min) * sigmoid(o[0])),
            Action::Steer { speed } => vel = Some(steer_dir(o) * *speed),
            _ => {}
        }
    }
    (dest, speed, vel)
}

fn set_choice(map: &mut BTreeMap<String, String>, key: &str, value: &str) {
    match map.get_mut(key) {
        Some(v) if v == value => {}
        Some(v) => value.clone_into(v),
        None => {
            map.insert(key.to_owned(), value.to_owned());
        }
    }
}

fn set_value(map: &mut BTreeMap<String, f32>, key: &str, value: f32) {
    match map.get_mut(key) {
        Some(v) => *v = value,
        None => {
            map.insert(key.to_owned(), value);
        }
    }
}

/// Écrit les sorties décodées dans `out`, sur place (aucune allocation quand les choix ne
/// changent pas d'un tick à l'autre).
pub fn write_output(brain: &LoadedBrain, outputs: &[f32], out: &mut BrainOutput, tick: u64) {
    out.tick = tick;
    let mut at = 0;
    for action in &brain.spec.actions {
        let o = &outputs[at..at + action.width()];
        at += action.width();
        match action {
            Action::MoveTo { targets } => match &targets[argmax(o)] {
                Target::Named(n) => set_choice(&mut out.choices, "move_to", n),
                t => set_choice(&mut out.choices, "move_to", &t.label()),
            },
            Action::Speed { min, max } => {
                set_value(&mut out.values, "speed", min + (max - min) * sigmoid(o[0]))
            }
            Action::Choice { name, options } => {
                set_choice(&mut out.choices, name, &options[argmax(o)])
            }
            Action::Flag { name } => {
                set_value(&mut out.values, name, if o[0] > 0.0 { 1.0 } else { 0.0 })
            }
            Action::Value { name, min, max } => {
                set_value(&mut out.values, name, min + (max - min) * sigmoid(o[0]));
            }
            Action::Steer { speed } => {
                let v = steer_dir(o) * *speed;
                set_value(&mut out.values, "steer_x", v.x);
                set_value(&mut out.values, "steer_z", v.y);
            }
        }
    }
}

impl Decision {
    /// Sorties décodées (choix et valeurs nommés).
    #[must_use]
    pub fn output(&self) -> BrainOutput {
        let mut out = BrainOutput::default();
        write_output(&self.brain, &self.outputs, &mut out, self.tick);
        out
    }
}

/// Tampons d'un fil de calcul.
#[derive(Default)]
struct JobScratch {
    net: BatchScratch,
    inputs: Vec<Vec<f32>>,
    outputs: Vec<f32>,
}

/// Phase 102 : décisions d'un lot de PNJ qui partagent le même cerveau (inférence groupée).
fn run_batch(
    brain: &Arc<LoadedBrain>,
    batch: &[&Row],
    ctx: &Ctx<'_>,
    scratch: &mut JobScratch,
    tick: u64,
) -> Vec<Decision> {
    let n = batch.len();
    scratch
        .inputs
        .resize_with(n.max(scratch.inputs.len()), Vec::new);
    for (row, inputs) in batch.iter().zip(scratch.inputs.iter_mut()) {
        sense_inputs(brain, row, ctx, inputs);
    }
    let mut memories: Vec<Vec<f32>> = batch.iter().map(|r| r.memory.clone()).collect();
    {
        let refs: Vec<&[f32]> = scratch.inputs[..n].iter().map(Vec::as_slice).collect();
        brain
            .net
            .forward_batch(&refs, &mut memories, &mut scratch.net, &mut scratch.outputs);
    }
    let width = brain.net.outputs;
    batch
        .iter()
        .zip(memories)
        .enumerate()
        .map(|(i, (row, memory))| {
            let outputs = scratch.outputs[i * width..(i + 1) * width].to_vec();
            let (destination, speed, velocity) = decode_nav(
                brain,
                &outputs,
                Places::of(ctx.world, row.entity, ctx.named),
            );
            // Les entrées ne sont gardées que pour `decide_now` (débogage).
            let inputs = if ctx.keep_inputs {
                scratch.inputs[i].clone()
            } else {
                Vec::new()
            };
            Decision {
                entity: row.entity,
                id: row.id,
                brain: brain.clone(),
                inputs,
                outputs,
                tick,
                memory,
                destination,
                speed,
                velocity,
            }
        })
        .collect()
}

/// Décisions de `due` (dans le même ordre) : les PNJ sont regroupés par cerveau en lots de
/// `batch`, puis remis à leur place. Le regroupement ne change aucun résultat.
fn run_jobs(
    due: &[(Arc<LoadedBrain>, usize)],
    rows: &[Row],
    ctx: &Ctx<'_>,
    tick: u64,
    batch: usize,
) -> Vec<Decision> {
    let mut scratch = JobScratch::default();
    let mut order: Vec<usize> = (0..due.len()).collect();
    // Tri stable par cerveau : l'ordre de traitement n'influence jamais les résultats.
    order.sort_by_key(|&i| Arc::as_ptr(&due[i].0) as usize);
    let mut out: Vec<Option<Decision>> = (0..due.len()).map(|_| None).collect();
    for group in order.chunk_by(|a, b| Arc::ptr_eq(&due[*a].0, &due[*b].0)) {
        for part in group.chunks(batch) {
            let brain = &due[part[0]].0;
            let members: Vec<&Row> = part.iter().map(|&i| &rows[due[i].1]).collect();
            for (&i, d) in part
                .iter()
                .zip(run_batch(brain, &members, ctx, &mut scratch, tick))
            {
                out[i] = Some(d);
            }
        }
    }
    out.into_iter().flatten().collect()
}

fn named_positions(world: &mut World, wanted: &BTreeSet<String>) -> BTreeMap<String, Vec3> {
    let mut best: BTreeMap<String, (u64, Vec3)> = BTreeMap::new();
    let mut q = world.query::<(&Name, &Transform3d, Option<&EntityId>)>();
    for (name, t, id) in q.iter(world) {
        if !wanted.contains(&name.0) {
            continue;
        }
        let id = id.map_or(u64::MAX, |i| i.0);
        let e = best.entry(name.0.clone()).or_insert((id, t.translation));
        if id < e.0 {
            *e = (id, t.translation);
        }
    }
    best.into_iter().map(|(k, (_, p))| (k, p)).collect()
}

/// Recalcule destination, vitesse et déplacement d'une décision après modification de
/// ses sorties (exploration pendant l'entraînement, pilote écrit à la main).
pub fn redecode(world: &mut World, decision: &mut Decision) {
    let wanted: BTreeSet<String> = decision.brain.spec.named_targets().into_iter().collect();
    let named = named_positions(world, &wanted);
    let (destination, speed, velocity) = decode_nav(
        &decision.brain,
        &decision.outputs,
        Places::of(world, decision.entity, &named),
    );
    decision.destination = destination;
    decision.speed = speed;
    decision.velocity = velocity;
}

/// Intervalle en ticks pour décider à `rate_hz` avec un tick de `dt` secondes.
fn interval(rate_hz: f32, dt: f32) -> u64 {
    let tick_hz = if dt > 0.0 { 1.0 / dt } else { 20.0 };
    ((tick_hz / rate_hz).round() as u64).max(1)
}

/// Retourne (décisions, en attente, ralentis par le LOD, nombre de cerveaux).
fn decide_inner(
    world: &mut World,
    only: Option<&BTreeSet<EntityId>>,
    force: bool,
) -> (Vec<Decision>, usize, usize, usize) {
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let settings = world
        .get_resource::<BrainSettings>()
        .cloned()
        .unwrap_or_default();
    // Chemins distincts (souvent un seul pour des centaines de PNJ) : pas de copie par PNJ.
    let mut paths: Vec<String> = Vec::new();
    let mut rows: Vec<Row> = {
        let mut q = world.query::<(Entity, &EntityId, &Brain, Option<&Transform3d>)>();
        q.iter(world)
            .filter(|(_, id, b, _)| {
                // Un cerveau désactivé décide quand on le nomme explicitement (terrains
                // d'entraînement, `brain.decide`) : seul le système automatique l'ignore.
                match only {
                    Some(o) => o.contains(id) && (b.enabled || force),
                    None => b.enabled,
                }
            })
            .map(|(entity, id, b, t)| {
                let path = paths.iter().position(|p| *p == b.brain).unwrap_or_else(|| {
                    paths.push(b.brain.clone());
                    paths.len() - 1
                });
                Row {
                    entity,
                    id: *id,
                    path,
                    pos: t.map_or(Vec3::ZERO, |t| t.translation),
                    memory: b.memory.clone(),
                }
            })
            .collect()
    };
    rows.sort_by_key(|r| r.id);
    let brains = rows.len();
    let focus: Vec<(u64, Vec2)> = {
        let mut q = world.query::<(&BrainFocus, &Transform3d, Option<&EntityId>)>();
        q.iter(world)
            .map(|(_, t, id)| (id.map_or(0, |i| i.0), xz(t.translation)))
            .collect()
    };

    // Chargement des cerveaux utilisés.
    let mut errors = Vec::new();
    let mut lib = world.remove_resource::<BrainLibrary>().unwrap_or_default();
    let mut loaded: BTreeMap<String, Arc<LoadedBrain>> = BTreeMap::new();
    let mut by_index: Vec<Option<Arc<LoadedBrain>>> = Vec::with_capacity(paths.len());
    for path in &paths {
        match lib.get_or_load(path) {
            Ok(b) => {
                loaded.insert(path.clone(), b.clone());
                by_index.push(Some(b));
            }
            Err(e) => {
                errors.push(e);
                by_index.push(None);
            }
        }
    }
    world.insert_resource(lib);

    // Qui décide ce tick ?
    let mut waiting = 0;
    let mut lod_slowed = 0;
    let mut due: Vec<(Arc<LoadedBrain>, usize)> = Vec::new();
    // Phase 102 : joueurs rangés dans une grille (pas un test par couple PNJ × joueur).
    let focus_grid = Grid::new(GRID_CELL, focus.iter().copied());
    let default_lod = (settings.far_distance > 0.0)
        .then_some((settings.far_distance, settings.far_rate_hz.max(0.01)));
    for (i, row) in rows.iter().enumerate() {
        let Some(brain) = &by_index[row.path] else {
            continue;
        };
        if !force {
            let mut rate = brain.spec.rate_hz;
            let lod = brain
                .spec
                .lod
                .map(|l| (l.distance, l.rate_hz))
                .or(default_lod);
            if let Some((distance, lod_rate)) = lod
                && !focus.is_empty()
            {
                let near = focus_grid.query(xz(row.pos), distance, u64::MAX).0 > 0;
                if !near {
                    rate = lod_rate.min(rate);
                    lod_slowed += 1;
                }
            }
            let every = interval(rate, dt);
            if !(tick + row.id.0).is_multiple_of(every) {
                waiting += 1;
                continue;
            }
        }
        due.push((brain.clone(), i));
    }

    // Cibles nommées.
    // Une fois par cerveau utilisé (pas une fois par PNJ).
    let wanted: BTreeSet<String> = if due.is_empty() {
        BTreeSet::new()
    } else {
        loaded
            .values()
            .flat_map(|b| b.spec.named_targets())
            .collect()
    };
    let mut named: BTreeMap<String, Vec3> = BTreeMap::new();
    if !wanted.is_empty() {
        named = named_positions(world, &wanted);
        for missing in wanted.iter().filter(|w| !named.contains_key(*w)) {
            errors.push(format!(
                "cible « {missing} » introuvable : aucune entité Name + Transform3d de ce nom"
            ));
        }
    }

    // Navigation et flow fields des sens nav_distance.
    let mut runtime = world.remove_resource::<BrainRuntime>().unwrap_or_default();
    let nav = world.get_resource::<NavWorld>().map(|n| &n.mesh);
    if let Some(mesh) = nav {
        if runtime.mesh_version != mesh.version() {
            runtime.flows.clear();
            runtime.mesh_version = mesh.version();
        }
        for b in loaded.values() {
            for s in &b.spec.senses {
                let (Sense::NavDistance { target, .. } | Sense::NavDirection { target }) = s else {
                    continue;
                };
                for goal in target.leaves().into_iter().filter_map(|t| {
                    let places = Places {
                        named: &named,
                        own: None,
                        landmarks: None,
                    };
                    resolve(t, places)
                }) {
                    runtime
                        .flows
                        .entry(flow_key(goal))
                        .or_insert_with(|| FlowField::build(mesh, xz(goal)).ok().map(Arc::new));
                }
            }
        }
    }
    let cell = loaded
        .values()
        .flat_map(|b| &b.spec.senses)
        .filter_map(|s| match s {
            Sense::Nearby { radius, .. } => Some(*radius),
            _ => None,
        })
        .fold(GRID_CELL, f32::min)
        .max(1.0);
    let npcs = Grid::new(cell, rows.iter().map(|r| (r.id.0, xz(r.pos))));
    let players = Grid::new(cell, focus.iter().copied());
    let ctx = Ctx {
        world,
        keep_inputs: force,
        named: &named,
        nav,
        flows: &runtime.flows,
        npcs: &npcs,
        players: &players,
        time_s: tick as f32 * dt,
    };

    let threads = if cfg!(target_arch = "wasm32") {
        1
    } else {
        settings.threads.max(1)
    };
    let batch = settings.batch.max(1);
    let decisions: Vec<Decision> = if threads == 1 || due.len() < settings.parallel_min {
        run_jobs(&due, &rows, &ctx, tick, batch)
    } else {
        let chunk = due.len().div_ceil(threads);
        let (rows, ctx) = (&rows, &ctx);
        std::thread::scope(|s| {
            let handles: Vec<_> = due
                .chunks(chunk)
                .map(|part| s.spawn(move || run_jobs(part, rows, ctx, tick, batch)))
                .collect();
            // Ordre des morceaux conservé : même résultat qu'avec un seul fil.
            handles
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        })
    };
    world.insert_resource(runtime);
    if !errors.is_empty() {
        let mut stats = world.get_resource_or_insert_with(BrainStats::default);
        for e in errors {
            stats.error(e);
        }
    }
    (decisions, waiting, lod_slowed, brains)
}

/// Applique des décisions dans l'ordre reçu : mémoire et compteurs du `Brain`,
/// `BrainOutput`, et destination / vitesse du `NavAgent` (seulement si elles changent).
pub fn apply_decisions(world: &mut World, decisions: Vec<Decision>) {
    let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
    for d in decisions {
        let Ok(mut e) = world.get_entity_mut(d.entity) else {
            continue;
        };
        if let Some(mut b) = e.get_mut::<Brain>() {
            if b.memory != d.memory {
                b.memory.clone_from(&d.memory);
            }
            b.last_tick = tick;
            b.decisions += 1;
        }
        match e.get_mut::<BrainOutput>() {
            Some(mut o) => write_output(&d.brain, &d.outputs, &mut o, d.tick),
            None => {
                e.insert(d.output());
            }
        }
        if let Some(v) = d.velocity {
            match e.get_mut::<BrainMotor>() {
                Some(mut m) => m.velocity = v.to_array(),
                None => {
                    e.insert(BrainMotor {
                        velocity: v.to_array(),
                        blocked: 0,
                    });
                }
            }
        }
        if let Some(mut a) = e.get_mut::<NavAgent>() {
            if d.destination.is_some() && a.destination != d.destination {
                a.destination = d.destination;
            }
            if let Some(s) = d.speed
                && a.speed != s
            {
                a.speed = s;
            }
        }
    }
}

/// Rayon de collision d'un PNJ contre les joueurs (m).
pub const BODY_RADIUS: f32 = 0.4;

/// Système : applique les déplacements `steer` (`BrainMotor`) à chaque tick, dans l'ordre
/// des `EntityId`. Un pas qui entre dans une cellule non marchable du navmesh (ou trop près
/// d'un joueur `BrainFocus`) glisse le long de l'axe libre, sinon il est bloqué.
pub fn brain_move(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut movers: Vec<(EntityId, Entity, Vec3, Vec2)> = {
        let mut q = world.query::<(Entity, &EntityId, &BrainMotor, &Transform3d)>();
        q.iter(world)
            .filter(|(_, _, m, _)| m.velocity != [0.0, 0.0])
            .map(|(e, id, m, t)| (*id, e, t.translation, Vec2::from_array(m.velocity)))
            .collect()
    };
    if movers.is_empty() {
        return;
    }
    movers.sort_by_key(|m| m.0);
    let players: Vec<Vec2> = {
        let mut q = world.query::<(&BrainFocus, &Transform3d)>();
        q.iter(world).map(|(_, t)| xz(t.translation)).collect()
    };
    let nav = world.get_resource::<NavWorld>().map(|n| &n.mesh);
    let reach = (2.0 * BODY_RADIUS) * (2.0 * BODY_RADIUS);
    let free = |p: Vec2| {
        nav.is_none_or(|m| m.is_walkable(p))
            && players.iter().all(|q| q.distance_squared(p) > reach)
    };
    let moves: Vec<(Entity, Vec3, bool)> = movers
        .iter()
        .map(|(_, e, pos, v)| {
            let here = xz(*pos);
            let step = *v * dt;
            // Tout droit, sinon glisser le long de l'obstacle : composantes x / z, puis
            // directions tournées de ±30°, ±60°, ±90° (ordre fixe : déterministe).
            let turned =
                |c: f32, s: f32| Vec2::new(step.x * c - step.y * s, step.x * s + step.y * c);
            let next = [
                step,
                Vec2::new(step.x, 0.0),
                Vec2::new(0.0, step.y),
                turned(0.866_025_4, 0.5),
                turned(0.866_025_4, -0.5),
                turned(0.5, 0.866_025_4),
                turned(0.5, -0.866_025_4),
                turned(0.0, 1.0),
                turned(0.0, -1.0),
            ]
            .into_iter()
            .find(|s| free(here + *s) && s.length_squared() > 1e-8);
            match next {
                Some(s) => (*e, Vec3::new(s.x, 0.0, s.y), s != step),
                None => (*e, Vec3::ZERO, true),
            }
        })
        .collect();
    for (e, moved, blocked) in moves {
        let Ok(mut ent) = world.get_entity_mut(e) else {
            continue;
        };
        if let Some(mut t) = ent.get_mut::<Transform3d>() {
            // Un petit pas compte aussi très loin du centre du monde.
            t.translate(moved);
        }
        if blocked && let Some(mut m) = ent.get_mut::<BrainMotor>() {
            m.blocked += 1;
        }
    }
}
