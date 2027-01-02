//! Véhicules à l'écran : hélices et rotors, roues qui tournent, braquent et suivent la route, volant, compteurs et
//! feux, tôle pliée, pièces qui pendent ou tombent, verre en miettes, fumée et feu du moteur.
//!
//! Le modèle (fichier de Blender ou véhicule de l'atelier) est découpé une seule fois, d'après
//! les noms de ses objets. De loin, une voiture intacte reste un seul modèle. La forme d'une
//! épave ([`pieces`]) se calcule hors de l'image, seulement quand ses dégâts changent ; en
//! attendant, l'ancienne forme reste affichée.

mod engine;
mod lamps;
mod pieces;
mod replay;
mod squash;
mod wheels;
mod works;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use glam::{DVec3, Mat4, Quat, Vec3};
use se_core::interpolated_transform3d;
use se_ecs::entity::Entity;
use se_ecs::prelude::With;
use se_ecs::world::World;
use se_ecs::{EntityId, Model3d, Transform3d};
use se_render::{
    EmitterKind, GpuContext, LightProfileId, MaterialOverride, ModelData, ModelId, ModelInstance,
    PartDetail, ParticleParams, ParticleSystem, Renderer3d, ShadingModel,
};
use se_vehicle::damage::details::axles;
use se_vehicle::damage::step::{WHEEL_TURN, body_box};
use se_vehicle::damage::{Detail, Layout, Parts, Role, bent};
use se_vehicle::hull::settle;
use se_vehicle::mechanism::{Around, Mechanism, Part, Rig};
use se_vehicle::{
    BlackBox, EngineTrouble, Seated, Vehicle, VehicleDamage, VehicleDebris, VehicleEquipment,
    VehicleKind, VehicleLights, VehicleMechanics, VehicleState,
};

use crate::model_cache::ModelCache;
use crate::view3d::Scene3d;
use crate::wear_view::WornLook;
use lamps::{Halo, Shine, Sockets, Torches, beam_profile, halos, is_dark, lit, shine_of, turned};
use pieces::{CarModel, DOORS, On, Slot, Wreck};
pub(crate) use replay::OwnCar;
use replay::Replay;
use wheels::Motion;
pub(crate) use wheels::Rolling;
pub use works::PartLabel;

/// Au-delà (m), une voiture intacte est dessinée d'un seul bloc : on ne voit plus ses roues
/// tourner.
const ROLL_DISTANCE: f32 = 70.0;
/// Pneus mesurés déformés jusqu'à cette distance (m) : un flanc écrasé fait un à deux centimètres.
const SQUASH_DISTANCE: f32 = 14.0;
/// Au-delà (m), les pales d'un aéronef ne tournent plus.
const BLADES_DISTANCE: f32 = 400.0;
/// Voitures intactes aux roues animées, au plus.
const MAX_ROLLING: usize = 24;
/// Au-delà (m), une épave jamais vue de près attend.
const WRECK_DISTANCE: f32 = 300.0;
/// Vitres dessinées en vrai verre jusqu'à cette distance (m).
const GLASS_DISTANCE: f32 = 30.0;
/// Au-delà (m), les feux d'une voiture ne sont plus dessinés un par un.
const LAMP_DISTANCE: f32 = 400.0;
/// Accessoires du moteur dessinés capot fermé jusqu'à cette distance (m) : on les voit par-dessous.
const BAY_DISTANCE: f32 = 12.0;
/// Carrosserie en vue éclatée : un voile sombre qui ne garde que ses reflets.
const VEIL: [f32; 4] = [0.02, 0.022, 0.026, 0.055];
/// Formes calculées en même temps et envoyées au GPU par image, au plus.
const MAX_JOBS: usize = 3;
/// Temps d'affichage des éclats (s).
const SHARDS_LIFE: f64 = 4.0;
/// Feux simulés en volume au plus ; les autres sont en particules.
const MAX_FIRES: usize = 2;

/// Une voiture simple qui ne braque ni ne penche depuis ce temps (s), et au moins aussi loin (m),
/// redevient un seul modèle : ses ombres et sa lumière ne se recalculent plus à chaque image.
const REST: f32 = 0.5;
const WHOLE_DISTANCE: f32 = 8.0;
/// Moitié de l'angle (rad) d'un pixel : un écart plus petit ne se voit pas.
const HALF_PIXEL: f32 = 0.0005;

/// En deçà (m) du milieu d'une voiture, on la regarde de l'intérieur.
const INSIDE: f32 = 1.6;

/// D'où et quand on regarde.
pub(crate) struct Look {
    eyes: Vec<Vec3>,
    alpha: f32,
    /// Image unique (capture) : attendre les formes au lieu de les montrer plus tard.
    wait: bool,
}

/// Distance (m) jusqu'à laquelle une vitre balayée se distingue d'une vitre mouillée.
const WIPE_DISTANCE: f32 = 15.0;

impl Look {
    /// `eye` : caméra choisie hors de la scène, sinon celles de la scène.
    pub(crate) fn of(scene: &Scene3d, eye: Option<Vec3>, alpha: f32, wait: bool) -> Self {
        let mut eyes: Vec<Vec3> = scene.views.iter().map(|v| v.1.position).collect();
        if let Some(eye) = eye {
            eyes = vec![eye];
        } else if eyes.is_empty() {
            eyes.extend(scene.camera.map(|c| c.position));
        }
        Self { eyes, alpha, wait }
    }

    /// Œil le plus proche de `at`.
    fn nearest(&self, at: Vec3) -> Option<Vec3> {
        let order = |a: &&Vec3, b: &&Vec3| a.distance(at).total_cmp(&b.distance(at));
        self.eyes.iter().min_by(order).copied()
    }

    fn distance(&self, at: Vec3) -> f32 {
        // Sans caméra, l'image cadre tout : tout est proche.
        (self.eyes.iter().map(|e| e.distance(at)))
            .reduce(f32::min)
            .unwrap_or(0.0)
    }
}

/// Modèles de la scène, vus d'ici.
pub(crate) struct Seen<'a> {
    pub(crate) asset_root: &'a Path,
    pub(crate) kept: &'a mut ModelCache,
}

/// Formes d'une voiture et leurs niveaux de détail.
type Shapes = Vec<(Slot, ModelData, PartDetail)>;
/// Formes pliées d'une épave.
type Folded = Vec<(Slot, ModelData)>;

/// Modèle découpé d'un fichier.
enum Kind {
    Loading(Receiver<Option<(Arc<CarModel>, Shapes)>>),
    Ready {
        car: Arc<CarModel>,
        whole: Vec<(Slot, ModelId)>,
        /// Modèle qui porte les matériaux des autres.
        paint: ModelId,
        /// Roues dont le pneu se déforme, faites à la première voiture qui en a.
        soft: Soft,
    },
    /// Ni pièce ni tôle à plier.
    Unfit,
}

/// Roues aux pneus déformables ([`squash`]) d'un modèle.
enum Soft {
    Unasked,
    Making(Receiver<Vec<(usize, f32, ModelData)>>),
    /// Modèle, et rayon de la jante en part de celui de la roue.
    Ready([Option<(ModelId, f32)>; 4]),
}

