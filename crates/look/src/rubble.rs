//! Affichage des objets brisés et des corps mous (phase 119).
//!
//! Les morceaux encore en place forment un seul modèle, dans le repère de l'objet entier ; un
//! morceau détaché a le sien. Un modèle qui ne sert plus prête son emplacement au suivant : la
//! mémoire ne grandit pas à chaque cassure. Les poses, connues à chaque tick, sont interpolées.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use glam::{DVec3, Mat4, Quat, Vec3};
use se_destruction::geometry::{Convex, OUTER};
use se_destruction::lab::TestBench;
use se_destruction::rebar::{Rod, rods};
use se_destruction::{
    Breakable, CrackLook, Cut, Fissures, LooseShard, Pattern, Rubble, RubbleShards, SmoothMotion,
    SoftBody, SoftMesh, SoftShape, pattern_of, strokes,
};
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_ecs::{Material3d, Model3d, Transform3d, local_origin};
use se_physics::{Collider3d, ColliderShape3d};
use se_render::{
    GpuContext, InstanceList, MaterialData, MeshData, ModelData, ModelId, ModelInstance,
    RenderError, Renderer3d, Vertex3d,
};

use crate::bench::{BenchView, Wanted, paints};
use crate::cracks::{
    PILES, crack_material, crumb_material, dice_images, dice_material, foot, pile, push_stroke,
    seams,
};

type Result<T> = std::result::Result<T, RenderError>;

/// Image en préparation, où s'ajoutent les morceaux.
pub struct RubbleScene<'a> {
    /// Point du monde d'où l'image est mesurée.
    pub origin: DVec3,
    /// Modèles à dessiner.
    pub instances: &'a mut InstanceList,
    /// Entité de chaque modèle (même ordre que `instances`).
    pub entities: &'a mut Vec<Entity>,
    /// Shaders de matériau demandés : indice dans `instances`, chemin.
    pub shader_requests: &'a mut Vec<(usize, String)>,
}

/// Au-delà de cet écart entre deux ticks (m), pas d'interpolation : l'objet a été déplacé.
const JUMP: f32 = 4.0;

/// Pose d'un morceau à un tick.
type Pose = (Vec3, Quat);

struct BrokenView {
    rubble: Rubble,
    pattern: Arc<Pattern>,
    /// Morceaux dessinés par le modèle commun, et ce modèle (`None` : plus aucun).
    held: Vec<bool>,
    still: Option<ModelId>,
    /// Modèle de chaque morceau déjà détaché.
    loose: BTreeMap<u16, ModelId>,
    /// Armatures de chaque morceau (vide sans acier), leur modèle commun et ceux des détachés.
    rods: Vec<Vec<Rod>>,
    still_rods: Option<ModelId>,
    loose_rods: BTreeMap<u16, ModelId>,
    /// Fissures autour de ce qui est parti.
    seams: Option<ModelId>,
    /// Verre trempé : tas de dés prêts, morceaux déjà égrenés et vitesse la plus forte de chacun.
    piles: Vec<ModelId>,
    crumbled: HashMap<u16, f32>,
    /// Deux derniers états connus et le tick du second.
    before: HashMap<u16, Pose>,
    now: HashMap<u16, Pose>,
    tick: u64,
}

struct SoftView {
    body: SoftBody,
    scale: Vec3,
    mesh: SoftMesh,
    skin: SkinMesh,
    model: ModelId,
    before: Vec<Vec3>,
    now: Vec<Vec3>,
    shown: Vec<Vec3>,
    /// La peau de `shown` reste à faire, puis à envoyer.
    moved: bool,
    vertices: Vec<Vertex3d>,
    bounds: (Vec3, Vec3),
    tick: u64,
}

impl SoftView {
    /// Refait la peau pour les points montrés, et la boîte qui la contient.
    fn follow(&mut self) {
        self.skin.vertices(&self.shown, &mut self.vertices);
        let start = (Vec3::MAX, Vec3::MIN);
        self.bounds = self.vertices.iter().fold(start, |(lo, hi), v| {
            let p = Vec3::from(v.position);
            (lo.min(p), hi.max(p))
        });
    }
}

struct WholeView {
    collider: Collider3d,
    model: ModelId,
}

struct CrackView {
    state: Fissures,
    half: Vec3,
    model: ModelId,
}

/// Modèles 3D des objets brisés et mous d'un moteur de rendu.
#[derive(Default)]
pub struct RubbleViews {
    broken: HashMap<Entity, BrokenView>,
    softs: HashMap<Entity, SoftView>,
    whole: HashMap<Entity, WholeView>,
    cracks: HashMap<Entity, CrackView>,
    benches: HashMap<Entity, BenchView>,
    /// Modèle qui garde les images d'un verre trempé, par finesse des dés : fait à la première
    /// vitre brisée, prêté à toutes.
    dice: HashMap<u16, ModelId>,
    /// Modèle qui garde le matériau ordinaire, prêté à tous les autres : un mur brisé en fait
    /// des dizaines à la même image.
    plain: Option<ModelId>,
    /// Emplacements à réutiliser.
    free: Vec<ModelId>,
}

fn model_data(vertices: Vec<Vertex3d>, indices: Vec<u32>) -> ModelData {
    ModelData {
        notes: Vec::new(),
        lods: Vec::new(),
        origin: "morceaux".to_owned(),
        meshes: vec![MeshData {
            name: "morceaux".to_owned(),
            vertices,
            indices,
            material: 0,
            skin: Vec::new(),
            morph_targets: Vec::new(),
            detail: Vec::new(),
        }],
        materials: vec![MaterialData::default()],
        images: Vec::new(),
        skeleton: se_render::Skeleton::default(),
    }
}

