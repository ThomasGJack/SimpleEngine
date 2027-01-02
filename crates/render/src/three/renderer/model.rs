//! Modèles sur le GPU : maillages, matières, squelettes et leur chargement.

use std::sync::{Mutex, OnceLock, PoisonError, Weak};

use super::*;
use crate::texture::{ImageKey, MapRole};
use crate::three::floors::Floors;
use crate::three::maps::{Bend, FlatGlass};
use crate::three::raytrace::Cutout;
use crate::three::{
    AverageMaterial, MaterialData, MaterialMaps, MaterialOverride, MeshData, ShadingModel,
    TextureMap,
};

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct SceneUniform {
    pub(super) view_proj: [[f32; 4]; 4],
    pub(super) light_view_proj: [[f32; 4]; 4],
    pub(super) camera_pos: [f32; 4],
    pub(super) light_dir: [f32; 4],
    pub(super) light_color: [f32; 4],
    pub(super) ambient: [f32; 4],
    pub(super) shadow: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct MaterialUniform {
    pub(super) base_color: [f32; 4],
    pub(super) emissive: [f32; 4],
    pub(super) params: [f32; 4],
    pub(crate) factors: [f32; 4],
    pub(crate) glow: [f32; 4],
    pub(crate) finish: [f32; 4],
    pub(crate) places: [[f32; 4]; 8],
}

impl MaterialUniform {
    fn new(model: &ModelData, index: usize, m: &MaterialData) -> Self {
        let maps = &m.maps;
        let average = if maps.is_active() {
            model.average_material(index)
        } else {
            AverageMaterial {
                texture: [1.0; 3],
                metallic: m.metallic,
                roughness: m.roughness,
                emissive: m.emissive,
            }
        };
        let [r, g, b] = average.emissive;
        let [er, eg, eb] = m.emissive;
        let place = |map: Option<TextureMap>| map.map(|m| m.place).unwrap_or_default().rows();
        let [c0, c1] = maps.color_place.rows();
        let [n0, n1] = place(maps.normal);
        let [s0, s1] = place(maps.surface);
        let [e0, e1] = place(maps.emissive);
        // Vitre, pneu, cuir : ni rouille ni peinture qui lâche, seulement de la saleté. Le shader
        // lit alors −1 (sans image) ou 2 (avec) au lieu de 0 ou 1.
        let textured = match (m.base_color_texture.is_some(), only_soils(m)) {
            (false, false) => 0.0,
            (true, false) => 1.0,
            (false, true) => -1.0,
            (true, true) => 2.0,
        };
        Self {
            base_color: m.base_color,
            emissive: [
                r,
                g,
                b,
                // Une feuille est trop mince pour avoir aussi un creux.
                if maps.leaf > 0.0 {
                    -maps.leaf
                } else {
                    maps.hollow()
                },
            ],
            params: [
                average.metallic,
                average.roughness,
                textured,
                // Un sol n'est pas vivant : la même place, en négatif, porte la nature.
                match maps.nature {
                    Nature::None => maps.ground,
                    nature => -nature.code(),
                },
            ],
            factors: [
                m.metallic,
                m.roughness,
                maps.normal.map_or(0.0, |_| maps.normal_scale),
                maps.surface.map_or(0.0, |_| maps.occlusion),
            ],
            glow: [er, eg, eb, maps.ior],
            finish: [
                maps.coat,
                maps.coat_roughness,
                maps.transmission,
                match maps.alpha {
                    _ if maps.unlit => -2.0,
                    AlphaMode::Plain => 0.0,
                    AlphaMode::Cut(at) => at.max(1e-3),
                    AlphaMode::Blend => -1.0,
                },
            ],
            places: [c0, c1, n0, n1, s0, s1, e0, e1],
        }
    }
}

/// Matières qui se salissent sans s'user comme la tôle ou le bois d'un objet, reconnues à leur
/// transparence ou à leur nom dans le modèle.
fn only_soils(m: &MaterialData) -> bool {
    const WORDS: [&str; 22] = [
        "vitre",
        "verre",
        "glass",
        "pare-brise",
        "window",
        "phare",
        "headlight",
        "lampe",
        "pneu",
        "tyre",
        "tire",
        "rubber",
        "caoutchouc",
        "gomme",
        "plasti",
        "cuir",
        "leather",
        "tissu",
        "fabric",
        "moquette",
        "interior",
        "interieur",
    ];
    let name = m.name.to_lowercase();
    m.maps.transmission > 0.0
        || matches!(m.maps.alpha, AlphaMode::Blend)
        || WORDS.iter().any(|w| name.contains(w))
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct InstanceRaw {
    pub(super) model: [[f32; 4]; 4],
    pub(super) normal: [[f32; 4]; 3],
    pub(super) tint: [f32; 4],
    /// x : premier os de l'instance dans le tampon des os ; y : premier poids de blend shape ; z : matériau remplacé (phase 23, 0 = aucun).
    pub(super) joints: [u32; 4],
}

impl InstanceRaw {
    /// Place vide, avant son remplissage.
    pub(super) const EMPTY: Self = Self {
        model: [[0.0; 4]; 4],
        normal: [[0.0; 4]; 3],
        tint: [0.0; 4],
        joints: [0; 4],
    };

    pub(super) fn from_instance(instance: &ModelInstance) -> Self {
        let n = Mat3::from_mat4(instance.transform).inverse().transpose();
        let n = if n.is_finite() { n } else { Mat3::IDENTITY };
        Self {
            model: instance.transform.to_cols_array_2d(),
            normal: [
                n.x_axis.extend(0.0),
                n.y_axis.extend(0.0),
                n.z_axis.extend(0.0),
            ]
            .map(|c| c.to_array()),
            tint: instance.tint,
            joints: [0; 4],
        }
    }
}

/// Phase 105 : tampons du tri des instances, gardés d'une image à l'autre.
#[derive(Default)]
pub(super) struct InstanceScratch {
    /// Place de chaque instance dans `base` (`u32::MAX` : vue nulle part).
    pub(super) slot_of: Vec<u32>,
    /// Données des instances vues au moins une fois.
    pub(super) base: Vec<InstanceRaw>,
    /// Contenu du tampon du GPU (places dans `base`), un segment par vue.
    pub(super) raw: Vec<u32>,
    /// Matériaux des instances, par bloc préparé en parallèle.
    pub(super) overrides: Vec<Vec<OverrideGpu>>,
}

pub(super) struct GpuMesh {
    pub(super) vertices: Span,
    pub(super) indices: Span,
    pub(super) index_count: u32,
    /// Grand maillage : ses cases, et ses indices rangés par case (ombres et sondes).
    pub(super) cells: Option<(Cells, wgpu::Buffer)>,
    pub(super) material: usize,
    pub(super) skin: Option<wgpu::Buffer>,
    /// Tangentes et couleurs des sommets ; `None` : matière simple.
    pub(super) detail: Option<wgpu::Buffer>,
    /// Peau, œil, poils ou dents (phase 193).
    pub(super) living: bool,
    /// Peau, où la lumière s'étale.
    pub(super) skin_deep: bool,
    /// Cheveux ou poils (`strands_pass.rs`).
    pub(super) hair: bool,
    /// Matière au relief creusé ([`MaterialMaps::hollow`]).
    pub(super) relief: bool,
    /// Dessiné avec les transparents (verre ou matière mélangée du modèle).
    pub(super) see_through: bool,
    /// Matière découpée par l'alpha de sa texture.
    pub(super) cut: bool,
    /// Feuille sans épaisseur ([`MeshData::is_open`]) : le verre n'y a pas de dedans.
    pub(super) open: bool,
    /// Phase 212 : forme qui peut concentrer la lumière.
    pub(super) bend: Option<Bend>,
    /// Sens de ses faces, s'il était une vitre.
    pub(super) flat: Option<FlatGlass>,
    /// Rien ne se voit à travers la matière.
    pub(super) opaque: bool,
    /// Pareil sans les pipelines des cartes, où l'alpha de la texture compte toujours.
    pub(super) opaque_texture: bool,
    /// Blend shapes du maillage (groupe de liaison 2 des pipelines « morph »).
    pub(super) morph: Option<wgpu::BindGroup>,
    /// Couleur de base vue par les reflets ray tracés (phase 24), sans la texture.
    pub(super) base_color: [f32; 4],
    /// Moyenne de la texture et des couleurs de sommets, que ces reflets ne lisent pas.
    pub(super) texture_color: [f32; 3],
    /// Matériau complet (image de référence, phase 149).
    pub(super) surface: MeshSurface,
    /// Cartes lues par l'image de référence.
    pub(super) maps: Option<Box<MeshMaps>>,
    /// Matière transparente du modèle, telle que les rayons la traversent.
    pub(super) glass: Option<Box<MaterialOverride>>,
}

/// Phase 92 : niveau de détail simplifié d'un modèle (maillages statiques seulement).
pub(super) struct GpuLod {
    pub(super) meshes: Vec<GpuMesh>,
    /// Écart avec le modèle complet, en mètres dans le repère du modèle.
    pub(super) error: f32,
}

pub(super) struct GpuModel {
    /// Phase 105 : rang de dessin, tiré du nom du modèle et non de son ordre de chargement
    /// (voir [`Renderer3d::rank_models`]).
    pub(super) rank: u32,
    /// Un maillage a de la peau, des yeux ou des cheveux (phase 193).
    pub(super) living: bool,
    /// Carré de décor lointain fusionné (HLOD).
    pub(super) merged: bool,
    pub(super) origin: String,
    /// Change quand la géométrie change sous le même numéro (phase 119) : les ombres gardées
    /// en cache sont alors redessinées.
    pub(super) revision: u32,
    /// Sommets changés depuis son chargement : sa boîte peut ne plus le contenir.
    pub(super) reshaped: bool,
    pub(super) meshes: Vec<GpuMesh>,
    /// Phase 212 : un de ses maillages peut concentrer la lumière.
    pub(super) bends: bool,
    /// Niveaux de détail simplifiés, du plus fin au plus grossier (phase 92).
    pub(super) lods: Vec<GpuLod>,
    /// Ses maillages pleins réunis en une forme, pour les cartes d'ombre seules : un maillage,
    /// puis les matières découpées telles quelles. Du plus fin au plus grossier.
    pub(super) shapes: Vec<GpuLod>,
    /// Demi-diagonale de la boîte du modèle (passage du rayon d'une instance à son échelle).
    pub(super) radius: f32,
    /// Géométrie apportée aux HLOD (`None` : modèle animé, trop lourd ou déjà fusionné).
    pub(super) hlod_source: Option<Arc<HlodSource>>,
    pub(super) morph_names: Vec<String>,
    pub(super) materials: Vec<wgpu::BindGroup>,
    pub(super) bounds: (Vec3, Vec3),
    /// Sols du modèle, pour ne pas poser la sonde de réflexion dessous.
    pub(super) floors: Option<Floors>,
    /// Feuilles découpées à leur forme, pour les ombres ray tracées.
    pub(super) cutout: Option<CutoutBuffers>,
    /// Sommets écrits à chaque image par un calcul (tissu simulé).
    pub(super) live: bool,
    /// Le modèle remplit sa boîte (voir [`ModelData::fills_its_box`]).
    pub(super) solid: bool,
    /// Variantes des pipelines que demandent ses maillages, objet opaque puis transparent.
    pub(super) kinds: [readiness::Kinds; 2],
    /// Au moins un maillage est transparent.
    pub(super) see_through: bool,
    pub(super) skeleton: Option<Skeleton>,
    /// Textures du modèle (vides quand il est déchargé, phase 94).
    pub(super) textures: Vec<Arc<wgpu::Texture>>,
}

/// Un [`Cutout`] sur le GPU.
pub(super) struct CutoutBuffers {
    /// Maillages qu'il remplace.
    pub(super) meshes: Vec<usize>,
    /// Positions seules.
    pub(super) vertices: wgpu::Buffer,
    pub(super) indices: wgpu::Buffer,
}

/// Tampons de sommets et d'indices d'un maillage.
pub(super) type MeshBuffers = (wgpu::Buffer, wgpu::Buffer);

/// Crée et remplit les tampons d'un maillage ; `rays` : aussi lus par les rayons.
pub(super) fn mesh_buffers(device: &wgpu::Device, mesh: &MeshData, rays: bool) -> MeshBuffers {
    let (vertices, indices) = mesh_usages(rays);
    (
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.mesh_vertices"),
            contents: bytemuck::cast_slice(&mesh.vertices),
            usage: vertices,
        }),
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.mesh_indices"),
            contents: bytemuck::cast_slice(&mesh.indices),
            usage: indices,
        }),
    )
}

