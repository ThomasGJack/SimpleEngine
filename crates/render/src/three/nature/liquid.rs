//! Phase 153 : rendu des liquides réels (étendues et cuves). Voir `liquid.wgsl`.

use crate::three::pipelines::RenderPipeline;
use std::collections::HashMap;
use std::sync::Arc;

use glam::{DVec2, DVec3, Mat4, Vec2, Vec3, Vec4};
use wgpu::util::DeviceExt;

use super::sea::{SPOT_FORMAT, SeaEye, SeaRenderer};
use super::{DEPTH_FORMAT, FlowMesh, FlowVertex, WaterSurface, depth_state, source};
use crate::GpuContext;
use crate::three::caustics::CausticPlan;
use crate::three::clouds::living_source;
use crate::three::cull::{Frustum, Side};
use crate::three::heat_glow;
use crate::three::lights_gpu::EnvCube;
use crate::three::pipelines::{Job, Later};
use crate::three::post::{
    Area, HDR_FORMAT, INDIRECT_FORMAT, NORMAL_FORMAT, SPECULAR_FORMAT, SceneWrite, scene_targets,
};
use crate::three::vault::Mirror;
use crate::three::vault::SkyMirror;

/// Carreaux par côté de la grille d'une étendue agitée ; deux triangles suffisent à un miroir.
const WATER_GRID: u32 = 160;
/// Couches affichées dans une cuve.
pub const MAX_TANK_LAYERS: usize = 8;
/// Entrées d'une ligne de table.
const LUT_SIZE: usize = 64;
/// Lignes de table par liquide.
const ROWS: usize = 3;
/// Épaisseur optique au-delà de laquelle rien ne passe.
const OPAQUE: f32 = 60.0;

/// Sillages dessinés par étendue : les plus proches de la caméra.
pub const MAX_WAKES: usize = 8;
const FLOW_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: std::mem::size_of::<FlowVertex>() as u64,
    step_mode: wgpu::VertexStepMode::Vertex,
    attributes: &wgpu::vertex_attr_array![
        0 => Float32x3, 1 => Float32x2, 2 => Float32x2, 3 => Float32x4
    ],
};

/// Écart à un liquide (m) au-delà duquel la caméra n'en voit plus l'envers.
const OUTSIDE: f32 = 0.2;

/// Part de la surface d'une lave où la croûte vient de se fendre.
const TORN: f32 = 0.08;

type Row = [[f32; 4]; LUT_SIZE];

/// Hauteurs du sillage d'une coque, sans unité, pour des coques de plus en plus courtes face à
/// leur vague. Une moitié suffit : l'autre est son miroir.
#[derive(Debug, Clone)]
pub struct WakeTable {
    /// Colonnes (vers l'arrière), lignes (de côté), couches.
    pub size: [u32; 3],
    /// Étendue de la première couche, en unités de `V² / g`.
    pub extent: Vec2,
    /// La couche `l` couvre `min(1, zoom / 2^l)` de cette étendue.
    pub zoom: f32,
    /// Hauteurs, colonne après colonne, ligne après ligne, couche après couche.
    pub heights: Arc<[f32]>,
}

impl PartialEq for WakeTable {
    fn eq(&self, other: &Self) -> bool {
        self.size == other.size
            && self.extent == other.extent
            && self.zoom == other.zoom
            && Arc::ptr_eq(&self.heights, &other.heights)
    }
}

/// Sillage d'un bateau, dessiné sur l'eau en pentes et en écume.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WakeTrail {
    /// Début (X, Z).
    pub at: Vec2,
    /// Sens de la marche, unitaire.
    pub ahead: Vec2,
    /// Courbure de la route (1/m), positive vers la gauche.
    pub curve: f32,
    /// Vitesse (m/s).
    pub speed: f32,
    /// Hauteur (m) qui correspond à 1 dans la table.
    pub amplitude: f32,
    /// Couche (fractionnaire) de la table.
    pub layer: f32,
    /// Longueur déjà formée (m).
    pub reach: f32,
    /// Longueur de la coque (m).
    pub length: f32,
    /// Largeur de la coque (m).
    pub width: f32,
}

/// Sillages d'une étendue d'eau et leur table commune.
#[derive(Debug, Clone, PartialEq)]
pub struct WakeField {
    /// Sillages ; les [`MAX_WAKES`] plus proches de la caméra sont dessinés.
    pub trails: Vec<WakeTrail>,
    /// Table commune.
    pub table: WakeTable,
}

/// Aspect d'un liquide : indice, couleur selon l'épaisseur traversée, reflet d'un métal.
#[derive(Debug, Clone, PartialEq)]
pub struct LiquidLook {
    ior: f32,
    metal: bool,
    rows: Arc<[Row; ROWS]>,
}

impl LiquidLook {
    /// Tabule les lois d'un liquide.
    ///
    /// `transmission` et `glow` reçoivent une épaisseur en mètres ; `reflectance` (le cosinus de
    /// l'angle) n'est donnée que pour un métal, un liquide transparent suit Fresnel avec `ior`.
    #[must_use]
    pub fn new(
        ior: f32,
        transmission: impl Fn(f32) -> [f32; 3],
        glow: impl Fn(f32) -> [f32; 3],
        reflectance: Option<&dyn Fn(f32) -> [f32; 3]>,
    ) -> Self {
        let row = |of: &dyn Fn(usize) -> [f32; 3]| -> Row {
            std::array::from_fn(|i| {
                let [r, g, b] = of(i);
                [r, g, b, 1.0]
            })
        };
        let thickness = |i: usize| 1e-5 * (i as f32 * 0.5).exp2();
        let optical_depth = |i: usize| {
            transmission(thickness(i)).map(|t| (-t.max(f32::MIN_POSITIVE).ln()).clamp(0.0, OPAQUE))
        };
        let shine =
            |i: usize| reflectance.map_or([0.0; 3], |of| of(i as f32 / (LUT_SIZE - 1) as f32));
        Self {
            ior,
            metal: reflectance.is_some(),
            rows: Arc::new([
                row(&optical_depth),
                row(&|i| glow(thickness(i))),
                row(&shine),
            ]),
        }
    }

    /// Liquide brûlant : il luit selon sa température (K), sous une croûte si c'est une lave.
    #[must_use]
    pub fn at_kelvin(mut self, kelvin: f32) -> Self {
        let mut rows = *self.rows;
        for entry in &mut rows[ROWS - 1] {
            entry[3] = kelvin;
        }
        self.rows = Arc::new(rows);
        self
    }

    pub(crate) fn ior(&self) -> f32 {
        self.ior
    }

    /// La lumière le traverse : ni métal, ni liquide qui luit.
    pub(crate) fn is_clear(&self) -> bool {
        !self.metal && self.radiance().is_none()
    }

    /// Absorption par mètre (Beer-Lambert) dans une étendue de `depth` mètres, commune à la lumière
    /// qui entre dans l'eau et à celle qui revient vers un œil sous l'eau : ces chemins se
    /// multiplient sans se connaître. Celle d'une vraie eau change un peu avec la distance, car
    /// chaque longueur d'onde s'éteint à son rythme : elle est lue pour un aller et retour jusqu'au
    /// fond, ou là où il ne reste que 5 % de la lumière.
    pub(crate) fn absorption(&self, depth: f32) -> [f32; 3] {
        const LEFT: f32 = 3.0;
        let entry = (2.0 * (2.0 * depth.max(1e-3) / 1e-5).log2()).round() as usize;
        let entry = entry.min(LUT_SIZE - 1);
        std::array::from_fn(|c| {
            let i = (1..=entry).rev().find(|&i| self.rows[0][i][c] <= LEFT);
            let i = i.unwrap_or(0);
            self.rows[0][i][c] / (1e-5 * (i as f32 * 0.5).exp2())
        })
    }

    /// Lumière moyenne qu'il émet par sa surface (RVB linéaire, unités du moteur) ; `None` s'il
    /// ne luit pas.
    #[must_use]
    pub fn radiance(&self) -> Option<Vec3> {
        let kelvin = self.rows[ROWS - 1][0][3];
        // Une lave ne montre sa vraie température que dans ses fentes (voir `crust`).
        let share = if self.metal { 0.3 } else { TORN };
        (kelvin > 700.0).then(|| Vec3::from(heat_glow(kelvin)) * share)
    }

    /// Eau de couleur imposée à la main : `color` en profondeur, atteinte en quelques mètres.
    #[must_use]
    pub fn painted(color: Vec3) -> Self {
        const CLARITY: f32 = 2.0;
        Self::new(
            1.333,
            |d| [(-d / CLARITY).exp(); 3],
            |d| (color * (1.0 - (-d / CLARITY).exp())).to_array(),
            None,
        )
    }
}

/// Couche d'une cuve.
#[derive(Debug, Clone, PartialEq)]
pub struct TankLayer {
    /// Haut de la couche au-dessus du fond (m).
    pub top: f32,
    /// Aspect.
    pub look: LiquidLook,
}

/// Cuve rectangulaire et son contenu.
#[derive(Debug, Clone, PartialEq)]
pub struct TankSurface {
    /// Centre du fond.
    pub base: Vec3,
    /// Taille intérieure (X, hauteur, Z).
    pub size: Vec3,
    /// Couches, du fond vers la surface ([`MAX_TANK_LAYERS`] au plus sont affichées).
    pub layers: Vec<TankLayer>,
    /// Parois de verre visibles.
    pub glass: bool,
    /// Hauteurs de la surface autour de son niveau (m), par rangées de [`RIPPLES`] points selon
    /// X, d'un bord à l'autre ; vide : surface plate.
    pub ripples: Vec<f32>,
}

