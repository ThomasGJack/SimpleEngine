//! Ciel, eau et nature (phase 22) : atmosphère physique (Rayleigh + Mie), nuages
//! volumétriques, brouillard de hauteur, pluie et neige, éclairs, océan (Gerstner), rivières,
//! herbe dense, vent, neige accumulée, saisons.
//!
//! Tout est décrit par un [`Sky`] (calculé depuis le composant ECS `Environment`) et des
//! listes d'eau ([`WaterSurface`]) et d'herbe ([`GrassPatch`]) passées dans `Frame3d`.

mod atmosphere;
mod heavens;
mod liquid;
mod sea;

use crate::three::pipelines::RenderPipeline;
use crate::three::post::HDR_FORMAT;
use std::ops::Range;
use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use wgpu::util::DeviceExt;

pub use atmosphere::{sky_radiance_cpu, sun_transmittance};
pub(crate) use heavens::source as heavens_source;
pub use heavens::{Heavens, Meteor, MoonLook, OLD_SUN_RADIUS, PlanetPoint};
pub use liquid::{
    LiquidKinds, LiquidLook, MAX_TANK_LAYERS, TankLayer, TankSurface, WakeField, WakeTable,
    WakeTrail,
};
pub(crate) use liquid::{LiquidRenderer, LiquidTargets, Reuse};
pub(crate) use sea::SeaEye;
pub use sea::SeaView;

use heavens::HeavensUniform;

use crate::three::clouds::shade_source;
use crate::three::cover;
use crate::three::post::{SceneWrite, scene_targets};
use crate::three::rain::RainRenderer;
use crate::{Camera3d, DirectionalLight, GpuContext, ImageData};

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// État du ciel et de la nature pour une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sky {
    /// Direction de propagation de la lumière du soleil (vers le bas le jour).
    pub sun_direction: Vec3,
    /// Couverture nuageuse (0 à 1).
    pub cloud_cover: f32,
    /// Densité du brouillard (par mètre).
    pub fog_density: f32,
    /// Hauteur caractéristique du brouillard (mètres).
    pub fog_height: f32,
    /// Précipitations (0 à 1).
    pub precipitation: f32,
    /// Pluie (mm/h) ; 0 : déduite de `precipitation`.
    pub rain_rate: f32,
    /// `true` : il neige (sinon il pleut, si `precipitation` > 0).
    pub snowing: bool,
    /// Neige accumulée au sol et sur la végétation (0 à 1).
    pub snow_cover: f32,
    /// Vent (X, Z) en m/s.
    pub wind: Vec2,
    /// Teinte saisonnière du feuillage (RGB linéaire).
    pub foliage_tint: Vec3,
    /// Temps en secondes (animation des nuages, vagues, herbe, pluie).
    pub time: f32,
    /// Orage : éclairs.
    pub lightning: bool,
    /// Part de l'air laissée sous soi (phase 170) : 0 au sol, 1 dans l'espace, où le ciel est
    /// noir et le soleil éclatant.
    pub vacuum: f32,
    /// Dans l'espace : un astre cache le soleil.
    pub eclipsed: bool,
    /// Astre vu de l'espace, dessiné sous la caméra.
    pub planet: Option<PlanetBelow>,
    /// `true` : ciel vivant (phase 159). Les nuages de l'image et leur ombre viennent alors de
    /// [`crate::three::CloudScene`] ; `cloud_cover` ne règle plus que la lumière diffuse.
    pub living: bool,
    /// Ciel vivant : lumière que les éclairs en cours envoient autour de la caméra (0 à 1).
    pub glow: f32,
    /// Astres (phase 211) ; `None` : une belle nuit d'été sans lune, et le clair de lune constant.
    pub heavens: Option<Heavens>,
    /// Phase 186 : lumière du jour rapportée à celle des lampes. 1 : échelle d'origine, où une
    /// lampe éclaire [`crate::REAL_DAYLIGHT`] fois trop à côté du soleil. Voir [`Self::scale`].
    pub daylight: f32,
}

impl Default for Sky {
    fn default() -> Self {
        Self {
            sun_direction: Vec3::new(-0.4, -0.8, -0.3).normalize(),
            cloud_cover: 0.2,
            fog_density: 0.0004,
            fog_height: 400.0,
            precipitation: 0.0,
            rain_rate: 0.0,
            snowing: false,
            snow_cover: 0.0,
            wind: Vec2::new(2.0, 1.0),
            foliage_tint: Vec3::ONE,
            time: 0.0,
            lightning: false,
            vacuum: 0.0,
            eclipsed: false,
            planet: None,
            living: false,
            glow: 0.0,
            heavens: None,
            daylight: 1.0,
        }
    }
}

impl Sky {
    /// Ce qui multiplie toute la lumière du ciel. La nuit de SE montre déjà ce que voit un œil
    /// habitué au noir : la vraie échelle du jour la rejoint au crépuscule, pendant que le soleil
    /// passe de l'horizon à 6° dessous.
    #[must_use]
    pub fn scale(&self) -> f32 {
        let set = ((self.to_sun().y + 0.105) / 0.105).clamp(0.0, 1.0);
        (self.daylight.max(1e-3) * self.thick_clouds()).powf(set.max(self.vacuum.clamp(0.0, 1.0)))
    }

    /// Part de la lumière que laissent passer les nuages de pluie, bien plus épais que les
    /// autres : 16 % du beau temps en tout (nimbostratus, Kasten et Czeplak, 1980), dont la
    /// couverture seule n'ôte qu'une partie. À l'échelle d'origine, le temps garde son allure ; un
    /// ciel vivant calcule l'épaisseur de ses nuages.
    fn thick_clouds(&self) -> f32 {
        if self.living || self.daylight <= 1.0 || self.precipitation <= 0.0 {
            1.0
        } else if self.lightning {
            0.6
        } else {
            0.37
        }
    }

    /// Direction vers le soleil (unitaire).
    #[must_use]
    pub fn to_sun(&self) -> Vec3 {
        (-self.sun_direction).normalize_or(Vec3::Y)
    }

    /// Pluie qui tombe (mm/h), 0 s'il neige.
    #[must_use]
    pub fn rain(&self) -> f32 {
        if self.snowing || self.vacuum > 0.0 {
            0.0
        } else if self.rain_rate > 0.0 {
            self.rain_rate
        } else {
            // L'inverse de la clarté perdue sous la pluie (`se_look::weather_at`).
            -12.0 * (1.0 - self.precipitation.clamp(0.0, 0.985)).ln()
        }
    }

    /// 1 la nuit, 0 le jour (transition au crépuscule).
    #[must_use]
    pub fn night(&self) -> f32 {
        ((0.08 - self.to_sun().y) / 0.16).clamp(0.0, 1.0)
    }

    /// Couleur et force du soleil : blanc pour le nôtre, assombri par une éclipse.
    #[must_use]
    pub fn sun_tint(&self) -> Vec3 {
        self.heavens.map_or(Vec3::ONE, |h| h.sun_tint)
    }

    /// Lumière de la nuit.
    fn night_light(&self) -> heavens::Night {
        self.heavens.unwrap_or_default().night(self.scale())
    }

    /// Lueur du ciel de nuit, déjà fondue au crépuscule, avec celle des villes à l'horizon.
    fn night_air(&self) -> Vec3 {
        self.night_dome() + self.night_light().town * (0.2 * self.night() * heavens::dusk(self))
    }

    /// Lueur du ciel de nuit, la même dans toutes les directions.
    fn night_dome(&self) -> Vec3 {
        let glow = self.night_light().air * self.night();
        if !self.heavens.is_some_and(|h| h.measured) {
            return glow;
        }
        // Les lampes et la lune ne comptent qu'une fois le jour parti.
        glow * heavens::dusk(self) + heavens::blue_hour(self) * self.scale()
    }