fn spans((vertices, indices): MeshBuffers) -> (Span, Span) {
    (vertices.into(), indices.into())
}

/// Usages des sommets et des indices d'un maillage.
fn mesh_usages(rays: bool) -> (wgpu::BufferUsages, wgpu::BufferUsages) {
    let rt_usage = if rays {
        // BLAS_INPUT : géométrie des structures d'accélération (phase 24).
        // COPY_SRC : géométrie relue par l'image de référence (phase 149).
        wgpu::BufferUsages::BLAS_INPUT | wgpu::BufferUsages::COPY_SRC
    } else {
        wgpu::BufferUsages::empty()
    };
    // STORAGE + COPY_DST : maillages déformés hors du moteur de rendu (tissu simulé en calcul
    // GPU, phase 32).
    let vertices =
        wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST;
    (vertices | rt_usage, wgpu::BufferUsages::INDEX | rt_usage)
}

/// Géométrie d'un maillage sur la carte : un tampon à elle, ou sa part d'un tampon partagé.
pub(super) struct Span {
    buffer: wgpu::Buffer,
    start: u64,
    size: u64,
}

impl From<wgpu::Buffer> for Span {
    fn from(buffer: wgpu::Buffer) -> Self {
        Self {
            size: buffer.size(),
            start: 0,
            buffer,
        }
    }
}

impl Span {
    /// Toute cette géométrie, et elle seule.
    pub(super) fn all(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.start..self.start + self.size)
    }

    /// Le tampon qui la contient. Seuls les morceaux d'une casse le partagent.
    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(super) fn size(&self) -> u64 {
        self.size
    }
}

/// Début de chaque géométrie dans un tampon partagé : multiple de la taille d'un sommet, que les
/// structures de rayons comptent en sommets entiers.
const SHELF_STEP: u64 = std::mem::size_of::<Vertex3d>() as u64;
/// Tailles des tampons partagés de sommets et d'indices (octets) : une vitre et un mur brisés.
const SHELF_SIZES: [u64; 2] = [256 << 10, 64 << 10];

/// Morceaux d'une même casse, rangés dans de grands tampons au lieu de deux par morceau : créer
/// un tampon coûte autant que calculer le morceau. Un tampon partagé disparaît avec le dernier
/// morceau qui s'y trouve.
#[derive(Default)]
pub(super) struct Parcel {
    /// Sommets, puis indices.
    shelves: [Option<Shelf>; 2],
}

struct Shelf {
    buffer: wgpu::Buffer,
    /// Contenu depuis le début, pas encore envoyé.
    bytes: Vec<u8>,
}

impl Shelf {
    fn send(self, gpu: &GpuContext) {
        gpu.queue.write_buffer(&self.buffer, 0, &self.bytes);
    }
}

impl Parcel {
    /// Range les sommets et les indices de `mesh` ; rien n'arrive sur la carte avant l'envoi.
    fn mesh(&mut self, gpu: &GpuContext, mesh: &MeshData, rays: bool) -> (Span, Span) {
        let (vertices, indices) = mesh_usages(rays);
        (
            self.put(gpu, 0, bytemuck::cast_slice(&mesh.vertices), vertices),
            self.put(gpu, 1, bytemuck::cast_slice(&mesh.indices), indices),
        )
    }

    fn put(
        &mut self,
        gpu: &GpuContext,
        kind: usize,
        contents: &[u8],
        usage: wgpu::BufferUsages,
    ) -> Span {
        let size = contents.len() as u64;
        let slot = &mut self.shelves[kind];
        let full = |shelf: &Shelf| shelf.bytes.len() as u64 + size > shelf.buffer.size();
        if slot.as_ref().is_some_and(full)
            && let Some(shelf) = slot.take()
        {
            shelf.send(gpu);
        }
        let shelf = slot.get_or_insert_with(|| {
            let size = size.max(SHELF_SIZES[kind]);
            Shelf {
                buffer: gpu.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("se_render.shards"),
                    size,
                    usage: usage | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                bytes: Vec::with_capacity(size as usize),
            }
        });
        let start = shelf.bytes.len() as u64;
        shelf.bytes.extend_from_slice(contents);
        let end = shelf.bytes.len().next_multiple_of(SHELF_STEP as usize);
        shelf.bytes.resize(end, 0);
        Span {
            buffer: shelf.buffer.clone(),
            start,
            size,
        }
    }

    fn send(&mut self, gpu: &GpuContext) {
        for shelf in self.shelves.iter_mut().filter_map(Option::take) {
            shelf.send(gpu);
        }
    }
}

/// Os et poids des sommets, numérotés à partir de `first` ; `None` : maillage sans os.
fn skin_buffer(device: &wgpu::Device, skin: &[SkinVertex], first: u32) -> Option<wgpu::Buffer> {
    (!skin.is_empty()).then(|| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.mesh_skin"),
            contents: bytemuck::cast_slice(&flesh_cache::numbered(skin, first)),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE,
        })
    })
}

/// Tangentes et couleurs des sommets d'une matière à cartes.
fn detail_buffer(device: &wgpu::Device, mesh: &MeshData) -> Option<wgpu::Buffer> {
    // Autant d'entrées que de sommets, sinon le GPU lirait au-delà.
    (!mesh.detail.is_empty() && mesh.detail.len() == mesh.vertices.len()).then(|| {
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.mesh_detail"),
            contents: bytemuck::cast_slice(&mesh.detail),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_SRC,
        })
    })
}

/// Cartes de la matière d'un maillage.
fn maps_of(model: &ModelData, mesh: &MeshData) -> MaterialMaps {
    model
        .materials
        .get(mesh.material)
        .map(|m| m.maps)
        .unwrap_or_default()
}

