//! Phase 24 : ray tracing matériel (GPU qui annoncent `EXPERIMENTAL_RAY_QUERY`).
//!
//! - une BLAS (structure d'accélération de géométrie) par maillage statique, construite au
//!   chargement du modèle ;
//! - une TLAS (scène) reconstruite à chaque image avec les instances visibles ;
//! - ombres du soleil par requête de rayon dans le shader PBR (`shadow_rt.wgsl`) ;
//! - path tracing des captures ([`PathTracer`], `path_trace.wgsl`) ;
//! - phase 104 (« Rayons ») : ombres douces, reflets, occlusion ambiante, path tracing temps
//!   réel et débruitage (`hybrid.rs`).
//!
//! Sur un GPU sans ray tracing, rien de ce module n'est créé : le rendu garde la carte
//! d'ombre et la capture classique (voir [`crate::GpuContext::ray_tracing`]).

mod hybrid;
mod path;

use std::collections::HashMap;

use glam::Mat4;

pub use hybrid::RayTracingStats;
pub(crate) use hybrid::{GBuffer, HybridOutput, HybridRequest, HybridTracer, PathRequest, RtFrame};
pub(crate) use path::TraceView;
pub use path::{PathTraceSettings, PathTracer};

/// BLAS d'un maillage et la description de sa géométrie.
struct MeshBlas {
    blas: wgpu::Blas,
    size: wgpu::BlasTriangleGeometrySizeDescriptor,
    built: bool,
}

/// Une instance de la TLAS : maillage (modèle, n°), transformation, couleur de base.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TraceInstance {
    pub model: u32,
    pub mesh: usize,
    pub transform: Mat4,
    pub color: [f32; 4],
}

/// Structures d'accélération de la scène.
pub(crate) struct RayTracer {
    /// Sommets du triangle touché lisibles (path tracing).
    pub vertex_return: bool,
    blas: HashMap<(u32, usize), MeshBlas>,
    tlas: Option<(wgpu::Tlas, u32)>,
    /// Couleur de base par instance de la TLAS (`instance_custom_data`).
    pub colors: Vec<[f32; 4]>,
    /// Nombre d'instances de la dernière TLAS.
    pub instance_count: u32,
    /// Phase 104 : empreinte des instances de la dernière TLAS (relance du path tracing).
    scene_key: u64,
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

/// Empreinte des instances (maillage, transformation, couleur).
fn scene_hash(instances: &[TraceInstance]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for i in instances {
        (i.model, i.mesh).hash(&mut h);
        for v in i.transform.to_cols_array().iter().chain(&i.color) {
            v.to_bits().hash(&mut h);
        }
    }
    h.finish()
}

impl RayTracer {
    pub fn new(vertex_return: bool) -> Self {
        Self {
            vertex_return,
            blas: HashMap::new(),
            tlas: None,
            colors: Vec::new(),
            instance_count: 0,
            scene_key: 0,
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
        self.blas.insert(
            key,
            MeshBlas {
                blas,
                size,
                built: false,
            },
        );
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
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[TraceInstance],
        buffers: impl Fn(u32, usize) -> Option<(&'a wgpu::Buffer, &'a wgpu::Buffer)>,
        stride: u64,
    ) {
        let count = instances
            .iter()
            .filter(|i| self.blas.contains_key(&(i.model, i.mesh)))
            .count()
            .max(1) as u32;
        let flags = self.flags();
        if self.tlas.as_ref().is_none_or(|(_, cap)| *cap < count) {
            let capacity = count.next_power_of_two();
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
        self.colors.clear();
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
                0xFF,
            ));
            self.colors.push(inst.color);
            n += 1;
        }
        self.instance_count = n;
        self.scene_key = scene_hash(instances);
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

    /// Empreinte des instances de la dernière construction.
    pub fn scene_key(&self) -> u64 {
        self.scene_key
    }

    /// TLAS de la dernière construction.
    pub fn tlas(&self) -> Option<&wgpu::Tlas> {
        self.tlas.as_ref().map(|(t, _)| t)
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
