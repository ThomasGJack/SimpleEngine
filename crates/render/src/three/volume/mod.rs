//! Phase 123 : fumée et feu volumétriques, calculés sur le GPU.
//!
//! Chaque [`VolumeSystem`] est une grille d'air au-dessus d'une source. Le gaz suit les
//! équations de la mécanique des fluides à faible nombre de Mach : combustion limitée par
//! l'oxygène, dilatation du gaz chauffé, poussée d'Archimède, pression, refroidissement par
//! rayonnement (`sim.wgsl`, grandeurs dans [`gas`]). La fumée contourne le décor
//! ([`Obstacle`]).
//!
//! L'affichage part des mêmes valeurs : la suie absorbe et diffuse (Beer-Lambert), et
//! rayonne comme un corps noir à la température du gaz. Les flammes éclairent la fumée du
//! volume (`light.wgsl`) et la scène : l'émission totale, relue par le CPU, devient une
//! [`PointLight`] ordinaire (ombres, Myriade, Lueur).
//!
//! Le pas est fixe ([`VOLUME_STEP`]) et compté depuis le début de l'effet : une image isolée
//! prise à un instant donné est toujours la même.

mod gas;
mod gpu;
mod pipelines;

use crate::three::pipelines::RenderPipeline;
use std::collections::HashMap;

use glam::Vec3;

pub use gas::{
    AIR_HEAT_CAPACITY, ENGINE_PER_LUX, FUEL_HEAT, black_body_luminance, fireball, flame_height,
    plume_velocity,
};

use super::camera::Camera3d;
use super::effects::{GroundPatch, Obstacle, ObstacleSet};
use super::lighting::PointLight;
use super::post::Quality;
use crate::GpuContext;
use gpu::{GpuVolume, StepParams};
use pipelines::Pipelines;
#[cfg(test)]
pub(crate) use pipelines::sources;

/// Pas de temps de la simulation (s).
pub const VOLUME_STEP: f32 = 1.0 / 30.0;
/// Volumes simulés au plus (les plus proches de la caméra).
pub const MAX_VOLUMES: usize = 8;
/// Pas simulés au plus par image affichée (rattrapage étalé, sans à-coup).
const MAX_STEPS_PER_FRAME: u32 = 6;
/// Éclat automatique des flammes dans le noir, au plus.
pub const NIGHT_BRIGHTNESS: f32 = 40.0;
/// Le même pour une explosion, trop brève et trop vive pour que l'œil reste habitué au noir.
const BURST_BRIGHTNESS: f32 = 12.0;
/// Durée simulée d'avance pour qu'un feu déjà allumé ait sa forme (s).
const SETTLE: f32 = 4.0;
/// Vent (m/s) qui décale la zone de la moitié du décalage maximal.
const CALM_WIND: f32 = 1.5;
/// Plus grand décalage de la zone sous le vent (part de sa largeur).
const MAX_LEAN: f32 = 0.35;
/// Durée au-delà de laquelle une bouffée sans source est oubliée (s).
const BURST_LIFE: f32 = 30.0;

