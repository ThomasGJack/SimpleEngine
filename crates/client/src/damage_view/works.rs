//! Mécanique calculée d'une voiture à l'écran : capot ouvert, transparence, coupe, vue éclatée,
//! ralenti, trajet du couple et gaz d'échappement.
//!
//! Une pièce est une instance d'un modèle partagé : deux pistons, deux billes ou deux voitures du
//! même type ne sont envoyés qu'une fois au GPU. Capot fermé et sans vue, rien n'est calculé.

use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::Receiver;

use glam::{Mat4, Vec3};
use se_audio::EngineSound;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_render::{
    GpuContext, MaterialData, MaterialOverride, MeshData, ModelData, ModelId, ModelInstance,
    Renderer3d, ShadingModel, Skeleton, Vertex3d,
};
use se_vehicle::mechanism::motion::Blur;
use se_vehicle::mechanism::names::label;
use se_vehicle::mechanism::works::{
    EnginePlan, Finish, GearPlan, Group, Place, Solid, Stroke, Works,
};
use se_vehicle::mechanism::{Around, Mechanism, Part};
use se_vehicle::{Vehicle, VehicleEquipment, VehicleMechanics, mechanics};

use super::pieces::{CarModel, Wheel};
use super::{later, ready};
use crate::view3d::Scene3d;

/// Formes envoyées au GPU par image, au plus : une mécanique entière en tient environ 80.
const UPLOADS: usize = 24;
/// Mécaniques différentes gardées sur le GPU.
const KEPT: usize = 16;
/// Au-delà (m), même capot ouvert, le moteur n'est plus dessiné.
const HOOD_DISTANCE: f32 = 30.0;
/// Une pièce plus petite que cet angle (rad) tient dans un pixel.
const PIXEL: f32 = 0.0011;
/// Carters vus en transparence.
const GHOST: [f32; 4] = [0.16, 0.165, 0.175, 0.16];
/// Tubes d'échappement quand rien ne demande à voir dedans.
const PIPE: [f32; 4] = [0.2, 0.175, 0.155, 1.0];
const CLEAR_PIPE: [f32; 4] = [0.2, 0.175, 0.155, 0.28];
/// Pièces traversées par le couple.
const FLOW: ([f32; 4], [f32; 3]) = ([0.9, 0.17, 0.012, 1.0], [0.1, 0.016, 0.0]);
/// Images où une pièce ne bouge pas dans son moteur avant d'être réunie à ses voisines, et où leur
/// liste reste la même.
const CALM: u32 = 20;
/// Une pièce qui repart à chaque fois attend de plus en plus, jusqu'à ce nombre d'images.
const RESTLESS: u32 = 2_000;
/// Images sans servir avant qu'un groupe de pièces réunies rende sa place.
const IDLE: u64 = 300;
/// Noms affichés au plus.
const LABELS: usize = 40;

/// Formes d'une mécanique sur le GPU, dans l'ordre de [`Works::models`].
struct Loaded {
    works: Arc<Works>,
    sharp: Vec<ModelId>,
    swept: Vec<Option<ModelId>>,
    /// Rayon de chaque forme autour de son origine (m).
    reach: Vec<f32>,
    /// Point de chaque forme que montre son nom.
    heart: Vec<Vec3>,
    /// Couleur principale de chaque forme.
    color: Vec<[f32; 4]>,
    used: u64,
}

/// Construction en cours.
struct Pending {
    key: String,
    job: Receiver<Arc<Works>>,
}

/// Place d'une pièce dans son moteur, tant qu'elle n'en bouge pas.
#[derive(Clone, Copy, Default)]
struct Calm {
    at: Mat4,
    swept: bool,
    since: u32,
    wait: u32,
}

impl Calm {
    /// La pièce est en `at` à cette image ; vrai si elle n'a pas bougé depuis assez longtemps.
    fn follow(&mut self, at: Mat4, swept: bool) -> bool {
        if self.swept == swept && self.at.abs_diff_eq(at, 2e-4) {
            self.since += 1;
        } else {
            // Arrondie : deux voitures au même réglage partagent leurs pièces réunies.
            let round = |v: f32| (v * 1e4).round() * 1e-4 + 0.0;
            self.at = Mat4::from_cols_array(&at.to_cols_array().map(round));
            self.swept = swept;
            self.since = 0;
            self.wait = (self.wait * 2).clamp(CALM, RESTLESS);
        }
        self.since >= self.wait
    }
}

