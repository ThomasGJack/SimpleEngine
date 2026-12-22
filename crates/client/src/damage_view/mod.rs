//! Véhicules à l'écran : hélices et rotors, roues qui tournent, braquent et suivent la route, tôle pliée, pièces
//! qui pendent ou tombent, verre en miettes, fumée et feu du moteur.
//!
//! Le modèle (fichier de Blender ou véhicule de l'atelier) est découpé une seule fois, d'après
//! les noms de ses objets. De loin, une voiture intacte reste un seul modèle. La forme d'une
//! épave ([`pieces`]) se calcule hors de l'image, seulement quand ses dégâts changent ; en
//! attendant, l'ancienne forme reste affichée.

mod pieces;
mod wheels;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use bevy_ecs::entity::Entity;
use bevy_ecs::prelude::With;
use bevy_ecs::world::World;
use glam::{DVec3, Mat4, Quat, Vec3};
use se_core::interpolated_transform3d;
use se_ecs::{EntityId, Model3d, Transform3d};
use se_render::{
    EmitterKind, GpuContext, MaterialOverride, ModelData, ModelId, ModelInstance, ParticleParams,
    ParticleSystem, Renderer3d, ShadingModel,
};
use se_vehicle::damage::step::{WHEEL_TURN, body_box};
use se_vehicle::damage::{Layout, Role, bent};
use se_vehicle::hull::settle;
use se_vehicle::{EngineTrouble, Seated, Vehicle, VehicleDamage, VehicleDebris, VehicleKind};

use crate::model_cache::ModelCache;
use crate::view3d::Scene3d;
use pieces::{CarModel, DOORS, Slot, Wreck};
use wheels::Motion;
pub(crate) use wheels::Rolling;

/// Au-delà (m), une voiture intacte est dessinée d'un seul bloc : on ne voit plus ses roues
/// tourner.
const ROLL_DISTANCE: f32 = 70.0;
/// Au-delà (m), les pales d'un aéronef ne tournent plus.
const BLADES_DISTANCE: f32 = 400.0;
/// Voitures intactes aux roues animées, au plus.
const MAX_ROLLING: usize = 24;
/// Au-delà (m), une épave jamais vue de près attend.
const WRECK_DISTANCE: f32 = 300.0;
/// Vitres dessinées en vrai verre jusqu'à cette distance (m).
const GLASS_DISTANCE: f32 = 30.0;
/// Formes calculées en même temps et envoyées au GPU par image, au plus.
const MAX_JOBS: usize = 3;
/// Temps d'affichage des éclats (s).
const SHARDS_LIFE: f64 = 4.0;
/// Feux simulés en volume au plus ; les autres sont en particules.
const MAX_FIRES: usize = 2;

/// D'où et quand on regarde.
pub(crate) struct Look {
    eyes: Vec<Vec3>,
    alpha: f32,
    /// Image unique (capture) : attendre les formes au lieu de les montrer plus tard.
    wait: bool,
}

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

type Shapes = Vec<(Slot, ModelData)>;

/// Modèle découpé d'un fichier.
enum Kind {
    Loading(Receiver<Option<(Arc<CarModel>, Shapes)>>),
    Ready {
        car: Arc<CarModel>,
        whole: Vec<(Slot, ModelId)>,
        /// Modèle qui porte les matériaux des autres.
        paint: ModelId,
    },
    /// Ni pièce ni tôle à plier.
    Unfit,
}