/// Points de la surface d'une cuve, par côté.
pub const RIPPLES: usize = 16;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LiquidUniform {
    center: [f32; 4],
    size: [f32; 4],
    flow: [f32; 4],
    count: [f32; 4],
    layers: [[f32; 4]; MAX_TANK_LAYERS],
    wakes: [[[f32; 4]; 3]; MAX_WAKES],
    ripples: [[f32; RIPPLES]; RIPPLES],
}

/// Sortes de liquides d'une scène, connues avant sa première image
/// ([`Renderer3d::begin_pipelines`](crate::Renderer3d::begin_pipelines)).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LiquidKinds {
    /// Étendues : lacs, rivières, mer.
    pub still: bool,
    /// Liquides qui s'écoulent.
    pub flowing: bool,
    /// Cuves et récipients.
    pub tanks: bool,
    /// Mers réelles, au vent.
    pub seas: bool,
}

/// Liquide à dessiner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Item {
    /// Surface d'une étendue ; `true` : la caméra est dedans.
    Water(usize, bool),
    Tank(usize),
}

/// Tampons de l'image en cours.
pub(crate) struct LiquidTargets<'a> {
    /// Profondeur de la scène.
    pub depth: &'a wgpu::TextureView,
    /// Couleur et normales.
    pub attachments: &'a [Option<wgpu::RenderPassColorAttachment<'a>>; 4],
    /// Échantillons.
    pub msaa: u32,
    /// Image précédente complète, si la vue la continue.
    pub before: Option<&'a wgpu::TextureView>,
}

struct Pipelines {
    water: Later<RenderPipeline>,
    flow: Later<RenderPipeline>,
    /// Le même dont toute la couleur est reprise d'une image précédente, sans rien calculer.
    kept: Later<RenderPipeline>,
    /// Liquide en volume vu du dehors : l'envers de sa peau, toujours caché, n'est pas dessiné.
    closed: Later<RenderPipeline>,
    tank: Later<RenderPipeline>,
    inside: Later<RenderPipeline>,
    /// Mers : tout d'un coup en MSAA ; sinon l'éventail, puis la lumière.
    sea: SeaPipelines,
}

enum SeaPipelines {
    Direct(Later<RenderPipeline>),
    Split {
        spots: Later<RenderPipeline>,
        shown: Later<RenderPipeline>,
    },
}

impl SeaPipelines {
    fn slots(&self) -> Vec<&Later<RenderPipeline>> {
        match self {
            Self::Direct(sea) => vec![sea],
            Self::Split { spots, shown } => vec![spots, shown],
        }
    }
}

/// Copie de l'image et de sa profondeur.
struct Background {
    size: (u32, u32),
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// Un de ses niveaux sur deux : la profondeur la plus proche de carrés de plus en plus grands.
    levels: Vec<wgpu::TextureView>,
    /// Par niveau : de quoi calculer le suivant.
    finer: Vec<wgpu::BindGroup>,
    /// Normales et profondeur inutilisées, demandées par la passe qui compose le verre.
    glass: Option<[wgpu::TextureView; 4]>,
}

/// Liquides arrêtés, tels qu'ils viennent d'être dessinés : les images suivantes y relisent leur
/// couleur au lieu de suivre de nouveau chaque rayon.
struct Kept {
    size: (u32, u32),
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// Caméra de cette image, gigue comprise ; `None` : rien à reprendre.
    from: Option<(Mat4, DVec3)>,
    /// Heure de cette image (s).
    at: f32,
    /// Œil et lumière de cette image.
    eye: Vec3,
    light: Vec4,
    /// Images qui l'ont déjà reprise.
    reused: u32,
    /// Rien n'a bougé depuis cette image, elle comprise.
    still: bool,
    objects: usize,
}

impl Kept {
    fn new(device: &wgpu::Device, size: (u32, u32)) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.liquid_kept"),
            size: wgpu::Extent3d {
                width: size.0.max(1),
                height: size.1.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            size,
            view: texture.create_view(&wgpu::TextureViewDescriptor::default()),
            texture,
            from: None,
            at: 0.0,
            eye: Vec3::ZERO,
            light: Vec4::ZERO,
            still: false,
            objects: 0,
            reused: 0,
        }
    }
}

/// Depuis quand les mêmes maillages sont dessinés.
#[derive(Default)]
struct Still {
    keys: Vec<usize>,
    since: f32,
    images: u32,
}

/// Un liquide qui coule change de maillage à chaque tick : plus longtemps (s), il est arrêté.
const AT_REST: f32 = 0.25;
/// La même attente en images, quand l'horloge du jeu est en pause.
const AT_REST_IMAGES: u32 = 60;
/// Angle dont l'œil tourne autour d'un liquide (radians) avant que ses reflets soient refaits.
const MOST_TURN: f32 = 0.02;
/// Part de la lumière qui peut changer avant que sa couleur soit refaite.
const MOST_LIGHT: f32 = 0.01;

/// Combien de temps l'image accepte de garder la couleur des liquides arrêtés.
pub(crate) struct Reuse {
    /// Images de suite, et secondes.
    pub most: u32,
    pub longest: f32,
    /// Ni objet ni caméra ne bougent : aucun point caché n'apparaît.
    pub still: bool,
    /// Nombre d'objets de la scène ; un de moins peut découvrir un liquide.
    pub objects: usize,
    /// Résumé des lumières : une lampe qui s'allume ou se déplace le change.
    pub light: Vec4,
}

/// Maillage envoyé au GPU ; garder l'`Arc` garde aussi son adresse, qui sert de clé.
struct FlowBuffers {
    mesh: Arc<FlowMesh>,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Boîtes de ses morceaux séparés.
    pieces: Vec<(Vec3, Vec3)>,
    used: bool,
}

/// Carrés, sur chaque côté d'un maillage vu de dessus, où ses morceaux sont rangés.
const SORTED: usize = 16;
/// Morceaux suivis à part, au plus : les autres rejoignent le plus proche.
const PIECES: usize = 24;

/// Boîtes des morceaux de `mesh` qui ne se touchent pas : trois gouttes tombées à côté d'une flaque
/// n'en font pas une flaque dix fois plus large.
fn pieces(mesh: &FlowMesh) -> Vec<(Vec3, Vec3)> {
    let join = |a: (Vec3, Vec3), b: (Vec3, Vec3)| (a.0.min(b.0), a.1.max(b.1));
    let nothing = (Vec3::MAX, Vec3::MIN);
    let at = |v: &FlowVertex| Vec3::from_array(v.position);
    let whole = (mesh.vertices.iter()).fold(nothing, |b, v| join(b, (at(v), at(v))));
    let side = ((whole.1 - whole.0) / SORTED as f32).max(Vec3::splat(1e-6));
    let homes: Vec<usize> = (mesh.vertices.iter())
        .map(|v| {
            let c = ((at(v) - whole.0) / side)
                .as_uvec3()
                .min(glam::UVec3::splat(SORTED as u32 - 1));
            c.x as usize + SORTED * c.z as usize
        })
        .collect();
    // Les carrés qu'un triangle relie sont du même morceau.
    let mut root: [usize; SORTED * SORTED] = std::array::from_fn(|n| n);
    let find = |root: &[usize], mut n: usize| {
        while root[n] != n {
            n = root[n];
        }
        n
    };
    for t in mesh.indices.as_chunks::<3>().0 {
        let [a, b, c] = t.map(|i| homes[usize::from(i)]);
        for other in [b, c] {
            if other != a {
                let (from, to) = (find(&root, other), find(&root, a));
                root[from] = to;
            }
        }
    }
    let mut boxes = [nothing; SORTED * SORTED];
    for (v, home) in mesh.vertices.iter().zip(&homes) {
        let n = find(&root, *home);
        boxes[n] = join(boxes[n], (at(v), at(v)));
    }
    let mut out: Vec<_> = boxes.into_iter().filter(|b| b.0.x <= b.1.x).collect();
    let wide = |b: &(Vec3, Vec3)| (b.1 - b.0).length();
    out.sort_by(|a, b| wide(b).total_cmp(&wide(a)));
    for small in out.split_off(out.len().min(PIECES)) {
        let grown = |b: &(Vec3, Vec3)| wide(&join(*b, small)) - wide(b);
        if let Some(near) = (out.iter_mut()).min_by(|a, b| grown(a).total_cmp(&grown(b))) {
            *near = join(*near, small);
        }
    }
    out
}

/// Bords d'un liquide à l'écran, en coordonnées normalisées (de -1 à 1).
type Rect = (Vec2, Vec2);

/// Marge autour d'un liquide (1/50 de l'image) : à travers lui, on voit un peu à côté.
const ASIDE: f32 = 0.04;
/// Marge des pixels à cheval sur son bord.
const EDGE: f32 = 0.01;
/// Plus petit écart entre deux liquides dessinés ensemble : un à deux pixels.
const GAP: f32 = 0.003;

/// Place d'un morceau de liquide à l'écran : les huit coins de sa boîte.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Outline {
    corners: [Vec2; 8],
    rect: Rect,
    /// Jusqu'où l'on voit à côté de lui en regardant à travers : une flaque, à peine plus loin
    /// qu'elle n'est haute.
    aside: f32,
}

/// Place à l'écran de la boîte `low`-`high` ; `None` si elle touche le plan de l'œil.
fn on_screen(view_proj: Mat4, (low, high): (Vec3, Vec3)) -> Option<Outline> {
    let mut corners = [Vec2::ZERO; 8];
    for (corner, place) in corners.iter_mut().enumerate() {
        let far = glam::BVec3::new(corner & 1 != 0, corner & 2 != 0, corner & 4 != 0);
        let at = view_proj * Vec3::select(far, high, low).extend(1.0);
        if at.w < 1e-3 {
            return None;
        }
        *place = Vec2::new(at.x, at.y) / at.w;
    }
    let rect = (corners.iter()).fold((Vec2::MAX, Vec2::MIN), |r, at| (r.0.min(*at), r.1.max(*at)));
    let tall = [0, 1, 4, 5].map(|n| corners[n].distance(corners[n + 2]));
    Some(Outline {
        corners,
        rect,
        aside: (tall.into_iter().fold(0.0, f32::max) + GAP).min(ASIDE),
    })
}

