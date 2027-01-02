//! Phase 70 — **Lueur** : éclairage global dynamique, sans précalcul, avec ou sans carte RT.
//!
//! - **Scène simplifiée en champs de distance** : chaque modèle statique reçoit au
//!   chargement un petit champ de distance ([`MeshField`]) ; à chaque changement (objet qui
//!   bouge, porte, caméra qui change de cellule), les champs des instances sont assemblés
//!   sur le GPU dans 1 à 3 volumes emboîtés autour de la caméra ([`LueurLayout`]).
//! - **Cache monde** : chaque voxel de surface garde la lumière qu'il renvoie, pour ses
//!   6 faces (un mur éclairé dehors ne fait pas briller l'intérieur) : soleil avec ombre,
//!   lumières ponctuelles, lumière indirecte. Il couvre ce qui est hors écran et loin.
//! - **Cache de radiance** : une grille de sondes par volume (16 × 8 × 16) lance des rayons
//!   et lit le cache monde là où ils touchent ; irradiance et visibilité (distances
//!   moyennes) sont mélangées dans le temps avec un temps de réponse en secondes. Les
//!   rebonds multiples viennent de la boucle cache monde → sondes → cache monde.
//! - **RT matériel** (phase 24) : s'il existe, les rayons des sondes et les ombres du cache
//!   monde passent par la TLAS (triangles exacts) ; sinon, marche dans le champ de distance.
//! - Le shader PBR lit l'irradiance (reflets diffus) et, si demandé, lance un rayon dans le
//!   champ pour les reflets brillants (le SSR de la phase 19 garde la main à l'écran).
//!
//! Sur petit PC (préréglage « bas »), Lueur est coupée et les sondes DDGI de la phase 20
//! servent de repli.

mod field;

use crate::three::pipelines::ComputePipeline;
use std::collections::BTreeMap;

use glam::{DVec3, IVec2, IVec3, Mat4, Vec3};
use wgpu::util::DeviceExt;

pub use field::{FIELD_MAX_RES, MeshField};

use super::keyed::KeyMap;
use super::lamp::{LAMP_WGSL, LampRows};
use super::maille::NearInstance;
use super::post::{Lueur, LueurMode};
use super::profile::GpuTimer;
use super::raytrace::SceneTlas;
use super::renderer::ModelInstance;
use crate::GpuContext;
use crate::three::renderer::parallel::par_chunks;
use crate::three::shadow_cache::Signature;

/// Voxels d'un volume de la scène (x, y, z).
pub const LUEUR_FIELD_DIMS: [u32; 3] = [64, 32, 64];
/// Sondes d'un volume (x, y, z) ; une sonde tous les [`LUEUR_PROBE_STEP`] voxels.
pub const LUEUR_PROBE_DIMS: [u32; 3] = [16, 8, 16];
/// Écart entre deux sondes, en voxels du volume.
pub const LUEUR_PROBE_STEP: u32 = 4;
/// Nombre maximal de volumes emboîtés (chacun 4 fois plus grand que le précédent).
pub const LUEUR_MAX_CASCADES: u32 = 3;
/// Rayons par sonde au plus.
pub const LUEUR_MAX_RAYS: u32 = 64;
/// Itérations d'une capture isolée (sans historique) : autant de rebonds.
pub const LUEUR_CAPTURE_ITERATIONS: u32 = 16;

const PROBES_PER_CASCADE: u32 = LUEUR_PROBE_DIMS[0] * LUEUR_PROBE_DIMS[1] * LUEUR_PROBE_DIMS[2];
const VOXELS_PER_CASCADE: u32 = LUEUR_FIELD_DIMS[0] * LUEUR_FIELD_DIMS[1] * LUEUR_FIELD_DIMS[2];
const TILE: u32 = 8;
const ATLAS_SIZE: (u32, u32) = (
    LUEUR_PROBE_DIMS[0] * LUEUR_PROBE_DIMS[1] * TILE,
    LUEUR_PROBE_DIMS[2] * LUEUR_MAX_CASCADES * TILE,
);
/// Épaississement des surfaces dans le champ assemblé (voxels) : un mur fin reste
/// détecté même par un rayon qui l'effleure dans un volume grossier.
const THICKEN: f32 = 0.35;
/// Seuil de contact d'un rayon (voxels).
const HIT: f32 = 0.25;
/// Marge autour de la boîte de chaque instance (voxels) : au-delà, le vide.
const MARGIN: f32 = 4.0;
/// Pas maximal d'un rayon.
const MAX_STEPS: f32 = 64.0;
/// Durée (s) de la convergence accélérée après un changement de la scène : le temps que les rebonds
/// d'une pièce qu'on vient de fermer s'éteignent. Plus court, la fin de l'extinction traîne.
const FAST_CONVERGENCE_TIME: f32 = 0.75;
/// Une scène qui change sans arrêt depuis ce temps (s) vit sa vie (voitures qui roulent, foule) :
/// la lumière suit au rythme normal, sinon tout serait recalculé à chaque image pour toujours.
const BUSY_TIME: f32 = 2.0;
/// Voxels assemblés au plus par reconstruction (protège les très grosses scènes).
const MAX_SPLAT_VOXELS: u32 = 16 * 1024 * 1024;
/// Travaux d'assemblage au plus (n° sur 21 bits dans les clés).
const MAX_SPLATS: usize = (1 << 21) - 1;
/// Voxels d'une cascade.
const FIELD_SIZE: IVec3 = IVec3::new(
    LUEUR_FIELD_DIMS[0] as i32,
    LUEUR_FIELD_DIMS[1] as i32,
    LUEUR_FIELD_DIMS[2] as i32,
);
/// Côté d'un bloc (voxels) : la plus petite partie d'une cascade refaite quand un objet bouge.
const BLOCK: i32 = 4;
/// Blocs d'une cascade.
const BLOCKS: IVec3 = IVec3::new(
    FIELD_SIZE.x / BLOCK,
    FIELD_SIZE.y / BLOCK,
    FIELD_SIZE.z / BLOCK,
);
/// Rangées de blocs d'une cascade (un bit par bloc en x, 16 par rangée).
const BLOCK_ROWS: usize = (BLOCKS.y * BLOCKS.z) as usize;
const _: () = assert!(BLOCKS.x == 16);
/// Faces à éclairer (`lueur.wgsl`) : mots d'en-tête, places pour les faces, et pour celles
/// qu'aucune sonde ne voit (quatre mots chacune).
const WORK_HEAD: u32 = 4;
const MOST_FACES: u32 = 3 * VOXELS_PER_CASCADE * LUEUR_MAX_CASCADES;
const MOST_LONELY: u32 = VOXELS_PER_CASCADE;
/// Taille d'un emplacement de paramètres (tampon à décalage dynamique).
const PARAM_STRIDE: u64 = 2304;
/// Emplacements : image courante + itérations d'une capture isolée.
const PARAM_SLOTS: u64 = LUEUR_CAPTURE_ITERATIONS as u64 + 1;

/// Format de la texture du champ assemblé : distance (m) + couleur de surface.
const FIELD_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const CACHE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Uint;
const ATLAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Un volume de la scène autour de la caméra.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LueurCascade {
    /// Coin minimal (m), multiple de l'écart entre sondes.
    pub origin: Vec3,
    /// Côté d'un voxel (m).
    pub voxel: f32,
    /// Coordonnée monde, en sondes, de la première sonde.
    pub base: IVec3,
}

impl LueurCascade {
    /// Écart entre deux sondes (m).
    #[must_use]
    pub fn spacing(&self) -> f32 {
        self.voxel * LUEUR_PROBE_STEP as f32
    }

    /// Taille du volume (m).
    #[must_use]
    pub fn extent(&self) -> Vec3 {
        Vec3::new(
            LUEUR_FIELD_DIMS[0] as f32,
            LUEUR_FIELD_DIMS[1] as f32,
            LUEUR_FIELD_DIMS[2] as f32,
        ) * self.voxel
    }

    /// Vrai si `p` est dans le volume.
    #[must_use]
    pub fn contains(&self, p: Vec3) -> bool {
        let max = self.origin + self.extent();
        p.cmpge(self.origin).all() && p.cmple(max).all()
    }
}

/// Disposition des volumes emboîtés autour d'un point (CPU, testable).
#[derive(Debug, Clone, PartialEq)]
pub struct LueurLayout {
    /// Volumes, du plus fin au plus grossier.
    pub cascades: Vec<LueurCascade>,
}

impl LueurLayout {
    /// Phase 91 : boîte couverte par tous les volumes, marge des champs comprise. Un objet
    /// hors de cette boîte n'est vu par aucun rayon de Lueur.
    #[must_use]
    pub fn reach(&self) -> (Vec3, Vec3) {
        let mut reach = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for cascade in &self.cascades {
            let extent = Vec3::new(
                LUEUR_FIELD_DIMS[0] as f32,
                LUEUR_FIELD_DIMS[1] as f32,
                LUEUR_FIELD_DIMS[2] as f32,
            ) * cascade.voxel;
            let margin = Vec3::splat(MARGIN * cascade.voxel);
            reach.0 = reach.0.min(cascade.origin - margin);
            reach.1 = reach.1.max(cascade.origin + extent + margin);
        }
        reach
    }

    /// Volumes centrés sur `eye` (un peu plus de place au-dessus qu'en dessous), calés sur
    /// la grille des sondes : ils ne bougent que d'une sonde entière à la fois.
    #[must_use]
    pub fn around(eye: Vec3, voxel_size: f32, count: u32) -> Self {
        Self::around_ground(eye, voxel_size, count, None)
    }

    /// Comme [`LueurLayout::around`], mais quand le sol sous la caméra (`ground`, hauteur du
    /// bas de ce qui est sous l'œil) sort d'un volume par le bas, ce volume descend pour le
    /// garder, l'œil restant dedans. Caméra haute (6 m) : le sol reste dans le volume fin
    /// (voxels de 25 cm) au lieu du suivant (1 m), qui dessinait des ombres en escalier.
    #[must_use]
    pub fn around_ground(eye: Vec3, voxel_size: f32, count: u32, ground: Option<f32>) -> Self {
        let count = count.clamp(1, LUEUR_MAX_CASCADES);
        let mut cascades = Vec::with_capacity(count as usize);
        let mut voxel = voxel_size.max(0.01);
        for _ in 0..count {
            let spacing = voxel * LUEUR_PROBE_STEP as f32;
            let extent = Vec3::new(
                LUEUR_FIELD_DIMS[0] as f32,
                LUEUR_FIELD_DIMS[1] as f32,
                LUEUR_FIELD_DIMS[2] as f32,
            ) * voxel;
            let mut wanted = eye - extent * Vec3::new(0.5, 0.4, 0.5);
            if let Some(g) = ground.filter(|g| g.is_finite()) {
                // Au plus 80 % du volume sous l'œil (le calage sur les sondes descend encore
                // d'au plus 1/8 : l'œil reste dedans).
                wanted.y = wanted.y.min((g - spacing).max(eye.y - extent.y * 0.8));
            }
            let base = (wanted / spacing).floor();
            let base = if base.is_finite() { base } else { Vec3::ZERO };
            cascades.push(LueurCascade {
                origin: base * spacing,
                voxel,
                base: base.as_ivec3(),
            });
            voxel *= 4.0;
        }
        Self { cascades }
    }

    /// Phase 113 : numéros de sondes comptés depuis le centre du monde, pour des volumes
    /// placés par rapport à `origin` : une sonde garde sa lumière quand l'origine se déplace.
    /// `None` si l'origine n'est pas un nombre entier de sondes.
    #[must_use]
    pub fn counted_from(mut self, origin: DVec3) -> Option<Self> {
        for cascade in &mut self.cascades {
            let probes = origin / f64::from(cascade.spacing());
            if probes != probes.round() {
                return None;
            }
            cascade.base += probes.as_ivec3();
        }
        Some(self)
    }
}

