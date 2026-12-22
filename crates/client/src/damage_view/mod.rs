//! Voitures à l'écran : roues qui tournent, braquent et suivent la route, caisse qui plonge,
//! se cabre et prend du roulis ; volant, compteurs et feux.
//!
//! Le modèle (fichier de Blender ou véhicule de l'atelier) est découpé une seule fois, d'après
//! les noms de ses objets. De loin, une voiture reste un seul modèle.

mod lamps;
mod pieces;
mod wheels;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::With;
use bevy_ecs::world::World;
use glam::{Mat4, Vec3};
use se_ecs::Model3d;
use se_render::{
    GpuContext, LightProfileId, LodBuild, LodLevel, MaterialOverride, ModelData, ModelId,
    ModelInstance, Renderer3d, ShadingModel, build_lods,
};
use se_vehicle::damage::Detail;
use se_vehicle::damage::details::axles;
use se_vehicle::{Vehicle, VehicleLights, VehicleParams, VehicleState};

use crate::model_cache::ModelCache;
use crate::view3d::Scene3d;
use lamps::{Halo, Shine, Torches, beam_profile, halos, is_dark, lit, shine_of, turned};
use pieces::{CarModel, Slot, Wheel};
use wheels::Motion;
pub(crate) use wheels::Rolling;

/// Au-delà (m), une voiture est dessinée d'un seul bloc : on ne voit plus ses roues
/// tourner.
const ROLL_DISTANCE: f32 = 70.0;
/// Voitures aux roues animées, au plus.
const MAX_ROLLING: usize = 24;
/// Vitres dessinées en vrai verre jusqu'à cette distance (m).
const GLASS_DISTANCE: f32 = 30.0;
/// Au-delà (m), les feux d'une voiture ne sont plus dessinés un par un.
const LAMP_DISTANCE: f32 = 400.0;
/// D'où et quand on regarde.
pub(crate) struct Look {
    eyes: Vec<Vec3>,
    /// Image unique (capture) : attendre les pièces au lieu de les montrer plus tard.
    wait: bool,
}

