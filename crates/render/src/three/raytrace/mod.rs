//! Phase 24 : ray tracing matériel (GPU qui annoncent `EXPERIMENTAL_RAY_QUERY`).
//!
//! - une BLAS (structure d'accélération de géométrie) par maillage statique, construite au
//!   chargement du modèle ;
//! - deux TLAS : le décor immobile, refaite seulement quand il change, et les modèles qui
//!   bougent, refaite à chaque image ; chaque rayon interroge les deux, l'image est la même
//!   qu'avec une seule ;
//! - ombres du soleil par requête de rayon dans le shader PBR (`shadow_rt.wgsl`) ;
//! - phase 104 (« Rayons ») : ombres douces, reflets, occlusion ambiante, path tracing temps
//!   réel et débruitage (`hybrid.rs`). Le path tracing lui-même (temps réel et captures) est
//!   l'image de référence de la phase 149 (`three::reference`).
//!
//! Sur un GPU sans ray tracing, rien de ce module n'est créé : le rendu garde la carte
//! d'ombre et la capture classique (voir [`crate::GpuContext::ray_tracing`]).

mod hybrid;
mod light;

use std::collections::HashMap;

use glam::Mat4;

use crate::GpuContext;

pub use hybrid::RayTracingStats;
pub(crate) use hybrid::{
    GBuffer, HybridOutput, HybridRequest, HybridTracer, MAX_LAMPS, PathRequest, RayScene, RtFrame,
};
pub(crate) use light::{LightRequest, PathLight};

/// BLAS d'un maillage et la description de sa géométrie.
struct MeshBlas {
    blas: wgpu::Blas,
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
    built: bool,
    /// Un carré HLOD refait garde son identifiant et sa position, mais plus sa géométrie : ce
    /// numéro, propre à chaque maillage ajouté, entre dans l'empreinte des instances.
    version: u64,
}

/// Matériau moyen d'un objet, lu au point touché par un rayon (`instance_custom_data`).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct HitMaterial {
    pub color: [f32; 3],
    pub metallic: f32,
    /// Lumière émise.
    pub emission: [f32; 3],
    pub roughness: f32,
}

/// Une instance de la TLAS : maillage (modèle, n°), transformation, matériau.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TraceInstance {
    pub model: u32,
    pub mesh: usize,
    pub transform: Mat4,
    pub material: HitMaterial,
    /// Verre ou alpha : les rayons d'ombre de la référence le traversent.
    /// Part de lumière qui traverse l'objet ; `None` : opaque.
    pub through: Option<f32>,
    /// Surface d'une lampe : vue dans les reflets, elle ne fait pas d'ombre à sa propre lumière.
    pub lamp: bool,
    /// Carré de décor lointain fusionné (HLOD).
    pub merged: bool,
    /// Rang de l'objet dans la liste dessinée ([`NO_SOURCE`] : maillage simplifié).
    pub source: u32,
    /// Empreinte de l'instance et de la version de son maillage (voir [`Self::hashed`]).
    pub hash: u64,
}

impl TraceInstance {
    /// L'instance avec son empreinte ; `version` : voir [`RayTracer::mesh_version`].
    pub fn hashed(mut self, version: u64) -> Self {
        self.hash = instance_hash(&self) ^ version.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self
    }
}

/// [`TraceInstance::source`] d'un objet qui ne vient pas de la liste dessinée.
pub(crate) const NO_SOURCE: u32 = u32::MAX;

/// Masques des rayons : objets opaques, objets transparents.
const MASK_OPAQUE: u8 = 0x01;
const MASK_LAMP: u8 = 0x20;
const MASK_TRANSPARENT: u8 = 0x02;

/// Masque d'un objet transparent : un bit de plus dit à peu près combien de lumière le traverse.
/// `transmission.wgsl` lance un rayon par classe au lieu de relire chaque matériau.
fn through_mask(through: f32) -> u8 {
    MASK_TRANSPARENT
        | if through >= 0.75 {
            0x04
        } else if through >= 0.4 {
            0x08
        } else {
            0x10
        }
}

/// Lumière qui traverse les objets transparents, sur les ombres et les reflets ray tracés.
pub(crate) const TRANSMISSION_WGSL: &str = include_str!("transmission.wgsl");