impl Outline {
    /// La même question pour un seul morceau de chaque.
    fn is_apart(&self, next: &Self) -> bool {
        let gap = next.aside;
        if far(self.rect, next.rect, gap) {
            return true;
        }
        // Deux flaques côte à côte vues de biais : une droite le long d'une arête les sépare.
        [self, next].into_iter().any(|side| {
            (0..8).any(|n| {
                [1, 2, 4].into_iter().filter(|k| n & k == 0).any(|k| {
                    let edge = side.corners[n | k] - side.corners[n];
                    let Some(across) = edge.perp().try_normalize() else {
                        return false;
                    };
                    let span = |o: &Self| {
                        (o.corners.iter().map(|c| c.dot(across)))
                            .fold((f32::MAX, f32::MIN), |s, d| (s.0.min(d), s.1.max(d)))
                    };
                    let (a, b) = (span(self), span(next));
                    a.1 < b.0 - gap || b.1 + gap < a.0
                })
            })
        })
    }
}

/// Place d'un liquide à l'écran, morceau par morceau.
struct Place {
    whole: Rect,
    /// La plus grande marge de ses morceaux.
    aside: f32,
    pieces: Vec<Outline>,
}

impl Place {
    /// `None` si un morceau touche le plan de l'œil, ou s'il n'y en a pas.
    fn of(view_proj: Mat4, boxes: impl Iterator<Item = (Vec3, Vec3)>) -> Option<Self> {
        let pieces: Vec<_> = boxes
            .map(|b| on_screen(view_proj, b))
            .collect::<Option<_>>()?;
        let whole = (pieces.iter().map(|p| p.rect)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        Some(Self {
            whole,
            aside: pieces.iter().map(|p| p.aside).fold(0.0, f32::max),
            pieces,
        })
    }

    /// `true` si `next`, dessiné ensuite, ne recouvre pas ce liquide et ne le voit pas à travers lui.
    fn is_apart(&self, next: &Self) -> bool {
        far(self.whole, next.whole, next.aside)
            || (self.pieces.iter()).all(|a| next.pieces.iter().all(|b| a.is_apart(b)))
    }
}

/// `true` si `b`, agrandi de `gap`, ne touche pas `a`.
fn far(a: Rect, b: Rect, gap: f32) -> bool {
    a.1.cmplt(b.0 - gap).any() || (b.1 + gap).cmplt(a.0).any()
}

/// Pixels d'une image de `size` que couvre `rect` ; `None` s'il est hors de l'image.
fn pixels(rect: Rect, size: (u32, u32)) -> Option<Area> {
    let whole = Vec2::new(size.0 as f32, size.1 as f32);
    let place = |at: Vec2| {
        let at = (Vec2::new(at.x, -at.y) * 0.5 + 0.5) * whole;
        at.clamp(Vec2::ZERO, whole).floor().as_uvec2()
    };
    let (a, b) = (place(rect.0 - EDGE), place(rect.1 + EDGE));
    let area = Area {
        low: [a.x, b.y],
        high: [b.x, a.y],
    };
    (area.low[0] < area.high[0] && area.low[1] < area.high[1]).then_some(area)
}

/// Ajoute `area` aux zones changées. Celles qui se touchent n'en font qu'une : un pixel recopié deux
/// fois recevrait deux fois le verre posé devant.
fn add_area(areas: &mut Vec<Area>, mut area: Area) {
    let touch = |a: &Area, b: &Area| {
        (0..2).all(|axis| a.low[axis] < b.high[axis] && b.low[axis] < a.high[axis])
    };
    while let Some(n) = areas.iter().position(|a| touch(a, &area)) {
        let other = areas.swap_remove(n);
        for axis in 0..2 {
            area.low[axis] = area.low[axis].min(other.low[axis]);
            area.high[axis] = area.high[axis].max(other.high[axis]);
        }
    }
    areas.push(area);
}

/// Une copie en cours : toute l'image (`whole`), ou ce qui a changé par-dessus la précédente.
fn copied(view: &wgpu::TextureView, whole: bool) -> Option<wgpu::RenderPassColorAttachment<'_>> {
    Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: if whole {
                wgpu::LoadOp::Clear(wgpu::Color::BLACK)
            } else {
                wgpu::LoadOp::Load
            },
            store: wgpu::StoreOp::Store,
        },
    })
}

/// Remplit une image réduite `side` fois depuis `full`, partout ou dans les seules `areas`.
fn fill(pass: &mut wgpu::RenderPass<'_>, full: (u32, u32), areas: Option<&[Area]>, side: u32) {
    let Some(areas) = areas else {
        pass.draw(0..3, 0..1);
        return;
    };
    let size = ((full.0 / side).max(1), (full.1 / side).max(1));
    for area in areas {
        area.reduced(side, size).clip(pass);
        pass.draw(0..3, 0..1);
    }
}

/// Liquides dessinés ensemble, qui lisent la même copie de l'image.
#[derive(Debug, Default)]
pub(crate) struct Round {
    pub items: Vec<Item>,
    /// Zones de l'image qu'ils changent ; `None` : peut-être toute l'image.
    pub areas: Option<Vec<Area>>,
}

/// Tour de dessin de chaque liquide, dans l'ordre donné : le même pour ceux qui ne se touchent pas à
/// l'écran, le suivant pour celui qui en recouvre un autre. `None` : il peut être partout.
fn turns(places: &[Option<Place>]) -> Vec<usize> {
    // Seul le second regarde à côté de lui : le premier est déjà dessiné.
    let apart = |a: &Option<Place>, b: &Option<Place>| match (a, b) {
        (Some(a), Some(b)) => a.is_apart(b),
        _ => false,
    };
    let mut turns: Vec<usize> = Vec::with_capacity(places.len());
    for (i, place) in places.iter().enumerate() {
        let turn = (places[..i].iter().zip(&turns))
            .filter(|(before, _)| !apart(before, place))
            .map(|(_, turn)| turn + 1)
            .max();
        turns.push(turn.unwrap_or(0));
    }
    turns
}

/// Dessine les liquides par-dessus la scène opaque.
pub(crate) struct LiquidRenderer {
    shader: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    /// Mers réelles et leur disposition, avec le shader des liquides en tête du leur.
    sea: SeaRenderer,
    /// Éventail éclairé d'un coup, éventail seul, lumière seule.
    sea_layouts: [wgpu::PipelineLayout; 3],
    /// Hauteur de l'eau au-dessus de son niveau à la place de la caméra, par étendue.
    rises: Vec<f32>,
    item_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    copy_layout: wgpu::BindGroupLayout,
    copy: RenderPipeline,
    nearest_layout: wgpu::BindGroupLayout,
    nearest: RenderPipeline,
    sampler: wgpu::Sampler,
    pipelines: Vec<(u32, Pipelines)>,
    background: Option<Background>,
    /// Aspects rangés dans la texture, dans l'ordre de leurs lignes.
    looks: Vec<LiquidLook>,
    tables: Option<wgpu::TextureView>,
    /// Table des sillages, vide tant qu'aucun bateau n'avance.
    wakes: wgpu::TextureView,
    /// Lue quand la sonde de réflexion n'a encore rien vu : aucun objet, tout est ciel.
    nothing_around: wgpu::TextureView,
    /// Lue quand il n'y a pas d'image précédente : noire.
    nothing_before: wgpu::TextureView,
    wake_table: Option<WakeTable>,
    items: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    /// Ce qu'il faut dessiner pour chaque étendue.
    waters: Vec<Shape>,
    flows: HashMap<usize, FlowBuffers>,
    still: Still,
    kept: Option<Kept>,
    /// Les images suivantes pourront reprendre celle en cours.
    keeps: bool,
    /// L'image en cours reprend `kept`.
    reuses: bool,
    /// Liquides de `waters` en volume, la caméra au-dehors.
    closed: Vec<bool>,
    /// Réglages envoyés pour la dernière image, si ses liquides étaient tous arrêtés.
    sent: Vec<LiquidUniform>,
}

/// Géométrie d'une étendue.
enum Shape {
    /// Grille calculée par le shader : nombre de sommets.
    Grid(u32),
    /// Mer de `LiquidRenderer::sea`, par rang.
    Sea(usize),
    /// Maillages de `LiquidRenderer::flows`.
    Flow(Vec<usize>),
}