/// Calculs longs d'un modèle, sans GPU : à faire sur un autre fil que celui de l'image, puis à
/// donner à [`Renderer3d::load_prepared_model`]. Le résultat est celui de
/// [`Renderer3d::load_model`].
#[derive(Debug, PartialEq)]
pub struct ModelPrep {
    /// Phase 92 : niveaux de détail simplifiés (maillages statiques seulement).
    pub(in crate::three) lods: Vec<LodLevel>,
    /// Formes pour les cartes d'ombre ([`crate::three::silhouette`]).
    pub(in crate::three) shapes: Vec<LodLevel>,
    /// Phase 70 : champ de distance (scène simplifiée de Lueur).
    pub(super) field: Option<MeshField>,
    /// Sols du modèle (place de la sonde de réflexion).
    pub(super) floors: Option<Floors>,
    /// Feuilles découpées à leur forme, pour les ombres ray tracées.
    pub(super) cutout: Option<Cutout>,
}

impl ModelPrep {
    /// Prépare `model`, ou relit sa préparation dans le cache des assets préparés s'il est
    /// actif ([`crate::set_prepared_cache_dir`]) : même résultat, des dizaines de fois plus vite.
    #[must_use]
    pub fn new(model: &ModelData) -> Self {
        let Some(dir) = crate::prepared_cache_dir() else {
            return Self::compute(model);
        };
        prep_cache::get(&dir, model, || Self::compute(model))
    }

    pub(super) fn compute(model: &ModelData) -> Self {
        for image in &model.images {
            image.summary();
        }
        let lods = build_lods(model, LodBuild::default());
        Self {
            shapes: silhouettes(model, &lods),
            lods,
            field: MeshField::from_model(model),
            floors: Floors::new(model),
            cutout: Cutout::new(model),
        }
    }
}

/// Niveaux de détail et formes d'ombre d'une pièce ([`Renderer3d::load_part_model`]). Vide par
/// défaut : toujours dessinée entière.
#[derive(Default)]
pub struct PartDetail {
    lods: Vec<LodLevel>,
    shapes: Vec<LodLevel>,
}

impl PartDetail {
    /// Long pour un grand modèle : à calculer hors de l'image.
    #[must_use]
    pub fn new(model: &ModelData) -> Self {
        let lods = build_lods(model, LodBuild::default());
        Self {
            shapes: silhouettes(model, &lods),
            lods,
        }
    }
}

/// Sorte de modèle envoyé au GPU.
pub(super) enum UploadKind {
    /// Modèle chargé par le jeu, avec sa préparation si elle est déjà faite.
    Normal(Option<Box<ModelPrep>>),
    /// Carré fusionné (HLOD), dans l'emplacement donné s'il y en a un.
    Hlod(Option<ModelId>, hlod::MergedParts),
    /// Géométrie calculée par le jeu (phase 119), dans l'emplacement donné s'il y en a un.
    Dynamic(Option<ModelId>),
    /// Pièce d'un objet découpé, avec ses niveaux de détail déjà calculés, et le modèle
    /// dynamique dont elle prend les matériaux.
    Part(PartDetail, Option<ModelId>),
    /// Chevelure (phase 193), dans l'emplacement donné s'il y en a un.
    Hair(Vec<LodLevel>, Option<ModelId>),
    /// Géométrie calculée qui prend les matériaux d'un modèle dynamique déjà envoyé.
    Dressed(Option<ModelId>, ModelId),
    /// Comme `Dressed`, pour un morceau toujours montré à sa taille.
    Shard(Option<ModelId>, ModelId),
}

impl GpuModel {
    /// La forme change d'une image à l'autre : squelette ou tissu simulé.
    pub(super) fn is_animated(&self) -> bool {
        self.live || self.skeleton.is_some()
    }

    /// Sommets portés par des os.
    pub(super) fn skinned_vertices(&self) -> usize {
        let skins = self.meshes.iter().filter_map(|m| m.skin.as_ref());
        skins
            .map(|s| s.size() as usize / std::mem::size_of::<SkinVertex>())
            .sum()
    }

    /// Marge de la sphère englobante : os et blend shapes peuvent sortir de la boîte de repos.
    pub(super) fn slack(&self) -> f32 {
        if self.is_animated() || !self.morph_names.is_empty() {
            1.5
        } else {
            1.0
        }
    }

    /// Maillages du niveau `lod` (0 = modèle complet, à partir de [`FIRST_SHAPE`] : formes pour
    /// les ombres).
    pub(super) fn level(&self, lod: u8) -> &[GpuMesh] {
        if let Some(shape) = lod.checked_sub(FIRST_SHAPE) {
            let shape = self.shapes.get(usize::from(shape));
            return shape.map_or(&self.meshes[..], |l| &l.meshes[..]);
        }
        match lod.checked_sub(1) {
            Some(i) => self
                .lods
                .get(usize::from(i))
                .map_or(&self.meshes[..], |l| &l.meshes[..]),
            None => &self.meshes,
        }
    }

    /// Niveau le plus simple dont l'écart reste sous `tolerance` (même unité que
    /// `error_scale` × l'écart en mètres du modèle).
    pub(super) fn pick_lod(&self, error_scale: f32, tolerance: f32) -> u8 {
        let mut lod = 0;
        for (i, level) in self.lods.iter().enumerate() {
            if level.error * error_scale > tolerance {
                break;
            }
            lod = i as u8 + 1;
        }
        lod
    }
}

/// Premier numéro de niveau des formes pour les ombres.
pub(super) const FIRST_SHAPE: u8 = 128;
/// Écart permis à ces formes, en texels de la carte d'ombre.
const SHAPE_TOLERANCE: f32 = 1.0;

impl GpuModel {
    /// Forme la plus simple à un texel près, si elle a moins de triangles que le niveau `usual`.
    pub(super) fn pick_shape(&self, error_scale: f32, tolerance: f32, usual: u8) -> u8 {
        let most = tolerance.min(SHAPE_TOLERANCE);
        let Some(k) = (self.shapes.iter()).rposition(|s| s.error * error_scale <= most) else {
            return usual;
        };
        let count = |meshes: &[GpuMesh]| meshes.iter().map(|m| m.index_count).sum::<u32>();
        if count(&self.shapes[k].meshes) < count(self.level(usual)) {
            FIRST_SHAPE + k as u8
        } else {
            usual
        }
    }
}

/// Phase 94 : poses des instances lointaines, partagées dans une image.
pub(super) struct PoseCache {
    pub(super) eye: Vec3,
    pub(super) far: f32,
    /// (modèle, clip, temps arrondi, boucle) → premier os dans le tampon des os.
    pub(super) shared: HashMap<(u32, u32, u32, bool), u32>,
    pub(super) hits: u32,
    /// Poses à calculer, chacune avec sa place dans le tampon des os.
    pub(super) jobs: Vec<WantedPose>,
}

/// Phase 94 : copie CPU d'un modèle et pyramide de ses images (niveaux 1, 2…).
pub(super) struct ModelSource {
    pub(super) data: ModelData,
    /// Niveau de chaque image pour un niveau du modèle.
    pub(super) fineness: Fineness,
    /// Calculées la première fois que la mémoire vidéo manque.
    pub(super) pyramids: Vec<OnceLock<Arc<Vec<ImageData>>>>,
    /// Images dont la mémoire vidéo compte avec ce modèle, et non avec un autre.
    pub(super) owned: Vec<bool>,
}

impl ModelSource {
    /// Images de moitié en moitié de l'image `index`.
    pub(super) fn pyramid(&self, index: usize, shared: &SharedImages) -> Option<&[ImageData]> {
        let image = self.data.images.get(index)?;
        let slot = self.pyramids.get(index)?;
        Some(slot.get_or_init(|| shared.pyramid(image)))
    }

    /// Image `index` quand le modèle est au niveau `level` (la plus petite disponible au-delà).
    pub(super) fn image(
        &self,
        index: usize,
        level: u8,
        shared: &SharedImages,
    ) -> Option<&ImageData> {
        let base = self.data.images.get(index)?;
        let level = self.fineness.level(index, level);
        if level == 0 {
            return Some(base);
        }
        let pyramid = self.pyramid(index, shared)?;
        pyramid
            .get(level as usize - 1)
            .or_else(|| pyramid.last())
            .or(Some(base))
    }

    /// Octets des textures par niveau (indice = niveau).
    pub(super) fn texture_bytes(&self, features: wgpu::Features) -> Vec<u64> {
        let uses = MapUses::new(&self.data);
        let mut roles = Vec::new();
        for (i, image) in self.data.images.iter().enumerate() {
            if !self.owned.get(i).copied().unwrap_or(true) {
                continue;
            }
            let Some(&role) = uses.first.get(i) else {
                roles.push((i, image.level_bytes(features, false), false));
                continue;
            };
            let more = uses.more.iter().filter(|u| u.0 == i).map(|u| u.1);
            for role in std::iter::once(role).chain(more) {
                roles.push((
                    i,
                    image.level_bytes(features, role == MapRole::Normal),
                    true,
                ));
            }
        }
        // Toutes les images comptent, même celles d'un autre : les niveaux voulus en dépendent.
        let behind = |i: usize| usize::from(self.fineness.behind.get(i).copied().unwrap_or(0));
        let count = self.data.images.iter().enumerate();
        let count = count
            .map(|(i, d)| d.level_bytes(features, false).len() + behind(i))
            .max();
        (0..count.unwrap_or(1))
            .map(|level| {
                let bytes = roles.iter().map(|(image, levels, mapped)| {
                    let level = level.saturating_sub(behind(*image));
                    let bytes = levels.get(level).or(levels.last()).copied().unwrap_or(0);
                    // Un tiers de plus pour les images réduites.
                    if *mapped { bytes * 4 / 3 } else { bytes }
                });
                bytes.sum()
            })
            .collect()
    }
}