/// Triangle minuscule, jamais dessiné : le modèle qui prête ses matériaux aux autres.
fn speck() -> ModelData {
    let corner = |x: f32, z: f32| Vertex3d {
        position: [x, 0.0, z],
        normal: [0.0, 1.0, 0.0],
        uv: [x, z],
    };
    let vertices = vec![corner(0.0, 0.0), corner(0.0, 1e-3), corner(1e-3, 0.0)];
    model_data(vertices, vec![0, 1, 2])
}

/// Facettes d'un polyèdre placé en `center`, texture à un mètre par répétition. `round` : forme
/// de l'objet entier et son centre, pour que la surface d'un vase reste lisse et que ses
/// cassures soient nettes.
fn push_convex(
    (vertices, indices): (&mut Vec<Vertex3d>, &mut Vec<u32>),
    shape: &Convex,
    center: Vec3,
    (round, middle): (&ColliderShape3d, Vec3),
) {
    for face in &shape.faces {
        let normal = face.normal().normalize_or_zero();
        if normal == Vec3::ZERO {
            continue;
        }
        let side = normal.any_orthonormal_vector();
        let up = normal.cross(side);
        let first = vertices.len() as u32;
        for p in &face.points {
            let p = *p + center;
            let smooth = radial(round, p - middle)
                .filter(|n| n.dot(normal).abs() > 0.8)
                .map_or(normal, |n| n * n.dot(normal).signum());
            vertices.push(Vertex3d {
                position: p.to_array(),
                normal: smooth.to_array(),
                uv: [p.dot(side), p.dot(up)],
            });
        }
        for i in 1..(face.points.len() as u32).saturating_sub(1) {
            indices.extend([first, first + i, first + i + 1]);
        }
    }
}

/// Barre d'acier : un tube à six pans le long de sa ligne.
fn push_rod((vertices, indices): (&mut Vec<Vertex3d>, &mut Vec<u32>), rod: &Rod, offset: Vec3) {
    const SIDES: u32 = 6;
    let first = vertices.len() as u32;
    let mut length = 0.0;
    let mut side = Vec3::ZERO;
    for (k, p) in rod.path.iter().enumerate() {
        let before = rod.path[k.saturating_sub(1)];
        let after = rod.path[(k + 1).min(rod.path.len() - 1)];
        let way = (after - before).normalize_or(Vec3::Y);
        // Le même repère d'un point à l'autre : le tube ne se vrille pas.
        side = (side - way * side.dot(way))
            .try_normalize()
            .unwrap_or_else(|| way.any_orthonormal_vector());
        let up = way.cross(side);
        length += p.distance(before);
        for s in 0..=SIDES {
            let turn = s as f32 / SIDES as f32;
            let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
            let normal = side * cos + up * sin;
            vertices.push(Vertex3d {
                position: (*p + offset + normal * rod.radius).to_array(),
                normal: normal.to_array(),
                uv: [turn * 0.1, length],
            });
        }
    }
    let ring = SIDES + 1;
    for k in 0..(rod.path.len() as u32).saturating_sub(1) {
        for s in 0..SIDES {
            let a = first + k * ring + s;
            indices.extend([a, a + 1, a + ring, a + 1, a + ring + 1, a + ring]);
        }
    }
}

/// Normale du côté rond d'une forme au point `p` ; `None` si elle n'en a pas.
fn radial(shape: &ColliderShape3d, p: Vec3) -> Option<Vec3> {
    match shape {
        ColliderShape3d::Sphere { .. } => p.try_normalize(),
        ColliderShape3d::Capsule { half_height, .. } => {
            (p - Vec3::Y * p.y.clamp(-half_height, *half_height)).try_normalize()
        }
        // Les deux disques restent plats : leur normale est loin de celle-ci.
        ColliderShape3d::Cylinder { .. } => Vec3::new(p.x, 0.0, p.z).try_normalize(),
        _ => None,
    }
}

/// Poses des morceaux détachés, il y a `ago` secondes (0 : maintenant).
fn poses(shards: &RubbleShards, ago: f32) -> HashMap<u16, Pose> {
    let pose = |s: &LooseShard| {
        let turn = Quat::from_scaled_axis(s.spin * -ago) * Quat::from_array(s.rotation);
        (s.shard, (s.position - s.velocity * ago, turn))
    };
    shards.loose.iter().map(pose).collect()
}

/// Instant d'une image : part du tick écoulée, tick, durée d'un tick (s).
#[derive(Clone, Copy)]
struct Moment {
    alpha: f32,
    tick: u64,
    step: f32,
}

/// Aspect d'un verre trempé en morceaux.
struct Dice {
    like: ModelId,
    material: MaterialData,
    /// Dés d'un tas, leur côté et leur épaisseur (m).
    heap: (usize, f32, f32),
}

impl RubbleViews {
    /// Envoie un modèle au matériau ordinaire, celui de [`model_data`].
    fn upload(
        &mut self,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        data: &ModelData,
    ) -> Result<ModelId> {
        let like = self.plain((gpu, three))?;
        let slot = self.free.pop();
        three.load_dynamic_model_like(gpu, data, slot, like)
    }

    /// Modèle qui prête ses matériaux aux autres.
    fn plain(&mut self, (gpu, three): (&GpuContext, &mut Renderer3d)) -> Result<ModelId> {
        Ok(match self.plain {
            Some(model) => model,
            None => {
                let model = three.load_dynamic_model(gpu, &speck(), None)?;
                *self.plain.insert(model)
            }
        })
    }

