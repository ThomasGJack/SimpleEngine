//! Drapeaux, rideaux et voiles (`WindCloth`, phase 158) : tissu simulé à l'écran dans le vent
//! du lieu, donc penché du même côté et par la même rafale que l'herbe et la fumée.
//!
//! Le temps du tissu est celui de la partie : en pause il ne bouge plus.

use std::collections::HashMap;

use anyhow::{Context, Result};
use bevy_ecs::entity::Entity;
use bevy_ecs::resource::Resource;
use glam::{DVec3, Mat4, Vec3};
use se_cloth::{ClothAir, ClothModel, ClothParams, GpuCloth, SolverKind};
use se_ecs::{ClothPins, WindCloth};
use se_render::{
    GpuContext, ImageData, MaterialData, MeshData, ModelData, ModelId, ModelInstance, Renderer3d,
    Skeleton, Vertex3d,
};
use se_wind::WindField;

/// Cellules le long du plus grand côté.
const CELLS: f32 = 16.0;
/// Raideur d'un tissu de 1,5 m (N/m) : s'allonge d'environ 1 % à 20 m/s.
const STIFFNESS: f32 = 400.0;
const ITERATIONS: u32 = 16;
/// Tissus simulés à chaque image, du plus proche au plus loin ; les autres, une sur huit.
const ALWAYS: usize = 12;
/// Sous-pas au plus pour une image affichée, et pour une capture (qui doit montrer l'état
/// atteint même si aucune image n'a été dessinée depuis longtemps).
const FRAME_STEPS: u32 = 12;
const CAPTURE_STEPS: u32 = 300;
/// Sous-pas de mise en place d'un tissu qui apparaît.
const SETTLE_STEPS: u32 = 90;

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
    cloth: GpuCloth,
    pins: Vec<usize>,
    rest: Vec<Vec3>,
    /// Origine de la simulation dans le monde.
    anchor: Option<DVec3>,
    time: f64,
}

/// Tissus en cours (ressource non-`Send` du monde côté client).
#[derive(Default)]
pub struct FlagSystem {
    /// Par moteur de rendu et entité : un modèle appartient à un moteur précis.
    states: HashMap<(usize, Entity), FlagState>,
    /// Modèles libres, par moteur de rendu et forme.
    free: HashMap<(usize, String), Vec<ModelId>>,
    frame: usize,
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

/// Maillage plat, coin haut gauche à l'origine, bandes de couleur en texture.
fn sheet(cloth: &WindCloth) -> Result<ModelData> {
    let [w, h] = cloth.size;
    let [nx, ny] = cells(cloth.size);
    let mut vertices = Vec::new();
    for j in 0..=ny {
        for i in 0..=nx {
            let (u, v) = (i as f32 / nx as f32, j as f32 / ny as f32);
            vertices.push(Vertex3d {
                position: [u * w, -v * h, 0.0],
                normal: [0.0, 0.0, 1.0],
                // Loin du bord de l'image, qui se répète.
                uv: [0.01 + 0.98 * u, 0.01 + 0.98 * v],
            });
        }
    }
    let row = nx + 1;
    let indices = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| j * row + i))
        .flat_map(|a| [a, a + row, a + 1, a + 1, a + row, a + row + 1])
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
            roughness: 0.85,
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

impl FlagSystem {
    /// Le GPU a été perdu (phase 120) : tout se recrée.
    pub fn gpu_lost(&mut self) {
        self.states.clear();
        self.free.clear();
    }

    /// Positions simulées (monde) du tissu de `entity`. Tests, débogage.
    ///
    /// # Errors
    /// Lecture GPU impossible.
    pub fn positions(&self, gpu: &GpuContext, entity: Entity) -> Result<Option<Vec<Vec3>>> {
        let Some((_, state)) = self.states.iter().find(|((_, e), _)| *e == entity) else {
            return Ok(None);
        };
        let anchor = state.anchor.unwrap_or_default();
        let local = state.cloth.positions(gpu)?;
        Ok(Some(
            local
                .into_iter()
                .map(|p| (p.as_dvec3() + anchor).as_vec3())
                .collect(),
        ))
    }