/// Phase 97 : période de mise à jour de chaque cascade pour l'image `frame` (0 = sautée).
///
/// Sans répartition, toutes les cascades sont mises à jour (période 1). Avec, la cascade 0
/// l'est à chaque image, la cascade 1 une image sur 2 (images impaires) et la cascade 2 une
/// sur 4 (images ≡ 2 mod 4) : les deux ne tombent jamais sur la même image, le coût par
/// image reste régulier. Une cascade qui a glissé (`moved`) est mise à jour tout de suite.
#[must_use]
pub fn spread_periods(
    frame: u32,
    spread: bool,
    moved: &[bool],
) -> [u32; LUEUR_MAX_CASCADES as usize] {
    let mut periods = [1u32; LUEUR_MAX_CASCADES as usize];
    if !spread {
        return periods;
    }
    for (c, period) in periods.iter_mut().enumerate() {
        let p = 1u32 << c.min(2);
        let turn = match c {
            0 => true,
            1 => frame % 2 == 1,
            _ => frame % 4 == 2,
        };
        *period = if turn || moved.get(c).copied().unwrap_or(true) {
            p
        } else {
            0
        };
    }
    periods
}

/// État de Lueur après la dernière image (outil MCP `get_lueur`, éditeur).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LueurStats {
    /// Actif dans la dernière image.
    pub active: bool,
    /// « matériel » (RT, TLAS), « logiciel » (champ de distance) ou « coupé ».
    pub tracing: &'static str,
    /// Pourquoi ce mode (RT absent, forcé…).
    pub reason: String,
    /// Volumes : (coin minimal, côté d'un voxel).
    pub cascades: Vec<(Vec3, f32)>,
    /// Sondes mises à jour par image.
    pub probes: u32,
    /// Rayons des sondes par image.
    pub rays_per_frame: u32,
    /// Modèles qui ont un champ de distance.
    pub fields: u32,
    /// Instances assemblées dans le champ de la scène (dernière reconstruction complète).
    pub instances: u32,
    /// Voxels écrits par la dernière reconstruction.
    pub splat_voxels: u32,
    /// Reconstructions du champ de la scène depuis la création.
    pub rebuilds: u64,
    /// La dernière image a reconstruit le champ (scène ou caméra qui a bougé).
    pub rebuilt_last_frame: bool,
    /// Poids de la nouvelle valeur des sondes dans la dernière image.
    pub blend: f32,
    /// Itérations de la dernière image (1 en continu, plus pour une capture isolée).
    pub iterations: u32,
    /// Phase 97 : cascades mises à jour par la dernière image (les autres attendent leur
    /// tour quand le travail est réparti sur plusieurs images).
    pub cascades_updated: u32,
}

impl LueurStats {
    /// Version JSON (outil MCP `get_lueur`).
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "active": self.active,
            "tracing": self.tracing,
            "reason": self.reason,
            "cascades": self
                .cascades
                .iter()
                .map(|(origin, voxel)| serde_json::json!({
                    "origin": [origin.x, origin.y, origin.z],
                    "voxel_size": voxel,
                    "size_m": [
                        voxel * LUEUR_FIELD_DIMS[0] as f32,
                        voxel * LUEUR_FIELD_DIMS[1] as f32,
                        voxel * LUEUR_FIELD_DIMS[2] as f32,
                    ],
                }))
                .collect::<Vec<_>>(),
            "probes": self.probes,
            "rays_per_frame": self.rays_per_frame,
            "fields": self.fields,
            "instances": self.instances,
            "splat_voxels": self.splat_voxels,
            "rebuilds": self.rebuilds,
            "rebuilt_last_frame": self.rebuilt_last_frame,
            "blend": self.blend,
            "iterations": self.iterations,
            "cascades_updated": self.cascades_updated,
        })
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct LueurParams {
    cascades: [[f32; 4]; 3],
    bases: [[i32; 4]; 3],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky: [f32; 4],
    ground: [f32; 4],
    settings: [f32; 4],
    misc: [f32; 4],
    frame: [u32; 4],
    jobs: [u32; 4],
    points: [[f32; 4]; 16],
    // Phase 121 : formes des 8 lampes (3 lignes chacune), puis profils moyens (4 lignes).
    lamp_rows: [[f32; 4]; 56],
    dirty_blocks: [[[u16; 8]; BLOCK_ROWS / 8]; 3],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SplatRaw {
    inv: [[f32; 4]; 4],
    fwd: [[f32; 4]; 4],
    dims: [u32; 4],
    /// x : taille d'un voxel du champ (m), négative quand la teinte remplace la couleur du modèle.
    scale_tint: [f32; 4],
    box_min: [i32; 4],
    box_size: [i32; 4],
    /// Lumière émise ; w : premier mot du champ d'émission (0 : aucun).
    emission: [f32; 3],
    emission_block: u32,
}

/// Occurrence assemblée dans la scène de Lueur.
struct Included<'a> {
    transform: &'a Mat4,
    slot: &'a FieldSlot,
    /// Teinte (multiplie la couleur du champ, ou la remplace : `own_color`).
    tint: [f32; 3],
    own_color: bool,
    /// Lumière émise par toute la surface ; `None` : celle du modèle.
    emission: Option<[f32; 3]>,
    /// Empreinte de l'objet (0 : modèle Maille, suivi par la version de l'ensemble).
    hash: u64,
}

impl Included<'_> {
    /// Boîte de l'objet dans le monde.
    fn world_box(&self) -> (Vec3, Vec3) {
        let f = &self.slot.field;
        let size = Vec3::new(f.dims[0] as f32, f.dims[1] as f32, f.dims[2] as f32) * f.voxel;
        world_box(self.transform, f.origin, f.origin + size)
    }
}

/// Au-delà de ce nombre d'objets changés, les volumes sont refaits en entier.
const MAX_PARTIAL_CHANGES: usize = 4096;

/// Objets assemblés dans les volumes, suivis d'une image à l'autre : seule la partie touchée
/// par ce qui a changé est refaite.
#[derive(Default)]
struct Placed {
    /// Empreinte → boîte dans le monde, dernière image où l'objet y était.
    objects: KeyMap<(Vec3, Vec3, u32)>,
    /// Numéro de la dernière mise à jour.
    stamp: u32,
    /// Le dernier assemblage a laissé des objets de côté, faute de place.
    truncated: bool,
}

impl Placed {
    /// Prend note des objets de l'image et renvoie les boîtes de ce qui a changé (ancienne et
    /// nouvelle place) ; `None` si trop d'objets ont changé.
    fn update(&mut self, included: &[Included<'_>]) -> Option<Vec<(Vec3, Vec3)>> {
        self.stamp = self.stamp.wrapping_add(1);
        let stamp = self.stamp;
        let mut changed = Vec::new();
        for object in included.iter().filter(|o| o.hash != 0) {
            let entry = self.objects.entry(object.hash).or_insert_with(|| {
                let (lo, hi) = object.world_box();
                changed.push((lo, hi));
                (lo, hi, stamp)
            });
            entry.2 = stamp;
        }
        self.objects.retain(|_, (lo, hi, seen)| {
            let keep = *seen == stamp;
            if !keep {
                changed.push((*lo, *hi));
            }
            keep
        });
        (changed.len() <= MAX_PARTIAL_CHANGES).then_some(changed)
    }
}

/// Voxels d'une cascade couverts par une boîte du monde, marge comprise (vide si `b <= a`).
fn voxel_box(cascade: &LueurCascade, lo: Vec3, hi: Vec3) -> (IVec3, IVec3) {
    let margin = Vec3::splat(MARGIN * cascade.voxel);
    let a = ((lo - margin - cascade.origin) / cascade.voxel).floor();
    let b = ((hi + margin - cascade.origin) / cascade.voxel).ceil();
    let dims = FIELD_SIZE;
    (
        a.as_ivec3().clamp(IVec3::ZERO, dims),
        b.as_ivec3().clamp(IVec3::ZERO, dims),
    )
}

/// Blocs d'une cascade à refaire : seules les places touchées par ce qui a changé, même quand
/// les objets qui bougent sont dispersés dans tout le volume (rue, foule).
#[derive(Clone, Copy)]
struct DirtyBlocks([u16; BLOCK_ROWS]);

impl DirtyBlocks {
    const NONE: Self = Self([0; BLOCK_ROWS]);
    const ALL: Self = Self([u16::MAX; BLOCK_ROWS]);

    fn is_empty(&self) -> bool {
        self.0.iter().all(|row| *row == 0)
    }

    fn join(&mut self, other: &Self) {
        for (row, more) in self.0.iter_mut().zip(&other.0) {
            *row |= more;
        }
    }

    /// Rangées de blocs que traverse la boîte de voxels `[a, b[` : (y, z, rang), et les bits
    /// de cette boîte dans chaque rangée.
    fn rows(a: IVec3, b: IVec3) -> (u16, impl Iterator<Item = (i32, i32, usize)>) {
        let (lo, hi) = (a / BLOCK, (b + BLOCK - 1) / BLOCK);
        let bits = ((1u32 << hi.x) - (1u32 << lo.x)) as u16;
        let rows = (lo.y..hi.y)
            .flat_map(move |y| (lo.z..hi.z).map(move |z| (y, z, (y * BLOCKS.z + z) as usize)));
        (bits, rows)
    }

    /// Marque les blocs touchés par la boîte de voxels `[a, b[` (non vide).
    fn mark(&mut self, a: IVec3, b: IVec3) {
        let (bits, rows) = Self::rows(a, b);
        for (_, _, row) in rows {
            self.0[row] |= bits;
        }
    }

    /// Partie de la boîte `[a, b[` qui contient tous ses voxels à refaire ; `None` s'il n'y en a pas.
    fn within(&self, a: IVec3, b: IVec3) -> Option<(IVec3, IVec3)> {
        let (bits, rows) = Self::rows(a, b);
        let (mut lo, mut hi, mut seen) = (BLOCKS, IVec3::ZERO, 0u16);
        for (y, z, row) in rows {
            let found = self.0[row] & bits;
            if found != 0 {
                seen |= found;
                lo = lo.min(IVec3::new(BLOCKS.x, y, z));
                hi = hi.max(IVec3::new(0, y + 1, z + 1));
            }
        }
        if seen == 0 {
            return None;
        }
        lo.x = seen.trailing_zeros() as i32;
        hi.x = 16 - seen.leading_zeros() as i32;
        Some((a.max(lo * BLOCK), b.min(hi * BLOCK)))
    }
}

/// Un objet bien plus petit qu'un voxel est laissé de côté dans les cascades lointaines.
fn too_small(c: usize, cascade: &LueurCascade, lo: Vec3, hi: Vec3) -> bool {
    c > 0 && (hi - lo).max_element() < cascade.voxel * 0.5
}

/// Champ d'un modèle rangé dans le tampon GPU.
struct FieldSlot {
    field: MeshField,
    offset: u32,
    /// Premier mot du champ d'émission (0 : le modèle n'émet pas).
    emission: u32,
    /// Couleur qui multiplie la texture du modèle ; `None` : modèle sans texture.
    under_texture: Option<[f32; 3]>,
}

impl FieldSlot {
    fn new(field: MeshField, under_texture: Option<[f32; 3]>) -> Self {
        Self {
            field,
            under_texture,
            offset: 0,
            emission: 0,
        }
    }
}

/// Une lampe vue par Lueur.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LueurLamp {
    pub position: Vec3,
    pub range: f32,
    /// Couleur × intensité.
    pub color: Vec3,
    /// Forme et profil moyen (`lamp::lueur_rows`) ; `None` : ampoule simple.
    pub shape: Option<LampRows>,
}

/// Lumière de l'image utile à Lueur (fournie par le moteur de rendu).
pub(crate) struct LueurLight {
    pub sun_dir: Vec3,
    pub sun_color: Vec3,
    pub sun_on: bool,
    pub sky: Vec3,
    pub points: Vec<LueurLamp>,
}

