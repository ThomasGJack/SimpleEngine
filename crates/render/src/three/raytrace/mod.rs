//! Phase 24 : ray tracing matériel (GPU qui annoncent `EXPERIMENTAL_RAY_QUERY`).
//!
//! - une BLAS (structure d'accélération de géométrie) pour tous les maillages opaques d'un modèle
//!   statique, et une par maillage de verre, construites au chargement du modèle. Une BLAS par
//!   maillage faisait fouiller à chaque rayon les 45 morceaux superposés d'un village ;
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
pub(crate) mod hybrid;
mod light;
mod shadow_memory;
mod surface_memory;

use std::collections::{HashMap, HashSet};

use glam::{Mat4, Vec3};

use crate::GpuContext;

pub(crate) use glass::{GLASS_FORMAT, GlassMirror};
pub use hybrid::RayTracingStats;
pub(crate) use hybrid::{
    GBuffer, HybridOutput, HybridRequest, HybridTracer, MAX_LAMPS, PathRequest, RayScene, RtFrame,
    bounce_max_source, smooth_source,
};
#[cfg(test)]
pub(crate) use light::light_filters_source;
pub(crate) use light::{LightFilters, LightRequest, PathLight, SunMaps};
pub(crate) use shadow_memory::{
    Changes, Lit, MEMORY_ROWS, SHADOW_ENTRIES_WGSL, SHADOW_MEMORY_WGSL, ShadowMemory,
};
pub(crate) use surface_memory::{SURFACE_MEMORY_WGSL, SURFACE_ROWS, SurfaceLamp, SurfaceMemory};

use super::keyed::KeyMap;
use super::renderer::parallel::par_chunks;

/// BLAS d'un ou plusieurs maillages d'un modèle, qui font une seule instance.
struct MeshBlas {
    blas: wgpu::Blas,
    /// Maillages, dans l'ordre des géométries, et la description de chacun.
    parts: Vec<(usize, wgpu::BlasTriangleGeometrySizeDescriptor)>,
    built: bool,
    /// Un carré HLOD refait garde son identifiant et sa position, mais plus sa géométrie : ce
    /// numéro, propre à chaque maillage ajouté, entre dans l'empreinte des instances.
    version: u64,
}

/// Matériau moyen d'un objet, lu au point touché par un rayon (`instance_custom_data` + `geometry_index`).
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
    /// Bits 0 et 1 : lumières lancées en photons (phase 212), écrites par [`RayTracer::mark`]
    /// seulement. Les autres : sens des faces du verre plat ([`FlatGlass::flags`]).
    ///
    /// [`FlatGlass::flags`]: crate::three::maps::FlatGlass::flags
    pub flags: u32,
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
    /// l'objet, pour le retrouver ; `version` : voir [`RayTracer::group`].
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
    /// Premier maillage de sa BLAS.
    pub mesh: u32,
    /// Rang de l'objet dans la liste d'où il vient.
    pub rank: u32,
    /// Carré de décor lointain fusionné (HLOD).
    pub merged: bool,
}

impl TraceKey {
    /// La même, qui change aussi avec `other`, un autre maillage de la même BLAS.
    pub fn with(self, other: &Self) -> Self {
        let hash = (self.hash.rotate_left(5) ^ other.hash).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        Self { hash, ..self }
    }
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
    device: wgpu::Device,
    /// BLAS, par modèle et premier maillage.
    blas: HashMap<(u32, usize), MeshBlas>,
    /// Premier maillage de la BLAS où est chaque maillage.
    first_of: HashMap<(u32, usize), usize>,
    still: Structure,
    moving: Structure,
    /// Un [`HitMaterial`] par maillage de chaque instance (`instance_custom_data` +
    /// `geometry_index`) : décor, puis objets mobiles.
    materials: Vec<HitMaterial>,
    material_buffer: Option<wgpu::Buffer>,
    /// Objets dont la lumière est lancée en photons ; vide après une écriture des matériaux.
    marks: Vec<(u32, u32)>,
    /// Ceux du décor, d'une image à l'autre : empreinte, place.
    marked: KeyMap<Bounds>,
    /// Ce que la dernière image a changé à la lumière que laisse passer le décor.
    changes: Changes,
    /// Objets des TLAS, dans l'ordre de leurs numéros (phase 149, path tracing et ultra seulement).
    pub placed: Vec<TraceInstance>,
    /// Nombre d'instances des deux TLAS.
    pub instance_count: u32,
    sides: Sides,
    moving_box: (Vec3, Vec3),
    /// Maillages ajoutés ou remplacés depuis le début.
    meshes_added: u64,
}

