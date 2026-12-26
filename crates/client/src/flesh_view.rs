//! Chair des personnages (phase 181) : décor autour de chaque membre lu quand le monde est
//! libre, chair avancée à chaque image dessinée, finesse choisie par le détail variable.
//!
//! Rien ne vient du serveur ni n'y va : chaque client calcule la chair de ce qu'il montre.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use anyhow::Result;
use glam::{DVec3, Mat4};
use rayon::prelude::*;
use se_anim::active_ragdoll::{ActiveRagdoll, RagdollSims};
use se_anim::anatomy::BODY_MASS;
use se_anim::flesh::field::{LEARNED_FROM, LEVELS, network};
use se_anim::flesh::muscles::JointTorque;
use se_anim::flesh::{BodyGauges, BodySkin, BodyStudy, Flesh, FleshBody, FleshCalc, StudyView};
use se_detail::{Detail, Eye, Law, Need, Pool, Spec, SystemId, ZoneId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_physics::{Physics3d, QueryFilter3d};
use se_render::{
    Camera3d, FleshCells, GpuContext, ModelId, ModelInstance, RenderError, Renderer3d,
};

use crate::study_view::{Study, skin_look, skin_piece};
use crate::view3d::Scene3d;

/// Écart (m) entre une chair pressée et la peau au repos : l'erreur de ne rien calculer.
const SQUASH: f32 = 0.04;
/// Écart (m) à la chair la plus fine que 99 % de la peau ne dépasse pas, à chaque niveau de
/// [`LEVELS`] (test `lighter_flesh_stays_close_to_the_finest`).
const GAPS: [f32; 4] = [0.0075, 0.005, 0.003, 0.0];
/// Une chair qui n'a pas été montrée depuis ce temps (s) est oubliée.
const FORGET: f32 = 2.0;
/// Plus long pas d'image rattrapé (s).
const LONGEST: f32 = 0.1;
/// Images avancées d'un coup pour une capture isolée, dont le corps vient d'apparaître.
const SETTLE: u32 = 45;
/// Au-delà (m), la chair change de point de mesure : les nombres restent fins.
const ANCHOR_REACH: f32 = 500.0;

/// Images entre deux vérifications complètes (décor, muscles, finesse) d'un corps immobile : un
/// objet qui le touche le fait bouger, et le réveille aussitôt.
const REST_TURN: u8 = 120;
/// Images entre deux partages du temps quand tous les corps sont immobiles.
const PLAN_TURN: u8 = 16;
/// Images dont les cellules sont gardées pour la suivante : celle qui se dessine et la prochaine.
const PAGES: usize = 3;
/// Écart entre deux matrices d'os (m, ou sans unité) invisible à l'écran.
const SAME: f32 = 2e-5;

/// Cellules à calculer jusqu'où un seul cœur suffit.
const ALONE: usize = 400;

/// Chair gardée d'une image à l'autre.
struct Held {
    model: ModelId,
    skin: Arc<BodySkin>,
    flesh: FleshBody,
    zones: Vec<ZoneId>,
    /// Point du monde d'où elle est mesurée.
    anchor: DVec3,
    /// Secondes depuis la dernière image où elle a été montrée.
    unseen: f32,
    muscles: Effort,
    view: StudyView,
    study: Option<Study>,
    /// Chair mesurée par le jeu (`BodyGauges`) : une capture isolée la montre telle quelle.
    gauged: Option<FleshBody>,
    shown: Shown,
    rest: Option<Rest>,
    /// Immobile à la dernière lecture : rien n'est à refaire tant que sa pose reste la même.
    still: bool,
}

/// Un corps dont la chair et les muscles se sont arrêtés.
struct Rest {
    root: Mat4,
    pose: Vec<Mat4>,
    /// Images avant la prochaine vérification complète.
    left: u8,
}

fn same(a: &Mat4, b: &Mat4) -> bool {
    a.abs_diff_eq(*b, SAME)
}

fn same_pose(a: &[Mat4], b: &[Mat4]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
}

impl Rest {
    fn holds(&self, root: &Mat4, pose: &[Mat4]) -> bool {
        same(&self.root, root) && same_pose(&self.pose, pose)
    }
}

/// Ce que la dernière image a montré d'une chair.
#[derive(Default)]
struct Shown {
    pose: Vec<Mat4>,
    /// Chair au format du shader.
    cells: Vec<Mat4>,
    /// Nappes que le réseau complète, voir [`FleshCells::refined`].
    refined: u32,
    /// Voir [`FleshCells::key`].
    key: u64,
}

/// Une clé qui n'a jamais servi, même à une autre fenêtre.
fn fresh_key() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Shown {
    /// Range la chair à montrer dans la pose `pose` ; la clé ne change que si l'une des deux a
    /// changé.
    fn update(&mut self, flesh: &FleshBody, pose: &[Mat4]) {
        let before = std::mem::take(&mut self.cells);
        self.cells.reserve(before.len());
        self.refined = if flesh.shows() {
            flesh.pack(&mut self.cells) as u32
        } else {
            0
        };
        if self.key == 0 || !same_pose(&self.pose, pose) || before != self.cells {
            self.key = fresh_key();
            self.pose.clear();
            self.pose.extend_from_slice(pose);
        }
    }
}

/// Ce qui tend les muscles.
struct Effort {
    /// Couples du ragdoll ; `Err(raidissement)` quand sa physique n'est pas ici.
    torques: Result<Vec<JointTorque>, f32>,
    /// Masse du corps (kg).
    mass: f32,
}

impl Effort {
    fn of(world: &World, entity: Entity) -> Self {
        let ragdoll = world.get::<ActiveRagdoll>(entity);
        let sim = (world.get_resource::<RagdollSims>()).and_then(|sims| sims.0.get(&entity));
        Self {
            torques: match sim {
                Some(sim) => Ok(sim.torques()),
                None => Err(ragdoll.map_or(0.0, ActiveRagdoll::bracing)),
            },
            mass: ragdoll.map_or(BODY_MASS, |r| r.mass),
        }
    }
}

impl Held {
    fn step(&mut self, root: &Mat4, pose: &[Mat4], dt: f32) {
        let torques = self.muscles.torques.as_deref().map_err(|brace| *brace);
        let mass = self.muscles.mass;
        self.flesh.pull(torques, &self.skin, root, pose, mass, dt);
        self.flesh.step(&self.skin, root, pose, dt);
    }

    /// Note que le corps s'est arrêté dans cette pose, ou qu'il bouge encore.
    fn settle(&mut self, root: &Mat4, pose: &[Mat4], turn: u8) {
        if !self.flesh.settled() || self.view != StudyView::Skin {
            self.rest = None;
        } else if self.rest.as_ref().is_none_or(|r| !r.holds(root, pose)) {
            self.rest = Some(Rest {
                root: *root,
                pose: pose.to_vec(),
                left: turn,
            });
        }
    }
}

#[derive(Default)]
struct Store {
    bodies: HashMap<Entity, Held>,
    /// Détail variable quand le moteur du jeu n'en a pas.
    own: Detail,
    /// Temps du dernier calcul (ms), rendu au détail variable à la lecture suivante.
    spent: f32,
    /// Modèles de vues d'étude qui ne servent plus.
    free: Vec<ModelId>,
    /// Points de vue pour lesquels la finesse des corps immobiles a été choisie.
    eyes: Vec<Eye>,
    /// Assez de personnages bougent pour que le réseau soit le plus rapide (phase 213).
    crowded: bool,
    /// Images sans partage du temps, et leur durée (s).
    waited: (u8, f32),
    /// Cellules des dernières images, la plus ancienne d'abord : reprises dès qu'aucune image en
    /// cours ne s'en sert.
    past: VecDeque<Arc<Laid>>,
}

/// Cellules d'une image, et à qui elles sont : clé et nombre de matrices, dans l'ordre.
#[derive(Clone, Default)]
struct Laid {
    cells: Vec<Mat4>,
    owners: Vec<(u64, usize)>,
}

/// `true` si `now` voit les corps à peu près comme `before`.
fn same_eyes(before: &[Eye], now: &[Eye]) -> bool {
    before.len() == now.len() && before.iter().zip(now).all(|(a, b)| a.alike(b, 0.1))
}

/// Un personnage de l'image qui a de la chair.
struct Slot {
    entity: Entity,
    /// Os dans `Scene3d::joint_palette`.
    joints: [u32; 2],
    /// Ses pièces dans la liste des objets.
    pieces: Vec<usize>,
}

/// Chair des personnages d'une image.
#[derive(Default)]
pub struct FleshFrame {
    store: Option<Arc<Mutex<Store>>>,
    slots: Vec<Slot>,
    laid: Arc<Laid>,
    /// Objets ajoutés à la fin de chaque liste par les vues d'étude.
    added: usize,
}

/// Mémoire de la chair des personnages montrés par une fenêtre ou une vue.
#[derive(Default)]
pub struct FleshView {
    store: Arc<Mutex<Store>>,
}

/// Un calcul arrêté par une erreur ne prive pas les images suivantes de chair.
fn open(store: &Mutex<Store>) -> MutexGuard<'_, Store> {
    store.lock().unwrap_or_else(PoisonError::into_inner)
}

