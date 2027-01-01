//! Drapeaux, rideaux et voiles (`WindCloth`, phase 158) : tissu simulé à l'écran dans le vent
//! du lieu, donc penché du même côté et par la même rafale que l'herbe et la fumée.
//!
//! Depuis la phase 189, le calcul est celui des vêtements vivants (`se_cloth::living`), avec leurs
//! étoffes. Le temps du tissu est celui de la partie : en pause il ne bouge plus.

use std::collections::HashMap;
use std::sync::Arc;

use anyhow::{Context, Result};
use glam::{DVec3, Mat4, Vec3};
use se_cloth::living::{Breeze, Cut, Drive, GpuLoom, OutfitId, Output, STEP, Shape, Wear};
use se_detail::{Detail, Law, Need, Pool, Spec, SystemId, ZoneId};
use se_ecs::entity::Entity;
use se_ecs::resource::Resource;
use se_ecs::{ClothPins, WindCloth};
use se_render::{
    GpuContext, ImageData, MaterialData, MeshData, ModelData, ModelId, ModelInstance, Renderer3d,
    Skeleton, Vertex3d,
};
use se_wind::WindField;

use crate::clothes_view::{BREATH, CALM, IMAGE, MAX_SPEED, Moment, REACH, STILL};

/// Mailles le long du plus grand côté, au plus grossier ; partagées en deux [`SPLITS`] fois.
const CELLS: f32 = 9.0;
const SPLITS: usize = 2;
/// Images de mise en place d'un tissu qui apparaît, et combien par image montrée.
const SETTLE: u32 = 45;
const SETTLE_AT_ONCE: u32 = 6;
/// Souffle (m/s) qui défroisse un tissu posé à plat sans vent : parfaitement plat, il ne
/// plierait jamais.
const DRAFT: f32 = 0.4;
/// Pli (m) que le maillage grossier d'un drapeau de 1,5 m ne montre pas.
const FOLD: f32 = 0.05;
/// Écart (pixels) annoncé par un drapeau qui demande le maillage le plus fin.
const FINEST: f32 = 100.0;

/// Instant affiché (s) quand le monde ne compte pas lui-même les ticks : client réseau.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub struct DisplayClock(pub f64);

/// Tissu de la scène, prêt à simuler.
#[derive(Debug, Clone)]
pub struct Flag {
    /// Entité qui porte le composant.
    pub entity: Entity,
    /// Réglages.
    pub cloth: WindCloth,
    /// Coin haut gauche, vers le monde.
    pub placement: Mat4,
}

struct FlagState {
    /// Réglages dont dépend la simulation.
    key: String,
    /// Forme du maillage : un modèle libéré sert au prochain tissu de même forme.
    shape: String,
    model: ModelId,
    cloth: OutfitId,
    /// Coupe prête à simuler : le prochain tissu de mêmes réglages la reprend.
    wear: Wear,
    /// Origine de la simulation dans le monde.
    anchor: DVec3,
    /// Position du coin et placement à la dernière image calculée.
    at: DVec3,
    bone: Mat4,
    velocity: Vec3,
    wind: Vec3,
    phase: f32,
    /// Déplacement du repère, à donner au prochain calcul.
    shift: Vec3,
    /// Images de mise en place faites, puis images de calme.
    settled: u32,
    calm: u32,
    /// Pas faits depuis que ni la hampe ni l'air ne bougent : les frottements de l'étoffe
    /// finissent de l'arrêter.
    still: u32,
    zone: ZoneId,
}

/// Calcul et horloge d'un moteur de rendu.
struct Mast {
    loom: GpuLoom,
    time: Option<f64>,
}

/// Tissus en cours (ressource non-`Send` du monde côté client).
#[derive(Default)]
pub struct FlagSystem {
    /// Par moteur de rendu et entité : un modèle appartient à un moteur précis.
    states: HashMap<(usize, Entity), FlagState>,
    /// Modèles libres, par moteur de rendu et forme.
    free: HashMap<(usize, String), Vec<ModelId>>,
    masts: HashMap<usize, Mast>,
    /// Finesse, quand le monde n'a pas de budget commun.
    pub(crate) own: Detail,
    /// Dernière erreur.
    pub last_error: Option<String>,
}