/// Une TLAS, sa capacité, l'empreinte de son contenu et ses reconstructions.
#[derive(Default)]
struct Structure {
    tlas: Option<(wgpu::Tlas, u32)>,
    hash: Option<u64>,
    /// Instances.
    count: u32,
    /// Matériaux de ces instances.
    materials: u32,
    rebuilds: u64,
}

/// Les deux TLAS de la scène, à lier ensemble.
#[derive(Clone, Copy)]
pub(crate) struct SceneTlas<'a> {
    pub still: &'a wgpu::Tlas,
    pub moving: &'a wgpu::Tlas,
    /// Faux si la deuxième est vide : un rayon n'a pas à l'interroger.
    pub any_moving: bool,
    /// Boîte de ce qui bouge : un rayon qui la manque n'a pas à fouiller la deuxième.
    pub moving_box: (Vec3, Vec3),
}

/// Boîte sans limite : aucun rayon ne la manque.
const EVERYWHERE: (Vec3, Vec3) = (Vec3::splat(-1e9), Vec3::splat(1e9));

/// Boîte qui contient toutes les autres, un peu élargie pour les arrondis ; sans limite si l'une est
/// inconnue.
fn box_of(mut boxes: impl Iterator<Item = Option<(Vec3, Vec3)>>) -> (Vec3, Vec3) {
    let none = (Vec3::INFINITY, Vec3::NEG_INFINITY);
    let whole = boxes.try_fold(none, |(lo, hi), b| b.map(|(a, c)| (lo.min(a), hi.max(c))));
    match whole {
        Some((lo, hi)) if lo.is_finite() && hi.is_finite() => {
            let margin = Vec3::splat(0.01) + lo.abs().max(hi.abs()) * 1e-5;
            (lo - margin, hi + margin)
        }
        _ => EVERYWHERE,
    }
}

/// Boîte d'un objet dans le monde, `None` si elle est inconnue.
pub(crate) type Bounds = Option<(Vec3, Vec3)>;

/// Jeu (m) entre un objet et le carré fusionné qui le remplace : sa simplification déplace un peu les
/// bords.
const SWAP_MARGIN: f32 = 1.0;

/// Images sans mouvement avant qu'un objet rejoigne le décor.
const SETTLE_FRAMES: u64 = 600;

/// Sous ce nombre d'objets, le décor se refait en un instant : un carré fusionné le rejoint après
/// [`SMALL_SETTLE_FRAMES`]. Attendre que plus aucun ne change laissait, dès que la caméra avance,
/// deux structures superposées à fouiller par chaque rayon.
const SMALL_SCENE: usize = 20_000;
const SMALL_SETTLE_FRAMES: u64 = 60;

/// Objets nouveaux acceptés parmi les mobiles avant de refaire le décor : une cellule chargée y
/// entre d'un coup, un ou deux objets posés ne le font pas refaire.
const FEW_NEW: usize = 64;

/// Un objet du décor.
#[derive(Debug, Clone, Copy)]
struct Still {
    model: u32,
    place: Bounds,
    merged: bool,
}

/// Un objet mobile.
#[derive(Debug, Clone, Copy)]
struct Mobile {
    model: u32,
    place: Bounds,
    /// Image depuis laquelle il n'a pas bougé.
    since: u64,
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
    /// Empreinte du décor, dans l'ordre.
    still_hash: Option<u64>,
    /// Objets mobiles, par empreinte.
    moving: KeyMap<Mobile>,
    frame: u64,
    /// Ce que la dernière image a ajouté au décor ou en a retiré. Un carré fusionné qui remplace ses
    /// objets au même endroit n'y est pas : il fait la même ombre.
    changed: Changes,
    /// Mobiles qui ont bougé depuis l'image d'avant : places quittées et places rejointes.
    stirred: Vec<(Vec3, Vec3)>,
}