fn law() -> Law {
    // Peau au repos, puis les niveaux de cellules.
    let rest = (1.0, 1.0);
    let levels = LEVELS.iter().zip(GAPS);
    Law::table(
        std::iter::once(rest)
            .chain(levels.map(|([columns, lines], gap)| (gap / SQUASH, (columns * lines) as f32))),
    )
}

fn join(detail: &mut Detail) -> SystemId {
    detail.find("flesh").unwrap_or_else(|| {
        detail.join(
            Spec::new("flesh", "chair des personnages", Pool::Cpu, law())
                .group("bodies")
                .eases("finesse de la chair des personnages"),
        )
    })
}

/// Place d'un objet de l'image, mesurée depuis `anchor`.
fn from_anchor(transform: &Mat4, origin: DVec3, anchor: DVec3) -> Mat4 {
    let mut root = *transform;
    root.w_axis += (origin - anchor).as_vec3().extend(0.0);
    root
}

/// Personnages de la scène qui ont un corps humain et des os calculés sur le processeur.
fn slots(scene: &Scene3d, world: &World, renderer: &Renderer3d) -> Vec<Slot> {
    let mut out: Vec<Slot> = Vec::new();
    for (i, instance) in scene.instances.iter().enumerate() {
        let (Some(joints), Some(&entity)) = (instance.joints, scene.entities.get(i)) else {
            continue;
        };
        // Les pièces d'un personnage se suivent et partagent leurs os.
        if let Some(last) = out.last_mut()
            && last.entity == entity
            && last.joints == joints
        {
            last.pieces.push(i);
            continue;
        }
        let human = renderer
            .skeleton(instance.model)
            .is_some_and(|s| s.body.is_some());
        let shown = world.get::<Flesh>(entity).is_none_or(|f| f.shown);
        if human && shown && world.get_entity(entity).is_ok() {
            out.push(Slot {
                entity,
                joints,
                pieces: vec![i],
            });
        }
    }
    out
}

