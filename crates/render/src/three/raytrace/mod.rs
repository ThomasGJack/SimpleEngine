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

mod glass;
mod hybrid;
mod light;

use std::collections::{HashMap, HashSet};

use glam::Mat4;

use crate::GpuContext;

pub(crate) use glass::{GLASS_FORMAT, GlassMirror};
pub use hybrid::RayTracingStats;
pub(crate) use hybrid::{
    GBuffer, HybridOutput, HybridRequest, HybridTracer, MAX_LAMPS, PathRequest, RayScene, RtFrame,
    bounce_max_source, smooth_source,
};
pub(crate) use light::{LightRequest, PathLight};

use super::keyed::KeyMap;
use super::renderer::parallel::par_chunks;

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
    /// Part de lumière laissée par chaque face d'un objet transparent.
    pub through: [f32; 3],
    pub pad: f32,
}

/// Une instance de la TLAS : maillage (modèle, n°), transformation, matériau.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TraceInstance {
    pub model: u32,
    pub mesh: usize,
    pub transform: Mat4,
    pub material: HitMaterial,
    /// Verre ou alpha : les rayons d'ombre de la référence le traversent.
    pub through: bool,
    /// Surface d'une lampe : vue dans les reflets, elle ne fait pas d'ombre à sa propre lumière.
    pub lamp: bool,
    /// Rang de l'objet dans la liste dessinée ([`NO_SOURCE`] : maillage simplifié).
    pub source: u32,
}

impl TraceInstance {
    /// Ce qu'il faut garder de l'instance pour la suivre d'une image à l'autre. `rank` : rang de
    /// l'objet, pour le retrouver ; `version` : voir [`RayTracer::mesh_version`].
    pub fn key(&self, rank: u32, merged: bool, version: u64) -> TraceKey {
        TraceKey {
            hash: instance_hash(self) ^ version.wrapping_mul(0x9E37_79B9_7F4A_7C15),
            model: self.model,
            mesh: self.mesh as u32,
            rank,
            merged,
        }
    }
}

/// Une [`TraceInstance`] réduite à son empreinte et à sa place. Presque tout le décor est le même
/// d'une image à l'autre : ses instances complètes, huit fois plus grosses, ne sont écrites que
/// pour refaire une TLAS.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TraceKey {
    /// Empreinte de l'instance et de la version de son maillage.
    pub hash: u64,
    pub model: u32,
    pub mesh: u32,
    /// Rang de l'objet dans la liste d'où il vient.
    pub rank: u32,
    /// Carré de décor lointain fusionné (HLOD).
    pub merged: bool,
}

/// [`TraceInstance::source`] d'un objet qui ne vient pas de la liste dessinée.
pub(crate) const NO_SOURCE: u32 = u32::MAX;

/// Masques des rayons : objets opaques, objets transparents.
const MASK_OPAQUE: u8 = 0x01;
const MASK_LAMP: u8 = 0x20;
const MASK_TRANSPARENT: u8 = 0x02;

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
    sides: Sides,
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
    /// Faux si la deuxième est vide : un rayon n'a pas à l'interroger.
    pub any_moving: bool,
}

/// Images sans mouvement avant qu'un objet rejoigne le décor.
const SETTLE_FRAMES: u64 = 600;

/// Objets nouveaux acceptés parmi les mobiles avant de refaire le décor : une cellule chargée y
/// entre d'un coup, un ou deux objets posés ne le font pas refaire.
const FEW_NEW: usize = 64;
/// Même chose dans un grand décor, en part de ses objets : un carré de rue dont le détail revient
/// quand la caméra avance attend parmi les mobiles.
const NEW_SHARE: usize = 32;

/// Un objet mobile.
#[derive(Debug, Clone, Copy)]
struct Mobile {
    model: u32,
    /// Image depuis laquelle il n'a pas bougé.
    since: u64,
    merged: bool,
    /// Vient d'apparaître, sans bouger : il attend de rejoindre le décor.
    waiting: bool,
}

/// Un objet du décor.
#[derive(Debug, Clone, Copy)]
struct Still {
    model: u32,
    merged: bool,
}