/// Ressources lourdes, créées à la première image où Lueur est actif.
struct Resources {
    params: wgpu::Buffer,
    keys: wgpu::Buffer,
    probes: wgpu::Buffer,
    rays: wgpu::Buffer,
    /// Faces à éclairer, et groupes de calcul qu'elles demandent (`light`, puis `gather`).
    work: wgpu::Buffer,
    work_groups: wgpu::Buffer,
    field_view: wgpu::TextureView,
    emission_view: wgpu::TextureView,
    cache_view: wgpu::TextureView,
    irr_a: wgpu::Texture,
    irr_a_view: wgpu::TextureView,
    irr_b: wgpu::Texture,
    irr_b_view: wgpu::TextureView,
    vis_a: wgpu::Texture,
    vis_a_view: wgpu::TextureView,
    vis_b: wgpu::Texture,
    vis_b_view: wgpu::TextureView,
    _field: wgpu::Texture,
    _emission: wgpu::Texture,
    _cache: wgpu::Texture,
}

/// Pipelines d'une variante (logicielle ou RT).
struct Variant {
    module: wgpu::ShaderModule,
    light: (wgpu::BindGroupLayout, ComputePipeline),
    /// Lumière d'une image isolée, en ordre fixe. Créé à la première : un jeu n'en a pas besoin.
    light_still: std::sync::OnceLock<(wgpu::BindGroupLayout, ComputePipeline)>,
    gather: (wgpu::BindGroupLayout, ComputePipeline),
    trace: (wgpu::BindGroupLayout, ComputePipeline),
}

/// Liaisons de Lueur pour le shader PBR (vraies ressources ou remplaçants 1×1).
pub(crate) struct LueurBindings<'a> {
    pub params: &'a wgpu::Buffer,
    pub field: &'a wgpu::TextureView,
    pub cache: &'a wgpu::TextureView,
    pub irr: &'a wgpu::TextureView,
    pub vis: &'a wgpu::TextureView,
    pub probes: &'a wgpu::Buffer,
    pub sampler: &'a wgpu::Sampler,
}

impl<'a> LueurBindings<'a> {
    /// Liaisons 13 à 19 (voir [`pbr_block`]).
    pub(crate) fn entries(&self) -> [wgpu::BindGroupEntry<'a>; 7] {
        [
            wgpu::BindGroupEntry {
                binding: 13,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: self.params,
                    offset: 0,
                    size: wgpu::BufferSize::new(std::mem::size_of::<LueurParams>() as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 14,
                resource: wgpu::BindingResource::TextureView(self.field),
            },
            wgpu::BindGroupEntry {
                binding: 15,
                resource: wgpu::BindingResource::TextureView(self.cache),
            },
            wgpu::BindGroupEntry {
                binding: 16,
                resource: wgpu::BindingResource::TextureView(self.irr),
            },
            wgpu::BindGroupEntry {
                binding: 17,
                resource: wgpu::BindingResource::TextureView(self.vis),
            },
            wgpu::BindGroupEntry {
                binding: 18,
                resource: self.probes.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 19,
                resource: wgpu::BindingResource::Sampler(self.sampler),
            },
        ]
    }
}

struct Dummies {
    params: wgpu::Buffer,
    probes: wgpu::Buffer,
    field: wgpu::TextureView,
    cache: wgpu::TextureView,
    atlas: wgpu::TextureView,
    _textures: Vec<wgpu::Texture>,
}

/// Lueur côté GPU : champs des modèles, volumes, caches et passes de calcul.
pub(crate) struct LueurRenderer {
    fields: Vec<Option<FieldSlot>>,
    /// Phase 73 : champs des modèles Maille (par identifiant Maille).
    maille_fields: BTreeMap<u32, FieldSlot>,
    fields_dirty: bool,
    mesh_fields: wgpu::Buffer,
    mesh_fields_len: u64,
    splats: wgpu::Buffer,
    splats_len: u64,
    sampler: wgpu::Sampler,
    dummies: Dummies,
    res: Option<Resources>,
    clear: (wgpu::BindGroupLayout, ComputePipeline),
    splat: (wgpu::BindGroupLayout, ComputePipeline),
    finalize: (wgpu::BindGroupLayout, ComputePipeline),
    sort: (wgpu::BindGroupLayout, ComputePipeline),
    relocate: (wgpu::BindGroupLayout, ComputePipeline),
    blend: (wgpu::BindGroupLayout, ComputePipeline),
    software: Variant,
    hardware: Option<Variant>,
    layout: Option<LueurLayout>,
    /// Phase 113 : origine de l'image.
    origin: DVec3,
    /// Phase 113 : les sondes ne tombent plus aux mêmes endroits, tout est à refaire.
    restart: bool,
    /// Seul le champ de distance sert (ombres de lampes) : la lumière vient d'ailleurs.
    field_only: bool,
    scene_hash: u64,
    placed: Placed,
    /// Ce qui reste à refaire dans les cascades qui attendent leur tour.
    pending: [DirtyBlocks; LUEUR_MAX_CASCADES as usize],
    maille_version: u64,
    /// Sol sous la caméra : (empreinte de la scène, case de 4 m de l'œil, hauteur).
    ground: Option<(u64, IVec2, Option<f32>)>,
    frame: u32,
    stats: LueurStats,
    /// Vue de diagnostic : `SE_LUEUR_DEBUG=1` irradiance indirecte seule, `2` cache monde.
    debug_view: u32,
    /// Des rayons calculent les rebonds de chaque pixel : le shader des surfaces n'en met
    /// qu'une approximation dans l'image (`lueur_ambient`).
    pixel_bounce: bool,
    /// Temps restant (s) de convergence accélérée après un changement de la scène.
    fast_time: f32,
    /// Temps (s) depuis lequel la scène change ; retombe quand elle se calme.
    busy_time: f32,
}

/// Source WGSL des passes de Lueur (avec rayons logiciels ou RT matériel).
pub(crate) fn compute_source(hardware: bool) -> String {
    let body = include_str!("lueur.wgsl").replacen(
        "//#lueur_trace",
        if hardware {
            include_str!("trace_rt.wgsl")
        } else {
            include_str!("trace_sdf.wgsl")
        },
        1,
    );
    let source = format!(
        "{}\n{}\n{}\n{}",
        include_str!("common.wgsl"),
        include_str!("../falloff.wgsl"),
        LAMP_WGSL,
        body
    );
    if hardware {
        format!("enable wgpu_ray_query;\n{source}")
    } else {
        source
    }
}

/// Déclarations du PBR (groupe 0, liaisons 13 à 19) suivies des fonctions communes.
pub(crate) fn pbr_block() -> String {
    format!(
        "@group(0) @binding(13) var<uniform> lueur: LueurParams;\n\
         @group(0) @binding(14) var lueur_field: texture_3d<f32>;\n\
         @group(0) @binding(15) var lueur_cache: texture_3d<u32>;\n\
         @group(0) @binding(16) var lueur_irr: texture_2d<f32>;\n\
         @group(0) @binding(17) var lueur_vis: texture_2d<f32>;\n\
         @group(0) @binding(18) var<storage, read> lueur_probes: array<ProbeState>;\n\
         @group(0) @binding(19) var lueur_sampler: sampler;\n{}",
        include_str!("common.wgsl")
    )
}

/// Entrées de disposition du PBR (et des reflets ray tracés) pour Lueur (liaisons 13 à 19).
pub(crate) fn pbr_layout_entries(f: wgpu::ShaderStages) -> Vec<wgpu::BindGroupLayoutEntry> {
    vec![
        uniform(13, f),
        texture(
            14,
            f,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D3,
        ),
        texture(
            15,
            f,
            wgpu::TextureSampleType::Uint,
            wgpu::TextureViewDimension::D3,
        ),
        texture(
            16,
            f,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2,
        ),
        texture(
            17,
            f,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2,
        ),
        storage(18, f, true),
        wgpu::BindGroupLayoutEntry {
            binding: 19,
            visibility: f,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

fn uniform(binding: u32, visibility: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<LueurParams>() as u64),
        },
        count: None,
    }
}

fn texture(
    binding: u32,
    visibility: wgpu::ShaderStages,
    sample_type: wgpu::TextureSampleType,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}

fn storage(
    binding: u32,
    visibility: wgpu::ShaderStages,
    read_only: bool,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn storage_texture(
    binding: u32,
    format: wgpu::TextureFormat,
    view_dimension: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format,
            view_dimension,
        },
        count: None,
    }
}

/// Liaisons utilisées par une passe de calcul (numéros de `lueur.wgsl`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Params,
    Keys,
    MeshFields,
    Splats,
    FieldOut,
    Field,
    Sampler,
    Irr,
    Vis,
    Probes,
    ProbesRw,
    CacheOut,
    Cache,
    RaysRw,
    RaysRo,
    IrrOut,
    VisOut,
    Tlas,
    HitMaterials,
    EmissionOut,
    Emission,
    TlasMoving,
    Work,
}

impl Slot {
    fn binding(self) -> u32 {
        match self {
            Slot::Params => 0,
            Slot::Keys => 1,
            Slot::MeshFields => 2,
            Slot::Splats => 3,
            Slot::FieldOut => 5,
            Slot::Field => 6,
            Slot::Sampler => 7,
            Slot::Irr => 8,
            Slot::Vis => 9,
            Slot::Probes => 10,
            Slot::ProbesRw => 11,
            Slot::CacheOut => 12,
            Slot::Cache => 13,
            Slot::RaysRw => 14,
            Slot::RaysRo => 15,
            Slot::IrrOut => 16,
            Slot::VisOut => 17,
            Slot::Tlas => 18,
            Slot::HitMaterials => 21,
            Slot::EmissionOut => 19,
            Slot::Emission => 20,
            Slot::TlasMoving => 22,
            Slot::Work => 23,
        }
    }

    fn entry(self) -> wgpu::BindGroupLayoutEntry {
        let c = wgpu::ShaderStages::COMPUTE;
        let b = self.binding();
        let float3 = wgpu::TextureSampleType::Float { filterable: true };
        match self {
            Slot::Params => wgpu::BindGroupLayoutEntry {
                binding: b,
                visibility: c,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(
                        std::mem::size_of::<LueurParams>() as u64
                    ),
                },
                count: None,
            },
            Slot::Keys | Slot::ProbesRw | Slot::RaysRw | Slot::Work => storage(b, c, false),
            Slot::MeshFields | Slot::Splats | Slot::Probes | Slot::RaysRo | Slot::HitMaterials => {
                storage(b, c, true)
            }
            Slot::FieldOut => storage_texture(b, FIELD_FORMAT, wgpu::TextureViewDimension::D3),
            // Relu par les faces qui gardent leur lumière indirecte.
            Slot::CacheOut => wgpu::BindGroupLayoutEntry {
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::ReadWrite,
                    format: CACHE_FORMAT,
                    view_dimension: wgpu::TextureViewDimension::D3,
                },
                ..storage_texture(b, CACHE_FORMAT, wgpu::TextureViewDimension::D3)
            },
            Slot::EmissionOut => storage_texture(b, CACHE_FORMAT, wgpu::TextureViewDimension::D3),
            Slot::IrrOut | Slot::VisOut => {
                storage_texture(b, ATLAS_FORMAT, wgpu::TextureViewDimension::D2)
            }
            Slot::Field => texture(b, c, float3, wgpu::TextureViewDimension::D3),
            Slot::Cache | Slot::Emission => texture(
                b,
                c,
                wgpu::TextureSampleType::Uint,
                wgpu::TextureViewDimension::D3,
            ),
            Slot::Irr | Slot::Vis => texture(b, c, float3, wgpu::TextureViewDimension::D2),
            Slot::Sampler => wgpu::BindGroupLayoutEntry {
                binding: b,
                visibility: c,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            Slot::Tlas | Slot::TlasMoving => wgpu::BindGroupLayoutEntry {
                binding: b,
                visibility: c,
                ty: wgpu::BindingType::AccelerationStructure {
                    vertex_return: false,
                },
                count: None,
            },
        }
    }
}