    /// Oublie ce qui n'existe plus et rend les emplacements.
    fn clean(&mut self, world: &World) {
        let free = &mut self.free;
        self.broken.retain(|e, view| {
            let keep = world.get::<Rubble>(*e) == Some(&view.rubble);
            if !keep {
                free.extend(view.still.take());
                free.extend(std::mem::take(&mut view.loose).into_values());
                free.extend(view.still_rods.take());
                free.extend(std::mem::take(&mut view.loose_rods).into_values());
                free.extend(view.seams.take());
                free.append(&mut view.piles);
            }
            keep
        });
        self.cracks.retain(|e, view| {
            let keep = world.get::<Fissures>(*e).is_some();
            if !keep {
                free.push(view.model);
            }
            keep
        });
        self.benches.retain(|e, view| {
            let keep = world.get::<TestBench>(*e).is_some_and(|b| view.fits(b));
            if !keep {
                free.append(&mut view.fixed);
                free.extend(view.moving.iter_mut().filter_map(Option::take));
            }
            keep
        });
        self.softs.retain(|e, view| {
            let scale = world.get::<Transform3d>(*e).map(|t| t.scale);
            let keep = world.get::<SoftBody>(*e) == Some(&view.body) && scale == Some(view.scale);
            if !keep {
                free.push(view.model);
            }
            keep
        });
        self.whole.retain(|e, view| {
            let keep = world.get::<Collider3d>(*e) == Some(&view.collider)
                && world.get::<Breakable>(*e).is_some()
                && world.get::<Model3d>(*e).is_none();
            if !keep {
                free.push(view.model);
            }
            keep
        });
    }

    /// Dessine les fissures d'un objet encore entier. Leur modèle n'est refait que quand elles
    /// s'allongent.
    fn show_cracks(
        &mut self,
        scene: &mut RubbleScene<'_>,
        (world, entity): (&World, Entity),
        (gpu, three): (&GpuContext, &mut Renderer3d),
        place: Transform3d,
    ) -> Result<()> {
        let (Some(state), Some(collider)) = (
            world.get::<Fissures>(entity),
            world.get::<Collider3d>(entity),
        ) else {
            return Ok(());
        };
        if state.cracks.is_empty() || !matches!(collider.shape, ColliderShape3d::Box { .. }) {
            return Ok(());
        }
        let half = collider.shape.scaled(place.scale).half_size();
        let model = match self.cracks.get(&entity) {
            Some(v) if v.state.cracks == state.cracks && v.half == half => v.model,
            old => {
                self.free.extend(old.map(|v| v.model));
                self.cracks.remove(&entity);
                let clean = state.texture == CrackLook::Clean;
                let (mut v, mut i) = (Vec::new(), Vec::new());
                for crack in &state.cracks {
                    for stroke in strokes(crack, half, state.texture) {
                        push_stroke((&mut v, &mut i), &stroke, Vec3::ZERO, clean);
                    }
                }
                if i.is_empty() {
                    return Ok(());
                }
                let model = self.upload((gpu, three), &model_data(v, i))?;
                let state = state.clone();
                self.cracks.insert(entity, CrackView { state, half, model });
                model
            }
        };
        let turn = place.quat();
        let at = place.seen_from(scene.origin).translation + turn * (collider.offset * place.scale);
        Look::crack(state.texture).push(
            scene,
            entity,
            model,
            Mat4::from_rotation_translation(turn, at),
        );
        Ok(())
    }

    /// Ajoute à la scène les objets brisés, les corps mous, et les objets cassables sans modèle.
    ///
    /// # Errors
    /// Géométrie refusée par le GPU.
    pub fn extract(
        &mut self,
        scene: &mut RubbleScene<'_>,
        world: &mut World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        alpha: f32,
    ) -> Result<()> {
        let mut found = world.query_filtered::<Entity, se_ecs::query::Or<(
            With<Rubble>,
            With<SoftBody>,
            With<Breakable>,
            With<Fissures>,
            With<TestBench>,
        )>>();
        let mut entities: Vec<Entity> = found.iter(world).collect();
        if entities.is_empty() && self.is_empty() {
            return Ok(());
        }
        entities.sort_unstable_by_key(|e| e.index_u32());
        self.clean(world);
        // Un client reçoit des poses déjà lissées à chaque image.
        let alpha = if world.contains_resource::<SmoothMotion>() {
            1.0
        } else {
            alpha.clamp(0.0, 1.0)
        };
        let now = Moment {
            alpha,
            tick: world.get_resource::<se_core::Tick>().map_or(0, |t| t.0),
            step: world
                .get_resource::<se_core::FixedStep>()
                .map_or(0.05, |s| s.0),
        };
        // Une casse fait des dizaines de modèles à la même image : ils partent ensemble.
        three.open_parcel();
        let shown = self.show_all(scene, world, (gpu, three), &entities, now);
        three.send_parcel(gpu);
        shown
    }

    fn show_all(
        &mut self,
        scene: &mut RubbleScene<'_>,
        world: &World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        entities: &[Entity],
        now: Moment,
    ) -> Result<()> {
        let alpha = now.alpha;
        for &entity in entities {
            let place = world
                .get::<Transform3d>(entity)
                .copied()
                .unwrap_or_default();
            // Les morceaux et les points sont mesurés depuis ce point du monde.
            let local = local_origin(place.position());
            let shift = (local - scene.origin).as_vec3();
            let look = Look::of(world, entity);
            if world.get::<Fissures>(entity).is_some() {
                let place = world
                    .get::<se_core::PreviousTransform3d>(entity)
                    .map_or(place, |p| p.0.lerp(&place, alpha));
                self.show_cracks(scene, (world, entity), (gpu, three), place)?;
            }
            if let Some(bench) = world.get::<TestBench>(entity) {
                self.show_bench(scene, (world, entity, bench), (gpu, three), place)?;
                if world.get::<Rubble>(entity).is_none() {
                    continue;
                }
            }
            if world.get::<Rubble>(entity).is_some() {
                let place = (place.seen_from(local), shift);
                self.show_broken(scene, world, (gpu, three), (entity, place), now, &look)?;
            } else if world.get::<SoftBody>(entity).is_some() {
                let place = (place.seen_from(local), shift);
                self.show_soft(scene, world, (gpu, three), (entity, place), now, &look)?;
            } else if world.get::<Model3d>(entity).is_none()
                && let Some(collider) = world.get::<Collider3d>(entity).cloned()
            {
                let place = world
                    .get::<se_core::PreviousTransform3d>(entity)
                    .map_or(place, |p| p.0.lerp(&place, alpha));
                let model = match self.whole.get(&entity) {
                    Some(view) => view.model,
                    None => {
                        let (mut v, mut i) = (Vec::new(), Vec::new());
                        // Une barre pliée est faite de plusieurs solides.
                        for part in Convex::parts_of(&collider.shape) {
                            push_convex(
                                (&mut v, &mut i),
                                &part,
                                collider.offset,
                                (&collider.shape, collider.offset),
                            );
                        }
                        let model = self.upload((gpu, three), &model_data(v, i))?;
                        self.whole.insert(entity, WholeView { collider, model });
                        model
                    }
                };
                look.push(scene, entity, model, place.seen_from(scene.origin).matrix());
            }
        }
        self.follow_softs(gpu, three)
    }

