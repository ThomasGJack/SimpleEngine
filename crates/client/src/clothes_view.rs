//! Vêtements vivants à l'écran (phase 189) : composant `Clothes` → `se_cloth::living`.
//!
//! La tenue est taillée une fois par corps sur un autre fil, puis calculée sur la carte
//! graphique : fine de près, grossière plus loin, menée par les seuls os au loin, et endormie
//! quand ni le corps ni l'air ne bougent. Rien ne vient du serveur ni n'y va.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use glam::{DVec3, Mat4, Vec3};
use se_cloth::living::{Breeze, DRESSING, Drive, GpuLoom, OutfitId, Output, STEP, StageCost};
use se_detail::{Detail, Eye, Law, Need, Pool, Spec, SystemId, ZoneId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Clothes, ClothesReport, ClothesSeen, Model3d};
use se_render::{GpuContext, ModelId, ModelInstance, Renderer3d};
use se_wind::WindField;

use crate::view3d::Scene3d;
use crate::wardrobe::{Cutting, Figure, Wardrobe, carried};

/// Écart (m) entre un vêtement mené par les os et le même calculé.
const ASIDE: f32 = 0.05;
/// Images calculées par image montrée pendant qu'un corps enfile sa tenue.
const DRESSING_AT_ONCE: u32 = 4;
/// Pas d'une image de 1/60 s.
pub(crate) const IMAGE: u32 = 15;
/// Pas au plus pour une image montrée : au-delà le tissu prend du retard au lieu de ralentir.
const MOST_STEPS: u32 = 45;
/// Temps (s) qu'une capture isolée rejoue pour montrer le tissu en mouvement.
pub(crate) const REPLAY: f64 = 1.2;
/// Vitesse (m/s) au-delà de laquelle un corps a été téléporté.
pub(crate) const MAX_SPEED: f32 = 100.0;
/// Au-delà (m), la tenue change de point de mesure.
pub(crate) const REACH: f32 = 32.0;
/// Travail que tous les vêtements d'une image ne dépassent pas, en tenues fines (une tenue
/// grossière compte pour 0,3) : au-delà, les plus lointaines s'allègent.
const CEILING: f32 = 16.0;
/// Images de repos avant de dormir, vitesse (m/s) et changement de vent (m/s) qui réveillent.
pub(crate) const CALM: u32 = 30;
pub(crate) const STILL: f32 = 0.03;
pub(crate) const BREATH: f32 = 0.15;
/// Air (m/s) sous lequel un tissu peut se poser : il ne pousse plus rien.
const LIGHT_AIR: f32 = 0.5;
/// Tenues endormies réveillées à la fois pour s'affiner.
const AT_ONCE: usize = 4;
/// Images pour ramener le tissu contre le corps avant de ne plus le calculer.
const FOLDING: u32 = 20;