const CLEAR_SLOTS: &[Slot] = &[Slot::Params, Slot::Keys];
const SPLAT_SLOTS: &[Slot] = &[Slot::Params, Slot::Keys, Slot::MeshFields, Slot::Splats];
const FINALIZE_SLOTS: &[Slot] = &[
    Slot::Params,
    Slot::Keys,
    Slot::MeshFields,
    Slot::Splats,
    Slot::FieldOut,
    Slot::EmissionOut,
];
const SORT_SLOTS: &[Slot] = &[
    Slot::Params,
    Slot::Field,
    Slot::Sampler,
    Slot::CacheOut,
    Slot::Work,
];
const LIGHT_SLOTS: &[Slot] = &[
    Slot::Params,
    Slot::Field,
    Slot::Sampler,
    Slot::Irr,
    Slot::Vis,
    Slot::Probes,
    Slot::CacheOut,
    Slot::Emission,
    Slot::Work,
];
const RELOCATE_SLOTS: &[Slot] = &[Slot::Params, Slot::Field, Slot::Sampler, Slot::ProbesRw];
const TRACE_SLOTS: &[Slot] = &[
    Slot::Params,
    Slot::Field,
    Slot::Sampler,
    Slot::Probes,
    Slot::Cache,
    Slot::RaysRw,
];
const BLEND_SLOTS: &[Slot] = &[
    Slot::Params,
    Slot::Irr,
    Slot::Vis,
    Slot::Probes,
    Slot::RaysRo,
    Slot::IrrOut,
    Slot::VisOut,
];

fn with_tlas(slots: &[Slot]) -> Vec<Slot> {
    let mut v = slots.to_vec();
    v.extend([Slot::Tlas, Slot::TlasMoving, Slot::HitMaterials]);
    v
}

fn pass(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    entry: &str,
    slots: &[Slot],
) -> (wgpu::BindGroupLayout, ComputePipeline) {
    let label = format!("se_render.lueur_{entry}");
    let entries: Vec<_> = slots.iter().map(|s| s.entry()).collect();
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(&label),
        entries: &entries,
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(&label),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = crate::three::pipelines::compute(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: Some(&label),
            layout: Some(&pipeline_layout),
            module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        },
    );
    (layout, pipeline)
}

fn make_texture(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32, u32),
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: size.2,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension,
        format,
        usage,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(16),
        usage,
        mapped_at_creation: false,
    })
}

impl Resources {
    fn new(device: &wgpu::Device) -> Self {
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let params = buffer(
            device,
            "se_render.lueur_params",
            PARAM_STRIDE * PARAM_SLOTS,
            wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        );
        let keys = buffer(
            device,
            "se_render.lueur_keys",
            u64::from(VOXELS_PER_CASCADE * LUEUR_MAX_CASCADES) * 4,
            storage,
        );
        let probe_count = u64::from(PROBES_PER_CASCADE * LUEUR_MAX_CASCADES);
        let probes = buffer(device, "se_render.lueur_probes", probe_count * 32, storage);
        let rays = buffer(
            device,
            "se_render.lueur_rays",
            probe_count * u64::from(LUEUR_MAX_RAYS) * 16,
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let work = buffer(
            device,
            "se_render.lueur_faces",
            u64::from(WORK_HEAD + MOST_FACES + 4 * MOST_LONELY) * 4,
            storage | wgpu::BufferUsages::COPY_SRC,
        );
        // Groupes en x copiés à chaque image, un seul en y et en z.
        let work_groups = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.lueur_face_groups"),
            contents: bytemuck::cast_slice(&[0u32, 1, 1, 0, 1, 1]),
            usage: wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_DST,
        });
        let [fx, fy, fz] = LUEUR_FIELD_DIMS;
        let (field, field_view) = make_texture(
            device,
            "se_render.lueur_field",
            (fx, fy * LUEUR_MAX_CASCADES, fz),
            wgpu::TextureDimension::D3,
            FIELD_FORMAT,
            // COPY_SRC : relu par les tests.
            wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let (emission, emission_view) = make_texture(
            device,
            "se_render.lueur_emission",
            (fx, fy * LUEUR_MAX_CASCADES, fz),
            wgpu::TextureDimension::D3,
            CACHE_FORMAT,
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let (cache, cache_view) = make_texture(
            device,
            "se_render.lueur_cache",
            // 6 faces de radiance puis 6 faces d'irradiance indirecte (lue par le PBR).
            (fx * 3, fy * LUEUR_MAX_CASCADES, fz * 4),
            wgpu::TextureDimension::D3,
            CACHE_FORMAT,
            wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let read = wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT;
        let write = wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC;
        let atlas = (ATLAS_SIZE.0, ATLAS_SIZE.1, 1);
        let d2 = wgpu::TextureDimension::D2;
        let (irr_a, irr_a_view) =
            make_texture(device, "se_render.lueur_irr", atlas, d2, ATLAS_FORMAT, read);
        let (irr_b, irr_b_view) = make_texture(
            device,
            "se_render.lueur_irr_next",
            atlas,
            d2,
            ATLAS_FORMAT,
            write,
        );
        let (vis_a, vis_a_view) =
            make_texture(device, "se_render.lueur_vis", atlas, d2, ATLAS_FORMAT, read);
        let (vis_b, vis_b_view) = make_texture(
            device,
            "se_render.lueur_vis_next",
            atlas,
            d2,
            ATLAS_FORMAT,
            write,
        );
        Self {
            params,
            keys,
            probes,
            rays,
            work,
            work_groups,
            field_view,
            emission_view,
            cache_view,
            irr_a,
            irr_a_view,
            irr_b,
            irr_b_view,
            vis_a,
            vis_a_view,
            vis_b,
            vis_b_view,
            _field: field,
            _emission: emission,
            _cache: cache,
        }
    }
}

/// Plus petite échelle d'une matrice (longueur minimale des axes) : distances sûres.
fn max_scale(m: &Mat4) -> f32 {
    m.x_axis
        .truncate()
        .length()
        .max(m.y_axis.truncate().length())
        .max(m.z_axis.truncate().length())
}

fn min_scale(m: &Mat4) -> f32 {
    m.x_axis
        .truncate()
        .length()
        .min(m.y_axis.truncate().length())
        .min(m.z_axis.truncate().length())
}

/// Vrai si le cache monde n'éclaire qu'un voxel sur quatre à cette image. `fast` : la scène vient de
/// changer ; `eased` : la qualité automatique cherche du temps ; `renewed` : tout est à refaire.
fn quarter_lit(fast: bool, eased: bool, renewed: bool) -> bool {
    !fast || (eased && !renewed)
}

impl LueurRenderer {
    /// Ne garde que le champ de distance : ni lumière, ni sondes.
    pub(crate) fn set_field_only(&mut self, on: bool) {
        // Les sondes qui reviennent sont trop vieilles.
        self.restart |= self.field_only && !on && self.layout.is_some();
        self.field_only = on;
    }

    /// Rebonds calculés par des rayons pour chaque pixel, à cette image et aux suivantes.
    pub(crate) fn set_pixel_bounce(&mut self, on: bool) {
        self.pixel_bounce = on;
    }

    pub fn new(gpu: &GpuContext, ray_query: bool) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.lueur"),
            source: wgpu::ShaderSource::Wgsl(compute_source(false).into()),
        });
        let software = Variant {
            light: pass(device, &module, "light", LIGHT_SLOTS),
            gather: pass(device, &module, "gather", LIGHT_SLOTS),
            trace: pass(device, &module, "trace", TRACE_SLOTS),
            light_still: std::sync::OnceLock::new(),
            module: module.clone(),
        };
        let hardware = ray_query.then(|| {
            let rt = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("se_render.lueur_rt"),
                source: wgpu::ShaderSource::Wgsl(compute_source(true).into()),
            });
            Variant {
                light: pass(device, &rt, "light", &with_tlas(LIGHT_SLOTS)),
                gather: pass(device, &rt, "gather", &with_tlas(LIGHT_SLOTS)),
                trace: pass(device, &rt, "trace", &with_tlas(TRACE_SLOTS)),
                light_still: std::sync::OnceLock::new(),
                module: rt,
            }
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("se_render.lueur_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let storage = wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
        let dummy_tex = |label, dim, format, size: (u32, u32, u32)| {
            make_texture(
                device,
                label,
                size,
                dim,
                format,
                wgpu::TextureUsages::TEXTURE_BINDING,
            )
        };
        let (t1, field) = dummy_tex(
            "se_render.lueur_dummy_field",
            wgpu::TextureDimension::D3,
            FIELD_FORMAT,
            (1, 1, 1),
        );
        let (t2, cache) = dummy_tex(
            "se_render.lueur_dummy_cache",
            wgpu::TextureDimension::D3,
            CACHE_FORMAT,
            (1, 1, 1),
        );
        let (t3, atlas) = dummy_tex(
            "se_render.lueur_dummy_atlas",
            wgpu::TextureDimension::D2,
            ATLAS_FORMAT,
            (1, 1, 1),
        );
        let dummies = Dummies {
            params: buffer(
                device,
                "se_render.lueur_dummy_params",
                std::mem::size_of::<LueurParams>() as u64,
                wgpu::BufferUsages::UNIFORM,
            ),
            probes: buffer(device, "se_render.lueur_dummy_probes", 32, storage),
            field,
            cache,
            atlas,
            _textures: vec![t1, t2, t3],
        };
        Self {
            fields: Vec::new(),
            maille_fields: BTreeMap::new(),
            fields_dirty: false,
            mesh_fields: buffer(device, "se_render.lueur_mesh_fields", 16, storage),
            mesh_fields_len: 16,
            splats: buffer(device, "se_render.lueur_splats", 256, storage),
            splats_len: 256,
            sampler,
            dummies,
            res: None,
            clear: pass(device, &module, "clear", CLEAR_SLOTS),
            splat: pass(device, &module, "splat", SPLAT_SLOTS),
            finalize: pass(device, &module, "finalize", FINALIZE_SLOTS),
            sort: pass(device, &module, "sort", SORT_SLOTS),
            relocate: pass(device, &module, "relocate", RELOCATE_SLOTS),
            blend: pass(device, &module, "blend", BLEND_SLOTS),
            software,
            hardware,
            layout: None,
            origin: DVec3::ZERO,
            restart: false,
            field_only: false,
            scene_hash: 0,
            placed: Placed::default(),
            pending: [DirtyBlocks::NONE; LUEUR_MAX_CASCADES as usize],
            maille_version: 0,
            ground: None,
            frame: 0,
            fast_time: 0.0,
            busy_time: 0.0,
            pixel_bounce: false,
            debug_view: match std::env::var("SE_LUEUR_DEBUG").as_deref() {
                Ok("1") => 16,
                Ok("2") => 32,
                _ => 0,
            },
            stats: LueurStats {
                tracing: "coupé",
                ..LueurStats::default()
            },
        }
    }

    /// Calcule le champ de distance d'un modèle qui vient d'être chargé (indice = `ModelId`).
    pub fn add_model(
        &mut self,
        model: u32,
        data: &super::model::ModelData,
        field: Option<MeshField>,
    ) {
        let index = model as usize;
        if self.fields.len() <= index {
            self.fields.resize_with(index + 1, || None);
        }
        let under_texture = data
            .materials
            .iter()
            .find(|m| m.base_color_texture.is_some())
            .map(|m| [m.base_color[0], m.base_color[1], m.base_color[2]]);
        self.fields[index] = field.map(|field| FieldSlot::new(field, under_texture));
        self.fields_dirty = true;
    }

    /// Oublie le champ d'un modèle dont la forme change à chaque image (tissu simulé).
    pub fn forget_model(&mut self, model: u32) {
        if let Some(field) = self.fields.get_mut(model as usize) {
            self.fields_dirty |= field.take().is_some();
        }
    }