fn pose(palette: &[Mat4], [start, count]: [u32; 2]) -> &[Mat4] {
    palette
        .get(start as usize..start as usize + count as usize)
        .unwrap_or(&[])
}

/// Cherche le décor autour des corps de `slots`, tous à la fois.
fn look_around(store: &mut Store, slots: &[Slot], scene: &Scene3d, world: &World) {
    let Some(physics) = world.get_resource::<Physics3d>() else {
        return;
    };
    let mut wanted: Vec<(Entity, &mut Held, &Slot)> = Vec::new();
    let places: HashMap<Entity, &Slot> = slots.iter().map(|s| (s.entity, s)).collect();
    for (entity, held) in &mut store.bodies {
        if let Some(slot) = places.get(entity) {
            let instance = &scene.instances[slot.pieces[0]];
            let root = from_anchor(&instance.transform, scene.origin, held.anchor);
            let pose = pose(&scene.joint_palette, slot.joints);
            let still = held.still && held.rest.as_ref().is_some_and(|r| r.holds(&root, pose));
            if !still {
                wanted.push((*entity, held, slot));
            }
        }
    }
    wanted.par_iter_mut().for_each(|(entity, held, slot)| {
        let root = from_anchor(
            &scene.instances[slot.pieces[0]].transform,
            scene.origin,
            held.anchor,
        );
        let filter = QueryFilter3d::solid_ground()
            .excluding(*entity)
            .measured_from(held.anchor);
        let pose = pose(&scene.joint_palette, slot.joints);
        held.flesh
            .look_around(&held.skin, physics.rapier(), &filter, &root, pose);
    });
}