    fn create(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        owner: usize,
        cloth: &WindCloth,
        (key, shape): (String, String),
    ) -> Result<FlagState> {
        let [w, h] = cloth.size;
        if !(w > 0.0 && h > 0.0 && w.is_finite() && h.is_finite() && cloth.density > 0.0) {
            anyhow::bail!(
                "« size » [{w}, {h}] et « density » {} doivent être plus grands que 0",
                cloth.density
            );
        }
        let data = sheet(cloth)?;
        let mesh = data.meshes.first().context("tissu sans maillage")?;
        let positions: Vec<Vec3> = mesh
            .vertices
            .iter()
            .map(|v| Vec3::from(v.position))
            .collect();
        let sheet = ClothModel::new("tissu au vent", &positions, &mesh.indices, |p| {
            pinned(cloth, p)
        })?;
        let known = self
            .free
            .get_mut(&(owner, shape.clone()))
            .and_then(Vec::pop)
            .filter(|id| (id.0 as usize) < renderer.model_count());
        let model = match known {
            Some(id) => id,
            // Toujours en mémoire vidéo : la simulation écrit dans son tampon. Un modèle suivi par
            // le streaming n'en aurait pas quand le budget est plein.
            None => renderer.load_dynamic_model(gpu, &data, None)?,
        };
        let buffer = renderer
            .mesh_vertex_buffer(model, 0)
            .context("tampon de sommets du tissu introuvable")?
            .clone();
        // À charge égale, un grand tissu tire plus fort sur ses attaches.
        let stiffness = STIFFNESS * (w.max(h) / 1.5).max(1.0);
        let params = ClothParams {
            density: cloth.density,
            tri_ke: stiffness,
            tri_ka: stiffness,
            iterations: ITERATIONS,
            solver: SolverKind::Classique,
            ..ClothParams::default()
        };
        let sim = match GpuCloth::new(gpu, &sheet, params, None, Some(&buffer)) {
            Ok(sim) => sim,
            Err(e) => {
                // Réessayé à l'image suivante : le même modèle ressert, au lieu d'un de plus.
                self.free.entry((owner, shape)).or_default().push(model);
                return Err(e.into());
            }
        };
        Ok(FlagState {
            key,
            shape,
            model,
            cloth: sim,
            pins: (0..sheet.vertex_count())
                .filter(|&i| sheet.pinned[i])
                .collect(),
            rest: sheet.rest,
            anchor: None,
            time: 0.0,
        })
    }

