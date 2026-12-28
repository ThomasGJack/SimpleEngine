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
mod trial;

use crate::three::pipelines::RenderPipeline;
use std::collections::HashMap;

use glam::Vec3;

pub use gas::{
    AIR_HEAT_CAPACITY, AIR_TEMPERATURE, ENGINE_PER_LUX, FUEL_HEAT, black_body_luminance,
    fire_length, fireball, flame_height,
};
pub use trial::{FireSample, FireTrial, FireTrialAsk};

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
pub const MAX_VOLUMES: usize = 12;
/// Pas simulés au plus par image affichée (rattrapage étalé, sans à-coup).
const MAX_STEPS_PER_FRAME: u8 = 6;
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
/// Cellules fines gardées autour du foyer.
const FINE_MARGIN: f32 = 3.0;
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
    /// Vent (m/s) à la hauteur `wind_height`.
    pub wind: Vec3,
    /// Part de la finesse de l'image (0 à 1) donnée à ce feu ; 1 : toute. Moins pour un feu
    /// lointain : il garde sa hauteur et sa lumière.
    pub detail: f32,
    /// Hauteur (m) au-dessus du sol où `wind` est donné. Plus bas, le vent faiblit jusqu'à
    /// s'annuler au ras du sol ; 0 : le même à toutes les hauteurs.
    pub wind_height: f32,
    /// Rugosité du sol (m) : herbe rase 0,01, herbe haute 0,05, ville 1.
    pub roughness: f32,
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
            wind_height: 10.0,
            detail: 1.0,
            roughness: 0.03,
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

/// Grille d'un volume : cellules cubiques de côté `cell` dans la flamme (indices `fine`), de
/// plus en plus larges dans la fumée, vers les bords.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeGrid {
    /// Coin bas (monde).
    pub origin: Vec3,
    /// Cellules par axe.
    pub dims: [u32; 3],
    /// Côté d'une cellule fine (m).
    pub cell: f32,
    /// Premier et dernier indices de la partie fine, par axe.
    pub fine: [Vec3; 2],
    /// Croissance des cellules par indice hors de la partie fine ; 0 : grille régulière.
    pub growth: Vec3,
    /// Pas de temps du calcul (s).
    pub step: f32,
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

/// Longueur, en cellules fines, de `count` cellules qui grandissent de `rate` par indice.
fn stretched(count: f32, rate: f32) -> f32 {
    if rate > 0.0 {
        (rate * count).exp_m1() / rate
    } else {
        count
    }
}

/// Inverse de [`stretched`].
fn unstretched(length: f32, rate: f32) -> f32 {
    if rate > 0.0 {
        (rate * length).ln_1p() / rate
    } else {
        length
    }
}

/// Finesse du calcul d'une flamme : longueur caractéristique du feu
/// ([`gas::fire_length`]) sur côté d'une cellule. Les laboratoires conseillent 4 (grossier) à
/// 16 (fin) : NUREG-1824.
fn fineness(quality: Quality) -> f32 {
    match quality {
        Quality::Low => 6.0,
        Quality::Medium => 7.0,
        Quality::High => 8.0,
        Quality::Ultra => 10.0,
    }
}

/// Finesse au-dessous de laquelle un feu ne tient plus sa hauteur : la plus grossière, celle des
/// feux lointains.
pub const COARSEST_FINENESS: f32 = 4.0;

/// Pas de temps d'un feu (s) : 60 par seconde pour 60 kW. Un feu plus grand est plus lent, et la
/// flamme traverse toujours la même part d'une cellule en un pas. Des cellules `coarser` fois plus
/// grosses que celles de la qualité (feu lointain) laissent un pas plus long, mais moins qu'elles :
/// à pas doublé, la flamme perdait 18 % de sa hauteur au lieu de 12.
fn flame_step(heat_kw: f32, coarser: f32) -> f32 {
    let rate = 60.0 * (gas::fire_length(60.0) / gas::fire_length(heat_kw)).sqrt();
    1.0 / (rate.clamp(30.0, 120.0) / coarser.powf(0.4)).round()
}

/// Part d'un pas (0 à 1) dont l'horloge du feu `key` avance : des feux qui ne se calculent pas à
/// chaque image se répartissent entre les images au lieu de peser sur la même.
fn stagger(key: u64) -> f32 {
    (key % 4) as f32 * 0.25
}

/// Croissance des cellules hors de la flamme.
const GROWTH: f32 = 0.09;