    /// Refait ensemble, sur tous les cœurs, les peaux qui ont bougé, puis les envoie.
    fn follow_softs(&mut self, gpu: &GpuContext, three: &mut Renderer3d) -> Result<()> {
        let views = self.softs.values_mut();
        let mut moved: Vec<&mut SoftView> = views.filter(|v| v.moved).collect();
        se_core::par_for_each_mut(&mut moved, 1, |_, view| view.follow());
        for view in moved {
            three.update_mesh_vertices(gpu, view.model, 0, &view.vertices)?;
            three.set_model_bounds(view.model, view.bounds);
            view.moved = false;
        }
        Ok(())
    }

    fn is_empty(&self) -> bool {
        self.broken.is_empty()
            && self.softs.is_empty()
            && self.whole.is_empty()
            && self.cracks.is_empty()
            && self.benches.is_empty()
    }

    /// Dessine une machine d'essai. Son bâti n'est construit qu'une fois ; l'éprouvette et la
    /// courbe ne sont refaites que quand l'essai avance.
    fn show_bench(
        &mut self,
        scene: &mut RubbleScene<'_>,
        (world, entity, bench): (&World, Entity, &TestBench),
        (gpu, three): (&GpuContext, &mut Renderer3d),
        place: Transform3d,
    ) -> Result<()> {
        let mut view = match self.benches.remove(&entity) {
            Some(view) => view,
            None => {
                let Some(mut view) = BenchView::new(world, bench) else {
                    return Ok(());
                };
                let [frame, steel, ink, known] = view.still();
                for (v, i) in [frame, steel, view.head(), ink, known] {
                    if !i.is_empty() {
                        let model = self.upload((gpu, three), &model_data(v, i))?;
                        view.fixed.push(model);
                    }
                }
                view
            }
        };
        let smooth = world.contains_resource::<SmoothMotion>();
        let whole = world.get::<Rubble>(entity).is_none();
        if let Wanted::Moving(parts) = view.follow(bench.progress, smooth, whole) {
            for (slot, (v, i)) in view.moving.iter_mut().zip(parts) {
                self.free.extend(slot.take());
                if !i.is_empty() {
                    *slot = Some(self.upload((gpu, three), &model_data(v, i))?);
                }
            }
        }
        let at = place.seen_from(scene.origin).matrix();
        let head = at * Mat4::from_translation(Vec3::Y * view.contact());
        let [frame, steel, ink, known, line] = paints().map(|material| Look {
            material: Some(material),
            tint: [1.0; 4],
        });
        // Même ordre que l'envoi ci-dessus ; le trait de la mesure peut manquer.
        let still = [
            (&frame, at),
            (&steel, at),
            (&steel, head),
            (&ink, at),
            (&known, at),
        ];
        for (model, (look, at)) in view.fixed.iter().zip(still) {
            look.push(scene, entity, *model, at);
        }
        let [specimen, cracks, trace] = view.moving;
        if let Some(model) = specimen {
            Look::of(world, entity).push(scene, entity, model, at);
        }
        if let Some(model) = cracks {
            Look::crack(view.crack_look()).push(scene, entity, model, at);
        }
        if let Some(model) = trace {
            line.push(scene, entity, model, at);
        }
        self.benches.insert(entity, view);
        Ok(())
    }