/// Pièces d'une voiture qui se suivent d'un bloc : celles qui basculent avec le moteur ou non, d'un
/// groupe, d'une matière.
struct Bundle {
    rocks: bool,
    group: Group,
    material: Option<MaterialOverride>,
    /// Rang de la pièce, et son dessin seule ; `None` : trop petite pour se voir.
    parts: Vec<(usize, Option<ModelInstance>)>,
}

/// Ce qu'on retient d'une voiture ouverte.
#[derive(Default)]
struct Still {
    key: String,
    calm: Vec<Calm>,
    /// Listes de pièces réunies à l'image d'avant, et depuis combien d'images.
    lists: Vec<(u64, u32)>,
    used: u64,
}

/// Pièces réunies en un modèle.
struct Joined {
    model: Option<ModelId>,
    job: Option<Receiver<ModelData>>,
    used: u64,
}

/// Réunit des pièces : un maillage par matière.
fn join(works: &Works, parts: &[(usize, bool, Mat4)]) -> ModelData {
    let mut groups: Vec<(se_vehicle::models::Mesh, Finish)> = Vec::new();
    for (index, swept, at) in parts {
        let Some(piece) = works.pieces.get(*index) else {
            continue;
        };
        let shape = &works.models[piece.shape];
        let solid = shape.swept.as_ref().filter(|_| *swept);
        let again = swept
            .then(|| Mechanism::half_step(&works.rig, *index))
            .flatten();
        let places = [Some(*at), again.map(|half| *at * half)];
        let groups_of = &solid.unwrap_or(&shape.sharp).groups;
        for (place, (mesh, finish)) in (places.into_iter().flatten())
            .flat_map(|at| groups_of.iter().map(move |g| (at * piece.rest, g)))
        {
            let k = groups.iter().position(|g| g.1 == *finish);
            let k = k.unwrap_or_else(|| {
                groups.push((se_vehicle::models::Mesh::default(), *finish));
                groups.len() - 1
            });
            let into = &mut groups[k].0;
            let first = into.positions.len() as u32;
            into.positions.extend(
                (mesh.positions.iter()).map(|p| place.transform_point3((*p).into()).to_array()),
            );
            into.normals.extend((mesh.normals.iter()).map(|n| {
                let turned = place.transform_vector3((*n).into());
                turned.normalize_or(Vec3::Y).to_array()
            }));
            into.indices.extend(mesh.indices.iter().map(|i| i + first));
        }
    }
    model("pièces", &Solid { groups })
}

/// Mécaniques calculées, partagées par les voitures.
#[derive(Default)]
pub(super) struct WorksViews {
    known: HashMap<String, Loaded>,
    still: HashMap<Entity, Still>,
    joined: HashMap<u64, Joined>,
    pending: Vec<Pending>,
    /// Pièces de rechange, par chemin ; `None` : fichier illisible.
    spares: HashMap<String, Option<ModelId>>,
    /// Emplacements à réutiliser.
    free: Vec<ModelId>,
    clock: u64,
    left: usize,
}

/// Nom d'une pièce, posé sur elle dans l'image.
#[derive(Debug, Clone, PartialEq)]
pub struct PartLabel {
    /// Texte `engine.mechanics.<clé>`.
    pub key: &'static str,
    /// Numéro, quand il y en a plusieurs.
    pub number: Option<u8>,
    /// Où elle est, dans le repère de l'image.
    pub at: Vec3,
    /// Rayon de la pièce (m).
    pub reach: f32,
}

/// Ce qu'une voiture montre de sa mécanique.
pub(super) struct Shown {
    key: String,
    pub(super) works: Arc<Works>,
}

/// Une vue ouvre la voiture : carrosserie en voile, toutes les pièces.
pub(super) fn is_open(own: &VehicleEquipment, m: Option<&VehicleMechanics>) -> bool {
    own.cutaway || m.is_some_and(|m| m.opens() || m.flow)
}

/// Le moteur de la voiture `car` se dessine avec les pièces calculées ici : son modèle n'en a pas,
/// ou une vue demande plus que ce qu'il sait montrer.
fn replaces(car: &CarModel, m: Option<&VehicleMechanics>) -> bool {
    !car.rig.has_engine()
        || m.is_some_and(|m| {
            m.opens()
                || m.flow
                || m.labels
                || m.cylinders > 0
                || m.layout.is_some()
                || !m.removed.is_empty()
                || !m.replaced.is_empty()
                || m.faults.gear != 0
        })
}