impl VolumeGrid {
    /// Grille de `system`. Un feu a des cellules fines dans sa flamme et de plus en plus larges
    /// dans sa fumée ; une explosion, une fumée seule ou une `resolution` imposée gardent une
    /// grille régulière.
    #[must_use]
    pub fn new(system: &VolumeSystem, quality: Quality) -> Self {
        let p = &system.params;
        if p.heat_kw > 0.0 && p.burst_kg <= 0.0 && p.resolution == 0 {
            let detail = if p.detail.is_finite() { p.detail } else { 1.0 };
            let best = fineness(quality);
            let own = (best * detail).max(COARSEST_FINENESS);
            Self::flame(system, own, (best / own).max(1.0))
        } else {
            Self::even(system, quality)
        }
    }

    /// Décalage de la zone sous le vent : la fumée y part, et la source garde un quart de la
    /// largeur devant elle au plus.
    fn lean(p: &VolumeParams, size: Vec3) -> Vec3 {
        let wind = Vec3::new(p.wind.x, 0.0, p.wind.z);
        wind / (wind.length() + CALM_WIND) * MAX_LEAN * size
    }

    /// Cellules cubiques toutes égales, taille arrondie à des blocs de 4 cellules.
    fn even(system: &VolumeSystem, quality: Quality) -> Self {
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
        let cells = Vec3::from(dims.map(|d| d as f32));
        let real = cells * cell;
        let below = if p.ground { 0.0 } else { real.y / 3.0 };
        Self {
            origin: system.position - Vec3::new(real.x * 0.5, below, real.z * 0.5)
                + Self::lean(p, real),
            dims,
            cell,
            fine: [Vec3::ZERO, cells],
            growth: Vec3::ZERO,
            step: VOLUME_STEP,
        }
    }

    /// Cellules `fineness` fois plus petites que la longueur du feu, dans le foyer et la hauteur
    /// de ses flammes ; au-delà, elles grandissent jusqu'aux bords de la zone.
    fn flame(system: &VolumeSystem, fineness: f32, coarser: f32) -> Self {
        let p = &system.params;
        let size = p.size.clamp(Vec3::splat(0.2), Vec3::splat(200.0));
        let cell = gas::fire_length(p.heat_kw) / fineness;
        let lean = Self::lean(p, size);
        // Parties fines : autour du foyer, et sur la hauteur moyenne des flammes.
        let wide = p.radius.max(cell) + FINE_MARGIN * cell;
        let tall = gas::flame_height(p.heat_kw, 2.0 * p.radius).max(2.0 * p.radius);
        let below = if p.ground { 0.0 } else { size.y / 3.0 };
        let axis = |before: f32, after: f32, fine: [f32; 2]| {
            let fine = fine.map(|f| (f / cell).ceil());
            let grown =
                |reach: f32, fine: f32| unstretched((reach / cell - fine).max(0.0), GROWTH).ceil();
            let low = grown(before, fine[0]);
            let high = grown(after, fine[1]);
            let total = low + fine[0] + fine[1] + high;
            // Blocs de 4 : ce qui manque s'ajoute au bout.
            let dims = ((total / 4.0).ceil() * 4.0).clamp(12.0, 160.0);
            (
                dims as u32,
                low,
                (low + fine[0] + fine[1]).min(dims),
                low + fine[0],
            )
        };
        let side = |lean: f32, size: f32| axis(0.5 * size - lean, 0.5 * size + lean, [wide; 2]);
        let up = if p.ground {
            axis(0.0, size.y, [0.0, tall])
        } else {
            axis(below, size.y - below, [2.0 * cell, tall])
        };
        let axes = [side(lean.x, size.x), up, side(lean.z, size.z)];
        let mut grid = Self {
            origin: Vec3::ZERO,
            dims: axes.map(|a| a.0),
            cell,
            fine: [Vec3::from(axes.map(|a| a.1)), Vec3::from(axes.map(|a| a.2))],
            growth: Vec3::splat(GROWTH),
            step: flame_step(p.heat_kw, coarser),
        };
        // La source est sur une arête de cellules, comme au centre d'une grille paire.
        grid.origin = system.position - grid.place(Vec3::from(axes.map(|a| a.3)));
        grid
    }

    /// Décalage qui met l'indice 0 au coin de la grille (m).
    fn base(&self) -> Vec3 {
        let [lo, k] = [self.fine[0].to_array(), self.growth.to_array()];
        Vec3::from(std::array::from_fn(|a| {
            self.cell * (stretched(lo[a], k[a]) - lo[a])
        }))
    }