/// Structures d'accélération de la scène.
pub(crate) struct RayTracer {
    /// Sommets du triangle touché lisibles (path tracing).
    pub vertex_return: bool,
    blas: HashMap<(u32, usize), MeshBlas>,
    still: Structure,
    moving: Structure,
    /// Un [`HitMaterial`] par instance (`instance_custom_data`) : décor, puis objets mobiles.
    materials: Vec<HitMaterial>,
    material_buffer: Option<wgpu::Buffer>,
    /// Objets des TLAS, dans l'ordre de leurs numéros (phase 149, path tracing et ultra seulement).
    pub placed: Vec<TraceInstance>,
    /// Nombre d'instances des deux TLAS.
    pub instance_count: u32,
    models: HashMap<u32, ModelMotion>,
    merged: MergedMotion,
    frame: u64,
    /// Maillages ajoutés ou remplacés depuis le début.
    meshes_added: u64,
}

/// Une TLAS, sa capacité, l'empreinte de son contenu et ses reconstructions.
#[derive(Default)]
struct Structure {
    tlas: Option<(wgpu::Tlas, u32)>,
    hash: Option<u64>,
    count: u32,
    rebuilds: u64,
}

/// Les deux TLAS de la scène, à lier ensemble.
#[derive(Clone, Copy)]
pub(crate) struct SceneTlas<'a> {
    pub still: &'a wgpu::Tlas,
    pub moving: &'a wgpu::Tlas,
}

/// Images sans mouvement avant qu'un modèle rejoigne le décor.
const SETTLE_FRAMES: u64 = 600;

/// Suivi d'un modèle d'une image à l'autre.
#[derive(Debug, Clone, Copy, Default)]
struct ModelMotion {
    hash: u64,
    count: u32,
    /// Dernière image où il était dans la scène.
    seen: u64,
    /// Fin de la période où il est compté comme mobile.
    until: u64,
}

/// Suivi des carrés de décor lointain fusionnés (phase 105). Pendant la fusion d'une grande
/// scène, quelques carrés s'ajoutent à chaque image : ils vont ensemble dans la petite TLAS, et
/// celle des dizaines de milliers d'objets proches n'est pas refaite. Ils la rejoignent quand
/// plus aucun carré ne change.
#[derive(Debug, Clone, Copy, Default)]
struct MergedMotion {
    hash: u64,
    until: u64,
}

/// Répartit les instances entre décor et objets mobiles, par modèle : un modèle bouge si ses
/// instances changent alors que leur nombre reste le même (une apparition ou un changement de
/// niveau de détail n'est pas un mouvement). Renvoie les empreintes (décor, mobiles), qui
/// tiennent compte de l'ordre dans chaque groupe, et pour chaque instance si elle est mobile.
fn split_moving(
    models: &mut HashMap<u32, ModelMotion>,
    merged: &mut MergedMotion,
    frame: u64,
    instances: &[TraceInstance],
) -> ([u64; 2], Vec<bool>) {
    // Les instances se suivent par modèle : une seule recherche par suite.
    let same_model = |a: &TraceInstance, b: &TraceInstance| a.model == b.model;
    let mut now: HashMap<u32, (u64, u32)> = HashMap::new();
    let mut merged_hash = 0u64;
    for run in instances.chunk_by(same_model) {
        let sum = run.iter().fold(0u64, |s, i| s.wrapping_add(i.hash));
        if run[0].merged {
            merged_hash = merged_hash.wrapping_add(sum);
            continue;
        }
        let entry = now.entry(run[0].model).or_default();
        entry.0 = entry.0.wrapping_add(sum);
        entry.1 += run.len() as u32;
    }
    if merged.hash != merged_hash {
        *merged = MergedMotion {
            hash: merged_hash,
            until: frame + SETTLE_FRAMES,
        };
    }
    let merged_moving = merged.until > frame;
    let mut moving = HashMap::with_capacity(now.len());
    for (model, (hash, count)) in now {
        let known = models.entry(model).or_insert(ModelMotion {
            hash,
            count,
            seen: frame,
            until: 0,
        });
        if known.hash != hash && known.count == count {
            known.until = frame + SETTLE_FRAMES;
        }
        (known.hash, known.count, known.seen) = (hash, count, frame);
        let is_moving = known.until > frame;
        moving.insert(model, is_moving);
    }
    models.retain(|_, m| m.seen + SETTLE_FRAMES > frame);
    let mut sides: Vec<bool> = Vec::with_capacity(instances.len());
    let mut hashes = [0u64; 2];
    for run in instances.chunk_by(same_model) {
        let side = if run[0].merged {
            merged_moving
        } else {
            moving[&run[0].model]
        };
        let key = &mut hashes[usize::from(side)];
        for i in run {
            *key = (key.rotate_left(5) ^ i.hash).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        }
        sides.resize(sides.len() + run.len(), side);
    }
    (hashes, sides)
}