/// Porteur d'une tenue dans l'image.
struct Wearer {
    entity: Entity,
    figure: Figure,
    clothes: Clothes,
    /// Rotation et position, mesurées depuis l'origine de l'image.
    place: Mat4,
    pose: Vec<Mat4>,
    /// Modèle, clip, instant et boucle, pour rejouer les images d'avant.
    clip: Option<(ModelId, usize, f32, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    /// Mené par les os.
    Glued,
    /// Le corps enfile sa tenue : images faites.
    Dressing(u32),
    Free,
    /// Ramené contre le corps : images faites.
    Folding(u32),
}

struct Worn {
    key: String,
    cutting: Arc<Cutting>,
    outfit: Option<OutfitId>,
    models: Vec<ModelId>,
    stage: Stage,
    /// Point du monde d'où se mesure la tenue.
    anchor: DVec3,
    /// Position du corps (monde) et ses os à la dernière image calculée.
    at: DVec3,
    bones: Vec<Mat4>,
    /// Placement du corps, vu de `anchor`, à la dernière image calculée.
    seat: Mat4,
    velocity: Vec3,
    phases: Vec<f32>,
    wind: Vec3,
    level: usize,
    calm: u32,
    /// Images depuis que ni le corps ni l'air ne bougent.
    quiet: u32,
    zone: ZoneId,
}

impl Worn {
    /// Posée : plus calculée tant que ni le corps ni l'air ne bougent.
    fn asleep(&self) -> bool {
        self.stage == Stage::Free && self.calm >= CALM
    }
}

/// Ce qui appartient à un moteur de rendu.
struct Room {
    loom: GpuLoom,
    worn: HashMap<Entity, Worn>,
    /// Modèles que plus personne ne porte, par tenue et pièce.
    free: HashMap<(String, usize), Vec<ModelId>>,
    /// Pièces menées par les os, partagées.
    glued: HashMap<(String, usize), ModelId>,
    /// Instant (s) atteint par le tissu.
    time: Option<f64>,
    /// La dernière image a calculé quelque chose.
    busy: bool,
}

/// Tenues en cours (ressource non-`Send` du monde côté client).
pub struct LivingClothes {
    wardrobe: Wardrobe,
    rooms: HashMap<usize, Room>,
    own: Detail,
    cpu_ms: f64,
    /// Dernière erreur.
    pub last_error: Option<String>,
}

fn join(detail: &mut Detail) -> SystemId {
    detail.find("clothes").unwrap_or_else(|| {
        // Mené par les os, mailles de 4 cm, mailles de 2 cm.
        let law = Law::table([(1.0, 0.02), (0.3, 0.3), (0.0, 1.0)]);
        detail.join(
            Spec::new("clothes", "vêtements", Pool::Gpu, law)
                .group("bodies")
                .ceiling(CEILING)
                .eases("finesse des vêtements"),
        )
    })
}

/// Rotation et position d'un côté, échelle de l'autre.
fn unscaled(transform: &Mat4) -> (Mat4, Vec3) {
    let columns = [transform.x_axis, transform.y_axis, transform.z_axis];
    let scale = columns.map(|c| c.truncate().length().max(1e-4));
    let mut place = *transform;
    place.x_axis /= scale[0];
    place.y_axis /= scale[1];
    place.z_axis /= scale[2];
    (place, Vec3::from(scale))
}

/// Porteurs de l'image, corps posé.
fn wearers(scene: &Scene3d, world: &mut World, renderer: &Renderer3d) -> Vec<Wearer> {
    let mut query = world.query::<(Entity, &Clothes)>();
    let dressed: HashMap<Entity, Clothes> = (query.iter(world))
        .filter(|(_, c)| !c.pieces.is_empty())
        .map(|(e, c)| (e, c.clone()))
        .collect();
    if dressed.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut add = |entity: Entity, i: usize, model: String, morphs, clip| {
        let Some(clothes) = dressed.get(&entity) else {
            return;
        };
        let Some(instance) = scene.instances.get(i) else {
            return;
        };
        let (place, scale) = unscaled(&instance.transform);
        let mut pose = Vec::new();
        if let Some([start, count]) = instance.joints {
            let range = start as usize..(start + count) as usize;
            pose.extend_from_slice(scene.joint_palette.get(range).unwrap_or(&[]));
        } else if let Some(skeleton) = renderer.skeleton(instance.model) {
            let (clip, time, looping) =
                (instance.pose).map_or((None, 0.0, true), |p| (p.clip, p.time, p.looping));
            skeleton.sample_pose(clip, time, looping, &mut pose);
        }
        if pose.is_empty() {
            return;
        }
        out.push(Wearer {
            entity,
            figure: Figure {
                model,
                morphs,
                scale,
            },
            clothes: clothes.clone(),
            place,
            pose,
            clip,
        });
    };
    let mut seen = HashSet::new();
    for slot in &scene.characters {
        let (Some(entity), Some(part)) = (slot.entity, slot.parts.first()) else {
            continue;
        };
        if !seen.insert(entity) {
            continue;
        }
        let model = scene.instances.get(slot.first).map(|i| i.model);
        let clip = model.zip(slot.clip.as_ref()).and_then(|(id, clip)| {
            let k = renderer.skeleton(id)?.clip_index(&clip.0)?;
            Some((id, k, clip.1, clip.2))
        });
        let morphs = part.morphs.iter().map(|(k, w)| (k.clone(), *w)).collect();
        add(entity, slot.first, part.model.clone(), morphs, clip);
    }
    for (i, entity) in scene.entities.iter().enumerate() {
        if !dressed.contains_key(entity) || seen.contains(entity) {
            continue;
        }
        let Some(model) = world.get::<Model3d>(*entity).map(|m| m.model.clone()) else {
            continue;
        };
        seen.insert(*entity);
        let clip = scene.instances.get(i).and_then(|instance| {
            let pose = instance.pose.filter(|_| instance.joints.is_none())?;
            Some((instance.model, pose.clip?, pose.time, pose.looping))
        });
        add(*entity, i, model, Vec::new(), clip);
    }
    out
}

impl Wearer {
    /// Os du corps `back` secondes plus tôt, dans le repère du monde vu de `anchor`.
    fn bones(
        &self,
        renderer: &Renderer3d,
        (origin, anchor): (DVec3, DVec3),
        (velocity, back): (Vec3, f32),
    ) -> Vec<Mat4> {
        let mut place = self.place;
        let shift = (origin - anchor).as_vec3() - velocity * back;
        place.w_axis += shift.extend(0.0);
        let mut pose = Vec::new();
        if back > 0.0
            && let Some((model, clip, time, looping)) = self.clip
            && let Some(skeleton) = renderer.skeleton(model)
            && (looping || time >= back)
        {
            let length = skeleton.clips.get(clip).map_or(0.0, |c| c.duration);
            let mut then = time - back;
            if looping && length > 0.0 {
                then = then.rem_euclid(length);
            }
            skeleton.sample_pose(Some(clip), then, looping, &mut pose);
        }
        let pose = if pose.len() == self.pose.len() {
            &pose
        } else {
            &self.pose
        };
        carried(pose, &place, self.figure.scale)
    }