/// Répartition des objets entre le décor et les mobiles, suivie d'une image à l'autre objet par
/// objet : déplacer un cube ne fait pas sortir du décor les milliers d'autres cubes.
///
/// Les carrés de décor lointain fusionnés (phase 105) arrivent quelques-uns par image pendant
/// la fusion d'une grande scène : ils vont ensemble parmi les mobiles, et rejoignent le décor
/// quand plus aucun ne change.
#[derive(Debug, Default)]
struct Sides {
    /// Objets du décor, par empreinte.
    still: KeyMap<Still>,
    /// Empreinte du décor.
    still_hash: Option<u64>,
    /// Objets mobiles, par empreinte.
    moving: KeyMap<Mobile>,
    frame: u64,
}

/// Empreintes (décor, mobiles). Une TLAS gardée porte ses propres numéros : l'ordre de la liste
/// ne compte que si elle doit rester alignée sur [`RayTracer::placed`] (`ordered`).
fn hashes_of(instances: &[TraceKey], sides: &[bool], ordered: bool) -> [u64; 2] {
    let mut hashes = [u64::from(ordered); 2];
    for (i, side) in instances.iter().zip(sides) {
        let key = &mut hashes[usize::from(*side)];
        *key = if ordered {
            (key.rotate_left(5) ^ i.hash).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        } else {
            let mixed = (i.hash ^ (i.hash >> 31)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
            key.wrapping_add(mixed ^ (mixed >> 29))
        };
    }
    hashes
}

impl Sides {
    /// Range chaque objet de l'image : `true` s'il est mobile. Renvoie aussi les empreintes
    /// (décor, mobiles).
    ///
    /// Le décor n'est refait que si un de ses objets manque, si beaucoup d'objets arrivent
    /// ensemble, ou si des mobiles sont posés depuis [`SETTLE_FRAMES`].
    fn split(&mut self, instances: &[TraceKey], ordered: bool) -> ([u64; 2], Vec<bool>) {
        self.frame += 1;
        let frame = self.frame;
        let still = &self.still;
        let sides: Vec<bool> = par_chunks(instances, |part, _| {
            part.iter()
                .map(|i| !still.contains_key(&i.hash))
                .collect::<Vec<bool>>()
        })
        .concat();
        let hashes = hashes_of(instances, &sides, ordered);
        let mut moving = KeyMap::default();
        let mut new = Vec::new();
        let mut new_merged = false;
        for (i, _) in instances.iter().zip(&sides).filter(|(_, s)| **s) {
            if let Some(known) = self.moving.get(&i.hash) {
                moving.insert(i.hash, *known);
            } else if i.merged {
                new_merged = true;
                let mobile = Mobile {
                    model: i.model,
                    since: frame,
                    merged: true,
                    waiting: false,
                };
                moving.insert(i.hash, mobile);
            } else {
                new.push(i);
            }
        }
        // Un carré fusionné arrive ou part : tous les carrés mobiles attendent encore.
        let merged = |m: &KeyMap<Mobile>| m.values().filter(|m| m.merged).count();
        if new_merged || merged(&moving) != merged(&self.moving) {
            for m in moving.values_mut().filter(|m| m.merged) {
                m.since = frame;
            }
        }
        let mobile = |i: &TraceKey, waiting: bool| {
            let mobile = Mobile {
                model: i.model,
                since: frame,
                merged: i.merged,
                waiting,
            };
            (i.hash, mobile)
        };
        let settled = |m: &Mobile, frames: u64| m.since + frames <= frame;
        // Un mobile qui avance change d'empreinte : l'ancienne disparaît, une nouvelle du même modèle
        // arrive. Sans ce décompte, des centaines de voitures feraient retrier tout le décor à chaque
        // image.
        let mut gone: KeyMap<usize> = KeyMap::default();
        for (hash, m) in &self.moving {
            if !m.merged && !moving.contains_key(hash) {
                *gone.entry(u64::from(m.model)).or_default() += 1;
            }
        }
        let new: Vec<(&TraceKey, bool)> = new
            .into_iter()
            .map(|i| match gone.get_mut(&u64::from(i.model)) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    (i, false)
                }
                _ => (i, true),
            })
            .collect();
        let arrived = new.iter().filter(|(_, waiting)| *waiting).count();
        let waiting = arrived + moving.values().filter(|m| m.waiting).count();
        if self.still_hash == Some(hashes[0])
            && (arrived <= FEW_NEW || waiting <= self.still.len() / NEW_SHARE)
            && !moving.values().any(|m| settled(m, SETTLE_FRAMES))
        {
            moving.extend(new.into_iter().map(|(i, waiting)| mobile(i, waiting)));
            self.moving = moving;
            return (hashes, sides);
        }
        // Décor à refaire. Un objet nouveau a bougé si un autre du même modèle a disparu ;
        // sinon il vient d'apparaître et rejoint le décor. Les mobiles posés le rejoignent aussi.
        let now: KeyMap<()> = instances.iter().map(|i| (i.hash, ())).collect();
        let gone: HashSet<u32> = self
            .still
            .iter()
            .map(|(h, s)| (h, s.model))
            .chain(self.moving.iter().map(|(h, m)| (h, m.model)))
            .filter(|(h, _)| !now.contains_key(h))
            .map(|(_, model)| model)
            .collect();
        moving.retain(|_, m| {
            !settled(
                m,
                if m.merged {
                    SETTLE_FRAMES
                } else {
                    SETTLE_FRAMES / 2
                },
            )
        });
        moving.extend(
            new.into_iter()
                .filter(|(i, _)| gone.contains(&i.model))
                .map(|(i, _)| mobile(i, false)),
        );
        // Un carré fusionné quitte le décor : la caméra avance, les autres suivront. Tous
        // attendent parmi les mobiles, sinon chacun ferait refaire le décor à son tour.
        let leaves = |(h, s): (&u64, &Still)| s.merged && !now.contains_key(h);
        if self.still.iter().any(leaves) {
            let merged = instances.iter().filter(|i| i.merged);
            moving.extend(merged.map(|i| mobile(i, false)));
        }
        let sides: Vec<bool> = instances
            .iter()
            .map(|i| moving.contains_key(&i.hash))
            .collect();
        let hashes = hashes_of(instances, &sides, ordered);
        self.still = instances
            .iter()
            .zip(&sides)
            .filter(|(_, s)| !**s)
            .map(|(i, _)| {
                let still = Still {
                    model: i.model,
                    merged: i.merged,
                };
                (i.hash, still)
            })
            .collect();
        self.still_hash = Some(hashes[0]);
        self.moving = moving;
        (hashes, sides)
    }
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
    mix(u32::from(i.through), u32::from(i.lamp));
    for [a, b] in i.transform.to_cols_array().as_chunks::<2>().0 {
        mix(a.to_bits(), b.to_bits());
    }
    let material = bytemuck::cast::<HitMaterial, [u32; 12]>(i.material);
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
            sides: Sides::default(),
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
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE
                | wgpu::AccelerationStructureGeometryFlags::NO_DUPLICATE_ANY_HIT_INVOCATION,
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

    /// Les sommets d'un maillage ont changé (phase 119) : sa BLAS est à refaire.
    pub fn mesh_changed(&mut self, key: (u32, usize)) {
        if let Some(mesh) = self.blas.get_mut(&key) {
            mesh.built = false;
        }
    }

    /// Vrai si le maillage a une BLAS.
    pub fn has_mesh(&self, key: (u32, usize)) -> bool {
        self.blas.contains_key(&key)
    }

    /// Version du maillage, différente à chaque ajout ou remplacement ; `None` sans BLAS.
    pub fn mesh_version(&self, key: (u32, usize)) -> Option<u64> {
        self.blas.get(&key).map(|b| b.version)
    }

    /// Image isolée : tous les objets rejoignent le décor. Des faces superposées sont départagées
    /// par la structure où elles sont ; ce qui a été dessiné avant ne doit pas s'y voir.
    pub fn forget_motion(&mut self) {
        self.sides = Sides::default();
    }

    /// Construit les BLAS en attente et la TLAS des `instances`.
    /// `buffers(model, mesh)` donne (sommets, indices) d'un maillage ; `stride` = taille
    /// d'un sommet (la position est en tête). `full` : l'instance complète d'une clé.
    /// `keep_placed` : remplit [`Self::placed`].
    pub fn build<'a>(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[TraceKey],
        (full, buffers): (
            impl Fn(&TraceKey) -> Option<TraceInstance>,
            impl Fn(u32, usize) -> Option<(&'a wgpu::Buffer, &'a wgpu::Buffer)>,
        ),
        stride: u64,
        keep_placed: bool,
    ) {
        let device = &gpu.device;
        // Phase 91 : mêmes instances et toutes les BLAS prêtes : la TLAS reste valable.
        // Phase 65 : le décor et les objets mobiles ont chacun la leur ; une voiture qui roule
        // ne fait plus refaire celle des dizaines de milliers d'objets immobiles.
        let (keys, sides) = self.sides.split(instances, keep_placed);
        // Phase 149 : relevé même si les TLAS sont gardées (le rang des objets peut changer).
        self.placed.clear();
        if keep_placed {
            for side in [false, true] {
                let of_side = instances.iter().zip(&sides).filter(|(_, s)| **s == side);
                self.placed.extend(of_side.filter_map(|(i, _)| full(i)));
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
                let Some(mesh) = self.blas.get(&(inst.model, inst.mesh as usize)) else {
                    continue;
                };
                let Some(inst) = full(inst) else {
                    continue;
                };
                tlas[n as usize] = Some(wgpu::TlasInstance::new(
                    &mesh.blas,
                    rows_3x4(inst.transform),
                    first + n,
                    if inst.lamp {
                        MASK_LAMP
                    } else if inst.through {
                        MASK_TRANSPARENT
                    } else {
                        MASK_OPAQUE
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
            any_moving: self.moving.count > 0,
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
    fn at(model: u32, x: f32) -> TraceKey {
        TraceInstance {
            model,
            mesh: 0,
            transform: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)),
            material: HitMaterial {
                color: [1.0; 3],
                metallic: 0.0,
                emission: [0.0; 3],
                roughness: 1.0,
                through: [0.0; 3],
                pad: 0.0,
            },
            through: false,
            lamp: false,
            source: 0,
        }
        .key(0, false, 1)
    }

    #[test]
    fn merging_far_cells_keeps_the_still_structure() {
        let mut parts = Sides::default();
        let cell = |model: u32| TraceKey {
            merged: true,
            ..at(model, 0.0)
        };
        let near = [at(0, 0.0), at(0, 5.0)];
        let (first, _) = parts.split(&near, false);
        let mut scene = near.to_vec();
        for k in 0..200 {
            scene.push(cell(100 + k));
            let (hashes, sides) = parts.split(&scene, false);
            assert_eq!(hashes[0], first[0]);
            assert!(!sides[1] && sides[2]);
        }
        // Un carré refait à la même place change la petite structure, pas la grande.
        let (before, _) = parts.split(&[near[0], near[1], cell(100)], false);
        let again = TraceKey {
            hash: !cell(100).hash,
            ..cell(100)
        };
        let scene = [near[0], near[1], again];
        let (after, _) = parts.split(&scene, false);
        assert_eq!(before[0], after[0]);
        assert_ne!(before[1], after[1]);
        // Plus rien ne change : tout finit dans la même structure.
        for _ in 0..SETTLE_FRAMES {
            parts.split(&scene, false);
        }
        assert_eq!(parts.split(&scene, false).1, [false; 3]);
    }

    #[test]
    fn only_objects_that_move_leave_the_still_structure() {
        let mut parts = Sides::default();
        let (_, sides) = parts.split(&[at(0, 0.0), at(0, 5.0), at(1, 0.0)], false);
        assert_eq!(sides, [false; 3]);
        // Un seul cube (modèle 0) avance : l'autre reste dans le décor, où qu'il soit rangé.
        let (first, sides) = parts.split(&[at(0, 0.1), at(1, 0.0), at(0, 5.0)], false);
        assert_eq!(sides, [true, false, false]);
        for frame in 3..20 {
            let x = 0.1 * (frame.min(10) as f32);
            let (hashes, sides) = parts.split(&[at(0, x), at(1, 0.0), at(0, 5.0)], false);
            assert_eq!(hashes[0], first[0]);
            assert_eq!(sides, [true, false, false]);
        }
        // Arrêté longtemps, il rejoint le décor.
        let parked = [at(0, 1.0), at(1, 0.0), at(0, 5.0)];
        for _ in 0..SETTLE_FRAMES {
            parts.split(&parked, false);
        }
        assert_eq!(parts.split(&parked, false).1, [false; 3]);
    }

    #[test]
    fn many_moving_objects_do_not_sort_the_scenery_again() {
        let mut parts = Sides::default();
        let scene = |step: usize| {
            let mut scene = vec![at(0, 0.0), at(2, step.min(1) as f32)];
            scene.extend((0..200).map(|i| at(1, i as f32 + 0.001 * step as f32)));
            scene
        };
        parts.split(&scene(0), false);
        let (first, sides) = parts.split(&scene(1), false);
        assert!(!sides[0] && sides[1..].iter().all(|mobile| *mobile));
        // Le modèle 2 s'est arrêté : il rejoint le décor quand celui-ci est retrié, ce que les 200
        // objets en mouvement ne demandent pas.
        for step in 2..SETTLE_FRAMES as usize {
            let (hashes, sides) = parts.split(&scene(step), false);
            assert_eq!(hashes[0], first[0]);
            assert!(sides[1], "retrié à l'image {step}");
        }
    }

    #[test]
    fn a_moving_camera_does_not_rebuild_the_still_structure() {
        let mut parts = Sides::default();
        let cell = |model: u32| TraceKey {
            merged: true,
            ..at(model, 0.0)
        };
        let street = |cells: usize| (0..8000 + 100 * cells).map(|i| at(1, i as f32));
        // Caméra posée longtemps : les carrés fusionnés ont rejoint le décor.
        let scene = |cells: usize| -> Vec<TraceKey> {
            let far = (cells as u32..8).map(|k| cell(100 + k));
            street(cells).chain(far).collect()
        };
        for _ in 0..=SETTLE_FRAMES {
            parts.split(&scene(0), false);
        }
        let (parked, sides) = parts.split(&scene(0), false);
        assert!(sides.iter().all(|mobile| !mobile));
        // Elle repart : le premier carré qui retrouve son détail fait refaire le décor, pas les
        // suivants.
        let (first, _) = parts.split(&scene(1), false);
        assert_ne!(first[0], parked[0]);
        for cells in 2..4 {
            assert_eq!(parts.split(&scene(cells), false).0[0], first[0]);
        }
        // Le même contenu dans un autre ordre garde la structure, sauf si l'ordre compte.
        let mut shuffled = scene(3);
        shuffled.reverse();
        assert_eq!(parts.split(&shuffled, false).0[0], first[0]);
        let ordered = parts.split(&scene(3), true).0[0];
        assert_ne!(parts.split(&shuffled, true).0[0], ordered);
    }

    #[test]
    fn a_few_new_objects_do_not_rebuild_the_still_structure() {
        let mut parts = Sides::default();
        let (first, _) = parts.split(&[at(0, 0.0)], false);
        let (hashes, sides) = parts.split(&[at(0, 0.0), at(0, 9.0)], false);
        assert_eq!((hashes[0], sides), (first[0], vec![false, true]));
        // Beaucoup à la fois : autant refaire le décor avec eux (l'arrivé d'avant attend).
        let many: Vec<_> = (0..200).map(|i| at(0, i as f32)).collect();
        let (before, sides) = parts.split(&many, false);
        assert_eq!(sides.iter().filter(|mobile| **mobile).count(), 1);
        // Un objet du décor retiré : le décor change.
        let (after, _) = parts.split(&many[1..], false);
        assert_ne!(after[0], before[0]);
    }
}