/// Ce que l'image retient d'un véhicule.
struct CarView {
    path: String,
    wreck: Option<(Wreck, Vec<(Slot, ModelId)>)>,
    pending: Option<(Wreck, Receiver<Shapes>)>,
    /// Dégâts à l'image précédente, pour voir ce qui vient de casser.
    before: Option<VehicleDamage>,
    motion: Motion,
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
    fallen: HashMap<Entity, FallenView>,
    shards: Vec<Shards>,
    /// Emplacements à réutiliser.
    free: Vec<ModelId>,
    count: u64,
    /// Disque flou des hélices.
    disc: Option<ModelId>,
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

fn open(path: &str, file: &Path) -> Option<(Arc<CarModel>, Shapes)> {
    let data = crate::view3d::load_model_data(file).ok()?;
    let layout = if path.starts_with('@') {
        Layout::of_model(path).as_ref().clone()
    } else {
        Layout::of_glb(&std::fs::read(file).ok()?).unwrap_or_default()
    };
    let car = Arc::new(CarModel::new(data, layout)?);
    let whole = car.whole();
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
        let free = &mut self.free;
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
        for place in (rows.iter().map(|r| r.place)).chain(riders.iter().map(|r| r.1)) {
            if let Some(was) = scene.instances.get(place) {
                seen.kept.will_change(place, *was);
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
        for row in rows {
            let reach = match world.get::<Vehicle>(row.entity).map(Vehicle::kind) {
                Some(VehicleKind::Plane | VehicleKind::Helicopter) => BLADES_DISTANCE,
                _ => ROLL_DISTANCE,
            };
            let near = row.distance < reach && rolling < MAX_ROLLING;
            rolling += usize::from(near);
            self.show(
                scene, world, &mut gpu, &seen, &look, &row, &riders, &piloted, near, &mut fires,
            );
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
                    for (slot, data) in shapes {
                        let sent = match paint {
                            None => three.load_dynamic_model(gpu, &data, None),
                            Some(like) => three.load_dynamic_model_like(gpu, &data, None, like),
                        };
                        let Ok(id) = sent else { break };
                        paint.get_or_insert(id);
                        whole.push((slot, id));
                    }
                    paint.map_or(Kind::Unfit, |paint| Kind::Ready { car, whole, paint })
                }
                Ok(Some(None)) | Err(()) => Kind::Unfit,
            };
        }
        match kind {
            Kind::Ready { car, paint, .. } => Some((car.clone(), *paint)),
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
        piloted: &HashSet<Entity>,
        near: bool,
        fires: &mut usize,
    ) {
        let (Some(vehicle), Some(model)) = (
            world.get::<Vehicle>(row.entity),
            world.get::<Model3d>(row.entity),
        ) else {
            return;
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
                self.free.extend(models.into_iter().map(|m| m.1));
            }
            return;
        }
        let Some((car, paint)) = self.kind(&model.model, seen, gpu, look.wait) else {
            return;
        };
        if damage.is_none() && !car.moves() {
            return;
        }
        let Some(mut base) = scene.instances.get(row.place).copied() else {
            return;
        };
        let mut view = match self.cars.remove(&row.entity) {
            Some(view) if view.path == model.model => view,
            old => {
                let models = old.and_then(|o| o.wreck).map(|w| w.1);
                self.free.extend(models.into_iter().flatten().map(|m| m.1));
                CarView {
                    path: model.model.clone(),
                    wreck: None,
                    pending: None,
                    before: None,
                    motion: Motion::default(),
                }
            }
        };
        let (low, high) = body_box(&vehicle.params);
        let wreck = damage.map(|d| Wreck {
            dents: d.sound_dents().copied().collect(),
            broken: d.broken,
            loose: d.loose,
            gone: d.gone,
            cracks: d.cracks.iter().copied().filter(|c| c.is_finite()).collect(),
            center: (low + high) * 0.5,
        });
        self.fold(&mut view, &car, wreck.as_ref(), gpu, paint, look.wait);
        if known {
            self.burst(scene, &car, &view, damage, &base);
        }
        view.before = Some(damage.cloned().unwrap_or_default());
        if !car.blades().is_empty() && self.disc.is_none() {
            self.disc = ModelData::builtin("@cylindre")
                .and_then(|disc| gpu.1.load_dynamic_model(gpu.0, &disc, None).ok());
        }
        view.motion.advance(
            scene,
            world,
            (row.entity, row.distance),
            &vehicle.params,
            &base,
            (&car.wheels, car.blades()),
            piloted.contains(&row.entity),
        );
        let none = Wreck::default();
        let shown = view.wreck.as_ref();
        let wreck = shown.map_or(&none, |w| &w.0);
        let models: &[(Slot, ModelId)] = match (shown, self.kinds.get(&model.model)) {
            (Some((_, models)), _) => models,
            (None, Some(Kind::Ready { whole, .. })) => whole,
            _ => &[],
        };
        // La tôle noircit dans le feu.
        let burnt = match damage.map_or(EngineTrouble::None, |d| d.engine) {
            EngineTrouble::Burnt => 0.12,
            _ => 1.0,
        };
        let [r, g, b, a] = base.tint;
        base.tint = [r * burnt, g * burnt, b * burnt, a];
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
        // Une portière tourne sur sa charnière.
        let part_at = |slot: Slot| match slot {
            Slot::Door { index, .. } => {
                let Some((point, axis)) = car.hinge(DOORS[index], wreck) else {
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
                Slot::Hanging(role) => {
                    let Some((point, axis)) = car.hinge(role, wreck) else {
                        continue;
                    };
                    let turn = swing(role, view.motion.speed, scene.instant, row.entity);
                    let at = body_at
                        * Mat4::from_translation(point)
                        * Mat4::from_axis_angle(axis, turn)
                        * Mat4::from_translation(-point);
                    add(*id, at, base.tint, base.material);
                }
                Slot::Wheel(_) | Slot::Hub(_) | Slot::Blades(_) => {}
            }
        }
        // Les roues ne plient pas : toujours celles du modèle intact.
        let mut wheels = Vec::new();
        if let Some(Kind::Ready { whole, .. }) = self.kinds.get(&model.model) {
            for (slot, id) in whole {
                if let Slot::Blades(i) = *slot {
                    let blades = &car.blades()[i];
                    let blur = view.motion.blur(blades);
                    let turn = view.motion.blades.get(i).copied().unwrap_or(0.0);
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
                let mut at = bent(seat, &wreck.dents, wreck.center);
                at.y = seat.y + view.motion.sink[i];
                let steer = if i < 2 { view.motion.steer } else { 0.0 };
                // Une roue touchée se couche.
                let lean = if wreck.loose.has(role) || wreck.broken.has(role) {
                    0.2 * seat.x.signum()
                } else {
                    0.0
                };
                let hub = car_at
                    * Mat4::from_translation(at)
                    * Mat4::from_rotation_y(steer)
                    * Mat4::from_rotation_z(lean);
                let turn = match slot {
                    Slot::Wheel(_) => view.motion.turn[i],
                    _ => 0.0,
                };
                let pose = Rolling::pose(&hub, turn, seat, Vec3::X);
                let index = add(*id, pose, base.tint, base.material);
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
            slot.tint = base.tint;
            slot.transform = body_at;
        }
        if let Some(damage) = damage {
            trouble(scene, row, damage.engine, &car, &car_at, fires);
        }
        self.cars.insert(row.entity, view);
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
                self.free.extend(models.into_iter().map(|m| m.1));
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
        // Les anciens emplacements resservent dès maintenant.
        if let Some((_, models)) = view.wreck.take() {
            self.free.extend(models.into_iter().map(|m| m.1));
        }
        let mut models = Vec::new();
        for (slot, data) in shapes {
            let free = self.free.pop();
            match three.load_dynamic_model_like(gpu, &data, free, paint) {
                Ok(id) => models.push((slot, id)),
                Err(_) => self.free.extend(free),
            }
        }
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
            self.free.extend(old.and_then(|o| o.model));
        }
        let mut views = std::mem::take(&mut self.fallen);
        views.retain(|entity, view| {
            let keep = world.get::<VehicleDebris>(*entity).is_some();
            if !keep {
                self.free.extend(view.model);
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
                        Err(_) => self.free.extend(free),
                    }
                }
            }
            let (Some(model), Ok(entity_ref)) = (view.model, world.get_entity(entity)) else {
                continue;
            };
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

/// Fumée ou feu du moteur.
fn trouble(
    scene: &mut Scene3d,
    row: &Row,
    engine: EngineTrouble,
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
            color_start: [dark, dark, dark, alpha],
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