    /// Placement vu de `anchor`.
    fn seat(&self, origin: DVec3, anchor: DVec3) -> Mat4 {
        let mut place = self.place;
        place.w_axis = (self.at(origin) - anchor).as_vec3().extend(1.0);
        place
    }

    fn at(&self, origin: DVec3) -> DVec3 {
        origin + self.place.w_axis.truncate().as_dvec3()
    }
}

/// Air autour du corps, vu depuis `anchor` ; la boîte suit la taille du corps.
fn breeze(wind: Option<&WindField>, at: DVec3, anchor: DVec3, scale: f32, near: bool) -> Breeze {
    let Some(field) = wind.filter(|w| !w.is_calm()) else {
        return Breeze::even(Vec3::ZERO);
    };
    let middle = at.as_vec3() + Vec3::Y * scale;
    if !near {
        return Breeze::even(field.at(middle));
    }
    let (low, high) = (
        Vec3::new(-0.6, 0.1, -0.6) * scale,
        Vec3::new(0.6, 1.8, 0.6) * scale,
    );
    let mut out = Breeze::even(Vec3::ZERO);
    for (k, wind) in out.wind.iter_mut().enumerate() {
        let side = |bit: usize| if k & bit == 0 { 0.0 } else { 1.0 };
        let t = Vec3::new(side(1), side(2), side(4));
        *wind = field.at(at.as_vec3() + low + (high - low) * t);
    }
    let from = (at - anchor).as_vec3();
    out.corners = [from + low, from + high];
    out
}

fn same(a: &[Mat4], b: &[Mat4]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| a.abs_diff_eq(*b, 2e-5))
}

impl Room {
    fn new(gpu: &GpuContext) -> Self {
        Self {
            loom: GpuLoom::new(gpu),
            worn: HashMap::new(),
            free: HashMap::new(),
            glued: HashMap::new(),
            time: None,
            busy: false,
        }
    }

    /// Temps de carte graphique (ms) : rien quand tout dort.
    fn gpu_ms(&self) -> Option<f32> {
        self.loom
            .gpu_ms()
            .map(|ms| if self.busy { ms } else { 0.0 })
    }

    fn undress(&mut self, entity: Entity, zones: &mut se_detail::Zones) {
        if let Some(mut worn) = self.worn.remove(&entity) {
            self.put_away(&mut worn);
            zones.remove(worn.zone);
        }
    }

    /// Arrête le calcul d'une tenue et range ses modèles.
    fn put_away(&mut self, worn: &mut Worn) {
        if let Some(id) = worn.outfit.take() {
            self.loom.remove(id);
        }
        for (k, model) in worn.models.drain(..).enumerate() {
            let kept = self.free.entry((worn.key.clone(), k)).or_default();
            kept.push(model);
        }
        worn.stage = Stage::Glued;
    }

    /// Donne à une tenue de quoi être calculée.
    fn start(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        worn: &mut Worn,
    ) -> anyhow::Result<bool> {
        let mut outputs = Vec::new();
        for (k, look) in worn.cutting.looks.iter().enumerate() {
            let known = (self.free.get_mut(&(worn.key.clone(), k)))
                .and_then(Vec::pop)
                .filter(|id| (id.0 as usize) < renderer.model_count());
            let id = match known {
                Some(id) => id,
                None => {
                    let mut data = look.model.clone();
                    data.meshes[0].skin.clear();
                    data.skeleton = se_render::Skeleton::default();
                    renderer.load_dynamic_model(gpu, &data, None)?
                }
            };
            worn.models.push(id);
            outputs.push(renderer.mesh_vertex_buffer(id, 0).map(|buffer| Output {
                buffer: buffer.clone(),
                map: Arc::clone(&look.map),
            }));
        }
        let cutting = &worn.cutting;
        worn.outfit = (self.loom).add(gpu, Some(&cutting.body), &cutting.wears, outputs)?;
        if worn.outfit.is_none() {
            // Plus de place sur la carte : la tenue reste menée par les os.
            self.put_away(worn);
            return Ok(false);
        }
        worn.stage = Stage::Dressing(0);
        Ok(true)
    }