impl Look {
    /// `eye` : caméra choisie hors de la scène, sinon celles de la scène.
    pub(crate) fn of(scene: &Scene3d, eye: Option<Vec3>, wait: bool) -> Self {
        let mut eyes: Vec<Vec3> = scene.views.iter().map(|v| v.1.position).collect();
        if let Some(eye) = eye {
            eyes = vec![eye];
        } else if eyes.is_empty() {
            eyes.extend(scene.camera.map(|c| c.position));
        }
        Self { eyes, wait }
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
    pub(crate) by_path: &'a HashMap<String, ModelId>,
    pub(crate) asset_root: &'a Path,
    pub(crate) kept: &'a mut ModelCache,
}

/// Formes d'une voiture et leurs niveaux de détail.
type Shapes = Vec<(Slot, ModelData, Vec<LodLevel>)>;

/// Modèle découpé d'un fichier.
enum Kind {
    Loading(Receiver<Option<(Arc<CarModel>, Shapes)>>),
    Ready {
        car: Arc<CarModel>,
        whole: Vec<(Slot, ModelId)>,
    },
    /// Sans roues à part : il reste tel quel.
    Unfit,
}

/// Ce que l'image retient d'un véhicule.
struct CarView {
    path: String,
    motion: Motion,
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
}

/// Voiture de l'image.
struct Row {
    entity: Entity,
    place: usize,
    distance: f32,
}

fn later<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<Receiver<T>> {
    let (send, receive) = channel();
    std::thread::Builder::new()
        .name("carrosserie".to_owned())
        .spawn(move || {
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

fn open(file: &Path) -> Option<(Arc<CarModel>, Shapes)> {
    let data = crate::view3d::load_model_data(file).ok()?;
    let axles = std::fs::read(file).map(|b| axles(&b)).unwrap_or_default();
    let car = Arc::new(CarModel::new(data, axles)?);
    let whole = (car.whole().into_iter())
        .map(|(slot, data)| {
            let lods = build_lods(&data, LodBuild::default());
            (slot, data, lods)
        })
        .collect();
    Some((car, whole))
}

/// Hauteur (m) à ajouter à la caisse pour qu'à l'arrêt ses roues, telles que le modèle les
/// place, touchent le sol : l'origine d'un modèle de Blender n'est pas toujours à la garde au
/// sol simulée.
fn settle(params: &VehicleParams, wheels: &[Option<Wheel>; 4]) -> f32 {
    let height = match params {
        VehicleParams::Car(p) => p.ride_height,
        VehicleParams::RealCar(p) => p.ride_height,
        _ => return 0.0,
    };
    let gaps = wheels
        .iter()
        .flatten()
        .map(|w| w.radius - w.center.y - height);
    let count = gaps.clone().count().max(1) as f32;
    (gaps.sum::<f32>() / count).clamp(-0.15, 0.15)
}

impl CarViews {
    /// Remplace chaque voiture proche par sa caisse, ses vitres et ses roues. Un modèle qui ne se découpe pas reste tel quel.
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
        if rows.is_empty() && self.cars.is_empty() {
            return;
        }
        rows.sort_by(|a, b| {
            let order = a.distance.total_cmp(&b.distance);
            order.then(a.entity.cmp(&b.entity))
        });
        let here: HashSet<Entity> = rows.iter().map(|r| r.entity).collect();
        self.cars.retain(|e, _| here.contains(e));
        let near = (rows.iter())
            .filter(|r| r.distance < ROLL_DISTANCE)
            .take(MAX_ROLLING)
            .count();
        let dark = is_dark(world, scene);
        if dark && self.beams.is_none() {
            let load = |high| gpu.1.add_light_profile(gpu.0, beam_profile(high));
            self.beams = Some([false, true].map(load));
        }
        let mut torches = Torches {
            profiles: self.beams.unwrap_or_default(),
            ..Torches::default()
        };
        for (i, row) in rows.iter().enumerate() {
            let shine = world
                .get::<Vehicle>(row.entity)
                .and_then(|v| shine_of(world, row.entity, v, dark, scene.instant));
            let at = self.show(scene, world, &mut gpu, (&seen, &look), row, i < near, shine);
            if let (Some((car, at)), Some(shine)) = (at, shine) {
                let who = (row.entity, row.distance);
                torches.add(scene, who, at, &car.sockets, shine);
                if let Some(eye) = look.nearest(at.w_axis.truncate()) {
                    let halos = halos(&at, &car.sockets, shine, eye);
                    self.show_halos(scene, row, &mut gpu, halos);
                }
            }
        }
    }

    /// Modèle découpé de `path`, demandé la première fois.
    fn kind(
        &mut self,
        path: &str,
        seen: &Seen<'_>,
        (gpu, three): &mut (&GpuContext, &mut Renderer3d),
        wait: bool,
    ) -> Option<Arc<CarModel>> {
        if !self.kinds.contains_key(path) {
            let file = if path.starts_with('@') {
                PathBuf::from(path)
            } else {
                se_core::asset_path(seen.asset_root, path)
            };
            let job = later(move || open(&file));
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
                    for (slot, data, lods) in shapes {
                        let Ok(id) = three.load_part_model(gpu, &data, lods, paint) else {
                            break;
                        };
                        paint.get_or_insert(id);
                        whole.push((slot, id));
                    }
                    Kind::Ready { car, whole }
                }
                Ok(Some(None)) | Err(()) => Kind::Unfit,
            };
        }
        match kind {
            Kind::Ready { car, .. } => Some(car.clone()),
            _ => None,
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
        near: bool,
        shine: Option<Shine>,
    ) -> Option<(Arc<CarModel>, Mat4)> {
        let (Some(vehicle), Some(model)) = (
            world.get::<Vehicle>(row.entity),
            world.get::<Model3d>(row.entity),
        ) else {
            return None;
        };
        let whole_id = seen.by_path.get(&model.model).copied();
        // L'image précédente a pu laisser une autre forme à cette place.
        if let (Some(id), Some(slot)) = (whole_id, scene.instances.get_mut(row.place)) {
            slot.model = id;
        }
        if !near {
            self.cars.remove(&row.entity);
            if row.distance > LAMP_DISTANCE {
                return None;
            }
            let car = self.kind(&model.model, seen, gpu, look.wait)?;
            let at = scene.instances.get(row.place)?.transform;
            if let Some(shine) = shine.filter(|_| car.lamps) {
                self.show_far(scene, &model.model, row, shine);
            }
            return Some((car, at));
        }
        let car = self.kind(&model.model, seen, gpu, look.wait)?;
        let base = scene.instances.get(row.place).copied()?;
        let mut view = match self.cars.remove(&row.entity) {
            Some(view) if view.path == model.model => view,
            _ => CarView {
                path: model.model.clone(),
                motion: Motion::default(),
            },
        };
        view.motion.advance(
            scene,
            world,
            (row.entity, row.distance),
            &vehicle.params,
            &base,
            &car.wheels,
        );
        let models: &[(Slot, ModelId)] = match self.kinds.get(&model.model) {
            Some(Kind::Ready { whole, .. }) => whole,
            _ => &[],
        };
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
            * Mat4::from_translation(Vec3::Y * settle(&vehicle.params, &car.wheels))
            * view.motion.lean();
        let state = world.get::<VehicleState>(row.entity);
        let running = world
            .get::<VehicleLights>(row.entity)
            .is_some_and(|l| l.running);
        let mut body = None;
        let mut wheels = Vec::new();
        for (slot, id) in models {
            match *slot {
                Slot::Body => body = Some(*id),
                Slot::Glass => {
                    let glass = car
                        .glass_color()
                        .filter(|_| base.material.is_none() && row.distance < GLASS_DISTANCE)
                        .map(|base_color| MaterialOverride {
                            shading: ShadingModel::Glass,
                            base_color,
                            roughness: 0.04,
                            opacity: 0.02,
                            ior: 1.52,
                            ..MaterialOverride::default()
                        });
                    let tint = if glass.is_some() { [1.0; 4] } else { base.tint };
                    add(*id, body_at, tint, glass.or(base.material));
                }
                Slot::Turning(detail) => {
                    let turn = car.axles.get(&detail).map_or(Mat4::IDENTITY, |axle| {
                        let params = &vehicle.params;
                        turned(detail, axle, &view.motion, params, state, running)
                    });
                    add(*id, body_at * turn, base.tint, base.material);
                }
                Slot::Glowing(detail) => {
                    // La peinture posée sur la voiture ne couvre pas ses feux.
                    let material = shine.map(|s| s.material(detail));
                    add(*id, body_at, [1.0; 4], material);
                }
                Slot::Wheel(i) | Slot::Hub(i) => {
                    let Some(wheel) = car.wheels[i] else {
                        // Étrier sans roue : il suit la caisse.
                        add(*id, body_at, base.tint, base.material);
                        continue;
                    };
                    let seat = wheel.center;
                    let steer = if i < 2 { view.motion.steer } else { 0.0 };
                    let hub = car_at
                        * Mat4::from_translation(seat + Vec3::Y * view.motion.sink[i])
                        * Mat4::from_rotation_y(steer);
                    let rolls = matches!(slot, Slot::Wheel(_));
                    let turn = if rolls { view.motion.turn[i] } else { 0.0 };
                    let pose = Rolling::pose(&hub, turn, seat);
                    let index = add(*id, pose, base.tint, base.material);
                    if rolls {
                        wheels.push(Rolling {
                            index,
                            hub,
                            turn,
                            seat,
                        });
                    }
                }
            }
        }
        scene.wheels.append(&mut wheels);
        if let (Some(id), Some(slot)) = (body, scene.instances.get_mut(row.place)) {
            slot.model = id;
            slot.transform = body_at;
        }
        self.cars.insert(row.entity, view);
        Some((car, body_at))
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
            self.ball = ball.and_then(|b| three.load_part_model(gpu, &b, Vec::new(), None).ok());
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
    fn show_far(&self, scene: &mut Scene3d, path: &str, row: &Row, shine: Shine) {
        let (Some(Kind::Ready { whole, .. }), Some(base)) =
            (self.kinds.get(path), scene.instances.get_mut(row.place))
        else {
            return;
        };
        if base.material.is_none() {
            base.material = Some(lit(0.0));
        }
        let base = *base;
        // Un peu plus grands que la voiture : ils passent devant la même surface éteinte.
        let out = base.transform * Mat4::from_scale(Vec3::splat(1.008));
        for (slot, id) in whole {
            let Slot::Glowing(detail @ Detail::Lamp(_)) = *slot else {
                continue;
            };
            scene.instances.push(ModelInstance {
                model: *id,
                transform: out,
                tint: [1.0; 4],
                material: Some(shine.material(detail)),
                ..base
            });
            scene.entities.push(row.entity);
        }
    }
}