/// Ce que l'image retient d'un véhicule.
struct CarView {
    path: String,
    wreck: Option<(Wreck, Vec<(Slot, ModelId)>)>,
    pending: Option<(Wreck, Receiver<Folded>)>,
    /// Dégâts à l'image précédente, pour voir ce qui vient de casser.
    before: Option<VehicleDamage>,
    /// Heure où le moteur s'est mis à fumer sous nos yeux ; 0 : il fumait déjà.
    smoke_from: f32,
    motion: Motion,
    mechanism: Mechanism,
}

struct FallenView {
    piece: VehicleDebris,
    model: Option<ModelId>,
    pending: Option<Receiver<ModelData>>,
}

struct Shards {
    born: f64,
    system: ParticleSystem,
    /// Point du monde d'où sa place est mesurée.
    origin: DVec3,
}

/// Voitures affichées par un moteur de rendu.
#[derive(Default)]
pub struct CarViews {
    kinds: HashMap<String, Kind>,
    cars: HashMap<Entity, CarView>,
    /// Répartitions de lumière du croisement et du plein phare, chargées à la première nuit.
    beams: Option<[Option<LightProfileId>; 2]>,
    /// Boule des feux lointains.
    ball: Option<ModelId>,
    fallen: HashMap<Entity, FallenView>,
    /// Voitures dont le choc rejoué n'a pas encore arraché de pièce, et ce qui leur manquait
    /// déjà : leurs pièces neuves au sol attendent.
    holding: HashMap<EntityId, Parts>,
    shards: Vec<Shards>,
    /// Emplacements à réutiliser.
    free: Vec<ModelId>,
    /// Emplacements quittés aux deux dernières images. Une image déjà préparée peut encore
    /// être redessinée : elle montrerait la tôle avec la matière d'une vitre.
    retired: [Vec<ModelId>; 2],
    count: u64,
    /// Disque flou des hélices.
    disc: Option<ModelId>,
    /// Équipement d'une voiture qui n'en a pas demandé.
    plain: VehicleEquipment,
    /// Mécaniques calculées.
    works: works::WorksViews,
}

/// Voiture de l'image.
struct Row {
    entity: Entity,
    place: usize,
    distance: f32,
}

fn later<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<Receiver<T>> {
    let (send, receive) = channel();
    se_core::beside::spawn("carrosserie", move || {
        // L'image a pu être abandonnée entre-temps.
        let _ = send.send(work());
    })
    .ok()
    .map(|_| receive)
}

/// Résultat prêt : `Ok(None)` s'il faut encore attendre, `Err` si le calcul a échoué.
fn ready<T>(job: &Receiver<T>, wait: bool) -> Result<Option<T>, ()> {
    if wait {
        return job.recv().map(Some).map_err(|_| ());
    }
    match job.try_recv() {
        Ok(v) => Ok(Some(v)),
        Err(TryRecvError::Empty) => Ok(None),
        Err(TryRecvError::Disconnected) => Err(()),
    }
}

fn open(path: &str, file: &Path) -> Option<(Arc<CarModel>, Shapes)> {
    let data = crate::view3d::load_model_data(file).ok()?;
    let bytes = std::fs::read(file).ok();
    let layout = if path.starts_with('@') {
        Layout::of_model(path).as_ref().clone()
    } else {
        Layout::of_glb(bytes.as_deref()?).unwrap_or_default()
    };
    let axles = bytes.as_deref().map(axles).unwrap_or_default();
    let rig = bytes.as_deref().map(Rig::of_glb).unwrap_or_default();
    let car = Arc::new(CarModel::new(data, layout, axles)?.with_rig(rig));
    let whole = (car.whole().into_iter())
        .map(|(slot, data)| {
            let detail = PartDetail::new(&data);
            (slot, data, detail)
        })
        .collect();
    Some((car, whole))
}