    fn show_broken(
        &mut self,
        scene: &mut RubbleScene<'_>,
        world: &World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        (entity, (place, shift)): (Entity, (Transform3d, Vec3)),
        Moment { alpha, tick, step }: Moment,
        look: &Look,
    ) -> Result<()> {
        let none = RubbleShards::default();
        let shards = world.get::<RubbleShards>(entity).unwrap_or(&none);
        let Some(rubble) = world.get::<Rubble>(entity) else {
            return Ok(());
        };
        let round = (&rubble.shape, rubble.offset);
        let mut view = self.broken.remove(&entity).unwrap_or_else(|| {
            let pattern = pattern_of(world, entity, rubble);
            BrokenView {
                rubble: rubble.clone(),
                held: vec![false; pattern.shards.len()],
                rods: rods(rubble, &pattern),
                still_rods: None,
                loose_rods: BTreeMap::new(),
                seams: None,
                piles: Vec::new(),
                crumbled: HashMap::new(),
                pattern,
                still: None,
                loose: BTreeMap::new(),
                before: HashMap::new(),
                now: HashMap::new(),
                tick: u64::MAX,
            }
        });
        if tick != view.tick || alpha >= 1.0 {
            view.before = std::mem::replace(&mut view.now, poses(shards, 0.0));
            if tick != view.tick.wrapping_add(1) {
                // Des ticks sans image : l'état précédent se déduit des vitesses.
                view.before = poses(shards, step);
            }
            view.tick = tick;
        }
        let held: Vec<bool> = (0..view.pattern.shards.len())
            .map(|i| shards.held(i))
            .collect();
        if held != view.held {
            view.held = held;
            self.free.extend(view.still.take());
            let (mut v, mut i) = (Vec::new(), Vec::new());
            for (shard, _) in view
                .pattern
                .shards
                .iter()
                .zip(&view.held)
                .filter(|(_, h)| **h)
            {
                push_convex(
                    (&mut v, &mut i),
                    &shard.shape,
                    rubble.offset + shard.center,
                    round,
                );
            }
            if !i.is_empty() {
                view.still = Some(self.upload((gpu, three), &model_data(v, i))?);
            }
            self.free.extend(view.still_rods.take());
            let (mut v, mut i) = (Vec::new(), Vec::new());
            let kept = view.rods.iter().zip(&view.held).filter(|(_, h)| **h);
            for rod in kept.flat_map(|(rods, _)| rods) {
                push_rod((&mut v, &mut i), rod, rubble.offset);
            }
            if !i.is_empty() {
                view.still_rods = Some(self.upload((gpu, three), &model_data(v, i))?);
            }
            self.free.extend(view.seams.take());
            let clean = matches!(rubble.cut, Cut::Radial);
            let (mut v, mut i) = (Vec::new(), Vec::new());
            for stroke in seams(&view.pattern, &view.held, clean) {
                push_stroke((&mut v, &mut i), &stroke, rubble.offset, clean);
            }
            if !i.is_empty() {
                view.seams = Some(self.upload((gpu, three), &model_data(v, i))?);
            }
            for i in &shards.gone {
                self.free.extend(view.loose.remove(i));
                self.free.extend(view.loose_rods.remove(i));
            }
        }
        let turn = place.quat();
        if let Some(model) = view.still {
            let at = Mat4::from_rotation_translation(turn, place.translation + shift);
            look.push(scene, entity, model, at);
        }
        let steel = Look::rebar();
        if let Some(model) = view.still_rods {
            let at = Mat4::from_rotation_translation(turn, place.translation + shift);
            steel.push(scene, entity, model, at);
        }
        if let Some(model) = view.seams {
            let at = Mat4::from_rotation_translation(turn, place.translation + shift);
            let look = match rubble.cut {
                Cut::Radial => CrackLook::Clean,
                Cut::Splinters => CrackLook::Fibrous,
                _ => CrackLook::Rough,
            };
            Look::crack(look).push(scene, entity, model, at);
        }
        let dice = self.dice_of(&view, (gpu, three))?;
        if let (Some(dice), true) = (&dice, view.piles.is_empty()) {
            for k in 0..PILES as u32 {
                let (mut v, mut i) = (Vec::new(), Vec::new());
                pile((&mut v, &mut i), dice.heap, k);
                let mut data = model_data(v, i);
                data.materials = vec![crumb_material()];
                let slot = self.free.pop();
                view.piles.push(three.load_dynamic_model(gpu, &data, slot)?);
            }
        }
        for s in &shards.loose {
            let Some(shard) = view.pattern.shards.get(usize::from(s.shard)) else {
                continue;
            };
            // Dans le repère de l'objet entier : un veinage continue d'un morceau à l'autre.
            let seat = rubble.offset + shard.center;
            let model = match view.loose.get(&s.shard) {
                Some(model) => *model,
                None => {
                    let (mut v, mut i) = (Vec::new(), Vec::new());
                    if dice.is_some() {
                        // Vu de près, le bord d'un paquet n'est qu'une rangée de dés de plus.
                        let mut skin = shard.shape.clone();
                        skin.faces.retain(|f| f.tag >= OUTER);
                        push_convex((&mut v, &mut i), &skin, seat, round);
                    } else {
                        push_convex((&mut v, &mut i), &shard.shape, seat, round);
                    }
                    if i.is_empty() {
                        continue;
                    }
                    let mut data = model_data(v, i);
                    let model = if let Some(dice) = &dice {
                        data.materials = vec![dice.material.clone()];
                        let slot = self.free.pop();
                        three.load_shard_model(gpu, &data, slot, dice.like)?
                    } else {
                        let like = self.plain((gpu, three))?;
                        three.load_shard_model(gpu, &data, self.free.pop(), like)?
                    };
                    view.loose.insert(s.shard, model);
                    model
                }
            };
            let (p, q) = view
                .now
                .get(&s.shard)
                .copied()
                .unwrap_or((s.position, Quat::from_array(s.rotation)));
            // Avant de se détacher, il était à sa place.
            let (a, b) = view
                .before
                .get(&s.shard)
                .copied()
                .unwrap_or((place.translation + turn * seat, turn));
            let (p, q) = if a.distance(p) < JUMP {
                (a.lerp(p, alpha), b.slerp(q, alpha))
            } else {
                (p, q)
            };
            let at = Mat4::from_rotation_translation(q, p + shift) * Mat4::from_translation(-seat);
            if dice.is_some() {
                // Un paquet de dés s'égrène quand il touche quelque chose.
                let speed = s.velocity.length();
                let fastest = view.crumbled.entry(s.shard).or_insert(0.0);
                *fastest = if s.resting || speed < 0.6 * *fastest && *fastest > 1.0 {
                    f32::MAX
                } else {
                    fastest.max(speed)
                };
                if *fastest == f32::MAX {
                    let index = usize::from(s.shard);
                    let low = p + shift - Vec3::Y * foot(&shard.shape, q);
                    let spin = Quat::from_rotation_y(index as f32 * 2.4);
                    let at = Mat4::from_rotation_translation(spin, low);
                    if let Some(heap) = view.piles.get(index % PILES) {
                        Look::plain().push(scene, entity, *heap, at);
                    }
                } else {
                    Look::plain().push(scene, entity, model, at);
                }
                continue;
            }
            look.push(scene, entity, model, at);
            let bars = view.rods.get(usize::from(s.shard));
            let bars = bars.map_or(&[][..], Vec::as_slice);
            if bars.is_empty() {
                continue;
            }
            let model = match view.loose_rods.get(&s.shard) {
                Some(model) => *model,
                None => {
                    let (mut v, mut i) = (Vec::new(), Vec::new());
                    for rod in bars {
                        push_rod((&mut v, &mut i), rod, rubble.offset);
                    }
                    let model = self.upload((gpu, three), &model_data(v, i))?;
                    view.loose_rods.insert(s.shard, model);
                    model
                }
            };
            steel.push(scene, entity, model, at);
        }
        self.broken.insert(entity, view);
        Ok(())
    }

