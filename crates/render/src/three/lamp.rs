//! Phase 121 — formes des lampes (projecteur, panneau, tube, profil mesuré) et photométrie.
//!
//! Les formules de lumière sont dans `lamp.wgsl` et `lamp_area.wgsl`, communes à tous les
//! rendus. Ici : la description d'une forme, son flux en lumens et son écriture pour le GPU.

use std::f32::consts::PI;

use glam::{Quat, Vec3};

use super::ies::{LightProfile, PROFILE_ROWS, PROFILE_STEPS};
use super::lamp_grid::{Lamp, LampGrid};
use super::lamp_lobe::LOBE_WORDS;
use super::lighting::PointLight;
use super::myriade::Beam;

pub(crate) const LAMP_WGSL: &str = include_str!("lamp.wgsl");
pub(crate) const LAMP_AREA_WGSL: &str = include_str!("lamp_area.wgsl");
/// Mots d'une forme dans le tampon des lampes.
const SHAPE_WORDS: usize = 12;
/// Lampes de forme particulière au plus par image.
pub(crate) const MAX_SHAPES: usize = 4096;
/// Profils IES chargés au plus.
pub const MAX_PROFILES: usize = 32;
/// Ajouté à la sorte d'une lampe que les reflets tracés montrent (`lamp_shape`).
const SEEN: f32 = 8.0;
/// Mots d'un profil.
const PROFILE_WORDS: usize = PROFILE_ROWS * PROFILE_STEPS;
/// Taille du tampon des formes et des profils, en mots de 32 bits.
pub(crate) const LAMP_BUFFER_WORDS: usize = LOBES_AT + LOBE_WORDS;
/// Premier mot de la table des reflets de panneaux (`lamp_lobe.rs`).
pub(crate) const LOBES_AT: usize = MAX_SHAPES * SHAPE_WORDS + MAX_PROFILES * PROFILE_WORDS;
/// Rayon d'une ampoule sans forme (m), comme `LIGHT_MIN_RADIUS` de `falloff.wgsl`.
const BULB_RADIUS: f32 = 0.05;

/// Candelas pour une intensité de 1 dans le moteur : une ampoule de 800 lumens vaut environ 0,64,
/// un lampadaire de 10 000 lumens environ 8.
pub const CANDELA_PER_UNIT: f32 = 100.0;
/// Lux pour une intensité de 1 du soleil : le plein soleil (100 000 lux) vaut 3,4, comme le ciel
/// physique.
pub const LUX_PER_UNIT: f32 = 100_000.0 / 3.4;
/// Phase 186 : lumière du jour quand elle est rapportée à celle des lampes ([`LightScale::Real`]).
/// À l'échelle d'origine, une lampe éclaire autant de fois trop à côté du soleil.
///
/// [`LightScale::Real`]: crate::LightScale::Real
pub const REAL_DAYLIGHT: f32 = LUX_PER_UNIT / CANDELA_PER_UNIT;

/// Sorte de lampe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LampKind {
    /// Ampoule : éclaire partout.
    #[default]
    Point,
    /// Projecteur : cône autour d'une direction.
    Spot,
    /// Panneau rectangulaire, éclaire d'un côté.
    Panel,
    /// Tube (néon) : éclaire tout autour de son axe.
    Tube,
}

/// Profil IES chargé dans le moteur (voir `Renderer3d::add_light_profile`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LightProfileId(pub u32);

/// Forme et orientation d'une lampe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LampShape {
    /// Sorte de lampe.
    pub kind: LampKind,
    /// Direction éclairée (unitaire), ou axe du tube.
    pub axis: Vec3,
    /// Demi-largeur du panneau, demi-longueur du tube (m), ou repère horizontal du profil ;
    /// perpendiculaire à `axis` sauf pour un tube.
    pub side: Vec3,
    /// Demi-hauteur du panneau (m).
    pub half_height: f32,
    /// Cosinus des demi-angles du projecteur : plein éclairement, puis noir.
    pub cones: (f32, f32),
    /// Rayon du tube ou de l'ampoule (m).
    pub radius: f32,
    /// Répartition mesurée, autour de `axis`.
    pub profile: Option<LightProfileId>,
}

impl Default for LampShape {
    fn default() -> Self {
        Self {
            kind: LampKind::Point,
            axis: Vec3::NEG_Y,
            side: Vec3::X,
            half_height: 0.0,
            cones: (1.0, -1.0),
            radius: BULB_RADIUS,
            profile: None,
        }
    }
}

