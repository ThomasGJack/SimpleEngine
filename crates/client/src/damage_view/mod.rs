//! Voitures à l'écran : roues qui tournent, braquent et suivent la route, caisse qui plonge,
//! se cabre et prend du roulis.
//!
//! Le modèle (fichier de Blender ou véhicule de l'atelier) est découpé une seule fois, d'après
//! les noms de ses objets. De loin, une voiture reste un seul modèle.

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
    GpuContext, MaterialOverride, ModelData, ModelId, ModelInstance, Renderer3d, ShadingModel,
};
use se_vehicle::{Vehicle, VehicleParams};

use crate::model_cache::ModelCache;
use crate::view3d::Scene3d;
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

type Shapes = Vec<(Slot, ModelData)>;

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
    let car = Arc::new(CarModel::new(data)?);
    let whole = car.whole();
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
        let riders: Vec<(Entity, usize, f32)> = se_vehicle::occupants::riders(world)
            .into_iter()
            .filter_map(|(rider, vehicle, aboard)| {
                Some((vehicle, seen.kept.place(rider, &scene.entities)?, aboard))
            })
            .collect();
        for (i, row) in rows.iter().enumerate() {
            self.show(scene, world, &mut gpu, &seen, &look, row, &riders, i < near);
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
                    for (slot, data) in shapes {
                        let sent = match paint {
                            None => three.load_dynamic_model(gpu, &data, None),
                            Some(like) => three.load_dynamic_model_like(gpu, &data, None, like),
                        };
                        let Ok(id) = sent else { break };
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

    #[allow(clippy::too_many_arguments)]
    fn show(
        &mut self,
        scene: &mut Scene3d,
        world: &World,
        gpu: &mut (&GpuContext, &mut Renderer3d),
        seen: &Seen<'_>,
        look: &Look,
        row: &Row,
        riders: &[(Entity, usize, f32)],
        near: bool,
    ) {
        let (Some(vehicle), Some(model)) = (
            world.get::<Vehicle>(row.entity),
            world.get::<Model3d>(row.entity),
        ) else {
            return;
        };
        let whole_id = seen.by_path.get(&model.model).copied();
        // L'image précédente a pu laisser une autre forme à cette place.
        if let (Some(id), Some(slot)) = (whole_id, scene.instances.get_mut(row.place)) {
            slot.model = id;
        }
        if !near {
            self.cars.remove(&row.entity);
            return;
        }
        let Some(car) = self.kind(&model.model, seen, gpu, look.wait) else {
            return;
        };
        let Some(base) = scene.instances.get(row.place).copied() else {
            return;
        };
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
        // Une portière tourne sur sa charnière.
        let part_at = |slot: Slot| match slot {
            Slot::Door { index, .. } => {
                let Some((point, axis)) = car.doors[index] else {
                    return body_at;
                };
                body_at
                    * Mat4::from_translation(point)
                    * Mat4::from_axis_angle(axis, view.motion.doors[index])
                    * Mat4::from_translation(-point)
            }
            _ => body_at,
        };
        let mut body = None;
        let mut wheels = Vec::new();
        for (slot, id) in models {
            match *slot {
                Slot::Body => body = Some(*id),
                Slot::Glass | Slot::Door { glass: true, .. } => {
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
                    add(*id, part_at(*slot), tint, glass.or(base.material));
                }
                Slot::Door { .. } => {
                    add(*id, part_at(*slot), base.tint, base.material);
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
            slot.transform = body_at;
        }
        self.cars.insert(row.entity, view);
    }
}