    /// Aspect d'une vitre trempée brisée ; `None` pour toute autre matière.
    fn dice_of(
        &mut self,
        view: &BrokenView,
        (gpu, three): (&GpuContext, &mut Renderer3d),
    ) -> Result<Option<Dice>> {
        let Cut::Dice(count) = view.rubble.cut else {
            return Ok(None);
        };
        let material = dice_material(count);
        let like = match self.dice.get(&count) {
            Some(model) => *model,
            None => {
                let mut data = speck();
                data.materials = vec![material.clone()];
                data.images = dice_images()?.to_vec();
                let model = three.load_dynamic_model(gpu, &data, None)?;
                self.dice.insert(count, model);
                model
            }
        };
        let side = 0.05 / f32::from(count.max(1)).sqrt();
        let thick = 2.0 * view.pattern.half.min_element();
        let n = view.pattern.shards.len().max(1) as f32;
        let area = 8.0 * view.pattern.half.element_product() / thick.max(1e-4) / n;
        let each = (area / (side * side)).round().clamp(1.0, 400.0) as usize;
        Ok(Some(Dice {
            like,
            material,
            heap: (each, side, thick),
        }))
    }

    fn show_soft(
        &mut self,
        scene: &mut RubbleScene<'_>,
        world: &World,
        (gpu, three): (&GpuContext, &mut Renderer3d),
        (entity, (place, shift)): (Entity, (Transform3d, Vec3)),
        Moment { alpha, tick, step }: Moment,
        look: &Look,
    ) -> Result<()> {
        let Some(body) = world.get::<SoftBody>(entity) else {
            return Ok(());
        };
        let mut view = match self.softs.remove(&entity) {
            Some(view) => view,
            None => {
                let mesh = SoftMesh::new(body, place.scale);
                let skin = SkinMesh::new(&mesh);
                let rest = mesh.points.clone();
                let mut vertices = Vec::new();
                skin.vertices(&rest, &mut vertices);
                let data = model_data(vertices, skin.indices());
                SoftView {
                    model: self.upload((gpu, three), &data)?,
                    body: body.clone(),
                    scale: place.scale,
                    mesh,
                    skin,
                    before: Vec::new(),
                    now: Vec::new(),
                    shown: rest,
                    moved: false,
                    vertices: Vec::new(),
                    bounds: (Vec3::ZERO, Vec3::ZERO),
                    tick: u64::MAX,
                }
            }
        };
        if tick != view.tick || alpha >= 1.0 {
            let shape = world.get::<SoftShape>(entity);
            let points = match shape {
                Some(s) if s.points.len() == view.mesh.points.len() => s.points.clone(),
                // Pas encore simulé : au repos, à sa place.
                _ => {
                    let turn = place.quat();
                    let at = |p: &Vec3| place.translation + turn * *p;
                    view.mesh.points.iter().map(at).collect()
                }
            };
            view.before = std::mem::replace(&mut view.now, points);
            if tick != view.tick.wrapping_add(1) {
                view.before = view.now.clone();
                let speeds = shape.map_or(&[][..], |s| &s.velocities);
                for (p, v) in view.before.iter_mut().zip(speeds) {
                    *p -= *v * step;
                }
            }
            view.tick = tick;
        }
        let smooth = view.before.len() == view.now.len()
            && view
                .before
                .first()
                .zip(view.now.first())
                .is_some_and(|(a, b)| a.distance(*b) < JUMP);
        let points: Vec<Vec3> = if smooth {
            let pairs = view.before.iter().zip(&view.now);
            pairs.map(|(a, b)| a.lerp(*b, alpha)).collect()
        } else {
            view.now.clone()
        };
        let center = points.iter().sum::<Vec3>() / points.len().max(1) as f32;
        let local: Vec<Vec3> = points.iter().map(|p| *p - center).collect();
        if local != view.shown {
            view.moved = true;
            view.shown = local;
        }
        look.push(
            scene,
            entity,
            view.model,
            Mat4::from_translation(center + shift),
        );
        self.softs.insert(entity, view);
        Ok(())
    }
}

/// Aspect d'un objet : sa matière, son shader, sa teinte.
struct Look {
    material: Option<Material3d>,
    tint: [f32; 4],
}

impl Look {
    fn of(world: &World, entity: Entity) -> Self {
        Self {
            material: world.get::<Material3d>(entity).cloned(),
            tint: world.get::<Rubble>(entity).map_or([1.0; 4], |r| r.tint),
        }
    }

    fn crack(look: CrackLook) -> Self {
        Self {
            material: Some(crack_material(look)),
            tint: [1.0; 4],
        }
    }

    /// La matière du modèle, telle quelle.
    fn plain() -> Self {
        Self {
            material: None,
            tint: [1.0; 4],
        }
    }

    /// Acier d'armature : piqué de rouille, mat.
    fn rebar() -> Self {
        Self {
            material: Some(Material3d {
                base_color: [0.16, 0.11, 0.085, 1.0],
                metallic: 0.7,
                roughness: 0.65,
                pattern: se_ecs::Pattern::Rust,
                pattern_color: [0.2, 0.075, 0.03],
                pattern_scale: 12.0,
                pattern_amount: 0.5,
                ..Material3d::default()
            }),
            tint: [1.0; 4],
        }
    }

    fn push(&self, scene: &mut RubbleScene<'_>, entity: Entity, model: ModelId, transform: Mat4) {
        if let Some(path) = self.material.as_ref().and_then(|m| m.shader.clone()) {
            scene.shader_requests.push((scene.instances.len(), path));
        }
        scene.instances.push(ModelInstance {
            tint: self.tint,
            material: self.material.as_ref().map(crate::material_override),
            ..ModelInstance::new(model, transform)
        });
        scene.entities.push(entity);
    }
}