    /// Position (m, depuis le coin) de l'indice `i`, entier sur les faces des cellules.
    #[must_use]
    pub fn place(&self, i: Vec3) -> Vec3 {
        let [lo, hi] = self.fine;
        let (up, down) = ((i - hi).max(Vec3::ZERO), (lo - i).max(Vec3::ZERO));
        let far = Vec3::from(std::array::from_fn(|a| {
            stretched(up[a], self.growth[a]) - stretched(down[a], self.growth[a])
        }));
        self.base() + self.cell * (i.clamp(lo, hi) + far)
    }

    /// Inverse de [`Self::place`].
    #[must_use]
    pub fn index(&self, p: Vec3) -> Vec3 {
        let [lo, hi] = self.fine;
        let q = (p - self.base()) / self.cell;
        let (up, down) = ((q - hi).max(Vec3::ZERO), (lo - q).max(Vec3::ZERO));
        let far = Vec3::from(std::array::from_fn(|a| {
            unstretched(up[a], self.growth[a]) - unstretched(down[a], self.growth[a])
        }));
        q.clamp(lo, hi) + far
    }

    /// La source, en `source` (monde), est-elle encore bien placée dans cette grille, qui vaut
    /// alors autant que `wanted`, faite pour elle ?
    fn serves(&self, wanted: &Self, source: Vec3, ground: bool) -> bool {
        let cell = self.cell;
        let away = (wanted.origin - self.origin).abs();
        let size = wanted.size();
        // Au sol, la hauteur suit la source ; sinon elle a de la marge.
        let up = if ground { 0.5 * cell } else { 0.1 * size.y };
        if self.growth == Vec3::ZERO {
            let slack = Vec3::new(0.15 * size.x, up, 0.15 * size.z);
            return self.dims == wanted.dims
                && cell == wanted.cell
                && ((away / cell).round() * cell).cmple(slack).all();
        }
        // Le foyer reste dans les cellules fines, et la zone à peu près au même endroit.
        let at = self.index(source - self.origin);
        let margin = Vec3::new(FINE_MARGIN - 0.5, 0.0, FINE_MARGIN - 0.5);
        let middle = wanted.index(source - wanted.origin) - wanted.fine[0];
        let reach = Vec3::new(middle.x, 0.0, middle.z) - margin;
        let slack = Vec3::new(0.2 * size.x, up, 0.2 * size.z);
        (0.8..1.25).contains(&(wanted.cell / cell))
            && (at - reach).cmpge(self.fine[0]).x
            && (at - reach).cmpge(self.fine[0]).z
            && (at + reach).cmple(self.fine[1]).x
            && (at + reach).cmple(self.fine[1]).z
            && away.cmple(slack).all()
            && (self.size() - size).abs().cmple(0.25 * size).all()
    }

    /// Cette grille, décalée d'un nombre entier de cellules fines jusqu'à la place de `wanted` :
    /// le gaz de la flamme y passe sans être mélangé. `None` si elles n'ont pas la même forme.
    fn aligned(&self, wanted: &Self) -> Option<Self> {
        let same = self.dims == wanted.dims
            && self.cell == wanted.cell
            && self.fine == wanted.fine
            && self.growth == wanted.growth;
        (same && self.overlaps(wanted)).then(|| Self {
            origin: self.origin + ((wanted.origin - self.origin) / self.cell).round() * self.cell,
            ..*self
        })
    }

    /// Les deux zones ont-elles du gaz en commun ?
    fn overlaps(&self, other: &Self) -> bool {
        (other.origin - self.origin)
            .abs()
            .cmplt(self.size().min(other.size()) * 0.9)
            .all()
    }