fn cells([width, height]: [f32; 2]) -> [u32; 2] {
    let cell = width.max(height) / CELLS;
    [width, height].map(|side| ((side / cell).round() as u32).max(2))
}

fn to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

/// Coupe du tissu : la chaîne suit la longueur qui flotte.
fn cut(cloth: &WindCloth) -> Result<Shape> {
    let fabric = cloth.material().map_err(anyhow::Error::msg)?;
    let (points, faces) = se_cloth::living::sheet(cloth.size, cells(cloth.size));
    let along = match cloth.pins {
        ClothPins::Top => Vec3::Y,
        ClothPins::Side | ClothPins::Corners => Vec3::X,
    };
    Ok(Shape::new(
        "tissu au vent",
        fabric,
        &points,
        &faces,
        |_| (Cut::Along(along), 1.0),
        SPLITS,
        |p| if pinned(cloth, p) { 1.0 } else { 0.0 },
    )?)
}

/// Maillage dessiné, coin haut gauche à l'origine, bandes de couleur en texture.
fn sheet(cloth: &WindCloth, shape: &Shape) -> Result<ModelData> {
    let [w, h] = cloth.size;
    let vertices = (shape.rest.iter())
        .map(|p| Vertex3d {
            position: p.to_array(),
            normal: [0.0, 0.0, 1.0],
            // Loin du bord de l'image, qui se répète.
            uv: [0.01 + 0.98 * p.x / w, 0.01 - 0.98 * p.y / h],
        })
        .collect();
    let indices = (shape.finest().panels.iter())
        .flat_map(|panel| panel.corners)
        .collect();
    let mut images = Vec::new();
    if !cloth.stripes.is_empty() {
        const BAND: usize = 32;
        let line: Vec<u8> = std::iter::once(&cloth.color)
            .chain(&cloth.stripes)
            .flat_map(|c| {
                let [r, g, b] = c.map(to_srgb);
                [r, g, b, 255].repeat(BAND)
            })
            .collect();
        let width = (line.len() / 4) as u32;
        images.push(ImageData::from_rgba(width, 4, line.repeat(4))?);
    }
    Ok(ModelData {
        notes: Vec::new(),
        lods: Vec::new(),
        origin: "tissu au vent".to_owned(),
        meshes: vec![MeshData {
            name: "tissu".to_owned(),
            vertices,
            indices,
            material: 0,
            skin: Vec::new(),
            morph_targets: Vec::new(),
            detail: Vec::new(),
        }],
        materials: vec![MaterialData {
            name: "tissu".to_owned(),
            base_color: [1.0; 4],
            base_color_texture: (!images.is_empty()).then_some(0),
            roughness: crate::wardrobe::roughness(&cloth.fabric),
            ..MaterialData::default()
        }],
        images,
        skeleton: Skeleton::default(),
    })
}

fn pinned(cloth: &WindCloth, p: Vec3) -> bool {
    let [w, h] = cloth.size;
    let near = 1e-3 * w.max(h);
    let (left, right) = (p.x <= near, p.x >= w - near);
    let (top, bottom) = (p.y >= -near, p.y <= near - h);
    match cloth.pins {
        ClothPins::Side => left,
        ClothPins::Top => top,
        ClothPins::Corners => (left || right) && (top || bottom),
    }
}

/// Longueur libre du tissu dans le vent (m) : celle de son battement.
fn free_length(cloth: &WindCloth) -> f32 {
    let [w, h] = cloth.size;
    match cloth.pins {
        ClothPins::Side => w,
        ClothPins::Top => h,
        ClothPins::Corners => w.max(h),
    }
}

fn join(detail: &mut Detail) -> SystemId {
    detail.find("flags").unwrap_or_else(|| {
        let law = Law::table([(1.0, 0.1), (0.3, 0.3), (0.0, 1.0)]);
        detail.join(
            Spec::new("flags", "drapeaux et voiles", Pool::Gpu, law)
                .group("bodies")
                .eases("finesse des drapeaux"),
        )
    })
}