/// Peau affichée d'un corps mou : ses facettes découpées et bombées selon les normales (Phong
/// tessellation, Boubekeur et Alexa 2008), pour qu'une boule reste ronde à peu de cellules.
struct SkinMesh {
    /// Coins : point du corps mou et groupe de facettes qui partagent sa normale.
    corners: Vec<[u32; 3]>,
    /// Point de chaque sommet lisse.
    owners: Vec<u32>,
    /// Coordonnées dans la facette des sommets ajoutés, et triangles qui les relient.
    weights: Vec<Vec3>,
    /// Ce que pèse chaque point de contrôle sur chaque sommet ajouté (six pour la position, trois
    /// pour la normale), en colonnes ; zéro au-delà du dernier.
    basis: Box<[[f32; MOST]; 9]>,
    cells: Vec<[u32; 3]>,
}

/// Triangles affichés au plus, à peu près.
const MAX_SKIN: usize = 6000;
/// Deux facettes plus inclinées que cela au repos gardent une arête vive (cosinus).
const SHARP: f32 = 0.6;
/// Facettes coupées au plus en ce nombre de parts par côté, et sommets que cela donne.
const MAX_CUTS: u32 = 6;
const MOST: usize = ((MAX_CUTS + 1) * (MAX_CUTS + 2) / 2) as usize;
/// Part de l'arrondi : 0 laisse la facette plate, 1 suit tout à fait les normales.
const ROUND: f32 = 0.75;

impl SkinMesh {
    fn new(mesh: &SoftMesh) -> Self {
        let normal = |t: &[u32; 3]| {
            let [a, b, c] = t.map(|i| mesh.points[i as usize]);
            (b - a).cross(c - a).normalize_or_zero()
        };
        let normals: Vec<Vec3> = mesh.surface.iter().map(normal).collect();
        // Sommets lisses : par point, les facettes regroupées de proche en proche.
        let mut around: BTreeMap<u32, Vec<(usize, usize)>> = BTreeMap::new();
        for (t, tri) in mesh.surface.iter().enumerate() {
            for (k, p) in tri.iter().enumerate() {
                around.entry(*p).or_default().push((t, k));
            }
        }
        let mut corners = vec![[0; 3]; mesh.surface.len()];
        let mut owners = Vec::new();
        for (point, mut left) in around {
            while let Some(first) = left.pop() {
                let mut group = vec![first];
                let mut next = 0;
                while next < group.len() {
                    let n = normals[group[next].0];
                    let (near, far) = left
                        .into_iter()
                        .partition(|(t, _)| normals[*t].dot(n) > SHARP);
                    left = far;
                    group.extend::<Vec<_>>(near);
                    next += 1;
                }
                for (t, k) in group {
                    corners[t][k] = owners.len() as u32;
                }
                owners.push(point);
            }
        }
        let mut cuts = 1_u32;
        while mesh.surface.len() * ((cuts + 1) * (cuts + 1)) as usize <= MAX_SKIN && cuts < MAX_CUTS
        {
            cuts += 1;
        }
        let mut weights = Vec::new();
        let index = |i: u32, j: u32| i * (i + 1) / 2 + j;
        for i in 0..=cuts {
            for j in 0..=i {
                let (a, b) = ((cuts - i) as f32, (i - j) as f32);
                weights.push(Vec3::new(a, b, j as f32) / cuts as f32);
            }
        }
        let mut cells = Vec::new();
        for i in 0..cuts {
            for j in 0..=i {
                cells.push([index(i, j), index(i + 1, j), index(i + 1, j + 1)]);
                if j < i {
                    cells.push([index(i, j), index(i + 1, j + 1), index(i, j + 1)]);
                }
            }
        }
        let mut basis = Box::new([[0.0; MOST]; 9]);
        for (k, w) in weights.iter().enumerate() {
            let mixed = [w.x * w.y, w.y * w.z, w.z * w.x];
            // Les poids d'un sommet font 1 : même la part plate s'écrit avec ces six produits.
            let all = [w.x * w.x, w.y * w.y, w.z * w.z];
            for (j, value) in all.into_iter().chain(mixed).chain(w.to_array()).enumerate() {
                basis[j][k] = value;
            }
        }
        Self {
            corners,
            owners,
            weights,
            basis,
            cells,
        }
    }

    fn indices(&self) -> Vec<u32> {
        let n = self.weights.len() as u32;
        (0..self.corners.len() as u32)
            .flat_map(|t| self.cells.iter().flatten().map(move |i| t * n + i))
            .collect()
    }

