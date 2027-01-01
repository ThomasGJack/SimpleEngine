//! Lumière précalculée des décors fixes : la lumière indirecte (ciel, surfaces lumineuses, rebonds)
//! que reçoit un décor immobile est suivie une fois, avec le tracé de chemins de l'image de
//! référence, puis lue en jeu en trois lectures de texture par pixel.
//!
//! Le soleil et les lampes restent calculés en direct : leurs ombres suivent ce qui bouge.
//!
//! Aucune coordonnée à préparer dans les modèles : la lumière est rangée dans une grille de briques
//! du monde, par face (la direction où regarde la surface) et par couche. Les deux côtés d'un mur
//! regardent en sens contraire : la lumière ne fuit jamais d'une pièce à l'autre. Une tuile est
//! plus fine là où la lumière change vite (coins, pieds des meubles), minuscule ailleurs. Ce que le
//! calcul n'a pas vu (personnages, objets qui bougent) lit une grille de points dans l'air.
//!
//! [`Baker`] calcule (sans carte graphique : il demande des mesures), [`BakedLight`] garde et relit,
//! `baked.wgsl` lit en jeu.

mod bake;
mod file;
mod gpu;
mod surfaces;

use glam::{DVec3, IVec3, UVec3, Vec2, Vec3};
use serde::{Deserialize, Serialize};

pub use bake::{BakeProgress, BakeRequest, BakeSettings, Baker};
pub use file::BakedLightFileError;
pub(crate) use gpu::BakedGpu;
pub use gpu::BakedStatus;
pub use surfaces::Solids;

use super::{DirectionalLight, PointLight};

/// Largeur de la texture, en texels.
pub(crate) const WIDTH: u32 = 2048;
/// Voxels par côté d'une brique, et couches par face.
const SIDE: i32 = 4;
/// Entrées d'une brique : 6 faces de 4 couches.
const ENTRIES: u32 = 24;
/// Texels d'un point dans l'air : 6 faces, puis distance libre vers + et vers −.
const AIR_TEXELS: u32 = 8;
/// Part d'une face sous laquelle elle n'est pas lue (`n.a²`).
const FACE_MIN: f32 = 0.02;
/// Exposant des entiers rangés dans la texture : leurs mantisses se lisent telles quelles.
const WHOLE: u32 = 24 << 27;
/// Plus grande valeur rangée.
const MOST: f32 = 60_000.0;

/// Lumière pour laquelle un calcul est juste.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LightKey {
    /// Direction du soleil.
    pub sun_direction: [f32; 3],
    /// Couleur × intensité du soleil.
    pub sun: [f32; 3],
    /// Lumière moyenne du ciel.
    pub sky: [f32; 3],
    /// Lampes du décor.
    #[serde(default)]
    pub lamps: Vec<LampKey>,
}

/// Une lampe de [`LightKey`].
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LampKey {
    /// Place dans le monde (m).
    pub at: [f32; 3],
    /// Couleur × intensité.
    pub light: [f32; 3],
}

/// Écart de direction du soleil accepté (cosinus de 2°).
const SUN_TURN: f32 = 0.999_39;
/// Écart de force accepté pour le soleil et le ciel.
const SUN_CHANGE: f32 = 0.05;
/// Écart de force accepté pour une lampe : une flamme vacille.
const LAMP_CHANGE: f32 = 0.3;
/// Écart de place accepté pour une lampe (m).
const LAMP_MOVE: f32 = 0.1;

impl LightKey {
    /// Lumière d'une image.
    #[must_use]
    pub fn new(light: &DirectionalLight, sky: Vec3, lamps: &[PointLight], origin: DVec3) -> Self {
        Self {
            sun_direction: light.direction.normalize_or(Vec3::NEG_Y).to_array(),
            sun: (light.color * light.intensity.max(0.0)).to_array(),
            sky: sky.to_array(),
            lamps: lamps
                .iter()
                .filter(|l| l.intensity > 0.0)
                .map(|l| LampKey {
                    at: (l.position.as_dvec3() + origin).as_vec3().to_array(),
                    light: (l.color * l.intensity).to_array(),
                })
                .collect(),
        }
    }