impl FleshView {
    /// Prépare la chair des personnages de `scene`, vus par `cameras` dans une image haute de
    /// `size.1` pixels. À appeler quand le monde est libre, os calculés.
    pub(crate) fn read(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        (gpu, renderer): (&GpuContext, &mut Renderer3d),
        (cameras, size, dt): (&[Camera3d], (u32, u32), f32),
    ) -> Result<()> {
        // La liste d'objets peut resservir d'une image à l'autre.
        for instance in scene.instances.iter_mut().filter(|i| i.flesh.is_some()) {
            instance.flesh = None;
        }
        let slots = slots(scene, world, renderer);
        let mut store = open(&self.store);
        if slots.is_empty() && store.bodies.is_empty() {
            return Ok(());
        }
        let store = &mut *store;
        let eyes: Vec<Eye> = cameras
            .iter()
            .map(|c| {
                let ahead = c.target - c.position;
                let at = scene.origin + c.position.as_dvec3();
                Eye::new(at, ahead, c.fov_y, size.0 as f32, size.1 as f32)
            })
            .collect();
        let mut own = std::mem::take(&mut store.own);
        let shared = se_detail::with_detail(world, |world, detail| {
            prepare(
                store,
                &slots,
                scene,
                (&*world, &*renderer),
                detail,
                (&eyes, dt),
            );
        });
        if shared.is_none() {
            prepare(
                store,
                &slots,
                scene,
                (&*world, &*renderer),
                &mut own,
                (&eyes, dt),
            );
        }
        store.own = own;
        look_around(store, &slots, scene, world);
        study(store, &slots, scene, world, (gpu, renderer))?;
        scene.flesh = FleshFrame {
            store: Some(Arc::clone(&self.store)),
            slots,
            laid: Arc::default(),
            added: 0,
        };
        Ok(())
    }

    /// Cherche le décor là où `next`, l'état du tick suivant, place les corps déjà montrés.
    pub(crate) fn look_ahead(&mut self, next: &Scene3d, world: &World, renderer: &Renderer3d) {
        let mut store = open(&self.store);
        if store.bodies.is_empty() {
            return;
        }
        look_around(&mut store, &slots(next, world, renderer), next, world);
    }
}

/// Lit la vue demandée pour chaque personnage et prépare ses formes.
fn study(
    store: &mut Store,
    slots: &[Slot],
    scene: &Scene3d,
    world: &World,
    (gpu, renderer): (&GpuContext, &mut Renderer3d),
) -> Result<()> {
    for slot in slots {
        let Some(held) = store.bodies.get_mut(&slot.entity) else {
            continue;
        };
        let gauges = world.get_resource::<BodyGauges>();
        held.gauged = (gauges.and_then(|g| g.0.get(&slot.entity))).map(|g| g.flesh.clone());
        held.view = (world.get::<BodyStudy>(slot.entity)).map_or(StudyView::Skin, |s| s.view);
        let shown = held.view.shown();
        if held
            .study
            .as_ref()
            .is_some_and(|s| shown.is_none_or(|w| !s.shows(w)))
        {
            store.free.extend(held.study.take().map(|s| s.model()));
        }
        if let (Some(shown), None) = (shown, &held.study) {
            let body = (
                &held.flesh,
                &*held.skin,
                pose(&scene.joint_palette, slot.joints),
            );
            let target = (gpu, &mut *renderer);
            held.study = Some(Study::new(shown, body, target, store.free.pop())?);
        }
    }
    Ok(())
}