/// Vent aux huit coins de la boîte que le tissu peut atteindre, vue de `anchor`.
fn breeze(wind: Option<&WindField>, middle: DVec3, anchor: DVec3, reach: f32) -> Breeze {
    let from = (middle - anchor).as_vec3();
    let half = Vec3::splat(reach);
    let mut out = Breeze::even(Vec3::ZERO);
    out.corners = [from - half, from + half];
    if let Some(field) = wind.filter(|w| !w.is_calm()) {
        for (k, wind) in out.wind.iter_mut().enumerate() {
            let side = |bit: usize| if k & bit == 0 { -reach } else { reach };
            *wind = field.at(middle.as_vec3() + Vec3::new(side(1), side(2), side(4)));
        }
    }
    out
}

/// Tissu posé à plat, tourné sous le vent autour de sa hampe.
fn downwind(flag: &Flag, bone: Mat4, blow: Vec3) -> Mat4 {
    let local = flag.placement.inverse().transform_vector3(blow);
    let level = glam::Vec2::new(local.x, local.z);
    if flag.cloth.pins != ClothPins::Side || blow.length() < 1.0 || level.length() < 1e-3 {
        return bone;
    }
    bone * Mat4::from_rotation_y(-level.y.atan2(level.x))
}

/// Ce que fait un tissu pendant une image calculée.
struct Pull {
    id: OutfitId,
    bone: Mat4,
    level: usize,
    air: Breeze,
    shift: Vec3,
    reset: bool,
    /// Images depuis que ni la hampe ni l'air ne bougent.
    quiet: u32,
}

fn play(loom: &mut GpuLoom, gpu: &GpuContext, pulls: &[Pull], steps: u32) {
    let drives: Vec<Drive> = (pulls.iter())
        .map(|p| Drive {
            id: p.id,
            bones: std::slice::from_ref(&p.bone),
            pieces: vec![(p.level, Some(p.air))],
            shift: p.shift,
            reset: p.reset,
            pull: 0.0,
            quiet: p.quiet,
        })
        .collect();
    loom.frame(gpu, &drives, steps);
}

impl FlagSystem {
    /// Le GPU a été perdu (phase 120) : tout se recrée.
    pub fn gpu_lost(&mut self) {
        self.states.clear();
        self.free.clear();
        self.masts.clear();
    }

    /// Positions simulées (monde) du tissu de `entity`. Tests, débogage.
    ///
    /// # Errors
    /// Lecture GPU impossible.
    pub fn positions(&self, gpu: &GpuContext, entity: Entity) -> Result<Option<Vec<Vec3>>> {
        let known = self.states.iter().find(|((_, e), _)| *e == entity);
        let Some(((owner, _), state)) = known else {
            return Ok(None);
        };
        let Some(mast) = self.masts.get(owner) else {
            return Ok(None);
        };
        let found = mast.loom.read(gpu, state.cloth, 0)?;
        Ok(found.map(|cloth| {
            (cloth.x.into_iter())
                .map(|p| (p.as_dvec3() + state.anchor).as_vec3())
                .collect()
        }))
    }