/// Places des mobiles présents d'un seul côté. Un carré fusionné fait la même ombre que ses objets.
fn stirred(old: &KeyMap<Mobile>, new: &KeyMap<Mobile>) -> Vec<(Vec3, Vec3)> {
    let only = |a: &KeyMap<Mobile>, b: &KeyMap<Mobile>| -> Vec<_> {
        (a.iter().filter(|(h, m)| !m.merged && !b.contains_key(h)))
            .map(|(_, m)| m.place.unwrap_or(EVERYWHERE))
            .collect()
    };
    [only(old, new), only(new, old)].concat()
}

/// Empreintes (décor, mobiles), qui tiennent compte de l'ordre dans chaque groupe.
fn hashes_of(instances: &[TraceKey], sides: &[bool]) -> [u64; 2] {
    let mut hashes = [0u64; 2];
    for (i, side) in instances.iter().zip(sides) {
        let key = &mut hashes[usize::from(*side)];
        *key = (key.rotate_left(5) ^ i.hash).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    }
    hashes
}

impl Sides {
    /// Range chaque objet de l'image : `true` s'il est mobile. Renvoie aussi les empreintes
    /// (décor, mobiles).
    ///
    /// Le décor n'est refait que si un de ses objets manque, si beaucoup d'objets arrivent
    /// ensemble, ou si des mobiles sont posés depuis [`SETTLE_FRAMES`].
    fn split(
        &mut self,
        instances: &[TraceKey],
        bounds: impl Fn(&TraceKey) -> Bounds,
    ) -> ([u64; 2], Vec<bool>) {
        self.changed = Changes::default();
        self.frame += 1;
        let frame = self.frame;
        let still = &self.still;
        let sides: Vec<bool> = par_chunks(instances, |part, _| {
            part.iter()
                .map(|i| !still.contains_key(&i.hash))
                .collect::<Vec<bool>>()
        })
        .concat();
        let hashes = hashes_of(instances, &sides);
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
                    place: bounds(i),
                    since: frame,
                    merged: true,
                };
                moving.insert(i.hash, mobile);
            } else {
                new.push(i);
            }
        }
        // Un carré fusionné arrive ou part : tous les carrés mobiles attendent encore.
        let merged = |m: &KeyMap<Mobile>| m.values().filter(|m| m.merged).count();
        let small = instances.len() < SMALL_SCENE;
        if !small && (new_merged || merged(&moving) != merged(&self.moving)) {
            for m in moving.values_mut().filter(|m| m.merged) {
                m.since = frame;
            }
        }
        let mobile = |i: &TraceKey| {
            let mobile = Mobile {
                model: i.model,
                place: bounds(i),
                since: frame,
                merged: false,
            };
            (i.hash, mobile)
        };
        let settled = |m: &Mobile, frames: u64| m.since + frames <= frame;
        let settle = |m: &Mobile| {
            if m.merged && small {
                SMALL_SETTLE_FRAMES
            } else {
                SETTLE_FRAMES
            }
        };
        // Un mobile qui avance change d'empreinte : l'ancienne disparaît, une nouvelle du même modèle
        // arrive. Sans ce décompte, des centaines de voitures feraient retrier tout le décor à chaque
        // image.
        let mut gone: KeyMap<usize> = KeyMap::default();
        for (hash, m) in &self.moving {
            if !m.merged && !moving.contains_key(hash) {
                *gone.entry(u64::from(m.model)).or_default() += 1;
            }
        }
        let arrived = new
            .iter()
            .filter(|i| match gone.get_mut(&u64::from(i.model)) {
                Some(left) if *left > 0 => {
                    *left -= 1;
                    false
                }
                _ => true,
            })
            .count();
        if self.still_hash == Some(hashes[0])
            && arrived <= FEW_NEW
            && !moving.values().any(|m| settled(m, settle(m)))
        {
            moving.extend(new.into_iter().map(mobile));
            self.stirred = stirred(&self.moving, &moving);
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
                if m.merged && !small {
                    SETTLE_FRAMES
                } else {
                    settle(m) / 2
                },
            )
        });
        moving.extend(
            new.into_iter()
                .filter(|i| gone.contains(&i.model))
                .map(mobile),
        );
        let sides: Vec<bool> = instances
            .iter()
            .map(|i| moving.contains_key(&i.hash))
            .collect();
        let hashes = hashes_of(instances, &sides);
        // Carrés fusionnés arrivés ou repartis à cette image.
        let mut swapped: Vec<(Vec3, Vec3)> = (moving.iter())
            .filter(|(h, m)| m.merged && !self.moving.contains_key(h))
            .filter_map(|(_, m)| m.place)
            .collect();
        swapped.extend(
            (self.moving.iter().map(|(h, m)| (h, m.merged, m.place)))
                .chain(self.still.iter().map(|(h, s)| (h, s.merged, s.place)))
                .filter(|(h, merged, _)| *merged && !now.contains_key(h))
                .filter_map(|(_, _, place)| place),
        );
        let mut before = std::mem::take(&mut self.still);
        let mut changed = Changes::default();
        // Objets sans carré qui apparaissent ou partent.
        let mut change = |place: Bounds, merged: bool, known: bool| {
            let same = match place {
                Some((lo, hi)) => swapped.iter().any(|(a, b)| {
                    a.cmple(lo + SWAP_MARGIN).all() && b.cmpge(hi - SWAP_MARGIN).all()
                }),
                None => false,
            };
            if known || !(merged || same) {
                changed.add(place);
            }
        };
        self.still = instances
            .iter()
            .zip(&sides)
            .filter(|(_, s)| !**s)
            .map(|(i, _)| {
                let kept = before.remove(&i.hash).unwrap_or_else(|| {
                    let place = bounds(i);
                    // Posé depuis longtemps parmi les mobiles, il passe dans l'autre structure.
                    change(place, i.merged, self.moving.contains_key(&i.hash));
                    Still {
                        model: i.model,
                        place,
                        merged: i.merged,
                    }
                });
                (i.hash, kept)
            })
            .collect();
        for gone in before.into_values() {
            change(gone.place, gone.merged, false);
        }
        self.changed = changed;
        self.stirred = stirred(&self.moving, &moving);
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
    pub fn new(device: wgpu::Device, vertex_return: bool) -> Self {
        Self {
            vertex_return,
            device,
            blas: HashMap::new(),
            first_of: HashMap::new(),
            still: Structure::default(),
            moving: Structure::default(),
            materials: Vec::new(),
            material_buffer: None,
            marks: Vec::new(),
            marked: KeyMap::default(),
            changes: Changes::default(),
            placed: Vec::new(),
            instance_count: 0,
            sides: Sides::default(),
            moving_box: EVERYWHERE,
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

    /// Remplace les maillages du modèle `model` : (n°, sommets, indices). Leur BLAS est construite à
    /// la prochaine [`Self::build`]. Un rayon ne fouille une BLAS qu'une fois : les maillages
    /// traversés de la même façon (tous opaques) sont à donner ensemble dans `groups`.
    pub fn set_meshes(&mut self, model: u32, groups: &[Vec<(usize, u32, u32)>]) {
        self.blas.retain(|key, _| key.0 != model);
        self.first_of.retain(|key, _| key.0 != model);
        for group in groups {
            let parts = group
                .iter()
                .map(|(mesh, vertex_count, index_count)| {
                    let size = wgpu::BlasTriangleGeometrySizeDescriptor {
                        vertex_format: wgpu::VertexFormat::Float32x3,
                        vertex_count: *vertex_count,
                        index_format: Some(wgpu::IndexFormat::Uint32),
                        index_count: Some(*index_count),
                        flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE
                            | wgpu::AccelerationStructureGeometryFlags::NO_DUPLICATE_ANY_HIT_INVOCATION,
                    };
                    (*mesh, size)
                })
                .collect();
            self.add_group(model, parts);
        }
    }

    fn add_group(
        &mut self,
        model: u32,
        parts: Vec<(usize, wgpu::BlasTriangleGeometrySizeDescriptor)>,
    ) {
        let Some(&(first, _)) = parts.first() else {
            return;
        };
        let blas = self.device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("se_render.blas"),
                flags: self.flags(),
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: parts.iter().map(|(_, size)| size.clone()).collect(),
            },
        );
        self.meshes_added += 1;
        for (mesh, _) in &parts {
            self.first_of.insert((model, *mesh), first);
        }
        let group = MeshBlas {
            blas,
            parts,
            built: false,
            version: self.meshes_added,
        };
        self.blas.insert((model, first), group);
    }

    /// Oublie un maillage retiré.
    pub fn remove_mesh(&mut self, key: (u32, usize)) {
        self.alone(key);
        self.blas.remove(&key);
        self.first_of.remove(&key);
    }

    /// Les sommets d'un maillage ont changé (phase 119) : sa BLAS est à refaire, et la TLAS qui le
    /// contient aussi. Une TLAS plus ancienne que sa BLAS fait refuser l'image entière.
    pub fn mesh_changed(&mut self, key: (u32, usize)) {
        self.alone(key);
        if let Some(mesh) = self.blas.get_mut(&key) {
            mesh.built = false;
            self.meshes_added += 1;
            mesh.version = self.meshes_added;
        }
    }

    /// Donne sa propre BLAS à un maillage qui change : les autres du modèle ne sont pas refaits
    /// avec lui à chaque fois.
    fn alone(&mut self, key: (u32, usize)) {
        let Some(&first) = self.first_of.get(&key) else {
            return;
        };
        let group = (key.0, first);
        if self.blas.get(&group).is_none_or(|b| b.parts.len() < 2) {
            return;
        }
        if let Some(blas) = self.blas.remove(&group) {
            let (own, others) = blas.parts.into_iter().partition(|(m, _)| *m == key.1);
            self.add_group(key.0, own);
            self.add_group(key.0, others);
        }
    }

    /// Vrai si le maillage a une BLAS.
    pub fn has_mesh(&self, key: (u32, usize)) -> bool {
        self.first_of.contains_key(&key)
    }

    /// Maillages de la BLAS dont `key` est le premier, et sa version, différente à chaque ajout,
    /// remplacement ou déformation ; `None` pour les autres maillages.
    pub fn group(&self, key: (u32, usize)) -> Option<(impl Iterator<Item = usize> + '_, u64)> {
        let blas = self.blas.get(&key)?;
        Some((blas.parts.iter().map(|(mesh, _)| *mesh), blas.version))
    }

    /// Image isolée : tous les objets rejoignent le décor. Des faces superposées sont départagées
    /// par la structure où elles sont ; ce qui a été dessiné avant ne doit pas s'y voir.
    pub fn forget_motion(&mut self) {
        self.sides = Sides::default();
    }

    /// Construit les BLAS en attente et la TLAS des `instances`.
    /// `buffers(model, mesh)` donne (sommets, indices) d'un maillage ; `stride` = taille
    /// d'un sommet (la position est en tête). `full` : l'instance complète d'un maillage d'une clé.
    /// `bounds` : sa boîte dans le monde, `None` si elle est inconnue.
    /// `keep_placed` : remplit [`Self::placed`].
    pub fn build<'a>(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        instances: &[TraceKey],
        (full, bounds, buffers): (
            impl Fn(&TraceKey, usize) -> Option<TraceInstance>,
            impl Fn(&TraceKey) -> Option<(Vec3, Vec3)>,
            impl Fn(u32, usize) -> Option<(wgpu::BufferSlice<'a>, wgpu::BufferSlice<'a>)>,
        ),
        stride: u64,
        keep_placed: bool,
    ) {
        let device = &gpu.device;
        // Phase 91 : mêmes instances et toutes les BLAS prêtes : la TLAS reste valable.
        // Phase 65 : le décor et les objets mobiles ont chacun la leur ; une voiture qui roule
        // ne fait plus refaire celle des dizaines de milliers d'objets immobiles.
        let (keys, sides) = self.sides.split(instances, &bounds);
        self.changes = std::mem::take(&mut self.sides.changed);
        let moving = instances.iter().zip(&sides).filter(|(_, side)| **side);
        self.moving_box = box_of(moving.map(|(key, _)| bounds(key)));
        // Phase 149 : relevé même si les TLAS sont gardées (le rang des objets peut changer).
        self.placed.clear();
        if keep_placed {
            for side in [false, true] {
                let of_side = instances.iter().zip(&sides).filter(|(_, s)| **s == side);
                for (key, _) in of_side {
                    if let Some(group) = self.blas.get(&(key.model, key.mesh as usize)) {
                        let parts = group.parts.iter();
                        self.placed.extend(parts.filter_map(|(m, _)| full(key, *m)));
                    }
                }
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
        self.instance_count = 0;
        for (part, rebuild, key, moving) in parts {
            if !rebuild {
                first += part.materials;
                self.instance_count += part.count;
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
                let row = self.materials.len();
                let mut kind = None;
                for (part, _) in &mesh.parts {
                    let whole = full(inst, *part);
                    self.materials.extend(whole.as_ref().map(|w| w.material));
                    kind = kind.or(whole);
                }
                let Some(inst) = kind else {
                    continue;
                };
                tlas[n as usize] = Some(wgpu::TlasInstance::new(
                    &mesh.blas,
                    rows_3x4(inst.transform),
                    row as u32,
                    if inst.lamp {
                        MASK_LAMP
                    } else if inst.through {
                        MASK_TRANSPARENT
                    } else {
                        MASK_OPAQUE
                    },
                ));
                n += 1;
            }
            part.count = n;
            part.materials = self.materials.len() as u32 - first;
            part.hash = Some(key);
            part.rebuilds += 1;
            first += part.materials;
            self.instance_count += n;
        }
        // Les matériaux des objets mobiles suivent ceux du décor : le début inchangé reste sur le GPU.
        let mut changed = if rebuild_still {
            0
        } else {
            self.still.materials as usize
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
            self.marks.retain(|(k, _)| (*k as usize) < changed);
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
            let geometry = |(part, size)| {
                let (vertices, indices) = buffers(key.0, part)?;
                Some(wgpu::BlasTriangleGeometry {
                    size,
                    vertex_buffer: vertices.buffer(),
                    first_vertex: (vertices.offset() / stride) as u32,
                    vertex_stride: stride,
                    index_buffer: Some(indices.buffer()),
                    first_index: Some((indices.offset() / 4) as u32),
                    transform_buffer: None,
                    transform_buffer_offset: None,
                })
            };
            let parts = mesh.parts.iter().map(|(part, size)| (*part, size));
            let Some(parts) = parts.map(geometry).collect::<Option<Vec<_>>>() else {
                continue;
            };
            pending.push((&mesh.blas, parts));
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

    /// Phase 212 : note les objets (numéro, 1 soleil | 2 lampes) dont la lumière est lancée en
    /// photons. Hors de l'empreinte des objets : un verre qui sort de l'image ne fait rien refaire.
    /// `places` : boîte de chacun.
    pub fn mark(&mut self, gpu: &GpuContext, marks: Vec<(u32, u32)>, places: &[Bounds]) {
        // Ce qui bouge est cherché à chaque image : seul le décor compte.
        let still = (marks.iter().zip(places))
            .filter(|((k, _), _)| *k < self.still.materials)
            .filter_map(|((k, flags), place)| {
                let hash = instance_hash(self.placed.get(*k as usize)?);
                Some((hash ^ u64::from(*flags).rotate_left(32), *place))
            });
        let marked: KeyMap<Bounds> = still.collect();
        let one_side = |a: &KeyMap<Bounds>, b: &KeyMap<Bounds>| -> Vec<Bounds> {
            (a.iter().filter(|(h, _)| !b.contains_key(h)))
                .map(|(_, place)| *place)
                .collect()
        };
        let old = std::mem::replace(&mut self.marked, marked);
        for place in [one_side(&old, &self.marked), one_side(&self.marked, &old)].concat() {
            self.changes.add(place);
        }
        let Some(buffer) = self
            .material_buffer
            .as_ref()
            .filter(|_| marks != self.marks)
        else {
            return;
        };
        let at = std::mem::offset_of!(HitMaterial, flags);
        let clean = self.marks.iter().map(|(k, _)| (*k, 0));
        for (k, flags) in clean.chain(marks.iter().copied()) {
            if let Some(material) = self.materials.get(k as usize) {
                let flags = material.flags | flags;
                let place = k as usize * std::mem::size_of::<HitMaterial>() + at;
                gpu.queue
                    .write_buffer(buffer, place as u64, bytemuck::bytes_of(&flags));
            }
        }
        self.marks = marks;
    }

    /// Ce qui a bougé depuis l'image d'avant : boîtes quittées et boîtes rejointes.
    pub fn stirred(&self) -> &[(Vec3, Vec3)] {
        &self.sides.stirred
    }

    /// Ce que la dernière image a changé à la lumière que laisse passer le décor.
    pub fn changes(&self) -> &Changes {
        &self.changes
    }

    /// Change quand un maillage est ajouté, remplacé ou déformé.
    pub fn revision(&self) -> u64 {
        self.meshes_added
    }

    /// TLAS de la dernière construction.
    pub fn tlas(&self) -> Option<SceneTlas<'_>> {
        Some(SceneTlas {
            still: &self.still.tlas.as_ref()?.0,
            moving: &self.moving.tlas.as_ref()?.0,
            any_moving: self.moving.count > 0,
            moving_box: self.moving_box,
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

    fn unknown(_: &TraceKey) -> Bounds {
        None
    }

    #[test]
    fn a_ray_searches_the_box_of_what_moves() {
        let (a, b) = (
            (Vec3::ZERO, Vec3::ONE),
            (Vec3::splat(3.0), Vec3::splat(4.0)),
        );
        let (lo, hi) = box_of([Some(a), Some(b)].into_iter());
        assert!(lo.cmplt(Vec3::ZERO).all() && lo.cmpgt(Vec3::splat(-0.1)).all());
        assert!(hi.cmpgt(Vec3::splat(4.0)).all() && hi.cmplt(Vec3::splat(4.1)).all());
        // Une forme de taille inconnue peut être partout.
        assert_eq!(box_of([Some(a), None].into_iter()), EVERYWHERE);
        assert_eq!(box_of(std::iter::empty()), EVERYWHERE);
    }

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
                flags: 0,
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
        let near: Vec<_> = (0..SMALL_SCENE).map(|k| at(0, k as f32)).collect();
        let with = |key: TraceKey| [&near[..], &[key]].concat();
        let (first, _) = parts.split(&near, unknown);
        let mut scene = near.clone();
        for k in 0..20 {
            scene.push(cell(100 + k));
            let (hashes, sides) = parts.split(&scene, unknown);
            assert_eq!(hashes[0], first[0]);
            assert!(!sides[1] && sides[near.len()]);
        }
        // Un carré refait à la même place change la petite structure, pas la grande.
        let (before, _) = parts.split(&with(cell(100)), unknown);
        let again = TraceKey {
            hash: !cell(100).hash,
            ..cell(100)
        };
        let scene = with(again);
        let (after, _) = parts.split(&scene, unknown);
        assert_eq!(before[0], after[0]);
        assert_ne!(before[1], after[1]);
        // Plus rien ne change : tout finit dans la même structure.
        for _ in 0..SETTLE_FRAMES {
            parts.split(&scene, unknown);
        }
        assert!(!parts.split(&scene, unknown).1.contains(&true));
    }

    /// Une caméra qui avance refait des carrés sans arrêt : ceux d'avant n'attendent pas les autres.
    #[test]
    fn cells_of_a_small_scene_join_it_while_others_arrive() {
        let mut parts = Sides::default();
        let mut scene = vec![at(0, 0.0)];
        parts.split(&scene, unknown);
        let mut most = 0;
        for k in 0..400u32 {
            if k % 10 == 0 {
                scene.push(TraceKey {
                    merged: true,
                    ..at(100 + k, 0.0)
                });
            }
            let moving = parts
                .split(&scene, unknown)
                .1
                .iter()
                .filter(|s| **s)
                .count();
            most = most.max(moving);
        }
        assert!((1..=7).contains(&most), "{most} carrés à part");
    }

    /// La boîte de ce qui change ne contient que l'objet parti, à la place qu'il quitte.
    #[test]
    fn what_leaves_the_scenery_tells_where_it_was() {
        let place = |i: &TraceKey| {
            let x = f32::from_bits(i.rank);
            Some((Vec3::splat(x), Vec3::splat(x + 1.0)))
        };
        let put = |model, x: f32| TraceKey {
            rank: x.to_bits(),
            ..at(model, x)
        };
        let mut parts = Sides::default();
        parts.split(&[put(0, 2.0), put(0, 50.0), put(1, -30.0)], place);
        let all = parts.changed.whole().unwrap();
        assert!(all.0.x <= -30.0 && all.1.x >= 51.0, "{all:?}");
        let moved = [put(0, 2.1), put(0, 50.0), put(1, -30.0)];
        parts.split(&moved, place);
        let gone = (Vec3::splat(2.0), Vec3::splat(3.0));
        assert_eq!(parts.changed.whole(), Some(gone));
        parts.split(&moved, place);
        assert_eq!(parts.changed.whole(), None);
        // Un carré fusionné prend la place d'un objet : la même ombre, rien n'a changé.
        let tile = TraceKey {
            merged: true,
            ..put(2, 50.0)
        };
        parts.split(&[moved[0], moved[2], tile], place);
        assert_eq!(parts.changed.whole(), None);
        // Un objet retiré ailleurs compte toujours.
        parts.split(&[moved[0], tile], place);
        assert_eq!(parts.changed.whole().map(|(lo, _)| lo.x), Some(-30.0));
    }

    #[test]
    fn only_objects_that_move_leave_the_still_structure() {
        let mut parts = Sides::default();
        let (_, sides) = parts.split(&[at(0, 0.0), at(0, 5.0), at(1, 0.0)], unknown);
        assert_eq!(sides, [false; 3]);
        // Un seul cube (modèle 0) avance : l'autre reste dans le décor, où qu'il soit rangé.
        let (first, sides) = parts.split(&[at(0, 0.1), at(1, 0.0), at(0, 5.0)], unknown);
        assert_eq!(sides, [true, false, false]);
        for frame in 3..20 {
            let x = 0.1 * (frame.min(10) as f32);
            let (hashes, sides) = parts.split(&[at(0, x), at(1, 0.0), at(0, 5.0)], unknown);
            assert_eq!(hashes[0], first[0]);
            assert_eq!(sides, [true, false, false]);
        }
        // Arrêté longtemps, il rejoint le décor.
        let parked = [at(0, 1.0), at(1, 0.0), at(0, 5.0)];
        for _ in 0..SETTLE_FRAMES {
            parts.split(&parked, unknown);
        }
        assert_eq!(parts.split(&parked, unknown).1, [false; 3]);
    }

    #[test]
    fn many_moving_objects_do_not_sort_the_scenery_again() {
        let mut parts = Sides::default();
        let scene = |step: usize| {
            let mut scene = vec![at(0, 0.0), at(2, step.min(1) as f32)];
            scene.extend((0..200).map(|i| at(1, i as f32 + 0.001 * step as f32)));
            scene
        };
        parts.split(&scene(0), unknown);
        let (first, sides) = parts.split(&scene(1), unknown);
        assert!(!sides[0] && sides[1..].iter().all(|mobile| *mobile));
        // Le modèle 2 s'est arrêté : il rejoint le décor quand celui-ci est retrié, ce que les 200
        // objets en mouvement ne demandent pas.
        for step in 2..SETTLE_FRAMES as usize {
            let (hashes, sides) = parts.split(&scene(step), unknown);
            assert_eq!(hashes[0], first[0]);
            assert!(sides[1], "retrié à l'image {step}");
            // Seuls ceux qui avancent : place quittée, place rejointe.
            assert_eq!(parts.stirred.len(), 400);
        }
    }

    #[test]
    fn a_few_new_objects_do_not_rebuild_the_still_structure() {
        let mut parts = Sides::default();
        let (first, _) = parts.split(&[at(0, 0.0)], unknown);
        let (hashes, sides) = parts.split(&[at(0, 0.0), at(0, 9.0)], unknown);
        assert_eq!((hashes[0], sides), (first[0], vec![false, true]));
        // Beaucoup à la fois : autant refaire le décor avec eux (l'arrivé d'avant attend).
        let many: Vec<_> = (0..200).map(|i| at(0, i as f32)).collect();
        let (before, sides) = parts.split(&many, unknown);
        assert_eq!(sides.iter().filter(|mobile| **mobile).count(), 1);
        // Un objet du décor retiré : le décor change.
        let (after, _) = parts.split(&many[1..], unknown);
        assert_ne!(after[0], before[0]);
    }
}