impl CarViews {
    /// Remplace chaque voiture proche ou abîmée par ses pièces, ajoute celles qui sont tombées,
    /// les éclats et la fumée. Un modèle qui ne se découpe pas reste tel quel.
    pub(crate) fn extract(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        mut gpu: (&GpuContext, &mut Renderer3d),
        seen: Seen<'_>,
        look: Look,
    ) {
        let mut found = world.query_filtered::<Entity, (With<Vehicle>, With<Model3d>)>();
        let mut rows: Vec<Row> = Vec::new();
        for entity in found.iter(world) {
            let Some(place) = seen.kept.place(entity, &scene.entities) else {
                continue;
            };
            let Some(at) = scene.instances.get(place) else {
                continue;
            };
            rows.push(Row {
                entity,
                place,
                distance: look.distance(at.transform.w_axis.truncate()),
            });
        }
        if rows.is_empty() && self.cars.is_empty() && self.fallen.is_empty() {
            return;
        }
        rows.sort_by(|a, b| {
            let order = a.distance.total_cmp(&b.distance);
            order.then(a.entity.cmp(&b.entity))
        });
        let here: HashSet<Entity> = rows.iter().map(|r| r.entity).collect();
        self.holding.clear();
        let [fresh, old] = &mut self.retired;
        self.free.append(old);
        std::mem::swap(fresh, old);
        let free = &mut self.retired[0];
        self.cars.retain(|e, view| {
            let keep = here.contains(e);
            if !keep && let Some((_, models)) = view.wreck.take() {
                free.extend(models.into_iter().map(|m| m.1));
            }
            keep
        });
        let riders: Vec<(Entity, usize, f32)> = se_vehicle::occupants::riders(world)
            .into_iter()
            .filter_map(|(rider, vehicle, aboard)| {
                Some((vehicle, seen.kept.place(rider, &scene.entities)?, aboard))
            })
            .collect();
        let dark = is_dark(world, scene);
        if dark && self.beams.is_none() {
            let load = |high| gpu.1.add_light_profile(gpu.0, beam_profile(high));
            self.beams = Some([false, true].map(load));
        }
        let mut torches = Torches {
            profiles: self.beams.unwrap_or_default(),
            ..Torches::default()
        };
        for place in (rows.iter().map(|r| r.place)).chain(riders.iter().map(|r| r.1)) {
            if let Some(was) = scene.instances.get(place) {
                seen.kept.will_change(place, *was);
            }
        }
        let step = world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.05, |s| s.0);
        let own = world.get_resource::<OwnCar>().copied();
        for row in &rows {
            // Du siège du conducteur, la vue suit déjà la voiture.
            let driven = own.is_some_and(|o| o.entity == row.entity);
            let Some(shock) = world
                .get::<BlackBox>(row.entity)
                .and_then(|b| b.shocks.last())
                .filter(|_| !driven && row.distance > INSIDE)
            else {
                continue;
            };
            let lag = shock.lag(shock.since(scene.instant, step), step);
            if lag != 0.0
                && let Some(at) = scene.instances.get_mut(row.place)
            {
                let way = at.transform.transform_vector3(-shock.push);
                let way = Vec3::new(way.x, 0.0, way.z).normalize_or_zero();
                at.transform = Mat4::from_translation(way * lag) * at.transform;
            }
        }
        let ids: HashMap<_, Entity> = (rows.iter())
            .filter_map(|r| Some((*world.get::<EntityId>(r.entity)?, r.entity)))
            .collect();
        let mut seated = world.query::<&Seated>();
        let piloted: HashSet<Entity> = (seated.iter(world))
            .filter(|s| s.seat == 0)
            .filter_map(|s| ids.get(&s.vehicle).copied())
            .collect();
        let mut rolling = 0;
        let mut fires = 0;
        self.works.begin();
        for row in &rows {
            let reach = match world.get::<Vehicle>(row.entity).map(Vehicle::kind) {
                Some(VehicleKind::Plane | VehicleKind::Helicopter) => BLADES_DISTANCE,
                _ => ROLL_DISTANCE,
            };
            let near = row.distance < reach && rolling < MAX_ROLLING;
            rolling += usize::from(near);
            let shine = world
                .get::<Vehicle>(row.entity)
                .and_then(|v| shine_of(world, row.entity, v, dark, scene.instant));
            let see = (&seen, &look);
            let at = self.show(
                scene, world, &mut gpu, see, row, &riders, &piloted, near, &mut fires, shine,
            );
            if let (Some((sockets, at)), Some(shine)) = (at, shine) {
                let who = (row.entity, row.distance);
                let clear = clear_lamps(world, row.entity);
                let first = scene.point_lights.len();
                torches.add(scene, who, at, &sockets, shine);
                let ahead = -at.z_axis.truncate();
                for light in &mut scene.point_lights[first..] {
                    let rear = light.shape.axis.dot(ahead) < 0.0;
                    light.intensity *= clear[usize::from(rear)];
                }
                if let Some(eye) = look.nearest(at.w_axis.truncate()) {
                    let halos = halos(&at, &sockets, shine, eye, clear);
                    self.show_halos(scene, row, &mut gpu, halos);
                }
            }
        }
        self.show_fallen(scene, world, &mut gpu, &seen, &look);
        let now = scene.instant;
        self.shards
            .retain(|s| (0.0..SHARDS_LIFE).contains(&(now - s.born)));
        scene.particles.extend(self.shards.iter().map(|s| {
            let shift = (s.origin - scene.origin).as_vec3();
            ParticleSystem {
                transform: Mat4::from_translation(shift) * s.system.transform,
                ..s.system
            }
        }));
    }

    /// Modèle découpé de `path`, demandé la première fois.
    fn kind(
        &mut self,
        path: &str,
        seen: &Seen<'_>,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
        wait: bool,
    ) -> Option<(Arc<CarModel>, ModelId)> {
        if !self.kinds.contains_key(path) {
            let file = if path.starts_with('@') {
                PathBuf::from(path)
            } else {
                se_core::asset_path(seen.asset_root, path)
            };
            let name = path.to_owned();
            let job = later(move || open(&name, &file));
            self.kinds
                .insert(path.to_owned(), job.map_or(Kind::Unfit, Kind::Loading));
        }
        let kind = self.kinds.get_mut(path)?;
        if let Kind::Loading(job) = kind {
            *kind = match ready(job, wait) {
                Ok(None) => return None,
                Ok(Some(Some((car, shapes)))) => {
                    let mut whole = Vec::new();
                    let mut paint = None;
                    for (slot, data, detail) in shapes {
                        let Ok(id) = three.load_part_model(gpu, &data, detail, paint) else {
                            break;
                        };
                        paint.get_or_insert(id);
                        whole.push((slot, id));
                    }
                    paint.map_or(Kind::Unfit, |paint| Kind::Ready {
                        car,
                        whole,
                        paint,
                        soft: Soft::Unasked,
                    })
                }
                Ok(Some(None)) | Err(()) => Kind::Unfit,
            };
        }
        match kind {
            Kind::Ready { car, paint, .. } => Some((car.clone(), *paint)),
            _ => None,
        }
    }

    /// Roues aux pneus déformables de `path`, faites hors de l'image la première fois.
    fn soft_wheels(
        &mut self,
        path: &str,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
        wait: bool,
    ) -> [Option<(ModelId, f32)>; 4] {
        let Some(Kind::Ready {
            car, paint, soft, ..
        }) = self.kinds.get_mut(path)
        else {
            return [None; 4];
        };
        if matches!(soft, Soft::Unasked) {
            let car = car.clone();
            let job = later(move || {
                let wheels = car.whole().into_iter().filter_map(|(slot, mut data)| {
                    let Slot::Wheel(i) = slot else { return None };
                    let rim = squash::soften(&mut data, &car.wheels[i]?)?;
                    Some((i, rim, data))
                });
                wheels.collect()
            });
            *soft = job.map_or(Soft::Ready([None; 4]), Soft::Making);
        }
        if let Soft::Making(job) = soft {
            match ready(job, wait) {
                Ok(None) => return [None; 4],
                Ok(Some(wheels)) => {
                    let mut ids = [None; 4];
                    for (i, rim, data) in wheels {
                        let id =
                            three.load_part_model(gpu, &data, PartDetail::default(), Some(*paint));
                        ids[i] = id.ok().map(|id| (id, rim));
                    }
                    *soft = Soft::Ready(ids);
                }
                Err(()) => *soft = Soft::Ready([None; 4]),
            }
        }
        match soft {
            Soft::Ready(ids) => *ids,
            _ => [None; 4],
        }
    }

    /// Dessine la voiture ; rend son modèle découpé et la place de sa caisse.
    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        scene: &mut Scene3d,
        world: &World,
        gpu: &mut (&GpuContext, &mut Renderer3d),
        (seen, look): (&Seen<'_>, &Look),
        row: &Row,
        riders: &[(Entity, usize, f32)],
        piloted: &HashSet<Entity>,
        near: bool,
        fires: &mut usize,
        shine: Option<Shine>,
    ) -> Option<(Sockets, Mat4)> {
        let (Some(vehicle), Some(model)) = (
            world.get::<Vehicle>(row.entity),
            world.get::<Model3d>(row.entity),
        ) else {
            return None;
        };
        let damage = world
            .get::<VehicleDamage>(row.entity)
            .filter(|d| !d.is_none());
        let known = self.cars.contains_key(&row.entity);
        let wanted = near || (damage.is_some() && (known || row.distance < WRECK_DISTANCE));
        if !wanted {
            // Elle ne laisse rien derrière elle.
            if let Some(old) = self.cars.remove(&row.entity)
                && let Some((_, models)) = old.wreck
            {
                self.retired[0].extend(models.into_iter().map(|m| m.1));
            }
            if row.distance > LAMP_DISTANCE {
                return None;
            }
            let (car, _) = self.kind(&model.model, seen, gpu, look.wait)?;
            let at = scene.instances.get(row.place)?.transform;
            if let Some(shine) = shine.filter(|_| car.lamps) {
                let clear = clear_lamps(world, row.entity);
                self.show_far(scene, &model.model, row, (shine, clear));
            }
            return Some((car.sockets, at));
        }
        let (car, paint) = self.kind(&model.model, seen, gpu, look.wait)?;
        let mut base = scene.instances.get(row.place).copied()?;
        if damage.is_none() && !car.moves() {
            return Some((car.sockets, base.transform));
        }
        let mut view = match self.cars.remove(&row.entity) {
            Some(view) if view.path == model.model => view,
            old => {
                let models = old.and_then(|o| o.wreck).map(|w| w.1);
                self.retired[0].extend(models.into_iter().flatten().map(|m| m.1));
                CarView {
                    path: model.model.clone(),
                    wreck: None,
                    pending: None,
                    before: None,
                    smoke_from: 0.0,
                    motion: Motion::default(),
                    mechanism: Mechanism::default(),
                }
            }
        };
        let (low, high) = body_box(&vehicle.params);
        let step = world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.05, |s| s.0);
        let ahead = world
            .get_resource::<OwnCar>()
            .filter(|o| o.entity == row.entity)
            .map_or(0.0, |o| o.ahead);
        let known_shocks = world.get::<BlackBox>(row.entity);
        let replay = Replay::of(known_shocks, scene.instant + ahead, step);
        // Tant que la tôle n'a pas assez plié, vitres et pièces sont celles d'avant le choc.
        let holds = replay.is_some_and(|r| r.holds());
        let wreck = damage.map(|d| {
            let mut dents: Vec<_> = d.sound_dents().copied().collect();
            if let Some(replay) = replay {
                replay.rewind(&mut dents);
            }
            let parts = view.before.as_ref().filter(|_| holds).unwrap_or(d);
            Wreck {
                dents,
                broken: parts.broken,
                loose: parts.loose,
                gone: parts.gone,
                cracks: (parts.cracks.iter().copied())
                    .filter(|c| c.is_finite())
                    .collect(),
                center: (low + high) * 0.5,
            }
        });
        if let (true, Some(id)) = (holds, world.get::<EntityId>(row.entity)) {
            let parts = view.before.as_ref().or(damage);
            self.holding
                .insert(*id, parts.map(|d| d.gone).unwrap_or_default());
        }
        self.fold(&mut view, &car, wreck.as_ref(), gpu, paint, look.wait);
        if !holds || view.before.is_none() {
            if known {
                self.burst(scene, &car, &view, damage, &base);
                let engine =
                    |d: Option<&VehicleDamage>| d.is_some_and(|d| d.engine != EngineTrouble::None);
                if engine(damage) && !engine(view.before.as_ref()) {
                    view.smoke_from = scene.time;
                }
            }
            view.before = Some(damage.cloned().unwrap_or_default());
        }
        if !car.blades().is_empty() && self.disc.is_none() {
            self.disc = ModelData::builtin("@cylindre")
                .and_then(|disc| gpu.1.load_dynamic_model(gpu.0, &disc, None).ok());
        }
        // Pneus mesurés, vus de près : ils s'écrasent, s'usent et se déforment.
        let soft = match vehicle.params.real_car() {
            Some(p) if p.has_measured_tyres() && row.distance < SQUASH_DISTANCE => {
                let soft = self.soft_wheels(&model.model, gpu, look.wait);
                let rims = soft.map(|w| w.map_or(squash::RIM, |w| w.1));
                view.motion.press(world, row.entity, p, rims);
                soft
            }
            _ => {
                view.motion.tyres = [squash::Shape::default(); 4];
                view.motion.jolt = 0.0;
                [None; 4]
            }
        };
        view.motion.advance(
            scene,
            world,
            (row.entity, row.distance),
            &vehicle.params,
            &base,
            (&car.wheels, car.blades(), piloted.contains(&row.entity)),
        );
        let own = world.get::<VehicleEquipment>(row.entity);
        let own = own.unwrap_or(&self.plain);
        let mechanics = world.get::<VehicleMechanics>(row.entity);
        let gap = HALF_PIXEL * row.distance;
        let rested = view.motion.rested(&vehicle.params, &car, gap);
        if car.plain
            && rested > REST
            && row.distance > WHOLE_DISTANCE
            && damage.is_none()
            && view.wreck.is_none()
            && mechanics.is_none_or(VehicleMechanics::is_hidden)
            && view.mechanism.is_shut(own)
        {
            self.cars.insert(row.entity, view);
            return Some((car.sockets, base.transform));
        }
        let none = Wreck::default();
        let shown = view.wreck.as_ref();
        let wreck = shown.map_or(&none, |w| &w.0);
        let models: &[(Slot, ModelId)] = match (shown, self.kinds.get(&model.model)) {
            (Some((_, models)), _) => models,
            (None, Some(Kind::Ready { whole, .. })) => whole,
            _ => &[],
        };
        // Une épave calcinée n'a plus de courant.
        let shine = shine.filter(|_| damage.is_none_or(|d| d.engine != EngineTrouble::Burnt));
        // La tôle noircit dans le feu.
        let burnt = match damage.map_or(EngineTrouble::None, |d| d.engine) {
            EngineTrouble::Burnt => 0.12,
            _ => 1.0,
        };
        let [r, g, b, a] = base.tint;
        base.tint = [r * burnt, g * burnt, b * burnt, a];
        let instant = scene.instant;
        let clear = clear_lamps(world, row.entity);
        let glass = world.get::<WornLook>(row.entity).map(|w| w.glass);
        let mut add = |model, transform, tint, material| {
            scene.instances.push(ModelInstance {
                model,
                transform,
                tint,
                material,
                ..base
            });
            scene.entities.push(row.entity);
            scene.instances.len() - 1
        };
        // La caisse penche sur ses ressorts ; les roues, elles, restent au sol.
        let car_at = base.transform;
        let body_at = car_at
            * Mat4::from_translation(
                Vec3::Y
                    * settle(
                        &vehicle.params,
                        car.wheels.iter().flatten().map(|w| (w.center.y, w.radius)),
                    ),
            )
            * view.motion.lean();
        let state = world.get::<VehicleState>(row.entity);
        let running = world
            .get::<VehicleLights>(row.entity)
            .is_some_and(|l| l.running);
        let drive = engine::drive(world, row.entity, vehicle, own, &view.motion);
        view.motion.bench(drive.rolled, own.pace());
        let dt = view.motion.dt;
        let hood = view.mechanism.hood.max(own.hood);
        let shown = (self.works).of(
            (world, row.entity, vehicle),
            &car,
            (own, mechanics),
            (hood, row.distance),
            gpu,
            look.wait,
        );
        let engine_rig = shown.as_ref().map_or(&car.rig, |s| &s.works.rig);
        view.mechanism.advance_both(
            (&car.rig, engine_rig),
            own,
            vehicle.params.real_car(),
            &drive,
            dt,
        );
        // La pluie ne tombe pas dans l'habitacle d'où l'on regarde.
        if row.distance < 0.5 * high.distance(low) {
            let middle = Mat4::from_translation((low + high) * 0.5);
            let half = (high - low).max(Vec3::splat(0.1)) * 0.5;
            let inside = (body_at * middle * Mat4::from_scale(half)).inverse();
            if look.eyes.iter().any(|eye| {
                let at = inside.transform_point3(*eye).abs();
                at.max_element() < 1.0
            }) {
                scene.cabin = Some(inside);
            }
        }
        let sweeps: Vec<_> = view.mechanism.sweeps(&car.rig).collect();
        for s in sweeps.into_iter().filter(|_| row.distance < WIPE_DISTANCE) {
            scene.wipers.push(se_render::WiperArm {
                pivot: body_at.transform_point3(s.pivot),
                axis: body_at.transform_vector3(s.axis).normalize_or_zero(),
                arm: body_at.transform_vector3(s.arm),
                most: s.most,
                turn: s.turn,
                speed: s.speed,
            });
        }
        let turned_on = |role: Role, angle: f32| {
            let Some((point, axis)) = car.hinge(role, wreck) else {
                return Mat4::IDENTITY;
            };
            Mat4::from_translation(point)
                * Mat4::from_axis_angle(axis, angle)
                * Mat4::from_translation(-point)
        };
        let lid = |trunk: bool| {
            let role = if trunk { Role::Trunk } else { Role::Hood };
            turned_on(role, view.mechanism.lid_angle(trunk))
        };
        let part_at = |slot: Slot| match slot {
            Slot::Lid { trunk, .. } | Slot::Glowing(_, On::Lid(trunk)) => body_at * lid(trunk),
            // Une portière tourne sur sa charnière.
            Slot::Door { index, .. } | Slot::Glowing(_, On::Door(index)) => {
                let asked = view.mechanism.door_angle(index);
                body_at * turned_on(DOORS[index], view.motion.doors[index].max(asked))
            }
            Slot::Hanging(role) | Slot::Glowing(_, On::Hanging(role)) => {
                let turn = swing(role, view.motion.speed, instant, row.entity);
                body_at * turned_on(role, turn)
            }
            _ => body_at,
        };
        // Place des roues : elles braquent sur leur vrai axe quand le modèle en a un.
        let sunk = body_at.w_axis.y - car_at.w_axis.y;
        let hubs: [Mat4; 4] = std::array::from_fn(|i| {
            let Some(wheel) = car.wheels[i] else {
                return Mat4::IDENTITY;
            };
            let role = Role::WHEELS[i];
            let seat = wheel.center;
            let mut at = bent(seat, &wreck.dents, wreck.center);
            at.y = seat.y;
            let steer = if i < 2 { view.motion.steer } else { 0.0 };
            // Une roue touchée se couche.
            let lean = if wreck.loose.has(role) || wreck.broken.has(role) {
                0.2 * seat.x.signum()
            } else {
                0.0
            };
            // La levée se mesure depuis la caisse, qui a pu se poser plus bas.
            let lift = view.motion.sink[i] - sunk;
            Mat4::from_translation(at - seat + Vec3::Y * sunk)
                * car.rig.hub(i, seat, lift, steer)
                * Mat4::from_translation(seat)
                * Mat4::from_rotation_z(lean)
                * Mat4::from_translation(-seat)
        });
        let to_body = body_at.inverse() * car_at;
        let around = Around {
            hubs: hubs.map(|h| to_body * h),
            hood: lid(false),
            trunk: lid(true),
        };
        // Vue éclatée : la carrosserie et les carters deviennent un voile.
        let open_view = works::is_open(own, mechanics);
        let veil = open_view.then(|| MaterialOverride {
            shading: ShadingModel::Veil,
            base_color: VEIL,
            roughness: 0.25,
            ..MaterialOverride::default()
        });
        let paint = |tint: [f32; 4]| match veil {
            Some(_) => ([1.0; 4], veil),
            None => (tint, base.material),
        };
        // À travers une voiture ouverte, une vraie vitre coûterait un reflet de plus par couche.
        let window = |distance: f32| {
            if open_view {
                paint(base.tint)
            } else {
                pane(&car, &base, distance, glass)
            }
        };
        let shell = paint(base.tint);
        let mut body = None;
        // Un groupe montré seul : la voiture disparaît.
        let alone = shown.is_some() && mechanics.is_some_and(|m| m.focus.is_some());
        for (slot, id) in models {
            if alone && *slot != Slot::Body {
                continue;
            }
            match *slot {
                Slot::StandIn if shown.is_some() => {}
                Slot::StandIn => {
                    let (tint, material) = paint(base.tint);
                    add(*id, body_at, tint, material);
                }
                // La mécanique calculée prend la place de celle du modèle.
                Slot::Casing | Slot::Block if shown.is_some() => {}
                Slot::Moving(i)
                    if shown.is_some()
                        && car.rig.items[i].part.on_engine()
                        && car.rig.has_engine() => {}
                Slot::Body => body = Some(*id),
                Slot::Glass | Slot::Door { glass: true, .. } | Slot::Lid { glass: true, .. } => {
                    let (tint, material) = window(row.distance);
                    add(*id, part_at(*slot), tint, material);
                }
                Slot::Moving(i) => {
                    let item = &car.rig.items[i];
                    let (part, cut) = (item.part, open_view);
                    let open = cut || view.mechanism.hood > 0.0;
                    if row.distance > part.seen_from()
                        || part.inside() && !cut
                        || part.on_engine() && !open && row.distance > BAY_DISTANCE
                    {
                        continue;
                    }
                    let carrier = match car.holder(item.holder) {
                        role if wreck.loose.has(role) => part_at(Slot::Hanging(role)),
                        Role::Hood => part_at(Slot::Lid {
                            trunk: false,
                            glass: false,
                        }),
                        Role::Trunk => part_at(Slot::Lid {
                            trunk: true,
                            glass: false,
                        }),
                        role => match DOORS.iter().position(|d| *d == role) {
                            Some(index) => part_at(Slot::Door {
                                index,
                                glass: false,
                            }),
                            None => body_at,
                        },
                    };
                    // Une pièce du modèle posée dans la mécanique calculée, à la place de la sienne.
                    let lent = shown.as_ref().filter(|_| !car.rig.has_engine());
                    let lent =
                        lent.and_then(|s| Some((&s.works.rig, s.works.rig.index(&item.name)?)));
                    let pose = match lent {
                        Some((rig, j)) => view.mechanism.pose(rig, j, &around),
                        None => view.mechanism.pose(&car.rig, i, &around),
                    };
                    if matches!(part, Part::Window(_)) {
                        let (tint, material) = window(row.distance);
                        add(*id, carrier * pose, tint, material);
                        continue;
                    }
                    let moved = bent(item.pivot, &wreck.dents, wreck.center) - item.pivot;
                    let at = carrier * Mat4::from_translation(moved) * pose;
                    let (tint, material) = match part {
                        p if p.on_body() => paint(base.tint),
                        _ => ([1.0; 4], base.material),
                    };
                    add(*id, at, tint, material);
                }
                Slot::Casing | Slot::Block => {
                    let (tint, material) = match slot {
                        Slot::Casing => paint([1.0; 4]),
                        _ => ([1.0; 4], base.material),
                    };
                    let at = body_at * view.mechanism.rocked(&car.rig);
                    add(*id, at, tint, material);
                }
                Slot::Frame => {
                    add(*id, body_at, [1.0; 4], base.material);
                }
                Slot::Turning(detail) => {
                    let turn = car.axles.get(&detail).map_or(Mat4::IDENTITY, |axle| {
                        let params = &vehicle.params;
                        let moved = bent(axle.pivot, &wreck.dents, wreck.center) - axle.pivot;
                        Mat4::from_translation(moved)
                            * turned(detail, axle, &view.motion, params, state, running)
                    });
                    let (tint, material) = paint(base.tint);
                    add(*id, body_at * turn, tint, material);
                }
                Slot::Glowing(detail, _) => {
                    // La peinture posée sur la voiture ne couvre pas ses feux.
                    let material = shine.map_or(lit(0.0), |s| s.material(detail, clear));
                    add(*id, part_at(*slot), [1.0; 4], Some(material));
                }
                Slot::Door { .. } | Slot::Lid { .. } | Slot::Hanging(_) => {
                    let (tint, material) = paint(base.tint);
                    add(*id, part_at(*slot), tint, material);
                }
                Slot::Wheel(_) | Slot::Hub(_) | Slot::Blades(_) => {}
            }
        }
        // Les roues ne plient pas : toujours celles du modèle intact.
        let mut wheels = Vec::new();
        let mut pressed = Vec::new();
        if let Some(Kind::Ready { whole, .. }) = self.kinds.get(&model.model) {
            for (slot, id) in whole {
                if alone {
                    break;
                }
                if let Slot::Blades(i) = *slot {
                    let blades = &car.blades()[i];
                    let blur = view.motion.blades.blur(blades);
                    let turn = view.motion.blades.turns.get(i).copied().unwrap_or(0.0);
                    let hub = body_at * Mat4::from_translation(blades.center);
                    let (seat, axis) = (blades.center, blades.axis);
                    let [r, g, b, a] = base.tint;
                    let index = add(
                        *id,
                        Rolling::pose(&hub, turn, seat, axis),
                        [r, g, b, a * (1.0 - 0.75 * blur)],
                        base.material,
                    );
                    wheels.push(Rolling {
                        index,
                        hub,
                        turn,
                        seat,
                        axis,
                    });
                    if let Some(disc) = self.disc.filter(|_| blur > 0.01) {
                        let wide = blades.radius * 2.0;
                        let flat = hub
                            * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, axis))
                            * Mat4::from_scale(Vec3::new(wide, 0.01, wide));
                        // Matière transparente : elle ne jette pas l'ombre d'une plaque.
                        let haze = MaterialOverride {
                            base_color: [0.08, 0.08, 0.09, 0.3 * blur],
                            roughness: 0.9,
                            ..MaterialOverride::default()
                        };
                        add(disc, flat, [1.0; 4], Some(haze));
                    }
                    continue;
                }
                let (Slot::Wheel(i) | Slot::Hub(i)) = *slot else {
                    continue;
                };
                let role = Role::WHEELS[i];
                if car.wheels[i].is_none() {
                    // Étrier sans roue : il suit la caisse.
                    add(*id, body_at, base.tint, base.material);
                    continue;
                }
                let Some(wheel) = car.wheels[i].filter(|_| !wreck.gone.has(role)) else {
                    continue;
                };
                let seat = wheel.center;
                let hub = car_at * hubs[i] * Mat4::from_translation(seat);
                let turn = match slot {
                    Slot::Wheel(_) => view.motion.turn[i],
                    _ => 0.0,
                };
                let pose = Rolling::pose(&hub, turn, seat, Vec3::X);
                let tyre = soft[i].filter(|_| matches!(slot, Slot::Wheel(_)));
                let index = add(tyre.map_or(*id, |t| t.0), pose, base.tint, base.material);
                if let Some((_, rim)) = tyre {
                    let (shape, side) = (view.motion.tyres[i], seat.x.signum());
                    pressed.push((index, shape, (wheel, rim), turn, side));
                }
                if matches!(slot, Slot::Wheel(_)) {
                    wheels.push(Rolling {
                        index,
                        hub,
                        turn,
                        seat,
                        axis: Vec3::X,
                    });
                }
            }
        }
        scene.wheels.append(&mut wheels);
        for (index, shape, (wheel, rim), turn, side) in pressed {
            let start = scene.joint_palette.len() as u32;
            let turn = turn.rem_euclid(std::f64::consts::TAU) as f32;
            shape.bones((&wheel, rim), turn, side, &mut scene.joint_palette);
            if let Some(tyre) = scene.instances.get_mut(index) {
                tyre.joints = Some([start, squash::BONES as u32]);
            }
        }
        // Ceux qui sont à bord penchent avec la caisse.
        let shift = body_at * car_at.inverse();
        for (_, place, aboard) in riders.iter().filter(|r| r.0 == row.entity) {
            if let Some(rider) = scene.instances.get_mut(*place) {
                let moved = shift * rider.transform;
                rider.transform = rider.transform + (moved - rider.transform) * *aboard;
            }
        }
        if let (Some(id), Some(slot)) = (body, scene.instances.get_mut(row.place)) {
            slot.model = id;
            (slot.tint, slot.material) = shell;
            slot.transform = body_at;
            if alone {
                // Son rang dans l'image reste pris : réduite à rien, elle ne dessine aucun pixel.
                slot.transform *= Mat4::from_scale(Vec3::splat(1e-5));
            }
        }
        if let Some(shown) = &shown {
            if self.ball.is_none() {
                let ball = ModelData::builtin("@sphere");
                self.ball = ball.and_then(|b| {
                    gpu.1
                        .load_part_model(gpu.0, &b, PartDetail::default(), None)
                        .ok()
                });
            }
            let ball = self.ball;
            self.works.draw(
                scene,
                shown,
                (row.entity, &base),
                &car,
                (own, mechanics),
                (&view.mechanism, &around, drive.gear),
                (body_at, look.nearest(body_at.w_axis.truncate())),
                ball,
                (seen.asset_root, gpu),
            );
        }
        if let Some(damage) = damage.filter(|_| !holds) {
            // La fumée monte en deux secondes, elle n'est pas là d'un coup.
            let risen = ((scene.time - view.smoke_from) / 2.0).clamp(0.0, 1.0);
            trouble(scene, row, (damage.engine, risen), &car, &car_at, fires);
        }
        let sockets = car.lit_sockets(wreck);
        self.cars.insert(row.entity, view);
        Some((sockets, body_at))
    }

    /// Feux qui éblouissent de loin : une boule par feu, d'une taille constante à l'image.
    fn show_halos(
        &mut self,
        scene: &mut Scene3d,
        row: &Row,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
        halos: Vec<Halo>,
    ) {
        if halos.is_empty() {
            return;
        }
        if self.ball.is_none() {
            let ball = ModelData::builtin("@sphere");
            self.ball = ball.and_then(|b| {
                three
                    .load_part_model(gpu, &b, PartDetail::default(), None)
                    .ok()
            });
        }
        let (Some(model), Some(base)) = (self.ball, scene.instances.get(row.place).copied()) else {
            return;
        };
        for halo in halos {
            // La boule du moteur fait un mètre de large.
            let size = Mat4::from_scale(Vec3::splat(2.0 * halo.radius));
            scene.instances.push(ModelInstance {
                model,
                transform: Mat4::from_translation(halo.at) * size,
                tint: [1.0; 4],
                material: Some(halo.material),
                ..base
            });
            scene.entities.push(row.entity);
        }
    }

    /// Voiture lointaine : un seul modèle, feux éteints, et ses feux par-dessus.
    fn show_far(
        &self,
        scene: &mut Scene3d,
        path: &str,
        row: &Row,
        (shine, clear): (Shine, [f32; 2]),
    ) {
        let (Some(Kind::Ready { whole, .. }), Some(base)) =
            (self.kinds.get(path), scene.instances.get_mut(row.place))
        else {
            return;
        };
        match &mut base.material {
            None => base.material = Some(lit(0.0)),
            // Usée ou salie, elle garde les couleurs de son modèle, pas ses feux allumés.
            Some(m) if m.keep_model_color => m.glow = 0.0,
            Some(_) => {}
        }
        let base = *base;
        // Un peu plus grands que la voiture : ils passent devant la même surface éteinte.
        let out = base.transform * Mat4::from_scale(Vec3::splat(1.008));
        for (slot, id) in whole {
            let Slot::Glowing(detail @ Detail::Lamp(_), _) = *slot else {
                continue;
            };
            scene.instances.push(ModelInstance {
                model: *id,
                transform: out,
                tint: [1.0; 4],
                material: Some(shine.material(detail, clear)),
                ..base
            });
            scene.entities.push(row.entity);
        }
    }

    /// Met à jour la forme pliée de la voiture.
    fn fold(
        &mut self,
        view: &mut CarView,
        car: &Arc<CarModel>,
        wreck: Option<&Wreck>,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
        paint: ModelId,
        wait: bool,
    ) {
        let Some(wreck) = wreck.filter(|w| {
            let same = Wreck {
                center: w.center,
                ..Wreck::default()
            };
            **w != same
        }) else {
            // Réparée, ou seul le moteur est touché.
            view.pending = None;
            if let Some((_, models)) = view.wreck.take() {
                self.retired[0].extend(models.into_iter().map(|m| m.1));
            }
            return;
        };
        let shown = view.wreck.as_ref().is_some_and(|(w, _)| w == wreck);
        if !shown && view.pending.is_none() {
            let jobs = self.cars.values().filter(|c| c.pending.is_some()).count();
            if jobs < MAX_JOBS || wait {
                let (car, wanted) = (car.clone(), wreck.clone());
                view.pending = later(move || car.wrecked(&wanted)).map(|job| (wreck.clone(), job));
            }
        }
        let Some((_, job)) = &view.pending else {
            return;
        };
        let shapes = match ready(job, wait) {
            Ok(None) => return,
            Ok(Some(shapes)) => shapes,
            Err(()) => {
                view.pending = None;
                return;
            }
        };
        let Some((done, _)) = view.pending.take() else {
            return;
        };
        // Chaque pièce garde son emplacement d'une forme à la suivante.
        let mut old = view.wreck.take().map(|w| w.1).unwrap_or_default();
        let mut models = Vec::new();
        for (slot, data) in shapes {
            let own = old.iter().position(|m| m.0 == slot);
            let free = own
                .map(|i| old.swap_remove(i).1)
                .or_else(|| self.free.pop());
            match three.load_dynamic_model_like(gpu, &data, free, paint) {
                Ok(id) => models.push((slot, id)),
                Err(_) => self.retired[0].extend(free),
            }
        }
        self.retired[0].extend(old.into_iter().map(|m| m.1));
        view.wreck = Some((done, models));
    }

    /// Éclats de ce qui vient de casser.
    fn burst(
        &mut self,
        scene: &Scene3d,
        car: &CarModel,
        view: &CarView,
        damage: Option<&VehicleDamage>,
        base: &ModelInstance,
    ) {
        let (Some(before), Some(now)) = (&view.before, damage) else {
            return;
        };
        for role in now.broken.iter() {
            if before.broken.has(role) || !(role.is_glass() || role.is_light()) {
                continue;
            }
            let Some(place) = car.place(role) else {
                continue;
            };
            let size = (place.high - place.low).max(Vec3::splat(0.05));
            let area = size.x.max(size.z) * size.y;
            // Un pare-brise feuilleté se fissure : il ne lâche que quelques éclats.
            let share = if role == Role::Windshield { 0.1 } else { 1.0 };
            self.count += 1;
            let at = base.transform.transform_point3(place.center());
            let ahead = base.transform.transform_vector3(Vec3::NEG_Z);
            let speed = view.motion.speed;
            self.shards.push(Shards {
                born: scene.instant,
                origin: scene.origin,
                system: ParticleSystem {
                    key: 0xCA55_0000_0000_0000 | self.count,
                    transform: Mat4::from_translation(at),
                    params: ParticleParams {
                        rate: 0.0,
                        max_particles: 400,
                        burst: ((area * 500.0 * share) as u32).clamp(12, 400),
                        start: scene.time,
                        lifetime: [2.0, 3.8],
                        speed: [0.6 + speed.abs() * 0.3, 2.5 + speed.abs() * 0.8],
                        direction: (ahead * speed.signum() * speed.abs().min(20.0) * 0.2 + Vec3::Y)
                            .normalize_or(Vec3::Y),
                        spread: 55.0,
                        gravity: Vec3::NEG_Y * se_vehicle::GRAVITY,
                        drag: 0.4,
                        shape: EmitterKind::Sphere,
                        radius: 0.5 * size.x.max(size.z).min(1.0),
                        size: [0.012, 0.010],
                        color_start: [0.75, 0.85, 0.85, 0.9],
                        color_end: [0.7, 0.8, 0.8, 0.6],
                        additive: false,
                        lit: true,
                        collide: true,
                        bounce: 0.25,
                        friction: 0.6,
                        seed: self.count as u32,
                        ..ParticleParams::default()
                    },
                },
            });
        }
    }

    /// Pièces tombées.
    fn show_fallen(
        &mut self,
        scene: &mut Scene3d,
        world: &mut World,
        gpu: &mut (&GpuContext, &mut Renderer3d),
        seen: &Seen<'_>,
        look: &Look,
    ) {
        let mut found = world.query::<(Entity, &VehicleDebris)>();
        let list: Vec<(Entity, VehicleDebris)> = (found.iter(world))
            .filter(|(e, d)| self.fallen.get(e).is_none_or(|v| v.piece != **d))
            .map(|(e, d)| (e, d.clone()))
            .collect();
        for (entity, piece) in list {
            let old = self.fallen.insert(
                entity,
                FallenView {
                    piece,
                    model: None,
                    pending: None,
                },
            );
            self.retired[0].extend(old.and_then(|o| o.model));
        }
        let mut views = std::mem::take(&mut self.fallen);
        views.retain(|entity, view| {
            let keep = world.get::<VehicleDebris>(*entity).is_some();
            if !keep {
                self.retired[0].extend(view.model);
            }
            keep
        });
        // Dans un ordre stable, d'une image à l'autre.
        let mut order: Vec<Entity> = views.keys().copied().collect();
        order.sort_unstable();
        let mut jobs = views.values().filter(|v| v.pending.is_some()).count();
        for entity in order {
            let Some(view) = views.get_mut(&entity) else {
                continue;
            };
            if view.model.is_none() {
                let Some((car, paint)) = self.kind(&view.piece.model, seen, gpu, look.wait) else {
                    continue;
                };
                if view.pending.is_none() && (jobs < MAX_JOBS || look.wait) {
                    jobs += 1;
                    let d = view.piece.clone();
                    view.pending = later(move || {
                        let wreck = Wreck {
                            dents: d.dents.iter().filter(|d| d.is_sound()).copied().collect(),
                            gone: d.missing,
                            center: d.center,
                            ..Wreck::default()
                        };
                        car.fallen(d.part, &wreck, d.seat)
                    });
                }
                if let Some(job) = &view.pending
                    && let Ok(Some(data)) = ready(job, look.wait)
                {
                    view.pending = None;
                    let free = self.free.pop();
                    let (gpu, three) = &mut *gpu;
                    match three.load_dynamic_model_like(gpu, &data, free, paint) {
                        Ok(id) => view.model = Some(id),
                        Err(_) => self.retired[0].extend(free),
                    }
                }
            }
            let (Some(model), Ok(entity_ref)) = (view.model, world.get_entity(entity)) else {
                continue;
            };
            let held = view.piece.owner.and_then(|o| self.holding.get(&o));
            if held.is_some_and(|gone| !gone.has(view.piece.part)) {
                continue;
            }
            let place: Transform3d =
                interpolated_transform3d(&entity_ref, look.alpha).unwrap_or_default();
            let mut at = place.seen_from(scene.origin).matrix();
            if view.piece.part.wheel().is_some() {
                at *= Mat4::from_quat(WHEEL_TURN.inverse());
            }
            scene.instances.push(ModelInstance {
                tint: view.piece.tint,
                ..ModelInstance::new(model, at)
            });
            scene.entities.push(entity);
        }
        self.fallen = views;
    }
}