    /// Intensité de l'éclair à cet instant (0 à 1).
    #[must_use]
    pub fn flash(&self) -> f32 {
        if self.living {
            return self.glow;
        }
        if !self.lightning {
            return 0.0;
        }
        // Un éclair toutes les ~6 s en moyenne, bref (0,15 s).
        let slot = (self.time / 0.15).floor();
        let h = ((slot * 12.9898).sin() * 43_758.547).fract().abs();
        if h > 0.975 { 1.0 } else { 0.0 }
    }

    /// Lumière du soleil au sol (couleur, intensité, ambiante) déduite de l'atmosphère, des
    /// nuages et de l'heure : la même lumière éclaire les objets, l'eau, l'herbe et les arbres.
    #[must_use]
    pub fn light(&self) -> DirectionalLight {
        let ground = self.ground_light();
        if self.vacuum <= 0.0 {
            return ground;
        }
        // Sans air, le soleil n'est ni rougi ni adouci, et les ombres sont noires.
        let v = self.vacuum.min(1.0);
        let tint = self.sun_tint();
        let sun = if self.eclipsed {
            0.0
        } else {
            atmosphere::SUN_INTENSITY * self.scale()
        };
        DirectionalLight {
            direction: if v > 0.5 {
                self.sun_direction
            } else {
                ground.direction
            },
            color: ground.color.lerp(hue(tint), v),
            intensity: ground.intensity + (sun * tint.max_element() - ground.intensity) * v,
            ambient: ground.ambient.lerp(Vec3::splat(0.035 * self.scale()), v),
            shadows: ground.shadows || v > 0.5 && !self.eclipsed,
        }
    }

    /// Couverture qui change la lumière. Sous 0,5, les nuages dessinés voilent bien moins de ciel
    /// que `cloud_cover` ne le dit (0,2 % à 0,15) : la lumière suit ce qui est dessiné.
    /// Un ciel vivant donne déjà la part vraiment couverte.
    fn shading_cover(&self) -> f32 {
        let cover = self.cloud_cover.clamp(0.0, 1.0);
        if self.living {
            return cover;
        }
        let t = ((cover - 0.1) / 0.4).clamp(0.0, 1.0);
        cover * t * t * (3.0 - 2.0 * t)
    }

    fn ground_light(&self) -> DirectionalLight {
        let to_sun = self.to_sun();
        let day = (to_sun.y * 6.0 + 0.3).clamp(0.0, 1.0);
        let transmit = sun_transmittance(to_sun) * self.sun_tint();
        // Ciel vivant : la carte d'ombre des nuages s'en charge, lieu par lieu.
        let clouds = if self.living {
            1.0
        } else {
            1.0 - 0.75 * self.shading_cover().powf(1.5)
        };
        // Nuages d'orage : bien plus sombres qu'un ciel de pluie (l'éclair rallume tout).
        let gloom = if self.lightning { 0.55 } else { 1.0 };
        // L'ambiante est la lumière que le ciel apporte vraiment.
        let ambient = self.diffuse_light();
        // Un éclair éclaire autant la nuit que le jour.
        let ambient = if self.living {
            ambient + Vec3::new(0.72, 0.8, 1.0) * (self.glow * self.scale())
        } else {
            ambient
        };
        if to_sun.y <= -0.02 {
            // La nuit, la lune la plus claire éclaire à son tour, et son ombre est la sienne.
            let moon = self.night_light().moon;
            let measured = self.heavens.is_some_and(|h| h.measured);
            let (toward, color, power) = moon.unwrap_or((Vec3::Y, Vec3::ONE, 0.0));
            return DirectionalLight {
                direction: -toward,
                color,
                intensity: if measured {
                    power * clouds * gloom * self.night()
                } else {
                    power
                },
                ambient,
                shadows: measured
                    && power > 0.004
                    && toward.y > 0.05
                    && (self.living || self.cloud_cover < 0.8),
            };
        }
        DirectionalLight {
            direction: self.sun_direction,
            color: hue(transmit),
            intensity: atmosphere::SUN_INTENSITY
                * self.scale()
                * day
                * clouds
                * gloom
                * transmit.max_element(),
            ambient,
            shadows: (self.living || self.cloud_cover < 0.8) && day > 0.05,
        }
    }

    /// Lumière moyenne du ciel reçue par une surface horizontale (éclairement / π), à la même
    /// échelle que le soleil de [`Self::light`] : par beau temps, le ciel apporte 10 à 20 % de
    /// la lumière du soleil. Sert à l'ambiante et à l'éclairage indirect (Lueur).
    #[must_use]
    pub fn diffuse_light(&self) -> Vec3 {
        self.ground_diffuse().lerp(
            Vec3::splat(0.01 * self.scale()),
            self.vacuum.clamp(0.0, 1.0),
        )
    }

    fn ground_diffuse(&self) -> Vec3 {
        let to_sun = self.to_sun();
        // Intégrale pondérée par le cosinus : 4 hauteurs × 6 azimuts d'égale importance.
        let mut sum = Vec3::ZERO;
        for ring in 0..4 {
            let sin2 = (ring as f32 + 0.5) / 4.0;
            let (radius, up) = (sin2.sqrt(), (1.0 - sin2).sqrt());
            for k in 0..6 {
                let a = (k as f32 + 0.5 * (ring % 2) as f32) * std::f32::consts::TAU / 6.0;
                let dir = Vec3::new(radius * a.cos(), up, radius * a.sin());
                sum += sky_radiance_cpu(dir, to_sun);
            }
        }
        let sky = sum / 24.0 * self.sun_tint() * self.scale();
        let flash = if self.living { 0.0 } else { self.flash() };
        // Un ciel couvert éclaire presque autant, mais sans couleur.
        let gray = Vec3::splat(sky.dot(Vec3::new(0.3, 0.5, 0.2)));
        let gloom = if self.lightning { 0.55 } else { 1.0 };
        sky.lerp(gray * 1.2, self.shading_cover())
            * (gloom * (1.0 - 0.3 * self.precipitation) * (1.0 + flash * 4.0 / gloom))
            + self.night_air()
    }

    /// Couleur du brouillard (HDR) : horizon dans la direction opposée au soleil, grisée par
    /// les nuages.
    #[must_use]
    pub fn fog_color(&self) -> Vec3 {
        let to_sun = self.to_sun();
        let horizon_dir = Vec3::new(-to_sun.x, 0.05, -to_sun.z).normalize_or(Vec3::X);
        let horizon = sky_radiance_cpu(horizon_dir, to_sun) * self.sun_tint() * self.scale();
        let gray = Vec3::splat(horizon.dot(Vec3::new(0.3, 0.5, 0.2)));
        let base = horizon.lerp(
            gray,
            (self.shading_cover() * 0.8 + self.precipitation * 0.3).min(1.0),
        );
        (1.0 - self.vacuum.clamp(0.0, 1.0)) * base * (1.0 - 0.3 * self.precipitation)
            + self.night_air()
    }
}

/// Couleur d'une lumière, sans sa force.
fn hue(light: Vec3) -> Vec3 {
    light / light.max_element().max(1e-4)
}

/// Une étendue d'eau ou d'un autre liquide.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterSurface {
    /// Centre (la hauteur est le niveau de l'eau).
    pub center: Vec3,
    /// Taille (X, Z) en mètres.
    pub size: Vec2,
    /// `true` : rivière (courant, pas de houle).
    pub river: bool,
    /// Hauteur des vagues (mètres).
    pub wave_height: f32,
    /// Courant (m/s).
    pub flow: Vec2,
    /// Profondeur (mètres) : au-delà, le fond n'est plus visible.
    pub depth: f32,
    /// Épaisseur de glace en surface (mètres).
    pub ice: f32,
    /// Aspect du liquide.
    pub look: LiquidLook,
    /// Sillages des bateaux.
    pub wakes: Option<WakeField>,
    /// Phase 161 : liquide qui coule, dessiné par ces maillages au lieu d'un rectangle.
    pub flowing: Option<FlowingSurface>,
    /// Phase 196 : mer réelle, levée par le vent. Elle remplace `wave_height`.
    pub sea: Option<SeaView>,
}