    /// Avance ensemble les tenues de `moves` de `steps` pas.
    fn advance(&mut self, gpu: &GpuContext, moves: Vec<Move>, steps: u32) {
        let mut plans = Vec::with_capacity(moves.len());
        for m in &moves {
            let Some(worn) = self.worn.get_mut(&m.entity) else {
                continue;
            };
            let Some(id) = worn.outfit else { continue };
            let mut pieces = Vec::with_capacity(worn.phases.len());
            for (phase, look) in worn.phases.iter_mut().zip(&worn.cutting.looks) {
                let mut air = m.air;
                (air.flutter, air.phase) = (look.flutter, *phase);
                pieces.push((worn.level, Some(air)));
                air.advance(steps as f32 * STEP);
                *phase = air.phase;
            }
            plans.push((id, m, pieces));
        }
        self.busy |= !plans.is_empty();
        let drives: Vec<Drive> = (plans.into_iter())
            .map(|(id, m, pieces)| Drive {
                id,
                bones: &m.bones,
                pieces,
                shift: m.shift,
                reset: m.reset,
                pull: m.pull,
                quiet: m.quiet,
            })
            .collect();
        self.loom.frame(gpu, &drives, steps);
    }
}

/// Ce que fait une tenue pendant une image calculée.
struct Move {
    entity: Entity,
    bones: Vec<Mat4>,
    air: Breeze,
    shift: Vec3,
    reset: bool,
    pull: f32,
    quiet: u32,
}

/// Image à montrer.
pub struct Moment<'a> {
    /// Vent du monde.
    pub wind: Option<&'a WindField>,
    /// Instant de la partie (s).
    pub time: f64,
    /// Caméras et hauteur de l'image en points.
    pub eyes: Vec<Eye>,
    /// Image isolée : attend le tailleur et rejoue l'instant d'avant.
    pub capture: bool,
}

impl Moment<'_> {
    /// Pas à faire jusqu'à l'instant montré, et l'horloge avancée d'autant.
    pub(crate) fn steps(&self, clock: &mut Option<f64>) -> u32 {
        let last = clock.unwrap_or(self.time);
        let behind = self.time - last;
        if behind < 0.0 || clock.is_none() {
            // Partie relancée, première image.
            *clock = Some(self.time);
            return 0;
        }
        if self.capture {
            *clock = Some(self.time);
            return (behind.min(REPLAY) / f64::from(STEP)).round() as u32;
        }
        let steps = (behind / f64::from(STEP)).round() as u32;
        if steps > MOST_STEPS {
            *clock = Some(self.time);
            return MOST_STEPS;
        }
        *clock = Some(last + f64::from(steps) * f64::from(STEP));
        steps
    }
}