/// Réglages d'une source de fumée ou de feu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeParams {
    /// Taille de la zone calculée (m), centrée sur la source.
    pub size: Vec3,
    /// Cellules sur le plus grand côté ; 0 : selon la qualité de l'image.
    pub resolution: u32,
    /// Rayon du foyer (m).
    pub radius: f32,
    /// Puissance du feu (kW) ; 0 : pas de feu.
    pub heat_kw: f32,
    /// Combustible brûlé d'un coup au départ (kg) : explosion.
    pub burst_kg: f32,
    /// Suie formée par kg de combustible brûlé (0,024 pour le propane, 0,1 pour un pneu).
    pub soot_yield: f32,
    /// Fumée émise sans feu (g/s) : fumigène, vapeur, cheminée.
    pub smoke_rate: f32,
    /// Température de cette fumée (°C).
    pub smoke_temperature: f32,
    /// Part de lumière que la fumée refroidie diffuse, par couleur (0 noire, 1 blanche).
    pub albedo: Vec3,
    /// Vent (m/s).
    pub wind: Vec3,
    /// Force des petits tourbillons (0 à 1).
    pub turbulence: f32,
    /// Éclat des flammes ; 1 : valeur physique face au soleil du moteur (3,5 = 110 000 lux).
    /// 0 : automatique, 1 en plein jour et jusqu'à [`NIGHT_BRIGHTNESS`] la nuit, où les lampes
    /// du moteur sont elles aussi réglées pour un œil habitué au noir.
    pub brightness: f32,
    /// Le bas de la zone est un sol ; sinon la source est en l'air, au tiers de la hauteur.
    pub ground: bool,
    /// Les flammes éclairent la scène.
    pub light: bool,
    /// Les objets éclairés par les flammes projettent des ombres.
    pub light_shadows: bool,
    /// Instant de départ (s, temps de la scène).
    pub start: f32,
    /// Avance donnée à la simulation (s).
    pub prewarm: f32,
    /// Durée de la source (s) ; 0 : sans fin.
    pub duration: f32,
    /// Recommence toutes les `repeat` secondes ; 0 : une seule fois.
    pub repeat: f32,
    /// Graine du hasard.
    pub seed: u32,
}

impl Default for VolumeParams {
    fn default() -> Self {
        Self {
            size: Vec3::new(3.0, 5.0, 3.0),
            resolution: 0,
            radius: 0.4,
            heat_kw: 300.0,
            burst_kg: 0.0,
            soot_yield: 0.03,
            smoke_rate: 0.0,
            smoke_temperature: 60.0,
            albedo: Vec3::splat(0.6),
            wind: Vec3::ZERO,
            turbulence: 0.5,
            brightness: 0.0,
            ground: true,
            light: true,
            light_shadows: true,
            start: 0.0,
            prewarm: 0.0,
            duration: 0.0,
            repeat: 0.0,
            seed: 0,
        }
    }
}

/// Une source de fumée ou de feu dans l'image. `key` reste le même d'une image à l'autre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeSystem {
    /// Identifiant stable (ID de l'entité).
    pub key: u64,
    /// Position de la source.
    pub position: Vec3,
    /// Réglages.
    pub params: VolumeParams,
}

/// Grille d'un volume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeGrid {
    /// Coin bas (monde).
    pub origin: Vec3,
    /// Cellules par axe.
    pub dims: [u32; 3],
    /// Côté d'une cellule (m).
    pub cell: f32,
}

/// Cellules visées par préréglage de qualité.
fn cells_for(quality: Quality) -> f32 {
    match quality {
        Quality::Low => 50_000.0,
        Quality::Medium => 160_000.0,
        Quality::High => 320_000.0,
        Quality::Ultra => 700_000.0,
    }
}

/// Pas de la marche le long d'un rayon.
fn march_steps(quality: Quality) -> u32 {
    match quality {
        Quality::Low => 32,
        Quality::Medium => 48,
        Quality::High => 72,
        Quality::Ultra => 112,
    }
}

impl VolumeGrid {
    /// Grille de `system` : cellules cubiques, taille arrondie à des blocs de 4 cellules.
    #[must_use]
    pub fn new(system: &VolumeSystem, quality: Quality) -> Self {
        let p = &system.params;
        let size = p.size.clamp(Vec3::splat(0.2), Vec3::splat(200.0));
        let longest = size.max_element();
        let cell = if p.resolution == 0 {
            (size.x * size.y * size.z / cells_for(quality)).cbrt()
        } else {
            longest / p.resolution.clamp(16, 160) as f32
        }
        .max(longest / 160.0);
        let dims = size
            .to_array()
            .map(|s| (((s / cell / 4.0).round() as u32) * 4).clamp(12, 160));
        let real = Vec3::from(dims.map(|d| d as f32)) * cell;
        let below = if p.ground { 0.0 } else { real.y / 3.0 };
        // La fumée part sous le vent : la zone aussi, pour que la source garde un quart de la
        // largeur devant elle au plus.
        let wind = Vec3::new(p.wind.x, 0.0, p.wind.z);
        let lean = wind / (wind.length() + CALM_WIND) * MAX_LEAN * real;
        Self {
            origin: system.position - Vec3::new(real.x * 0.5, below, real.z * 0.5) + lean,
            dims,
            cell,
        }
    }