    fn vertices(&self, points: &[Vec3], out: &mut Vec<Vertex3d>) {
        let place: Vec<Vec3> = self.owners.iter().map(|p| points[*p as usize]).collect();
        let mut normals = vec![Vec3::ZERO; place.len()];
        for t in &self.corners {
            let [a, b, c] = t.map(|i| place[i as usize]);
            let n = (b - a).cross(c - a);
            for i in t {
                normals[*i as usize] += n;
            }
        }
        for n in &mut normals {
            *n = n.normalize_or(Vec3::Y);
        }
        out.clear();
        out.reserve(self.corners.len() * self.weights.len());
        let n = self.weights.len();
        for t in &self.corners {
            let p = t.map(|i| place[i as usize]);
            let u = t.map(|i| normals[i as usize]);
            // La surface arrondie est un polynôme : six points de contrôle par facette, puis une
            // somme par sommet, colonne par colonne pour que le processeur en calcule plusieurs.
            let onto = |k: usize, q: Vec3| q - u[k] * (q - p[k]).dot(u[k]);
            let pull = |a: usize, b: usize| {
                (p[a] + p[b]) * (1.0 - ROUND) + (onto(a, p[b]) + onto(b, p[a])) * ROUND
            };
            let points = [p[0], p[1], p[2], pull(0, 1), pull(1, 2), pull(2, 0)];
            let mut at = [[0.0_f32; MOST]; 3];
            let mut up = [[0.0_f32; MOST]; 3];
            for axis in 0..3 {
                let c = points.map(|q| q[axis]);
                let d = u.map(|q| q[axis]);
                let (at, up) = (&mut at[axis], &mut up[axis]);
                for k in 0..MOST {
                    let w = |j: usize| self.basis[j][k];
                    at[k] = w(0) * c[0]
                        + w(1) * c[1]
                        + w(2) * c[2]
                        + w(3) * c[3]
                        + w(4) * c[4]
                        + w(5) * c[5];
                    up[k] = w(6) * d[0] + w(7) * d[1] + w(8) * d[2];
                }
            }
            let mut scale = [0.0_f32; MOST];
            for k in 0..MOST {
                let long = up[0][k] * up[0][k] + up[1][k] * up[1][k] + up[2][k] * up[2][k];
                scale[k] = 1.0 / long.sqrt();
            }
            out.extend((0..n).map(|k| {
                let s = scale[k];
                let normal = if s.is_finite() {
                    [up[0][k] * s, up[1][k] * s, up[2][k] * s]
                } else {
                    [0.0, 1.0, 0.0]
                };
                Vertex3d {
                    position: [at[0][k], at[1][k], at[2][k]],
                    normal,
                    uv: [self.basis[7][k], self.basis[8][k]],
                }
            }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skin(shape: ColliderShape3d) -> (SoftMesh, Vec<Vertex3d>, Vec<u32>) {
        let mesh = SoftMesh::new(&SoftBody::new(shape), Vec3::ONE);
        let skin = SkinMesh::new(&mesh);
        let mut v = Vec::new();
        skin.vertices(&mesh.points, &mut v);
        (mesh, v, skin.indices())
    }

    #[test]
    fn a_ball_is_drawn_round_and_a_box_keeps_its_edges() {
        let (_, v, indices) = skin(ColliderShape3d::Sphere { radius: 0.5 });
        for p in &v {
            let (at, n) = (Vec3::from(p.position), Vec3::from(p.normal));
            assert!((at.length() - 0.5).abs() < 0.03, "{at}");
            assert!(n.dot(at.normalize()) > 0.95, "{at} {n}");
        }
        for t in indices.chunks(3) {
            let [a, b, c] = [0, 1, 2].map(|k| Vec3::from(v[t[k] as usize].position));
            assert!(
                (b - a).cross(c - a).dot(a + b + c) > 0.0,
                "facette à l'envers"
            );
        }
        let half = Vec3::new(0.5, 0.3, 0.4);
        let (_, v, _) = skin(ColliderShape3d::Box { half_extents: half });
        for p in &v {
            let n = Vec3::from(p.normal).abs();
            assert!(n.max_element() > 0.999, "arête arrondie : {n}");
            let at = Vec3::from(p.position).abs();
            assert!((at - half).cmple(Vec3::splat(1e-3)).all(), "{at}");
        }
    }

    /// La surface calculée d'un coup est celle de la définition : chaque sommet, projeté sur le
    /// plan de chaque coin, puis ramené aux trois quarts du chemin.
    #[test]
    fn the_fast_surface_is_the_defined_one() {
        for shape in [
            ColliderShape3d::Sphere { radius: 0.3 },
            ColliderShape3d::Box {
                half_extents: Vec3::new(0.5, 0.3, 0.4),
            },
        ] {
            let mesh = SoftMesh::new(&SoftBody::new(shape), Vec3::ONE);
            let skin = SkinMesh::new(&mesh);
            let bent = |p: &Vec3| *p + Vec3::new(p.y * p.y, 0.3 * p.x * p.z, 0.2 * p.x);
            let points: Vec<Vec3> = mesh.points.iter().map(bent).collect();
            let mut fast = Vec::new();
            skin.vertices(&points, &mut fast);
            let place: Vec<Vec3> = skin.owners.iter().map(|p| points[*p as usize]).collect();
            let mut normals = vec![Vec3::ZERO; place.len()];
            for t in &skin.corners {
                let [a, b, c] = t.map(|i| place[i as usize]);
                for i in t {
                    normals[*i as usize] += (b - a).cross(c - a);
                }
            }
            let mut fast = fast.iter();
            for t in &skin.corners {
                let p = t.map(|i| place[i as usize]);
                let n = t.map(|i| normals[i as usize].normalize());
                for w in skin.weights.iter().map(Vec3::to_array) {
                    let mix = |q: [Vec3; 3]| q[0] * w[0] + q[1] * w[1] + q[2] * w[2];
                    let flat = mix(p);
                    let round = mix([0, 1, 2].map(|k| flat - n[k] * (flat - p[k]).dot(n[k])));
                    let v = fast.next().unwrap();
                    let at = flat.lerp(round, 0.75);
                    assert!(at.distance(v.position.into()) < 1e-6, "{at} {v:?}");
                    assert!(mix(n).normalize().distance(v.normal.into()) < 1e-6);
                    assert_eq!(v.uv, [w[1], w[2]]);
                }
            }
            assert!(fast.next().is_none());
        }
    }

    /// Durée des peaux de huit boules, l'une après l'autre puis ensemble. À lancer à la main.
    #[test]
    #[ignore = "mesure"]
    fn cost_of_eight_skins() {
        let mesh = SoftMesh::new(
            &SoftBody::new(ColliderShape3d::Sphere { radius: 0.3 }),
            Vec3::ONE,
        );
        let skin = SkinMesh::new(&mesh);
        let mut out = vec![Vec::new(); 8];
        for chunk in [8, 1] {
            let mut best = f64::MAX;
            for _ in 0..300 {
                let start = std::time::Instant::now();
                se_core::par_for_each_mut(&mut out, chunk, |_, v| skin.vertices(&mesh.points, v));
                best = best.min(start.elapsed().as_secs_f64() * 1e3);
            }
            println!("par {chunk} : {best:.3} ms, {} sommets", out[0].len());
        }
    }
}