impl WaterSurface {
    /// Mer réelle à dessiner : la glace l'étouffe, un liquide qui coule n'en a pas.
    pub(crate) fn living_sea(&self) -> Option<&SeaView> {
        (self.sea.as_ref()).filter(|_| self.flowing.is_none() && self.ice <= 0.0)
    }

    /// Hauteur que ses vagues ne dépassent presque jamais (m).
    pub(crate) fn crest(&self) -> f32 {
        let sea = self.living_sea().map(|s| 1.2 * s.now.height + 0.5);
        sea.unwrap_or(self.wave_height * 2.0)
    }
}

/// Surface d'un liquide qui coule.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlowingSurface {
    /// `true` : gouttes. Les maillages sont fermés, [`FlowVertex::slope`] est la normale pliée
    /// (voir [`fold_normal`]), `flow` et `rise` sont la vitesse entière.
    pub drops: bool,
    /// Maillages visibles. Un même `Arc` n'est envoyé au GPU qu'une fois.
    pub meshes: Vec<Arc<FlowMesh>>,
    /// Retard de l'image sur les maillages (s) : la surface y était plus basse ou plus haute
    /// selon [`FlowVertex::rise`].
    pub lag: f32,
    /// Le liquide peut mousser (ni boue, ni lave).
    pub foams: bool,
}

/// Morceau de surface.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FlowMesh {
    /// Sommets.
    pub vertices: Vec<FlowVertex>,
    /// Triangles.
    pub indices: Vec<u16>,
}

/// Normale pliée sur un carré : deux nombres au lieu de trois.
#[must_use]
pub fn fold_normal(n: Vec3) -> [f32; 2] {
    let n = n / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-9);
    if n.y >= 0.0 {
        return [n.x, n.z];
    }
    let side = |v: f32| if v < 0.0 { -1.0 } else { 1.0 };
    [(1.0 - n.z.abs()) * side(n.x), (1.0 - n.x.abs()) * side(n.z)]
}

/// Sommet d'un [`FlowMesh`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct FlowVertex {
    /// Position dans le monde (m).
    pub position: [f32; 3],
    /// Pente de la surface vers +X et +Z.
    pub slope: [f32; 2],
    /// Courant (m/s).
    pub flow: [f32; 2],
    /// Épaisseur de liquide (m).
    pub depth: f32,
    /// Vitesse de montée de la surface (m/s).
    pub rise: f32,
    /// Part couverte d'écume (0 à 1).
    pub foam: f32,
    /// Lumière que les grains en suspension arrêtent, par mètre d'eau (1/m).
    pub murk: f32,
}

/// Une zone d'herbe dense.
#[derive(Debug, Clone, PartialEq)]
pub struct GrassPatch {
    /// Centre (la hauteur est celle du sol).
    pub center: Vec3,
    /// Taille (X, Z) en mètres.
    pub area: Vec2,
    /// Brins par mètre carré.
    pub density: f32,
    /// Hauteur moyenne des brins.
    pub height: f32,
    /// Rayon d'affichage autour de la caméra.
    pub radius: f32,
    /// Couleur d'été.
    pub color: Vec3,
    /// Relief et forme de la zone ; `None` : plate et pleine.
    pub ground: Option<Arc<GrassMap>>,
}

/// Pixels par côté d'un bloc de [`GrassMap`].
const GRASS_BLOCK: u32 = 8;

/// Carte du sol d'une zone d'herbe, étirée sur toute sa surface.
#[derive(Debug, PartialEq)]
pub struct GrassMap {
    image: ImageData,
    low: f32,
    high: f32,
    /// Hauteurs extrêmes là où l'herbe pousse, par bloc de pixels ; `None` : aucune herbe.
    blocks: Vec<Option<[f32; 2]>>,
}

impl GrassMap {
    /// `image` : rouge et vert, hauteur sur 16 bits entre `low` et `high` (m, depuis le centre de
    /// la zone) ; bleu, herbe de 0 à 255.
    #[must_use]
    pub fn new(image: ImageData, low: f32, high: f32) -> Self {
        let (w, h) = (image.width(), image.height());
        let wide = w.div_ceil(GRASS_BLOCK);
        let mut blocks = vec![None; (wide * h.div_ceil(GRASS_BLOCK)) as usize];
        for (i, p) in image.rgba().as_chunks::<4>().0.iter().enumerate() {
            if p[2] == 0 {
                continue;
            }
            let (x, y) = (i as u32 % w, i as u32 / w);
            let part = f32::from(u16::from_be_bytes([p[0], p[1]])) / 65_535.0;
            let height = low + (high - low) * part;
            let block: &mut Option<[f32; 2]> =
                &mut blocks[(x / GRASS_BLOCK + wide * (y / GRASS_BLOCK)) as usize];
            let [a, b] = block.unwrap_or([height; 2]);
            *block = Some([a.min(height), b.max(height)]);
        }
        Self {
            image,
            low,
            high,
            blocks,
        }
    }

    /// Hauteurs extrêmes de l'herbe entre deux coins, en parts de la zone (0 à 1).
    fn between(&self, lo: Vec2, hi: Vec2) -> Option<[f32; 2]> {
        let (w, h) = (self.image.width(), self.image.height());
        let size = Vec2::new(w as f32, h as f32);
        // Un pixel de marge : le shader mélange les quatre pixels voisins.
        let cell = |p: Vec2, more: f32| {
            (p * size + more).clamp(Vec2::ZERO, size - 1.0).as_uvec2() / GRASS_BLOCK
        };
        let (from, to) = (cell(lo, -1.5), cell(hi, 1.5));
        let wide = w.div_ceil(GRASS_BLOCK);
        (from.y..=to.y)
            .flat_map(|y| (from.x..=to.x).map(move |x| (x + wide * y) as usize))
            .filter_map(|i| self.blocks.get(i).copied().flatten())
            .reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])])
    }
}

/// Brins par place de la grille (`BLADES` dans `grass.wgsl`).
const BLADES: u32 = 3;
/// Places par côté d'un carré de la grille (`TILE` dans `grass.wgsl`).
const GRASS_TILE: u32 = 32;

/// Lumières de l'image, cartes d'ombre du soleil et des lampes.
pub(crate) type GrassLights<'a> = (
    &'a wgpu::Buffer,
    &'a wgpu::TextureView,
    &'a wgpu::TextureView,
);

impl GrassPatch {
    /// (écart entre brins, brins par côté de la grille autour de la caméra).
    #[must_use]
    pub fn grid(&self) -> (f32, u32) {
        let density = self.density.clamp(0.5, 400.0);
        let spacing = 1.0 / density.sqrt();
        let radius = self.radius.clamp(1.0, 200.0);
        // Au plus ~1 million de brins par zone.
        let side = ((radius * 2.0 / spacing).ceil() as u32).clamp(2, 1024);
        (radius * 2.0 / side as f32, side)
    }