/// Crée ou retrouve la chair de chaque personnage, et choisit la finesse de chaque membre.
fn prepare(
    store: &mut Store,
    slots: &[Slot],
    scene: &Scene3d,
    (world, renderer): (&World, &Renderer3d),
    detail: &mut Detail,
    (eyes, dt): (&[Eye], f32),
) {
    let system = join(detail);
    for held in store.bodies.values_mut() {
        held.unseen += dt.max(1e-3);
    }
    let seen_alike = same_eyes(&store.eyes, eyes);
    let mut calm = seen_alike;
    if !seen_alike {
        store.eyes = eyes.to_vec();
    }
    let bodies = store.bodies.values();
    let moving = bodies.filter(|h| !h.still && h.unseen < FORGET).count();
    // Sorti de la foule au-dessous de la moitié : le choix ne bat pas d'une image à l'autre.
    let from = if store.crowded {
        LEARNED_FROM / 2
    } else {
        LEARNED_FROM
    };
    store.crowded = moving >= from;
    let crowded = store.crowded;
    for slot in slots {
        let instance = &scene.instances[slot.pieces[0]];
        let Some(skeleton) = renderer.skeleton(instance.model) else {
            continue;
        };
        let Some(skin) = &skeleton.body else { continue };
        let flesh = world.get::<Flesh>(slot.entity).copied().unwrap_or_default();
        let build = flesh.build();
        let known = store.bodies.get(&slot.entity);
        if known.is_none_or(|h| h.model != instance.model || !Arc::ptr_eq(&h.skin, skin)) {
            let Some(flesh) = FleshBody::new(skeleton, build) else {
                continue;
            };
            let zones = detail.zones_mut(system);
            if let Some(old) = store.bodies.remove(&slot.entity) {
                store.free.extend(old.study.map(|s| s.model()));
                old.zones.into_iter().for_each(|z| zones.remove(z));
            }
            let held = Held {
                model: instance.model,
                skin: Arc::clone(skin),
                zones: (0..flesh.len()).map(|_| zones.add()).collect(),
                flesh,
                anchor: scene.origin,
                unseen: 0.0,
                muscles: Effort::of(world, slot.entity),
                view: StudyView::Skin,
                study: None,
                gauged: None,
                shown: Shown::default(),
                rest: None,
                still: false,
            };
            store.bodies.insert(slot.entity, held);
        }
        let Some(held) = store.bodies.get_mut(&slot.entity) else {
            continue;
        };
        held.unseen = 0.0;
        held.flesh.set_build(build);
        let away = instance.transform.w_axis.truncate() + (scene.origin - held.anchor).as_vec3();
        if away.with_y(0.0).length() > ANCHOR_REACH {
            held.anchor = scene.origin;
        }
        let pose = pose(&scene.joint_palette, slot.joints);
        let root = from_anchor(&instance.transform, scene.origin, held.anchor);
        held.still = held.flesh.settled()
            && (held.rest.as_mut()).is_some_and(|r| {
                let turn = r.left == 0;
                r.left = if turn { REST_TURN } else { r.left - 1 };
                !turn && r.holds(&root, pose)
            });
        if held.rest.is_some() && !held.still {
            held.flesh.doubt();
        }
        // Les vues d'étude et les visages animés gardent le dessin sans réseau.
        let plain = (world.get::<BodyStudy>(slot.entity)).is_none_or(|s| s.view == StudyView::Skin)
            && (slot.pieces.iter()).all(|i| scene.instances[*i].morph_weights.is_none());
        let learned = plain
            && match flesh.calc {
                FleshCalc::Auto => crowded,
                FleshCalc::Exact => false,
                FleshCalc::Learned => true,
            };
        if learned != held.flesh.aide().is_some() {
            held.flesh.aid(skin, network().filter(|_| learned));
            let changed = learned == held.flesh.aide().is_some();
            held.still &= !changed;
        }
        calm &= held.still;
        if held.still && seen_alike {
            continue;
        }
        held.muscles = Effort::of(world, slot.entity);
        let zones = detail.zones_mut(system);
        for (i, zone) in held.zones.iter().enumerate() {
            let Some((center, radius)) = held.flesh.ball(&held.skin, i, pose) else {
                continue;
            };
            let at = scene.origin + instance.transform.transform_point3(center).as_dvec3();
            let seen = eyes.iter().map(|e| e.pixels(at, radius, SQUASH));
            zones.set(
                *zone,
                Need {
                    error: seen.fold(0.0, f32::max),
                    // Une nappe endormie garde sa forme sans rien coûter.
                    work: if held.flesh.awake(i) { 1.0 } else { 0.02 },
                },
            );
        }
    }
    let zones = detail.zones_mut(system);
    let free = &mut store.free;
    store.bodies.retain(|_, held| {
        let keep = held.unseen < FORGET;
        if !keep {
            free.extend(held.study.take().map(|s| s.model()));
            held.zones.iter().for_each(|z| zones.remove(*z));
        }
        keep
    });
    detail.spent(system, store.spent);
    store.waited.0 += 1;
    store.waited.1 += dt;
    if calm && store.waited.0 < PLAN_TURN {
        return;
    }
    detail.plan_system(system, std::mem::take(&mut store.waited).1);
    let zones = detail.zones(system);
    for held in store.bodies.values_mut().filter(|h| h.unseen == 0.0) {
        for (i, zone) in held.zones.iter().enumerate() {
            let level = held.flesh.wanted(i, usize::from(zones.level(*zone)));
            if held.flesh.detail(i) != level {
                held.flesh.set_detail(&held.skin, i, level);
                held.still = false;
                held.rest = None;
            }
        }
    }
}