impl LampShape {
    /// Projecteur dirigé vers l'avant (−Z) : plein éclairement dans un cône de `inner` degrés
    /// d'ouverture, noir au-delà de `outer`.
    #[must_use]
    pub fn spot(inner: f32, outer: f32) -> Self {
        let outer = outer.clamp(0.5, 179.0);
        let inner = inner.clamp(0.0, outer * 0.99);
        Self {
            kind: LampKind::Spot,
            axis: Vec3::NEG_Z,
            cones: (
                (inner * 0.5).to_radians().cos(),
                (outer * 0.5).to_radians().cos(),
            ),
            ..Self::default()
        }
    }

    /// Panneau de `width` × `height` mètres qui éclaire vers l'avant (−Z).
    #[must_use]
    pub fn panel(width: f32, height: f32) -> Self {
        Self {
            kind: LampKind::Panel,
            axis: Vec3::NEG_Z,
            side: Vec3::X * (width.max(0.01) * 0.5),
            half_height: height.max(0.01) * 0.5,
            ..Self::default()
        }
    }

    /// Tube de `length` mètres le long de X, d'un rayon de `radius` mètres.
    #[must_use]
    pub fn tube(length: f32, radius: f32) -> Self {
        Self {
            kind: LampKind::Tube,
            axis: Vec3::X,
            side: Vec3::X * (length.max(0.02) * 0.5),
            radius: radius.max(0.002),
            ..Self::default()
        }
    }

    /// Ampoule dont la lumière suit un profil, tourné vers l'avant (−Z).
    #[must_use]
    pub fn profiled(profile: LightProfileId) -> Self {
        Self {
            axis: Vec3::NEG_Z,
            profile: Some(profile),
            ..Self::default()
        }
    }

    /// Forme tournée comme l'objet qui la porte.
    #[must_use]
    pub fn oriented(self, rotation: Quat) -> Self {
        Self {
            axis: (rotation * self.axis).normalize_or(self.axis),
            side: rotation * self.side,
            ..self
        }
    }

    /// Vrai pour une ampoule simple.
    #[must_use]
    pub fn is_plain(&self) -> bool {
        self.kind == LampKind::Point && self.profile.is_none()
    }

    /// Vrai pour un panneau ou un tube : la lumière vient d'une surface, pas d'un point.
    #[must_use]
    pub fn is_area(&self) -> bool {
        matches!(self.kind, LampKind::Panel | LampKind::Tube)
    }

    /// Surface qui émet (m²), nulle pour une ampoule ou un projecteur.
    #[must_use]
    pub fn area(&self) -> f32 {
        match self.kind {
            LampKind::Panel => 4.0 * self.side.length() * self.half_height,
            LampKind::Tube => 4.0 * PI * self.radius * self.side.length(),
            LampKind::Point | LampKind::Spot => 0.0,
        }
    }

    /// Flux (lumens) quand l'intensité la plus forte vaut 1 candela.
    #[must_use]
    pub fn lumens_per_candela(&self, profile: Option<&LightProfile>) -> f32 {
        if let Some(profile) = profile {
            return profile.lumens_per_candela();
        }
        match self.kind {
            LampKind::Point => 4.0 * PI,
            LampKind::Spot => 2.0 * PI * (1.0 - (self.cones.0 + self.cones.1) * 0.5),
            LampKind::Panel => PI,
            LampKind::Tube => PI * PI,
        }
    }

    /// Intensité du moteur pour un flux en lumens.
    #[must_use]
    pub fn intensity_from_lumens(&self, lumens: f32, profile: Option<&LightProfile>) -> f32 {
        lumens / (self.lumens_per_candela(profile).max(1e-4) * CANDELA_PER_UNIT)
    }

    /// Luminance de la surface d'un panneau ou d'un tube d'intensité `intensity`.
    #[must_use]
    pub fn radiance(&self, intensity: f32) -> f32 {
        match self.kind {
            LampKind::Panel => intensity / self.area().max(1e-6),
            // Vu de côté, un tube montre sa largeur × sa longueur.
            LampKind::Tube => intensity / (4.0 * self.radius * self.side.length()).max(1e-6),
            LampKind::Point | LampKind::Spot => 0.0,
        }
    }