/// Empreinte rapide d'une instance (tous ses bits comptent).
fn instance_hash(i: &TraceInstance) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |a: u32, b: u32| {
        h ^= u64::from(a) | (u64::from(b) << 32);
        h = h.wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= h >> 29;
    };
    mix(i.model, i.mesh as u32);
    mix(i.through.unwrap_or(2.0).to_bits(), u32::from(i.lamp));
    for [a, b] in i.transform.to_cols_array().as_chunks::<2>().0 {
        mix(a.to_bits(), b.to_bits());
    }
    let material = bytemuck::cast::<HitMaterial, [u32; 8]>(i.material);
    for [a, b] in material.as_chunks::<2>().0 {
        mix(*a, *b);
    }
    h
}

/// Matrice 3×4 en lignes, format attendu par la TLAS.
fn rows_3x4(m: Mat4) -> [f32; 12] {
    let c = m.to_cols_array_2d();
    [
        c[0][0], c[1][0], c[2][0], c[3][0], //
        c[0][1], c[1][1], c[2][1], c[3][1], //
        c[0][2], c[1][2], c[2][2], c[3][2],
    ]
}

impl RayTracer {
    pub fn new(vertex_return: bool) -> Self {
        Self {
            vertex_return,
            blas: HashMap::new(),
            still: Structure::default(),
            moving: Structure::default(),
            materials: Vec::new(),
            material_buffer: None,
            placed: Vec::new(),
            instance_count: 0,
            models: HashMap::new(),
            merged: MergedMotion::default(),
            frame: 0,
            meshes_added: 0,
        }
    }

    fn flags(&self) -> wgpu::AccelerationStructureFlags {
        let mut flags = wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE;
        if self.vertex_return {
            flags |= wgpu::AccelerationStructureFlags::ALLOW_RAY_HIT_VERTEX_RETURN;
        }
        flags
    }

    /// Prépare la BLAS d'un maillage (construite à la prochaine [`Self::build`]).
    pub fn add_mesh(
        &mut self,
        device: &wgpu::Device,
        key: (u32, usize),
        vertex_count: u32,
        index_count: u32,
    ) {
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(index_count),
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        let blas = device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("se_render.blas"),
                flags: self.flags(),
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        self.meshes_added += 1;
        self.blas.insert(
            key,
            MeshBlas {
                blas,
                size,
                built: false,
                version: self.meshes_added,
            },
        );
    }

    /// Oublie la BLAS d'un maillage retiré.
    pub fn remove_mesh(&mut self, key: (u32, usize)) {
        self.blas.remove(&key);
    }

    /// Vrai si le maillage a une BLAS.
    pub fn has_mesh(&self, key: (u32, usize)) -> bool {
        self.blas.contains_key(&key)
    }

    /// Version du maillage, différente à chaque ajout ou remplacement ; `None` sans BLAS.
    pub fn mesh_version(&self, key: (u32, usize)) -> Option<u64> {
        self.blas.get(&key).map(|b| b.version)
    }

