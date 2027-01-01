//! Phase 149 : image de référence. Path tracer complet sur le GPU (`trace.wgsl`), partagé par
//! les captures (`render_reference`) et par le mode `path_tracing` du ray tracing (phase 104).
//!
//! La scène vue par les rayons est rangée dans quelques tampons : une instance par objet de la
//! TLAS (matériau compris), les maillages, les textures de couleur, les lampes et le ciel.
//! Aucune extension autre que la requête de rayons n'est demandée.
//!
//! Limites connues, comptées dans [`ReferenceStats`] ou écrites dans `docs/lumiere.md` : objets
//! animés par un squelette, herbe, particules et brouillard absents ; shaders de matériau
//! personnalisés, peau, tissu et cheveux rendus avec le matériau standard ; lumière d'une
//! source ponctuelle à travers un verre qui ne concentre rien (vitre plate) en ligne droite ; les
//! autres, l'eau et le métal poli sont calculés par photons (phase 212, `three::caustics`).

pub(crate) mod cache;
pub(crate) mod fitted;
pub(crate) mod meter;
mod sky;
mod tree;

use crate::three::pipelines::{ComputePipeline, Job, Later};
use crate::three::raytrace::LightFilters;
use std::collections::HashMap;

use glam::{Mat3, Mat4, Vec3};
use wgpu::util::DeviceExt;

use super::brdf;
use super::caustics::{self, CausticScene, CausticsRaw, Launch, WATER_ROWS};
use super::ies::LightProfile;
use super::lamp::{LAMP_WGSL, RayLamps};
use super::light::DirectionalLight;
use super::lighting::PointLight;
use super::living::{LIVING_WGSL, LivingLook, Nature};
use super::material::OverrideGpu;
use super::panes::{MOST_PANES, PANES_WGSL, PaneRaw};
use super::post::{AntiAliasing, PostSettings, ThinLens};
use super::raytrace::SceneTlas;
use super::renderer::MaterialUniform;
use crate::GpuContext;
use cache::LightCache;
use fitted::{Features, Fit, Fitted};
pub(crate) use sky::{SKY_LOOKUP_WGSL, SkyTable};
use tree::Source;

/// Mots d'un sommet ([`super::Vertex3d`]).
const VERTEX_WORDS: u64 = 8;
/// Lampes ponctuelles envoyées au plus.
const MAX_LIGHTS: usize = 4096;

/// Réglages d'une image de référence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathTraceSettings {
    /// Échantillons par pixel (quatre fois plus = deux fois moins de grain).
    pub samples: u32,
    /// Rebonds de lumière après l'éclairage direct.
    pub bounces: u32,
}

impl Default for PathTraceSettings {
    fn default() -> Self {
        Self {
            samples: 256,
            // Dans une pièce claire, chaque rebond garde les quatre cinquièmes de la lumière : après
            // huit, il en manquait encore un cinquième.
            bounces: 32,
        }
    }
}

impl PathTraceSettings {
    /// Rebonds au plus.
    pub const MAX_BOUNCES: u32 = 64;
    /// Échantillons par pixel au plus.
    pub const MAX_SAMPLES: u32 = 65_536;
}

/// Réglages d'image d'une référence : la lumière vient du path tracer, le reste (exposition,
/// tone mapping, étalonnage) ne change pas. Les effets que la référence remplace sont coupés :
/// l'image tramée dessous n'est pas montrée.
pub(crate) fn reference_post(post: &PostSettings, settings: PathTraceSettings) -> PostSettings {
    let mut s = post.clone();
    s.ray_tracing.enabled = true;
    s.ray_tracing.path_tracing = true;
    s.ray_tracing.denoise = false;
    s.ray_tracing.path_bounces = settings.bounces.min(PathTraceSettings::MAX_BOUNCES);
    s.ray_tracing.path_max_samples = settings.samples.clamp(1, PathTraceSettings::MAX_SAMPLES);
    s.anti_aliasing = AntiAliasing::None;
    s.msaa = 1;
    s.render_scale = 1.0;
    s.sharpen = 0.0;
    s.shadows.enabled = false;
    s.contact_shadows.enabled = false;
    s.ssao.enabled = false;
    s.ssr.enabled = false;
    s.gi.enabled = false;
    s.reflections.enabled = false;
    s.lueur.enabled = false;
    s.myriade.enabled = false;
    s.motion_blur.enabled = false;
    // Tous les objets, en détail complet : même ceux que la caméra ne voit pas éclairent.
    s.culling.enabled = false;
    s.culling.hlod_distance = 0.0;
    s.budget.enabled = false;
    s
}

/// Matériau d'un maillage, gardé côté CPU pour la référence.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MeshSurface {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub roughness: f32,
    pub emissive: [f32; 3],
    /// Peau, œil, poils ou dents (phase 193).
    pub nature: Nature,
    /// Vitre, pneu, cuir : se salit sans s'user (phase 206).
    pub only_soils: bool,
    /// Image du modèle utilisée comme texture de couleur.
    pub texture: Option<usize>,
}

/// Cartes d'un maillage : matière telle que `pbr.wgsl` la lit, puis place du relief, de la
/// surface et de l'émission dans les textures du modèle.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MeshMaps {
    pub uniform: MaterialUniform,
    pub textures: [Option<usize>; 3],
}

/// Cartes d'une instance, avec leurs données sur le GPU.
pub(crate) struct SceneMaps<'a> {
    pub maps: &'a MeshMaps,
    /// Tangentes, couleurs et second jeu de coordonnées.
    pub detail: &'a wgpu::Buffer,
    pub textures: [Option<&'a wgpu::Texture>; 3],
}

/// Maillage d'une instance : tampons du GPU et matériau.
pub(crate) struct SceneMesh<'a> {
    /// Identité du maillage (modèle, n°).
    pub key: (u32, usize),
    pub vertices: wgpu::BufferSlice<'a>,
    pub indices: wgpu::BufferSlice<'a>,
    pub texture: Option<&'a wgpu::Texture>,
    pub surface: MeshSurface,
    pub maps: Option<SceneMaps<'a>>,
}

impl<'a> SceneMesh<'a> {
    /// Textures lues (place dans le modèle, texture) : couleur, relief, surface, émission.
    fn images(&self) -> [Option<(usize, &'a wgpu::Texture)>; 4] {
        let map = |k: usize| {
            let maps = self.maps.as_ref()?;
            maps.maps.textures[k].zip(maps.textures[k])
        };
        [
            self.surface.texture.zip(self.texture),
            map(0),
            map(1),
            map(2),
        ]
    }
}

/// Un objet de la TLAS, dans l'ordre de ses numéros.
pub(crate) struct SceneInstance<'a> {
    pub mesh: SceneMesh<'a>,
    pub transform: Mat4,
    pub tint: [f32; 4],
    /// Matériau d'instance et shader de surface transparent.
    pub material: Option<OverrideGpu>,
    pub transparent: bool,
    /// Matériau que la référence remplace par le modèle standard : « ultra » garde le rendu
    /// ordinaire de cet objet.
    pub approximate: bool,
    /// Surface d'une lampe : ne brille que du côté de ses normales.
    pub lamp: bool,
    /// Maillage ouvert : une vitre y est une feuille, pas un bloc de verre.
    pub open: bool,
    /// Matière découpée par l'alpha de sa texture.
    pub cut: bool,
    /// Matière vernie : « ultra » garde aussi son rendu ordinaire.
    pub coated: bool,
    /// Phase 212 : lumières lancées en photons à travers lui (`caustics::CASTS_SUN`…).
    pub casts: u32,
    /// Aspect de la peau, des yeux et des cheveux (phase 193).
    pub living: Option<LivingLook>,
    /// Place de sa carte d'usure (phase 206).
    pub wear: Option<u32>,
    /// Rayon et centre de la boîte de l'objet dans le monde (choix des sources).
    pub radius: f32,
    pub center: Vec3,
}

/// Ciel de la scène.
pub(crate) enum Background<'a> {
    /// Couleur uniforme.
    Color([f32; 3]),
    /// Ciel physique : uniforme de `nature/common.wgsl` et empreinte de son contenu.
    Sky(&'a wgpu::Buffer, u64),
}