/// Moteur, boîte et place de la mécanique d'une voiture.
fn plan(
    (vehicle, sound): (&Vehicle, EngineSound),
    car: &CarModel,
    m: Option<&VehicleMechanics>,
) -> Option<(Option<EnginePlan>, GearPlan, Place)> {
    let (engine, mut gears) = mechanics::plans(vehicle, sound, m)?;
    gears.chipped = m.map_or(0, |m| m.faults.gear);
    let p = mechanics::car_params(vehicle)?;
    let wheels = car.wheels.map(|w| w.map(|w: Wheel| (w.center, w.radius)));
    let hood = car.place(se_vehicle::damage::Role::Hood).map(|h| h.low.y);
    Some((engine, gears, mechanics::place(&p, wheels, hood)))
}

/// Modèle à envoyer au GPU.
fn model(name: &str, solid: &Solid) -> ModelData {
    let mut materials = Vec::new();
    let mut meshes = Vec::new();
    for (mesh, finish) in &solid.groups {
        let (base_color, metallic, roughness) = finish.look();
        meshes.push(MeshData {
            name: name.to_owned(),
            vertices: (mesh.positions.iter().zip(&mesh.normals))
                .map(|(p, n)| Vertex3d {
                    position: *p,
                    normal: *n,
                    uv: [0.0; 2],
                })
                .collect(),
            indices: mesh.indices.clone(),
            material: materials.len(),
            skin: Vec::new(),
            morph_targets: Vec::new(),
            detail: Vec::new(),
        });
        materials.push(MaterialData {
            name: format!("{finish:?}"),
            base_color,
            metallic,
            roughness,
            ..MaterialData::default()
        });
    }
    ModelData {
        origin: format!("mécanique : {name}"),
        meshes,
        materials,
        images: Vec::new(),
        notes: Vec::new(),
        lods: Vec::new(),
        skeleton: Skeleton::default(),
    }
}

fn reach(solid: &Solid) -> f32 {
    (solid.groups.iter())
        .flat_map(|(m, _)| &m.positions)
        .map(|p| Vec3::from(*p).length_squared())
        .fold(0.0, f32::max)
        .sqrt()
}

/// Point de la forme le plus proche de son milieu : l'origine d'un carter est sur l'axe du
/// vilebrequin, où il n'y a rien de lui.
fn heart(solid: &Solid) -> Vec3 {
    let points =
        || (solid.groups.iter()).flat_map(|(m, _)| m.positions.iter().map(|p| Vec3::from(*p)));
    let (low, high) = points().fold((Vec3::MAX, Vec3::MIN), |(l, h), p| (l.min(p), h.max(p)));
    let middle = (low + high) * 0.5;
    points()
        .min_by(|a, b| {
            a.distance_squared(middle)
                .total_cmp(&b.distance_squared(middle))
        })
        .unwrap_or_default()
}

/// Couleur de la matière qui couvre le plus de triangles.
fn color(solid: &Solid) -> [f32; 4] {
    let most = solid.groups.iter().max_by_key(|(m, _)| m.indices.len());
    most.map_or([0.5, 0.5, 0.5, 1.0], |(_, finish)| finish.look().0)
}

/// Le même aspect, vu en transparence : un voile, qui ne cherche ni ombre ni reflet.
fn see_through(material: Option<MaterialOverride>, color: [f32; 4]) -> Option<MaterialOverride> {
    Some(MaterialOverride {
        shading: ShadingModel::Veil,
        ..material.unwrap_or(MaterialOverride {
            base_color: color,
            roughness: 0.4,
            ..MaterialOverride::default()
        })
    })
}

/// Couleur d'un temps du moteur.
fn stroke_color(stroke: Stroke) -> [f32; 3] {
    match stroke {
        Stroke::Intake => [0.02, 0.2, 0.55],
        Stroke::Compression => [0.08, 0.04, 0.48],
        Stroke::Power => [0.8, 0.1, 0.01],
        Stroke::Exhaust => [0.09, 0.085, 0.08],
    }
}