/// Lumière que les feux sales de `car` laissent passer, à l'avant et à l'arrière (phase 206).
fn clear_lamps(world: &World, car: Entity) -> [f32; 2] {
    world.get::<WornLook>(car).map_or([1.0; 2], |w| w.lamps)
}

/// Teinte et matériau d'une vitre : du vrai verre de près. `worn` : carte de sa saleté.
fn pane(
    car: &CarModel,
    base: &ModelInstance,
    distance: f32,
    worn: Option<u32>,
) -> ([f32; 4], Option<MaterialOverride>) {
    let glass = car
        .glass_color()
        .filter(|_| {
            // Une voiture salie garde ses vitres : seule une vraie matière les remplace.
            base.material.is_none_or(|m| m.keep_model_color) && distance < GLASS_DISTANCE
        })
        .map(|base_color| MaterialOverride {
            shading: ShadingModel::Glass,
            base_color,
            roughness: 0.04,
            opacity: 0.02,
            ior: 1.52,
            layers: base.material.map(|m| m.layers).unwrap_or_default(),
            wear: worn,
            ..MaterialOverride::default()
        });
    let tint = if glass.is_some() { [1.0; 4] } else { base.tint };
    (tint, glass.or(base.material))
}

/// Angle (rad) d'une pièce qui pend, à `speed` (m/s).
fn swing(role: Role, speed: f32, instant: f64, entity: Entity) -> f32 {
    // Chacune bat à son rythme.
    let phase = f64::from(entity.index_u32() * 7 + role as u32 * 3);
    let beat = (instant * 11.0 + phase).sin() as f32;
    let quick = (speed.abs() / 25.0).min(1.0);
    match role {
        // Le vent relève le capot, et rabat le hayon.
        Role::Hood => 0.14 + 0.75 * quick * f32::from(speed > 0.0) + 0.06 * quick * beat,
        Role::Trunk => 0.5 - 0.35 * quick + 0.05 * quick * beat,
        r if r.is_door() => 0.45 - 0.3 * quick + 0.08 * quick.min(0.5) * beat,
        Role::BumperFront | Role::BumperRear => 0.16 + 0.03 * quick * beat,
        _ => 0.12 + 0.03 * quick * beat,
    }
}