    /// Phase 73 : champ de distance d'un modèle Maille (`None` : retiré).
    pub fn set_maille_field(&mut self, model: u32, field: Option<MeshField>) {
        match field {
            Some(field) => {
                self.maille_fields
                    .insert(model, FieldSlot::new(field, None));
            }
            None => {
                self.maille_fields.remove(&model);
            }
        }
        self.fields_dirty = true;
    }

    fn field_count(&self) -> u32 {
        (self.fields.iter().flatten().count() + self.maille_fields.len()) as u32
    }

    /// Champ de distance d'un modèle (diagnostic, tests).
    pub fn field(&self, model: u32) -> Option<&MeshField> {
        self.fields.get(model as usize)?.as_ref().map(|s| &s.field)
    }

    /// État après la dernière image.
    pub fn stats(&self) -> &LueurStats {
        &self.stats
    }

    /// Le RT matériel est-il possible pour Lueur ?
    pub fn hardware_available(&self) -> bool {
        self.hardware.is_some()
    }

    /// Mode de traçage choisi pour ces réglages : `true` = RT matériel.
    pub fn wants_hardware(&self, settings: &Lueur) -> bool {
        match settings.mode {
            LueurMode::Software => false,
            LueurMode::Auto | LueurMode::Hardware => self.hardware.is_some(),
        }
    }