/// Couleur des gaz à `heat` degrés : jaune, orange, puis gris.
fn gas_color(heat: f32) -> ([f32; 3], f32) {
    let t = ((heat - 40.0) / 700.0).clamp(0.0, 1.0);
    let hot = Vec3::new(1.0, 0.62, 0.16);
    let warm = Vec3::new(0.95, 0.24, 0.03);
    let cool = Vec3::new(0.3, 0.3, 0.32);
    let color = if t > 0.5 {
        warm.lerp(hot, t * 2.0 - 1.0)
    } else {
        cool.lerp(warm, t * 2.0)
    };
    (color.into(), 4.0 * t)
}

impl WorksViews {
    /// Nouvelle image.
    pub(super) fn begin(&mut self) {
        self.clock += 1;
        self.left = UPLOADS;
        let now = self.clock;
        self.still.retain(|_, s| s.used + 2 > now);
        let free = &mut self.free;
        self.joined.retain(|_, j| {
            let keep = j.used + IDLE > now;
            free.extend(j.model.filter(|_| !keep));
            keep
        });
    }

    /// Mécanique que montre cette voiture maintenant ; `None` : capot fermé et sans vue, celle de
    /// son modèle, ou pas encore prête.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn of(
        &mut self,
        (world, entity, vehicle): (&World, Entity, &Vehicle),
        car: &CarModel,
        (own, m): (&VehicleEquipment, Option<&VehicleMechanics>),
        (hood, distance): (f32, f32),
        gpu: &mut (&GpuContext, &mut Renderer3d),
        wait: bool,
    ) -> Option<Shown> {
        let lifted = hood > 0.0 && distance < HOOD_DISTANCE;
        let labels = m.is_some_and(|m| m.labels);
        if !(is_open(own, m) || lifted || labels) || !replaces(car, m) {
            return None;
        }
        let (engine, gears, place) =
            plan((vehicle, mechanics::base_sound(world, entity)?), car, m)?;
        let key = Works::key(engine.as_ref(), &gears, &place);
        if !self.known.contains_key(&key) {
            self.request(&key, (engine, gears, place), wait)?;
        }
        self.upload(&key, gpu, wait)
    }

    /// Lance ou relit la construction ; `None` tant qu'elle n'est pas finie.
    fn request(
        &mut self,
        key: &str,
        (engine, gears, place): (Option<EnginePlan>, GearPlan, Place),
        wait: bool,
    ) -> Option<()> {
        let at = match self.pending.iter().position(|p| p.key == key) {
            Some(at) => at,
            None => {
                let job = later(move || Works::shared(engine.as_ref(), &gears, &place).1)?;
                self.pending.push(Pending {
                    key: key.to_owned(),
                    job,
                });
                self.pending.len() - 1
            }
        };
        match ready(&self.pending[at].job, wait) {
            Ok(None) => None,
            Err(()) => {
                self.pending.swap_remove(at);
                None
            }
            Ok(Some(works)) => {
                self.pending.swap_remove(at);
                self.make_room();
                self.known.insert(
                    key.to_owned(),
                    Loaded {
                        reach: works.models.iter().map(|m| reach(&m.sharp)).collect(),
                        heart: works.models.iter().map(|m| heart(&m.sharp)).collect(),
                        color: works.models.iter().map(|m| color(&m.sharp)).collect(),
                        works,
                        sharp: Vec::new(),
                        swept: Vec::new(),
                        used: self.clock,
                    },
                );
                Some(())
            }
        }
    }

    /// Rend la place de la mécanique la moins récente.
    fn make_room(&mut self) {
        if self.known.len() < KEPT {
            return;
        }
        let oldest = (self.known.iter())
            .filter(|(_, l)| l.used + 1 < self.clock)
            .min_by_key(|(_, l)| l.used)
            .map(|(k, _)| k.clone());
        if let Some(old) = oldest.and_then(|k| self.known.remove(&k)) {
            self.free.extend(old.sharp);
            self.free.extend(old.swept.into_iter().flatten());
        }
    }

    /// Envoie les formes au GPU, quelques-unes par image.
    fn upload(
        &mut self,
        key: &str,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
        wait: bool,
    ) -> Option<Shown> {
        let loaded = self.known.get_mut(key)?;
        loaded.used = self.clock;
        while loaded.sharp.len() < loaded.works.models.len() {
            if self.left == 0 && !wait {
                return None;
            }
            self.left = self.left.saturating_sub(1);
            let shape = &loaded.works.models[loaded.sharp.len()];
            let mut send = |solid: &Solid| {
                three
                    .load_dynamic_model(gpu, &model("pièce", solid), self.free.pop())
                    .ok()
            };
            let sharp = send(&shape.sharp)?;
            loaded.swept.push(shape.swept.as_ref().and_then(&mut send));
            loaded.sharp.push(sharp);
        }
        Some(Shown {
            key: key.to_owned(),
            works: loaded.works.clone(),
        })
    }

    /// Pièce de rechange lue dans un `.glb`, autour de son origine.
    fn spare(
        &mut self,
        path: &str,
        root: &Path,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
    ) -> Option<ModelId> {
        if let Some(known) = self.spares.get(path) {
            return *known;
        }
        let id = crate::view3d::load_model_data(&se_core::asset_path(root, path))
            .ok()
            .and_then(|data| three.load_model(gpu, &data).ok());
        self.spares.insert(path.to_owned(), id);
        id
    }

    /// Modèle des pièces de `bundle` réunies ; `None` tant que leur liste change ou qu'il n'est pas
    /// prêt.
    fn join(
        &mut self,
        key: &str,
        works: &Arc<Works>,
        still: &Still,
        bundle: &Bundle,
        lists: &mut Vec<(u64, u32)>,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
    ) -> Option<ModelId> {
        if bundle.parts.len() < 2 {
            return None;
        }
        let mut hash = DefaultHasher::new();
        key.hash(&mut hash);
        for (index, _) in &bundle.parts {
            let calm = &still.calm[*index];
            (index, calm.swept).hash(&mut hash);
            calm.at.to_cols_array().map(f32::to_bits).hash(&mut hash);
        }
        let hash = hash.finish();
        let before = still.lists.iter().find(|l| l.0 == hash);
        let since = before.map_or(0, |l| l.1.saturating_add(1));
        lists.push((hash, since));
        let now = self.clock;
        if let Some(joined) = self.joined.get_mut(&hash) {
            joined.used = now;
            if joined.model.is_none()
                && self.left > 0
                && let Some(job) = &joined.job
            {
                match ready(job, false) {
                    Ok(None) => {}
                    Ok(Some(data)) => {
                        self.left -= 1;
                        joined.job = None;
                        joined.model = three.load_dynamic_model(gpu, &data, self.free.pop()).ok();
                    }
                    Err(()) => joined.job = None,
                }
            }
            return joined.model;
        }
        if since >= CALM {
            let parts: Vec<_> = (bundle.parts.iter())
                .map(|(i, _)| (*i, still.calm[*i].swept, still.calm[*i].at))
                .collect();
            let works = works.clone();
            let job = later(move || join(&works, &parts));
            let joined = Joined {
                model: None,
                job,
                used: now,
            };
            self.joined.insert(hash, joined);
        }
        None
    }

    /// Dessine les pièces. `body_at` : place de la caisse.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    pub(super) fn draw(
        &mut self,
        scene: &mut Scene3d,
        shown: &Shown,
        (entity, base): (Entity, &ModelInstance),
        car: &CarModel,
        (own, m): (&VehicleEquipment, Option<&VehicleMechanics>),
        (mechanism, around, gear): (&Mechanism, &Around, i8),
        (body_at, eye): (Mat4, Option<Vec3>),
        ball: Option<ModelId>,
        (root, gpu): (&Path, &mut (&GpuContext, &mut Renderer3d)),
    ) {
        let plain = VehicleMechanics::default();
        let m = m.unwrap_or(&plain);
        let works = shown.works.clone();
        let rig = &works.rig;
        let open = is_open(own, Some(m));
        // Voir à travers les carters : un groupe montré seul reste plein, comme sur un établi.
        let clear = own.cutaway || m.flow;
        let eye = eye.map(|e| body_at.inverse().transform_point3(e));
        let crank = mechanism.crank_angle();
        // Deux positions plus tôt, pour ce qui va et vient plus vite que l'image.
        let mut ghosts: Option<[Mechanism; 2]> = None;
        let mut spares: HashMap<&str, ModelId> = HashMap::new();
        for (name, path) in &m.replaced {
            if let Some(id) = self.spare(path, root, gpu) {
                spares.insert(name, id);
            }
        }
        let mut still = self.still.remove(&entity).unwrap_or_default();
        if still.key != shown.key {
            still = Still {
                key: shown.key.clone(),
                calm: vec![Calm::default(); works.pieces.len()],
                ..Still::default()
            };
        }
        let rocked = body_at * mechanism.rocked(rig);
        let frames = [body_at, rocked].map(|f| (f, f.inverse()));
        let mut bundles: Vec<Bundle> = Vec::new();
        let Some(loaded) = self.known.get(&shown.key) else {
            return;
        };
        // Le nom d'une sorte de pièce se pose sur la plus proche de l'œil.
        let mut named: BTreeMap<(&str, Option<u8>), (f32, PartLabel)> = BTreeMap::new();
        let instance = |model, transform, tint, material| ModelInstance {
            model,
            transform,
            tint,
            material,
            ..*base
        };
        for (i, (item, piece)) in rig.items.iter().zip(&works.pieces).enumerate() {
            if m.focus.is_some_and(|f| f != piece.group)
                || m.lacks(&item.name)
                || (item.part == Part::Belt && m.faults.belt)
                || (matches!(item.part, Part::Chain(..)) && m.faults.timing)
                || (!open && !seen_from_above(item.part, piece.group))
            {
                continue;
            }
            // Le modèle de la voiture a sa propre pièce de ce nom.
            if !car.rig.has_engine() && car.rig.index(&item.name).is_some() {
                continue;
            }
            // Coupe : les carters du côté de l'œil disparaissent.
            let half = piece.half.map(|h| {
                let turned = if item.rocks {
                    mechanism.rocked(rig).transform_vector3(h)
                } else {
                    h
                };
                eye.is_none_or(|e| turned.dot(e - item.pivot) > 0.0)
            });
            if m.section && half == Some(true) {
                continue;
            }
            let apart = body_at * Mat4::from_translation(piece.apart * m.exploded);
            let middle = apart.transform_point3(item.pivot);
            let tiny = eye.is_some_and(|eye| {
                let far = eye.distance(body_at.inverse().transform_point3(middle));
                loaded.reach[piece.shape] < far * PIXEL
            });
            let place = apart * mechanism.pose(rig, i, around);
            let dead = item.part.cylinder().is_some_and(|c| m.is_dead(c));
            let mut material = None;
            if m.flow {
                if let (Some(c), Part::Piston(_)) = (piece.cylinder, item.part)
                    && let Some(plan) = &rig.engine
                    && let Some(cylinder) = plan.cylinders.get(c)
                    && !dead
                {
                    let turn = crank.to_degrees() - f64::from(cylinder.fire);
                    let [r, g, b] = stroke_color(Stroke::at(turn));
                    material = Some(MaterialOverride {
                        base_color: [r, g, b, 1.0],
                        emissive: [r * 0.35, g * 0.35, b * 0.35],
                        roughness: 0.4,
                        ..MaterialOverride::default()
                    });
                } else if works.carries(item.part, gear) {
                    material = Some(MaterialOverride {
                        base_color: FLOW.0,
                        emissive: FLOW.1,
                        metallic: 0.4,
                        roughness: 0.35,
                        ..MaterialOverride::default()
                    });
                }
            }
            let blur = if spares.contains_key(item.name.as_str()) {
                Blur::Sharp
            } else {
                mechanism.blur(rig, i)
            };
            // Un cylindre mort reste froid et noir de suie.
            let tint = if dead {
                [0.14, 0.13, 0.13, 1.0]
            } else if item.part == Part::Fan && blur == Blur::Swept {
                // On voit à travers un ventilateur lancé, qui a une dizaine de couches.
                [1.0, 1.0, 1.0, 0.04]
            } else {
                [1.0; 4]
            };
            // En transparence, les carters ne gardent que leurs reflets.
            if piece.group == Group::Exhaust {
                // Les gaz se voient à travers les tubes ; sans vue à travers, ils sont pleins.
                material = Some(if clear || m.section {
                    MaterialOverride {
                        shading: ShadingModel::Veil,
                        base_color: CLEAR_PIPE,
                        roughness: 0.3,
                        ..MaterialOverride::default()
                    }
                } else {
                    MaterialOverride {
                        base_color: PIPE,
                        metallic: 0.7,
                        roughness: 0.3,
                        ..MaterialOverride::default()
                    }
                });
            } else if piece.half.is_some() && clear && !m.section && m.exploded < 0.02 {
                material = Some(MaterialOverride {
                    shading: ShadingModel::Veil,
                    base_color: GHOST,
                    roughness: 0.3,
                    ..MaterialOverride::default()
                });
            }
            if blur == Blur::Ghost || tint[3] < 1.0 {
                material = see_through(material, loaded.color[piece.shape]);
            }
            let sharp = loaded.sharp[piece.shape];
            let (id, rest) = match spares.get(item.name.as_str()) {
                Some(id) => (*id, Mat4::from_translation(item.pivot)),
                None if blur == Blur::Swept => {
                    (loaded.swept[piece.shape].unwrap_or(sharp), piece.rest)
                }
                None => (sharp, piece.rest),
            };
            // Une pièce qui tourne sur place, floue, ne bouge pas à l'image.
            let (frame, back) = frames[usize::from(item.rocks)];
            let mut inside = back * place;
            let swept = blur == Blur::Swept;
            if swept && loaded.swept[piece.shape].is_some() {
                let kept = inside.transform_point3(item.pivot);
                if inside.transform_vector3(item.axis).dot(item.axis) > 0.999_999 {
                    inside = Mat4::from_translation(kept - item.pivot);
                }
            }
            let whole = blur != Blur::Ghost
                && tint == [1.0; 4]
                && m.exploded == 0.0
                && !spares.contains_key(item.name.as_str());
            let place = frame * inside;
            let bundled = still.calm[i].follow(inside, swept) && whole;
            if bundled {
                let alone = (!tiny).then(|| instance(id, place * rest, tint, material));
                let same = |b: &&mut Bundle| {
                    (b.rocks, b.group) == (item.rocks, piece.group) && b.material == material
                };
                match bundles.iter_mut().find(same) {
                    Some(bundle) => bundle.parts.push((i, alone)),
                    None => bundles.push(Bundle {
                        rocks: item.rocks,
                        group: piece.group,
                        material,
                        parts: vec![(i, alone)],
                    }),
                }
            }
            let mut push = |model| {
                scene.instances.push(model);
                scene.entities.push(entity);
            };
            if bundled || tiny {
                // Dessinée plus bas avec ses voisines, ou trop petite.
            } else if blur == Blur::Ghost {
                let earlier = ghosts
                    .get_or_insert_with(|| [0.33, 0.66].map(|share| mechanism.earlier(share)));
                let mut tint = tint;
                tint[3] = 0.42;
                for past in earlier.iter() {
                    let place = apart * past.pose(rig, i, around);
                    push(instance(id, place * rest, tint, material));
                }
                push(instance(id, place * rest, tint, material));
            } else {
                push(instance(id, place * rest, tint, material));
            }
            if m.labels
                && !tiny
                && let Some(text) = label(&item.name)
            {
                let at = (place * rest).transform_point3(loaded.heart[piece.shape]);
                let far = eye.map_or(0.0, |e| e.distance(body_at.inverse().transform_point3(at)));
                if named.get(&text).is_none_or(|(old, _)| far < *old) {
                    let label = PartLabel {
                        key: text.0,
                        number: text.1,
                        at,
                        reach: loaded.reach[piece.shape],
                    };
                    named.insert(text, (far, label));
                }
            }
        }
        let mut lists = Vec::with_capacity(bundles.len());
        for bundle in bundles {
            let (frame, _) = frames[usize::from(bundle.rocks)];
            let joined = self.join(&shown.key, &works, &still, &bundle, &mut lists, gpu);
            if let Some(model) = joined {
                scene
                    .instances
                    .push(instance(model, frame, [1.0; 4], bundle.material));
                scene.entities.push(entity);
                continue;
            }
            for part in bundle.parts.into_iter().filter_map(|p| p.1) {
                scene.instances.push(part);
                scene.entities.push(entity);
            }
        }
        still.lists = lists;
        still.used = self.clock;
        self.still.insert(entity, still);
        let labels = named.into_values().map(|(_, l)| l);
        scene.part_labels.extend(labels.take(LABELS));
        let shown = m.focus.is_none_or(|f| f == Group::Exhaust);
        if !(clear || m.section) || !shown {
            return;
        }
        let (Some(plan), Some(ball), true) = (&rig.engine, ball, mechanism.is_firing()) else {
            return;
        };
        let away = works.pieces.iter().zip(&rig.items);
        let away = away
            .filter(|(p, _)| p.group == Group::Exhaust)
            .map(|(p, _)| p.apart)
            .next()
            .unwrap_or(Vec3::ZERO)
            * m.exploded;
        for puff in works
            .gas
            .puffs(plan, crank, mechanism.load, &|c| m.is_dead(c))
        {
            let (color, glow) = gas_color(puff.heat);
            let turn = glam::Quat::from_rotation_arc(Vec3::Z, puff.along.normalize_or(Vec3::Z));
            // La boule du moteur fait un mètre de large.
            let size = Vec3::new(puff.radius, puff.radius, puff.half) * 2.0;
            let at = Mat4::from_scale_rotation_translation(size, turn, puff.at + away);
            let [r, g, b] = color;
            scene.instances.push(instance(
                ball,
                body_at * at,
                [1.0; 4],
                Some(MaterialOverride {
                    shading: ShadingModel::Veil,
                    base_color: [r, g, b, 0.35 + 0.6 * puff.strength],
                    emissive: [r, g, b].map(|c| c * glow * puff.strength),
                    roughness: 1.0,
                    ..MaterialOverride::default()
                }),
            ));
            scene.entities.push(entity);
        }
    }
}