    /// Pourquoi la lumière de maintenant n'est plus celle du calcul ; `None` : elle l'est encore.
    /// Une lampe de plus (une torche tenue en main) ne change rien : elle éclaire en direct.
    ///
    /// `slack` : part des écarts acceptés (1 : tous).
    #[must_use]
    pub fn differs(&self, now: &Self, slack: f32) -> Option<&'static str> {
        let all = slack * (Vec3::from(self.sun).max_element() + Vec3::from(self.sky).max_element());
        let far = |a: [f32; 3], b: [f32; 3]| (Vec3::from(a) - Vec3::from(b)).abs().max_element();
        if far(self.sun, now.sun) > all * SUN_CHANGE {
            return Some("la force ou la couleur du soleil a changé");
        }
        let turned = Vec3::from(self.sun_direction).dot(Vec3::from(now.sun_direction))
            < 1.0 - (1.0 - SUN_TURN) * slack * slack;
        if turned && Vec3::from(self.sun).max_element() > all * SUN_CHANGE {
            return Some("le soleil a tourné");
        }
        if far(self.sky, now.sky) > all * SUN_CHANGE {
            return Some("la lumière du ciel a changé");
        }
        let kept = |lamp: &LampKey| {
            now.lamps.iter().any(|l| {
                far(l.at, lamp.at) < LAMP_MOVE
                    && far(l.light, lamp.light)
                        < Vec3::from(lamp.light).max_element() * LAMP_CHANGE * slack + 1e-6
            })
        };
        (!self.lamps.iter().all(kept))
            .then_some("une lampe du décor est éteinte, déplacée ou changée")
    }
}

/// Points dans l'air, pour ce qui bouge.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AirGrid {
    /// Premier point, depuis le coin de la grille (m).
    start: [f32; 3],
    /// Écart entre deux points (m).
    spacing: f32,
    /// Points par axe.
    counts: [u32; 3],
    /// Premier texel.
    first: u32,
}

/// Lumière précalculée d'un décor fixe.
#[derive(Debug, Clone, PartialEq)]
pub struct BakedLight {
    /// Coin bas de la grille dans le monde (m).
    pub(crate) corner: DVec3,
    /// Côté d'un voxel (m).
    pub(crate) voxel: f32,
    /// Briques par axe.
    pub(crate) bricks: UVec3,
    pub(crate) air: AirGrid,
    /// Éclairement d'une valeur de 1 dans la texture.
    pub(crate) scale: f32,
    /// Texels `Rgb9e5`, par rangées de [`WIDTH`].
    pub(crate) texels: Vec<u32>,
    /// Empreinte du contenu : le rendu sait s'il l'a déjà.
    pub(crate) id: u64,
    /// Lumière du calcul.
    pub key: LightKey,
    /// Bilan du calcul.
    pub stats: BakeStats,
}

/// Bilan d'un calcul.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BakeStats {
    /// Tuiles de surface.
    pub tiles: u32,
    /// Points de surface mesurés.
    pub points: u32,
    /// Points dans l'air.
    pub air_points: u32,
    /// Surface des tuiles (m²).
    pub area: f32,
}

/// Ce que lit le shader des surfaces.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BakedUniform {
    pub origin: [f32; 4],
    pub spacing: [f32; 3],
    pub counts: [f32; 3],
    /// Premier point dans l'air, depuis le coin de la grille.
    pub air: [f32; 4],
    pub air_counts: [u32; 4],
}

/// Lecture de la lumière précalculée, pour les shaders qui ont le groupe de la scène.
pub(crate) const BAKED_WGSL: &str = include_str!("baked.wgsl");

/// La même pour un shader sans les lumières du PBR : leur bloc, la texture, puis la lecture.
pub(crate) fn scene_light_source() -> String {
    let pbr = include_str!("../pbr.wgsl");
    let block = |name: &str| {
        let from = pbr.find(name).unwrap_or(pbr.len());
        let size = pbr[from..].find("\n};").map_or(0, |e| e + 3);
        &pbr[from..from + size]
    };
    format!(
        "{}\n{}\n@group(0) @binding(6) var<uniform> lights: Lights;\n\
         @group(0) @binding(9) var gi_tex: texture_2d<f32>;\n\
         @group(0) @binding(11) var env_sampler: sampler;\n{BAKED_WGSL}",
        block("struct PointLightRaw {"),
        block("struct Lights {"),
    )
}