impl FleshFrame {
    /// Cellules au format du shader (`Frame3d::flesh`).
    pub(crate) fn cells(&self) -> &[Mat4] {
        &self.laid.cells
    }

    /// Avance la chair de `dt` secondes jusqu'aux places de `lists` (une liste d'objets par vue,
    /// mesurée depuis `origin`) et range les cellules à dessiner. `fresh` : image isolée, où la
    /// chair doit déjà être tassée.
    pub(crate) fn advance(
        &mut self,
        lists: &mut [&mut Vec<ModelInstance>],
        palette: &[Mat4],
        origin: DVec3,
        dt: f32,
        fresh: bool,
    ) {
        for list in lists.iter_mut() {
            list.truncate(list.len() - self.added.min(list.len()));
        }
        self.added = 0;
        let Some(store) = self.store.as_ref().filter(|_| !self.slots.is_empty()) else {
            self.laid = Arc::default();
            return;
        };
        let Some(list) = lists.first() else { return };
        let start = Instant::now();
        let mut store = open(store);
        let roots: HashMap<Entity, (Mat4, [u32; 2])> = self
            .slots
            .iter()
            .filter_map(|s| Some((s.entity, (list.get(s.pieces[0])?.transform, s.joints))))
            .collect();
        let mut moving: Vec<(&mut Held, Mat4, &[Mat4])> = store
            .bodies
            .iter_mut()
            .filter_map(|(entity, held)| {
                let (transform, joints) = roots.get(entity)?;
                let root = from_anchor(transform, origin, held.anchor);
                let pose = pose(palette, *joints);
                held.still &= held.rest.as_ref().is_some_and(|r| r.holds(&root, pose));
                (fresh || !held.still).then_some((held, root, pose))
            })
            .collect();
        let work = |(held, root, pose): &mut (&mut Held, Mat4, &[Mat4])| {
            if fresh && let Some(flesh) = held.gauged.take() {
                let aide = held.flesh.aide().cloned();
                held.flesh = flesh;
                held.flesh.aid(&held.skin, aide);
            } else if fresh {
                for _ in 0..SETTLE {
                    held.step(root, pose, 1.0 / 60.0);
                }
            } else {
                held.step(root, pose, dt.min(LONGEST));
            }
            held.shown.update(&held.flesh, pose);
            // Les corps immobiles ne sont pas tous revérifiés à la même image.
            held.settle(root, pose, held.shown.key as u8 % REST_TURN);
            if let Some(study) = &mut held.study {
                study.follow(&held.flesh, &held.skin, pose);
            }
        };
        // Réveiller les autres cœurs coûte plus que faire avancer des corps au repos.
        let cells: usize = moving.iter().map(|(h, _, _)| h.flesh.cells()).sum();
        if fresh || cells > ALONE {
            moving.par_iter_mut().for_each(work);
        } else {
            moving.iter_mut().for_each(work);
        }
        self.laid = Arc::default();
        let mut page = store.past.pop_front().unwrap_or_default();
        if Arc::get_mut(&mut page).is_none() {
            // Une image pas encore finie s'en sert : une page de plus.
            store.past.push_front(std::mem::take(&mut page));
        }
        let Laid { cells, owners } = Arc::make_mut(&mut page);
        let mut end = 0;
        // Tant que tout ce qui précède a gardé sa taille, chacun est resté à sa place.
        let mut kept = true;
        let mut laid = Vec::with_capacity(self.slots.len());
        for slot in &self.slots {
            let Some(held) = store.bodies.get(&slot.entity) else {
                continue;
            };
            let studied = held.view != StudyView::Skin;
            let flesh = (studied || held.flesh.shows()).then(|| {
                let start = end;
                let same = owners.get(laid.len());
                if held.shown.cells.is_empty() {
                    // Rien ne dépasse, mais la vue d'étude a besoin des repères.
                    cells.truncate(start);
                    held.flesh.pack(cells);
                    end = cells.len();
                    kept = false;
                    laid.push((0, end - start));
                } else {
                    let own = &held.shown.cells;
                    end += own.len();
                    if cells.len() < end {
                        cells.resize(end, Mat4::ZERO);
                    }
                    // Un corps immobile laisse ses cellules où elles sont.
                    if !kept || same != Some(&(held.shown.key, own.len())) {
                        cells[start..end].copy_from_slice(own);
                    }
                    kept &= same.is_some_and(|(_, count)| *count == own.len());
                    laid.push((held.shown.key, own.len()));
                }
                FleshCells {
                    look: skin_look(held.view),
                    key: held.shown.key,
                    refined: if studied { 0 } else { held.shown.refined },
                    ..FleshCells::new(start as u32, (end - start) as u32)
                }
            });
            for list in lists.iter_mut() {
                for piece in &slot.pieces {
                    if let Some(instance) = list.get_mut(*piece) {
                        instance.flesh = flesh;
                    }
                }
            }
            if studied {
                self.added += add_study(lists, slot, held);
            }
        }
        cells.truncate(end);
        *owners = laid;
        self.laid = Arc::clone(&page);
        store.past.truncate(PAGES - 1);
        store.past.push_back(page);
        store.spent = start.elapsed().as_secs_f32() * 1e3;
    }