/// Pièce qu'on voit en ouvrant le capot, sans démonter.
fn seen_from_above(part: Part, group: Group) -> bool {
    matches!(group, Group::Engine | Group::Gearbox | Group::Exhaust)
        && !part.inside()
        && part != Part::GearLever
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_has_a_name_in_every_language() {
        let p = se_vehicle::RealCarParams::default();
        let place = mechanics::place(&p, [None; 4], None);
        let locales = se_i18n::engine_locales().unwrap();
        for cylinders in [0, 4] {
            let layout = if cylinders == 0 {
                se_audio::EngineLayout::Electrique
            } else {
                se_audio::EngineLayout::EnLigne
            };
            let engine = EnginePlan::of_sound(&se_audio::EngineSound {
                cylinders,
                layout,
                ..se_audio::EngineSound::default()
            });
            let works = Works::build(engine.as_ref(), &GearPlan::of(&p), &place);
            for name in works.names() {
                let (key, _) = label(name).unwrap_or_else(|| panic!("{name} sans texte"));
                for l in &locales {
                    let key = format!("engine.mechanics.{key}");
                    assert!(l.strings.contains_key(&key), "{} : {key}", l.language);
                }
            }
        }
    }

    #[test]
    fn a_part_joins_its_neighbours_once_it_stops_moving() {
        let mut calm = Calm::default();
        let at = Mat4::from_translation(Vec3::new(0.1, 0.2, 0.3));
        let rest = |calm: &mut Calm, at| (0..100).position(|_| calm.follow(at, false));
        assert_eq!(rest(&mut calm, at), Some(CALM as usize));
        // Un tremblement invisible ne compte pas, un vrai mouvement repart de zéro, plus patient.
        assert!(calm.follow(Mat4::from_translation(Vec3::X * 1e-4) * at, false));
        let moved = Mat4::from_translation(Vec3::X * 0.01) * at;
        assert_eq!(rest(&mut calm, moved), Some(2 * CALM as usize));
    }

    /// Réunies, les pièces gardent leurs triangles et leur place ; une chaîne lancée en a deux fois
    /// plus, pour paraître continue.
    #[test]
    fn joined_parts_keep_their_shape_and_place() {
        let p = se_vehicle::RealCarParams::default();
        let place = mechanics::place(&p, [None; 4], None);
        let engine = EnginePlan::of_sound(&se_audio::EngineSound::default());
        let works = Works::build(engine.as_ref(), &GearPlan::of(&p), &place);
        let count = |swept| {
            let chain = |(i, _): &(usize, _)| matches!(works.rig.items[*i].part, Part::Chain(..));
            let links = works.rig.items.iter().enumerate().filter(chain);
            let parts: Vec<_> = links.map(|(i, _)| (i, swept, Mat4::IDENTITY)).collect();
            assert!(parts.len() > 10);
            let data = join(&works, &parts);
            data.meshes.iter().map(|m| m.indices.len()).sum::<usize>()
        };
        assert_eq!(count(true), 2 * count(false));
        let head = works.rig.items.iter().position(|i| i.rocks).unwrap();
        let shift = Vec3::new(0.0, 1.0, 0.0);
        let bounds = |at| join(&works, &[(head, false, at)]).bounds().unwrap();
        let (low, _) = bounds(Mat4::IDENTITY);
        assert!((bounds(Mat4::from_translation(shift)).0 - low).abs_diff_eq(shift, 1e-4));
    }
}