/// Lumière et environnement d'une image.
pub(crate) struct SceneLight<'a> {
    pub sun: DirectionalLight,
    /// Diamètre apparent du soleil, en degrés.
    pub sun_degrees: f32,
    pub points: &'a [PointLight],
    pub profiles: &'a [LightProfile],
    pub background: Background<'a>,
    pub snow: f32,
    /// Phase 206 : tampon des matériaux de l'image tramée, qui contient les cartes d'usure, et
    /// nombre qui change avec elles.
    pub worn: (&'a wgpu::Buffer, u64),
    /// Voir [`crate::Frame3d::drawn_light`].
    pub drawn_light: f32,
    /// Phase 212 : surfaces qui concentrent la lumière.
    pub caustics: Option<CausticLight>,
    /// Vitres plates qui renvoient le soleil (vide pour l'image de référence).
    pub panes: Vec<PaneRaw>,
}

/// Lumière lancée en photons dans une image.
pub(crate) struct CausticLight {
    pub scene: CausticScene,
    /// Lignes de `water_lets`.
    pub rows: [[f32; 4]; WATER_ROWS],
    /// Photons rangés dans le monde (image de référence) au lieu de l'écran.
    pub world: bool,
    /// L'eau bouge : son mouvement fait repartir l'image de référence.
    pub moves: bool,
}

/// Point de vue et tirages d'un calcul.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TraceRequest {
    pub view_proj: Mat4,
    pub camera: Vec3,
    pub size: (u32, u32),
    /// Échantillons déjà accumulés.
    pub done: u32,
    /// Échantillons à ajouter.
    pub samples: u32,
    pub bounces: u32,
    /// Luminance maximale d'un échantillon (0 = aucune limite, exact).
    pub clamp: f32,
    /// Phase 151 : tirages répartis entre images et pixels voisins (`cs_light` seulement).
    pub stratified: bool,
    /// Phase 151 : lit et remplit le cache de lumière (`cs_light` seulement).
    pub cached: bool,
    /// Phase 151 : tirages réemployés entre pixels et entre images (`cs_light` seulement).
    pub reuse: Option<Reuse>,
    /// Phase 151 : sources proches et puissantes tirées en priorité (`cs_light` seulement).
    pub guided: bool,
    /// Phase 186 : rebonds tirés aussi vers la lumière déjà trouvée (`cs_light`, avec `cached`).
    pub aimed: bool,
    /// Phase 210 : objectif réel (`cs_trace` seulement).
    pub lens: Option<ThinLens>,
}

/// Vues nécessaires au réemploi des tirages (`reuse.wgsl`).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Reuse {
    pub steady_view_proj: Mat4,
    pub prev_view_proj: Mat4,
    pub prev_camera: Vec3,
    /// Les réservoirs de l'image précédente sont remplis.
    pub known: bool,
}

/// Textures et tampons propres à `cs_light`.
pub(crate) struct LightTargets<'a> {
    /// Diffus, reflet, lumière de la surface, repère (voir `raytrace/light.wgsl`).
    pub outputs: [&'a wgpu::TextureView; 4],
    /// Pixels à éclairer ; un seul texel : tous.
    pub plan: &'a wgpu::TextureView,
    /// Repère de l'image précédente et vitesse des objets (un seul texel : inconnue).
    pub past_guide: &'a wgpu::TextureView,
    pub velocity: &'a wgpu::TextureView,
    /// Réservoirs de l'image précédente, puis de celle-ci.
    pub reservoirs: [&'a wgpu::Buffer; 2],
    /// Des pixels sont laissés de côté : ceux à éclairer sont rangés dans cette liste.
    pub list: Option<&'a LitList>,
}

/// Pixels à éclairer, écrits par `cs_surface` et lus par `cs_light`.
pub(crate) struct LitList {
    pixels: wgpu::Buffer,
    /// Groupes à lancer, recopiés de l'en-tête de `pixels`.
    groups: wgpu::Buffer,
}

/// Mots avant les pixels (`LIST_HEAD`).
const LIST_HEAD: u64 = 4;
/// Rangées de groupes (`LIST_ROWS`).
const LIST_ROWS: u32 = 8;

impl LitList {
    pub(crate) fn new(device: &wgpu::Device, (width, height): (u32, u32)) -> Self {
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            pixels: buffer(
                "se_render.light_list",
                (LIST_HEAD + u64::from(width) * u64::from(height)) * 4,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            ),
            groups: buffer("se_render.light_groups", 12, wgpu::BufferUsages::INDIRECT),
        }
    }
}

/// Octets d'un réservoir par pixel (`RESERVOIR_WORDS`).
pub(crate) const RESERVOIR_BYTES: u64 = 24;

/// Contenu de la scène de référence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize)]
pub struct ReferenceStats {
    /// Objets vus par les rayons.
    pub instances: u32,
    /// Objets lumineux tirés comme sources.
    pub emitters: u32,
    /// Lampes ponctuelles.
    pub lights: u32,
    /// Objets de la scène absents de la référence (animés par un squelette ou des formes).
    pub skipped: u32,
    /// Objets rendus avec le matériau standard au lieu du leur (shader personnalisé, peau,
    /// tissu, cheveux, aplats).
    pub simplified: u32,
}

/// Taille d'une case du cache de lumière par mètre de distance à la caméra.
const CACHE_CELL: f32 = 0.02;
/// Au-delà, les lampes sont tirées par leur arbre au lieu d'être toutes comparées (même nombre que
/// `direct_ideal` de `trace.wgsl`).
const MANY_LAMPS: u32 = 64;
/// Demi-taille donnée à une lampe dans l'arbre (m) : une surface qui la touche ne l'attire pas à
/// l'infini.
const LAMP_HALF: f32 = 0.25;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct InstanceRaw {
    rows: [[f32; 4]; 3],
    normal: [[f32; 4]; 3],
    tint: [f32; 4],
    base_color: [f32; 4],
    emissive: [f32; 4],
    params: [f32; 4],
    mesh: [u32; 4],
    texture: [u32; 4],
    material: OverrideGpu,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ParamsRaw {
    inv_view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky: [f32; 4],
    size: [u32; 4],
    scene: [u32; 4],
    misc: [f32; 4],
    cache: [f32; 4],
    steady_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    prev_camera: [f32; 4],
    rays: [u32; 4],
    water: [[f32; 4]; WATER_ROWS],
    lens: [[f32; 4]; 3],
    pane_count: [u32; 4],
    panes: [PaneRaw; MOST_PANES],
    brdf_table: [[u32; 4]; 264],
}

/// Géométrie et textures rassemblées, valables tant que la liste des maillages ne change pas.
struct Pool {
    key: u64,
    geometry: wgpu::Buffer,
    texels: wgpu::Buffer,
    /// (premier mot des sommets, premier mot des indices, triangles, premier mot des cartes).
    meshes: HashMap<(u32, usize), [u32; 4]>,
    /// (premier texel, largeur, hauteur) par (modèle, image).
    textures: HashMap<(u32, usize), [u32; 3]>,
}

/// Scène prête à tracer.
struct Scene {
    instances: wgpu::Buffer,
    lights: wgpu::Buffer,
    sky: wgpu::Buffer,
    /// Matériaux de l'image tramée, où sont les cartes d'usure.
    worn: wgpu::Buffer,
    params: ParamsRaw,
    /// Première ligne des arbres : objets lumineux, lampes (0 : pas d'arbre).
    trees: [f32; 2],
    /// Parties de `trace.wgsl` dont elle a besoin.
    features: Features,
    key: u64,
    /// Objets marqués `casts` : numéro et drapeaux écrits.
    marks: Vec<(u32, u32)>,
    caustics: Option<CausticLight>,
}

/// Tampons des photons.
struct PhotonBuffers {
    uniform: wgpu::Buffer,
    /// Paramètres de scène du lancer : ceux de l'éclairage partent dans le même envoi.
    params: wgpu::Buffer,
    /// Table des photons rangés dans le monde, créée à la première image de référence.
    cells: Option<wgpu::Buffer>,
    no_depth: wgpu::TextureView,
}

/// Path tracer de référence.
pub(crate) struct ReferenceTracer {
    programs: TracePrograms,
    /// Phase 173 : éclairage taillé pour la scène.
    fitted: Fitted,
    /// Image de référence et luxmètre, sans et avec photons.
    exact: [ExactPrograms; 2],
    params: wgpu::Buffer,
    photons: PhotonBuffers,
    pool: Option<Pool>,
    scene: Option<Scene>,
    /// Voir [`Self::things_key`].
    things: u64,
    pub cache: LightCache,
    pub stats: ReferenceStats,
}

/// Quand une exécution de `cs_light` prend son pixel suivant. Avec les subgroups, celles qui
/// avancent ensemble attendent d'être un quart : des pixels voisins partent alors du même pas.
fn relay(together: bool) -> &'static str {
    if together {
        "var<private> lanes: u32;
        fn takes_pixel(busy: bool) -> bool {
            if lanes == 0u {
                lanes = subgroupAdd(1u);
            }
            let idle = subgroupAdd(u32(!busy));
            let following = subgroupAdd(u32(busy));
            return !busy && (idle * 4u >= lanes || following == 0u);
        }"
    } else {
        "fn takes_pixel(busy: bool) -> bool {
            return !busy;
        }"
    }
}