impl BakedLight {
    /// Mémoire vidéo occupée (octets).
    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.texels.len() as u64 * 4
    }

    /// Rangées de la texture.
    pub(crate) fn rows(&self) -> u32 {
        (self.texels.len() as u32).div_ceil(WIDTH).max(1)
    }

    /// Réglages du shader pour une image mesurée depuis `origin`.
    pub(crate) fn uniform(&self, origin: DVec3) -> BakedUniform {
        BakedUniform {
            origin: (self.corner - origin)
                .as_vec3()
                .extend(self.scale)
                .to_array(),
            spacing: [self.voxel, self.air.spacing, self.air.first as f32],
            counts: self.bricks.as_vec3().to_array(),
            air: Vec3::from(self.air.start).extend(0.0).to_array(),
            air_counts: UVec3::from(self.air.counts).extend(0).to_array(),
        }
    }

    /// Éclairement indirect (rouge, vert, bleu, en unités du moteur) d'une surface en `at`, tournée
    /// vers `normal`, et part de ce nombre venue des surfaces du décor (0 : tout vient de l'air).
    /// Même calcul que le shader.
    #[must_use]
    pub fn light_at(&self, at: DVec3, normal: Vec3) -> (Vec3, f32) {
        let p = (at - self.corner).as_vec3();
        let n = normal.normalize_or(Vec3::Y);
        let mut sum = Vec3::ZERO;
        let mut weight = 0.0;
        for axis in 0..3 {
            let w = n[axis] * n[axis];
            if w < FACE_MIN {
                continue;
            }
            if let Some(light) = self.tile_at(p, axis, n[axis] < 0.0) {
                sum += light * w;
                weight += w;
            }
        }
        let known = smoothstep(0.3, 0.7, weight);
        let surface = sum / weight.max(1e-4);
        let light = if known >= 1.0 {
            surface
        } else {
            surface * known + self.air_at(p, n) * (1.0 - known)
        };
        (light * self.scale, known)
    }

    fn texel(&self, index: u32) -> u32 {
        self.texels.get(index as usize).copied().unwrap_or(0)
    }

    fn tile_at(&self, p: Vec3, axis: usize, back: bool) -> Option<Vec3> {
        let side = self.voxel * SIDE as f32;
        let (u, v) = tangents(axis);
        let layer = (p[axis] / self.voxel + 0.5).floor() as i32;
        let q = p / side;
        let mut brick = q.floor().as_ivec3();
        brick[axis] = layer.div_euclid(SIDE);
        if brick.cmplt(IVec3::ZERO).any() || brick.cmpge(self.bricks.as_ivec3()).any() {
            return None;
        }
        let b = brick.as_uvec3();
        let block = whole(self.texel(b.x + (b.z + b.y * self.bricks.z) * self.bricks.x));
        if block == 0 {
            return None;
        }
        let face = axis as u32 * 2 + u32::from(back);
        let entry = whole(self.texel(block + face * 4 + layer.rem_euclid(SIDE) as u32));
        if entry == 0 {
            return None;
        }
        let (x, y, level) = (entry & 2047, (entry >> 11) & 8191, entry >> 24);
        let uv = Vec2::new(q[u] - brick[u] as f32, q[v] - brick[v] as f32);
        let n = (1 << level) as f32;
        let t = uv * n;
        let low = t.floor().min(Vec2::splat(n - 1.0));
        let f = t - low;
        let at = |dx: u32, dy: u32| {
            unpacked(self.texel(x + low.x as u32 + dx + (y + low.y as u32 + dy) * WIDTH))
        };
        let near = at(0, 0).lerp(at(1, 0), f.x);
        Some(near.lerp(at(0, 1).lerp(at(1, 1), f.x), f.y))
    }

    fn air_at(&self, p: Vec3, n: Vec3) -> Vec3 {
        let counts = UVec3::from(self.air.counts);
        if counts.min_element() < 2 {
            return Vec3::ZERO;
        }
        let start = Vec3::from(self.air.start);
        let g =
            ((p + n * 0.3 - start) / self.air.spacing).clamp(Vec3::ZERO, (counts - 1).as_vec3());
        let base = g.floor().min((counts - 2).as_vec3());
        let f = g - base;
        let mut sum = Vec3::ZERO;
        let (mut weight, mut every) = (0.0, 0.0);
        for i in 0..8_u32 {
            let o = UVec3::new(i & 1, (i >> 1) & 1, (i >> 2) & 1);
            let c = base.as_uvec3() + o;
            let tri = Vec3::ONE - f + o.as_vec3() * (f * 2.0 - 1.0);
            let w = tri.element_product();
            let first = self.air.first + (c.x + (c.z + c.y * counts.z) * counts.x) * AIR_TEXELS;
            let away = p + n * 0.05 - start - c.as_vec3() * self.air.spacing;
            let ahead = unpacked(self.texel(first + 6));
            let behind = unpacked(self.texel(first + 7));
            let reach = Vec3::select(away.cmpge(Vec3::ZERO), ahead, behind);
            let beyond = ((away.abs() - reach) / 0.2).max(Vec3::ZERO).max_element();
            let seen = (1.0 - beyond).max(0.0);
            every += w;
            let w = w * seen * seen;
            if w <= 0.0 {
                continue;
            }
            let mut light = Vec3::ZERO;
            for axis in 0..3 {
                let face = axis as u32 * 2 + u32::from(n[axis] < 0.0);
                light += unpacked(self.texel(first + face)) * (n[axis] * n[axis]);
            }
            sum += light * w;
            weight += w;
        }
        sum / weight.max(every * 0.02).max(1e-4)
    }
}