/// Image, usage qu'en fait une matière, et si elle est compressée.
type SharedKey = (ImageKey, Option<MapRole>, bool);

/// Images réduites encore en service, par image et selon qu'elle est compressée.
type Pyramids = HashMap<(ImageKey, bool), Weak<Vec<ImageData>>>;

/// Phase 172 : images communes à plusieurs modèles (une matière posée sur des objets de tailles
/// différentes), envoyées et réduites une seule fois. Rien n'est gardé au-delà du dernier modèle
/// qui s'en sert.
#[derive(Default)]
pub(super) struct SharedImages {
    textures: Mutex<HashMap<SharedKey, Weak<wgpu::Texture>>>,
    pyramids: Mutex<Pyramids>,
    /// Images dont la mémoire vidéo est déjà comptée avec un modèle.
    counted: Mutex<std::collections::HashSet<ImageKey>>,
}

fn shared<K: Eq + std::hash::Hash, T, E>(
    known: &Mutex<HashMap<K, Weak<T>>>,
    key: K,
    make: impl FnOnce() -> Result<T, E>,
) -> Result<Arc<T>, E> {
    let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(ready) = known.get(&key).and_then(Weak::upgrade) {
        return Ok(ready);
    }
    known.retain(|_, item| item.strong_count() > 0);
    let made = Arc::new(make()?);
    known.insert(key, Arc::downgrade(&made));
    Ok(made)
}

impl SharedImages {
    fn texture(
        &self,
        image: &ImageData,
        role: Option<MapRole>,
        send: impl FnOnce() -> Result<wgpu::Texture, RenderError>,
    ) -> Result<Arc<wgpu::Texture>, RenderError> {
        shared(&self.textures, (image.key(), role, image.is_light()), send)
    }

    /// Images réduites, calculées une fois.
    fn pyramid(&self, image: &ImageData) -> Arc<Vec<ImageData>> {
        let make = || Ok::<_, std::convert::Infallible>(image_pyramid(image));
        let Ok(ready) = shared(&self.pyramids, (image.key(), image.is_light()), make);
        ready
    }

    /// `true` la première fois qu'un modèle porte cette image.
    pub(super) fn count(&self, image: &ImageData) -> bool {
        let mut counted = self.counted.lock().unwrap_or_else(PoisonError::into_inner);
        if counted.len() == counted.capacity() {
            counted.retain(ImageKey::alive);
        }
        counted.insert(image.key())
    }
}

/// Phase 94 : vérifie un modèle sans l'envoyer (mêmes erreurs que l'envoi).
pub(super) fn validate_model(gpu: &GpuContext, model: &ModelData) -> Result<(), RenderError> {
    let max = gpu.max_texture_size();
    for image in &model.images {
        if image.width() > max || image.height() > max {
            return Err(RenderError::InvalidImageSize {
                width: image.width(),
                height: image.height(),
                max,
            });
        }
    }
    for material in &model.materials {
        let maps = &material.maps;
        let mut images = [maps.normal, maps.surface, maps.emissive]
            .into_iter()
            .flatten()
            .map(|m| m.image)
            .chain(material.base_color_texture);
        if let Some(index) = images.find(|&i| i >= model.images.len()) {
            return Err(RenderError::Model {
                origin: model.origin.clone(),
                message: format!(
                    "le matériau « {} » utilise l'image n° {index} ; images présentes : {}",
                    material.name,
                    format_ids(0..model.images.len() as u32)
                ),
            });
        }
    }
    for mesh in model.meshes.iter().filter(|m| !m.indices.is_empty()) {
        if mesh.material >= model.materials.len() {
            return Err(RenderError::Model {
                origin: model.origin.clone(),
                message: format!(
                    "le maillage « {} » utilise le matériau n° {} ; matériaux : {}",
                    mesh.name,
                    mesh.material,
                    format_ids(0..model.materials.len() as u32)
                ),
            });
        }
    }
    Ok(())
}

/// Rôle de chaque image d'un modèle à cartes ; vide pour un modèle simple, dont les
/// textures restent sans images réduites.
pub(super) struct MapUses {
    /// Rôle de l'image de même indice.
    first: Vec<MapRole>,
    /// Images utilisées aussi dans un autre rôle.
    more: Vec<(usize, MapRole)>,
}

impl MapUses {
    pub(super) fn new(model: &ModelData) -> Self {
        let mut uses = Self {
            first: Vec::new(),
            more: Vec::new(),
        };
        let mapped = |m: &MaterialData| m.maps.is_active() || m.maps.fine;
        if !model.materials.iter().any(mapped) {
            return uses;
        }
        let mut found: Vec<Option<MapRole>> = vec![None; model.images.len()];
        for m in &model.materials {
            let map = |map: Option<TextureMap>| map.map(|m| m.image);
            for (image, role) in [
                (m.base_color_texture, MapRole::Color),
                (map(m.maps.normal), MapRole::Normal),
                (map(m.maps.surface), MapRole::Data),
                (map(m.maps.emissive), MapRole::Color),
            ] {
                let Some((i, slot)) = image.and_then(|i| Some((i, found.get_mut(i)?))) else {
                    continue;
                };
                if *slot.get_or_insert(role) != role && !uses.more.contains(&(i, role)) {
                    uses.more.push((i, role));
                }
            }
        }
        uses.first = found
            .into_iter()
            .map(|role| role.unwrap_or(MapRole::Color))
            .collect();
        uses
    }

    /// Place de l'image dans les textures envoyées.
    fn slot(&self, image: usize, role: MapRole) -> usize {
        if self.first.get(image).is_none_or(|r| *r == role) {
            return image;
        }
        self.more
            .iter()
            .position(|u| *u == (image, role))
            .map_or(image, |k| self.first.len() + k)
    }
}

/// Octets des textures `images` (rang dans le modèle, image) en mémoire vidéo, sur un GPU qui a ces
/// `features`.
pub(super) fn image_bytes<'a>(
    images: impl IntoIterator<Item = (usize, &'a ImageData)>,
    uses: &MapUses,
    features: wgpu::Features,
) -> u64 {
    let mut total = 0;
    for (i, image) in images {
        let bytes = |role| image.upload(features, role == MapRole::Normal).data.len() as u64;
        let Some(&role) = uses.first.get(i) else {
            total += bytes(MapRole::Color);
            continue;
        };
        let more = uses.more.iter().filter(|u| u.0 == i).map(|u| bytes(u.1));
        // Un tiers de plus pour les images réduites.
        total += (bytes(role) + more.sum::<u64>()) * 4 / 3;
    }
    total
}

/// Octets des maillages d'un modèle en mémoire vidéo (sommets, indices, peau, blend shapes).
pub(super) fn mesh_bytes(model: &ModelData) -> u64 {
    model
        .meshes
        .iter()
        .filter(|m| !m.indices.is_empty())
        .map(|m| {
            let v = m.vertices.len() as u64;
            v * std::mem::size_of::<Vertex3d>() as u64
                + m.indices.len() as u64 * 4
                + std::mem::size_of_val(m.skin.as_slice()) as u64
                + std::mem::size_of_val(m.detail.as_slice()) as u64
                + m.morph_targets.len() as u64 * v * 32
        })
        .sum()
}

/// Phase 91 : sphère englobante (tri des vues) et boîte monde exacte d'une instance.
pub(super) fn instance_bounds(
    i: &ModelInstance,
    model: &GpuModel,
) -> (Sphere, Option<(Vec3, Vec3)>) {
    let (lo, hi) = model.bounds;
    if !(lo.cmple(hi).all() && lo.is_finite() && hi.is_finite()) {
        return (Sphere::unknown(), None);
    }
    let sphere = Sphere::of_box(&i.transform, (lo, hi), model.slack());
    (sphere, Some(world_box(&i.transform, (lo, hi))))
}

/// Boîte monde exacte d'une boîte locale : centre transformé, demi-taille par la matrice
/// absolue.
pub(super) fn world_box(transform: &Mat4, (lo, hi): (Vec3, Vec3)) -> (Vec3, Vec3) {
    let m = Mat3::from_mat4(*transform);
    let center = transform.transform_point3((lo + hi) * 0.5);
    let half = (hi - lo) * 0.5;
    let half = Vec3::new(
        m.row(0).abs().dot(half),
        m.row(1).abs().dot(half),
        m.row(2).abs().dot(half),
    );
    (center - half, center + half)
}

/// Nombre maximal de blend shapes par modèle.
pub const MAX_MORPH_TARGETS: usize = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct MorphInfo {
    /// x : nombre de sommets ; y : nombre de formes qui touchent ce maillage.
    pub(super) counts: [u32; 4],
    /// Place dans les décalages de chaque forme du modèle, plus un ; 0 : elle ne touche pas ce maillage.
    pub(super) map: [[u32; 4]; MAX_MORPH_TARGETS / 4],
}