    fn create(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        owner: usize,
        cloth: &WindCloth,
        (key, shape): (&str, &str),
    ) -> Result<(ModelId, OutfitId, Wear)> {
        // Couper un tissu prend des millisecondes : dix drapeaux pareils n'ont qu'une coupe.
        let same = self.states.values().find(|s| s.key == key);
        let wear = match same {
            Some(state) => state.wear.clone(),
            None => Wear::new(Arc::new(cut(cloth)?), None, None, None),
        };
        let key = (owner, shape.to_owned());
        let known = self
            .free
            .get_mut(&key)
            .and_then(Vec::pop)
            .filter(|id| (id.0 as usize) < renderer.model_count());
        let model = match known {
            Some(id) => id,
            // Toujours en mémoire vidéo : la simulation écrit dans son tampon. Un modèle suivi par
            // le streaming n'en aurait pas quand le budget est plein.
            None => renderer.load_dynamic_model(gpu, &sheet(cloth, &wear.shape)?, None)?,
        };
        let buffer = renderer
            .mesh_vertex_buffer(model, 0)
            .context("tampon de sommets du tissu introuvable")?
            .clone();
        let output = Output {
            buffer,
            map: Arc::new((0..wear.shape.rest.len() as u32).collect()),
        };
        let mast = self.masts.entry(owner).or_insert_with(|| Mast {
            loom: GpuLoom::new(gpu),
            time: None,
        });
        let added = (mast.loom).add(gpu, None, std::slice::from_ref(&wear), vec![Some(output)]);
        let failure = match added {
            Ok(Some(id)) => return Ok((model, id, wear)),
            Ok(None) => anyhow::anyhow!("plus de place sur la carte graphique pour un drapeau"),
            Err(e) => e.into(),
        };
        // Réessayé à l'image suivante : le même modèle ressert, au lieu d'un de plus.
        self.free.entry(key).or_default().push(model);
        Err(failure)
    }

    /// Avance les tissus jusqu'à l'instant de `moment` et les ajoute à l'image. `origin` : point
    /// du monde d'où sont mesurés les tissus et l'image. Leur finesse se règle dans `detail`.
    #[allow(clippy::too_many_arguments)]
    pub fn simulate(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        flags: &[Flag],
        moment: &Moment,
        origin: DVec3,
        detail: &mut Detail,
        out: &mut Vec<ModelInstance>,
    ) {
        let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
        let system = join(detail);
        let levels = self.prepare(gpu, renderer, flags, (moment, origin), (detail, system));
        let Some(mast) = self.masts.get_mut(&owner) else {
            return;
        };
        let steps = moment.steps(&mut mast.time);
        if steps > 0 {
            for flag in flags {
                if let Some(state) = self.states.get_mut(&(owner, flag.entity)) {
                    let at = origin + flag.placement.transform_point3(Vec3::ZERO).as_dvec3();
                    state.follow(at, steps as f32 * STEP);
                }
            }
        }
        // Mise en place des nouveaux.
        let rounds = if moment.capture {
            SETTLE
        } else {
            SETTLE_AT_ONCE
        };
        for _ in 0..rounds {
            let mut pulls = Vec::new();
            for (flag, level) in flags.iter().zip(&levels) {
                let Some(state) = self.states.get_mut(&(owner, flag.entity)) else {
                    continue;
                };
                if state.settled < SETTLE {
                    pulls.push(state.settle(flag, *level, moment.wind));
                }
            }
            if pulls.is_empty() {
                break;
            }
            play(&mut mast.loom, gpu, &pulls, IMAGE);
        }
        // Le temps qui passe, image par image pour une capture en retard.
        let images = steps.div_ceil(IMAGE * 3).max(1);
        for n in 0..images {
            let each = steps * (n + 1) / images - steps * n / images;
            if each == 0 {
                break;
            }
            let mut pulls = Vec::new();
            for (flag, level) in flags.iter().zip(&levels) {
                let Some(state) = self.states.get_mut(&(owner, flag.entity)) else {
                    continue;
                };
                let speed = (mast.loom.speeds(state.cloth))
                    .map_or(f32::MAX, |s| s.into_iter().fold(0.0, f32::max));
                pulls.extend(state.advance(flag, *level, moment.wind, (each, speed)));
            }
            if !pulls.is_empty() {
                play(&mut mast.loom, gpu, &pulls, each);
            }
        }
        for flag in flags {
            let Some(state) = self.states.get(&(owner, flag.entity)) else {
                continue;
            };
            // Partie en pause : le tissu suit d'un bloc ce que l'on déplace.
            let mut now = flag.placement;
            let at = origin + now.w_axis.truncate().as_dvec3();
            now.w_axis = (at - state.anchor).as_vec3().extend(1.0);
            let moved = if now.abs_diff_eq(state.bone, 1e-4) {
                Mat4::IDENTITY
            } else {
                now * state.bone.inverse()
            };
            let place = Mat4::from_translation((state.anchor - origin).as_vec3()) * moved;
            let hoist = (state.at - state.anchor).as_vec3();
            let reach = Vec3::splat(glam::Vec2::from(flag.cloth.size).length() * 1.05);
            renderer.set_model_bounds(state.model, (hoist - reach, hoist + reach));
            let [r, g, b] = flag.cloth.color;
            out.push(ModelInstance {
                tint: if flag.cloth.stripes.is_empty() {
                    [r, g, b, 1.0]
                } else {
                    [1.0; 4]
                },
                ..ModelInstance::new(state.model, place)
            });
        }
    }