/// Source du path tracer avec les formules communes au rendu temps réel.
/// `throws` : avec le lancer des photons.
fn trace_source(reuse: bool, features: Features, throws: bool, together: bool) -> String {
    let caustics = if features.has(Features::CAUSTICS) {
        caustics::trace_part(throws)
    } else {
        caustics::NO_PHOTONS.to_owned()
    };
    se_shader::compose(include_str!("trace.wgsl"), None)
        .replacen("//#override", brdf::OVERRIDE_WGSL, 1)
        .replacen("//#brdf", brdf::BRDF_WGSL, 1)
        .replacen("//#falloff", brdf::FALLOFF_WGSL, 1)
        .replacen("//#lamp", LAMP_WGSL, 1)
        .replacen("//#pattern", brdf::PATTERN_WGSL, 1)
        .replacen("//#panes", PANES_WGSL, 1)
        .replacen("//#shade", caustics::SHADE_WGSL, 1)
        .replacen("//#caustics", &caustics, 1)
        .replacen("//#wear", crate::three::wear::WEAR_WGSL, 1)
        .replacen("//#reuse", include_str!("reuse.wgsl"), 1)
        .replacen(
            "//#kept",
            &format!("const REUSE: bool = {reuse};\n{}", features.wgsl()),
            1,
        )
        .replacen("//#relay", relay(together), 1)
        .replacen("//#sky_lookup", SKY_LOOKUP_WGSL, 1)
        .replacen(
            "//#living",
            &format!("{LIVING_WGSL}\n{}", include_str!("living_trace.wgsl")),
            1,
        )
}

/// Empreinte FNV-1a de mots de 32 bits.
pub(crate) fn hash_words(mut h: u64, bytes: &[u8]) -> u64 {
    for word in bytes.chunks(4) {
        let mut b = [0; 4];
        b[..word.len()].copy_from_slice(word);
        h ^= u64::from(u32::from_le_bytes(b));
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

const HASH_START: u64 = 0xcbf2_9ce4_8422_2325;

/// Empreinte de ce qui dessine une image de référence : path tracer, ciel et réglages de `post`
/// qui y comptent encore. Une image gardée sous une autre empreinte est à refaire.
#[must_use]
pub fn reference_key(post: &PostSettings, settings: PathTraceSettings) -> u64 {
    let post = serde_json::to_vec(&reference_post(post, settings)).unwrap_or_default();
    [
        trace_source(false, Features::PHOTONS, true, false).as_bytes(),
        SKY_LOOKUP_WGSL.as_bytes(),
        &post,
    ]
    .into_iter()
    .fold(HASH_START, hash_words)
}

fn layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

fn buffer_type(ty: wgpu::BufferBindingType) -> wgpu::BindingType {
    wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    }
}

fn texture_type() -> wgpu::BindingType {
    wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    }
}

fn pipeline(
    device: &wgpu::Device,
    label: &str,
    layouts: &[&wgpu::BindGroupLayout],
    source: String,
    entry: &str,
) -> ComputePipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &layouts.iter().map(|l| Some(*l)).collect::<Vec<_>>(),
        immediate_size: 0,
    });
    crate::three::pipelines::compute(
        device,
        &wgpu::ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        },
    )
}

fn bind<'a>(binding: u32, buffer: &'a wgpu::Buffer) -> wgpu::BindGroupEntry<'a> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

fn bind_view(binding: u32, view: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: wgpu::BindingResource::TextureView(view),
    }
}

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn texel_copy(device: &wgpu::Device) -> Small {
    use wgpu::BufferBindingType::{Storage, Uniform};
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.reference_texels_layout"),
        entries: &[
            layout_entry(0, buffer_type(Uniform)),
            layout_entry(1, texture_type()),
            layout_entry(2, buffer_type(Storage { read_only: false })),
        ],
    });
    let copy = pipeline(
        device,
        "se_render.reference_texels",
        &[&layout],
        include_str!("texels.wgsl").to_owned(),
        "cs_texels",
    );
    (layout, copy)
}

/// Les deux tracés, compilés à part : le pilote y passe des dizaines de secondes au tout premier
/// lancement, et le jeu n'attend pas.
#[derive(Clone)]
pub(crate) struct TracePrograms {
    layout: wgpu::BindGroupLayout,
    /// Phase 212 : lancer des photons, dans une image du jeu.
    scene_layout: wgpu::BindGroupLayout,
    photon_layout: wgpu::BindGroupLayout,
    pub(crate) photons: Later<ComputePipeline>,
    /// Phase 121 : même calcul, séparé en diffus et reflet (préréglage « ultra »).
    light_layout: wgpu::BindGroupLayout,
    /// Sans et avec le réemploi des tirages : ce qui ne sert pas n'est pas compilé.
    light: [Later<ComputePipeline>; 2],
    /// Surface des pixels laissés de côté (`cs_surface`).
    surface: Later<ComputePipeline>,
    /// Copie des textures, rangement du cache de lumière.
    texels: Later<Small>,
    cache: Later<Small>,
    pub(crate) filters: Later<LightFilters>,
}

/// Une petite passe et sa disposition.
pub(crate) type Small = (wgpu::BindGroupLayout, ComputePipeline);