pub(super) fn weight_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.morph_weights"),
        size: (capacity.max(1) * 4) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(super) fn joint_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.joints"),
        size: (capacity.max(1) * std::mem::size_of::<Mat4>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// Envoie une image de couleur, compressée si le GPU lit son format.
pub(super) fn upload_color(
    gpu: &GpuContext,
    label: &str,
    image: &ImageData,
) -> Result<wgpu::Texture, RenderError> {
    let up = image.upload(gpu.device.features(), false);
    create_texture(gpu, label, image, (up.format, 1), up.data)
}

/// Envoie une image RGBA au GPU dans le format `format`.
pub(crate) fn upload_rgba_format(
    gpu: &GpuContext,
    label: &str,
    image: &ImageData,
    format: wgpu::TextureFormat,
) -> Result<wgpu::Texture, RenderError> {
    create_texture(gpu, label, image, (format, 1), image.rgba())
}

fn create_texture(
    gpu: &GpuContext,
    label: &str,
    image: &ImageData,
    (format, levels): (wgpu::TextureFormat, u32),
    data: &[u8],
) -> Result<wgpu::Texture, RenderError> {
    let max = gpu.max_texture_size();
    if image.width() > max || image.height() > max {
        return Err(RenderError::InvalidImageSize {
            width: image.width(),
            height: image.height(),
            max,
        });
    }
    Ok(gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: image.width(),
                height: image.height(),
                depth_or_array_layers: 1,
            },
            mip_level_count: levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        data,
    ))
}

pub(super) fn override_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("se_render.material_overrides"),
        size: (capacity.max(1) * std::mem::size_of::<OverrideGpu>()) as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Ce que les rayons savent de chaque matière d'un modèle.
struct RaySurfaces {
    uses: MapUses,
    average: Vec<AverageMaterial>,
    /// Part couverte par chaque matière découpée ou mélangée (moyenne de l'alpha).
    cover: Vec<f32>,
    /// Matières dont la texture de couleur est opaque partout.
    opaque: Vec<bool>,
}

impl RaySurfaces {
    fn new(model: &ModelData) -> Self {
        let count = 0..model.materials.len();
        Self {
            uses: MapUses::new(model),
            average: count.clone().map(|i| model.average_material(i)).collect(),
            cover: count.clone().map(|i| model.alpha_cover(i)).collect(),
            opaque: count.map(|i| model.has_opaque_texture(i)).collect(),
        }
    }