    /// Taille réelle (m).
    #[must_use]
    pub fn size(&self) -> Vec3 {
        self.place(Vec3::from(self.dims.map(|d| d as f32)))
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
    /// Qualité de la dernière image.
    pub(crate) quality: Quality,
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

/// Voir [`VolumeRenderer::entangled`] ; `boxes` (coin bas, coin haut) du plus loin au plus proche.
fn entangled(boxes: &[[Vec3; 2]], eye: Vec3) -> bool {
    boxes.iter().enumerate().any(|(i, far)| {
        boxes[i + 1..].iter().any(|near| {
            // Un plan sépare les deux zones et l'œil n'est pas du côté de la lointaine : aucun
            // rayon ne la traverse avant l'autre.
            let below = far[1].cmple(near[0]) & eye.cmpge(far[1]);
            let above = far[0].cmpge(near[1]) & eye.cmple(far[0]);
            !(below | above).any()
        })
    })
}

impl VolumeRenderer {
    /// Crée les pipelines.
    pub(crate) fn new(gpu: &GpuContext, glass_layout: &wgpu::BindGroupLayout) -> Self {
        Self {
            pipelines: Pipelines::new(gpu, glass_layout),
            volumes: HashMap::new(),
            order: Vec::new(),
            quality: Quality::High,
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
        self.quality = input.quality;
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
        let detail = input.quality;
        let mut grid = VolumeGrid::new(system, detail);
        let wanted_first = first_age(p, age);
        // Dans la fenêtre, la zone reste où elle est née tant que la source y est bien placée,
        // puis se décale avec son gaz : une torche se porte, et le vent change sans cesse.
        if input.continuous
            && let Some(v) = self.volumes.get_mut(&system.key)
            && v.detail == detail
        {
            if v.grid.serves(&grid, system.position, p.ground) || age < v.age() + v.grid.step {
                grid = v.grid;
            } else if let Some(aligned) = v.grid.aligned(&grid) {
                grid = aligned;
                v.slide(grid);
            } else if v.grid.overlaps(&grid) {
                let mut moved = v.moved_to(gpu, &self.pipelines, system, grid);
                moved.detail = detail;
                *v = moved;
            }
        }
        let keep = self.volumes.get(&system.key).is_some_and(|v| {
            v.grid == grid
                && v.cycle == cycle
                && v.same_source(p)
                && v.age() <= age + v.grid.step
                // Une image isolée ne dépend pas de ce qui a été affiché avant.
                && (input.continuous || (v.first_age == wanted_first && !v.skipped))
        });
        if !keep {
            let mut volume =
                GpuVolume::new(gpu, &self.pipelines, grid, system, (wanted_first, cycle));
            volume.detail = detail;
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
        let dt = grid.step;
        let most = (f32::from(MAX_STEPS_PER_FRAME) * VOLUME_STEP / dt).round() as u32;
        let ahead = if input.continuous {
            stagger(system.key) * dt
        } else {
            0.0
        };
        let since = age - volume.first_age + ahead;
        let behind = (since / dt + 1e-3).floor().max(0.0) as u32;
        let mut steps = behind.saturating_sub(volume.steps);
        if input.continuous && steps > most {
            // Fenêtre : le retard se rattrape en plusieurs images. Au-delà de la durée
            // d'installation, le temps perdu est sauté.
            let keep = (settle(p) / dt) as u32;
            if steps > keep && p.burst_kg <= 0.0 {
                volume.skip(steps - keep);
            }
            steps = most;
        }
        let fraction = if input.continuous && behind > volume.steps + steps {
            0.0
        } else {
            (since - behind as f32 * dt).clamp(0.0, dt)
        };
        // Entre deux pas, la lumière dans la fumée reste celle du dernier. Horloge arrêtée, elle
        // suit encore les lampes et l'heure du jour.
        volume.relight = steps > 0 || !input.continuous || fraction == volume.fraction;
        volume.fraction = fraction;
        let step = StepParams {
            params: *p,
            source: system.position,
            obstacles,
            light: volume.light(system).map_or(Vec3::MAX, |l| l.position),
        };
        volume.simulate(gpu, &self.pipelines, &step, steps, !input.continuous, None);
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
            if let Some(volume) = self.volumes.get(key).filter(|v| v.relight) {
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
            size,
        );
    }

    /// Vrai si dessiner les volumes du plus loin au plus proche ne suffit pas : deux zones se
    /// chevauchent, ou la plus lointaine peut en cacher une autre.
    pub(crate) fn entangled(&self, eye: Vec3) -> bool {
        let boxes: Vec<[Vec3; 2]> = self
            .order
            .iter()
            .filter_map(|key| self.volumes.get(key))
            .map(|v| [v.grid.origin, v.grid.origin + v.grid.size()])
            .collect();
        entangled(&boxes, eye)
    }

    /// Parcourt les volumes en demi-résolution, avant [`Self::draw`].
    pub(crate) fn draw_half(&self, encoder: &mut wgpu::CommandEncoder, size: (u32, u32)) {
        let Some(target) = self.pipelines.half_target.as_ref() else {
            return;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.volume_half"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // Un demi-pixel de large quand l'image a un nombre impair de pixels.
        let [w, h] = [size.0, size.1].map(|s| s as f32 * 0.5);
        pass.set_viewport(0.0, 0.0, w, h, 0.0, 1.0);
        self.draw_with(&mut pass, &self.pipelines.half);
    }

    /// Dessine les volumes dans la passe tardive (rien d'autre de transparent dans l'image).
    pub(crate) fn draw(&self, pass: &mut wgpu::RenderPass<'_>, samples: u32) {
        let (Some(direct), Some(target), Some(first)) = (
            self.pipelines.direct(samples),
            self.pipelines.half_target.as_ref(),
            self.order.first().and_then(|key| self.volumes.get(key)),
        ) else {
            return;
        };
        pass.set_pipeline(&direct.join);
        // Seulement pour la caméra, la même pour tous.
        pass.set_bind_group(0, first.draw_group(), &[]);
        pass.set_bind_group(1, &target.group, &[]);
        pass.draw(0..3, 0..1);
        self.draw_with(pass, &direct.edge);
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
    fn only_volumes_that_can_hide_each_other_are_sorted_per_pixel() {
        let at = |x: f32, z: f32| {
            let low = Vec3::new(x - 1.0, 0.0, z - 1.0);
            [low, low + Vec3::new(2.0, 3.0, 2.0)]
        };
        let eye = Vec3::new(0.0, 1.5, 6.0);
        assert!(!entangled(
            &[at(0.0, -9.0), at(0.5, -4.0), at(0.0, 0.0)],
            eye
        ));
        assert!(!entangled(&[at(-1.5, 0.0), at(1.5, 0.0)], eye));
        // Zones qui se chevauchent, puis rangées à l'envers.
        assert!(entangled(&[at(0.0, 0.0), at(0.5, 0.5)], eye));
        assert!(entangled(&[at(0.0, 0.0), at(0.0, -4.0)], eye));
    }

    #[test]
    fn grid_is_centered_on_its_source_and_follows_the_quality() {
        let s = system(VolumeParams::default());
        let low = VolumeGrid::new(&s, Quality::Low);
        let ultra = VolumeGrid::new(&s, Quality::Ultra);
        assert!(ultra.cells() > 2 * low.cells());
        assert!(
            (low.cells() as f32 / 25_000.0 - 1.0).abs() < 0.3,
            "{}",
            low.cells()
        );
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
    fn a_fire_has_fine_cells_in_its_flame_and_coarse_ones_in_its_smoke() {
        let grid = |heat_kw: f32, detail: f32| {
            let radius = 0.2 * (heat_kw / 60.0).powf(0.4);
            let size = Vec3::new(9.0, 14.0, 9.0) * radius;
            let params = VolumeParams {
                heat_kw,
                radius,
                size,
                detail,
                ..VolumeParams::default()
            };
            VolumeGrid::new(&system(params), Quality::High)
        };
        let fire = grid(60.0, 1.0);
        let up = |i: f32| fire.place(Vec3::new(0.0, i, 0.0)).y;
        let top = fire.dims[1] as f32;
        assert!((up(1.0) - up(0.0) - fire.cell).abs() < 1e-5);
        assert!(up(top) - up(top - 1.0) > 2.5 * fire.cell);
        // Le même feu en plus grand : les mêmes cellules, à l'échelle, et un pas plus long.
        let big = grid(600.0, 1.0);
        assert_eq!(fire.dims, big.dims);
        assert!((big.cell / fire.cell - 10f32.powf(0.4)).abs() < 0.01);
        assert!(big.step > 1.4 * fire.step);
        // Place et indice sont inverses, partout.
        for i in [0.0, 3.3, 11.0, 20.5, 38.9] {
            let i = Vec3::new(i, 0.9 * i, 0.5 * i);
            assert!((fire.index(fire.place(i)) - i).abs().max_element() < 1e-3);
        }
        // De loin : bien moins de cellules, sur la même zone.
        let far = grid(60.0, 0.5);
        assert!(
            3 * far.cells() < fire.cells(),
            "{} {}",
            far.cells(),
            fire.cells()
        );
        assert!((far.size() / fire.size() - 1.0).abs().max_element() < 0.35);
        // Et moins de pas par seconde : 45 au lieu de 60.
        assert!((1.0 / far.step - 45.0).abs() < 0.5, "{}", 1.0 / far.step);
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