    /// Taille réelle (m).
    #[must_use]
    pub fn size(&self) -> Vec3 {
        Vec3::from(self.dims.map(|d| d as f32)) * self.cell
    }

    /// Nombre de cellules.
    #[must_use]
    pub fn cells(&self) -> u32 {
        self.dims.iter().product()
    }
}

/// Mesures d'un volume, relues du GPU (outil MCP, tests).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct VolumeReport {
    /// Temps simulé depuis le départ (s).
    pub time: f32,
    /// Chaleur dégagée par la combustion (W).
    pub heat_release: f32,
    /// Puissance perdue par rayonnement (W).
    pub radiated: f32,
    /// Fumée présente dans la zone (kg).
    pub smoke: f32,
    /// Énergie thermique du gaz au-dessus de l'air ambiant (J).
    pub enthalpy: f32,
    /// Volume de gaz à plus de 600 K au-dessus de l'air (m³) : flammes.
    pub flame_volume: f32,
    /// Hauteur des flammes au-dessus de la source (m) : 90 % de la chaleur est dégagée
    /// au-dessous, comme dans les mesures de laboratoire.
    pub flame_height: f32,
    /// Plus haute langue de feu de l'instant (m, gaz à plus de 500 K au-dessus de l'air).
    pub flame_tip: f32,
    /// Plus grande vitesse verticale (m/s).
    pub rise_speed: f32,
    /// Température la plus haute (K, moyenne d'une cellule).
    pub hottest: f32,
    /// Plus grande divergence laissée par le calcul de pression (1/s).
    pub divergence: f32,
    /// Intensité lumineuse envoyée à la scène (RGB, unités du moteur).
    pub light: Vec3,
    /// Centre de cette lumière (monde).
    pub light_position: Vec3,
    /// Cellules de la grille.
    pub cells: u32,
}

/// Gaz en un point d'un volume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GasState {
    /// Température (K).
    pub temperature: f32,
    /// Vitesse (m/s).
    pub velocity: Vec3,
    /// Fumée (kg/m³).
    pub smoke: f32,
}

/// Où en est un effet : âge (s) et cycle (`repeat`).
fn age(params: &VolumeParams, time: f32) -> Option<(f32, u32)> {
    let age = time - params.start + params.prewarm.max(0.0);
    if !age.is_finite() || age < 0.0 {
        return None;
    }
    if params.repeat > 0.1 {
        let cycle = (age / params.repeat).floor();
        return Some((age - cycle * params.repeat, cycle as u32));
    }
    Some((age, 0))
}

/// La source émet-elle encore à l'âge `age` ?
fn feeding(params: &VolumeParams, age: f32) -> bool {
    (params.heat_kw > 0.0 || params.smoke_rate > 0.0)
        && (params.duration <= 0.0 || age < params.duration)
}

/// Premier instant à simuler (s, âge) pour afficher l'instant `age` : le départ, ou assez tôt
/// pour qu'un feu installé ait sa forme. Aligné sur une grille de temps, pour que deux images
/// isolées au même instant partent du même point.
fn first_age(params: &VolumeParams, age: f32) -> f32 {
    if params.burst_kg > 0.0 {
        return 0.0;
    }
    let settle = settle(params);
    // Une source éteinte part de l'état installé qu'elle avait avant de s'éteindre.
    let age = if params.duration > 0.0 {
        age.min(params.duration)
    } else {
        age
    };
    ((age / settle).floor() - 1.0).max(0.0) * settle
}

/// Durée d'installation de la source : une fumée tiède monte bien plus lentement qu'un feu.
fn settle(params: &VolumeParams) -> f32 {
    if params.heat_kw > 0.0 {
        SETTLE
    } else {
        3.0 * SETTLE
    }
}

/// Textures et tampons de la scène lus par l'éclairage des volumes.
pub(crate) struct VolumeScene<'a> {
    pub(crate) lights: &'a wgpu::Buffer,
    pub(crate) sun_shadows: &'a wgpu::TextureView,
    pub(crate) point_shadows: &'a wgpu::TextureView,
}