    /// Envoie les vues d'étude à la carte graphique. À appeler après [`Self::advance`].
    pub(crate) fn upload(
        &self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
    ) -> Result<(), RenderError> {
        let Some(store) = self.store.as_ref().filter(|_| self.added > 0) else {
            return Ok(());
        };
        let mut store = open(store);
        let studies = store.bodies.values_mut().filter_map(|h| h.study.as_mut());
        studies
            .into_iter()
            .try_for_each(|s| s.upload(gpu, renderer))
    }

    /// Objets de `list` sans ceux que les vues d'étude ont ajoutés.
    pub(crate) fn own<'a>(&self, list: &'a [ModelInstance]) -> &'a [ModelInstance] {
        &list[..list.len().saturating_sub(self.added)]
    }
}

/// Ajoute à chaque liste les formes et la peau de la vue d'étude de `held`. Renvoie leur nombre.
fn add_study(lists: &mut [&mut Vec<ModelInstance>], slot: &Slot, held: &Held) -> usize {
    let mut added = 0;
    for list in lists.iter_mut() {
        let before = list.len();
        let pieces = slot.pieces.iter().filter_map(|i| list.get(*i));
        let mut extra: Vec<ModelInstance> =
            pieces.filter_map(|p| skin_piece(held.view, p)).collect();
        if let (Some(study), Some(piece)) = (&held.study, list.get(slot.pieces[0])) {
            extra.push(ModelInstance::new(study.model(), piece.transform));
        }
        list.extend(extra);
        added = list.len() - before;
    }
    added
}