    /// Crée ce qui manque, retire ce qui n'est plus là, choisit la finesse de chacun.
    fn prepare(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        flags: &[Flag],
        (moment, origin): (&Moment, DVec3),
        (detail, system): (&mut Detail, SystemId),
    ) -> Vec<usize> {
        let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
        let gone: Vec<Entity> = (self.states.keys())
            .filter(|(o, e)| *o == owner && !flags.iter().any(|f| f.entity == *e))
            .map(|(_, e)| *e)
            .collect();
        for entity in gone {
            self.release((owner, entity), detail, system);
        }
        for flag in flags {
            let id = (owner, flag.entity);
            let cloth = &flag.cloth;
            let shape = format!("{:?} {:?} {}", cloth.size, bands(cloth), cloth.fabric);
            let key = format!(
                "{shape} {:?} {} {} {}",
                cloth.pins, cloth.density, cloth.stretch, cloth.bend
            );
            let at = origin + flag.placement.transform_point3(Vec3::ZERO).as_dvec3();
            let stale =
                |s: &FlagState| s.key != key || s.model.0 as usize >= renderer.model_count();
            if self.states.get(&id).is_none_or(stale) {
                self.release(id, detail, system);
                match self.create(gpu, renderer, owner, cloth, (&key, &shape)) {
                    Ok((model, cloth, wear)) => {
                        let state = FlagState {
                            key,
                            shape,
                            model,
                            cloth,
                            wear,
                            anchor: at,
                            at,
                            bone: Mat4::IDENTITY,
                            velocity: Vec3::ZERO,
                            wind: Vec3::ZERO,
                            phase: 0.0,
                            shift: Vec3::ZERO,
                            settled: 0,
                            calm: 0,
                            still: 0,
                            zone: detail.zones_mut(system).add(),
                        };
                        self.states.insert(id, state);
                    }
                    Err(e) => {
                        let message = format!("tissu au vent : {e:#}");
                        if self.last_error.as_ref() != Some(&message) {
                            eprintln!("[rendu] {message}");
                        }
                        self.last_error = Some(message);
                        continue;
                    }
                }
            }
            let Some(state) = self.states.get(&id) else {
                continue;
            };
            let size = glam::Vec2::from(cloth.size).length();
            let fold = FOLD * size / 1.8;
            let seen = (moment.eyes.iter()).map(|e| e.pixels(at, size, fold));
            // Sans vent, il ne bouge que quelques secondes puis dort sans rien coûter : il se pose
            // au plus fin, car ses plis resteront tels quels sous les yeux.
            let blow = (moment.wind).map_or(Vec3::ZERO, |w| w.at(at.as_vec3()));
            let settling = blow.length() < BREATH && state.velocity.length() < BREATH;
            let error = match settling {
                true => FINEST,
                false => seen.reduce(f32::max).unwrap_or(FINEST),
            };
            detail.zones_mut(system).set(
                state.zone,
                Need {
                    error,
                    work: if state.calm >= CALM { 0.01 } else { 1.0 },
                },
            );
        }
        if let Some(ms) = self.masts.get(&owner).and_then(|m| m.loom.gpu_ms()) {
            detail.spent_late(system, ms, 1);
        }
        detail.plan_system(system, 1.0 / 60.0);
        let zones = detail.zones(system);
        (flags.iter())
            .map(|f| self.states.get(&(owner, f.entity)))
            .map(|s| s.map_or(0, |s| usize::from(zones.level(s.zone))))
            .collect()
    }