    /// Construit les BLAS en attente et la TLAS des `instances`.
    /// `buffers(model, mesh)` donne (sommets, indices) d'un maillage ; `stride` = taille
    /// d'un sommet (la position est en tête). `keep_placed` : remplit [`Self::placed`].
    pub fn build<'a>(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[TraceInstance],
        buffers: impl Fn(u32, usize) -> Option<(&'a wgpu::Buffer, &'a wgpu::Buffer)>,
        stride: u64,
        keep_placed: bool,
    ) {
        let device = &gpu.device;
        // Phase 91 : mêmes instances et toutes les BLAS prêtes : la TLAS reste valable.
        // Phase 65 : le décor et les objets mobiles ont chacun la leur ; une voiture qui roule
        // ne fait plus refaire celle des dizaines de milliers d'objets immobiles.
        self.frame += 1;
        let (keys, sides) = split_moving(&mut self.models, &mut self.merged, self.frame, instances);
        // Phase 149 : relevé même si les TLAS sont gardées (le rang des objets peut changer).
        self.placed.clear();
        if keep_placed {
            for side in [false, true] {
                let of_side = instances.iter().zip(&sides).filter(|(_, s)| **s == side);
                self.placed.extend(of_side.map(|(i, _)| *i));
            }
        }
        let rebuild_still = self.still.hash != Some(keys[0]);
        // Les matériaux des objets mobiles suivent ceux du décor : leurs numéros en dépendent.
        let rebuild_moving = rebuild_still || self.moving.hash != Some(keys[1]);
        if !rebuild_moving && self.blas.values().all(|b| b.built) {
            return;
        }
        let flags = self.flags();
        let parts = [
            (&mut self.still, rebuild_still, keys[0], false),
            (&mut self.moving, rebuild_moving, keys[1], true),
        ];
        let mut first = 0u32;
        for (part, rebuild, key, moving) in parts {
            if !rebuild {
                first += part.count;
                continue;
            }
            self.materials.truncate(first as usize);
            let count = sides.iter().filter(|s| **s == moving).count().max(1) as u32;
            // Refaite aussi quand elle est devenue bien trop grande (décor lointain fusionné) :
            // wgpu parcourt tous ses emplacements à chaque construction.
            let capacity = count.next_power_of_two();
            if part
                .tlas
                .as_ref()
                .is_none_or(|(_, cap)| *cap < count || *cap / 4 >= capacity)
            {
                part.tlas = Some((
                    device.create_tlas(&wgpu::CreateTlasDescriptor {
                        label: Some("se_render.tlas"),
                        max_instances: capacity,
                        flags,
                        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                    }),
                    capacity,
                ));
            }
            let Some((tlas, capacity)) = part.tlas.as_mut() else {
                return;
            };
            for slot in 0..*capacity {
                tlas[slot as usize] = None;
            }
            let mut n = 0u32;
            for (inst, _) in instances.iter().zip(&sides).filter(|(_, s)| **s == moving) {
                let Some(mesh) = self.blas.get(&(inst.model, inst.mesh)) else {
                    continue;
                };
                tlas[n as usize] = Some(wgpu::TlasInstance::new(
                    &mesh.blas,
                    rows_3x4(inst.transform),
                    first + n,
                    if inst.lamp {
                        MASK_LAMP
                    } else {
                        inst.through.map_or(MASK_OPAQUE, through_mask)
                    },
                ));
                self.materials.push(inst.material);
                n += 1;
            }
            part.count = n;
            part.hash = Some(key);
            part.rebuilds += 1;
            first += n;
        }
        self.instance_count = first;
        // Les matériaux des objets mobiles suivent ceux du décor : le début inchangé reste sur le GPU.
        let mut changed = if rebuild_still {
            0
        } else {
            self.still.count as usize
        };
        let size = std::mem::size_of::<HitMaterial>();
        let room = self
            .material_buffer
            .as_ref()
            .map_or(0, |b| b.size() as usize / size);
        if self.material_buffer.is_none() || room < self.materials.len() {
            let room = self.materials.len().next_power_of_two().max(64);
            self.material_buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.rt_materials"),
                size: (room * size) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
            changed = 0;
        }
        if let (Some(buffer), Some(rows)) = (&self.material_buffer, self.materials.get(changed..))
            && !rows.is_empty()
        {
            gpu.queue
                .write_buffer(buffer, (changed * size) as u64, bytemuck::cast_slice(rows));
        }
        // Géométries des BLAS pas encore construites.
        let mut pending: Vec<(&wgpu::Blas, Vec<wgpu::BlasTriangleGeometry<'_>>)> = Vec::new();
        let mut keys = Vec::new();
        for (key, mesh) in &self.blas {
            if mesh.built {
                continue;
            }
            let Some((vertices, indices)) = buffers(key.0, key.1) else {
                continue;
            };
            pending.push((
                &mesh.blas,
                vec![wgpu::BlasTriangleGeometry {
                    size: &mesh.size,
                    vertex_buffer: vertices,
                    first_vertex: 0,
                    vertex_stride: stride,
                    index_buffer: Some(indices),
                    first_index: Some(0),
                    transform_buffer: None,
                    transform_buffer_offset: None,
                }],
            ));
            keys.push(*key);
        }
        let entries: Vec<wgpu::BlasBuildEntry<'_>> = pending
            .into_iter()
            .map(|(blas, geometry)| wgpu::BlasBuildEntry {
                blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(geometry),
            })
            .collect();
        let structures = [(&self.still, rebuild_still), (&self.moving, rebuild_moving)]
            .into_iter()
            .filter(|(_, rebuild)| *rebuild)
            .filter_map(|(part, _)| part.tlas.as_ref().map(|(tlas, _)| tlas));
        encoder.build_acceleration_structures(entries.iter(), structures);
        for key in keys {
            if let Some(mesh) = self.blas.get_mut(&key) {
                mesh.built = true;
            }
        }
    }

    /// Change quand un maillage est ajouté ou remplacé.
    pub fn revision(&self) -> u64 {
        self.meshes_added
    }

    /// TLAS de la dernière construction.
    pub fn tlas(&self) -> Option<SceneTlas<'_>> {
        Some(SceneTlas {
            still: &self.still.tlas.as_ref()?.0,
            moving: &self.moving.tlas.as_ref()?.0,
        })
    }

    /// Reconstructions depuis le début : (décor, objets mobiles).
    pub fn rebuilds(&self) -> [u64; 2] {
        [self.still.rebuilds, self.moving.rebuilds]
    }

    /// TLAS et matériaux de ses objets, dans l'ordre de leurs numéros.
    pub fn scene(&self) -> Option<(SceneTlas<'_>, &wgpu::Buffer)> {
        Some((self.tlas()?, self.material_buffer.as_ref()?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn rows_are_row_major() {
        let m = Mat4::from_translation(Vec3::new(1.0, 2.0, 3.0));
        let r = rows_3x4(m);
        assert_eq!(r[3], 1.0);
        assert_eq!(r[7], 2.0);
        assert_eq!(r[11], 3.0);
        assert_eq!(r[0], 1.0);
        assert_eq!(r[5], 1.0);
    }
    fn at(model: u32, x: f32) -> TraceInstance {
        TraceInstance {
            model,
            mesh: 0,
            transform: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            material: HitMaterial {
                color: [1.0; 3],
                metallic: 0.0,
                emission: [0.0; 3],
                roughness: 1.0,
            },
            through: None,
            lamp: false,
            merged: false,
            source: 0,
            hash: 0,
        }
        .hashed(1)
    }

    fn split(
        models: &mut HashMap<u32, ModelMotion>,
        frame: u64,
        instances: &[TraceInstance],
    ) -> ([u64; 2], Vec<bool>) {
        split_moving(models, &mut MergedMotion::default(), frame, instances)
    }

    #[test]
    fn merging_far_cells_keeps_the_still_structure() {
        let (mut models, mut merged) = (HashMap::new(), MergedMotion::default());
        let cell = |model: u32| TraceInstance {
            merged: true,
            ..at(model, 0.0)
        };
        let near = [at(0, 0.0), at(0, 5.0)];
        let (first, _) = split_moving(&mut models, &mut merged, 1, &near);
        for frame in 2..20u32 {
            let mut scene = near.to_vec();
            scene.extend((2..=frame).map(|k| cell(100 + k)));
            let (hashes, sides) = split_moving(&mut models, &mut merged, u64::from(frame), &scene);
            assert_eq!(hashes[0], first[0]);
            assert!(!sides[1] && sides[2]);
        }
        // Un carré refait à la même place change la petite structure, pas la grande.
        let scene = [at(0, 0.0), at(0, 5.0), cell(100)];
        let (before, _) = split_moving(&mut models, &mut merged, 20, &scene);
        let scene = [at(0, 0.0), at(0, 5.0), cell(100).hashed(2)];
        let (after, _) = split_moving(&mut models, &mut merged, 21, &scene);
        assert_eq!(before[0], after[0]);
        assert_ne!(before[1], after[1]);
        // Plus rien ne change : tout finit dans la même structure.
        let (_, sides) = split_moving(&mut models, &mut merged, 21 + SETTLE_FRAMES, &scene);
        assert_eq!(sides, [false; 3]);
    }

    #[test]
    fn only_models_that_move_leave_the_still_structure() {
        let mut models = HashMap::new();
        let (first, sides) = split(&mut models, 1, &[at(0, 0.0), at(0, 5.0), at(1, 0.0)]);
        assert_eq!(sides, [false; 3]);
        // La voiture (modèle 1) avance, sa place dans la liste ne compte pas pour le décor.
        let (second, sides) = split(&mut models, 2, &[at(0, 0.0), at(1, 0.1), at(0, 5.0)]);
        assert_eq!(sides, [false, true, false]);
        assert_ne!(first[0], second[0]);
        // Elle continue, puis s'arrête : le décor ne change plus.
        for frame in 3..20 {
            let x = 0.1 * (frame.min(10) as f32);
            let (hashes, _) = split(&mut models, frame, &[at(0, 0.0), at(0, 5.0), at(1, x)]);
            assert_eq!(hashes[0], second[0]);
        }
        // Arrêtée longtemps, elle rejoint le décor.
        let parked = [at(0, 0.0), at(0, 5.0), at(1, 1.0)];
        let (_, sides) = split(&mut models, 11 + SETTLE_FRAMES, &parked);
        assert_eq!(sides, [false; 3]);
    }

    #[test]
    fn a_new_instance_is_not_a_movement() {
        let mut models = HashMap::new();
        split(&mut models, 1, &[at(0, 0.0)]);
        let (_, sides) = split(&mut models, 2, &[at(0, 0.0), at(0, 9.0)]);
        assert_eq!(sides, [false; 2]);
    }
}