    /// Maillage prêt à dessiner, avec ce que les rayons en voient.
    fn mesh(
        &self,
        device: &wgpu::Device,
        model: &ModelData,
        mesh: &MeshData,
        (vertices, indices): (Span, Span),
    ) -> GpuMesh {
        let default = MaterialData::default();
        let m = model.materials.get(mesh.material).unwrap_or(&default);
        let average = self.average.get(mesh.material);
        let own = mesh.mean_color();
        let mean = average.map_or([1.0; 3], |a| a.texture);
        let mut texture: [f32; 3] = std::array::from_fn(|k| mean[k] * own[k]);
        if model.materials.is_empty() {
            texture = [0.8; 3];
        }
        let slot = |map: Option<TextureMap>, role| map.map(|t| self.uses.slot(t.image, role));
        let maps = &m.maps;
        let see_through = maps.see_through();
        let cut = maps.shadow_cut().is_some();
        let cover = self.cover.get(mesh.material).copied().unwrap_or(1.0);
        let glass = (see_through || cut).then(|| {
            let [r, g, b, a] = m.base_color;
            Box::new(MaterialOverride {
                base_color: [r * texture[0], g * texture[1], b * texture[2], a * cover],
                shading: if maps.transmission > 0.0 {
                    ShadingModel::Glass
                } else {
                    ShadingModel::Standard
                },
                opacity: 1.0 - maps.transmission,
                ior: maps.ior,
                metallic: average.map_or(m.metallic, |a| a.metallic),
                roughness: average.map_or(m.roughness, |a| a.roughness),
                emissive: average.map_or(m.emissive, |a| a.emissive),
                ..MaterialOverride::default()
            })
        });
        // Une feuille bouge au vent et une découpe lit sa texture : dessinées entières.
        let still = maps.nature == Nature::None && !see_through && !cut;
        let cells = still.then(|| Cells::of(mesh)).flatten();
        GpuMesh {
            vertices,
            indices,
            cells: cells.map(|(cells, indices)| {
                let sorted = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("se_render.mesh_cells"),
                    contents: bytemuck::cast_slice(&indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
                (cells, sorted)
            }),
            index_count: mesh.indices.len() as u32,
            material: mesh.material,
            skin: None,
            detail: detail_buffer(device, mesh),
            living: maps.nature != Nature::None,
            skin_deep: maps.nature == Nature::Skin,
            hair: maps.nature == Nature::Hair,
            relief: maps.hollow() > 0.0,
            see_through,
            cut,
            open: mesh.is_open(),
            bend: mesh.bend(),
            flat: mesh.flat_glass(),
            opaque: m.base_color[3] >= 1.0 && !see_through && !cut,
            opaque_texture: self.opaque.get(mesh.material).copied().unwrap_or(true),
            morph: None,
            base_color: m.base_color,
            texture_color: texture,
            surface: MeshSurface {
                base_color: m.base_color,
                metallic: average.map_or(m.metallic, |a| a.metallic),
                roughness: average.map_or(m.roughness, |a| a.roughness),
                emissive: average.map_or(m.emissive, |a| a.emissive),
                nature: maps.nature,
                only_soils: only_soils(m),
                texture: m
                    .base_color_texture
                    .map(|i| self.uses.slot(i, MapRole::Color)),
            },
            maps: (!mesh.detail.is_empty()).then(|| {
                Box::new(MeshMaps {
                    uniform: MaterialUniform::new(model, mesh.material, m),
                    textures: [
                        slot(maps.normal, MapRole::Normal),
                        slot(maps.surface, MapRole::Data),
                        slot(maps.emissive, MapRole::Color),
                    ],
                })
            }),
            glass,
        }
    }
}

impl Renderer3d {
    /// Envoie les textures (images `images`, une par image du modèle) et crée les groupes
    /// de matériaux d'un modèle.
    pub(super) fn upload_materials(
        &self,
        gpu: &GpuContext,
        model: &ModelData,
        images: &[&ImageData],
        smaller: impl Fn(usize) -> Vec<ImageData>,
    ) -> Result<(Vec<Arc<wgpu::Texture>>, Vec<wgpu::BindGroup>), RenderError> {
        let device = &gpu.device;
        let uses = MapUses::new(model);
        let mut textures = Vec::with_capacity(images.len());
        let mapped = uses.first.iter().copied().enumerate();
        for (i, role) in mapped.chain(uses.more.iter().copied()) {
            let Some(image) = images.get(i) else {
                continue;
            };
            textures.push(self.shared_images.texture(image, Some(role), || {
                let up = image.upload_map(device.features(), role, &smaller(i));
                create_texture(
                    gpu,
                    &format!("se_render.model_map_{i}"),
                    image,
                    (up.format, up.levels),
                    &up.data,
                )
            })?);
        }
        let plain = if uses.first.is_empty() { images } else { &[] };
        for (i, image) in plain.iter().enumerate() {
            textures.push(self.shared_images.texture(image, None, || {
                upload_color(gpu, &format!("se_render.model_texture_{i}"), image)
            })?);
        }
        let views: Vec<wgpu::TextureView> = textures
            .iter()
            .map(|t| t.create_view(&wgpu::TextureViewDescriptor::default()))
            .collect();
        let mut materials = Vec::with_capacity(model.materials.len());
        for (index, material) in model.materials.iter().enumerate() {
            let uniform = MaterialUniform::new(model, index, material);
            let view_of = |image: Option<usize>, role| match image {
                Some(index) => views.get(uses.slot(index, role)).ok_or_else(|| {
                    RenderError::Model {
                        origin: model.origin.clone(),
                        message: format!(
                            "le matériau « {} » utilise l'image n° {index} ; images présentes : {}",
                            material.name,
                            format_ids(0..images.len() as u32)
                        ),
                    }
                }),
                None => Ok(&self.white),
            };
            let map = |map: Option<TextureMap>| map.map(|m| m.image);
            let color = view_of(material.base_color_texture, MapRole::Color)?;
            let normal = view_of(map(material.maps.normal), MapRole::Normal)?;
            let surface = view_of(map(material.maps.surface), MapRole::Data)?;
            let emissive = view_of(map(material.maps.emissive), MapRole::Color)?;
            let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("se_render.material_uniform"),
                contents: bytemuck::bytes_of(&uniform),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            materials.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.material_group"),
                layout: &self.material_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(color),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        // Un modèle simple garde ses textures sans images réduites.
                        resource: wgpu::BindingResource::Sampler(if uses.first.is_empty() {
                            &self.sampler
                        } else {
                            &self.map_sampler
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(normal),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(surface),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(emissive),
                    },
                ],
            }));
        }
        Ok((textures, materials))
    }

    /// Blend shapes d'un maillage, `None` s'il n'en a pas.
    fn morph_group(
        &self,
        device: &wgpu::Device,
        mesh: &MeshData,
        morph_names: &[String],
    ) -> Option<wgpu::BindGroup> {
        if mesh.morph_targets.is_empty() {
            return None;
        }

        let mut info = MorphInfo {
            counts: [mesh.vertices.len() as u32, 0, 0, 0],
            map: [[0; 4]; MAX_MORPH_TARGETS / 4],
        };
        let still = |v: &[f32; 3]| v.iter().all(|c| *c == 0.0);
        let mut deltas: Vec<[f32; 4]> = Vec::new();
        for target in &mesh.morph_targets {
            let Some(global) = morph_names.iter().position(|n| *n == target.name) else {
                continue;
            };
            // Une forme qui ne touche pas ce maillage (un sourire sur les cils) ne coûte rien.
            if target.positions.iter().chain(&target.normals).all(still) {
                continue;
            }
            info.counts[1] += 1;
            info.map[global / 4][global % 4] = info.counts[1];
            for (p, n) in target.positions.iter().zip(&target.normals) {
                deltas.push([p[0], p[1], p[2], 0.0]);
                deltas.push([n[0], n[1], n[2], 0.0]);
            }
        }
        if deltas.is_empty() {
            deltas.push([0.0; 4]);
        }
        let info_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.morph_info"),
            contents: bytemuck::bytes_of(&info),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let delta_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("se_render.morph_deltas"),
            contents: bytemuck::cast_slice(&deltas),
            usage: wgpu::BufferUsages::STORAGE,
        });
        Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.morph_group"),
            layout: &self.morph_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: info_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: delta_buffer.as_entire_binding(),
                },
            ],
        }))
    }

    /// Envoie les maillages d'un modèle (sommets, indices, peau, blend shapes).
    pub(super) fn upload_meshes(
        &self,
        gpu: &GpuContext,
        model: &ModelData,
        morph_names: &[String],
        material_count: usize,
        ready: Vec<(Span, Span)>,
    ) -> Result<Vec<GpuMesh>, RenderError> {
        let device = &gpu.device;
        let mut ready = ready.into_iter();
        let surfaces = RaySurfaces::new(model);
        let mut skinned = 0;
        let mut meshes = Vec::with_capacity(model.meshes.len());
        for mesh in &model.meshes {
            if mesh.indices.is_empty() {
                continue;
            }
            let morph = self.morph_group(device, mesh, morph_names);
            if mesh.material >= material_count {
                return Err(RenderError::Model {
                    origin: model.origin.clone(),
                    message: format!(
                        "le maillage « {} » utilise le matériau n° {} ; matériaux : {}",
                        mesh.name,
                        mesh.material,
                        format_ids(0..material_count as u32)
                    ),
                });
            }
            let buffers = match ready.next() {
                Some(buffers) => buffers,
                None => spans(mesh_buffers(device, mesh, self.rt.is_some())),
            };
            let first = skinned;
            skinned += mesh.skin.len() as u32;
            meshes.push(GpuMesh {
                skin: skin_buffer(device, &mesh.skin, first),
                morph,
                ..surfaces.mesh(device, model, mesh, buffers)
            });
        }
        Ok(meshes)
    }

    /// Envoie les feuilles découpées du modèle `id`, à la place de celles d'avant.
    fn upload_cutout(
        &mut self,
        gpu: &GpuContext,
        id: ModelId,
        cutout: Option<Cutout>,
    ) -> Option<CutoutBuffers> {
        let rt = self.rt.as_mut()?;
        let size = cutout.as_ref().map(|c| {
            let (vertices, indices) = (c.positions.len() as u32, c.indices.len() as u32);
            vec![(0, vertices, indices)]
        });
        rt.tracer.set_meshes(CUTOUT_RAY_KEY | id.0, size.as_slice());
        let cutout = cutout?;
        let init = |label: &str, contents: &[u8]| {
            gpu.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage: wgpu::BufferUsages::BLAS_INPUT,
                })
        };
        Some(CutoutBuffers {
            vertices: init(
                "se_render.cutout_vertices",
                bytemuck::cast_slice(&cutout.positions),
            ),
            indices: init(
                "se_render.cutout_indices",
                bytemuck::cast_slice(&cutout.indices),
            ),
            meshes: cutout.meshes,
        })
    }

    /// Envoie un modèle au GPU et renvoie son identifiant.
    ///
    /// # Errors
    /// [`RenderError::Model`] si un matériau référence une image absente,
    /// [`RenderError::InvalidImageSize`] pour une texture trop grande.
    ///
    /// Phase 94 : avec le streaming actif (réglage `streaming`, actif par défaut), une copie
    /// du modèle reste en mémoire vive pour le renvoyer au GPU après un déchargement.
    pub fn load_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(gpu, model, UploadKind::Normal(None))
    }

    /// Comme [`Self::load_model`], avec les calculs longs déjà faits par [`ModelPrep::new`]
    /// sur ce même `model`.
    ///
    /// # Errors
    /// Voir [`Self::load_model`].
    pub fn load_prepared_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        prep: ModelPrep,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(gpu, model, UploadKind::Normal(Some(Box::new(prep))))
    }

    /// Jusqu'à [`Self::send_parcel`], les morceaux de [`Self::load_shard_model`] sont mis de côté
    /// dans des tampons communs : un mur brisé en envoie des dizaines à la même image.
    pub fn open_parcel(&mut self) {
        self.parcel.get_or_insert_default();
    }

    /// Envoie ce qui a été mis de côté depuis [`Self::open_parcel`]. À appeler avant de dessiner.
    pub fn send_parcel(&mut self, gpu: &GpuContext) {
        if let Some(mut parcel) = self.parcel.take() {
            parcel.send(gpu);
        }
    }

    /// Phase 119 : envoie une géométrie calculée par le jeu (morceaux d'un mur, corps mou),
    /// sans niveaux de détail ni copie en mémoire vive. `slot` : modèle dynamique qui ne sert
    /// plus, remplacé par celui-ci.
    ///
    /// # Errors
    /// Voir [`Self::load_model`].
    pub fn load_dynamic_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        slot: Option<ModelId>,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(gpu, model, UploadKind::Dynamic(slot))
    }

    /// Comme [`Self::load_dynamic_model`], avec les matériaux et les textures du modèle
    /// dynamique `like`, sans les renvoyer : les pièces d'une voiture abîmée. `model` a les
    /// mêmes matériaux, dans le même ordre ; ses images ne servent qu'aux couleurs moyennes
    /// des reflets.
    ///
    /// # Errors
    /// Voir [`Self::load_model`] ; `like` inconnu.
    pub fn load_dynamic_model_like(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        slot: Option<ModelId>,
        like: ModelId,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(gpu, model, UploadKind::Dressed(slot, like))
    }

    /// Comme [`Self::load_dynamic_model_like`], pour un morceau d'objet brisé, toujours montré à
    /// sa taille : trop étroit pour qu'on marche dessus, ses surfaces ne sont pas relevées.
    ///
    /// # Errors
    /// Voir [`Self::load_dynamic_model_like`].
    pub fn load_shard_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        slot: Option<ModelId>,
        like: ModelId,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(gpu, model, UploadKind::Shard(slot, like))
    }

    /// Pièce d'un objet découpé qui ne changera plus (roue, caisse) : comme
    /// [`Self::load_dynamic_model`] ou [`Self::load_dynamic_model_like`], avec ses niveaux de
    /// détail, que [`PartDetail::new`] calcule sur un autre fil.
    ///
    /// # Errors
    /// Voir [`Self::load_dynamic_model_like`].
    pub fn load_part_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        detail: PartDetail,
        like: Option<ModelId>,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(gpu, model, UploadKind::Part(detail, like))
    }

    /// Chevelure ou barbe (phase 193) ; `slot` : ancienne chevelure qui ne sert plus, remplacée.
    ///
    /// # Errors
    /// Voir [`Self::load_model`].
    pub fn load_hair(
        &mut self,
        gpu: &GpuContext,
        hair: &crate::HairModel,
        slot: Option<ModelId>,
    ) -> Result<ModelId, RenderError> {
        self.upload_model(
            gpu,
            &hair.model,
            UploadKind::Hair(hair.levels.clone(), slot),
        )
    }

    /// Envoie un modèle au GPU. Un modèle fusionné (HLOD, phase 92) n'a ni niveaux de
    /// détail ni champ de Lueur, et peut réutiliser un emplacement ; il a une structure de
    /// rayons, sinon ses objets manqueraient dans les ombres et reflets ray tracés ;
    /// il reste toujours en mémoire vidéo (phase 94).
    pub(super) fn upload_model(
        &mut self,
        gpu: &GpuContext,
        model: &ModelData,
        kind: UploadKind,
    ) -> Result<ModelId, RenderError> {
        let normal = matches!(kind, UploadKind::Normal(_));
        let shard = matches!(kind, UploadKind::Shard(..));
        let like = match kind {
            UploadKind::Dressed(_, like) | UploadKind::Shard(_, like) => Some(like),
            UploadKind::Part(_, like) => like,
            _ => None,
        };
        let mut levels = Vec::new();
        let mut shapes = Vec::new();
        let mut prep = None;
        let (slot, merged, mut ready, bounds) = match kind {
            UploadKind::Normal(ready) => {
                prep = ready.map(|p| *p);
                (None, None, Vec::new(), None)
            }
            UploadKind::Part(detail, _) => {
                levels = detail.lods;
                shapes = detail.shapes;
                (None, None, Vec::new(), None)
            }
            UploadKind::Hair(lods, slot) => {
                levels = lods;
                (slot, None, Vec::new(), None)
            }
            UploadKind::Dynamic(slot)
            | UploadKind::Dressed(slot, _)
            | UploadKind::Shard(slot, _) => (slot, None, Vec::new(), None),
            UploadKind::Hlod(slot, ready) => {
                let buffers = ready.buffers.into_iter().map(spans).collect();
                (slot, Some(ready.color), buffers, Some(ready.bounds))
            }
        };
        let device = &gpu.device;
        if shard && let Some(parcel) = self.parcel.as_mut() {
            let rays = self.rt.is_some();
            let drawn = model.meshes.iter().filter(|m| !m.indices.is_empty());
            ready = drawn.map(|m| parcel.mesh(gpu, m, rays)).collect();
        }
        self.detail_used |= model.meshes.iter().any(|m| !m.detail.is_empty());
        self.living_used |= model
            .materials
            .iter()
            .any(|m| m.maps.nature != Nature::None);
        self.relief_used |= model.materials.iter().any(|m| m.maps.hollow() > 0.0);
        let morph_names = model.morph_names();
        if morph_names.len() > MAX_MORPH_TARGETS {
            return Err(RenderError::Model {
                origin: model.origin.clone(),
                message: format!(
                    "{} blend shapes ; {MAX_MORPH_TARGETS} au plus par modèle",
                    morph_names.len()
                ),
            });
        }
        // Phase 94 : avec le streaming, un modèle qui ferait dépasser le budget n'est pas
        // envoyé tout de suite : il le sera quand une vue le demandera.
        let full = mesh_bytes(model)
            + image_bytes(
                model.images.iter().enumerate(),
                &MapUses::new(model),
                device.features(),
            );
        let deferred = normal
            && self.streaming_on
            && self.residency.resident_bytes() + full > self.stream_budget;
        let (textures, materials, meshes) = if deferred {
            validate_model(gpu, model)?;
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            let (textures, materials) = match like {
                Some(like) => {
                    let known = self.models.get(like.0 as usize).filter(|m| {
                        m.origin.is_empty() && m.materials.len() == model.materials.len()
                    });
                    let known = known.ok_or_else(|| RenderError::Model {
                        origin: model.origin.clone(),
                        message: format!(
                            "le modèle {} n'a pas les {} matériaux attendus ; modèles chargés : {}",
                            like.0,
                            model.materials.len(),
                            format_ids(0..self.models.len() as u32)
                        ),
                    })?;
                    (known.textures.clone(), known.materials.clone())
                }
                None => {
                    let images: Vec<&ImageData> = model.images.iter().collect();
                    self.upload_materials(gpu, model, &images, |_| Vec::new())?
                }
            };
            let mut meshes =
                self.upload_meshes(gpu, model, &morph_names, materials.len(), ready)?;
            if let Some(color) = merged {
                // Les rayons ne lisent pas la palette : couleur moyenne du carré.
                for mesh in &mut meshes {
                    mesh.base_color = color;
                    mesh.texture_color = [1.0; 3];
                }
            }
            (textures, materials, meshes)
        };
        let id = match slot {
            Some(slot) if (slot.0 as usize) < self.models.len() => slot,
            _ => ModelId(self.models.len() as u32),
        };
        if let Some(rt) = self.rt.as_mut() {
            // Maillages statiques seulement : squelette et blend shapes gardent la carte d'ombre.
            // Les opaques ensemble ; un verre a son propre masque.
            let mut groups = vec![Vec::new()];
            for (index, mesh) in model.meshes.iter().enumerate() {
                if mesh.skin.is_empty() && mesh.morph_targets.is_empty() && !mesh.indices.is_empty()
                {
                    let (vertices, indices) = (mesh.vertices.len(), mesh.indices.len());
                    let part = (index, vertices as u32, indices as u32);
                    if meshes.get(index).is_some_and(|m| m.glass.is_some()) {
                        groups.push(vec![part]);
                    } else {
                        groups[0].push(part);
                    }
                }
            }
            rt.tracer.set_meshes(id.0, &groups);
        }
        let mut cutout = None;
        let floors = if normal {
            let ModelPrep {
                lods,
                shapes: outlines,
                field,
                floors,
                cutout: cut,
            } = prep.unwrap_or_else(|| ModelPrep::new(model));
            cutout = cut;
            self.lueur.add_model(id.0, model, field);
            levels = lods;
            shapes = outlines;
            floors
        } else if merged.is_none() && !(shard && Floors::is_too_narrow(model)) {
            Floors::new(model)
        } else {
            None
        };
        let cutout = self.upload_cutout(gpu, id, cutout);
        // Phase 92 : géométrie apportée aux HLOD (niveau le plus simple), modèles statiques.
        let hlod_source = (normal && !model.is_skinned())
            .then(|| HlodSource::new(model, levels.last().map(|l| &l.meshes[..])))
            .flatten()
            .map(Arc::new);
        let surfaces = RaySurfaces::new(model);
        let simpler = |mesh: &MeshData| {
            let init = |label: &str, contents: &[u8], usage| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
            };
            let buffers = (
                init(
                    "se_render.lod_vertices",
                    bytemuck::cast_slice(&mesh.vertices),
                    wgpu::BufferUsages::VERTEX,
                ),
                init(
                    "se_render.lod_indices",
                    bytemuck::cast_slice(&mesh.indices),
                    wgpu::BufferUsages::INDEX,
                ),
            );
            GpuMesh {
                skin: skin_buffer(device, &mesh.skin, 0),
                morph: self.morph_group(device, mesh, &morph_names),
                ..surfaces.mesh(device, model, mesh, spans(buffers))
            }
        };
        // Une matière découpée garde sa texture : ses maillages accompagnent chaque forme.
        let cut: Vec<&MeshData> = (model.meshes.iter())
            .filter(|m| !m.indices.is_empty())
            .filter(|m| !is_solid(model, m) && !maps_of(model, m).see_through())
            .collect();
        let sent = |levels: Vec<LodLevel>, others: &[&MeshData]| -> Vec<GpuLod> {
            (levels.iter())
                .map(|level| GpuLod {
                    meshes: (level.meshes.iter().chain(others.iter().copied()))
                        .map(simpler)
                        .collect(),
                    error: level.error,
                })
                .collect()
        };
        let (lods, shapes) = (sent(levels, &[]), sent(shapes, &cut));
        let bounds = bounds
            .or_else(|| model.bounds())
            .unwrap_or((Vec3::ZERO, Vec3::ZERO));
        let revision = self
            .models
            .get(id.0 as usize)
            .map_or(0, |old| old.revision.wrapping_add(1));
        if model.skeleton.body.is_some() {
            self.flesh.prepare(gpu);
        }
        let every = meshes.iter().chain(lods.iter().flat_map(|l| &l.meshes));
        let gpu_model = GpuModel {
            living: meshes.iter().any(|m| m.living),
            kinds: readiness::mesh_kinds(every),
            revision,
            reshaped: false,
            // Carrés fusionnés : après tous les modèles du jeu.
            rank: HLOD_RANK | id.0,
            merged: merged.is_some(),
            origin: if normal {
                model.origin.clone()
            } else {
                String::new()
            },
            bends: merged.is_none() && meshes.iter().any(|m| m.bend.is_some()),
            meshes,
            lods,
            shapes,
            live: false,
            hlod_source,
            radius: (bounds.1 - bounds.0).length() * 0.5,
            morph_names,
            materials,
            bounds,
            floors,
            cutout,
            see_through: model.meshes.iter().any(|m| maps_of(model, m).see_through()),
            solid: normal && !model.is_skinned() && model.fills_its_box(),
            skeleton: model.is_skinned().then(|| model.skeleton.clone()),
            textures,
        };
        match self.models.get_mut(id.0 as usize) {
            Some(slot) => *slot = gpu_model,
            None => {
                self.models.push(gpu_model);
                // Phase 94 : un modèle fusionné (HLOD) est suivi mais épinglé.
                if normal {
                    self.ranks_dirty = true;
                    self.track_model(device.features(), model, !deferred);
                } else {
                    self.track_pinned(device.features(), model, like.is_some());
                }
            }
        }
        Ok(id)
    }

    /// Phase 105 : classe les modèles du jeu par nom. À profondeur égale, le dernier dessiné
    /// gagne le pixel : avec le numéro de chargement comme clé, la même scène rechargée dans
    /// un autre ordre donnait une image un peu différente.
    pub(super) fn rank_models(&mut self) {
        if !std::mem::take(&mut self.ranks_dirty) {
            return;
        }
        let mut ids: Vec<usize> = (0..self.models.len())
            .filter(|&i| !self.models[i].origin.is_empty())
            .collect();
        ids.sort_by(|&a, &b| {
            self.models[a]
                .origin
                .cmp(&self.models[b].origin)
                .then(a.cmp(&b))
        });
        for (rank, i) in ids.into_iter().enumerate() {
            self.models[i].rank = rank as u32;
        }
        self.steady.ranks_changed();
    }

    /// Noms des blend shapes du modèle `id` (ordre des poids de
    /// [`ModelInstance::morph_weights`]) ; vide si le modèle n'en a pas ou n'existe pas.
    #[must_use]
    pub fn morph_names(&self, id: ModelId) -> &[String] {
        self.models
            .get(id.0 as usize)
            .map_or(&[], |m| m.morph_names.as_slice())
    }

    /// Tampon de sommets ([`Vertex3d`], usages `VERTEX | STORAGE | COPY_DST`) du maillage
    /// `mesh` du modèle `id` : un shader de calcul peut y écrire directement (tissu simulé).
    #[must_use]
    pub fn mesh_vertex_buffer(&mut self, id: ModelId, mesh: usize) -> Option<&wgpu::Buffer> {
        // Phase 94 : tampon écrit hors du moteur de rendu : le modèle n'est plus déchargé.
        self.residency.pin(id.0);
        let model = self.models.get_mut(id.0 as usize)?;
        // Les niveaux de détail et la version fusionnée au loin garderaient l'ancienne forme.
        model.live = true;
        model.lods.clear();
        model.shapes.clear();
        model.hlod_source = None;
        model.floors = None;
        model.cutout = None;
        // Rayons et champ de Lueur aussi : la carte d'ombre prend le relais, comme pour un
        // personnage.
        self.lueur.forget_model(id.0);
        if let Some(rt) = self.rt.as_mut() {
            rt.tracer.remove_mesh((id.0, mesh));
            rt.tracer.set_meshes(CUTOUT_RAY_KEY | id.0, &[]);
        }
        let mesh = model.meshes.get_mut(mesh)?;
        mesh.cells = None;
        Some(&mesh.vertices.buffer)
    }

    /// Remplace les sommets du maillage `mesh` du modèle `id` (même nombre de sommets).
    ///
    /// # Errors
    /// [`RenderError::Model`] si le modèle ou le maillage n'existe pas ou si le nombre de
    /// sommets diffère.
    pub fn update_mesh_vertices(
        &mut self,
        gpu: &GpuContext,
        id: ModelId,
        mesh: usize,
        vertices: &[Vertex3d],
    ) -> Result<(), RenderError> {
        let fail = |message: String| RenderError::Model {
            origin: format!("modèle {}", id.0),
            message,
        };
        // Phase 94 : sommets modifiés hors du moteur de rendu : plus de déchargement.
        self.residency.pin(id.0);
        let model = self.models.get(id.0 as usize).ok_or_else(|| {
            fail(format!(
                "introuvable ; modèles chargés : {}",
                format_ids(0..self.models.len() as u32)
            ))
        })?;
        let gpu_mesh = model.meshes.get(mesh).ok_or_else(|| {
            fail(format!(
                "maillage {mesh} introuvable ; maillages : {}",
                format_ids(0..model.meshes.len() as u32)
            ))
        })?;
        let expected = gpu_mesh.vertices.size() as usize / std::mem::size_of::<Vertex3d>();
        if vertices.len() != expected {
            return Err(fail(format!(
                "{} sommets fournis pour le maillage {mesh} qui en a {expected}",
                vertices.len()
            )));
        }
        // Un sommet mis de côté ne doit pas arriver après celui qui le remplace.
        if let Some(parcel) = self.parcel.as_mut() {
            parcel.send(gpu);
        }
        let Span { buffer, start, .. } = &gpu_mesh.vertices;
        gpu.queue
            .write_buffer(buffer, *start, bytemuck::cast_slice(vertices));
        // Phase 119 : ombres et rayons suivent la nouvelle forme.
        if let Some(model) = self.models.get_mut(id.0 as usize) {
            model.revision = model.revision.wrapping_add(1);
            model.reshaped = true;
            if let Some(mesh) = model.meshes.get_mut(mesh) {
                mesh.cells = None;
            }
            model.shapes.clear();
            model.cutout = None;
        }
        if let Some(rt) = self.rt.as_mut() {
            rt.tracer.set_meshes(CUTOUT_RAY_KEY | id.0, &[]);
            rt.tracer.mesh_changed((id.0, mesh));
        }
        Ok(())
    }

    /// Efface des objets du carré fusionné `id` : leurs triangles, ramenés en un point, n'ont plus
    /// de surface. Ombres et rayons suivent.
    pub(super) fn wipe_vertices(&mut self, gpu: &GpuContext, id: ModelId, shares: &[hlod::Share]) {
        let Some(model) = self.models.get_mut(id.0 as usize) else {
            return;
        };
        let Some(Span {
            buffer,
            start,
            size,
        }) = model.meshes.first().map(|m| &m.vertices)
        else {
            return;
        };
        let step = std::mem::size_of::<Vertex3d>() as u64;
        for &[first, count] in shares {
            let (at, len) = (u64::from(first) * step, u64::from(count) * step);
            if at + len <= *size {
                gpu.queue
                    .write_buffer(buffer, start + at, &vec![0; len as usize]);
            }
        }
        model.revision = model.revision.wrapping_add(1);
        if let Some(rt) = self.rt.as_mut() {
            rt.tracer.mesh_changed((id.0, 0));
        }
    }

    /// Remplace la boîte englobante d'un modèle (maillage déformé : cadrage, ombres).
    pub fn set_model_bounds(&mut self, id: ModelId, bounds: (Vec3, Vec3)) {
        if let Some(model) = self.models.get_mut(id.0 as usize) {
            model.bounds = bounds;
        }
    }

    /// Nombre de modèles chargés.
    #[must_use]
    pub fn model_count(&self) -> usize {
        self.models.len()
    }

    /// Squelette (nœuds, peaux, clips) du modèle `id`, s'il en a un.
    #[must_use]
    pub fn skeleton(&self, id: ModelId) -> Option<&Skeleton> {
        self.models.get(id.0 as usize)?.skeleton.as_ref()
    }

    /// Indice du clip d'animation `name` du modèle `id`.
    ///
    /// # Errors
    /// [`RenderError::Model`] avec la liste des clips existants si `name` est inconnu ou
    /// si le modèle n'a pas de squelette.
    pub fn clip_index(&self, id: ModelId, name: &str) -> Result<usize, RenderError> {
        let skeleton = self
            .models
            .get(id.0 as usize)
            .and_then(|m| m.skeleton.as_ref());
        match skeleton {
            Some(skeleton) => skeleton.clip_index(name).ok_or_else(|| RenderError::Model {
                origin: format!("modèle {}", id.0),
                message: format!(
                    "animation « {name} » introuvable ; animations : {}",
                    skeleton.clip_names().join(", ")
                ),
            }),
            None => Err(RenderError::Model {
                origin: format!("modèle {}", id.0),
                message: format!("pas de squelette : impossible de jouer « {name} »"),
            }),
        }
    }

    /// Boîte englobante d'un modèle (repère du modèle).
    #[must_use]
    pub fn model_bounds(&self, id: ModelId) -> Option<(Vec3, Vec3)> {
        self.models.get(id.0 as usize).map(|m| m.bounds)
    }

    /// Boîte pleine du modèle `id` pour les effets (fumée, étincelles) ; `None` s'il est ajouré,
    /// animé ou inconnu.
    #[must_use]
    pub fn solid_box(&self, id: ModelId) -> Option<(Vec3, Vec3)> {
        self.models
            .get(id.0 as usize)
            .filter(|m| m.solid)
            .map(|m| m.bounds)
    }

    /// Boîte englobante (monde) de toutes les instances ; `None` si la liste est vide.
    #[must_use]
    pub fn scene_bounds(&self, instances: &[ModelInstance]) -> Option<(Vec3, Vec3)> {
        let mut acc: Option<(Vec3, Vec3)> = None;
        for instance in instances {
            let Some((lo, hi)) = self.model_bounds(instance.model) else {
                continue;
            };
            for i in 0..8 {
                let corner = Vec3::new(
                    if i & 1 == 0 { lo.x } else { hi.x },
                    if i & 2 == 0 { lo.y } else { hi.y },
                    if i & 4 == 0 { lo.z } else { hi.z },
                );
                let p = instance.transform.transform_point3(corner);
                acc = Some(match acc {
                    None => (p, p),
                    Some((min, max)) => (min.min(p), max.max(p)),
                });
            }
        }
        acc
    }

    /// Modèles et shaders des objets de `changed` : les autres ont été vérifiés avant, et rien
    /// de chargé ne disparaît.
    pub(super) fn check_instances(
        &self,
        instances: &[ModelInstance],
        changed: &steady::Changed,
    ) -> Result<(), RenderError> {
        match changed {
            steady::Changed::All => {
                self.check_models(instances)?;
                self.check_shaders(instances)
            }
            steady::Changed::Some(places) => {
                let changed: Vec<&ModelInstance> = (places.iter())
                    .filter_map(|&k| instances.get(k as usize))
                    .collect();
                self.check_models(&changed)?;
                self.check_shaders(&changed)
            }
        }
    }

    fn check_models<T: Borrow<ModelInstance> + Sync>(
        &self,
        instances: &[T],
    ) -> Result<(), RenderError> {
        let count = self.models.len();
        // En parallèle : ce seul parcours prenait plusieurs millisecondes pour 100 000 objets.
        let bad = par_chunks(instances, |part, _| {
            let mut models = part.iter().map(Borrow::borrow).filter(|i| !i.is_absent());
            models
                .find(|i| i.model.0 as usize >= count)
                .map(|i| i.model.0)
        });
        if let Some(requested) = bad.into_iter().flatten().next() {
            return Err(RenderError::UnknownModel {
                requested,
                existing: format_ids(0..self.models.len() as u32),
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Une trame fine a ses images réduites sans passer au shader complet.
    #[test]
    fn a_fine_pattern_gets_smaller_images_only() {
        let mut model = ModelData {
            origin: "étoffe".into(),
            meshes: Vec::new(),
            materials: vec![MaterialData {
                base_color_texture: Some(0),
                ..MaterialData::default()
            }],
            images: vec![ImageData::from_rgba(1, 1, vec![255; 4]).unwrap()],
            skeleton: Skeleton::default(),
            notes: Vec::new(),
            lods: Vec::new(),
        };
        assert!(MapUses::new(&model).first.is_empty());
        model.materials[0].maps.fine = true;
        assert_eq!(MapUses::new(&model).first.len(), 1);
        assert!(!model.materials[0].maps.is_active());
    }
}