    /// Rend le modèle et la place d'un tissu disparu.
    fn release(&mut self, id: (usize, Entity), detail: &mut Detail, system: SystemId) {
        let Some(old) = self.states.remove(&id) else {
            return;
        };
        if let Some(mast) = self.masts.get_mut(&id.0) {
            mast.loom.remove(old.cloth);
        }
        detail.zones_mut(system).remove(old.zone);
        let kept = self.free.entry((id.0, old.shape)).or_default();
        kept.push(old.model);
    }
}

/// Bandes dessinées dans la texture ; un tissu uni prend sa couleur à l'affichage.
fn bands(cloth: &WindCloth) -> Option<(&[f32; 3], &Vec<[f32; 3]>)> {
    (!cloth.stripes.is_empty()).then_some((&cloth.color, &cloth.stripes))
}

impl FlagState {
    /// Air de l'image : vent des coins, battement de la longueur libre.
    fn air(&mut self, flag: &Flag, wind: Option<&WindField>) -> Breeze {
        let [w, h] = flag.cloth.size;
        let middle = flag
            .placement
            .transform_vector3(Vec3::new(w, -h, 0.0) * 0.5);
        let reach = glam::Vec2::from(flag.cloth.size).length() * 0.5;
        let mut air = breeze(wind, self.at + middle.as_dvec3(), self.anchor, reach);
        air.carried = self.velocity;
        air.flutter = free_length(&flag.cloth);
        air.phase = self.phase;
        air
    }

    fn placed(&self, flag: &Flag) -> Mat4 {
        let mut bone = flag.placement;
        bone.w_axis = (self.at - self.anchor).as_vec3().extend(1.0);
        bone
    }

    /// Une image de mise en place.
    fn settle(&mut self, flag: &Flag, level: usize, wind: Option<&WindField>) -> Pull {
        (self.velocity, self.shift) = (Vec3::ZERO, Vec3::ZERO);
        let mut air = self.air(flag, wind);
        let blow = air.relative();
        let bone = self.placed(flag);
        let first = self.settled == 0;
        self.settled += 1;
        self.bone = bone;
        if blow.length() < DRAFT {
            // Un filet d'air de travers, plus fort d'un coin à l'autre, puis plus rien.
            let across = flag
                .placement
                .transform_vector3(Vec3::Z)
                .normalize_or(Vec3::Z);
            let left = 1.0 - self.settled as f32 / SETTLE as f32;
            for (k, wind) in air.wind.iter_mut().enumerate() {
                *wind += across * DRAFT * left * (0.4 + 0.2 * (k % 4) as f32);
            }
        }
        let mut later = air;
        later.advance(IMAGE as f32 * STEP);
        self.phase = later.phase;
        self.wind = blow;
        Pull {
            id: self.cloth,
            bone: if first {
                downwind(flag, bone, blow)
            } else {
                bone
            },
            level,
            air,
            shift: Vec3::ZERO,
            reset: first,
            quiet: 0,
        }
    }

    /// Suit sa hampe, passée en `at` au bout de `dt` secondes.
    fn follow(&mut self, at: DVec3, dt: f32) {
        let moved = (at - self.at).as_vec3() / dt;
        self.at = at;
        if moved.length() > MAX_SPEED {
            // Emporté très loin d'un coup : il se remet en place.
            (self.anchor, self.settled) = (at, 0);
            return;
        }
        self.velocity += (moved - self.velocity) * (dt * 20.0).min(1.0);
        if (at - self.anchor).as_vec3().length() > REACH {
            let old = std::mem::replace(&mut self.anchor, at);
            self.shift += (old - at).as_vec3();
        }
    }