    /// Avance les tissus jusqu'à l'instant `time` (s) et les ajoute à l'image. `eye` : les plus
    /// proches passent d'abord ; `origin` : point du monde d'où sont mesurés `eye`, les tissus et
    /// l'image. `capture` : image isolée, qui rattrape tout le temps écoulé.
    #[allow(clippy::too_many_arguments)]
    pub fn simulate(
        &mut self,
        gpu: &GpuContext,
        renderer: &mut Renderer3d,
        flags: &[Flag],
        wind: Option<&WindField>,
        (time, eye, origin): (f64, Option<Vec3>, DVec3),
        capture: bool,
        out: &mut Vec<ModelInstance>,
    ) {
        let owner = std::ptr::from_ref::<Renderer3d>(renderer) as usize;
        self.frame = self.frame.wrapping_add(1);
        self.release(owner, flags);
        let mut order: Vec<(f32, usize)> = flags
            .iter()
            .enumerate()
            .map(|(k, f)| {
                let at = f.placement.transform_point3(Vec3::ZERO);
                (eye.map_or(0.0, |eye| eye.distance_squared(at)), k)
            })
            .collect();
        order.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (rank, (_, k)) in order.into_iter().enumerate() {
            let flag = &flags[k];
            let id = (owner, flag.entity);
            let shape = format!("{:?} {:?}", flag.cloth.size, bands(&flag.cloth));
            let key = format!("{shape} {:?} {}", flag.cloth.pins, flag.cloth.density);
            let stale =
                |s: &FlagState| s.key != key || s.model.0 as usize >= renderer.model_count();
            if self.states.get(&id).is_none_or(stale) {
                if let Some(old) = self.states.remove(&id) {
                    self.free
                        .entry((owner, old.shape))
                        .or_default()
                        .push(old.model);
                }
                match self.create(gpu, renderer, owner, &flag.cloth, (key, shape)) {
                    Ok(state) => {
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
            let Some(state) = self.states.get_mut(&id) else {
                continue;
            };
            let due = capture || rank < ALWAYS || (rank + self.frame).is_multiple_of(8);
            if due || state.anchor.is_none() {
                state.advance(gpu, flag, (wind, origin), time, capture);
            }
            let anchor = (state.anchor.unwrap_or(origin) - origin).as_vec3();
            let hoist = flag.placement.transform_point3(Vec3::ZERO) - anchor;
            let reach = Vec3::splat(glam::Vec2::from(flag.cloth.size).length() * 1.05);
            renderer.set_model_bounds(state.model, (hoist - reach, hoist + reach));
            let [r, g, b] = flag.cloth.color;
            out.push(ModelInstance {
                tint: if flag.cloth.stripes.is_empty() {
                    [r, g, b, 1.0]
                } else {
                    [1.0; 4]
                },
                ..ModelInstance::new(state.model, Mat4::from_translation(anchor))
            });
        }
    }

    /// Rend les modèles des tissus disparus.
    fn release(&mut self, owner: usize, flags: &[Flag]) {
        let gone: Vec<(usize, Entity)> = self
            .states
            .keys()
            .filter(|(o, e)| *o == owner && !flags.iter().any(|f| f.entity == *e))
            .copied()
            .collect();
        for id in gone {
            if let Some(old) = self.states.remove(&id) {
                self.free
                    .entry((owner, old.shape))
                    .or_default()
                    .push(old.model);
            }
        }
    }
}

/// Bandes dessinées dans la texture ; un tissu uni prend sa couleur à l'affichage.
fn bands(cloth: &WindCloth) -> Option<(&[f32; 3], &Vec<[f32; 3]>)> {
    (!cloth.stripes.is_empty()).then_some((&cloth.color, &cloth.stripes))
}

impl FlagState {
    fn advance(
        &mut self,
        gpu: &GpuContext,
        flag: &Flag,
        (wind, origin): (Option<&WindField>, DVec3),
        time: f64,
        capture: bool,
    ) {
        let place = |p: Vec3| flag.placement.transform_point3(p);
        let [w, h] = flag.cloth.size;
        let middle = place(Vec3::new(w, -h, 0.0) * 0.5);
        let blow = wind.map_or(Vec3::ZERO, |field| field.at(middle + origin.as_vec3()));
        let corner = place(Vec3::ZERO);
        // Un tissu emporté très loin d'un coup (téléportation) se remet en place.
        let far = self
            .anchor
            .is_none_or(|a| a.distance(origin + corner.as_dvec3()) > 500.0)
            || time < self.time;
        let step = f64::from(self.cloth.params().dt);
        let mut steps = ((time - self.time) / step).round().max(0.0) as u32;
        if far {
            self.anchor = Some(origin + corner.as_dvec3());
            self.cloth
                .set_positions(gpu, &self.first_shape(flag, blow, corner));
            self.time = time;
            steps = SETTLE_STEPS;
        } else {
            let most = if capture { CAPTURE_STEPS } else { FRAME_STEPS };
            if steps > most {
                steps = most;
                self.time = time;
            } else {
                self.time += f64::from(steps) * step;
            }
        }
        if steps == 0 {
            return;
        }
        let anchor = self.anchor.map_or(corner, |a| (a - origin).as_vec3());
        let pins: Vec<Vec3> = self
            .pins
            .iter()
            .map(|&i| place(self.rest[i]) - anchor)
            .collect();
        // Par morceaux : la phase du battement avance pendant un long rattrapage.
        let mut left = steps;
        while left > 0 {
            let now = left.min(FRAME_STEPS / 2);
            left -= now;
            self.cloth.set_air(Some(ClothAir {
                wind: blow,
                flutter: free_length(&flag.cloth),
                time: self.time - f64::from(left) * step,
                ..ClothAir::default()
            }));
            self.cloth.step(gpu, now, &pins, &[]);
        }
    }

    /// Forme de départ : un peu froissée (un tissu parfaitement plat ne plierait jamais), et
    /// déjà sous le vent pour un drapeau.
    fn first_shape(&self, flag: &Flag, blow: Vec3, anchor: Vec3) -> Vec<Vec3> {
        let along = flag
            .placement
            .transform_vector3(Vec3::X)
            .normalize_or(Vec3::X);
        let level = Vec3::new(blow.x, 0.0, blow.z);
        let out = match flag.cloth.pins {
            ClothPins::Side if level.length() > 1.0 => level.normalize(),
            _ => along,
        };
        let crease = flag
            .placement
            .transform_vector3(Vec3::Z)
            .normalize_or(Vec3::Z);
        let size = free_length(&flag.cloth);
        self.rest
            .iter()
            .map(|p| {
                let wave = (9.0 * p.x / size + 6.0 * p.y / size).sin() * 0.02 * p.length();
                let hoist = flag.placement.transform_point3(Vec3::new(0.0, p.y, 0.0));
                hoist + out * p.x + crease * wave - anchor
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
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
        for frame in 0..4 {
            let mut shown = Vec::new();
            let at = (f64::from(frame) / 60.0, None, DVec3::ZERO);
            let flags = std::slice::from_ref(&flag);
            system.simulate(gpu, three, flags, None, at, false, &mut shown);
            assert_eq!(system.last_error, None);
            assert_eq!(shown.len(), 1);
            assert_eq!(three.model_count(), count + 1);
        }
    }

    #[test]
    fn every_pin_mode_holds_the_right_edge() {
        for (pins, expected) in [
            (ClothPins::Side, 11 + 1),
            (ClothPins::Top, 17),
            (ClothPins::Corners, 4),
        ] {
            let cloth = WindCloth {
                pins,
                ..WindCloth::default()
            };
            let data = sheet(&cloth).unwrap();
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
        let data = sheet(&cloth).unwrap();
        assert_eq!(data.images[0].width(), 96);
        assert_eq!(&data.images[0].rgba()[32 * 4..32 * 4 + 4], &[255; 4]);
    }
}