    /// Mots de la forme ; `profile_at` : premier mot d'un profil dans le tampon.
    fn words(&self, profile_at: impl Fn(LightProfileId) -> Option<usize>) -> [f32; SHAPE_WORDS] {
        let profile = self
            .profile
            .filter(|_| !self.is_area())
            .and_then(profile_at)
            .map_or(0, |at| at + 1);
        let kind = match self.kind {
            LampKind::Point => 0.0,
            LampKind::Spot => 1.0,
            LampKind::Panel => 2.0,
            LampKind::Tube => 3.0,
        };
        let ([ax, ay, az], [sx, sy, sz]) = (self.axis.to_array(), self.side.to_array());
        [
            ax,
            ay,
            az,
            kind,
            sx,
            sy,
            sz,
            self.half_height,
            self.cones.0,
            self.cones.1,
            profile as f32,
            self.radius,
        ]
    }
}

/// Formes des lampes d'une image, prêtes pour le GPU.
#[derive(Debug, Default)]
pub(crate) struct LampTable {
    /// Formes, l'une après l'autre.
    pub words: Vec<f32>,
    /// Numéro de forme de chaque lampe de l'image (0 : ampoule simple).
    pub index: Vec<u32>,
}

impl LampTable {
    /// `traced` : les reflets tracés montrent les lampes visibles, le reflet calculé ne garde que
    /// les surfaces mates.
    pub(crate) fn new(lights: &[PointLight], traced: bool) -> Self {
        let mut table = Self::default();
        for light in lights {
            let count = table.words.len() / SHAPE_WORDS;
            table
                .index
                .push(if light.shape.is_plain() || count == MAX_SHAPES {
                    0
                } else {
                    let at = |id: LightProfileId| {
                        ((id.0 as usize) < MAX_PROFILES).then(|| profile_offset(id))
                    };
                    let mut words = light.shape.words(at);
                    if traced && light.modelled {
                        words[3] += SEEN;
                    }
                    table.words.extend(words);
                    count as u32 + 1
                });
        }
        table
    }
}

/// Lampes lues par les rayons, dans un seul tampon : (position, portée), (couleur × intensité,
/// numéro de forme) pour `capacity` lampes, puis les formes, puis les profils utilisés.
pub(crate) struct RayLamps {
    pub rows: Vec<[f32; 4]>,
    pub count: u32,
    /// Première ligne des formes.
    pub shapes_at: u32,
    /// Première ligne de la grille ([`super::lamp_grid`]) ; 0 : sans grille.
    pub grid_at: u32,
}

impl RayLamps {
    pub(crate) fn new<'a>(
        lights: impl Iterator<Item = &'a PointLight>,
        profiles: &[LightProfile],
    ) -> Self {
        let lights: Vec<&PointLight> = lights.collect();
        let shapes = lights.iter().filter(|l| !l.shape.is_plain()).count();
        let mut used: Vec<LightProfileId> = lights.iter().filter_map(|l| l.shape.profile).collect();
        used.retain(|id| (id.0 as usize) < profiles.len());
        used.sort_unstable_by_key(|id| id.0);
        used.dedup();
        let at = |id: LightProfileId| {
            let rank = used.iter().position(|u| *u == id)?;
            Some(shapes * SHAPE_WORDS + rank * PROFILE_WORDS)
        };
        let mut rows = Vec::with_capacity(lights.len() * 2);
        let mut words: Vec<f32> = Vec::new();
        for light in &lights {
            let index = if light.shape.is_plain() {
                0
            } else {
                words.extend(light.shape.words(at));
                words.len() / SHAPE_WORDS
            };
            rows.push(light.position.extend(light.range).to_array());
            rows.push(
                (light.color * light.intensity)
                    .extend(index as f32)
                    .to_array(),
            );
        }
        for id in &used {
            words.extend(&profiles[id.0 as usize].table);
        }
        let shapes_at = rows.len() as u32;
        rows.extend(words.as_chunks::<4>().0);
        Self {
            rows,
            count: lights.len() as u32,
            shapes_at,
            grid_at: 0,
        }
    }

    /// Ajoute la grille des lampes utiles à chaque endroit ; `lights` : les mêmes, dans le même
    /// ordre.
    pub(crate) fn with_grid(mut self, lights: &[&PointLight], grid: &mut LampGrid) -> Self {
        let lamps = lights
            .iter()
            .map(|l| Lamp {
                position: l.position,
                range: l.range,
                beam: Beam::of(&l.shape),
            })
            .collect();
        let grid = grid.rows(lamps);
        if !grid.is_empty() {
            self.grid_at = self.rows.len() as u32;
            self.rows.extend(grid);
        }
        self
    }
}