    /// Instances à dessiner : les carrés de la grille qui touchent la zone, le rayon d'affichage
    /// et l'image. `rest` : reste de l'origine dans une place ([`GrassUniform`]). Une zone de 5 m
    /// de large parcourait sinon le million de places autour de la caméra.
    fn visible_tiles(&self, view_proj: glam::Mat4, eye: Vec3, rest: Vec2) -> Vec<Range<u32>> {
        let (spacing, side) = self.grid();
        let radius = self.radius.clamp(1.0, 200.0);
        let tiles = side.div_ceil(GRASS_TILE);
        let count = GRASS_TILE * GRASS_TILE;
        let first = ((Vec2::new(eye.x, eye.z) + rest) / spacing).floor() - (side / 2) as f32;
        // Un brin couché par le vent sort de sa place d'au plus sa longueur.
        let reach = self.height * 1.4;
        let margin = Vec2::splat(reach + spacing);
        let middle = Vec2::new(self.center.x, self.center.z);
        let edge = self.area * 0.5 + spacing;
        let planes = {
            let (x, y, z, w) = (
                view_proj.row(0),
                view_proj.row(1),
                view_proj.row(2),
                view_proj.row(3),
            );
            [w + x, w - x, w + y, w - y, z]
        };
        let mut found: Vec<Range<u32>> = Vec::new();
        for tile in 0..tiles * tiles {
            let at = Vec2::new((tile % tiles) as f32, (tile / tiles) as f32) * GRASS_TILE as f32;
            let lo = (first + at) * spacing - rest;
            let hi = lo + GRASS_TILE as f32 * spacing;
            let apart = (lo - middle).max(middle - hi);
            let near = Vec2::new(eye.x, eye.z).clamp(lo - spacing, hi + spacing);
            if apart.x > edge.x
                || apart.y > edge.y
                || near.distance(Vec2::new(eye.x, eye.z)) > radius
            {
                continue;
            }
            let (mut floor, mut top) = (self.center.y, self.center.y);
            if let Some(map) = &self.ground {
                let part = |p: Vec2| (p - middle) / self.area.max(Vec2::splat(0.01)) + 0.5;
                let Some([a, b]) = map.between(part(lo), part(hi)) else {
                    continue;
                };
                (floor, top) = (floor + a, top + b);
            }
            let (lo, hi) = (lo - margin, hi + margin);
            let low = Vec3::new(lo.x, floor - reach, lo.y);
            let high = Vec3::new(hi.x, top + reach, hi.y);
            // Le coin le plus avancé vers l'intérieur de chaque plan.
            let hidden = planes.iter().any(|p| {
                let n = p.truncate();
                n.dot(Vec3::select(n.cmpge(Vec3::ZERO), high, low)) + p.w < 0.0
            });
            if hidden {
                continue;
            }
            let range = tile * count..(tile + 1) * count;
            match found.last_mut() {
                Some(last) if last.end == range.start => last.end = range.end,
                _ => found.push(range),
            }
        }
        found
    }
}

/// Inverse calculé en `f64` : en `f32`, une caméra à 1 km de l'origine de l'image fausse la direction
/// de chaque pixel, et les nuages de l'horizon, à plus de 100 km, glissent (phase 113).
pub(crate) fn exact_inverse(view_proj: glam::Mat4) -> glam::Mat4 {
    view_proj.as_dmat4().inverse().as_mat4()
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct NatureUniform {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    sun: [f32; 4],
    sun_color: [f32; 4],
    params: [f32; 4],
    wind: [f32; 4],
    tint: [f32; 4],
    fog_color: [f32; 4],
    ambient: [f32; 4],
    origin: [f32; 4],
    planet: [f32; 4],
    planet_turn: [f32; 4],
    planet_air: [f32; 4],
    night: [f32; 4],
    sun_look: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GrassUniform {
    center: [f32; 4],
    size: [f32; 4],
    color: [f32; 4],
    origin: [f32; 4],
    relief: [f32; 4],
}

/// Astre vu de l'espace, calculé pixel par pixel : océans, terres, nuages et air (phase 170).
/// Distances en kilomètres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlanetBelow {
    /// Centre vu de la caméra.
    pub center: Vec3,
    /// Rayon.
    pub radius: f32,
    /// Orientation.
    pub turn: glam::Quat,
    /// Altitude de la caméra.
    pub altitude: f32,
    /// Hauteur où l'air est e fois moins dense ; 0 sans air.
    pub air: f32,
    /// Océans, terres et nuages ; sinon roche et cratères.
    pub alive: bool,
}

/// Paramètres de nature passés aux arbres massifs (vent, saison, neige).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct FoliageParams {
    /// Vent (X, Z) en m/s.
    pub wind: Vec2,
    /// Temps (s).
    pub time: f32,
    /// Neige au sol (0 à 1).
    pub snow: f32,
    /// Teinte saisonnière.
    pub tint: Vec3,
}

impl From<&Sky> for FoliageParams {
    fn from(sky: &Sky) -> Self {
        Self {
            wind: sky.wind,
            time: sky.time,
            snow: sky.snow_cover,
            tint: sky.foliage_tint,
        }
    }
}

/// Pipelines de la passe HDR de la scène pour un nombre d'échantillons.
struct ScenePipelines {
    sky: RenderPipeline,
    grass: RenderPipeline,
}

/// Cibles de la passe de la scène, pour les ciels dessinés par un autre module.
pub(crate) struct NatureTargets;

impl NatureTargets {
    /// Pipeline d'un ciel plein écran, au plan lointain.
    pub(crate) fn sky_pipeline(
        device: &wgpu::Device,
        named: (&str, &wgpu::PipelineLayout),
        shader: (&wgpu::ShaderModule, &str, &str),
        samples: u32,
    ) -> RenderPipeline {
        let depth = depth_state(false, wgpu::CompareFunction::LessEqual);
        nature_pipeline(
            device,
            named,
            shader,
            (Some(depth), None),
            (samples, true, SceneWrite::Overlay),
        )
    }

    /// Pipeline plein écran mélangé par-dessus l'image résolue ; son groupe 2 est la profondeur
    /// de la scène (disposition renvoyée).
    pub(crate) fn over_pipeline(
        device: &wgpu::Device,
        shader: &wgpu::ShaderModule,
        [nature, clouds]: [&wgpu::BindGroupLayout; 2],
    ) -> (RenderPipeline, wgpu::BindGroupLayout) {
        let depth = depth_layout(device);
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.clouds_over"),
            bind_group_layouts: &[Some(nature), Some(clouds), Some(&depth)],
            immediate_size: 0,
        });
        let pipeline = Self::veil_pipeline(
            device,
            ("se_render.clouds_over", &layout),
            (shader, "vs_over", "fs_over"),
        );
        (pipeline, depth)
    }

    /// Pipeline plein écran mélangé par-dessus l'image, la lumière indirecte et le reflet.
    pub(crate) fn veil_pipeline(
        device: &wgpu::Device,
        named: (&str, &wgpu::PipelineLayout),
        shader: (&wgpu::ShaderModule, &str, &str),
    ) -> RenderPipeline {
        nature_pipeline(
            device,
            named,
            shader,
            (None, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)),
            (1, false, SceneWrite::Veil),
        )
    }

    /// Pipeline de petites bandes (gouttes, brume), couleur prémultipliée dans une couche à part.
    pub(crate) fn strip_pipeline(
        device: &wgpu::Device,
        (label, layout): (&str, &wgpu::PipelineLayout),
        (shader, vs, fs): (&wgpu::ShaderModule, &str, &str),
        constants: &[(&str, f64)],
    ) -> RenderPipeline {
        let options = wgpu::PipelineCompilationOptions {
            constants,
            ..Default::default()
        };
        let layer = wgpu::ColorTargetState {
            format: HDR_FORMAT,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        };
        crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs),
                    compilation_options: options.clone(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..wgpu::PrimitiveState::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs),
                    compilation_options: options.clone(),
                    targets: &[Some(layer)],
                }),
                multiview_mask: None,
                cache: None,
            },
        )
    }

    /// Pipeline d'un ciel dessiné seul dans une image `format`.
    pub(crate) fn alone_pipeline(
        device: &wgpu::Device,
        (shader, vs, fs): (&wgpu::ShaderModule, &str, &str),
        [nature, clouds]: [&wgpu::BindGroupLayout; 2],
        format: wgpu::TextureFormat,
    ) -> RenderPipeline {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.sky_alone"),
            bind_group_layouts: &[Some(nature), Some(clouds)],
            immediate_size: 0,
        });
        crate::three::pipelines::render(
            device,
            &wgpu::RenderPipelineDescriptor {
                label: Some("se_render.sky_alone"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(vs),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(fs),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(format.into())],
                }),
                multiview_mask: None,
                cache: None,
            },
        )
    }

    /// Passe par-dessus des images déjà résolues.
    pub(crate) fn over_pass<'e, const N: usize>(
        encoder: &'e mut wgpu::CommandEncoder,
        targets: [&wgpu::TextureView; N],
    ) -> wgpu::RenderPass<'e> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.nature_post_pass"),
            color_attachments: &targets.map(|view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })
            }),
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }
}