impl LivingClothes {
    /// Système vide ; les corps sont cherchés dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            wardrobe: Wardrobe::new(asset_root.into()),
            rooms: HashMap::new(),
            own: Detail::default(),
            cpu_ms: 0.0,
            last_error: None,
        }
    }

    /// Le GPU a été perdu (phase 120) : les tenues seront enfilées à nouveau.
    pub fn gpu_lost(&mut self) {
        self.rooms.clear();
        self.own = Detail::default();
    }

    /// Temps de carte graphique (ms) du dernier calcul.
    #[must_use]
    pub fn gpu_ms(&self) -> Option<f32> {
        self.rooms
            .values()
            .filter_map(Room::gpu_ms)
            .reduce(f32::max)
    }

    /// Relève désormais le temps de chaque étape du tissu. Bancs : chaque image attend la carte.
    pub fn profile(&mut self, on: bool) {
        for room in self.rooms.values_mut() {
            room.loom.profile(on);
        }
    }

    /// Temps des étapes de la dernière image relevée.
    #[must_use]
    pub fn stage_costs(&self) -> Vec<StageCost> {
        (self.rooms.values().filter_map(|r| r.loom.costs()))
            .flatten()
            .copied()
            .collect()
    }

    /// Temps de processeur (ms) de la dernière image.
    #[must_use]
    pub fn cpu_ms(&self) -> f64 {
        self.cpu_ms
    }

    /// Avance les tenues de `scene` jusqu'à l'instant montré et les ajoute à l'image.
    pub(crate) fn simulate(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        scene: &mut Scene3d,
        world: &mut World,
        moment: &Moment,
    ) {
        let start = std::time::Instant::now();
        self.run(gpu, renderer, scene, world, moment);
        self.cpu_ms = start.elapsed().as_secs_f64() * 1e3;
    }

    fn run(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        scene: &mut Scene3d,
        world: &mut World,
        moment: &Moment,
    ) {
        let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
        let wearers = wearers(scene, world, renderer);
        if wearers.is_empty() && self.rooms.get(&owner).is_none_or(|r| r.worn.is_empty()) {
            return;
        }
        let mut own = std::mem::take(&mut self.own);
        let mut report = HashMap::new();
        let target = (gpu, &mut *renderer);
        let levels = se_detail::with_detail(world, |_, detail| {
            self.prepare(
                target,
                owner,
                (&wearers, scene.origin),
                moment,
                detail,
                &mut report,
            )
        });
        let levels = match levels {
            Some(levels) => levels,
            None => self.prepare(
                (gpu, &mut *renderer),
                owner,
                (&wearers, scene.origin),
                moment,
                &mut own,
                &mut report,
            ),
        };
        self.own = own;
        if let Some(room) = self.rooms.get_mut(&owner) {
            let steps = moment.steps(&mut room.time);
            room.busy = false;
            let wearers: Vec<&Wearer> = (wearers.iter())
                .filter(|w| room.worn.contains_key(&w.entity))
                .collect();
            let awake = (room.worn.values())
                .filter(|w| w.stage != Stage::Glued && !w.asleep())
                .count();
            let mut refined = AT_ONCE.saturating_sub(awake);
            for wearer in &wearers {
                let wanted = levels.get(&wearer.entity).copied().unwrap_or(0);
                if let Err(e) = room.choose(gpu, renderer, wearer, wanted, &mut refined) {
                    self.last_error = Some(format!("vêtements : {e:#}"));
                }
            }
            let fresh = room.dress(gpu, renderer, &wearers, scene.origin, moment);
            // Une tenue enfilée pour une capture rejoue l'instant d'avant ; les autres continuent.
            let (new, old): (Vec<&Wearer>, Vec<&Wearer>) =
                (wearers.iter()).partition(|w| moment.capture && fresh.contains(&w.entity));
            let replay = (REPLAY / f64::from(STEP)) as u32;
            room.play(gpu, renderer, &new, scene.origin, moment, replay);
            room.play(gpu, renderer, &old, scene.origin, moment, steps);
            for wearer in &wearers {
                room.show(gpu, renderer, wearer, scene, &mut report);
            }
        }
        let mut known = world.get_resource_or_insert_with(ClothesReport::default);
        known.0 = report;
    }

    /// Taille ce qui manque, retire ce qui n'est plus porté et choisit la finesse de chacun.
    fn prepare(
        &mut self,
        (gpu, renderer): (&GpuContext, &mut Renderer3d),
        owner: usize,
        (wearers, origin): (&[Wearer], DVec3),
        moment: &Moment,
        detail: &mut Detail,
        report: &mut HashMap<Entity, ClothesSeen>,
    ) -> HashMap<Entity, usize> {
        let system = join(detail);
        let alone = self.rooms.keys().all(|o| *o == owner);
        let room = self.rooms.entry(owner).or_insert_with(|| Room::new(gpu));
        let zones = detail.zones_mut(system);
        let here: HashSet<Entity> = wearers.iter().map(|w| w.entity).collect();
        let gone: Vec<Entity> = (room.worn.keys())
            .filter(|e| !here.contains(e))
            .copied()
            .collect();
        for entity in gone {
            room.undress(entity, zones);
        }
        let count = renderer.model_count();
        room.glued.retain(|_, id| (id.0 as usize) < count);
        for wearer in wearers {
            let key = Wardrobe::key(&wearer.figure, &wearer.clothes);
            if room.worn.get(&wearer.entity).is_none_or(|w| w.key != key) {
                let cut = &wearer.figure;
                let cutting = match (self.wardrobe).get(&key, cut, &wearer.clothes, moment.capture)
                {
                    None => {
                        // L'ancienne tenue reste portée pendant qu'on taille la suivante.
                        let state = "taille";
                        report.insert(
                            wearer.entity,
                            ClothesSeen {
                                state,
                                ..Default::default()
                            },
                        );
                        continue;
                    }
                    Some(Err(e)) => {
                        room.undress(wearer.entity, zones);
                        let message = format!("vêtements : {e}");
                        if self.last_error.as_ref() != Some(&message) {
                            eprintln!("[rendu] {message}");
                            self.last_error = Some(message);
                        }
                        let seen = ClothesSeen {
                            state: "refuse",
                            error: Some(e),
                            ..Default::default()
                        };
                        report.insert(wearer.entity, seen);
                        continue;
                    }
                    Some(Ok(cutting)) => cutting,
                };
                room.undress(wearer.entity, zones);
                let at = wearer.at(origin);
                let worn = Worn {
                    key,
                    phases: vec![0.0; cutting.looks.len()],
                    cutting,
                    outfit: None,
                    models: Vec::new(),
                    stage: Stage::Glued,
                    anchor: at,
                    at,
                    bones: Vec::new(),
                    seat: Mat4::IDENTITY,
                    velocity: Vec3::ZERO,
                    wind: Vec3::ZERO,
                    level: 0,
                    calm: 0,
                    quiet: 0,
                    zone: zones.add(),
                };
                room.worn.insert(wearer.entity, worn);
            }
            let Some(worn) = room.worn.get(&wearer.entity) else {
                continue;
            };
            let size = wearer.figure.scale.max_element();
            let middle = wearer.at(origin) + DVec3::Y * f64::from(size);
            let seen = (moment.eyes.iter()).map(|e| e.pixels(middle, size, ASIDE * size));
            let asleep = worn.asleep();
            zones.set(
                worn.zone,
                Need {
                    // Sans caméra connue, tout est vu de près.
                    error: seen.reduce(f32::max).unwrap_or(100.0),
                    work: if asleep { 0.01 } else { 1.0 },
                },
            );
        }
        let worn: HashSet<&str> = room.worn.values().map(|w| w.key.as_str()).collect();
        if alone {
            self.wardrobe.keep(|key| worn.contains(key));
        }
        let Some(room) = self.rooms.get(&owner) else {
            return HashMap::new();
        };
        // Des tenues endormies n'apprennent rien sur le coût de celles qui bougent.
        if let Some(ms) = room.gpu_ms().filter(|_| room.busy) {
            detail.spent_late(system, ms, 1);
        }
        detail.plan_system(system, 1.0 / 60.0);
        let zones = detail.zones(system);
        (room.worn.iter())
            .map(|(e, w)| (*e, usize::from(zones.level(w.zone))))
            .collect()
    }

    /// Positions (monde) des pièces de `entity`. Tests, débogage.
    ///
    /// # Errors
    /// Lecture GPU impossible.
    pub fn positions(
        &self,
        gpu: &GpuContext,
        entity: Entity,
    ) -> anyhow::Result<Option<Vec<Vec<Vec3>>>> {
        let known = (self.rooms.values()).find_map(|r| Some((&r.loom, r.worn.get(&entity)?)));
        let Some((loom, worn)) = known else {
            return Ok(None);
        };
        let Some(id) = worn.outfit else {
            return Ok(None);
        };
        let mut out = Vec::new();
        for k in 0..worn.models.len() {
            if let Some(state) = loom.read(gpu, id, k)? {
                let anchor = worn.anchor.as_vec3();
                out.push(state.x.into_iter().map(|p| p + anchor).collect());
            }
        }
        Ok(Some(out))
    }
}