impl TracePrograms {
    pub(crate) fn new(device: &wgpu::Device, depth_format: wgpu::TextureFormat) -> Self {
        use wgpu::BufferBindingType::{Storage, Uniform};
        let together = device.features().contains(wgpu::Features::SUBGROUP);
        let read = buffer_type(Storage { read_only: true });
        let write = buffer_type(Storage { read_only: false });
        let scene = [
            layout_entry(0, buffer_type(Uniform)),
            layout_entry(
                1,
                wgpu::BindingType::AccelerationStructure {
                    vertex_return: false,
                },
            ),
            layout_entry(
                13,
                wgpu::BindingType::AccelerationStructure {
                    vertex_return: false,
                },
            ),
            layout_entry(2, read),
            layout_entry(3, read),
            layout_entry(4, read),
            layout_entry(5, read),
            layout_entry(6, read),
            layout_entry(15, write),
            layout_entry(20, read),
        ];
        let storage = |binding, format| {
            layout_entry(
                binding,
                wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
            )
        };
        let with_scene = |label: &str, outputs: &[wgpu::BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[&scene, outputs].concat(),
            })
        };
        let layout = with_scene(
            "se_render.reference_layout",
            &[
                layout_entry(7, texture_type()),
                storage(8, wgpu::TextureFormat::Rgba32Float),
            ],
        );
        let light_layout = with_scene(
            "se_render.reference_light_layout",
            &[
                storage(9, wgpu::TextureFormat::Rgba16Float),
                storage(10, wgpu::TextureFormat::Rgba16Float),
                storage(11, wgpu::TextureFormat::Rgba32Float),
                storage(12, wgpu::TextureFormat::Rgba32Uint),
                layout_entry(14, texture_type()),
                layout_entry(
                    16,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                layout_entry(17, texture_type()),
                layout_entry(18, read),
                layout_entry(19, write),
            ],
        );
        let scene_layout = with_scene("se_render.reference_scene_layout", &[]);
        let photon_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.photon_layout"),
            entries: &[
                layout_entry(0, buffer_type(Uniform)),
                layout_entry(1, write),
                layout_entry(2, texture_type()),
            ],
        });
        let photons = {
            let device = device.clone();
            let (layout, photons) = (scene_layout.clone(), photon_layout.clone());
            Later::new(move || {
                let source = trace_source(false, Features::PHOTONS, true, false);
                let layouts = [&layout, &photons];
                pipeline(&device, "se_render.photons", &layouts, source, "cs_photons")
            })
        };
        let small = |make: fn(&wgpu::Device) -> Small| {
            let device = device.clone();
            Later::new(move || make(&device))
        };
        let later =
            |label: &'static str, layout: &wgpu::BindGroupLayout, entry: &'static str, reuse| {
                let (device, layout) = (device.clone(), layout.clone());
                Later::new(move || {
                    pipeline(
                        &device,
                        label,
                        &[&layout],
                        trace_source(reuse, Features::GAME, false, together),
                        entry,
                    )
                })
            };
        Self {
            photons,
            scene_layout,
            photon_layout,
            light: [false, true].map(|reuse| {
                later(
                    "se_render.reference_light",
                    &light_layout,
                    "cs_light",
                    reuse,
                )
            }),
            surface: later(
                "se_render.reference_surface",
                &light_layout,
                "cs_surface",
                false,
            ),
            layout,
            light_layout,
            texels: small(texel_copy),
            cache: small(cache::resolve_pipeline),
            filters: {
                let device = device.clone();
                Later::new(move || LightFilters::new(&device, depth_format))
            },
        }
    }

    /// Phase 212 : copie des textures, demandée aussi par les photons.
    pub(crate) fn texels_ready(&self) -> bool {
        self.texels.ready()
    }

    /// Ajoute à `jobs` le lancer des photons du temps réel.
    pub(crate) fn plan_photons(&self, jobs: &mut Vec<Job>) {
        self.photons.plan(jobs);
        self.texels.plan(jobs);
    }

    /// L'éclairage par pixel de l'ultra est compilé.
    pub(crate) fn light_ready(&self, reuse: bool) -> bool {
        self.light[usize::from(reuse)].ready()
            && self.surface.ready()
            && self.texels.ready()
            && self.cache.ready()
            && self.filters.ready()
    }

    /// Ajoute à `jobs` l'éclairage par pixel de l'ultra.
    pub(crate) fn plan_light(&self, reuse: bool, jobs: &mut Vec<Job>) {
        self.light[usize::from(reuse)].plan(jobs);
        self.surface.plan(jobs);
        self.texels.plan(jobs);
        self.cache.plan(jobs);
        self.filters.plan(jobs);
    }
}

/// Programmes de l'image de référence et du luxmètre. Chacun n'est compilé qu'à sa première
/// utilisation, et ne contient que les parties utiles aux scènes déjà calculées : le programme
/// complet demande plusieurs minutes et plusieurs gigaoctets à un pilote logiciel.
struct ExactPrograms {
    features: Features,
    trace: Later<ComputePipeline>,
    meter: Later<ComputePipeline>,
    /// Lancer des photons rangés dans le monde.
    photons: Later<ComputePipeline>,
}

impl ExactPrograms {
    fn new(device: &wgpu::Device, programs: &TracePrograms, features: Features) -> Self {
        let caustics = features.has(Features::CAUSTICS);
        let make = |label: &'static str, entry: &'static str| {
            let throws = entry == "cs_photons";
            let mut layouts = vec![if throws {
                programs.scene_layout.clone()
            } else {
                programs.layout.clone()
            }];
            if caustics || throws {
                layouts.push(programs.photon_layout.clone());
            }
            let mut features = features;
            features.set(Features::METER, entry == "cs_meter");
            features.note(Features::CAUSTICS, throws);
            let device = device.clone();
            Later::new(move || {
                let layouts: Vec<_> = layouts.iter().collect();
                let source = trace_source(false, features, throws, false);
                pipeline(&device, label, &layouts, source, entry)
            })
        };
        Self {
            features,
            trace: make("se_render.reference_trace", "cs_trace"),
            meter: make("se_render.reference_meter", "cs_meter"),
            photons: make("se_render.reference_photons", "cs_photons"),
        }
    }

    /// Les programmes savent tout faire de `needed`. Ce qu'une scène précédente demandait est gardé :
    /// passer d'une scène à l'autre ne recompile pas à chaque fois.
    fn fit(&mut self, device: &wgpu::Device, programs: &TracePrograms, needed: Features) {
        if !self.features.covers(needed) {
            *self = Self::new(device, programs, self.features.with(needed));
        }
    }
}

impl ReferenceTracer {
    pub(crate) fn new(gpu: &GpuContext, programs: TracePrograms) -> Self {
        let device = &gpu.device;
        let together = device.features().contains(wgpu::Features::SUBGROUP);
        let fitted = {
            let (device, layout) = (device.clone(), programs.light_layout.clone());
            Fitted::new(Box::new(move |features| {
                let (device, layout) = (device.clone(), layout.clone());
                Later::new(move || {
                    pipeline(
                        &device,
                        "se_render.fitted_light",
                        &[&layout],
                        trace_source(false, features, false, together),
                        "cs_light",
                    )
                })
            }))
        };
        Self {
            exact: [Features::default(), Features::CAUSTICS]
                .map(|features| ExactPrograms::new(device, &programs, features)),
            fitted,
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.reference_params"),
                size: std::mem::size_of::<ParamsRaw>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            photons: PhotonBuffers::new(device),
            pool: None,
            scene: None,
            things: 0,
            cache: LightCache::new(device, programs.cache.clone()),
            programs,
            stats: ReferenceStats::default(),
        }
    }

    /// Empreinte de la scène préparée : l'accumulation repart de zéro quand elle change.
    pub(crate) fn scene_key(&self) -> u64 {
        self.scene.as_ref().map_or(0, |s| s.key)
    }

    /// Empreinte des seuls objets et lampes, sans le soleil ni le ciel.
    pub(crate) fn things_key(&self) -> u64 {
        self.things
    }

    /// Taille les programmes de l'image de référence et du luxmètre pour la scène préparée. À appeler
    /// avant [`Self::dispatch`] et [`Self::dispatch_meter`].
    pub(crate) fn fit_reference(&mut self, gpu: &GpuContext) {
        let Some(scene) = &self.scene else {
            return;
        };
        let caustics = light_in_world(scene);
        let mut needed = scene.features;
        // Un objet peut se mettre à bouger entre deux envois de la même image.
        needed.note(Features::MOVING, true);
        needed.note(Features::CAUSTICS, caustics);
        self.exact[usize::from(caustics)].fit(&gpu.device, &self.programs, needed);
    }