fn texture_entry(binding: u32, filterable: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Shader des liquides : ils reflètent aussi les nuages du ciel vivant.
/// `more` : ce que la mer y ajoute.
fn liquid_source(more: &[&str]) -> String {
    let clouds = living_source(3);
    let mut parts = vec![
        clouds.as_str(),
        include_str!("../vault/air.wgsl"),
        include_str!("haze.wgsl"),
        include_str!("liquid.wgsl"),
    ];
    parts.extend(more);
    source(&parts.join("\n"))
}

impl LiquidRenderer {
    /// `shared` : disposition de l'uniforme du ciel et de la caméra ; `clouds` : celle du groupe
    /// des nuages (phase 159).
    pub(crate) fn new(
        gpu: &GpuContext,
        shared: &wgpu::BindGroupLayout,
        clouds: &wgpu::BindGroupLayout,
    ) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.liquid_shader"),
            source: wgpu::ShaderSource::Wgsl(liquid_source(&[]).into()),
        });
        let copy_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.liquid_copy_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("liquid_copy.wgsl").into()),
        });
        let nearest_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("se_render.liquid_nearest_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("liquid_nearest.wgsl").into()),
        });
        let group_layout = |label, entries: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let item_layout = group_layout(
            "se_render.liquid_item_layout",
            &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        );
        let image_layout = group_layout(
            "se_render.liquid_image_layout",
            &[
                texture_entry(0, true),
                texture_entry(1, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                texture_entry(3, false),
                wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    ..texture_entry(4, true)
                },
                wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    ..texture_entry(5, true)
                },
                wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    ..texture_entry(6, true)
                },
                texture_entry(8, true),
                wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    ..texture_entry(9, true)
                },
                wgpu::BindGroupLayoutEntry {
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::Cube,
                        multisampled: false,
                    },
                    ..texture_entry(10, true)
                },
                texture_entry(11, true),
            ],
        );
        let copy_layout = group_layout(
            "se_render.liquid_copy_layout",
            &[
                texture_entry(0, false),
                texture_entry(1, false),
                texture_entry(2, false),
                texture_entry(3, false),
            ],
        );
        let nearest_layout = group_layout(
            "se_render.liquid_nearest_layout",
            &[texture_entry(0, false)],
        );
        let pipeline_layout = |label, groups: &[Option<&wgpu::BindGroupLayout>]| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: groups,
                immediate_size: 0,
            })
        };
        let layout = pipeline_layout(
            "se_render.liquid",
            &[
                Some(shared),
                Some(&item_layout),
                Some(&image_layout),
                Some(clouds),
            ],
        );
        let sea = SeaRenderer::new(gpu);
        let lit = |label, own| {
            let groups = [Some(shared), Some(own), Some(&image_layout), Some(clouds)];
            pipeline_layout(label, &groups)
        };
        let sea_layouts = [
            lit("se_render.liquid_sea", &sea.draw_layout),
            pipeline_layout(
                "se_render.liquid_sea_spots",
                &[Some(shared), Some(&sea.spot_layout)],
            ),
            lit("se_render.liquid_sea_shown", &sea.shown_layout),
        ];
        let nearest = pipeline(
            device,
            (
                "se_render.liquid_nearest",
                &pipeline_layout("se_render.liquid_nearest", &[Some(&nearest_layout)]),
                &[],
            ),
            (&nearest_shader, "vs_nearest", "fs_nearest"),
            &[Some(wgpu::TextureFormat::R32Float.into())],
            (None, None, 1),
        );
        let copy = pipeline(
            device,
            (
                "se_render.liquid_copy",
                &pipeline_layout("se_render.liquid_copy", &[Some(&copy_layout)]),
                &[],
            ),
            (&copy_shader, "vs_copy", "fs_copy"),
            &[
                Some(HDR_FORMAT.into()),
                Some(wgpu::TextureFormat::R32Float.into()),
            ],
            (None, None, 1),
        );
        Self {
            shader,
            layout,
            sea,
            sea_layouts,
            rises: Vec::new(),
            item_layout,
            image_layout,
            copy_layout,
            nearest_layout,
            nearest,
            copy,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("se_render.liquid_sampler"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            pipelines: Vec::new(),
            background: None,
            looks: Vec::new(),
            tables: None,
            wakes: wake_texture(gpu, [1; 3], &[[0; 4]]),
            nothing_around: EnvCube::new(device, 1).cube_view,
            nothing_before: device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("se_render.liquid_nothing_before"),
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: HDR_FORMAT,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default()),
            wake_table: None,
            items: Vec::new(),
            waters: Vec::new(),
            flows: HashMap::new(),
            still: Still::default(),
            kept: None,
            keeps: false,
            reuses: false,
            closed: Vec::new(),
            sent: Vec::new(),
        }
    }

    /// Prépare les liquides d'une image de taille `size`.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        (msaa, size): (u32, (u32, u32)),
        eye: &SeaEye,
        (water, tanks): (&[WaterSurface], &[TankSurface]),
        (glass, dances): (bool, bool),
        reuse: Option<Reuse>,
    ) {
        self.ensure_pipelines(&gpu.device, msaa);
        self.ensure_background(&gpu.device, size, glass);
        let known = self.looks.len();
        self.waters.clear();
        self.closed.clear();
        self.rises.clear();
        let mut seas = 0;
        if let Some(field) = water.iter().find_map(|w| w.wakes.as_ref())
            && self.wake_table.as_ref() != Some(&field.table)
        {
            self.wakes = wake_texture(gpu, field.table.size, &wake_slopes(&field.table));
            self.wake_table = Some(field.table.clone());
        }
        let mut uniforms = Vec::with_capacity(water.len() + tanks.len());
        for buffers in self.flows.values_mut() {
            buffers.used = false;
        }
        for w in water {
            // La glace étouffe la houle.
            let waves = w.wave_height.max(0.0) * (1.0 - w.ice / 0.03).clamp(0.0, 1.0);
            let calm = w.river || waves <= 0.0;
            let grid = if calm { 1 } else { WATER_GRID };
            let sea = w.living_sea();
            let place = eye.origin + eye.at.as_dvec3();
            self.rises
                .push(sea.map_or(0.0, |s| s.now.at(DVec2::new(place.x, place.z)).rise));
            let shape = match &w.flowing {
                None if sea.is_some() => {
                    seas += 1;
                    Shape::Sea(seas - 1)
                }
                None => Shape::Grid(grid * grid * 6),
                Some(flowing) => Shape::Flow(self.upload_flow(&gpu.device, &flowing.meshes)),
            };
            let outside = |keys: &[usize]| {
                let meshes = keys.iter().filter_map(|k| self.flows.get(k));
                meshes
                    .flat_map(|m| m.pieces.iter())
                    .all(|(low, high)| eye.at.clamp(*low, *high).distance(eye.at) > OUTSIDE)
            };
            let volume = w.flowing.as_ref().is_some_and(|f| f.drops);
            self.closed
                .push(volume && matches!(&shape, Shape::Flow(keys) if outside(keys)));
            self.waters.push(shape);
            let row = self.row(&w.look);
            let kind = match &w.flowing {
                Some(f) if f.drops => 3.0,
                Some(_) => 2.0,
                None if w.river => 1.0,
                None => 0.0,
            };
            let mut layers = [[0.0; 4]; MAX_TANK_LAYERS];
            layers[0] = [w.center.y, w.look.ior, metal(&w.look), row];
            layers[1][..3].copy_from_slice(&w.look.absorption(w.depth));
            let (count, extent, wakes) = wake_rows(w.wakes.as_ref(), eye.at);
            uniforms.push(LiquidUniform {
                center: w.center.extend(kind).to_array(),
                size: [w.size.x, w.depth, w.size.y, grid as f32],
                flow: [w.flow.x, w.flow.y, waves, w.ice.max(0.0)],
                count: match &w.flowing {
                    Some(f) => [1.0, f.lag, f32::from(u8::from(f.foams && !f.drops)), 0.0],
                    None => [if dances { 1.0 } else { 2.0 }, count, extent.x, extent.y],
                },
                layers,
                wakes,
                ripples: [[0.0; RIPPLES]; RIPPLES],
            });
        }
        self.flows.retain(|_, buffers| buffers.used);
        self.keeps = false;
        self.reuses = tanks.is_empty() && self.may_reuse(&gpu.device, eye, size, reuse.as_ref());
        if self.reuses
            && let Some((from, _)) = self.kept.as_ref().and_then(|k| k.from)
        {
            // Un liquide qui coule n'a pas de sillage : sa place porte la caméra de l'image reprise.
            for uniform in &mut uniforms {
                let rows = uniform.wakes.as_flattened_mut();
                for (row, column) in rows.iter_mut().zip(from.to_cols_array_2d()) {
                    *row = column;
                }
                rows[4][0] = 1.0;
            }
        }
        if self.keeps {
            // Rien ne coule : l'instant montré entre deux ticks ne déplace aucun point, et des
            // réglages inchangés n'ont pas à repartir vers la carte.
            for uniform in &mut uniforms {
                uniform.count[1] = 0.0;
            }
        }
        for t in tanks {
            let mut layers = [[0.0; 4]; MAX_TANK_LAYERS];
            for (slot, layer) in layers.iter_mut().zip(&t.layers) {
                let row = self.row(&layer.look);
                *slot = [
                    t.base.y + layer.top,
                    layer.look.ior,
                    metal(&layer.look),
                    row,
                ];
            }
            let mut ripples = [[0.0; RIPPLES]; RIPPLES];
            for (row, from) in ripples.iter_mut().zip(t.ripples.as_chunks::<RIPPLES>().0) {
                *row = *from;
            }
            let highest = t.ripples.iter().fold(0.0_f32, |m, h| m.max(h.abs()));
            uniforms.push(LiquidUniform {
                center: t.base.extend(0.0).to_array(),
                size: t.size.extend(0.0).to_array(),
                flow: [0.0, 0.0, 0.0, if t.glass { 1.0 } else { 0.0 }],
                count: [
                    t.layers.len().min(MAX_TANK_LAYERS) as f32,
                    highest,
                    0.0,
                    0.0,
                ],
                layers,
                wakes: [[[0.0; 4]; 3]; MAX_WAKES],
                ripples,
            });
        }
        if self.looks.len() != known || self.tables.is_none() {
            self.upload_tables(gpu);
        }
        let same = if self.keeps { self.sent.len() } else { 0 };
        for (i, uniform) in uniforms.iter().enumerate() {
            let data = bytemuck::bytes_of(uniform);
            if let Some((buffer, _)) = self.items.get(i) {
                let sent = self.sent[..same].get(i).map(bytemuck::bytes_of);
                if sent != Some(data) {
                    gpu.queue.write_buffer(buffer, 0, data);
                }
                continue;
            }
            let buffer = gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.liquid_item"),
                    contents: data,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                });
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.liquid_item_group"),
                layout: &self.item_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: buffer.as_entire_binding(),
                }],
            });
            self.items.push((buffer, group));
        }
        // Les autres liquides sont aussi réglés après coup ([`Self::lit_by_rays`]).
        self.sent = if self.keeps { uniforms } else { Vec::new() };
        for (i, w) in water.iter().enumerate() {
            if let (Some(Shape::Sea(rank)), Some((liquid, _))) =
                (self.waters.get(i), self.items.get(i))
            {
                self.sea.prepare(gpu, *rank, w, eye, liquid);
            }
        }
        self.sea.items.truncate(seas);
    }

    /// `true` si l'image peut reprendre les liquides d'avant : rien que des liquides versés, arrêtés,
    /// vus sous le même angle et la même lumière, aussi longtemps que `reuse` le permet.
    fn may_reuse(
        &mut self,
        device: &wgpu::Device,
        eye: &SeaEye,
        size: (u32, u32),
        reuse: Option<&Reuse>,
    ) -> bool {
        let mut keys = Vec::new();
        let poured = self.waters.iter().all(|shape| match shape {
            Shape::Flow(own) => {
                keys.extend_from_slice(own);
                true
            }
            _ => false,
        });
        if !poured || keys != self.still.keys {
            self.still = Still {
                keys,
                since: eye.time,
                images: 0,
            };
        }
        self.still.images = self.still.images.saturating_add(1);
        let rests =
            poured && (eye.time - self.still.since > AT_REST || self.still.images > AT_REST_IMAGES);
        if !rests {
            self.kept = None;
        }
        let Some(reuse) = reuse.filter(|_| rests) else {
            self.keeps = false;
            // Une autre vue (panneau, capture) est passée : sa copie de l'image a remplacé la nôtre.
            if let Some(kept) = &mut self.kept {
                kept.from = None;
            }
            return false;
        };
        self.keeps = true;
        if self.kept.as_ref().is_none_or(|k| k.size != size) {
            self.kept = Some(Kept::new(device, size));
        }
        let Some(kept) = &mut self.kept else {
            return false;
        };
        // Un reflet glisse de l'angle dont l'œil a tourné autour du liquide le plus proche.
        let shift = kept.eye.distance(eye.at);
        let same_angle = || {
            let nearest = (self.still.keys.iter())
                .filter_map(|k| self.flows.get(k))
                .flat_map(|f| f.pieces.iter())
                .map(|(low, high)| eye.at.clamp(*low, *high).distance(eye.at))
                .fold(f32::MAX, f32::min);
            shift <= MOST_TURN * nearest
        };
        let good = kept.from.is_some_and(|(_, origin)| origin == eye.origin)
            && (eye.time - kept.at).abs() < reuse.longest
            && kept.reused < reuse.most
            && kept.objects == reuse.objects
            && kept.light.distance(reuse.light) <= MOST_LIGHT * kept.light.length()
            && (shift == 0.0 || same_angle());
        if good {
            kept.reused += 1;
            kept.still &= reuse.still;
        } else {
            (kept.still, kept.objects) = (reuse.still, reuse.objects);
            (kept.reused, kept.at) = (0, eye.time);
            (kept.eye, kept.light) = (eye.at, reuse.light);
        }
        good
    }

    /// L'image en cours reprend les liquides d'une image précédente : ni copie de l'image, ni verre
    /// vu à travers eux.
    pub(crate) fn reuses(&self) -> bool {
        self.reuses
    }

    /// Garde les liquides qui viennent d'être dessinés dans `image`, pour les images suivantes.
    pub(crate) fn keep(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        image: &wgpu::TextureView,
        from: (Mat4, DVec3),
    ) {
        if let Some(kept) = self.kept.as_mut().filter(|_| self.keeps) {
            encoder.copy_texture_to_texture(
                image.texture().as_image_copy(),
                kept.texture.as_image_copy(),
                kept.texture.size(),
            );
            kept.from = Some(from);
        }
    }

    /// Calcule les vagues des mers de l'image ; `wait` : quitte à attendre leur pipeline.
    pub(crate) fn draw_seas(&self, encoder: &mut wgpu::CommandEncoder, wait: bool) {
        if !self.sea.items.is_empty() && (wait || self.sea.ready()) {
            self.sea.draw_sheets(encoder);
        }
    }

    /// Envoie les maillages nouveaux ; renvoie leurs clés.
    fn upload_flow(&mut self, device: &wgpu::Device, meshes: &[Arc<FlowMesh>]) -> Vec<usize> {
        let buffer = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let drawn = meshes.iter().filter(|m| !m.indices.is_empty());
        drawn
            .map(|mesh| {
                let key = Arc::as_ptr(mesh) as usize;
                let buffers = self.flows.entry(key).or_insert_with(|| FlowBuffers {
                    mesh: Arc::clone(mesh),
                    vertices: buffer(
                        "se_render.flow_vertices",
                        bytemuck::cast_slice(&mesh.vertices),
                        wgpu::BufferUsages::VERTEX,
                    ),
                    indices: buffer(
                        "se_render.flow_indices",
                        bytemuck::cast_slice(&mesh.indices),
                        wgpu::BufferUsages::INDEX,
                    ),
                    pieces: pieces(mesh),
                    used: true,
                });
                buffers.used = true;
                key
            })
            .collect()
    }

    /// L'éclairage « ultra » a suivi la lumière dans les eaux et les cuves de `plan` : le liquide n'y
    /// teinte plus que le chemin jusqu'à l'œil. À appeler après [`Self::prepare`].
    pub(crate) fn lit_by_rays(
        &self,
        gpu: &GpuContext,
        (water, tanks): (&[WaterSurface], &[TankSurface]),
        plan: &CausticPlan,
    ) {
        // `layers[1].w`.
        const PLACE: usize = std::mem::offset_of!(LiquidUniform, layers) + 28;
        for (w, (buffer, _)) in water.iter().zip(&self.items) {
            if w.flowing.is_none() && plan.follows(w) {
                gpu.queue
                    .write_buffer(buffer, PLACE as u64, bytemuck::bytes_of(&1.0f32));
            }
        }
        // `size.w`.
        const TANK: usize = std::mem::offset_of!(LiquidUniform, size) + 12;
        for (t, (buffer, _)) in tanks.iter().zip(self.items.iter().skip(water.len())) {
            if plan.follows_tank(t) {
                gpu.queue
                    .write_buffer(buffer, TANK as u64, bytemuck::bytes_of(&1.0f32));
            }
        }
    }

    /// Première ligne de table d'un aspect, ajouté s'il est nouveau.
    fn row(&mut self, look: &LiquidLook) -> f32 {
        let known = self
            .looks
            .iter()
            .position(|l| Arc::ptr_eq(&l.rows, &look.rows) || l == look);
        let index = known.unwrap_or_else(|| {
            self.looks.push(look.clone());
            self.looks.len() - 1
        });
        (index * ROWS) as f32
    }

    fn upload_tables(&mut self, gpu: &GpuContext) {
        let mut rows: Vec<Row> = self.looks.iter().flat_map(|l| *l.rows).collect();
        if rows.is_empty() {
            // Une cuve vide, seul liquide de la scène.
            rows.push([[0.0; 4]; LUT_SIZE]);
        }
        let texture = gpu.device.create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("se_render.liquid_tables"),
                size: wgpu::Extent3d {
                    width: LUT_SIZE as u32,
                    height: rows.len() as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba32Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(&rows),
        );
        self.tables = Some(texture.create_view(&wgpu::TextureViewDescriptor::default()));
    }

    fn ensure_background(&mut self, device: &wgpu::Device, size: (u32, u32), glass: bool) {
        let ready = |b: &Background| b.size == size && (b.glass.is_some() || !glass);
        if self.background.as_ref().is_some_and(ready) {
            return;
        }
        // Les points qu'une image reprise doit calculer liraient une copie vide.
        self.kept = None;
        let texture = |label, format, levels| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: size.0.max(1),
                    height: size.1.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let make = |label, format| {
            texture(label, format, 1).create_view(&wgpu::TextureViewDescriptor::default())
        };
        let steps = size.0.max(size.1).max(1).ilog2() + 1;
        let depth = texture(
            "se_render.liquid_background_depth",
            wgpu::TextureFormat::R32Float,
            steps,
        );
        let levels: Vec<_> = (0..steps)
            .step_by(2)
            .map(|level| {
                depth.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let finer = levels
            .iter()
            .map(|view| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("se_render.liquid_nearest_group"),
                    layout: &self.nearest_layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(view),
                    }],
                })
            })
            .collect();
        self.background = Some(Background {
            size,
            color: make("se_render.liquid_background", HDR_FORMAT),
            depth: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            levels,
            finer,
            glass: glass.then(|| {
                [
                    make("se_render.liquid_glass_normal", NORMAL_FORMAT),
                    make("se_render.liquid_glass_indirect", INDIRECT_FORMAT),
                    make("se_render.liquid_glass_specular", SPECULAR_FORMAT),
                    make("se_render.liquid_glass_depth", DEPTH_FORMAT),
                ]
            }),
        });
    }

    /// Passe qui ajoute les objets transparents à l'image vue à travers les liquides : la
    /// glace sous l'eau, sinon cachée par la surface.
    pub(crate) fn begin_glass<'a>(
        &self,
        encoder: &'a mut wgpu::CommandEncoder,
    ) -> Option<wgpu::RenderPass<'a>> {
        let background = self.background.as_ref()?;
        let [normal, indirect, specular, depth] = background.glass.as_ref()?;
        let attach = |view, load, store| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load, store },
            })
        };
        // Demandées par le pipeline du verre, sans usage ici.
        let unused = |view| {
            attach(
                view,
                wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                wgpu::StoreOp::Discard,
            )
        };
        Some(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.liquid_glass_pass"),
            color_attachments: &[
                attach(&background.color, wgpu::LoadOp::Load, wgpu::StoreOp::Store),
                unused(normal),
                unused(indirect),
                unused(specular),
            ],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        }))
    }

    pub(crate) fn ensure_pipelines(&mut self, device: &wgpu::Device, samples: u32) {
        if self.pipelines.iter().any(|(n, _)| *n == samples) {
            return;
        }
        let make =
            |label: &'static str,
             (vs, fs): (&'static str, &'static str),
             write,
             (depth, compare): (bool, wgpu::CompareFunction),
             cull,
             buffers: &'static [Option<wgpu::VertexBufferLayout<'static>>]| {
                let (device, layout, shader) =
                    (device.clone(), self.layout.clone(), self.shader.clone());
                Later::new(move || {
                    pipeline(
                        &device,
                        (label, &layout, buffers),
                        (&shader, vs, fs),
                        &scene_targets(None, write),
                        (Some(depth_state(depth, compare)), cull, samples),
                    )
                })
            };
        let less = (true, wgpu::CompareFunction::Less);
        let sea = |label: &'static str,
                   layout: usize,
                   (vs, fs): (&'static str, &'static str),
                   (write, compare): (bool, wgpu::CompareFunction)| {
            let (device, layout) = (device.clone(), self.sea_layouts[layout].clone());
            Later::new(move || {
                let more = [
                    include_str!("../half.wgsl"),
                    include_str!("sea_data.wgsl"),
                    include_str!("sea.wgsl"),
                ];
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("se_render.sea_shader"),
                    source: wgpu::ShaderSource::Wgsl(liquid_source(&more).into()),
                });
                let spots = [Some(SPOT_FORMAT.into())];
                let scene = scene_targets(None, SceneWrite::Surface);
                pipeline(
                    &device,
                    (label, &layout, &[]),
                    (&shader, vs, fs),
                    if fs == "fs_spot" { &spots } else { &scene },
                    (Some(depth_state(write, compare)), None, samples),
                )
            })
        };
        let sea = if samples > 1 {
            SeaPipelines::Direct(sea("se_render.liquid_sea", 0, ("vs_sea", "fs_sea"), less))
        } else {
            let any = (false, wgpu::CompareFunction::Always);
            SeaPipelines::Split {
                spots: sea("se_render.liquid_sea_spots", 1, ("vs_sea", "fs_spot"), less),
                shown: sea(
                    "se_render.liquid_sea_shown",
                    2,
                    ("vs_shown", "fs_shown"),
                    any,
                ),
            }
        };
        let pipelines = Pipelines {
            sea,
            water: make(
                "se_render.liquid_water",
                ("vs_water", "fs_water"),
                SceneWrite::Surface,
                less,
                None,
                &[],
            ),
            flow: make(
                "se_render.liquid_flow",
                ("vs_flow", "fs_water"),
                SceneWrite::Surface,
                less,
                None,
                &[Some(FLOW_LAYOUT)],
            ),
            closed: make(
                "se_render.liquid_closed",
                ("vs_flow", "fs_water"),
                SceneWrite::Surface,
                less,
                Some(wgpu::Face::Back),
                &[Some(FLOW_LAYOUT)],
            ),
            kept: make(
                "se_render.liquid_kept",
                ("vs_flow", "fs_kept"),
                SceneWrite::Surface,
                less,
                Some(wgpu::Face::Back),
                &[Some(FLOW_LAYOUT)],
            ),
            // Faces arrière : une seule fois par pixel, caméra dedans ou dehors.
            tank: make(
                "se_render.liquid_tank",
                ("vs_tank", "fs_tank"),
                SceneWrite::Surface,
                less,
                Some(wgpu::Face::Front),
                &[],
            ),
            inside: make(
                "se_render.liquid_inside",
                ("vs_screen", "fs_inside"),
                SceneWrite::Filter,
                (false, wgpu::CompareFunction::Always),
                None,
                &[],
            ),
        };
        self.pipelines.push((samples, pipelines));
    }

    /// Ajoute à `jobs` les pipelines pas encore créés.
    pub(crate) fn plan(&self, jobs: &mut Vec<Job>) {
        for (samples, _) in &self.pipelines {
            self.plan_samples(*samples, jobs);
        }
    }

    /// Pipelines des liquides qu'un jeu peut montrer sans prévenir, pour un seul MSAA. Ceux de la
    /// mer, les plus longs de tous à compiler, n'y sont pas : une scène qui en a une les demande
    /// ([`Self::plan_kinds`], [`Self::slots`]), et les préparer « au cas où » figeait les autres.
    pub(crate) fn plan_samples(&self, samples: u32, jobs: &mut Vec<Job>) {
        for (_, p) in self.pipelines.iter().filter(|(n, _)| *n == samples) {
            p.water.plan(jobs);
            p.flow.plan(jobs);
            p.closed.plan(jobs);
            p.kept.plan(jobs);
            p.tank.plan(jobs);
            p.inside.plan(jobs);
        }
    }

    /// Pipelines des sortes de liquides `kinds`.
    pub(crate) fn plan_kinds(&self, samples: u32, kinds: LiquidKinds, jobs: &mut Vec<Job>) {
        for (_, p) in self.pipelines.iter().filter(|(n, _)| *n == samples) {
            for (wanted, slot) in [
                (kinds.tanks, &p.tank),
                (kinds.still, &p.water),
                (kinds.flowing, &p.flow),
                (kinds.flowing, &p.closed),
                (kinds.flowing, &p.kept),
            ] {
                if wanted {
                    slot.plan(jobs);
                }
            }
            if kinds.seas {
                p.sea.slots().iter().for_each(|slot| slot.plan(jobs));
                self.sea.slots().iter().for_each(|slot| slot.plan(jobs));
            }
        }
    }

    /// Pipelines qui dessinent `item`.
    pub(crate) fn slots(
        &self,
        samples: u32,
        item: Item,
        water: &[WaterSurface],
    ) -> Vec<&Later<RenderPipeline>> {
        let Some((_, p)) = self.pipelines.iter().find(|(n, _)| *n == samples) else {
            return Vec::new();
        };
        let Item::Water(i, inside) = item else {
            return vec![&p.tank];
        };
        let mut slots = match water.get(i) {
            Some(w) if w.flowing.is_some() => vec![&p.flow, &p.closed, &p.kept],
            Some(w) if w.living_sea().is_some() => {
                let mut slots = p.sea.slots();
                slots.extend(self.sea.slots());
                slots
            }
            _ => vec![&p.water],
        };
        if inside {
            slots.push(&p.inside);
        }
        slots
    }

    /// Ordre de dessin : étendues d'abord, puis cuves de la plus lointaine à la plus proche.
    /// Sous l'eau, l'étendue qui contient la caméra vient en dernier.
    pub(crate) fn order(
        &self,
        eye: Vec3,
        water: &[WaterSurface],
        tanks: &[TankSurface],
    ) -> Vec<Item> {
        let holds = |i: usize, w: &WaterSurface| {
            let rise = self.rises.get(i).copied().unwrap_or(0.0);
            let d = Vec2::new(eye.x - w.center.x, eye.z - w.center.z).abs() * 2.0;
            let present = w.flowing.is_none() || w.depth > 0.0;
            present
                && d.x < w.size.x
                && d.y < w.size.y
                && eye.y < w.center.y + rise
                && eye.y > w.center.y - w.depth
        };
        let distance = |t: &TankSurface| {
            let half = Vec3::new(t.size.x / 2.0, 0.0, t.size.z / 2.0);
            let nearest = eye.clamp(t.base - half, t.base + half + Vec3::Y * t.size.y);
            nearest.distance(eye)
        };
        let mut order: Vec<Item> = (0..water.len())
            .filter(|i| !holds(*i, &water[*i]))
            .map(|i| Item::Water(i, false))
            .collect();
        let mut by_distance: Vec<(f32, usize)> =
            tanks.iter().map(distance).zip(0..tanks.len()).collect();
        by_distance.sort_by(|a, b| b.0.total_cmp(&a.0));
        order.extend(by_distance.into_iter().map(|(_, i)| Item::Tank(i)));
        order.extend(
            (0..water.len())
                .filter(|i| holds(*i, &water[*i]))
                .map(|i| Item::Water(i, true)),
        );
        order
    }

    /// Regroupe `order` en tours : les liquides qui coulent et ne se touchent pas à l'écran lisent la
    /// même copie de l'image. Ceux qui n'ont rien à dessiner sont retirés.
    pub(crate) fn rounds(&self, mut order: Vec<Item>, view_proj: Mat4) -> Vec<Round> {
        let flow = |item: &Item| match item {
            Item::Water(i, false) => match self.waters.get(*i) {
                Some(Shape::Flow(keys)) => Some(keys),
                _ => None,
            },
            _ => None,
        };
        order.retain(|item| flow(item).is_none_or(|keys| !keys.is_empty()));
        if self.reuses {
            // Rien n'est relu sous eux : un seul tour.
            return vec![Round {
                items: order,
                areas: None,
            }];
        }
        let places: Vec<_> = (order.iter())
            .map(|item| {
                let meshes = flow(item)?.iter().filter_map(|k| self.flows.get(k));
                Place::of(view_proj, meshes.flat_map(|m| m.pieces.iter().copied()))
            })
            .collect();
        let size = self.background.as_ref().map(|b| b.size);
        let mut rounds: Vec<Round> = Vec::new();
        for ((item, turn), place) in order.into_iter().zip(turns(&places)).zip(&places) {
            // Un tour ne dépasse jamais le dernier de plus d'un.
            if turn >= rounds.len() {
                rounds.push(Round {
                    areas: Some(Vec::new()),
                    ..Round::default()
                });
            }
            let round = &mut rounds[turn];
            round.items.push(item);
            match (place, size) {
                (Some(place), Some(size)) => {
                    if let Some(areas) = &mut round.areas {
                        for area in place.pieces.iter().filter_map(|p| pixels(p.rect, size)) {
                            add_area(areas, area);
                        }
                    }
                }
                _ => round.areas = None,
            }
        }
        rounds
    }

    /// Hauteur de la plus haute étendue de `water`, vagues comprises ; `None` si un liquide qui
    /// coule n'a pas de niveau.
    pub(crate) fn highest(water: &[WaterSurface]) -> Option<f32> {
        let still = water.iter().all(|w| w.flowing.is_none());
        let top = water.iter().map(|w| w.center.y + w.crest());
        top.reduce(f32::max).filter(|_| still)
    }

    /// Ciel que reflètent les étendues de `water` à l'écran, vues du dessus ; à défaut, celui des
    /// liquides versés.
    pub(crate) fn mirrors_sky(view_proj: Mat4, eye: Vec3, water: &[WaterSurface]) -> Mirror {
        let frustum = Frustum::from_view_proj(view_proj);
        let shown = |w: &&WaterSurface| {
            // Un liquide qui coule n'a pas de niveau : ses maillages sont déjà triés.
            if let Some(flow) = &w.flowing {
                return !flow.drops && !flow.meshes.is_empty();
            }
            let half = Vec3::new(w.size.x / 2.0, w.crest(), w.size.y / 2.0);
            eye.y > w.center.y - half.y && frustum.aabb(w.center, half) != Side::Outside
        };
        // Dès 3 m/s, les rides couchent les reflets de plus de cinq degrés.
        let rough = |w: &WaterSurface| w.living_sea().is_some_and(|s| s.now.wind.length() > 3.0);
        let (mut any, mut all_rough) = (false, true);
        for w in water.iter().filter(shown) {
            any = true;
            all_rough &= rough(w);
        }
        match (any, all_rough) {
            (false, _) => {
                let poured = |w: &WaterSurface| {
                    (w.flowing.as_ref()).is_some_and(|f| f.drops && !f.meshes.is_empty())
                };
                if water.iter().any(poured) {
                    Mirror::Around
                } else {
                    Mirror::None
                }
            }
            (true, false) => Mirror::Still,
            (true, true) => Mirror::Rough,
        }
    }

    /// Copie l'image et sa profondeur, que les liquides relisent. `specular` : couleur du
    /// reflet et part laissée aux rayons. `indirect` : reflet déjà compris dans l'image. `areas` : ce
    /// qui a changé depuis la copie précédente ; `None` pour tout copier.
    pub(crate) fn copy_image(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (color, readable_depth, specular, indirect): (
            &wgpu::TextureView,
            &wgpu::TextureView,
            &wgpu::TextureView,
            &wgpu::TextureView,
        ),
        areas: Option<&[Area]>,
    ) {
        let Some(background) = &self.background else {
            return;
        };
        let Some(first) = background.levels.first() else {
            return;
        };
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let copy_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.liquid_copy_group"),
            layout: &self.copy_layout,
            entries: &[
                texture(0, color),
                texture(1, readable_depth),
                texture(2, specular),
                texture(3, indirect),
            ],
        });
        let whole = areas.is_none();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.liquid_copy_pass"),
            color_attachments: &[copied(&background.color, whole), copied(first, whole)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.copy);
        pass.set_bind_group(0, &copy_group, &[]);
        fill(&mut pass, background.size, areas, 1);
    }

    /// Réduit la profondeur que [`Self::copy_image`] vient de copier, dans les mêmes `areas` : les
    /// reflets la traversent à grands pas.
    pub(crate) fn reduce_image(&self, encoder: &mut wgpu::CommandEncoder, areas: Option<&[Area]>) {
        let Some(background) = &self.background else {
            return;
        };
        let levels = background.finer.iter().zip(&background.levels[1..]);
        for (n, (finer, level)) in (1..).zip(levels) {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("se_render.liquid_nearest_pass"),
                color_attachments: &[copied(level, areas.is_none())],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.nearest);
            pass.set_bind_group(0, finer, &[]);
            fill(&mut pass, background.size, areas, 1 << (2 * n));
        }
    }

    /// Dessine les liquides d'un tour ; [`Self::copy_image`] et
    /// [`Self::reduce_image`] doivent venir juste avant.
    pub(crate) fn draw(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (shared, clouds, sky, around): (
            &wgpu::BindGroup,
            &wgpu::BindGroup,
            &SkyMirror<'_>,
            Option<&wgpu::TextureView>,
        ),
        round: &[Item],
        targets: &LiquidTargets<'_>,
    ) {
        let (Some(background), Some(tables), Some((_, pipelines))) = (
            &self.background,
            &self.tables,
            self.pipelines.iter().find(|(n, _)| *n == targets.msaa),
        ) else {
            return;
        };
        let texture = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let image_group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.liquid_image_group"),
            layout: &self.image_layout,
            entries: &[
                texture(0, &background.color),
                texture(1, &background.depth),
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                texture(3, tables),
                texture(4, &self.wakes),
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: sky.uniform.as_entire_binding(),
                },
                texture(6, sky.air),
                texture(8, sky.layer),
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: wgpu::BindingResource::Sampler(sky.sampler),
                },
                texture(10, around.unwrap_or(&self.nothing_around)),
                texture(
                    11,
                    match &self.kept {
                        Some(kept) if self.reuses => &kept.view,
                        _ => targets.before.unwrap_or(&self.nothing_before),
                    },
                ),
            ],
        });
        for item in round {
            if let (Item::Water(index, _), SeaPipelines::Split { spots, .. }) =
                (item, &pipelines.sea)
                && let Some(Shape::Sea(rank)) = self.waters.get(*index)
            {
                (self.sea).draw_spots(encoder, targets.depth, spots.get(), shared, *rank);
            }
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.liquid_pass"),
            color_attachments: targets.attachments,
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, shared, &[]);
        pass.set_bind_group(2, &image_group, &[]);
        pass.set_bind_group(3, clouds, &[]);
        for item in round {
            self.draw_item(&mut pass, pipelines, *item);
        }
    }

    fn draw_flows(&self, pass: &mut wgpu::RenderPass<'_>, keys: &[usize]) {
        for flow in keys.iter().filter_map(|k| self.flows.get(k)) {
            pass.set_vertex_buffer(0, flow.vertices.slice(..));
            pass.set_index_buffer(flow.indices.slice(..), wgpu::IndexFormat::Uint16);
            pass.draw_indexed(0..flow.mesh.indices.len() as u32, 0, 0..1);
        }
    }

    fn draw_item(&self, pass: &mut wgpu::RenderPass<'_>, pipelines: &Pipelines, item: Item) {
        let index = match item {
            Item::Water(i, _) => i,
            Item::Tank(i) => self.waters.len() + i,
        };
        let Some((_, group)) = self.items.get(index) else {
            return;
        };
        pass.set_bind_group(1, group, &[]);
        match item {
            Item::Water(_, inside) => {
                if inside {
                    pass.set_pipeline(pipelines.inside.get());
                    pass.draw(0..3, 0..1);
                }
                match self.waters.get(index) {
                    Some(Shape::Grid(count)) => {
                        pass.set_pipeline(pipelines.water.get());
                        pass.draw(0..*count, 0..1);
                    }
                    Some(Shape::Sea(rank)) => match &pipelines.sea {
                        SeaPipelines::Direct(sea) => {
                            pass.set_pipeline(sea.get());
                            self.sea.draw(pass, *rank);
                        }
                        SeaPipelines::Split { shown, .. } => {
                            pass.set_pipeline(shown.get());
                            self.sea.draw_shown(pass, *rank);
                        }
                    },
                    Some(Shape::Flow(keys)) => {
                        let closed = self.closed.get(index).is_some_and(|c| *c);
                        let still = self.reuses && self.kept.as_ref().is_some_and(|k| k.still);
                        let pipeline = if closed && still {
                            &pipelines.kept
                        } else if closed {
                            &pipelines.closed
                        } else {
                            &pipelines.flow
                        };
                        pass.set_pipeline(pipeline.get());
                        self.draw_flows(pass, keys);
                    }
                    None => {}
                }
            }
            Item::Tank(_) => {
                pass.set_pipeline(pipelines.tank.get());
                pass.draw(0..36, 0..1);
            }
        }
    }
}