impl Room {
    /// Commence, change ou arrête le calcul d'une tenue selon la finesse voulue.
    fn choose(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        wearer: &Wearer,
        wanted: usize,
        refined: &mut usize,
    ) -> anyhow::Result<()> {
        let Some(mut worn) = self.worn.remove(&wearer.entity) else {
            return Ok(());
        };
        // Endormie, une tenue ne coûte rien : elle ne s'allège pas, et s'affine à son tour.
        if worn.asleep() {
            if wanted <= worn.level + 1 || *refined == 0 {
                self.worn.insert(wearer.entity, worn);
                return Ok(());
            }
            *refined -= 1;
        }
        let mut done = Ok(());
        match worn.stage {
            Stage::Glued if wanted > 0 => {
                worn.level = wanted - 1;
                done = self.start(gpu, renderer, &mut worn).map(|_| ());
                if done.is_err() {
                    self.put_away(&mut worn);
                }
            }
            Stage::Glued => {}
            _ if wanted == 0 => match worn.stage {
                Stage::Free => worn.stage = Stage::Folding(0),
                Stage::Folding(n) if n < FOLDING => {}
                _ => self.put_away(&mut worn),
            },
            stage => {
                if let Stage::Folding(_) = stage {
                    worn.stage = Stage::Free;
                }
                if worn.level != wanted - 1 {
                    worn.level = wanted - 1;
                    (worn.calm, worn.quiet) = (0, 0);
                }
            }
        }
        self.worn.insert(wearer.entity, worn);
        done
    }