    /// Range la scène dans les tampons du GPU. `revision` change quand un maillage déjà connu
    /// a été remplacé.
    ///
    /// # Errors
    /// Texte lisible si la scène dépasse ce qu'un tampon du GPU peut contenir.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (instances, revision): (&[SceneInstance<'_>], u64),
        light: SceneLight<'_>,
        sky: &mut SkyTable,
    ) -> Result<(), String> {
        self.update_pool(gpu, encoder, instances, revision)?;
        let Some(pool) = self.pool.as_ref() else {
            return Err("scène de référence vide".to_owned());
        };
        let mut raw: Vec<InstanceRaw> = instances.iter().map(|i| raw_instance(i, pool)).collect();
        // Sources : probabilité proportionnelle à la luminance × la taille de l'objet.
        let power: Vec<f32> = instances
            .iter()
            .zip(&raw)
            .map(|(i, r)| emitted_power(i, r))
            .collect();
        let total: f32 = power.iter().sum();
        let mut lights: Vec<[f32; 4]> = Vec::new();
        let lamps = RayLamps::new(
            light
                .points
                .iter()
                .filter(|p| {
                    p.intensity > 0.0 && p.range > 0.0 && p.position.is_finite() && !p.modelled
                })
                .take(MAX_LIGHTS),
            light.profiles,
        );
        let shapes_at = lamps.shapes_at as usize;
        lights.extend(&lamps.rows[..shapes_at]);
        let point_count = lamps.count;
        let mut emitters = 0;
        let mut glowing = Vec::new();
        if total > 0.0 {
            let mut sum = 0.0;
            for (index, p) in power.iter().enumerate().filter(|(_, p)| **p > 0.0) {
                sum += p / total;
                raw[index].normal[0][3] = p / total;
                lights.push([f32::from_bits(index as u32), sum, 0.0, 0.0]);
                emitters += 1;
                glowing.push(Source {
                    center: instances[index].center,
                    half: Vec3::splat(instances[index].radius / 3f32.sqrt()),
                    power: *p,
                    index: index as u32,
                });
            }
        }
        let shapes_row = lights.len();
        lights.extend(&lamps.rows[shapes_at..]);
        let mut trees = [0.0; 2];
        if glowing.len() > 1 {
            let (rows, trails) = tree::build(&glowing);
            trees[0] = lights.len() as f32;
            lights.extend(rows);
            for (source, trail) in glowing.iter().zip(trails) {
                raw[source.index as usize].normal[1][3] = f32::from_bits(trail);
            }
        }
        if point_count > MANY_LAMPS {
            let sources: Vec<Source> = lamps.rows[..shapes_at]
                .as_chunks::<2>()
                .0
                .iter()
                .enumerate()
                .map(|(index, [at, light])| Source {
                    center: Vec3::new(at[0], at[1], at[2]),
                    half: Vec3::splat(LAMP_HALF),
                    power: luminance([light[0], light[1], light[2]]),
                    index: index as u32,
                })
                .collect();
            trees[1] = lights.len() as f32;
            lights.extend(tree::build(&sources).0);
        }
        for (raw, look) in raw.iter_mut().zip(instances.iter().map(|i| i.living)) {
            if let Some(look) = look {
                raw.params[2] = lights.len() as f32;
                lights.extend(look.rows());
            }
        }
        if lights.is_empty() {
            lights.push([0.0; 4]);
        }
        if raw.is_empty() {
            raw.push(bytemuck::Zeroable::zeroed());
        }

        let sun_dir = light.sun.direction.normalize_or(Vec3::NEG_Y);
        let sun_on = light.sun.intensity > 0.0;
        let (background, sky_key) = match light.background {
            Background::Color([r, g, b]) => ([r, g, b, 0.0], 0),
            Background::Sky(buffer, key) => {
                sky.update(gpu, encoder, (buffer, key), (0, 0));
                ([0.0, 0.0, 0.0, 1.0], key)
            }
        };
        let params = ParamsRaw {
            inv_view_proj: Mat4::IDENTITY.to_cols_array_2d(),
            camera: [0.0; 4],
            sun_dir: sun_dir
                .extend((light.sun_degrees.to_radians() * 0.5).cos())
                .to_array(),
            sun_color: (light.sun.color * light.sun.intensity)
                .extend(f32::from(u8::from(sun_on)))
                .to_array(),
            sky: background,
            size: [0; 4],
            scene: [
                0,
                point_count,
                emitters,
                u32::from(instances.iter().any(|i| i.transparent)),
            ],
            misc: [light.snow, 0.0, 0.0, shapes_row as f32],
            cache: [0.0; 4],
            steady_view_proj: [[0.0; 4]; 4],
            prev_view_proj: [[0.0; 4]; 4],
            prev_camera: [0.0; 4],
            rays: [0, 0, light.drawn_light.to_bits(), 0],
            water: [[0.0; 4]; WATER_ROWS],
            lens: [[0.0; 4]; 3],
            pane_count: [0; 4],
            panes: [bytemuck::Zeroable::zeroed(); MOST_PANES],
            brdf_table: brdf::table_rows(),
        };
        let caustics = light
            .caustics
            .filter(|c| !c.scene.jobs.is_empty() || (c.world && !c.scene.waters.is_empty()));
        let mut key = hash_words(HASH_START ^ pool.key, bytemuck::cast_slice(&raw));
        key = hash_words(key, bytemuck::cast_slice(&lights));
        self.things = key;
        key = hash_words(key ^ sky_key.rotate_left(17), bytemuck::bytes_of(&params));
        if let Some(c) = &caustics {
            key = c.hash(key);
        }
        self.stats = ReferenceStats {
            instances: instances.len() as u32,
            emitters,
            lights: point_count,
            ..self.stats
        };
        let marks: Vec<(u32, u32)> = (instances.iter().zip(&raw).enumerate())
            .filter(|(_, (i, _))| caustics.is_some() && i.casts != 0)
            .map(|(k, (i, r))| (k as u32, r.mesh[3] | i.casts))
            .collect();
        if let Some(c) = &caustics
            && c.world
        {
            self.photons.make_cells(&gpu.device);
        }
        if instances.iter().any(|i| i.wear.is_some()) {
            key = hash_words(key, bytemuck::bytes_of(&light.worn.1));
        }
        if let Some(scene) = self.scene.as_mut().filter(|s| s.key == key) {
            // Un verre qui entre dans l'image ou en sort ne change pas la scène : seul son drapeau est
            // récrit.
            if scene.marks != marks {
                let clean = scene
                    .marks
                    .iter()
                    .map(|(k, _)| (*k, raw[*k as usize].mesh[3]));
                for (k, flags) in clean.chain(marks.iter().copied()) {
                    gpu.queue.write_buffer(
                        &scene.instances,
                        flags_at(k),
                        bytemuck::bytes_of(&flags),
                    );
                }
                scene.marks = marks;
            }
            scene.set_caustics(caustics);
            scene.set_panes(&light.panes);
            // Le tampon est remplacé quand il grandit, même si rien ne change ici.
            scene.worn = light.worn.0.clone();
            return Ok(());
        }
        for (k, flags) in &marks {
            raw[*k as usize].mesh[3] = *flags;
        }
        let storage = |label: &str, contents: &[u8]| {
            gpu.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                })
        };
        check_size(gpu, "objets", std::mem::size_of_val(&raw[..]) as u64)?;
        let mut scene = Scene {
            instances: storage("se_render.reference_instances", bytemuck::cast_slice(&raw)),
            lights: storage("se_render.reference_lights", bytemuck::cast_slice(&lights)),
            sky: sky.buffer.clone(),
            worn: light.worn.0.clone(),
            features: scene_features(
                instances,
                &lights[..2 * point_count as usize],
                &params,
                trees,
            ),
            params,
            trees,
            key,
            marks,
            caustics: None,
        };
        scene.set_caustics(caustics);
        scene.set_panes(&light.panes);
        self.scene = Some(scene);
        Ok(())
    }

    /// Ajoute `request.samples` échantillons à `accum_in` et écrit la moyenne dans `accum_out`.
    pub(crate) fn dispatch(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tlas: SceneTlas<'_>,
        request: &TraceRequest,
        (accum_in, accum_out): (&wgpu::TextureView, &wgpu::TextureView),
    ) {
        let outputs = [bind_view(7, accum_in), bind_view(8, accum_out)];
        let photons = self.throw_to_world(gpu, encoder, tlas, request, (request.camera, true));
        let program = self.exact[usize::from(photons.is_some())].trace.get();
        let pass = (&self.programs.layout, program, None);
        self.trace_scene(
            gpu,
            encoder,
            tlas,
            request,
            false,
            pass,
            (&outputs, photons.as_ref()),
        );
    }

    /// Phase 186 : mesures rangées dans `probes` (voir `cs_meter`), `request.samples` tirages par
    /// texel de `out`.
    pub(crate) fn dispatch_meter(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tlas: SceneTlas<'_>,
        request: &TraceRequest,
        (probes, count): (&wgpu::TextureView, u32),
        out: &wgpu::TextureView,
    ) {
        let outputs = [bind_view(7, probes), bind_view(8, out)];
        // Seules les rangées utiles de `out` sont calculées.
        let request = TraceRequest {
            size: meter::target_size(count),
            ..*request
        };
        let photons = self.throw_to_world(gpu, encoder, tlas, &request, (Vec3::ZERO, false));
        let program = self.exact[usize::from(photons.is_some())].meter.get();
        let pass = (&self.programs.layout, program, None);
        self.trace_scene(
            gpu,
            encoder,
            tlas,
            &request,
            false,
            pass,
            (&outputs, photons.as_ref()),
        );
    }

    /// Phase 121 : lumière de chaque pixel, séparée pour le débruitage. `spread` : les échantillons
    /// couvrent tout le pixel au lieu de viser son centre. `fit` : programme taillé
    /// pour la scène (phase 173), et travaux où ajouter celui qui manque ; vrai s'il a servi.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn dispatch_light(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tlas: SceneTlas<'_>,
        request: &TraceRequest,
        spread: bool,
        targets: &LightTargets<'_>,
        (fit, jobs): (Fit, &mut Vec<Job>),
    ) -> bool {
        let [diffuse, specular, direct, guide] = targets.outputs;
        let outputs = [
            bind_view(9, diffuse),
            bind_view(10, specular),
            bind_view(11, direct),
            bind_view(12, guide),
            bind_view(14, targets.plan),
            bind_view(16, targets.past_guide),
            bind_view(17, targets.velocity),
            bind(18, targets.reservoirs[0]),
            bind(
                19,
                targets.list.map_or(targets.reservoirs[1], |l| &l.pixels),
            ),
        ];
        let mut fitted = None;
        if let (Some(scene), None) = (&self.scene, request.reuse) {
            let mut needed = scene.features;
            needed.note(Features::AIMS, request.cached && request.aimed);
            needed.note(Features::MOVING, tlas.any_moving);
            fitted = match fit {
                Fit::No => None,
                Fit::WhenReady => {
                    self.fitted.follow(needed, jobs);
                    self.fitted.pick(needed).cloned()
                }
                Fit::Now => Some(self.fitted.exact(needed).clone()),
            };
        }
        let general = || self.programs.light[usize::from(request.reuse.is_some())].get();
        let pass = (
            &self.programs.light_layout,
            fitted.as_ref().unwrap_or_else(general),
            targets.list.map(|l| (self.programs.surface.get(), l)),
        );
        self.trace_scene(gpu, encoder, tlas, request, spread, pass, (&outputs, None));
        fitted.is_some()
    }

    #[allow(clippy::too_many_arguments)]
    fn trace_scene(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tlas: SceneTlas<'_>,
        request: &TraceRequest,
        spread: bool,
        (layout, pipeline, surface): (
            &wgpu::BindGroupLayout,
            &ComputePipeline,
            Option<(&ComputePipeline, &LitList)>,
        ),
        (outputs, photons): (&[wgpu::BindGroupEntry<'_>], Option<&wgpu::BindGroup>),
    ) {
        let (Some(scene), Some(pool)) = (self.scene.as_ref(), self.pool.as_ref()) else {
            return;
        };
        let mut params = scene.params;
        params.inv_view_proj = request.view_proj.inverse().to_cols_array_2d();
        params.camera = request.camera.extend(request.clamp).to_array();
        params.size = [
            request.size.0,
            request.size.1,
            request.done,
            request.samples,
        ];
        params.scene[0] = request.bounces;
        params.misc[1] = f32::from(u8::from(request.stratified));
        params.misc[2] = f32::from(u8::from(spread));
        // Phase 186 : 2 si les rebonds visent aussi la lumière déjà trouvée.
        let kept = u8::from(request.cached) * (1 + u8::from(request.aimed));
        params.cache = [f32::from(kept), CACHE_CELL, 0.0, 0.0];
        if request.guided {
            [params.cache[2], params.cache[3]] = scene.trees;
        }
        params.rays[0] = u32::from(tlas.any_moving);
        params.rays[1] = u32::from(surface.is_some());
        let back = request.view_proj.inverse();
        let [middle, next] = [0.0, 2.0 / request.size.1.max(1) as f32]
            .map(|y| back.project_point3(Vec3::new(0.0, y, 0.5)));
        let pixel = middle.distance(next) / middle.distance(request.camera).max(1e-6);
        params.rays[3] = pixel.to_bits();
        params.prev_camera = [0.0; 4];
        if let Some(reuse) = &request.reuse {
            params.steady_view_proj = reuse.steady_view_proj.to_cols_array_2d();
            params.prev_view_proj = reuse.prev_view_proj.to_cols_array_2d();
            let known = if reuse.known { 2.0 } else { 1.0 };
            params.prev_camera = reuse.prev_camera.extend(known).to_array();
        }
        if let Some(lens) = &request.lens {
            // Axes de la caméra, lus sur la matrice : la droite et le bas de l'image.
            let back = request.view_proj.inverse();
            let at = |x, y| back.project_point3(Vec3::new(x, y, 0.5));
            let right = (at(1.0, 0.0) - at(-1.0, 0.0)).normalize_or(Vec3::X);
            let down = (at(0.0, -1.0) - at(0.0, 1.0)).normalize_or(Vec3::NEG_Y);
            let forward = right.cross(down).normalize_or(Vec3::NEG_Z);
            params.lens = [
                (right * lens.radius * lens.squeeze)
                    .extend(lens.focus)
                    .to_array(),
                (down * lens.radius).extend(lens.blades as f32).to_array(),
                forward.extend(0.0).to_array(),
            ];
        }
        gpu.queue
            .write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
        let inputs = self.inputs(scene, pool, tlas, &self.params);
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.reference_group"),
            layout,
            entries: &[&inputs, outputs].concat(),
        });
        let (across, down) = (request.size.0.div_ceil(8), request.size.1.div_ceil(8));
        if let Some((surface, list)) = surface {
            gpu.queue
                .write_buffer(&list.pixels, 0, bytemuck::cast_slice(&[0, LIST_ROWS, 1, 0]));
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.light_surface"),
                timestamp_writes: None,
            });
            pass.set_pipeline(surface);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(across, down, 1);
            drop(pass);
            encoder.copy_buffer_to_buffer(&list.pixels, 0, &list.groups, 0, 12);
        }
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.reference_trace"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        if let Some(photons) = photons {
            pass.set_bind_group(1, photons, &[]);
        }
        match surface {
            Some((_, list)) => pass.dispatch_workgroups_indirect(&list.groups, 0),
            None => pass.dispatch_workgroups(across, down, 1),
        }
    }

    fn inputs<'a>(
        &'a self,
        scene: &'a Scene,
        pool: &'a Pool,
        tlas: SceneTlas<'a>,
        params: &'a wgpu::Buffer,
    ) -> [wgpu::BindGroupEntry<'a>; 10] {
        let structure = |binding, tlas| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::AccelerationStructure(tlas),
        };
        [
            bind(0, params),
            structure(1, tlas.still),
            structure(13, tlas.moving),
            bind(2, &scene.instances),
            bind(3, &pool.geometry),
            bind(4, &pool.texels),
            bind(5, &scene.lights),
            bind(6, &scene.sky),
            bind(15, &self.cache.cells),
            bind(20, &scene.worn),
        ]
    }

    /// Phase 212 : photons d'un lancer de l'image de référence, rangés dans le monde. `None` : rien ne
    /// concentre la lumière dans cette scène.
    fn throw_to_world(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tlas: SceneTlas<'_>,
        request: &TraceRequest,
        (eye, seen): (Vec3, bool),
    ) -> Option<wgpu::BindGroup> {
        let light = self.scene.as_ref()?.caustics.as_ref().filter(|c| c.world)?;
        let cells = self.photons.cells.as_ref()?;
        encoder.clear_buffer(cells, 0, None);
        let pixels = u64::from(request.size.0) * u64::from(request.size.1);
        let launch = Launch::World {
            done: request.done,
            pixel: if seen {
                1.5 * caustics::pixel_size(request.view_proj, eye, request.size.1)
            } else {
                0.0
            },
            eye,
            // Une mesure n'a que quelques points à lire : ses photons font presque tout le calcul.
            rays: if seen {
                pixels * u64::from(request.samples) / 4
            } else {
                1 << 20
            },
        };
        let raw = caustics::launch(&light.scene, &launch);
        self.throw(gpu, encoder, tlas, &raw, (cells, &self.photons.no_depth))
    }

    /// La scène de référence a des surfaces qui concentrent la lumière.
    pub(crate) fn has_photons(&self) -> bool {
        self.scene.as_ref().is_some_and(light_in_world)
    }

    /// Lumière à lancer dans l'image en temps réel.
    pub(crate) fn screen_caustics(&self) -> Option<&CausticLight> {
        self.scene.as_ref()?.caustics.as_ref().filter(|c| !c.world)
    }

    /// Phase 212 : photons d'une image en temps réel, rangés dans ses pixels (`photons`). Renvoie les
    /// unités entières par unité de lumière ; `None` : rien à lancer.
    pub(crate) fn throw_to_screen(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tlas: SceneTlas<'_>,
        launch: &Launch,
        targets: (&wgpu::Buffer, &wgpu::TextureView),
    ) -> Option<f32> {
        let light = self.screen_caustics()?;
        let raw = caustics::launch(&light.scene, launch);
        self.throw(gpu, encoder, tlas, &raw, targets)?;
        Some(raw.0.units())
    }

    fn throw(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        tlas: SceneTlas<'_>,
        (raw, count): &(CausticsRaw, u32),
        (photons, depth): (&wgpu::Buffer, &wgpu::TextureView),
    ) -> Option<wgpu::BindGroup> {
        let (scene, pool) = (self.scene.as_ref()?, self.pool.as_ref()?);
        let mut params = scene.params;
        params.rays[0] = u32::from(tlas.any_moving);
        gpu.queue
            .write_buffer(&self.photons.params, 0, bytemuck::bytes_of(&params));
        gpu.queue
            .write_buffer(&self.photons.uniform, 0, bytemuck::bytes_of(raw));
        let own = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.photons"),
            layout: &self.programs.photon_layout,
            entries: &[
                bind(0, &self.photons.uniform),
                bind(1, photons),
                bind_view(2, depth),
            ],
        });
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.photon_scene"),
            layout: &self.programs.scene_layout,
            entries: &self.inputs(scene, pool, tlas, &self.photons.params),
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.photons"),
            timestamp_writes: None,
        });
        let program = if light_in_world(scene) {
            &self.exact[1].photons
        } else {
            &self.programs.photons
        };
        pass.set_pipeline(program.get());
        pass.set_bind_group(0, &group, &[]);
        pass.set_bind_group(1, &own, &[]);
        pass.dispatch_workgroups(caustics::groups(*count), 1, 1);
        drop(pass);
        Some(own)
    }

    /// Rassemble maillages et textures dans deux tampons, si la liste a changé.
    fn update_pool(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[SceneInstance<'_>],
        revision: u64,
    ) -> Result<(), String> {
        let mut meshes: HashMap<(u32, usize), &SceneMesh<'_>> = HashMap::new();
        for i in instances {
            meshes.entry(i.mesh.key).or_insert(&i.mesh);
        }
        let mut list: Vec<&SceneMesh<'_>> = meshes.into_values().collect();
        list.sort_unstable_by_key(|m| m.key);
        let mut key = HASH_START ^ revision;
        for m in &list {
            for (slot, t) in m.images().into_iter().flatten() {
                key = hash_words(
                    key,
                    bytemuck::cast_slice(&[slot as u32, t.width(), t.height()]),
                );
            }
            key = hash_words(
                key,
                bytemuck::cast_slice(&[
                    m.key.0,
                    m.key.1 as u32,
                    m.vertices.size() as u32,
                    m.indices.size() as u32,
                ]),
            );
        }
        if self.pool.as_ref().is_some_and(|p| p.key == key) {
            return Ok(());
        }

        let mut words = 0u64;
        let mut texels = 0u64;
        let mut places = HashMap::new();
        let mut textures: HashMap<(u32, usize), [u32; 3]> = HashMap::new();
        let mut copies = Vec::new();
        let mut blocks = Vec::new();
        for m in &list {
            let vertex_at = words;
            let index_at = vertex_at + m.vertices.size() / 4;
            words = index_at + m.indices.size() / 4;
            for (image, texture) in m.images().into_iter().flatten() {
                textures.entry((m.key.0, image)).or_insert_with(|| {
                    let place = [texels as u32, texture.width(), texture.height()];
                    texels += u64::from(texture.width()) * u64::from(texture.height());
                    copies.push((texture, place));
                    place
                });
            }
            let mut maps_at = 0;
            if let Some(maps) = &m.maps {
                let detail_at = words;
                words += maps.detail.size() / 4;
                maps_at = words;
                let mut block = vec![detail_at as u32];
                let [_, rest @ ..] = m.images();
                for image in rest {
                    let place = image.and_then(|(i, _)| textures.get(&(m.key.0, i)));
                    block.extend(place.copied().unwrap_or_default());
                }
                let u = &maps.maps.uniform;
                for row in u.places.iter().chain([&u.factors, &u.glow, &u.finish]) {
                    block.extend(row.map(f32::to_bits));
                }
                words += block.len() as u64;
                blocks.push((maps.detail, detail_at, maps_at, block));
            }
            debug_assert_eq!(m.vertices.size() / 4 % VERTEX_WORDS, 0);
            places.insert(
                m.key,
                [
                    vertex_at as u32,
                    index_at as u32,
                    (m.indices.size() / 12) as u32,
                    maps_at as u32,
                ],
            );
        }
        check_size(gpu, "maillages", words * 4)?;
        check_size(gpu, "textures", texels * 4)?;
        let storage = |label: &str, words: u64| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: words.max(4) * 4,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let geometry = storage("se_render.reference_geometry", words);
        let texel_buffer = storage("se_render.reference_texels", texels);
        for m in &list {
            let [v, i, ..] = places[&m.key];
            for (source, at) in [(m.vertices, v), (m.indices, i)] {
                encoder.copy_buffer_to_buffer(
                    source.buffer(),
                    source.offset(),
                    &geometry,
                    u64::from(at) * 4,
                    source.size(),
                );
            }
        }
        for (detail, detail_at, maps_at, block) in blocks {
            encoder.copy_buffer_to_buffer(detail, 0, &geometry, detail_at * 4, detail.size());
            gpu.queue
                .write_buffer(&geometry, maps_at * 4, bytemuck::cast_slice(&block));
        }
        for (texture, [at, width, height]) in copies {
            let info = gpu
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.reference_texels_info"),
                    contents: bytemuck::cast_slice(&[at, width, height, 0]),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.reference_texels_group"),
                layout: &self.programs.texels.get().0,
                entries: &[bind(0, &info), bind_view(1, &view), bind(2, &texel_buffer)],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.reference_texels"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.programs.texels.get().1);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), height.div_ceil(8), 1);
        }
        self.pool = Some(Pool {
            key,
            geometry,
            texels: texel_buffer,
            meshes: places,
            textures,
        });
        self.scene = None;
        Ok(())
    }
}