/// Forme (3 lignes) et profil moyen (4 lignes) d'une lampe.
pub(crate) type LampRows = ([[f32; 4]; 3], [[f32; 4]; 4]);

/// Lignes d'une lampe pour Lueur : sa forme (3), puis son profil moyen autour de l'axe (4).
pub(crate) fn lueur_rows(shape: &LampShape, profiles: &[LightProfile]) -> LampRows {
    let words = shape.words(|_| None);
    let mut rows = [[0.0; 4]; 3];
    rows.copy_from_slice(words.as_chunks::<4>().0);
    let mut mean = [[1.0; 4]; 4];
    let profile = shape
        .profile
        .filter(|_| !shape.is_area())
        .and_then(|id| profiles.get(id.0 as usize));
    if let Some(profile) = profile {
        for k in 0..16 {
            let step = k * (PROFILE_STEPS - 1) / 15;
            let sum: f32 = (0..PROFILE_ROWS)
                .map(|row| profile.table[row * PROFILE_STEPS + step])
                .sum();
            mean[k / 4][k % 4] = sum / PROFILE_ROWS as f32;
        }
    }
    (rows, mean)
}

/// Place (en mots) du profil n° `id` dans le tampon des lampes.
pub(crate) fn profile_offset(id: LightProfileId) -> usize {
    MAX_SHAPES * SHAPE_WORDS + id.0 as usize * PROFILE_WORDS
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::super::lamp_lobe::LOBE_SIZE;
    use super::*;

    /// Flux d'une forme, intégré direction par direction avec les formules de `lamp.wgsl`.
    fn integrated(shape: &LampShape) -> f32 {
        const N: usize = 4000;
        let mut sum = 0.0f64;
        for i in 0..N {
            let cos = 1.0 - 2.0 * (i as f64 + 0.5) / N as f64;
            let beam = match shape.kind {
                LampKind::Point => 1.0,
                LampKind::Spot => {
                    let (inner, outer) = (f64::from(shape.cones.0), f64::from(shape.cones.1));
                    let e = ((cos - outer) / (inner - outer)).clamp(0.0, 1.0);
                    e * e * (3.0 - 2.0 * e)
                }
                LampKind::Panel => cos.max(0.0),
                LampKind::Tube => (1.0 - cos * cos).sqrt(),
            };
            sum += beam * 4.0 * std::f64::consts::PI / N as f64;
        }
        sum as f32
    }

    #[test]
    fn lumens_match_the_light_sent_in_every_direction() {
        for shape in [
            LampShape::default(),
            LampShape::spot(20.0, 40.0),
            LampShape::spot(0.0, 170.0),
            LampShape::panel(1.0, 0.5),
            LampShape::tube(1.2, 0.02),
        ] {
            let (a, b) = (shape.lumens_per_candela(None), integrated(&shape));
            assert!((a / b - 1.0).abs() < 0.01, "{:?} : {a} {b}", shape.kind);
        }
        // Une ampoule de 800 lumens éclaire à 64 lux à un mètre.
        let bulb = LampShape::default().intensity_from_lumens(800.0, None);
        assert!((bulb * CANDELA_PER_UNIT - 63.66).abs() < 0.1);
    }

    #[test]
    fn plain_bulbs_take_no_room() {
        let bulb = PointLight::default();
        let spot = PointLight {
            shape: LampShape::spot(10.0, 30.0),
            ..bulb
        };
        let table = LampTable::new(&[bulb, spot, bulb, spot], false);
        assert_eq!(table.index, [0, 1, 0, 2]);
        assert_eq!(table.words.len(), 2 * SHAPE_WORDS);
    }

    #[test]
    fn constants_match_the_shader() {
        assert!(LAMP_AREA_WGSL.contains(&format!("LAMP_LOBES_AT: u32 = {LOBES_AT}u")));
        assert!(LAMP_AREA_WGSL.contains(&format!("LAMP_LOBE_SIZE: u32 = {LOBE_SIZE}u")));
        assert!(LAMP_WGSL.contains(&format!("LAMP_WORDS: u32 = {SHAPE_WORDS}u")));
        assert!(LAMP_WGSL.contains(&format!("LAMP_PROFILE_ROWS: u32 = {PROFILE_ROWS}u")));
        assert!(LAMP_WGSL.contains(&format!("LAMP_PROFILE_STEPS: u32 = {PROFILE_STEPS}u")));
    }
}