/// Fumée ou feu du moteur ; `risen` : part de la fumée déjà montée.
fn trouble(
    scene: &mut Scene3d,
    row: &Row,
    (engine, risen): (EngineTrouble, f32),
    car: &CarModel,
    at: &Mat4,
    fires: &mut usize,
) {
    if engine == EngineTrouble::None || row.distance > 400.0 {
        return;
    }
    let (low, high) = (car.low, car.high);
    let bay = car.place(Role::Hood).map_or_else(
        || Vec3::new(0.0, low.y + (high.y - low.y) * 0.65, low.z * 0.7),
        |p| Vec3::new(p.center().x, p.low.y, p.center().z),
    );
    let place = at.transform_point3(bay);
    let key = row.entity.to_bits() ^ 0x5E0C_A500_0000_0000;
    let fire = engine == EngineTrouble::Fire;
    if fire && *fires < MAX_FIRES && row.distance < 120.0 {
        *fires += 1;
        let effect = se_ecs::SmokeFire {
            power: 2500.0,
            radius: Some(0.55),
            soot: 0.12,
            size: Some([5.0, 8.0, 5.0]),
            ..se_ecs::SmokeFire::default()
        };
        let wind = scene
            .wind
            .as_ref()
            .map_or(Vec3::ZERO, |w| w.mean_at(place + Vec3::Y * 2.0));
        scene.volumes.extend(crate::smoke_fire::volume_system(
            (key, place),
            &effect,
            (0.0, None),
            wind,
        ));
        return;
    }
    let (rate, dark, alpha, size) = match engine {
        // Vapeur du radiateur percé.
        EngineTrouble::Smoke => (26.0, 0.62, 0.30, [0.22, 1.5]),
        EngineTrouble::Burnt => (7.0, 0.10, 0.22, [0.25, 1.4]),
        _ => (45.0, 0.03, 0.6, [0.45, 2.6]),
    };
    scene.particles.push(ParticleSystem {
        key,
        transform: Mat4::from_translation(place),
        params: ParticleParams {
            rate,
            max_particles: 240,
            lifetime: [1.8, 3.4],
            speed: [0.7, 1.6],
            spread: 16.0,
            drag: 0.5,
            gravity: Vec3::Y * 0.35,
            turbulence: 1.2,
            shape: EmitterKind::Disk,
            radius: 0.3,
            size,
            color_start: [dark, dark, dark, alpha * risen],
            color_end: [dark, dark, dark, 0.0],
            additive: false,
            lit: true,
            soft: 0.4,
            seed: row.entity.index_u32(),
            ..ParticleParams::default()
        },
    });
    if fire {
        scene.particles.push(ParticleSystem {
            key: key ^ 1,
            transform: Mat4::from_translation(place),
            params: ParticleParams {
                rate: 70.0,
                max_particles: 120,
                lifetime: [0.35, 0.8],
                speed: [1.2, 2.6],
                spread: 14.0,
                shape: EmitterKind::Disk,
                radius: 0.4,
                size: [0.5, 0.12],
                color_start: [1.0, 0.45, 0.1, 0.8],
                color_end: [0.8, 0.1, 0.02, 0.0],
                intensity: 5.0,
                seed: row.entity.index_u32(),
                ..ParticleParams::default()
            },
        });
    }
}