impl PhotonBuffers {
    fn new(device: &wgpu::Device) -> Self {
        let uniform = |label, size: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let no_depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.photon_no_depth"),
            size: wgpu::Extent3d::default(),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            uniform: uniform(
                "se_render.photon_uniform",
                std::mem::size_of::<CausticsRaw>(),
            ),
            params: uniform("se_render.photon_params", std::mem::size_of::<ParamsRaw>()),
            cells: None,
            no_depth: no_depth.create_view(&wgpu::TextureViewDescriptor::default()),
        }
    }

    fn make_cells(&mut self, device: &wgpu::Device) {
        self.cells.get_or_insert_with(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.photon_cells"),
                size: u64::from(caustics::CELLS) * u64::from(caustics::CELL_WORDS) * 4,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
    }
}

impl CausticLight {
    /// Empreinte de ce qui change la lumière de toute la scène. En temps réel, la place de l'eau
    /// seulement : ses vagues ne changent que la lumière des photons, qui a sa propre moyenne.
    fn hash(&self, key: u64) -> u64 {
        let mut key = hash_words(key, bytemuck::cast_slice(&self.rows[1..]));
        if self.world {
            for job in &self.scene.jobs {
                key = hash_words(key, bytemuck::bytes_of(&job.raw));
            }
            key = hash_words(key, bytemuck::cast_slice(&self.scene.waters));
            if self.moves {
                let [x, z] = self.scene.wind;
                key = hash_words(key, bytemuck::cast_slice(&[x, z, self.scene.time]));
            }
        }
        key
    }
}