    /// Enfile les tenues neuves : les bras descendent de la pose du tailleur à celle du corps.
    /// Rend les corps qui viennent de finir.
    fn dress(
        &mut self,
        gpu: &GpuContext,
        renderer: &Renderer3d,
        wearers: &[&Wearer],
        origin: DVec3,
        moment: &Moment,
    ) -> HashSet<Entity> {
        let mut dressed = HashSet::new();
        let rounds = if moment.capture {
            DRESSING + 1
        } else {
            DRESSING_AT_ONCE
        };
        for _ in 0..rounds {
            let mut moves = Vec::new();
            for wearer in wearers {
                let Some(worn) = self.worn.get_mut(&wearer.entity) else {
                    continue;
                };
                let Stage::Dressing(n) = worn.stage else {
                    continue;
                };
                let at = wearer.at(origin);
                if n == 0 {
                    (worn.anchor, worn.at) = (at, at);
                }
                // Une capture rejoue ensuite l'instant d'avant : elle s'habille à son début.
                let back = if moment.capture { REPLAY as f32 } else { 0.0 };
                let frame = (origin, worn.anchor);
                let body = wearer.bones(renderer, frame, (worn.velocity, back));
                let part = n as f32 / DRESSING as f32;
                let fitting = &worn.cutting.fitting;
                let mut bones = Vec::new();
                fitting.extend(&fitting.dressing(&body, part), &mut bones);
                worn.seat = wearer.seat(origin, worn.anchor);
                worn.stage = if n >= DRESSING {
                    worn.at = at;
                    worn.bones.clone_from(&body);
                    dressed.insert(wearer.entity);
                    Stage::Free
                } else {
                    Stage::Dressing(n + 1)
                };
                worn.calm = 0;
                moves.push(Move {
                    entity: wearer.entity,
                    bones,
                    air: Breeze::even(Vec3::ZERO),
                    shift: Vec3::ZERO,
                    reset: n == 0,
                    pull: 0.0,
                    quiet: 0,
                });
            }
            if moves.is_empty() {
                break;
            }
            self.advance(gpu, moves, IMAGE);
        }
        dressed
    }

    /// Avance les tenues portées de `steps` pas, sauf celles qui dorment.
    fn play(
        &mut self,
        gpu: &GpuContext,
        renderer: &Renderer3d,
        wearers: &[&Wearer],
        origin: DVec3,
        moment: &Moment,
        steps: u32,
    ) {
        if steps == 0 || wearers.is_empty() {
            return;
        }
        let images = if moment.capture {
            steps.div_ceil(IMAGE)
        } else {
            1
        };
        let dt = steps as f32 * STEP;
        // Vitesse du corps, avant que son ancienne position ne soit perdue.
        let mut places = HashMap::new();
        for wearer in wearers {
            let Some(worn) = self.worn.get_mut(&wearer.entity) else {
                continue;
            };
            if !matches!(worn.stage, Stage::Free | Stage::Folding(_)) {
                continue;
            }
            let at = wearer.at(origin);
            let moved = (at - worn.at).as_vec3() / dt;
            let jumped = moved.length() > MAX_SPEED;
            if jumped {
                worn.velocity = Vec3::ZERO;
            } else if moment.capture {
                worn.velocity = moved.clamp_length_max(12.0);
            } else {
                worn.velocity += (moved - worn.velocity) * (dt * 20.0).min(1.0);
            }
            let away = (at - worn.anchor).as_vec3().length() > REACH;
            let shift = if away || jumped {
                let old = std::mem::replace(&mut worn.anchor, at);
                (old - at).as_vec3()
            } else {
                Vec3::ZERO
            };
            worn.at = at;
            places.insert(wearer.entity, (at, shift, jumped));
        }
        for n in 1..=images {
            let left = steps * (images - n) / images;
            let each = steps * (images - n + 1) / images - left;
            let back = left as f32 * STEP;
            let mut moves = Vec::new();
            for wearer in wearers {
                let Some((at, shift, jumped)) = places.get(&wearer.entity).copied() else {
                    continue;
                };
                let speeds = |loom: &GpuLoom, id: Option<OutfitId>| {
                    let known = id.and_then(|id| loom.speeds(id));
                    known.map_or(f32::MAX, |s| s.into_iter().fold(0.0, f32::max))
                };
                let Some(worn) = self.worn.get_mut(&wearer.entity) else {
                    continue;
                };
                let frame = (origin, worn.anchor);
                let body = wearer.bones(renderer, frame, (worn.velocity, back));
                let size = wearer.figure.scale.max_element();
                let mut air = breeze(moment.wind, at, worn.anchor, size, worn.level > 0);
                air.carried = worn.velocity;
                let wind = air.wind.iter().sum::<Vec3>() / 8.0;
                let quiet = (n > 1 || shift == Vec3::ZERO) && same(&body, &worn.bones);
                let steady = wind.distance(worn.wind) < BREATH;
                if quiet && steady && worn.stage == Stage::Free {
                    if worn.calm >= CALM {
                        continue;
                    }
                    // La vitesse relue date de l'appel d'avant : une seule fois par appel, et pas
                    // pendant qu'une capture rejoue l'instant qui la précède.
                    if n == 1 && images <= MOST_STEPS / IMAGE {
                        worn.quiet = match wind.length() < LIGHT_AIR {
                            true => worn.quiet.saturating_add(1),
                            false => 0,
                        };
                        if speeds(&self.loom, worn.outfit) < STILL {
                            worn.calm += 1;
                        } else {
                            worn.calm = 0;
                        }
                    }
                } else {
                    (worn.calm, worn.quiet) = (0, 0);
                    worn.wind = wind;
                }
                let mut pull = 0.0;
                if let Stage::Folding(k) = worn.stage {
                    pull = (k as f32 / FOLDING as f32).powi(2);
                    worn.stage = Stage::Folding(k + 1);
                }
                let mut bones = Vec::new();
                worn.cutting.fitting.extend(&body, &mut bones);
                worn.bones = body;
                worn.seat = wearer.seat(origin, worn.anchor);
                moves.push(Move {
                    entity: wearer.entity,
                    bones,
                    air,
                    shift: if n == 1 { shift } else { Vec3::ZERO },
                    reset: jumped && n == 1,
                    pull,
                    quiet: worn.quiet,
                });
            }
            if !moves.is_empty() {
                self.advance(gpu, moves, each);
            }
        }
    }