/// Simulation, éclairage et affichage des volumes.
pub struct VolumeRenderer {
    pipelines: Pipelines,
    volumes: HashMap<u64, GpuVolume>,
    /// Volumes de l'image, du plus lointain au plus proche.
    order: Vec<u64>,
}

/// Ce que [`VolumeRenderer::simulate`] lit d'une image.
pub(crate) struct VolumeInput<'a> {
    pub(crate) camera: &'a Camera3d,
    pub(crate) systems: &'a [VolumeSystem],
    pub(crate) obstacles: &'a [Obstacle],
    pub(crate) grounds: &'a [GroundPatch],
    pub(crate) time: f32,
    pub(crate) continuous: bool,
    pub(crate) quality: Quality,
    /// Éclairement du soleil et du ciel (unités du moteur).
    pub(crate) daylight: f32,
}

/// Éclat des flammes pour un éclairement de la scène : l'œil s'habitue au noir, les flammes
/// gardent face à la nuit la force qu'elles ont face au plein soleil. Voir [`VolumeParams::brightness`].
fn auto_brightness(daylight: f32) -> f32 {
    (3.5 / daylight.max(3.5 / NIGHT_BRIGHTNESS)).max(1.0)
}

impl VolumeRenderer {
    /// Crée les pipelines.
    pub(crate) fn new(gpu: &GpuContext, glass_layout: &wgpu::BindGroupLayout) -> Self {
        Self {
            pipelines: Pipelines::new(gpu, glass_layout),
            volumes: HashMap::new(),
            order: Vec::new(),
        }
    }

    /// Phase 113 : l'origine de l'image s'est déplacée de `delta`.
    pub(crate) fn move_origin(&mut self, delta: Vec3) {
        for volume in self.volumes.values_mut() {
            volume.move_origin(delta);
        }
    }