impl Scene {
    fn set_caustics(&mut self, caustics: Option<CausticLight>) {
        self.params.water = caustics.as_ref().map_or([[0.0; 4]; WATER_ROWS], |c| c.rows);
        let water = caustics
            .as_ref()
            .is_some_and(|c| !c.scene.waters.is_empty());
        self.features.set(Features::WATER, water);
        self.features.set(Features::CASTERS, !self.marks.is_empty());
        self.caustics = caustics;
    }

    /// Hors de la clé : le choix des vitres suit la caméra, sans que la scène change.
    fn set_panes(&mut self, panes: &[PaneRaw]) {
        let sun = self.params.sun_color[3] > 0.5;
        let count = if sun { panes.len().min(MOST_PANES) } else { 0 };
        self.params.pane_count[0] = count as u32;
        self.params.panes[..count].copy_from_slice(&panes[..count]);
        self.features.set(Features::PANES, count > 0);
    }
}

/// Les photons de cette scène sont rangés dans le monde (image de référence).
fn light_in_world(scene: &Scene) -> bool {
    scene.caustics.as_ref().is_some_and(|c| c.world)
}

/// Place des drapeaux de l'objet `k` dans le tampon des objets.
fn flags_at(k: u32) -> u64 {
    let word = std::mem::offset_of!(InstanceRaw, mesh) + 12;
    (k as usize * std::mem::size_of::<InstanceRaw>() + word) as u64
}