/// Axes de la face tournée vers `axis`.
fn tangents(axis: usize) -> (usize, usize) {
    match axis {
        0 => (2, 1),
        1 => (0, 2),
        _ => (0, 1),
    }
}

fn smoothstep(low: f32, high: f32, x: f32) -> f32 {
    let t = ((x - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Couleur au format `Rgb9e5Ufloat`.
fn packed(c: Vec3) -> u32 {
    let c =
        Vec3::select(c.is_finite_mask(), c, Vec3::ZERO).clamp(Vec3::ZERO, Vec3::splat(65_408.0));
    let top = c.max_element();
    if top < 1e-7 {
        return 0;
    }
    let mut e = (top.log2().floor() as i32).max(-16) + 16;
    let mut step = 2f32.powi(e - 24);
    if (top / step).round() >= 512.0 {
        e += 1;
        step *= 2.0;
    }
    let m = (c / step).round().as_uvec3();
    m.x | (m.y << 9) | (m.z << 18) | ((e as u32) << 27)
}

fn unpacked(t: u32) -> Vec3 {
    let step = 2f32.powi((t >> 27) as i32 - 24);
    UVec3::new(t & 511, (t >> 9) & 511, (t >> 18) & 511).as_vec3() * step
}

/// Entier de 27 bits rangé dans un texel.
fn packed_whole(i: u32) -> u32 {
    if i == 0 { 0 } else { (i & 0x07FF_FFFF) | WHOLE }
}

fn whole(t: u32) -> u32 {
    t & 0x07FF_FFFF
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_and_whole_numbers_survive_the_texture() {
        for c in [
            Vec3::new(0.001, 0.5, 1.0),
            Vec3::splat(511.9),
            Vec3::new(40_000.0, 3.0, 0.0),
            Vec3::splat(1e-5),
        ] {
            let back = unpacked(packed(c));
            assert!(
                (back - c).abs().max_element() <= c.max_element() / 500.0,
                "{c} {back}"
            );
        }
        assert_eq!(packed(Vec3::NAN), 0);
        for i in [1, 511, 512, 70_000, (1 << 27) - 1] {
            let t = packed_whole(i);
            assert_eq!(whole(t), i);
            // Ce que calcule le shader.
            let c = unpacked(t);
            assert_eq!((c.x + c.y * 512.0) as u32 + c.z as u32 * 262_144, i);
        }
    }

    #[test]
    fn a_bake_knows_when_its_light_is_gone() {
        let lamp = PointLight::default();
        let sun = DirectionalLight::default();
        let key = |sun: &DirectionalLight, lamps: &[PointLight]| {
            LightKey::new(sun, Vec3::splat(0.3), lamps, DVec3::ZERO)
        };
        let baked = key(&sun, &[lamp.clone()]);
        assert_eq!(baked.differs(&baked, 1.0), None);
        let torch = PointLight {
            position: Vec3::ONE,
            ..lamp.clone()
        };
        assert_eq!(baked.differs(&key(&sun, &[torch, lamp.clone()]), 1.0), None);
        assert!(baked.differs(&key(&sun, &[]), 1.0).is_some());
        let evening = DirectionalLight {
            direction: Vec3::new(-1.0, -0.2, 0.0),
            ..sun
        };
        assert!(baked.differs(&key(&evening, &[lamp]), 1.0).is_some());
    }
}