impl ScenePipelines {
    fn new(
        device: &wgpu::Device,
        [sky, grass]: &[wgpu::ShaderModule; 2],
        [sky_layout, item_layout]: &[wgpu::PipelineLayout; 2],
        samples: u32,
    ) -> Self {
        Self {
            sky: nature_pipeline(
                device,
                ("se_render.sky", sky_layout),
                (sky, "vs_sky", "fs_sky"),
                (
                    Some(depth_state(false, wgpu::CompareFunction::LessEqual)),
                    None,
                ),
                (samples, true, SceneWrite::Overlay),
            ),
            grass: nature_pipeline(
                device,
                ("se_render.grass", item_layout),
                (grass, "vs_grass", "fs_grass"),
                (Some(depth_state(true, wgpu::CompareFunction::Less)), None),
                (samples, true, SceneWrite::Flat),
            ),
        }
    }
}

fn depth_state(write: bool, compare: wgpu::CompareFunction) -> wgpu::DepthStencilState {
    wgpu::DepthStencilState {
        format: DEPTH_FORMAT,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: wgpu::StencilState::default(),
        bias: wgpu::DepthBiasState::default(),
    }
}

/// Profondeur de la scène, lue par les passes par-dessus l'image.
fn depth_layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.nature_depth_layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                // Profondeur lue comme flottant (`Depth32Float` ou sa copie R32Float
                // quand la scène est en MSAA).
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        }],
    })
}

/// Pipeline plein écran ou de surface. `scene` : cibles de la passe HDR de la scène
/// sinon couleur, lumière indirecte et reflet déjà résolus.
fn nature_pipeline(
    device: &wgpu::Device,
    (label, layout): (&str, &wgpu::PipelineLayout),
    (shader, vs, fs): (&wgpu::ShaderModule, &str, &str),
    (depth, blend): (Option<wgpu::DepthStencilState>, Option<wgpu::BlendState>),
    (samples, scene, write): (u32, bool, SceneWrite),
) -> RenderPipeline {
    let targets = scene_targets(blend, write);
    // Hors de la passe de la scène : couleur, lumière indirecte et reflet.
    let resolved = [targets[0].clone(), targets[2].clone(), targets[3].clone()];
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: depth,
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: if scene { &targets[..] } else { &resolved },
            }),
            multiview_mask: None,
            cache: None,
        },
    )
}

/// Zone d'herbe prête à dessiner, avec la carte du sol qu'elle montre.
struct GrassItem {
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    map: Option<Arc<GrassMap>>,
}

/// Envoie une image lue pixel par pixel dans le shader de l'herbe.
fn grass_texture(gpu: &GpuContext, (width, height): (u32, u32), rgba: &[u8]) -> wgpu::TextureView {
    gpu.device
        .create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("se_render.grass_map"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba,
        )
        .create_view(&wgpu::TextureViewDescriptor::default())
}

/// Dessine le ciel, l'herbe et les effets d'après-rendu.
pub struct NatureRenderer {
    /// Ciel et herbe (passe HDR de la scène) par nombre d'échantillons MSAA.
    scene_pipelines: Vec<(u32, ScenePipelines)>,
    shaders: [wgpu::ShaderModule; 2],
    layouts: [wgpu::PipelineLayout; 2],
    post_pipeline: RenderPipeline,
    /// Couches de pluie posées par `post.wgsl`.
    rain_layout: wgpu::BindGroupLayout,
    /// Couche de pluie d'un seul texel vide, quand il ne pleut pas.
    dry: wgpu::TextureView,
    uniform: wgpu::Buffer,
    /// Astres (phase 211), et carte des étoiles, remplie au premier besoin.
    heavens: wgpu::Buffer,
    heavens_map: wgpu::Texture,
    map_ready: bool,
    /// Uniforme du ciel et de la lumière, partagée avec les liquides.
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    item_layout: wgpu::BindGroupLayout,
    /// Lampes et ombres reçues par l'herbe.
    lit_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    depth_layout: wgpu::BindGroupLayout,
    cover_layout: wgpu::BindGroupLayout,
    items: Vec<GrassItem>,
    /// Image d'un pixel des zones sans carte.
    no_map: Option<wgpu::TextureView>,
    /// Instances visibles de chaque zone d'herbe.
    grass_tiles: Vec<Vec<Range<u32>>>,
    /// Empreinte du ciel (image de référence, phase 149).
    sky_key: u64,
    /// Phase 113 : origine de l'image.
    pub(crate) origin: DVec3,
}

fn source(main: &str) -> String {
    format!(
        "{}\n{}\n{}\n{main}",
        include_str!("common.wgsl"),
        heavens::source(),
        super::wind_map::shader_block(0, 1)
    )
}