    /// Une image de `steps` pas ; `speed` : plus grande vitesse relue. Rien quand le tissu dort.
    fn advance(
        &mut self,
        flag: &Flag,
        level: usize,
        wind: Option<&WindField>,
        (steps, speed): (u32, f32),
    ) -> Option<Pull> {
        if self.settled < SETTLE {
            return None;
        }
        let shift = std::mem::take(&mut self.shift);
        let air = self.air(flag, wind);
        let bone = self.placed(flag);
        let blow = air.wind.iter().sum::<Vec3>() / 8.0;
        let quiet = shift == Vec3::ZERO && bone.abs_diff_eq(self.bone, 2e-5);
        if quiet && blow.distance(self.wind) < BREATH && blow.length() < BREATH {
            if self.calm >= CALM {
                return None;
            }
            self.calm = if speed < STILL { self.calm + 1 } else { 0 };
            self.still = self.still.saturating_add(steps);
        } else {
            (self.calm, self.still) = (0, 0);
            self.wind = blow;
        }
        self.bone = bone;
        let mut later = air;
        later.advance(steps as f32 * STEP);
        self.phase = later.phase;
        Some(Pull {
            id: self.cloth,
            bone,
            level,
            air,
            shift,
            reset: false,
            quiet: self.still.div_ceil(IMAGE),
        })
    }
}

#[cfg(test)]
mod tests {
    use se_detail::Eye;

    use super::*;