/// Sillages les plus proches de l'œil, comme le shader les lit : nombre, étendue de la table,
/// trois lignes par sillage.
fn wake_rows(field: Option<&WakeField>, eye: Vec3) -> (f32, Vec2, [[[f32; 4]; 3]; MAX_WAKES]) {
    let mut rows = [[[0.0; 4]; 3]; MAX_WAKES];
    let Some(field) = field else {
        return (0.0, Vec2::ONE, rows);
    };
    let eye = Vec2::new(eye.x, eye.z);
    let mut trails: Vec<&WakeTrail> = field.trails.iter().collect();
    trails.sort_by(|a, b| {
        a.at.distance_squared(eye)
            .total_cmp(&b.at.distance_squared(eye))
    });
    trails.truncate(MAX_WAKES);
    for (row, t) in rows.iter_mut().zip(&trails) {
        *row = [
            [t.at.x, t.at.y, t.ahead.x, t.ahead.y],
            [t.curve, t.speed, t.amplitude, t.layer],
            [
                t.reach.max(0.1),
                t.length.max(0.1),
                t.width.max(0.1),
                field.table.zoom,
            ],
        ];
    }
    (trails.len() as f32, field.table.extent, rows)
}

/// Hauteur et pentes (vers l'arrière, de côté) de chaque point de la table, en demi-flottants.
fn wake_slopes(table: &WakeTable) -> Vec<[u16; 4]> {
    let [columns, rows, layers] = table.size.map(|n| n as usize);
    let cells = Vec2::new((columns.max(2) - 1) as f32, (rows.max(2) - 1) as f32);
    let mut out = Vec::with_capacity(columns * rows * layers);
    for layer in 0..layers {
        let part = (table.zoom * 0.5f32.powi(layer as i32)).min(1.0);
        let pitch = table.extent * part / cells;
        let at = |c: usize, r: usize| {
            let index = (layer * rows + r) * columns + c;
            table.heights.get(index).copied().unwrap_or(0.0)
        };
        for r in 0..rows {
            for c in 0..columns {
                let (c0, c1) = (c.saturating_sub(1), (c + 1).min(columns - 1));
                let along = (at(c1, r) - at(c0, r)) / ((c1 - c0).max(1) as f32 * pitch.x);
                // Le sillage est symétrique : la pente de côté est nulle sur l'axe.
                let side = if r == 0 {
                    0.0
                } else {
                    let r1 = (r + 1).min(rows - 1);
                    (at(c, r1) - at(c, r - 1)) / ((r1 + 1 - r) as f32 * pitch.y)
                };
                out.push([at(c, r), along, side, 0.0].map(to_half));
            }
        }
    }
    out
}