impl NatureRenderer {
    /// Crée les pipelines. Tout est dessiné en couleur linéaire dans le tampon HDR de la scène
    /// (phase 19) : le tone mapping est fait par le post-traitement.
    /// `clouds` : disposition du groupe des nuages, pour leur ombre (phase 159).
    #[must_use]
    pub(crate) fn new(
        gpu: &GpuContext,
        clouds: &wgpu::BindGroupLayout,
        wind: &wgpu::Buffer,
    ) -> Self {
        let device = &gpu.device;
        let module = |label: &str, main: &str| {
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source(main).into()),
            })
        };
        let sky = module("se_render.sky_shader", include_str!("sky.wgsl"));
        let grass = module(
            "se_render.grass_shader",
            &[
                &super::effects::lights_source(),
                include_str!("grass.wgsl"),
                super::brdf::LEAF_WGSL,
                &shade_source(2),
            ]
            .concat(),
        );
        let post = module(
            "se_render.nature_post_shader",
            &[
                include_str!("haze.wgsl"),
                include_str!("post.wgsl"),
                &cover::source(2, [0, 1]),
            ]
            .concat(),
        );
        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.nature_layout"),
            entries: &[
                uniform_entry(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ),
                uniform_entry(1, wgpu::ShaderStages::VERTEX_FRAGMENT),
                uniform_entry(
                    2,
                    wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                ),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let item_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.nature_item_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let seen_by_blades = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX,
            ty,
            count: None,
        };
        let shadow_maps = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Depth,
            view_dimension: wgpu::TextureViewDimension::D2Array,
            multisampled: false,
        };
        let lit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.grass_lights_layout"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX),
                seen_by_blades(1, shadow_maps),
                seen_by_blades(2, shadow_maps),
                seen_by_blades(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                ),
            ],
        });
        let depth_layout = depth_layout(device);
        let cover_layout = cover::layout(device);
        let sky_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.sky"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let item_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.nature_items"),
            bind_group_layouts: &[
                Some(&layout),
                Some(&item_layout),
                Some(clouds),
                Some(&lit_layout),
            ],
            immediate_size: 0,
        });
        let rain_layout = super::rain::layers_layout(device);
        let post_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.nature_post"),
            bind_group_layouts: &[
                Some(&layout),
                Some(&depth_layout),
                Some(&cover_layout),
                Some(&rain_layout),
            ],
            immediate_size: 0,
        });
        // Brouillard et pluie : par-dessus l'image HDR résolue (pas de MSAA).
        let post_pipeline = nature_pipeline(
            device,
            ("se_render.nature_post", &post_layout),
            (&post, "vs_post", "fs_post"),
            (None, Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)),
            (1, false, SceneWrite::Veil),
        );
        let shaders = [sky, grass];
        let layouts = [sky_layout, item_pipeline_layout];
        let first = ScenePipelines::new(device, &shaders, &layouts, 1);
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.nature_uniform"),
            size: std::mem::size_of::<NatureUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        heavens::prepare_map();
        let heavens = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.heavens"),
            size: std::mem::size_of::<HeavensUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let heavens_map = heavens::map_texture(device);
        let map_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.heavens_smooth"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let map_view = heavens_map.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.nature_group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wind.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: heavens.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&map_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&map_sampler),
                },
            ],
        });
        Self {
            scene_pipelines: vec![(1, first)],
            shaders,
            layouts,
            post_pipeline,
            uniform,
            heavens,
            heavens_map,
            map_ready: false,
            layout,
            group,
            item_layout,
            lit_layout,
            shadow_sampler: super::effects::medium_shadow_sampler(device),
            depth_layout,
            cover_layout,
            rain_layout,
            dry: super::rain::layer(device, (1, 1)),
            items: Vec::new(),
            no_map: None,
            grass_tiles: Vec::new(),
            sky_key: 0,
            origin: DVec3::ZERO,
        }
    }

    /// Disposition et groupe de l'uniforme commune (ciel, lumière, caméra).
    pub(crate) fn shared(&self) -> (&wgpu::BindGroupLayout, &wgpu::BindGroup) {
        (&self.layout, &self.group)
    }

    /// Prépare une image sans ciel : les liquides y reflètent la couleur de fond.
    pub(crate) fn prepare_without_sky(
        &self,
        gpu: &GpuContext,
        camera: &Camera3d,
        aspect: f32,
        (light, clear, time): (&DirectionalLight, [f64; 4], f32),
    ) {
        let view_proj = camera.view_projection(aspect);
        let background = Vec3::new(clear[0] as f32, clear[1] as f32, clear[2] as f32);
        let uniform = NatureUniform {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: exact_inverse(view_proj).to_cols_array_2d(),
            camera: camera.position.extend(time).to_array(),
            sun: (-light.direction)
                .normalize_or(Vec3::Y)
                .extend(0.0)
                .to_array(),
            sun_color: light.color.extend(light.intensity.max(0.0)).to_array(),
            params: [0.0; 4],
            wind: [0.0; 4],
            tint: [1.0, 1.0, 1.0, 1.0],
            fog_color: background.extend(1.0).to_array(),
            ambient: light.ambient.extend(0.0).to_array(),
            origin: self.origin.as_vec3().extend(0.0).to_array(),
            planet: [0.0; 4],
            planet_turn: [0.0; 4],
            planet_air: [0.0; 4],
            night: [0.0, 0.0, 0.0, 1.0],
            sun_look: [1.0, 1.0, 1.0, OLD_SUN_RADIUS],
        };
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
    }

    /// Uniforme partagé des shaders de nature.
    pub(crate) fn uniform(&self) -> &wgpu::Buffer {
        &self.uniform
    }

    /// Change quand le ciel change (heure, nuages, vent, position de la caméra).
    pub(crate) fn sky_key(&self) -> u64 {
        self.sky_key
    }

    /// Prépare l'image : uniformes du ciel et de chaque zone d'herbe.
    pub fn prepare(
        &mut self,
        gpu: &GpuContext,
        sky: &Sky,
        camera: &Camera3d,
        (width, height): (u32, u32),
        grass: &[GrassPatch],
    ) {
        let height = height.max(1) as f32;
        let aspect = width as f32 / height;
        let view_proj = camera.view_projection(aspect);
        let light = sky.light();
        let to_sun = sky.to_sun();
        // Une éclipse cache le disque sans en ternir le bord ; un autre soleil a sa couleur.
        let tint = sky.heavens.map_or(Vec3::ONE, |h| {
            let t = hue(h.sun_tint);
            if t == Vec3::ZERO { Vec3::ONE } else { t }
        });
        let sun_color = tint
            * sun_transmittance(to_sun).lerp(
                Vec3::splat(if sky.eclipsed { 0.0 } else { 1.0 }),
                sky.vacuum.clamp(0.0, 1.0),
            );
        let fog = sky.fog_color();
        let uniform = NatureUniform {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: exact_inverse(view_proj).to_cols_array_2d(),
            camera: camera.position.extend(sky.time).to_array(),
            sun: to_sun.extend(sky.night()).to_array(),
            sun_color: [
                sun_color.x,
                sun_color.y,
                sun_color.z,
                if to_sun.y > -0.02 || sky.vacuum > 0.5 {
                    light.intensity
                } else {
                    0.0
                },
            ],
            params: [
                sky.cloud_cover,
                sky.fog_density * (1.0 - sky.vacuum.clamp(0.0, 1.0)),
                sky.precipitation,
                sky.snow_cover,
            ],
            wind: [
                sky.wind.x,
                sky.wind.y,
                if sky.snowing { 1.0 } else { 0.0 },
                // Un éclair du ciel vivant éclaire les choses et la pluie, il ne blanchit pas
                // l'image : il est compté en négatif.
                if sky.living { -sky.glow } else { sky.flash() },
            ],
            tint: sky.foliage_tint.extend(sky.scale()).to_array(),
            fog_color: fog.extend(sky.fog_height.max(1.0)).to_array(),
            ambient: light.ambient.extend(1.0).to_array(),
            origin: (self.origin.as_vec3())
                .extend(sky.vacuum.clamp(0.0, 1.0))
                .to_array(),
            planet: (sky.planet).map_or([0.0; 4], |p| p.center.extend(p.radius).to_array()),
            planet_turn: sky.planet.map_or([0.0; 4], |p| p.turn.to_array()),
            planet_air: sky.planet.map_or([0.0; 4], |p| {
                let pixel = camera.fov_y / 1080.0;
                [p.altitude, p.air, if p.alive { 1.0 } else { 0.0 }, pixel]
            }),
            night: (sky.night_dome())
                .extend(heavens::squash(to_sun.y))
                .to_array(),
            sun_look: (sky.sun_tint() * sky.scale())
                .extend(sky.heavens.map_or(OLD_SUN_RADIUS, |h| h.sun_radius))
                .to_array(),
        };
        let astres = HeavensUniform::new(sky, camera.fov_y / height);
        gpu.queue
            .write_buffer(&self.heavens, 0, bytemuck::bytes_of(&astres));
        if !self.map_ready && (sky.to_sun().y < 0.02 || sky.vacuum > 0.0 || astres.has_moon()) {
            self.map_ready = true;
            heavens::upload(&gpu.queue, &self.heavens_map);
        }
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        // Tout sauf les matrices : ce qui change le ciel vu dans une direction donnée.
        self.sky_key = super::reference::hash_words(1, &bytemuck::bytes_of(&uniform)[128..]);
        self.grass_tiles.clear();
        for (i, g) in grass.iter().enumerate() {
            let (spacing, side) = g.grid();
            // Brins numérotés depuis le centre du monde : les mêmes quelle que soit l'origine.
            let cells = (self.origin / f64::from(spacing)).floor();
            let rest = self.origin - cells * f64::from(spacing);
            self.grass_tiles.push(g.visible_tiles(
                glam::Mat4::from_cols_array_2d(&uniform.view_proj),
                Vec3::from_slice(&uniform.camera[..3]),
                Vec2::new(rest.x as f32, rest.z as f32),
            ));
            let data = GrassUniform {
                center: g.center.extend(g.radius.clamp(1.0, 200.0)).to_array(),
                size: [g.area.x, g.area.y, spacing, g.height],
                color: g.color.extend(side as f32).to_array(),
                origin: [cells.x as f32, cells.z as f32, rest.x as f32, rest.z as f32],
                relief: (g.ground.as_ref()).map_or([0.0; 4], |m| [m.low, m.high - m.low, 1.0, 0.0]),
            };
            let kept = self
                .items
                .get(i)
                .filter(|item| match (&item.map, &g.ground) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                });
            if let Some(item) = kept {
                gpu.queue
                    .write_buffer(&item.buffer, 0, bytemuck::bytes_of(&data));
                continue;
            }
            let item = self.grass_item(gpu, &data, g.ground.clone());
            if i < self.items.len() {
                self.items[i] = item;
            } else {
                self.items.push(item);
            }
        }
        // Une zone disparue ne garde pas sa carte en mémoire.
        self.items.truncate(grass.len());
    }

    fn grass_item(
        &mut self,
        gpu: &GpuContext,
        data: &GrassUniform,
        map: Option<Arc<GrassMap>>,
    ) -> GrassItem {
        let own = map
            .as_ref()
            .map(|m| grass_texture(gpu, (m.image.width(), m.image.height()), m.image.rgba()));
        let view = own.as_ref().unwrap_or_else(|| {
            (self.no_map).get_or_insert_with(|| grass_texture(gpu, (1, 1), &[0; 4]))
        });
        let buffer = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("se_render.nature_item"),
                contents: bytemuck::bytes_of(data),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.nature_item_group"),
            layout: &self.item_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(view),
                },
            ],
        });
        GrassItem { buffer, group, map }
    }

    /// Prépare les pipelines pour une passe à `samples` échantillons MSAA.
    pub fn ensure_samples(&mut self, device: &wgpu::Device, samples: u32) {
        if !self.scene_pipelines.iter().any(|(n, _)| *n == samples) {
            let pipelines = ScenePipelines::new(device, &self.shaders, &self.layouts, samples);
            self.scene_pipelines.push((samples, pipelines));
        }
    }

    fn scene(&self, samples: u32) -> Option<&ScenePipelines> {
        self.scene_pipelines
            .iter()
            .find(|(n, _)| *n == samples)
            .map(|(_, p)| p)
    }

    /// Ciel : à dessiner en premier dans la passe principale (`samples` échantillons).
    pub fn draw_sky(&self, pass: &mut wgpu::RenderPass<'_>, samples: u32) {
        let Some(pipelines) = self.scene(samples) else {
            return;
        };
        pass.set_pipeline(&pipelines.sky);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Herbe : à dessiner après les objets opaques. `clouds` : groupe des nuages.
    /// `lights` : lumières de l'image, puis cartes d'ombre du soleil et des lampes.
    pub(crate) fn draw_grass(
        &self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass<'_>,
        (clouds, lights): (&wgpu::BindGroup, GrassLights<'_>),
        grass: &[GrassPatch],
        samples: u32,
    ) {
        let Some(pipelines) = self.scene(samples) else {
            return;
        };
        if grass.is_empty() {
            return;
        }
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        let (uniform, sun_shadows, point_shadows) = lights;
        let lit = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.grass_lights"),
            layout: &self.lit_layout,
            entries: &[
                entry(0, uniform.as_entire_binding()),
                entry(1, wgpu::BindingResource::TextureView(sun_shadows)),
                entry(2, wgpu::BindingResource::TextureView(point_shadows)),
                entry(3, wgpu::BindingResource::Sampler(&self.shadow_sampler)),
            ],
        });
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_bind_group(2, clouds, &[]);
        pass.set_bind_group(3, &lit, &[]);
        pass.set_pipeline(&pipelines.grass);
        for (item, tiles) in self.items.iter().zip(&self.grass_tiles) {
            pass.set_bind_group(1, &item.group, &[]);
            for range in tiles {
                pass.draw(0..15 * BLADES, range.clone());
            }
        }
    }

    /// Dispositions de la passe par-dessus l'image : ciel, profondeur, abri.
    pub(crate) fn over_layouts(&self) -> [&wgpu::BindGroupLayout; 3] {
        [&self.layout, &self.depth_layout, &self.cover_layout]
    }

    /// Brouillard, neige et pluie, dans une passe à part qui lit la profondeur `depth`.
    /// `targets` : image HDR, lumière indirecte et reflet ; `cover` : abri de la pluie.
    pub(crate) fn draw_post(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (targets, depth): ([&wgpu::TextureView; 3], &wgpu::TextureView),
        cover: (&wgpu::TextureView, &wgpu::Buffer),
        rain: &RainRenderer,
    ) {
        let cover_group = cover::group(&gpu.device, &self.cover_layout, cover);
        let depth_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.nature_depth_group"),
            layout: &self.depth_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(depth),
            }],
        });
        let layer = rain.draw(encoder, [&self.group, &depth_group, &cover_group]);
        let layer_group = super::rain::layers_group(
            &gpu.device,
            &self.rain_layout,
            layer.unwrap_or([&self.dry; 2]),
        );
        let mut pass = NatureTargets::over_pass(encoder, targets);
        pass.set_pipeline(&self.post_pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.set_bind_group(1, &depth_group, &[]);
        pass.set_bind_group(2, &cover_group, &[]);
        pass.set_bind_group(3, &layer_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_sizes_are_16_byte_aligned() {
        assert_eq!(std::mem::size_of::<NatureUniform>(), 352);
        assert_eq!(std::mem::size_of::<GrassUniform>(), 80);
    }

    #[test]
    fn sunset_light_is_warm_and_dim() {
        let noon = Sky {
            sun_direction: Vec3::new(0.2, -1.0, 0.1).normalize(),
            ..Sky::default()
        };
        let sunset = Sky {
            sun_direction: Vec3::new(-1.0, -0.04, 0.0).normalize(),
            ..Sky::default()
        };
        let (a, b) = (noon.light(), sunset.light());
        assert!(
            a.intensity > b.intensity * 2.0,
            "{} {}",
            a.intensity,
            b.intensity
        );
        assert!(b.color.x > b.color.z * 1.5, "coucher orangé : {}", b.color);
        let night = Sky {
            sun_direction: Vec3::new(0.0, 1.0, 0.0),
            ..Sky::default()
        };
        assert!(night.night() > 0.99);
        assert!(night.light().intensity < 0.2);
    }

    /// Au crépuscule, les astres sortent dans l'ordre : Vénus, les étoiles vives, les faibles.
    #[test]
    fn stars_wait_for_a_dark_sky() {
        // Luminance d'un astre d'un pixel (1080 lignes) face à celle du ciel à cet instant.
        let shows = |magnitude: f64, degrees: f32| {
            let (y, x) = degrees.to_radians().sin_cos();
            let sky = Sky {
                sun_direction: -Vec3::new(x, y, 0.0),
                ..Sky::default()
            };
            let light = heavens::star_light(&sky) * se_astro::lux_of_magnitude(magnitude) as f32;
            let up = Vec3::new(-0.5, 0.8, 0.0).normalize();
            let behind = sky_radiance_cpu(up, sky.to_sun()) + sky.night_air();
            light / 1.7e-6 > 0.25 * behind.y
        };
        for degrees in [20.0, 4.0, 1.0] {
            assert!(!shows(-4.4, degrees), "soleil à {degrees}°");
        }
        assert!(shows(-4.4, -5.0) && !shows(1.0, -3.0) && !shows(5.0, -7.0));
        assert!(shows(1.0, -12.0) && shows(4.0, -18.0));
    }

    /// Lune pleine, quartier, absente : la nuit suit, sans jamais dépasser le crépuscule.
    #[test]
    fn the_night_follows_the_moon() {
        let light = |lux: f32, up: f32| {
            let moon = MoonLook {
                direction: Vec3::new((1.0 - up * up).sqrt(), up, 0.0),
                radius: 0.0045,
                north: Vec3::Y,
                to_sun: Vec3::X,
                color: Vec3::ONE,
                lux,
                shadow: (Vec3::ZERO, [0.0; 2]),
            };
            let sky = Sky {
                sun_direction: Vec3::new(0.0, 0.9, 0.4).normalize(),
                cloud_cover: 0.0,
                heavens: Some(Heavens {
                    moons: [Some(moon), None],
                    measured: true,
                    ..Heavens::default()
                }),
                ..Sky::default()
            };
            let l = sky.light();
            (l.intensity, l.ambient.y, l.shadows)
        };
        let (full, quarter, below) = (light(0.31, 0.9), light(0.03, 0.9), light(0.31, -0.2));
        assert!((0.06..0.1).contains(&full.0) && full.2, "{full:?}");
        assert!(quarter.0 < full.0 * 0.5 && quarter.0 > 0.01, "{quarter:?}");
        assert!(below.0 == 0.0 && !below.2, "{below:?}");
        // Lumière reçue par le sol : l'œil s'ouvre sans lune, mais la nuit reste bien plus noire.
        let ground = |l: (f32, f32, bool)| l.0 + std::f32::consts::PI * l.1;
        assert!(
            ground(below) < ground(full) * 0.2 && below.1 > 0.0,
            "{below:?}, {full:?}"
        );
    }

    #[test]
    fn the_sky_lights_much_less_than_the_sun() {
        for y in [1.0f32, 0.6] {
            let sky = Sky {
                sun_direction: Vec3::new(1.0 - y, -y, 0.1).normalize(),
                cloud_cover: 0.0,
                ..Sky::default()
            };
            let light = sky.light();
            let sun = light.color * light.intensity * sky.to_sun().y;
            let diffuse = sky.diffuse_light() * std::f32::consts::PI;
            let ratio = diffuse.y / sun.y;
            assert!((0.08..0.3).contains(&ratio), "{ratio}");
            assert!(diffuse.z > diffuse.x, "ciel bleu : {diffuse}");
        }
    }

    #[test]
    fn overcast_dims_the_sun() {
        let clear = Sky::default().light();
        let storm = Sky {
            cloud_cover: 1.0,
            ..Sky::default()
        }
        .light();
        assert!(storm.intensity < clear.intensity * 0.5);
        assert!(!storm.shadows);
    }

    #[test]
    fn rain_clouds_let_through_what_was_measured() {
        // Éclairement au sol, à π près.
        let ground = |cloud_cover, precipitation, daylight| {
            let sky = Sky {
                cloud_cover,
                precipitation,
                daylight,
                ..Sky::default()
            };
            let light = sky.light();
            light.intensity * sky.to_sun().y / std::f32::consts::PI + light.ambient.y
        };
        // Nimbostratus : 16 % du beau temps (Kasten et Czeplak, 1980).
        let part = ground(0.9, 0.6, crate::REAL_DAYLIGHT) / ground(0.0, 0.0, crate::REAL_DAYLIGHT);
        assert!((0.12..0.21).contains(&part), "{part}");
        // L'échelle d'origine garde son allure, et la nuit sa lumière.
        assert!(ground(0.9, 0.6, 1.0) / ground(0.0, 0.0, 1.0) > 0.35);
        let night = |precipitation| Sky {
            precipitation,
            daylight: crate::REAL_DAYLIGHT,
            sun_direction: Vec3::Y,
            ..Sky::default()
        };
        assert_eq!(night(0.6).scale(), night(0.0).scale());
    }

    #[test]
    fn a_sky_without_drawn_clouds_keeps_its_sun() {
        let sky = |cloud_cover, living| Sky {
            cloud_cover,
            living,
            ..Sky::default()
        };
        let blue = sky(0.0, false).light().intensity;
        // Temps clair : 0,2 % du ciel est voilé.
        let clear = sky(0.15, false);
        assert!(clear.light().intensity > blue * 0.995);
        assert!((clear.diffuse_light() - sky(0.0, false).diffuse_light()).length() < 0.005);
        // Ciel nuageux ou vivant : rien ne change.
        for s in [
            sky(0.5, false),
            sky(0.7, false),
            sky(1.0, false),
            sky(0.15, true),
        ] {
            assert!((s.shading_cover() - s.cloud_cover).abs() < 1e-6);
        }
    }

    #[test]
    fn grass_grid_is_bounded() {
        let g = GrassPatch {
            center: Vec3::ZERO,
            area: Vec2::splat(100.0),
            density: 10_000.0,
            height: 0.5,
            radius: 1000.0,
            color: Vec3::ONE,
            ground: None,
        };
        let (_, side) = g.grid();
        assert!(side <= 1024);
    }

    /// Aucun brin visible n'est oublié, et une zone étroite ne parcourt plus toute la grille.
    #[test]
    fn grass_tiles_keep_every_visible_blade() {
        let g = GrassPatch {
            center: Vec3::new(3.0, 0.2, -6.0),
            area: Vec2::new(12.0, 5.0),
            density: 60.0,
            height: 0.3,
            radius: 20.0,
            color: Vec3::ONE,
            ground: None,
        };
        let eye = Vec3::new(-2.0, 1.6, 4.0);
        let view_proj = Camera3d::look_at(eye, Vec3::new(4.0, 0.0, -7.0)).view_projection(1.6);
        let rest = Vec2::new(0.03, 0.05);
        let tiles = g.visible_tiles(view_proj, eye, rest);
        let (spacing, side) = g.grid();
        let first = ((Vec2::new(eye.x, eye.z) + rest) / spacing).floor() - (side / 2) as f32;
        let mut seen = 0;
        for z in 0..side {
            for x in 0..side {
                let base = (first + Vec2::new(x as f32 + 0.5, z as f32 + 0.5)) * spacing - rest;
                let rel = (base - Vec2::new(3.0, -6.0)).abs();
                let clip = view_proj * Vec3::new(base.x, 0.2, base.y).extend(1.0);
                let ndc = clip.truncate() / clip.w;
                if rel.x > 6.0 || rel.y > 2.5 || clip.w <= 0.0 || ndc.x.abs().max(ndc.y.abs()) > 1.0
                {
                    continue;
                }
                let tile = x / GRASS_TILE + side.div_ceil(GRASS_TILE) * (z / GRASS_TILE);
                let instance = tile * GRASS_TILE * GRASS_TILE;
                assert!(tiles.iter().any(|r| r.contains(&instance)), "{x} {z}");
                seen += 1;
            }
        }
        let drawn: u32 = tiles.iter().map(|r| r.end - r.start).sum();
        assert!(
            seen > 500 && drawn < side * side / 3,
            "{seen} {drawn} {side}"
        );
    }

    /// Avec une carte, les carrés sans herbe (la route) sont sautés, et le relief compte.
    #[test]
    fn grass_map_skips_bare_ground_and_follows_the_slope() {
        // 64 x 64 pixels sur 64 m : rien à gauche, herbe à droite (24 m), sol à 30 m de haut.
        let pixels: Vec<u8> = (0..64 * 64)
            .flat_map(|i| [128, 0, if i % 64 < 40 { 0 } else { 255 }, 255])
            .collect();
        let map = GrassMap::new(ImageData::from_rgba(64, 64, pixels).unwrap(), 0.0, 60.0);
        assert_eq!(map.between(Vec2::ZERO, Vec2::new(0.4, 1.0)), None);
        let [low, high] = map.between(Vec2::new(0.7, 0.0), Vec2::ONE).unwrap();
        assert!((low - 30.0).abs() < 0.01 && (high - 30.0).abs() < 0.01);
        let mut g = GrassPatch {
            center: Vec3::ZERO,
            area: Vec2::splat(64.0),
            density: 60.0,
            height: 0.3,
            radius: 30.0,
            color: Vec3::ONE,
            ground: Some(Arc::new(map)),
        };
        let eye = Vec3::new(0.0, 32.0, 25.0);
        let view = Camera3d::look_at(eye, Vec3::new(0.0, 30.0, 0.0)).view_projection(1.6);
        let drawn = |g: &GrassPatch| -> u32 {
            let tiles = g.visible_tiles(view, eye, Vec2::ZERO);
            tiles.iter().map(|r| r.end - r.start).sum()
        };
        let with_map = drawn(&g);
        g.ground = None;
        g.center.y = 30.0;
        let everywhere = drawn(&g);
        assert!(
            with_map > 0 && with_map * 3 < everywhere * 2,
            "{with_map} {everywhere}"
        );
    }
}