    /// Liaisons pour le shader PBR.
    pub fn bindings(&self) -> LueurBindings<'_> {
        match &self.res {
            Some(r) => LueurBindings {
                params: &r.params,
                field: &r.field_view,
                cache: &r.cache_view,
                irr: &r.irr_a_view,
                vis: &r.vis_a_view,
                probes: &r.probes,
                sampler: &self.sampler,
            },
            None => LueurBindings {
                params: &self.dummies.params,
                field: &self.dummies.field,
                cache: &self.dummies.cache,
                irr: &self.dummies.atlas,
                vis: &self.dummies.atlas,
                probes: &self.dummies.probes,
                sampler: &self.sampler,
            },
        }
    }

    /// Lueur coupée : l'état le dit (les ressources restent pour une reprise rapide).
    pub fn disable(&mut self, queue: &wgpu::Queue, reason: &str) {
        if self.stats.active
            && let Some(res) = &self.res
        {
            // Le PBR lit les options dans l'emplacement 0 : « inactif ».
            queue.write_buffer(&res.params, 0, &[0u8; std::mem::size_of::<LueurParams>()]);
        }
        if !self.stats.active && self.stats.reason == reason {
            return;
        }
        self.stats = LueurStats {
            tracing: "coupé",
            reason: reason.to_owned(),
            fields: self.field_count(),
            rebuilds: self.stats.rebuilds,
            ..LueurStats::default()
        };
        self.layout = None;
    }

    /// Prépare et lance les passes de Lueur pour cette image. Renvoie `true` si les
    /// ressources viennent d'être créées (les groupes du PBR sont à refaire).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        // Phase 184 : relève à part l'assemblage du champ, puis la lumière et les sondes.
        (encoder, mut timer): (&mut wgpu::CommandEncoder, Option<&mut GpuTimer>),
        settings: &Lueur,
        eye: Vec3,
        light: &LueurLight,
        (instances, spheres): (&[&ModelInstance], &[crate::three::cull::Sphere]),
        // Phase 73 : occurrences Maille proches et version de l'ensemble.
        (maille, maille_version): (&[NearInstance], u64),
        timing: (f32, bool, bool, bool),
        // TLAS et matériaux de leurs objets.
        rays: Option<(SceneTlas<'_>, &wgpu::Buffer)>,
    ) -> bool {
        // Phase 97 : `spread` répartit les cascades lointaines sur plusieurs images.
        // Phase 184 : `eased`, la qualité automatique cherche du temps.
        let (dt, continuous, spread, eased) = timing;
        let device = &gpu.device;
        let created = self.res.is_none();
        if created {
            self.res = Some(Resources::new(device));
        }
        self.upload_fields(gpu);
        // Volumes provisoires (sol de l'image précédente) pour écarter les objets lointains ;
        // le sol est recalculé plus bas sur les objets gardés.
        let previous_ground = self.ground.and_then(|(_, _, g)| g);
        let layout = LueurLayout::around_ground(
            eye,
            settings.voxel_size,
            settings.cascades,
            previous_ground,
        );

        // Phase 91 : boîte couverte par les volumes (plus une marge) ; les instances hors
        // de cette boîte n'entrent dans aucun volume et sont écartées avant le hachage.
        let reach = layout.reach();
        // Instances assemblées : opaques, non animées, avec un champ.
        let mut scene_hash = 0u64;
        let mut included: Vec<Included<'_>> = Vec::new();
        let in_reach = |f: &MeshField, transform: &Mat4| {
            let half =
                Vec3::new(f.dims[0] as f32, f.dims[1] as f32, f.dims[2] as f32) * f.voxel * 0.5;
            let center = transform.transform_point3(f.origin + half);
            let radius = half.length() * max_scale(transform);
            let near = center.clamp(reach.0, reach.1);
            near.distance_squared(center) <= radius * radius
        };
        // Phase 105 : un bloc par fil ; l'empreinte ne dépend que des objets gardés, dans l'ordre.
        let fields = &self.fields;
        let near = par_chunks(instances, |part, start| {
            let mut near: Vec<Included<'_>> = Vec::new();
            for (k, instance) in part.iter().enumerate() {
                // Phase 91 : test rapide sur la sphère déjà calculée par le tri des vues.
                if let Some(s) = spheres.get(start + k)
                    && s.radius >= 0.0
                    && s.center.clamp(reach.0, reach.1).distance_squared(s.center)
                        > s.radius * s.radius
                {
                    continue;
                }
                if instance
                    .material
                    .as_ref()
                    .is_some_and(super::material::MaterialOverride::is_transparent)
                {
                    continue;
                }
                let Some(slot) = fields
                    .get(instance.model.0 as usize)
                    .and_then(Option::as_ref)
                else {
                    continue;
                };
                // Phase 121 : la lumière d'une lampe est calculée à part, sa surface ne cache rien.
                let over = instance.material.as_ref();
                if !instance.transform.is_finite() || over.is_some_and(|m| m.lamp) {
                    continue;
                }
                if !in_reach(&slot.field, &instance.transform) {
                    continue;
                }
                let t = instance.tint;
                let color = over.map_or([1.0; 4], |m| m.base_color);
                let emission = over.and_then(|m| m.emitted(t));
                // Un matériau posé sur l'objet remplace la couleur du modèle (et garde sa texture).
                let replaced = over.is_some_and(|m| !m.keep_model_color);
                let mut tint = [t[0] * color[0], t[1] * color[1], t[2] * color[2]];
                if let (true, Some(under)) = (replaced, slot.under_texture) {
                    tint = std::array::from_fn(|k| tint[k] / under[k].max(0.01));
                }
                let mut sig = Signature::default();
                sig.add(instance.model.0);
                sig.add_matrix(&instance.transform.to_cols_array_2d());
                sig.add(u32::from(replaced) | (u32::from(emission.is_some()) << 1));
                for v in t.iter().chain(&color).chain(emission.iter().flatten()) {
                    sig.add(v.to_bits());
                }
                near.push(Included {
                    transform: &instance.transform,
                    slot,
                    tint,
                    own_color: replaced && slot.under_texture.is_none(),
                    emission,
                    hash: sig.finish().max(1),
                });
            }
            near
        });
        for instance in near.into_iter().flatten() {
            scene_hash =
                (scene_hash.rotate_left(5) ^ instance.hash).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            included.push(instance);
        }
        // Phase 73 : modèles Maille. La version suffit à l'empreinte : la liste proche suit la
        // caméra, mais ce que contient chaque volume ne dépend que de sa position.
        let maille_changed =
            std::mem::replace(&mut self.maille_version, maille_version) != maille_version;
        scene_hash ^= maille_version.wrapping_mul(0xC4CE_B9FE_1A85_EC53);
        for instance in maille {
            if let Some(slot) = self.maille_fields.get(&instance.model)
                && in_reach(&slot.field, &instance.transform)
            {
                included.push(Included {
                    transform: &instance.transform,
                    slot,
                    tint: [1.0; 3],
                    own_color: false,
                    emission: None,
                    hash: 0,
                });
            }
        }
        let scene_changed = scene_hash != self.scene_hash || created;
        let ground = Self::ground_under(&mut self.ground, eye, scene_hash, &included);
        let layout =
            LueurLayout::around_ground(eye, settings.voxel_size, settings.cascades, ground);
        let restart = std::mem::take(&mut self.restart);
        let layout = layout.clone().counted_from(self.origin).unwrap_or(layout);
        // Ce qui a changé depuis l'image précédente : `None` = tout refaire.
        let changed = if scene_changed {
            // Une image isolée repart de zéro ; un champ de modèle remplacé remet l'empreinte à 0.
            let rebuild = created
                || !continuous
                || maille_changed
                || restart
                || self.scene_hash == 0
                || self.placed.truncated;
            self.placed.update(&included).filter(|_| !rebuild)
        } else {
            Some(Vec::new())
        };
        let moved: Vec<bool> = layout
            .cascades
            .iter()
            .enumerate()
            .map(|(c, cascade)| {
                self.layout
                    .as_ref()
                    .and_then(|l| l.cascades.get(c))
                    .is_none_or(|old| old.base != cascade.base || old.voxel != cascade.voxel)
            })
            .collect();
        let mut dirty = 0u32;
        let mut blocks = [DirtyBlocks::NONE; LUEUR_MAX_CASCADES as usize];
        for (c, cascade) in layout.cascades.iter().enumerate() {
            match &changed {
                Some(boxes) if !moved[c] => {
                    for &(lo, hi) in boxes {
                        let (a, b) = voxel_box(cascade, lo, hi);
                        if (b - a).min_element() > 0 && !too_small(c, cascade, lo, hi) {
                            blocks[c].mark(a, b);
                        }
                    }
                }
                _ => blocks[c] = DirtyBlocks::ALL,
            }
            if !blocks[c].is_empty() {
                dirty |= 1 << c;
            }
        }
        let partial_build = changed.is_some();
        self.scene_hash = scene_hash;

        // Après un changement de la scène (porte, volet, objet déplacé), la lumière converge
        // quatre fois plus vite pendant un moment : les rebonds multiples suivent.
        let step = dt.max(0.0);
        self.busy_time = if scene_changed {
            self.busy_time + step
        } else {
            (self.busy_time.min(BUSY_TIME) - 2.0 * step).max(0.0)
        };
        let whole = changed.is_none();
        if dirty != 0 && continuous && (whole || (scene_changed && self.busy_time < BUSY_TIME)) {
            self.fast_time = FAST_CONVERGENCE_TIME;
        }
        let mut response = settings.response.max(0.01);
        // En régime calme, le cache monde n'éclaire qu'un voxel sur quatre par image
        // (le plus gros coût de calcul) ; tout est recalculé après un changement, sauf si le temps
        // manque déjà : la lumière met alors quelques images de plus à suivre.
        let partial = continuous && quarter_lit(self.fast_time > 0.0, eased, whole || restart);
        if continuous && self.fast_time > 0.0 {
            response = (response * 0.25).max(0.02);
            self.fast_time -= dt.max(0.0);
        }
        // Phase 97 : période de mise à jour de chaque cascade (0 = sautée cette image).
        // Une cascade qui vient de glisser (nouvelles sondes) est toujours mise à jour.
        let periods = spread_periods(self.frame, spread && partial, &moved);
        // Une cascade lointaine attend son tour pour refaire ce que les objets mobiles y ont touché.
        for (c, block) in blocks.iter_mut().enumerate() {
            block.join(&std::mem::replace(&mut self.pending[c], DirtyBlocks::NONE));
            if periods[c] == 0 {
                self.pending[c] = std::mem::replace(block, DirtyBlocks::NONE);
            }
            if block.is_empty() {
                dirty &= !(1 << c);
            } else {
                dirty |= 1 << c;
            }
        }

        // Travaux d'assemblage des cascades à refaire.
        let mut raw: Vec<SplatRaw> = Vec::new();
        let mut total = 0u32;
        let mut splat_instances = 0u32;
        if dirty != 0 {
            if !partial_build {
                self.placed.truncated = false;
            }
            for object in &included {
                let Included {
                    transform,
                    slot,
                    tint,
                    own_color,
                    emission,
                    ..
                } = object;
                let f = &slot.field;
                let known = self.placed.objects.get(&object.hash);
                let (lo, hi) = known.map_or_else(|| object.world_box(), |(lo, hi, _)| (*lo, *hi));
                let mut matrices = None;
                let mut used = false;
                for (c, cascade) in layout.cascades.iter().enumerate() {
                    if dirty & (1 << c) == 0 || too_small(c, cascade, lo, hi) {
                        continue;
                    }
                    let (a, b) = voxel_box(cascade, lo, hi);
                    if (b - a).min_element() <= 0 {
                        continue;
                    }
                    let Some((a, b)) = blocks[c].within(a, b) else {
                        continue;
                    };
                    let box_size = b - a;
                    let count = (box_size.x * box_size.y * box_size.z) as u32;
                    if total.saturating_add(count) > MAX_SPLAT_VOXELS || raw.len() >= MAX_SPLATS {
                        self.placed.truncated = true;
                        continue;
                    }
                    let (to_field, from_field) = *matrices.get_or_insert_with(|| {
                        let to_field = Mat4::from_scale(Vec3::splat(1.0 / f.voxel))
                            * Mat4::from_translation(-f.origin)
                            * transform.inverse();
                        (to_field, to_field.inverse())
                    });
                    if !to_field.is_finite() {
                        break;
                    }
                    raw.push(SplatRaw {
                        inv: to_field.to_cols_array_2d(),
                        fwd: from_field.to_cols_array_2d(),
                        dims: [f.dims[0], f.dims[1], f.dims[2], slot.offset],
                        scale_tint: [
                            min_scale(transform) * f.voxel * if *own_color { -1.0 } else { 1.0 },
                            tint[0],
                            tint[1],
                            tint[2],
                        ],
                        box_min: [a.x, a.y, a.z, c as i32],
                        box_size: [box_size.x, box_size.y, box_size.z, total as i32],
                        emission: emission.unwrap_or([0.0; 3]),
                        emission_block: if emission.is_some() { 0 } else { slot.emission },
                    });
                    total += count;
                    used = true;
                }
                splat_instances += u32::from(used);
            }
            let bytes = (raw.len().max(1) * std::mem::size_of::<SplatRaw>()) as u64;
            if bytes > self.splats_len {
                self.splats_len = bytes.next_power_of_two();
                self.splats = buffer(
                    device,
                    "se_render.lueur_splats",
                    self.splats_len,
                    wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                );
            }
            if !raw.is_empty() {
                gpu.queue
                    .write_buffer(&self.splats, 0, bytemuck::cast_slice(&raw));
            }
        }

        // Mode de traçage.
        let hardware = self.wants_hardware(settings) && rays.is_some();
        let reason = match (settings.mode, self.hardware.is_some(), hardware) {
            (_, _, true) => "RT matériel : rayons dans la TLAS (triangles exacts)".to_owned(),
            (LueurMode::Software, _, _) => "logiciel forcé (mode « software »)".to_owned(),
            (_, false, _) => {
                "pas de RT matériel sur ce GPU : rayons dans le champ de distance".to_owned()
            }
            _ => "TLAS indisponible pour cette image : rayons dans le champ de distance".to_owned(),
        };

        // Paramètres : emplacement 0 (image + PBR) puis itérations d'une capture isolée.
        let iterations = if continuous {
            1
        } else {
            LUEUR_CAPTURE_ITERATIONS
        };
        let blend = if continuous {
            (1.0 - (-dt.max(0.0) / response).exp()).clamp(0.02, 1.0)
        } else {
            1.0
        };
        let workgroups = total.div_ceil(64);
        let wg_x = workgroups.clamp(1, 65535);
        let wg_y = workgroups.div_ceil(wg_x).max(1);
        let mut points = [[0.0f32; 4]; 16];
        let point_count = light.points.len().min(8);
        let mut lamp_rows = [[0.0f32; 4]; 56];
        for (i, lamp) in light.points.iter().take(8).enumerate() {
            points[i * 2] = lamp.position.extend(lamp.range).to_array();
            let shape = lamp.shape.map_or(0.0, |_| i as f32 + 1.0);
            points[i * 2 + 1] = lamp.color.extend(shape).to_array();
            if let Some((shape, profile)) = &lamp.shape {
                lamp_rows[i * 3..i * 3 + 3].copy_from_slice(shape);
                lamp_rows[24 + i * 4..28 + i * 4].copy_from_slice(profile);
            }
        }
        let mut cascades = [[0.0f32; 4]; 3];
        let mut bases = [[0i32; 4]; 3];
        for (c, cascade) in layout.cascades.iter().enumerate() {
            cascades[c] = cascade.origin.extend(cascade.voxel).to_array();
            bases[c] = cascade.base.extend(periods[c] as i32).to_array();
        }
        let updated = periods
            .iter()
            .take(layout.cascades.len())
            .filter(|p| **p > 0)
            .count() as u32;
        let mut flags = u32::from(!self.field_only);
        if settings.reflections {
            flags |= 2;
        }
        if hardware {
            flags |= 4;
        }
        if partial {
            flags |= 64;
        }
        if restart {
            flags |= 8;
        }
        if self.pixel_bounce {
            flags |= 128;
        }
        flags |= self.debug_view;
        let base_params = LueurParams {
            cascades,
            bases,
            sun_dir: light
                .sun_dir
                .normalize_or(Vec3::NEG_Y)
                .extend(f32::from(u8::from(light.sun_on)))
                .to_array(),
            sun_color: light.sun_color.extend(1.0).to_array(),
            sky: light.sky.extend(1.0).to_array(),
            ground: (light.sky * 0.3).extend(1.0).to_array(),
            settings: [
                layout.cascades.len() as f32,
                settings.rays_per_probe as f32,
                blend,
                settings.intensity,
            ],
            misc: [THICKEN, HIT, MARGIN, MAX_STEPS],
            frame: [self.frame, flags, point_count as u32, dirty],
            jobs: [raw.len() as u32, total, wg_x, 0],
            points,
            lamp_rows,
            dirty_blocks: blocks.map(|b| bytemuck::cast(b.0)),
        };
        let mut slots = vec![0u8; (PARAM_STRIDE * u64::from(iterations)) as usize];
        for k in 0..iterations {
            let mut p = base_params;
            // Capture isolée : mêmes rayons à chaque fois (captures identiques, undo exact).
            p.frame[0] = if continuous {
                self.frame.wrapping_add(k)
            } else {
                k
            };
            if !continuous {
                // Première moitié : les rebonds se propagent (un de plus par itération) ;
                // seconde moitié : moyenne des rayons tournés (moins de bruit).
                let warm = iterations / 2;
                p.settings[2] = if k < warm {
                    1.0
                } else {
                    1.0 / ((k - warm) as f32 + 1.0)
                };
                if k == 0 {
                    p.frame[1] |= 8;
                }
            }
            let at = (u64::from(k) * PARAM_STRIDE) as usize;
            let bytes = bytemuck::bytes_of(&p);
            slots[at..at + bytes.len()].copy_from_slice(bytes);
        }
        let Some(res) = self.res.as_ref() else {
            return created;
        };
        gpu.queue.write_buffer(&res.params, 0, &slots);

        let variant = match (&self.hardware, hardware) {
            (Some(v), true) => v,
            _ => &self.software,
        };
        let bind = |slots: &[Slot], layout: &wgpu::BindGroupLayout| {
            let entries: Vec<wgpu::BindGroupEntry<'_>> = slots
                .iter()
                .filter_map(|s| {
                    let resource = match s {
                        Slot::Params => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &res.params,
                            offset: 0,
                            size: wgpu::BufferSize::new(std::mem::size_of::<LueurParams>() as u64),
                        }),
                        Slot::Keys => res.keys.as_entire_binding(),
                        Slot::MeshFields => self.mesh_fields.as_entire_binding(),
                        Slot::Splats => self.splats.as_entire_binding(),
                        Slot::FieldOut | Slot::Field => {
                            wgpu::BindingResource::TextureView(&res.field_view)
                        }
                        Slot::EmissionOut | Slot::Emission => {
                            wgpu::BindingResource::TextureView(&res.emission_view)
                        }
                        Slot::Sampler => wgpu::BindingResource::Sampler(&self.sampler),
                        Slot::Irr => wgpu::BindingResource::TextureView(&res.irr_a_view),
                        Slot::Vis => wgpu::BindingResource::TextureView(&res.vis_a_view),
                        Slot::Probes | Slot::ProbesRw => res.probes.as_entire_binding(),
                        Slot::CacheOut | Slot::Cache => {
                            wgpu::BindingResource::TextureView(&res.cache_view)
                        }
                        Slot::RaysRw | Slot::RaysRo => res.rays.as_entire_binding(),
                        Slot::IrrOut => wgpu::BindingResource::TextureView(&res.irr_b_view),
                        Slot::VisOut => wgpu::BindingResource::TextureView(&res.vis_b_view),
                        Slot::Tlas => wgpu::BindingResource::AccelerationStructure(rays?.0.still),
                        Slot::TlasMoving => {
                            wgpu::BindingResource::AccelerationStructure(rays?.0.moving)
                        }
                        Slot::Work => res.work.as_entire_binding(),
                        Slot::HitMaterials => rays?.1.as_entire_binding(),
                    };
                    Some(wgpu::BindGroupEntry {
                        binding: s.binding(),
                        resource,
                    })
                })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.lueur_group"),
                layout,
                entries: &entries,
            })
        };
        let light_slots = if hardware {
            with_tlas(LIGHT_SLOTS)
        } else {
            LIGHT_SLOTS.to_vec()
        };
        let trace_slots = if hardware {
            with_tlas(TRACE_SLOTS)
        } else {
            TRACE_SLOTS.to_vec()
        };
        let probe_count = PROBES_PER_CASCADE * layout.cascades.len() as u32;

        if !continuous {
            // Capture isolée : on repart de zéro (rendu déterministe).
            for view in [&res.irr_a_view, &res.vis_a_view] {
                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("se_render.lueur_reset"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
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
            }
        }
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.lueur_scene"),
                timestamp_writes: None,
            });
            if dirty != 0 {
                let g = bind(CLEAR_SLOTS, &self.clear.0);
                cpass.set_pipeline(&self.clear.1);
                cpass.set_bind_group(0, &g, &[0]);
                cpass.dispatch_workgroups(
                    (VOXELS_PER_CASCADE * LUEUR_MAX_CASCADES).div_ceil(64),
                    1,
                    1,
                );
                if total > 0 {
                    let g = bind(SPLAT_SLOTS, &self.splat.0);
                    cpass.set_pipeline(&self.splat.1);
                    cpass.set_bind_group(0, &g, &[0]);
                    cpass.dispatch_workgroups(wg_x, wg_y, 1);
                }
                let g = bind(FINALIZE_SLOTS, &self.finalize.0);
                cpass.set_pipeline(&self.finalize.1);
                cpass.set_bind_group(0, &g, &[0]);
                cpass.dispatch_workgroups(
                    LUEUR_FIELD_DIMS[0] / 4,
                    LUEUR_FIELD_DIMS[1] * LUEUR_MAX_CASCADES / 4,
                    LUEUR_FIELD_DIMS[2] / 4,
                );
            }
        }
        if let Some(timer) = timer.as_mut() {
            timer.mark(encoder, "Lueur : assemblage");
        }
        let sort_group = bind(SORT_SLOTS, &self.sort.0);
        let light_group = bind(&light_slots, &variant.light.0);
        let gather_group = bind(&light_slots, &variant.gather.0);
        let relocate_group = bind(RELOCATE_SLOTS, &self.relocate.0);
        let trace_group = bind(&trace_slots, &variant.trace.0);
        let blend_group = bind(BLEND_SLOTS, &self.blend.0);
        let blocks_x = LUEUR_FIELD_DIMS[0] / 4;
        let blocks_y = LUEUR_FIELD_DIMS[1] * layout.cascades.len() as u32 / 4;
        let blocks_z = LUEUR_FIELD_DIMS[2] / 4;
        // Image isolée : toujours le même ordre, pour des captures identiques.
        let still = (!continuous).then(|| {
            let (layout, pipeline) = variant
                .light_still
                .get_or_init(|| pass(&gpu.device, &variant.module, "light_still", &light_slots));
            (pipeline, bind(&light_slots, layout))
        });
        let lit = if self.field_only { 0 } else { iterations };
        for k in 0..lit {
            let offset = (u64::from(k) * PARAM_STRIDE) as u32;
            let begin = |encoder: &mut wgpu::CommandEncoder, label| {
                encoder
                    .begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some(label),
                        timestamp_writes: None,
                    })
                    .forget_lifetime()
            };
            if let Some((pipeline, group)) = &still {
                let mut cpass = begin(encoder, "se_render.lueur_light");
                cpass.set_pipeline(pipeline);
                cpass.set_bind_group(0, group, &[offset]);
                cpass.dispatch_workgroups(blocks_x, blocks_y, blocks_z);
            } else {
                // Seules les faces qui portent une surface sont éclairées, un fil chacune.
                encoder.clear_buffer(&res.work, 0, Some(u64::from(WORK_HEAD) * 4));
                {
                    let mut cpass = begin(encoder, "se_render.lueur_sort");
                    cpass.set_pipeline(&self.sort.1);
                    cpass.set_bind_group(0, &sort_group, &[offset]);
                    cpass.dispatch_workgroups(blocks_x, blocks_y, blocks_z);
                }
                if let Some(timer) = timer.as_mut() {
                    timer.mark(encoder, "Lueur : tri des faces");
                }
                encoder.copy_buffer_to_buffer(&res.work, 0, &res.work_groups, 0, 4);
                {
                    let mut cpass = begin(encoder, "se_render.lueur_light");
                    cpass.set_pipeline(&variant.light.1);
                    cpass.set_bind_group(0, &light_group, &[offset]);
                    cpass.dispatch_workgroups_indirect(&res.work_groups, 0);
                }
                if let Some(timer) = timer.as_mut() {
                    timer.mark(encoder, "Lueur : lumière des surfaces");
                }
                encoder.copy_buffer_to_buffer(&res.work, 8, &res.work_groups, 12, 4);
                {
                    let mut cpass = begin(encoder, "se_render.lueur_gather");
                    cpass.set_pipeline(&variant.gather.1);
                    cpass.set_bind_group(0, &gather_group, &[offset]);
                    cpass.dispatch_workgroups_indirect(&res.work_groups, 12);
                }
                if let Some(timer) = timer.as_mut() {
                    timer.mark(encoder, "Lueur : faces sans sonde");
                }
            }
            {
                let mut cpass = begin(encoder, "se_render.lueur_trace");
                cpass.set_pipeline(&self.relocate.1);
                cpass.set_bind_group(0, &relocate_group, &[offset]);
                cpass.dispatch_workgroups(probe_count.div_ceil(64), 1, 1);
                cpass.set_pipeline(&variant.trace.1);
                cpass.set_bind_group(0, &trace_group, &[offset]);
                let rays = probe_count * settings.rays_per_probe;
                cpass.dispatch_workgroups(rays.div_ceil(64), 1, 1);
            }
            if let Some(timer) = timer.as_mut().filter(|_| continuous) {
                timer.mark(encoder, "Lueur : rayons des sondes");
            }
            {
                let mut cpass = begin(encoder, "se_render.lueur_blend");
                cpass.set_pipeline(&self.blend.1);
                cpass.set_bind_group(0, &blend_group, &[offset]);
                cpass.dispatch_workgroups(probe_count, 1, 1);
            }
            let size = wgpu::Extent3d {
                width: ATLAS_SIZE.0,
                height: ATLAS_SIZE.1,
                depth_or_array_layers: 1,
            };
            encoder.copy_texture_to_texture(
                res.irr_b.as_image_copy(),
                res.irr_a.as_image_copy(),
                size,
            );
            encoder.copy_texture_to_texture(
                res.vis_b.as_image_copy(),
                res.vis_a.as_image_copy(),
                size,
            );
        }
        self.frame = self.frame.wrapping_add(iterations);
        let rebuilt = dirty != 0;
        let previous = std::mem::take(&mut self.stats);
        self.stats = LueurStats {
            active: true,
            tracing: if hardware { "matériel" } else { "logiciel" },
            reason,
            cascades: layout
                .cascades
                .iter()
                .map(|c| (c.origin, c.voxel))
                .collect(),
            probes: PROBES_PER_CASCADE * updated,
            rays_per_frame: PROBES_PER_CASCADE * updated * settings.rays_per_probe * iterations,
            cascades_updated: updated,
            fields: self.field_count(),
            instances: if rebuilt && !partial_build {
                splat_instances
            } else {
                previous.instances
            },
            splat_voxels: if rebuilt {
                total
            } else {
                previous.splat_voxels
            },
            rebuilds: previous.rebuilds + u64::from(rebuilt),
            rebuilt_last_frame: rebuilt,
            blend,
            iterations,
        };
        self.layout = Some(layout);
        created
    }

    /// Diagnostic : rayons (radiance, distance) de la sonde de la cascade 0 la plus proche
    /// de `p`, lus sur le GPU (lent : attend le GPU).
    pub fn debug_rays(&self, gpu: &GpuContext, p: Vec3) -> Vec<[f32; 4]> {
        let (Some(res), Some(layout)) = (&self.res, &self.layout) else {
            return Vec::new();
        };
        let c = layout.cascades[0];
        let i = ((p - c.origin) / c.spacing()).floor().as_ivec3();
        let g = c.base + i;
        let m = |a: i32, n: u32| a.rem_euclid(n as i32) as u32;
        let slot = m(g.x, LUEUR_PROBE_DIMS[0])
            + LUEUR_PROBE_DIMS[0]
                * (m(g.y, LUEUR_PROBE_DIMS[1]) + LUEUR_PROBE_DIMS[1] * m(g.z, LUEUR_PROBE_DIMS[2]));
        let size = u64::from(LUEUR_MAX_RAYS) * 16;
        // Tuile de visibilité (8×8 texels f16 × 4) de la sonde, à la suite des rayons.
        let tile_x = slot % (LUEUR_PROBE_DIMS[0] * LUEUR_PROBE_DIMS[1]);
        let tile_y = slot / (LUEUR_PROBE_DIMS[0] * LUEUR_PROBE_DIMS[1]);
        let vis = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.lueur_debug_vis"),
            size: 256 * 8,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.lueur_debug"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        encoder.copy_buffer_to_buffer(&res.rays, u64::from(slot) * size, &read, 0, size);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &res.vis_a,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: tile_x * TILE,
                    y: tile_y * TILE,
                    z: 0,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &vis,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(256),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: TILE,
                height: TILE,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        vis.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = gpu.wait_idle();
        let Ok(data) = read.slice(..).get_mapped_range() else {
            return Vec::new();
        };
        let mut out: Vec<[f32; 4]> = data
            .as_chunks::<16>()
            .0
            .iter()
            .map(|c| bytemuck::pod_read_unaligned::<[f32; 4]>(c))
            .collect();
        if let Ok(v) = vis.slice(..).get_mapped_range() {
            for row in 0..TILE as usize {
                for col in 0..TILE as usize {
                    let at = row * 256 + col * 8;
                    let h = |i: usize| {
                        half_to_f32(u16::from_le_bytes([v[at + i * 2], v[at + i * 2 + 1]]))
                    };
                    out.push([h(0), h(1), col as f32, row as f32]);
                }
            }
        }
        out
    }

    /// Phase 113 : positions désormais mesurées depuis `origin`.
    pub fn set_origin(&mut self, origin: DVec3) {
        let whole = |layout: &LueurLayout| {
            [self.origin, origin]
                .iter()
                .all(|o| layout.clone().counted_from(*o).is_some())
        };
        self.restart |= self.layout.as_ref().is_some_and(|l| !whole(l));
        if self.origin != origin {
            // Les boîtes retenues sont mesurées depuis l'ancien point : champ à refaire.
            self.scene_hash = 0;
        }
        self.origin = origin;
    }

    /// Phase 105 : oublie les images précédentes (image isolée : volumes, champ et sondes
    /// refaits de zéro).
    pub fn forget(&mut self) {
        self.layout = None;
        self.ground = None;
        self.frame = 0;
        self.fast_time = 0.0;
        self.busy_time = 0.0;
    }

    /// Bas de ce qui est sous l'œil (boîtes des instances qui couvrent sa position en x, z),
    /// recalculé quand la scène change ou que l'œil change de case de 4 m.
    fn ground_under(
        cache: &mut Option<(u64, IVec2, Option<f32>)>,
        eye: Vec3,
        scene_hash: u64,
        included: &[Included<'_>],
    ) -> Option<f32> {
        let cell = IVec2::new((eye.x / 4.0).floor() as i32, (eye.z / 4.0).floor() as i32);
        if let Some((hash, c, ground)) = *cache
            && hash == scene_hash
            && c == cell
        {
            return ground;
        }
        let mut ground: Option<f32> = None;
        for object in included {
            let (lo, hi) = object.world_box();
            if lo.y < eye.y && lo.x <= eye.x && eye.x <= hi.x && lo.z <= eye.z && eye.z <= hi.z {
                ground = Some(ground.map_or(lo.y, |g: f32| g.min(lo.y)));
            }
        }
        *cache = Some((scene_hash, cell, ground));
        ground
    }

    /// Envoie les champs des modèles au GPU (après un chargement).
    fn upload_fields(&mut self, gpu: &GpuContext) {
        if !self.fields_dirty {
            return;
        }
        self.fields_dirty = false;
        let limits = gpu.device.limits();
        let room = limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size);
        let slots = self.fields.iter_mut().flatten();
        let mut all: Vec<_> = (slots.chain(self.maille_fields.values_mut()))
            .map(|slot| &mut slot.field)
            .collect();
        field::fit(&mut all, (room / 4) as usize);
        let mut words: Vec<u32> = Vec::new();
        let slots = self.fields.iter_mut().flatten();
        for slot in slots.chain(self.maille_fields.values_mut()) {
            slot.offset = words.len() as u32;
            words.extend_from_slice(&slot.field.data);
            slot.emission = 0;
            if !slot.field.emission.is_empty() {
                slot.emission = words.len() as u32;
                words.extend_from_slice(&slot.field.emission);
            }
        }
        if words.is_empty() {
            words.push(0);
        }
        let bytes = (words.len() * 4) as u64;
        if bytes > self.mesh_fields_len {
            self.mesh_fields_len = bytes.next_power_of_two().min(room);
            self.mesh_fields = buffer(
                &gpu.device,
                "se_render.lueur_mesh_fields",
                self.mesh_fields_len,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            );
        }
        gpu.queue
            .write_buffer(&self.mesh_fields, 0, bytemuck::cast_slice(&words));
        // Les décalages ont pu changer : tout le champ de la scène est à refaire.
        self.scene_hash = 0;
    }
}