    /// Un budget de mémoire vidéo déjà plein n'empêche pas un tissu de flotter ; avant, sa
    /// création échouait et chargeait un modèle de plus à chaque image.
    #[test]
    fn a_full_video_memory_budget_does_not_stop_the_flags() {
        let mut renderer = match se_render::OffscreenRenderer::new(64, 36) {
            Ok(r) => r,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
        let mut post = se_render::PostSettings::preset(se_render::Quality::Low);
        post.streaming.budget_mb = 64;
        let mut big = ModelData::cube(1.0, [1.0; 4]);
        big.images = vec![ImageData::from_rgba(2048, 2048, vec![200; 2048 * 2048 * 4]).unwrap()];
        big.materials[0].base_color_texture = Some(0);
        let (gpu, three) = renderer.gpu_and_renderer_3d().unwrap();
        for _ in 0..12 {
            three.load_dynamic_model(gpu, &big, None).unwrap();
        }
        let camera = se_render::Camera3d::look_at(Vec3::new(0.0, 0.5, 3.0), Vec3::ZERO);
        let frame = se_render::Frame3d {
            post,
            ..se_render::Frame3d::new(camera, &[])
        };
        renderer.draw_3d(&frame).unwrap();
        let (gpu, three) = renderer.gpu_and_renderer_3d().unwrap();
        let memory = &three.profile().streaming;
        assert!(memory.resident_mb > memory.budget_mb, "{memory:?}");
        let flag = Flag {
            entity: Entity::PLACEHOLDER,
            cloth: WindCloth::default(),
            placement: Mat4::IDENTITY,
        };
        let count = three.model_count();
        let mut system = FlagSystem::default();
        let mut detail = Detail::default();
        for frame in 0..4 {
            let mut shown = Vec::new();
            let moment = Moment {
                wind: None,
                time: f64::from(frame) / 60.0,
                eyes: Vec::new(),
                capture: false,
            };
            let flags = std::slice::from_ref(&flag);
            let at = DVec3::ZERO;
            system.simulate(gpu, three, flags, &moment, at, &mut detail, &mut shown);
            assert_eq!(system.last_error, None);
            assert_eq!(shown.len(), 1);
            assert_eq!(three.model_count(), count + 1);
        }
    }

    /// Sans vent, un drapeau s'endort en quelques secondes, avec les mêmes plis vu de près ou de
    /// loin ; avant, il se balançait sans fin et ses plis dépendaient de la distance.
    #[test]
    fn a_flag_without_wind_falls_asleep_with_the_same_folds_near_and_far() {
        let mut renderer = match se_render::OffscreenRenderer::new(64, 36) {
            Ok(r) => r,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
        let (gpu, three) = renderer.gpu_and_renderer_3d().unwrap();
        let flag = Flag {
            entity: Entity::PLACEHOLDER,
            cloth: WindCloth::default(),
            placement: Mat4::IDENTITY,
        };
        let count = se_cloth::living::sheet(flag.cloth.size, cells(flag.cloth.size))
            .0
            .len();
        let mut play = |away: f64| {
            let (mut system, mut detail) = (FlagSystem::default(), Detail::default());
            for frame in 0..420 {
                let moment = Moment {
                    wind: None,
                    time: f64::from(frame) / 60.0,
                    eyes: vec![Eye::new(DVec3::Z * away, Vec3::NEG_Z, 1.0, 640.0, 360.0)],
                    capture: false,
                };
                let (flags, at) = (std::slice::from_ref(&flag), DVec3::ZERO);
                let mut shown = Vec::new();
                system.simulate(gpu, three, flags, &moment, at, &mut detail, &mut shown);
            }
            assert!(system.states.values().all(|s| s.calm >= CALM), "à {away} m");
            let found = system.positions(gpu, flag.entity).unwrap().unwrap();
            found[..count].to_vec()
        };
        let (near, far) = (play(1.5), play(40.0));
        let most = (near.iter().zip(&far))
            .map(|(a, b)| a.distance(*b))
            .fold(0.0, f32::max);
        assert!(most < 1e-3, "plis écartés de {most} m");
    }

    /// Dix drapeaux posés d'un coup ne figent pas l'image : ils n'ont qu'une coupe.
    #[test]
    fn flags_alike_share_one_cut() {
        let mut renderer = match se_render::OffscreenRenderer::new(64, 36) {
            Ok(r) => r,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
        let start = std::time::Instant::now();
        let alone = cut(&WindCloth::default()).unwrap();
        println!("une coupe : {:.2} ms", start.elapsed().as_secs_f64() * 1e3);
        let (gpu, three) = renderer.gpu_and_renderer_3d().unwrap();
        let mut system = FlagSystem::default();
        let heavy = WindCloth {
            density: 0.3,
            ..WindCloth::default()
        };
        let mut world = se_ecs::world::World::new();
        let flags: Vec<Flag> = [WindCloth::default(), WindCloth::default(), heavy]
            .into_iter()
            .map(|cloth| Flag {
                entity: world.spawn_empty().id(),
                cloth,
                placement: Mat4::IDENTITY,
            })
            .collect();
        let moment = Moment {
            wind: None,
            time: 0.0,
            eyes: Vec::new(),
            capture: false,
        };
        let (mut detail, mut shown) = (Detail::default(), Vec::new());
        system.simulate(
            gpu,
            three,
            &flags,
            &moment,
            DVec3::ZERO,
            &mut detail,
            &mut shown,
        );
        assert_eq!(system.last_error, None);
        assert_eq!(shown.len(), 3);
        let shape = |k: usize| {
            let mut all = system.states.iter();
            let found = all.find(|((_, e), _)| *e == flags[k].entity).unwrap();
            Arc::clone(&found.1.wear.shape)
        };
        assert!(Arc::ptr_eq(&shape(0), &shape(1)));
        assert!(!Arc::ptr_eq(&shape(0), &shape(2)), "un autre poids");
        assert_eq!(shape(0).rest, alone.rest);
        // Chacun flotte dans son propre maillage.
        assert_ne!(shown[0].model, shown[1].model);
    }

    #[test]
    fn every_pin_mode_holds_the_right_edge() {
        for (pins, expected) in [
            (ClothPins::Side, 6 * 4 + 1),
            (ClothPins::Top, 9 * 4 + 1),
            (ClothPins::Corners, 4),
        ] {
            let cloth = WindCloth {
                pins,
                ..WindCloth::default()
            };
            let data = sheet(&cloth, &cut(&cloth).unwrap()).unwrap();
            let held = data.meshes[0]
                .vertices
                .iter()
                .filter(|v| pinned(&cloth, Vec3::from(v.position)))
                .count();
            assert_eq!(held, expected, "{pins:?}");
        }
    }

    #[test]
    fn stripes_become_bands_of_the_same_width() {
        let cloth = WindCloth {
            stripes: vec![[1.0; 3], [0.5, 0.0, 0.0]],
            ..WindCloth::default()
        };
        let data = sheet(&cloth, &cut(&cloth).unwrap()).unwrap();
        assert_eq!(data.images[0].width(), 96);
        assert_eq!(&data.images[0].rgba()[32 * 4..32 * 4 + 4], &[255; 4]);
    }
}