    pub(crate) fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        self.pipelines.ensure_samples(device, samples);
    }

    /// Mesures des volumes en cours, par `key`.
    #[must_use]
    pub fn reports(&self) -> Vec<(u64, VolumeReport)> {
        let mut out: Vec<_> = self
            .volumes
            .iter()
            .filter_map(|(k, v)| v.report().map(|r| (*k, r)))
            .collect();
        out.sort_by_key(|(k, _)| *k);
        out
    }

    /// État du gaz du volume `key` en plusieurs points (attend le GPU : mesure, pas un jeu).
    pub(crate) fn probe(
        &self,
        gpu: &GpuContext,
        key: u64,
        points: &[Vec3],
    ) -> Vec<Option<GasState>> {
        self.volumes
            .get(&key)
            .map_or_else(|| vec![None; points.len()], |v| v.probe(gpu, points))
    }

    /// Volumes à dessiner dans l'image.
    pub(crate) fn count(&self) -> usize {
        self.order.len()
    }

    /// Avance chaque volume jusqu'à l'instant de l'image et renvoie les lumières des
    /// flammes. Une image isolée attend le GPU : sa lumière est celle de l'instant affiché.
    pub(crate) fn simulate(
        &mut self,
        gpu: &GpuContext,
        input: &VolumeInput<'_>,
    ) -> Vec<PointLight> {
        self.volumes
            .retain(|key, _| input.systems.iter().any(|s| s.key == *key));
        self.order.clear();
        let eye = input.camera.position;
        let mut near: Vec<&VolumeSystem> = input
            .systems
            .iter()
            .filter(|s| s.position.is_finite() && s.params.size.is_finite())
            .collect();
        near.sort_by(|a, b| {
            a.position
                .distance_squared(eye)
                .total_cmp(&b.position.distance_squared(eye))
                .then(a.key.cmp(&b.key))
        });
        near.truncate(MAX_VOLUMES);
        let mut lights = Vec::new();
        let brightness = auto_brightness(input.daylight);
        for system in near {
            let mut system = *system;
            if system.params.brightness <= 0.0 {
                system.params.brightness = if system.params.burst_kg > 0.0 {
                    brightness.min(BURST_BRIGHTNESS)
                } else {
                    brightness
                };
            }
            let system = &system;
            if self.advance(gpu, input, system) {
                self.order.push(system.key);
            }
            let light = self
                .volumes
                .get(&system.key)
                .filter(|_| system.params.light)
                .and_then(|v| v.light(system));
            lights.extend(light);
        }
        self.order.reverse();
        lights
    }

    /// Simule un volume ; `false` s'il n'y a rien à dessiner.
    fn advance(
        &mut self,
        gpu: &GpuContext,
        input: &VolumeInput<'_>,
        system: &VolumeSystem,
    ) -> bool {
        let p = &system.params;
        let Some((age, cycle)) = age(p, input.time) else {
            self.volumes.remove(&system.key);
            return false;
        };
        if !feeding(p, age) && age > p.duration + BURST_LIFE {
            self.volumes.remove(&system.key);
            return false;
        }
        let mut grid = VolumeGrid::new(system, input.quality);
        let wanted_first = first_age(p, age);
        // Dans la fenêtre, la zone reste où elle est née tant que la source y est bien placée,
        // puis se décale avec son gaz : une torche se porte, et le vent change sans cesse.
        if input.continuous
            && let Some(v) = self.volumes.get(&system.key)
            && v.grid.dims == grid.dims
            && v.grid.cell == grid.cell
        {
            let away = grid.origin - v.grid.origin;
            let shift = (away / grid.cell).round();
            let dims = Vec3::from(grid.dims.map(|d| d as f32));
            // Au sol, la hauteur suit la source ; sinon elle a de la marge.
            let slack = dims * Vec3::new(0.15, if p.ground { 0.0 } else { 0.1 }, 0.15);
            if shift.abs().cmple(slack).all() || age < v.age() + VOLUME_STEP {
                grid = v.grid;
            } else if shift.abs().cmplt(dims * 0.9).all() {
                let shift = shift.to_array().map(|s| s as i32);
                let moved = v.shifted(gpu, &self.pipelines, system, shift);
                grid = moved.grid;
                self.volumes.insert(system.key, moved);
            }
        }
        let keep = self.volumes.get(&system.key).is_some_and(|v| {
            v.grid == grid
                && v.cycle == cycle
                && v.same_source(p)
                && v.age() <= age + VOLUME_STEP
                // Une image isolée ne dépend pas de ce qui a été affiché avant.
                && (input.continuous || (v.first_age == wanted_first && !v.skipped))
        });
        if !keep {
            let volume = GpuVolume::new(gpu, &self.pipelines, grid, system, (wanted_first, cycle));
            self.volumes.insert(system.key, volume);
        }
        let Some(volume) = self.volumes.get_mut(&system.key) else {
            return false;
        };
        let size = grid.size();
        let center = grid.origin + size * 0.5;
        let ground = input.grounds.iter().find(|g| g.key == system.key);
        let obstacles = ObstacleSet::gather(input.obstacles, ground, center, size.length() * 0.5);
        volume.poll(gpu);
        if volume.asleep(p, age) {
            return false;
        }
        let behind = ((age - volume.first_age) / VOLUME_STEP + 1e-3)
            .floor()
            .max(0.0) as u32;
        let mut steps = behind.saturating_sub(volume.steps);
        if input.continuous && steps > MAX_STEPS_PER_FRAME {
            // Fenêtre : le retard se rattrape en plusieurs images. Au-delà de la durée
            // d'installation, le temps perdu est sauté.
            let keep = (settle(p) / VOLUME_STEP) as u32;
            if steps > keep && p.burst_kg <= 0.0 {
                volume.skip(steps - keep);
            }
            steps = MAX_STEPS_PER_FRAME;
        }
        volume.fraction = if input.continuous && behind > volume.steps + steps {
            0.0
        } else {
            (age - volume.first_age - behind as f32 * VOLUME_STEP).clamp(0.0, VOLUME_STEP)
        };
        let step = StepParams {
            params: *p,
            source: system.position,
            obstacles,
            light: volume.light(system).map_or(Vec3::MAX, |l| l.position),
        };
        volume.simulate(gpu, &self.pipelines, &step, steps, !input.continuous);
        true
    }

    /// Calcule la lumière dans la fumée (après les cartes d'ombre de l'image).
    pub(crate) fn light(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        scene: &VolumeScene<'_>,
    ) {
        for key in &self.order {
            if let Some(volume) = self.volumes.get(key) {
                volume.light_pass(gpu, encoder, &self.pipelines, scene);
            }
        }
    }

    /// Prépare l'affichage : caméra, soleil, profondeur de la scène.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare_draw(
        &mut self,
        gpu: &GpuContext,
        view_proj: glam::Mat4,
        eye: Vec3,
        (sun_direction, sun): (Vec3, Vec3),
        size: (u32, u32),
        quality: Quality,
        depth: &wgpu::TextureView,
        frame_index: u32,
    ) {
        if self.order.is_empty() {
            return;
        }
        let noise = (frame_index % 64) as f32 * 5.588_238;
        self.pipelines.write_view(
            gpu,
            &pipelines::ViewUniform {
                view_proj: view_proj.to_cols_array_2d(),
                inv_view_proj: view_proj.inverse().to_cols_array_2d(),
                eye: eye.extend(march_steps(quality) as f32).to_array(),
                sun_dir: sun_direction
                    .normalize_or(Vec3::NEG_Y)
                    .extend(0.0)
                    .to_array(),
                sun_color: sun.extend(0.0).to_array(),
                target_size: [size.0 as f32, size.1 as f32, noise, noise],
            },
            depth,
        );
    }

    /// Dessine les volumes dans la passe tardive (rien d'autre de transparent dans l'image).
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, samples: u32) {
        let Some(pipeline) = self.pipelines.direct(samples) else {
            return;
        };
        self.draw_with(pass, pipeline);
    }

    /// Verse les volumes dans Vitrail (groupe 2 déjà posé par l'appelant).
    pub(crate) fn draw_oit(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_with(pass, &self.pipelines.oit);
    }

    fn draw_with(&self, pass: &mut wgpu::RenderPass<'_>, pipeline: &RenderPipeline) {
        let Some(depth) = self.pipelines.depth_group.as_ref() else {
            return;
        };
        pass.set_pipeline(pipeline);
        pass.set_bind_group(1, depth, &[]);
        for key in &self.order {
            if let Some(volume) = self.volumes.get(key) {
                pass.set_bind_group(0, volume.draw_group(), &[]);
                pass.draw(0..36, 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(params: VolumeParams) -> VolumeSystem {
        VolumeSystem {
            key: 1,
            position: Vec3::new(1.0, 2.0, 3.0),
            params,
        }
    }

    #[test]
    fn grid_is_centered_on_its_source_and_follows_the_quality() {
        let s = system(VolumeParams::default());
        let low = VolumeGrid::new(&s, Quality::Low);
        let ultra = VolumeGrid::new(&s, Quality::Ultra);
        assert!(ultra.cells() > 10 * low.cells());
        assert!((low.cells() as f32 / 50_000.0 - 1.0).abs() < 0.3);
        assert_eq!(low.origin.y, 2.0);
        assert!((low.origin.x + low.size().x * 0.5 - 1.0).abs() < 1e-4);
        let air = VolumeGrid::new(
            &system(VolumeParams {
                ground: false,
                ..VolumeParams::default()
            }),
            Quality::Low,
        );
        assert!(air.origin.y < 1.0);
    }

    #[test]
    fn isolated_frames_start_from_the_same_instant() {
        let fire = VolumeParams::default();
        assert_eq!(first_age(&fire, 3.0), 0.0);
        assert_eq!(first_age(&fire, 100.0), first_age(&fire, 102.0));
        let gap = 1000.0 - first_age(&fire, 1000.0);
        assert!((SETTLE..=2.0 * SETTLE).contains(&gap));
        let boom = VolumeParams {
            heat_kw: 0.0,
            burst_kg: 1.0,
            repeat: 10.0,
            start: 5.0,
            ..VolumeParams::default()
        };
        assert_eq!(first_age(&boom, 9.0), 0.0);
        assert_eq!(age(&boom, 4.0), None);
        assert_eq!(age(&boom, 27.0), Some((2.0, 2)));
    }
}