/// Demi-flottant IEEE → f32 (diagnostic).
pub(crate) fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = i32::from((h >> 10) & 0x1F);
    let mant = f32::from(h & 0x3FF);
    sign * match exp {
        0 => mant * 2f32.powi(-24),
        31 => f32::INFINITY,
        e => (1.0 + mant / 1024.0) * 2f32.powi(e - 15),
    }
}

/// Boîte monde (alignée sur les axes) d'une boîte locale transformée.
fn world_box(m: &Mat4, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    for i in 0..8 {
        let p = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let w = m.transform_point3(p);
        min = min.min(w);
        max = max.max(w);
    }
    (min, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Champ assemblé (toutes les cascades), tel que les rayons le lisent.
    fn read_field(gpu: &GpuContext, lueur: &LueurRenderer) -> Vec<u8> {
        let (x, y, z) = (
            LUEUR_FIELD_DIMS[0],
            LUEUR_FIELD_DIMS[1] * LUEUR_MAX_CASCADES,
            LUEUR_FIELD_DIMS[2],
        );
        let read = buffer(
            &gpu.device,
            "test",
            u64::from(x * y * z * 8),
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            lueur.res.as_ref().unwrap()._field.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &read,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(x * 8),
                    rows_per_image: Some(y),
                },
            },
            wgpu::Extent3d {
                width: x,
                height: y,
                depth_or_array_layers: z,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        read.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        gpu.wait_idle().unwrap();
        read.slice(..).get_mapped_range().unwrap().to_vec()
    }

    /// Un changement coûte quatre fois plus de lumière, sauf quand le temps manque déjà ; une scène
    /// neuve la calcule toujours en entier.
    #[test]
    fn a_change_costs_no_more_light_when_time_is_short() {
        assert!(quarter_lit(false, false, false));
        assert!(!quarter_lit(true, false, false));
        assert!(quarter_lit(true, true, false));
        assert!(!quarter_lit(true, true, true));
    }

    /// Objets déplacés, tournés, ajoutés et retirés : le champ mis à jour par parties est au
    /// bit près celui qu'on obtient en refaisant tout.
    #[test]
    fn partial_updates_give_the_same_field_as_a_full_build() {
        let Ok(gpu) = GpuContext::new_headless() else {
            eprintln!("pas de GPU : test ignoré");
            return;
        };
        let new = || {
            let mut lueur = LueurRenderer::new(&gpu, false);
            let cube = crate::ModelData::cube(1.0, [0.8, 0.2, 0.1, 1.0]);
            lueur.add_model(0, &cube, MeshField::from_model(&cube));
            lueur
        };
        let settings = Lueur {
            enabled: true,
            mode: LueurMode::Software,
            cascades: 3,
            ..Lueur::default()
        };
        let light = LueurLight {
            sun_dir: Vec3::NEG_Y,
            sun_color: Vec3::ONE,
            sun_on: true,
            sky: Vec3::ONE,
            points: Vec::new(),
        };
        let draw = |lueur: &mut LueurRenderer, eye: Vec3, objects: &[Mat4]| {
            let instances: Vec<ModelInstance> = objects
                .iter()
                .map(|t| ModelInstance::new(crate::ModelId(0), *t))
                .collect();
            let refs: Vec<&ModelInstance> = instances.iter().collect();
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            lueur.prepare(
                &gpu,
                (&mut encoder, None),
                &settings,
                eye,
                &light,
                (&refs, &[]),
                (&[], 0),
                (1.0 / 60.0, true, false, false),
                None,
            );
            gpu.queue.submit([encoder.finish()]);
            lueur.stats().splat_voxels
        };
        // Des cubes qui se touchent : effacer l'un doit rendre la place à ses voisins.
        let mut objects: Vec<Mat4> = (0..25)
            .map(|i| Mat4::from_translation(Vec3::new((i % 5) as f32, 0.0, (i / 5) as f32)))
            .collect();
        objects.push(Mat4::from_scale_rotation_translation(
            Vec3::new(9.0, 0.5, 2.0),
            glam::Quat::from_rotation_y(0.4),
            Vec3::new(1.0, -1.0, 1.0),
        ));
        let (mut kept, mut eye) = (new(), Vec3::new(2.0, 2.0, 2.0));
        let full = draw(&mut kept, eye, &objects);
        for step in 0..6 {
            match step {
                0 => objects[7] = Mat4::from_translation(Vec3::new(2.3, 1.2, 1.1)),
                1 => objects[7] = Mat4::from_rotation_z(0.7) * objects[7],
                2 => drop(objects.remove(12)),
                3 => objects.push(Mat4::from_translation(Vec3::new(-3.0, 0.5, 4.0))),
                // La caméra avance en même temps : la cascade fine glisse.
                4 => {
                    eye.x += 3.0;
                    objects[3] = Mat4::from_translation(Vec3::new(3.0, 0.4, 0.0));
                }
                _ => objects[25] = Mat4::from_translation(Vec3::new(40.0, 0.0, 0.0)),
            }
            let voxels = draw(&mut kept, eye, &objects);
            println!("étape {step} : {voxels} voxels au lieu de {full}");
            assert!(
                step >= 4 || voxels * 5 < full * 3,
                "étape {step} : {voxels} / {full}"
            );
            let mut fresh = new();
            draw(&mut fresh, eye, &objects);
            let (a, b) = (read_field(&gpu, &kept), read_field(&gpu, &fresh));
            let differing = a.iter().zip(&b).filter(|(x, y)| x != y).count();
            assert_eq!(differing, 0, "étape {step} : champ différent");
        }
        // Une rue : des objets qui bougent aux quatre coins, tout le reste immobile. Seuls les
        // alentours de ceux qui bougent sont refaits, pas tout ce qu'il y a entre eux.
        let mut street: Vec<Mat4> = (0..625)
            .map(|i| {
                let at = Vec3::new((i % 25) as f32 - 12.0, 0.0, (i / 25) as f32 - 12.0);
                Mat4::from_translation(at * 1.2)
            })
            .collect();
        let (mut kept, eye) = (new(), Vec3::new(0.0, 2.0, 0.0));
        let full = draw(&mut kept, eye, &street);
        for corner in [0, 24, 600, 624] {
            street[corner].w_axis.y += 0.4;
        }
        let voxels = draw(&mut kept, eye, &street);
        println!("rue : {voxels} voxels au lieu de {full}");
        assert!(voxels * 5 < full, "rue : {voxels} / {full}");
        let mut fresh = new();
        draw(&mut fresh, eye, &street);
        assert!(read_field(&gpu, &kept) == read_field(&gpu, &fresh));
    }

    #[test]
    fn params_match_wgsl_layout() {
        assert_eq!(std::mem::size_of::<LueurParams>(), 2144);
        assert!(std::mem::size_of::<LueurParams>() as u64 <= PARAM_STRIDE);
        assert_eq!(std::mem::size_of::<SplatRaw>(), 208);
        assert_eq!(ATLAS_SIZE, (1024, 384));
    }

    #[test]
    fn spread_staggers_far_cascades() {
        let calm = [false; 3];
        // Sans répartition : tout à chaque image.
        assert_eq!(spread_periods(7, false, &calm), [1, 1, 1]);
        // Avec : cascade 0 toujours, 1 aux images impaires, 2 aux images ≡ 2 mod 4.
        let plan: Vec<_> = (0..8).map(|f| spread_periods(f, true, &calm)).collect();
        assert_eq!(plan[0], [1, 0, 0]);
        assert_eq!(plan[1], [1, 2, 0]);
        assert_eq!(plan[2], [1, 0, 4]);
        assert_eq!(plan[3], [1, 2, 0]);
        // Jamais plus de deux cascades par image : le coût reste régulier.
        for p in &plan {
            assert!(p.iter().filter(|x| **x > 0).count() <= 2);
        }
        // Chaque cascade est mise à jour en moyenne une fois par période.
        for c in 0..3 {
            let updates = plan.iter().filter(|p| p[c] > 0).count();
            assert_eq!(updates, 8 >> c);
        }
        // Une cascade qui glisse est mise à jour tout de suite (nouvelles sondes).
        assert_eq!(spread_periods(0, true, &[false, true, true]), [1, 2, 4]);
        // Cascade absente de la liste (première image) : mise à jour.
        assert_eq!(spread_periods(0, true, &[]), [1, 2, 4]);
    }

    #[test]
    fn layout_is_nested_and_snapped_to_probes() {
        let eye = Vec3::new(3.3, 1.7, -12.9);
        let layout = LueurLayout::around(eye, 0.25, 3);
        assert_eq!(layout.cascades.len(), 3);
        for (i, c) in layout.cascades.iter().enumerate() {
            assert!(c.contains(eye), "cascade {i} ne contient pas l'œil");
            let snapped = c.origin / c.spacing();
            assert!((snapped - snapped.round()).abs().max_element() < 1e-4);
            assert_eq!(c.base, snapped.round().as_ivec3());
            if i > 0 {
                assert!((c.voxel / layout.cascades[i - 1].voxel - 4.0).abs() < 1e-5);
            }
        }
        // Un petit pas de caméra (moins d'une sonde) ne déplace pas les volumes.
        let moved = LueurLayout::around(eye + Vec3::new(0.1, 0.0, 0.0), 0.25, 3);
        assert_eq!(moved, layout);
        // Bornes : 1 à 3 volumes.
        assert_eq!(LueurLayout::around(eye, 0.25, 9).cascades.len(), 3);
        assert_eq!(LueurLayout::around(eye, 0.25, 0).cascades.len(), 1);
    }

    #[test]
    fn high_camera_keeps_the_ground_in_the_fine_volume() {
        let eye = Vec3::new(2.2, 6.0, -60.0);
        // Sans sol : le volume fin (8 m de haut) s'arrête 3,2 m sous l'œil.
        let plain = LueurLayout::around(eye, 0.25, 2);
        assert!(!plain.cascades[0].contains(Vec3::new(2.2, 0.0, -60.0)));
        let layout = LueurLayout::around_ground(eye, 0.25, 2, Some(-0.2));
        for (i, c) in layout.cascades.iter().enumerate() {
            assert!(c.contains(eye), "cascade {i} ne contient pas l'œil");
            assert!(
                c.contains(Vec3::new(2.2, 0.0, -60.0)),
                "cascade {i} sans le sol"
            );
            let snapped = c.origin / c.spacing();
            assert!((snapped - snapped.round()).abs().max_element() < 1e-4);
        }
        // Caméra au sol : rien ne change.
        let walker = Vec3::new(2.2, 1.7, -60.0);
        assert_eq!(
            LueurLayout::around_ground(walker, 0.25, 3, Some(-0.2)),
            LueurLayout::around(walker, 0.25, 3)
        );
        // Sol très bas (vue aérienne) : le volume descend au plus, l'œil reste dedans.
        let high = Vec3::new(0.0, 40.0, 0.0);
        for c in LueurLayout::around_ground(high, 0.25, 3, Some(0.0)).cascades {
            assert!(c.contains(high));
        }
    }

    #[test]
    fn world_box_of_rotated_unit_box() {
        let m = Mat4::from_rotation_y(std::f32::consts::FRAC_PI_4);
        let (lo, hi) = world_box(&m, Vec3::splat(-0.5), Vec3::splat(0.5));
        let half = 0.5 * std::f32::consts::SQRT_2;
        assert!((hi.x - half).abs() < 1e-5 && (lo.x + half).abs() < 1e-5);
        assert!((hi.y - 0.5).abs() < 1e-5);
    }

    fn validate(source: &str) {
        let module = naga::front::wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
    }

    #[test]
    fn wgsl_sources_validate() {
        validate(&compute_source(false));
        validate(&compute_source(true));
        validate(&super::super::renderer::pbr_source(None, false));
        validate(&super::super::renderer::pbr_source(None, true));
        for (name, value) in [
            ("WORK_HEAD", WORK_HEAD),
            ("MOST_FACES", MOST_FACES),
            ("MOST_LONELY", MOST_LONELY),
        ] {
            assert!(compute_source(false).contains(&format!("const {name}: u32 = {value}u;")));
        }
        assert!(pbr_block().contains("@binding(19)"));
    }
}