    /// Ajoute les pièces d'un porteur à l'image.
    fn show(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        wearer: &Wearer,
        scene: &mut Scene3d,
        report: &mut HashMap<Entity, ClothesSeen>,
    ) {
        let Some(worn) = self.worn.get(&wearer.entity) else {
            return;
        };
        let live = matches!(worn.stage, Stage::Free | Stage::Folding(_));
        let size = wearer.figure.scale.max_element();
        let tints = (wearer.clothes.layered().into_iter())
            .map(|g| {
                let color = g.info().map_or([1.0; 3], |i| i.color);
                let [r, g, b] = g.color.unwrap_or(color);
                [r, g, b, 1.0]
            })
            .collect::<Vec<_>>();
        if live {
            let from = (worn.at - worn.anchor).as_vec3();
            let reach = Vec3::new(1.6, 2.4, 1.6) * size;
            // Partie en pause : la tenue suit d'un bloc le corps que l'on déplace.
            let now = wearer.seat(scene.origin, worn.anchor);
            let moved = if now.abs_diff_eq(worn.seat, 1e-4) {
                Mat4::IDENTITY
            } else {
                now * worn.seat.inverse()
            };
            let place = Mat4::from_translation((worn.anchor - scene.origin).as_vec3()) * moved;
            for (model, tint) in worn.models.iter().zip(tints) {
                renderer.set_model_bounds(*model, (from - reach, from + reach));
                scene.instances.push(ModelInstance {
                    tint,
                    ..ModelInstance::new(*model, place)
                });
            }
        } else {
            let still = carried(&wearer.pose, &Mat4::IDENTITY, wearer.figure.scale);
            let start = scene.joint_palette.len() as u32;
            (worn.cutting.fitting).extend(&still, &mut scene.joint_palette);
            let count = scene.joint_palette.len() as u32 - start;
            for (k, (look, tint)) in worn.cutting.looks.iter().zip(tints).enumerate() {
                let key = (worn.key.clone(), k);
                let known = match self.glued.get(&key) {
                    Some(id) => Some(*id),
                    None => renderer.load_dynamic_model(gpu, &look.model, None).ok(),
                };
                let Some(model) = known else { continue };
                self.glued.insert(key, model);
                scene.instances.push(ModelInstance {
                    tint,
                    joints: Some([start, count]),
                    ..ModelInstance::new(model, wearer.place)
                });
            }
        }
        let asleep = worn.asleep();
        let shape = worn.cutting.wears.first().map(|w| &w.shape);
        let cell = shape
            .and_then(|s| s.levels.get(worn.level))
            .map(|m| m.edge * 100.0);
        report.entry(wearer.entity).or_insert(ClothesSeen {
            state: match worn.stage {
                Stage::Glued => "colle",
                Stage::Dressing(_) => "habille",
                _ if asleep => "dort",
                _ => "simule",
            },
            cell_cm: cell.filter(|_| live && !asleep),
            speeds: worn
                .outfit
                .and_then(|id| self.loom.speeds(id))
                .unwrap_or_default(),
            air: (worn.wind - worn.velocity).length(),
            error: None,
        });
    }
}