/// Demi-flottant le plus proche ; les valeurs trop petites deviennent zéro.
pub(super) fn to_half(x: f32) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let size = x.abs().min(65504.0);
    if size < 6.2e-5 || size.is_nan() {
        return sign;
    }
    let rounded = size.to_bits() + 0x1000;
    sign | ((rounded >> 13) - (112 << 10)) as u16
}

fn wake_texture(gpu: &GpuContext, size: [u32; 3], texels: &[[u16; 4]]) -> wgpu::TextureView {
    gpu.device
        .create_texture_with_data(
            &gpu.queue,
            &wgpu::TextureDescriptor {
                label: Some("se_render.wake_table"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: size[2],
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytemuck::cast_slice(texels),
        )
        .create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        })
}

fn metal(look: &LiquidLook) -> f32 {
    if look.metal { 1.0 } else { 0.0 }
}

pub(super) fn pipeline(
    device: &wgpu::Device,
    (label, layout, buffers): (
        &str,
        &wgpu::PipelineLayout,
        &[Option<wgpu::VertexBufferLayout<'_>>],
    ),
    (shader, vs, fs): (&wgpu::ShaderModule, &str, &str),
    targets: &[Option<wgpu::ColorTargetState>],
    (depth, cull, samples): (Option<wgpu::DepthStencilState>, Option<wgpu::Face>, u32),
) -> RenderPipeline {
    debug_assert!(depth.as_ref().is_none_or(|d| d.format == DEPTH_FORMAT));
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some(vs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers,
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: cull,
                ..Default::default()
            },
            depth_stencil: depth,
            multisample: wgpu::MultisampleState {
                count: samples,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets,
            }),
            multiview_mask: None,
            cache: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uniform_matches_the_shader() {
        assert_eq!(
            std::mem::size_of::<LiquidUniform>(),
            64 + 16 * 8 + 48 * 8 + 1024
        );
    }

    #[test]
    fn liquids_apart_on_screen_share_a_turn() {
        let rect = |x: f32| {
            let around = (Vec3::new(x, 0.0, 0.0), Vec3::new(x + 0.2, 0.2, 0.2));
            Place::of(Mat4::IDENTITY, std::iter::once(around))
        };
        assert_eq!(turns(&[rect(-0.9), rect(-0.5), rect(0.0)]), [0, 0, 0]);
        // Le troisième recouvre le premier, le quatrième recouvre le troisième.
        let chained = [rect(0.0), rect(0.5), rect(0.1), rect(0.25)];
        assert_eq!(turns(&chained), [0, 0, 1, 2]);
        // Une étendue sans place connue passe seule, avant et après les autres.
        assert_eq!(turns(&[rect(0.0), None, rect(0.5)]), [0, 1, 2]);
    }

    /// Vingt flaques côte à côte, vues de biais : deux tours au plus, au lieu de neuf. Un liquide haut
    /// placé devant une autre flaque attend toujours son tour.
    #[test]
    fn puddles_side_by_side_share_a_turn() {
        let view_proj =
            glam::camera::rh::proj::directx::perspective_infinite(1.0, 16.0 / 9.0, 0.05)
                * glam::camera::rh::view::look_at_mat4(
                    Vec3::new(0.0, 0.32, -0.42),
                    Vec3::new(0.0, 0.0, -0.01),
                    Vec3::Y,
                );
        let place = |x: f32, z: f32, tall: f32| {
            let at = Vec3::new(x, 0.005, z) * Vec3::new(0.094, 1.0, 0.094);
            let half = Vec3::new(0.04, 0.0, 0.04);
            let around = (at - half, at + half + Vec3::Y * tall);
            Place::of(view_proj, std::iter::once(around))
        };
        let puddles: Vec<_> = (0..20)
            .map(|n| place((n % 5) as f32 - 2.0, 1.5 - (n / 5) as f32, 0.002))
            .collect();
        let turns_of = turns(&puddles);
        assert!(turns_of.iter().all(|t| *t < 2), "{turns_of:?}");
        assert_eq!(
            turns(&[place(0.0, 1.0, 0.002), place(0.0, 0.0, 0.15)]),
            [0, 1]
        );
    }

    /// Une goutte tombée loin d'une flaque ne l'agrandit pas ; au-delà du nombre suivi, tout reste
    /// couvert.
    #[test]
    fn a_far_drop_does_not_widen_a_puddle() {
        let mut mesh = FlowMesh::default();
        let mut square = |x: f32, z: f32, side: f32| {
            let first = mesh.vertices.len() as u16;
            for (dx, dz) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                mesh.vertices.push(FlowVertex {
                    position: [x + dx * side, 0.0, z + dz * side],
                    ..FlowVertex::default()
                });
            }
            (mesh.indices).extend([0, 1, 2, 2, 1, 3].map(|n| first + n));
            pieces(&mesh)
        };
        assert_eq!(square(0.0, 0.0, 0.08).len(), 1);
        let two = square(1.0, 0.5, 0.004);
        assert_eq!(two.len(), 2);
        assert!((two[0].1 - two[0].0).abs_diff_eq(Vec3::new(0.08, 0.0, 0.08), 1e-6));
        for n in 0..60 {
            square((n % 10) as f32 * 0.1, 0.1 + (n / 10) as f32 * 0.1, 0.002);
        }
        let many = square(0.5, 0.9, 0.002);
        assert_eq!(many.len(), PIECES);
        for v in &mesh.vertices {
            let at = Vec3::from_array(v.position);
            assert!((many.iter()).any(|b| at.cmpge(b.0).all() && at.cmple(b.1).all()));
        }
    }

    /// Deux zones qui se touchent n'en font qu'une, et celle qui les relie les réunit toutes.
    #[test]
    fn touching_areas_become_one() {
        let area = |a: u32, b: u32| Area {
            low: [a, 0],
            high: [b, 10],
        };
        let mut areas = Vec::new();
        for (a, b) in [(0, 10), (20, 30), (40, 50), (8, 22)] {
            add_area(&mut areas, area(a, b));
        }
        areas.sort_by_key(|a| a.low[0]);
        assert_eq!(areas, [area(0, 30), area(40, 50)]);
    }

    /// Deux flaques côte à côte ne recopient aucun pixel deux fois, et tous les niveaux réduits
    /// gardent au moins un pixel dans l'image.
    #[test]
    fn what_changed_is_copied_once() {
        let size = (1921, 1079);
        let left = pixels((Vec2::new(-0.5, -0.2), Vec2::new(0.1, 0.3)), size).unwrap();
        let right = pixels((Vec2::new(0.1 + ASIDE, -0.2), Vec2::new(3.0, 0.3)), size).unwrap();
        assert!(left.high[0] <= right.low[0]);
        assert_eq!(right.high[0], size.0);
        assert!(left.low[1] < left.high[1]);
        assert_eq!(pixels((Vec2::splat(1.5), Vec2::splat(2.0)), size), None);
        for n in 0..6 {
            let side = 1 << (2 * n);
            let small = ((size.0 / side).max(1), (size.1 / side).max(1));
            let area = right.reduced(side, small);
            assert_eq!(area.high[0], small.0, "{area:?}");
            assert!(area.low[0] < area.high[0] && area.low[1] < area.high[1]);
        }
    }

    #[test]
    fn a_box_behind_the_eye_has_no_place_on_screen() {
        let view_proj = glam::camera::rh::proj::directx::perspective_infinite(1.0, 1.0, 0.1)
            * glam::camera::rh::view::look_at_mat4(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        let ahead = (Vec3::new(-1.0, -1.0, -6.0), Vec3::new(1.0, 1.0, -5.0));
        let (low, high) = on_screen(view_proj, ahead).unwrap().rect;
        assert!(low.x < 0.0 && high.x > 0.0 && high.x < 1.0, "{low} {high}");
        let around = (Vec3::splat(-1.0), Vec3::splat(1.0));
        assert_eq!(on_screen(view_proj, around), None);
    }

    #[test]
    fn half_floats_are_the_nearest() {
        for (x, bits) in [
            (0.0, 0),
            (1.0, 0x3C00),
            (-2.0, 0xC000),
            (0.333_251_95, 0x3555),
            (65504.0, 0x7BFF),
            (1e9, 0x7BFF),
        ] {
            assert_eq!(to_half(x), bits, "{x}");
        }
    }

    #[test]
    fn tables_keep_the_laws() {
        let look = LiquidLook::new(1.33, |d| [(-d).exp(); 3], |d| [d.min(1.0); 3], None);
        let [depth, glow, _] = *look.rows;
        for i in 0..LUT_SIZE {
            let d = 1e-5 * (i as f32 * 0.5).exp2();
            if d < 50.0 {
                assert!((depth[i][0] - d).abs() < 1e-3 * d + 1e-6, "{d}");
            }
            assert!((glow[i][1] - d.min(1.0)).abs() < 1e-6);
        }
    }
}