fn check_size(gpu: &GpuContext, what: &str, bytes: u64) -> Result<(), String> {
    let limits = gpu.device.limits();
    let max = limits
        .max_buffer_size
        .min(limits.max_storage_buffer_binding_size);
    if bytes > max {
        return Err(format!(
            "scène trop grande pour l'image de référence : {what} = {} Mo, {} Mo au plus sur ce GPU",
            bytes / 1_048_576,
            max / 1_048_576
        ));
    }
    Ok(())
}

fn raw_instance(i: &SceneInstance<'_>, pool: &Pool) -> InstanceRaw {
    let m = i.transform.to_cols_array_2d();
    let n = Mat3::from_mat4(i.transform).inverse().transpose();
    let n = if n.is_finite() { n } else { Mat3::IDENTITY };
    let [vertices, indices, triangles, maps] =
        pool.meshes.get(&i.mesh.key).copied().unwrap_or_default();
    let [texel, width, height] = i
        .mesh
        .surface
        .texture
        .and_then(|t| pool.textures.get(&(i.mesh.key.0, t)).copied())
        .unwrap_or_default();
    let s = &i.mesh.surface;
    let mut material = i.material.unwrap_or_else(OverrideGpu::none);
    material.set_wear(i.wear);
    InstanceRaw {
        rows: [0, 1, 2].map(|r| [m[0][r], m[1][r], m[2][r], m[3][r]]),
        normal: [n.x_axis, n.y_axis, n.z_axis].map(|c| c.extend(0.0).to_array()),
        tint: i.tint,
        base_color: s.base_color,
        emissive: [s.emissive[0], s.emissive[1], s.emissive[2], 0.0],
        params: [s.metallic, s.roughness, 0.0, s.nature.code()],
        mesh: [
            vertices,
            indices,
            triangles,
            u32::from(i.transparent)
                | (u32::from(i.material.is_some()) << 1)
                | (u32::from(i.approximate) << 2)
                | (u32::from(i.lamp) << 3)
                | (u32::from(i.cut) << 4)
                | (u32::from(i.coated) << 5)
                | (u32::from(i.open) << 6)
                | (u32::from(s.only_soils) << 7),
        ],
        texture: [texel, width, height, maps],
        material,
    }
}

/// Parties de `trace.wgsl` qu'utilisent ces objets et ces lampes (`lamps` : deux lignes chacune). Au
/// moindre doute, la partie est gardée : sans elle, l'image serait fausse.
fn scene_features(
    instances: &[SceneInstance<'_>],
    lamps: &[[f32; 4]],
    params: &ParamsRaw,
    trees: [f32; 2],
) -> Features {
    let mut out = Features::default();
    out.note(Features::SUN, params.sun_color[3] > 0.5);
    out.note(Features::LAMPS, !lamps.is_empty());
    out.note(
        Features::LAMP_SHAPES,
        lamps.iter().skip(1).step_by(2).any(|row| row[3] >= 0.5),
    );
    out.note(Features::GLOW, params.scene[2] > 0);
    out.note(Features::TREES, trees != [0.0; 2]);
    out.note(Features::CLEAR, params.scene[3] > 0);
    out.note(Features::SNOW, params.misc[0] > 0.0);
    let glows = |light: &[f32]| light.iter().any(|c| *c > 0.0);
    for i in instances {
        out.note(Features::LIVING, i.living.is_some());
        out.note(Features::WEAR, i.wear.is_some());
        if let Some(maps) = &i.mesh.maps {
            let u = &maps.maps.uniform;
            out.note(Features::MAPS, true);
            out.note(Features::COATS, u.finish[0] > 0.0);
            out.note(Features::GLASS, u.finish[2] > 0.0);
            // Sans éclairage, un objet montre sa couleur : il brille.
            out.note(Features::GLOW, glows(&u.glow[..3]) || u.finish[3] < -1.5);
        }
        out.note(Features::GLOW, glows(&i.mesh.surface.emissive));
        if let Some(m) = &i.material {
            out.note(Features::GLASS, m.is_glass());
            out.note(Features::PATTERNS, m.has_pattern());
            out.note(Features::GLOW, glows(&m.emission()) || m.is_unlit());
        }
    }
    out
}

/// Puissance émise estimée (0 = l'objet n'éclaire pas).
fn emitted_power(i: &SceneInstance<'_>, raw: &InstanceRaw) -> f32 {
    if raw.mesh[2] == 0 {
        return 0.0;
    }
    let light = match &i.material {
        Some(m) => {
            let [r, g, b] = m.emission();
            luminance([r, g, b])
                + if m.is_unlit() {
                    let [r, g, b, _] = m.base_color();
                    luminance([r * i.tint[0], g * i.tint[1], b * i.tint[2]])
                } else {
                    0.0
                }
        }
        None => luminance(i.mesh.surface.emissive),
    };
    let power = light * i.radius * i.radius;
    if power.is_finite() {
        power.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn validate(src: &str) {
        let module = naga::front::wgsl::parse_str(src)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::default()
                | naga::valid::Capabilities::RAY_QUERY
                | naga::valid::Capabilities::SUBGROUP,
        )
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(src)));
    }

    #[test]
    fn shaders_are_valid_wgsl() {
        validate(&trace_source(false, Features::ALL, false, false));
        validate(&trace_source(true, Features::GAME, false, false));
        validate(&trace_source(false, Features::GAME, false, true));
        validate(&trace_source(false, Features::PHOTONS, false, false));
        validate(&trace_source(false, Features::PHOTONS, true, false));
        validate(caustics::screen_source_compute().as_str());
        validate(caustics::screen_source_add().as_str());
        validate(&sky::sky_source());
        validate(include_str!("texels.wgsl"));
        validate(include_str!("cache.wgsl"));
        validate(&crate::three::raytrace::light_filters_source());
    }

    #[test]
    fn uniforms_have_wgsl_sizes() {
        assert_eq!(std::mem::size_of::<InstanceRaw>(), 12 * 16 + 7 * 16);
        assert_eq!(
            std::mem::size_of::<ParamsRaw>(),
            64 + 8 * 16
                + 2 * 64
                + 2 * 16
                + WATER_ROWS * 16
                + 3 * 16
                + 16
                + MOST_PANES * 64
                + 264 * 16
        );
    }

    #[test]
    fn sky_table_size_matches_the_shader() {
        let (src, (w, h)) = (sky::sky_source(), sky::SKY_SIZE);
        assert!(src.contains(&format!("SKY_WIDTH: u32 = {w}u")));
        assert!(src.contains(&format!("SKY_HEIGHT: u32 = {h}u")));
        assert!(SKY_LOOKUP_WGSL.contains(&format!("vec2<f32>({w}.0, {h}.0)")));
    }
}
