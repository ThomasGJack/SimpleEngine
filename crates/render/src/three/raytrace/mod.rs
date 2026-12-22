//! Phase 24 : ray tracing matériel (GPU qui annoncent `EXPERIMENTAL_RAY_QUERY`).
//!
//! - une BLAS (structure d'accélération de géométrie) par maillage statique, construite au
//!   chargement du modèle ;
//! - une TLAS (scène) reconstruite à chaque image avec les instances visibles ;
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
    /// Rang de l'objet dans la liste dessinée ([`NO_SOURCE`] : maillage simplifié).
    pub source: u32,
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
    tlas: Option<(wgpu::Tlas, u32)>,
    /// Un [`HitMaterial`] par instance de la TLAS, et la place réservée.
    materials: Option<(wgpu::Buffer, usize)>,
    /// Objets de la TLAS, dans l'ordre de leurs numéros (phase 149).
    pub placed: Vec<TraceInstance>,
    /// Nombre d'instances de la dernière TLAS.
    pub instance_count: u32,
    /// Phase 91 : empreinte des instances de la dernière TLAS (reconstruite seulement si
    /// elle change).
    last_hash: Option<u64>,
    /// Maillages ajoutés ou remplacés depuis le début : un carré HLOD refait garde son
    /// identifiant et sa position, mais plus sa géométrie.
    meshes_added: u64,
    /// Phase 91 : reconstructions de la TLAS depuis le début.
    pub rebuilds: u64,
}

/// Empreinte rapide d'une liste d'instances (FNV-1a sur les bits).
fn instances_hash(instances: &[TraceInstance]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut mix = |v: u32| {
        h ^= u64::from(v);
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    for i in instances {
        mix(i.model);
        mix(i.mesh as u32);
        mix(i.through.map_or(2.0_f32, |t| t).to_bits());
        mix(u32::from(i.lamp));
        for v in i.transform.to_cols_array() {
            mix(v.to_bits());
        }
        for v in bytemuck::cast::<HitMaterial, [u32; 8]>(i.material) {
            mix(v);
        }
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
            tlas: None,
            materials: None,
            placed: Vec::new(),
            instance_count: 0,
            last_hash: None,
            meshes_added: 0,
            rebuilds: 0,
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

    /// Construit les BLAS en attente et la TLAS des `instances`.
    /// `buffers(model, mesh)` donne (sommets, indices) d'un maillage ; `stride` = taille
    /// d'un sommet (la position est en tête).
    pub fn build<'a>(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[TraceInstance],
        buffers: impl Fn(u32, usize) -> Option<(&'a wgpu::Buffer, &'a wgpu::Buffer)>,
        stride: u64,
    ) {
        let device = &gpu.device;
        // Phase 149 : relevé même si la TLAS est gardée (le rang des objets peut changer).
        self.placed.clear();
        self.placed.extend(
            instances
                .iter()
                .filter(|i| self.blas.contains_key(&(i.model, i.mesh)) && i.transform.is_finite())
                .copied(),
        );
        // Phase 91 : mêmes instances et toutes les BLAS prêtes : la TLAS reste valable.
        let hash = instances_hash(instances) ^ self.meshes_added.rotate_left(32);
        if self.last_hash == Some(hash)
            && self.tlas.is_some()
            && self.blas.values().all(|b| b.built)
        {
            return;
        }
        self.last_hash = Some(hash);
        self.rebuilds += 1;
        let count = instances
            .iter()
            .filter(|i| self.blas.contains_key(&(i.model, i.mesh)))
            .count()
            .max(1) as u32;
        let flags = self.flags();
        // Refaite aussi quand elle est devenue bien trop grande (décor lointain fusionné) :
        // wgpu parcourt tous ses emplacements à chaque construction.
        let capacity = count.next_power_of_two();
        if self
            .tlas
            .as_ref()
            .is_none_or(|(_, cap)| *cap < count || *cap / 4 >= capacity)
        {
            self.tlas = Some((
                device.create_tlas(&wgpu::CreateTlasDescriptor {
                    label: Some("se_render.tlas"),
                    max_instances: capacity,
                    flags,
                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                }),
                capacity,
            ));
        }
        let Some((tlas, capacity)) = self.tlas.as_mut() else {
            return;
        };
        let mut materials = Vec::with_capacity(count as usize);
        let mut n = 0u32;
        for slot in 0..*capacity {
            tlas[slot as usize] = None;
        }
        for inst in instances {
            let Some(mesh) = self.blas.get(&(inst.model, inst.mesh)) else {
                continue;
            };
            if !inst.transform.is_finite() {
                continue;
            }
            tlas[n as usize] = Some(wgpu::TlasInstance::new(
                &mesh.blas,
                rows_3x4(inst.transform),
                n,
                if inst.lamp {
                    MASK_LAMP
                } else {
                    inst.through.map_or(MASK_OPAQUE, through_mask)
                },
            ));
            materials.push(inst.material);
            n += 1;
        }
        self.instance_count = n;
        if self
            .materials
            .as_ref()
            .is_none_or(|(_, cap)| *cap < materials.len())
        {
            let cap = materials.len().next_power_of_two().max(64);
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.rt_materials"),
                size: (cap * std::mem::size_of::<HitMaterial>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.materials = Some((buffer, cap));
        }
        if let Some((buffer, _)) = &self.materials
            && !materials.is_empty()
        {
            gpu.queue
                .write_buffer(buffer, 0, bytemuck::cast_slice(&materials));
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
        encoder.build_acceleration_structures(entries.iter(), std::iter::once(&*tlas));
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
    pub fn tlas(&self) -> Option<&wgpu::Tlas> {
        self.tlas.as_ref().map(|(t, _)| t)
    }

    /// TLAS et matériaux de ses objets, dans l'ordre de leurs numéros.
    pub fn scene(&self) -> Option<(&wgpu::Tlas, &wgpu::Buffer)> {
        Some((self.tlas()?, &self.materials.as_ref()?.0))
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
}
