//! Phase 71 — Myriade : des milliers de lumières ponctuelles ombrées.
//!
//! - **Grappes (clustered)** : le champ de vision de la caméra est découpé en
//!   [`CLUSTER_X`] × [`CLUSTER_Y`] tuiles d'écran × [`CLUSTER_Z`] tranches de profondeur
//!   (exponentielles). Chaque lumière est rangée dans les grappes que sa sphère d'influence
//!   touche ; un pixel ne parcourt que la liste de sa grappe. Construit sur le CPU à chaque
//!   image ([`build_clusters`], testable sans GPU).
//! - **Ombres par lancer de rayons** : les lumières marquées `shadows` qui n'ont pas de
//!   cubemap d'ombre (les 4 premières en gardent une) reçoivent des rayons d'ombre dans le
//!   champ de distance de la scène (Lueur, phase 70).
//! - **Échantillonnage stochastique** : peu de rayons par pixel pour beaucoup de lumières.
//!   Les lumières visées sont tirées au sort proportionnellement à leur contribution, puis la
//!   visibilité moyenne s'applique à leur somme (estimateur par ratio) ; le TAA fait le
//!   débruitage temporel. Sans TAA, les lumières visées sont les plus fortes du pixel
//!   (déterministe, sans bruit).
//!
//! Les lumières ne sont plus limitées à 8 : jusqu'à [`MAX_MYRIADE_LIGHTS`] par image.

use glam::{Mat4, Vec3, Vec4};

use super::lamp::{
    LAMP_BUFFER_WORDS, LOBES_AT, LampKind, LampShape, LightProfileId, profile_offset,
};
use super::lamp_lobe::lobe_words;
use super::renderer::parallel::par_jobs_if;

/// Tuiles d'écran en largeur.
pub const CLUSTER_X: u32 = 16;
/// Tuiles d'écran en hauteur.
pub const CLUSTER_Y: u32 = 9;
/// Tranches de profondeur (exponentielles entre le plan proche et le plan lointain).
pub const CLUSTER_Z: u32 = 24;
/// Nombre total de grappes.
pub const CLUSTER_COUNT: usize = (CLUSTER_X * CLUSTER_Y * CLUSTER_Z) as usize;
/// Lumières au plus par image (les plus importantes d'abord).
pub const MAX_MYRIADE_LIGHTS: usize = 4096;
/// Lumières au plus dans une grappe (les plus importantes gardées).
pub const MAX_LIGHTS_PER_CLUSTER: u32 = 128;
/// Place totale de la liste d'indices (toutes grappes confondues).
pub const CLUSTER_INDEX_CAPACITY: usize = CLUSTER_COUNT * 64;
/// Lumières rangées par un fil à la fois.
const LIGHTS_PER_JOB: usize = 256;
/// Rayons d'ombre par pixel au plus.
pub const MAX_SHADOW_RAYS: u32 = 4;

/// Une lumière telle que Myriade la range.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClusterLight {
    /// Position, en mètres.
    pub position: Vec3,
    /// Portée, en mètres.
    pub range: f32,
    /// Couleur × intensité.
    pub color: Vec3,
    /// Ombre par lancer de rayons.
    pub ray_shadows: bool,
    /// Numéro de forme de la lampe (phase 121), 0 pour une ampoule simple.
    pub shape: u32,
    /// Côté éclairé, si la lampe n'éclaire pas tout autour d'elle.
    pub beam: Option<Beam>,
}

/// Résultat de [`build_clusters`] : une entrée `[début, nombre]` par grappe dans
/// `indices`, qui contient des indices dans la liste des lumières donnée.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Clusters {
    /// `[début, nombre]` par grappe (ordre x, puis y, puis z).
    pub headers: Vec<[u32; 2]>,
    /// Indices des lumières, grappe par grappe.
    pub indices: Vec<u32>,
    /// Grappes qui contiennent au moins une lumière.
    pub used: u32,
    /// Plus grand nombre de lumières dans une grappe.
    pub max_per_cluster: u32,
    /// Lumières rangées dans au moins une grappe (visibles).
    pub visible: u32,
    /// Entrées perdues faute de place (grappe ou liste pleine).
    pub dropped: u32,
}

/// Découpage en profondeur : tranche de la profondeur `depth` (distance le long de l'axe de
/// visée), ou `None` hors du champ.
#[must_use]
pub fn depth_slice(depth: f32, near: f32, far: f32) -> Option<u32> {
    if !(depth >= near && depth <= far) || near <= 0.0 || far <= near {
        return None;
    }
    let k = (depth / near).ln() / (far / near).ln() * CLUSTER_Z as f32;
    Some((k as u32).min(CLUSTER_Z - 1))
}

/// Indice de grappe d'une tuile `(x, y)` (y vers le bas de l'écran) et d'une tranche `z`.
#[must_use]
pub fn cluster_index(x: u32, y: u32, z: u32) -> usize {
    ((z * CLUSTER_Y + y) * CLUSTER_X + x) as usize
}

/// Boîte de grappes `[x0, x1] × [y0, y1] × [z0, z1]` touchée par une sphère.
fn light_box(
    view: Mat4,
    proj: Mat4,
    (near, far): (f32, f32),
    center: Vec3,
    radius: f32,
) -> Option<[u32; 6]> {
    let c = view.transform_point3(center);
    let depth = -c.z;
    if depth + radius < near || depth - radius > far {
        return None;
    }
    let z0 = depth_slice((depth - radius).max(near), near, far)?;
    let z1 = depth_slice((depth + radius).min(far), near, far)?;
    let (mut x0, mut x1, mut y0, mut y1) = (0, CLUSTER_X - 1, 0, CLUSTER_Y - 1);
    if depth - radius > near {
        // Coins de la boîte de la sphère (en vue), tous devant le plan proche.
        let mut lo = glam::Vec2::splat(f32::INFINITY);
        let mut hi = glam::Vec2::splat(f32::NEG_INFINITY);
        for corner in 0..8 {
            let p = Vec3::new(
                c.x + if corner & 1 == 0 { -radius } else { radius },
                c.y + if corner & 2 == 0 { -radius } else { radius },
                c.z + if corner & 4 == 0 { -radius } else { radius },
            );
            let clip = proj * Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w <= 1e-6 {
                return None;
            }
            let ndc = glam::Vec2::new(clip.x, clip.y) / clip.w;
            lo = lo.min(ndc);
            hi = hi.max(ndc);
        }
        if hi.x < -1.0 || lo.x > 1.0 || hi.y < -1.0 || lo.y > 1.0 {
            return None;
        }
        let tile = |ndc: f32, count: u32| {
            ((ndc.clamp(-1.0, 1.0) * 0.5 + 0.5) * count as f32).min(count as f32 - 1.0) as u32
        };
        x0 = tile(lo.x, CLUSTER_X);
        x1 = tile(hi.x, CLUSTER_X);
        // Écran : y vers le bas, NDC : y vers le haut.
        y0 = tile(-hi.y, CLUSTER_Y);
        y1 = tile(-lo.y, CLUSTER_Y);
    }
    Some([x0, x1, y0, y1, z0, z1])
}

/// Boîtes des grappes en espace vue (x à droite, y en haut, z vers l'arrière), séparables :
/// x dépend de la tuile et de la tranche, y aussi, la profondeur de la tranche seule.
struct ClusterBounds {
    /// `[min, max]` en x par (tranche, tuile x).
    x: Vec<[f32; 2]>,
    /// `[min, max]` en y par (tranche, tuile y).
    y: Vec<[f32; 2]>,
    /// `[proche, lointain]` (profondeurs positives) par tranche.
    z: Vec<[f32; 2]>,
}

impl ClusterBounds {
    fn new(proj: Mat4, near: f32, far: f32) -> Self {
        let ratio = far / near;
        let z: Vec<[f32; 2]> = (0..CLUSTER_Z)
            .map(|k| {
                [
                    near * ratio.powf(k as f32 / CLUSTER_Z as f32),
                    near * ratio.powf((k + 1) as f32 / CLUSTER_Z as f32),
                ]
            })
            .collect();
        // Vue → NDC : ndc = (P00 · x − P20 · d) / d, d = −z ; donc x = d · (ndc + P20) / P00.
        let axis = |ndc: [f32; 2], scale: f32, shift: f32, [d0, d1]: [f32; 2]| {
            let v = [
                d0 * (ndc[0] + shift) / scale,
                d1 * (ndc[0] + shift) / scale,
                d0 * (ndc[1] + shift) / scale,
                d1 * (ndc[1] + shift) / scale,
            ];
            [
                v.iter().copied().fold(f32::INFINITY, f32::min),
                v.iter().copied().fold(f32::NEG_INFINITY, f32::max),
            ]
        };
        let (px, sx) = (proj.x_axis.x, proj.z_axis.x);
        let (py, sy) = (proj.y_axis.y, proj.z_axis.y);
        let mut x = Vec::with_capacity((CLUSTER_Z * CLUSTER_X) as usize);
        let mut y = Vec::with_capacity((CLUSTER_Z * CLUSTER_Y) as usize);
        for d in &z {
            for t in 0..CLUSTER_X {
                let ndc = [
                    -1.0 + 2.0 * t as f32 / CLUSTER_X as f32,
                    -1.0 + 2.0 * (t + 1) as f32 / CLUSTER_X as f32,
                ];
                x.push(axis(ndc, px, sx, *d));
            }
            for t in 0..CLUSTER_Y {
                // Tuiles comptées vers le bas de l'écran, NDC vers le haut.
                let ndc = [
                    1.0 - 2.0 * (t + 1) as f32 / CLUSTER_Y as f32,
                    1.0 - 2.0 * t as f32 / CLUSTER_Y as f32,
                ];
                y.push(axis(ndc, py, sy, *d));
            }
        }
        Self { x, y, z }
    }

    /// La sphère (centre `c` en vue, rayon `r`) touche la grappe `(x, y, z)`.
    fn touches(&self, x: u32, y: u32, z: u32, c: Vec3, r: f32) -> bool {
        let bx = self.x[(z * CLUSTER_X + x) as usize];
        let by = self.y[(z * CLUSTER_Y + y) as usize];
        let bz = self.z[z as usize];
        let gap = |v: f32, [lo, hi]: [f32; 2]| (lo - v).max(v - hi).max(0.0);
        let d = Vec3::new(gap(c.x, bx), gap(c.y, by), gap(-c.z, bz));
        // Marge relative : les arrondis ne retirent jamais une lumière d'une grappe qu'elle
        // touche tout juste.
        d.length_squared() <= r * r * 1.0001 + 1e-6
    }

    /// Le faisceau d'un projecteur ou d'un panneau (sommet `c` en vue) peut éclairer un point de
    /// la grappe `(x, y, z)`. Prudent : la grappe est remplacée par la boule qui l'entoure.
    fn in_beam(&self, x: u32, y: u32, z: u32, c: Vec3, beam: &Beam) -> bool {
        let bx = self.x[(z * CLUSTER_X + x) as usize];
        let by = self.y[(z * CLUSTER_Y + y) as usize];
        let bz = self.z[z as usize];
        let lo = Vec3::new(bx[0], by[0], -bz[1]);
        let hi = Vec3::new(bx[1], by[1], -bz[0]);
        let reach = (hi - lo).length() * 0.5 * 1.01 + 1e-3;
        beam.reaches((lo + hi) * 0.5 - c, reach)
    }
}

/// Côté éclairé d'une lampe : rien au-delà de `half_angle` autour de `axis`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Beam {
    /// Direction éclairée (unitaire).
    pub axis: Vec3,
    /// Sinus et cosinus du demi-angle, de 90° au plus.
    pub half_angle: (f32, f32),
}

impl Beam {
    /// Le faisceau peut éclairer un point de la boule de rayon `reach` centrée à `to` de la lampe.
    #[must_use]
    pub fn reaches(&self, to: Vec3, reach: f32) -> bool {
        let along = to.dot(self.axis);
        let aside = (to - self.axis * along).length();
        let (sin, cos) = self.half_angle;
        along > -reach && aside * cos - along * sin <= reach
    }

    /// Faisceau de la lampe de forme `shape` ; `None` si elle éclaire tout autour d'elle.
    #[must_use]
    pub fn of(shape: &LampShape) -> Option<Self> {
        let cos = match shape.kind {
            LampKind::Spot => shape.cones.1,
            LampKind::Panel => 0.0,
            LampKind::Point | LampKind::Tube => return None,
        };
        let axis = shape.axis.try_normalize()?;
        (0.0..=1.0).contains(&cos).then(|| Self {
            axis,
            half_angle: ((1.0 - cos * cos).max(0.0).sqrt(), cos),
        })
    }
}

/// Range les lumières dans les grappes de la caméra (`view`, `proj` sans gigue TAA).
/// L'ordre de `lights` est la priorité : quand une grappe est pleine, les premières restent.
#[must_use]
pub fn build_clusters(
    view: Mat4,
    proj: Mat4,
    near: f32,
    far: f32,
    lights: &[ClusterLight],
) -> Clusters {
    let lights = &lights[..lights.len().min(MAX_MYRIADE_LIGHTS)];
    let mut counts = vec![0u32; CLUSTER_COUNT];
    let mut dropped = 0u32;
    let mut wanted = vec![0u32; CLUSTER_COUNT];
    let bounds = ClusterBounds::new(proj, near, far);
    // Grappes de chaque lumière, dans l'ordre des lumières : seules les grappes que sa sphère
    // touche vraiment (et pas toute la boîte écran × profondeur qui l'entoure) la reçoivent.
    // Calculées une fois, un bloc de lumières par fil.
    let jobs = lights.len().div_ceil(LIGHTS_PER_JOB);
    let hits = par_jobs_if(lights.len() * 16, jobs, |job| {
        let mut hits: Vec<(u32, u32)> = Vec::new();
        let start = job * LIGHTS_PER_JOB;
        for (k, l) in lights[start..].iter().take(LIGHTS_PER_JOB).enumerate() {
            let Some(b) = light_box(view, proj, (near, far), l.position, l.range) else {
                continue;
            };
            let center = view.transform_point3(l.position);
            let beam = l.beam.map(|b| Beam {
                axis: view.transform_vector3(b.axis),
                ..b
            });
            for z in b[4]..=b[5] {
                for y in b[2]..=b[3] {
                    for x in b[0]..=b[1] {
                        if bounds.touches(x, y, z, center, l.range)
                            && beam.is_none_or(|b| bounds.in_beam(x, y, z, center, &b))
                        {
                            hits.push(((start + k) as u32, cluster_index(x, y, z) as u32));
                        }
                    }
                }
            }
        }
        hits
    });
    for (_, cluster) in hits.iter().flatten() {
        wanted[*cluster as usize] += 1;
    }
    // Place de chaque grappe : plafonnée, puis réduite d'autant partout si la liste totale
    // déborde (chaque grappe garde sa part, les lointaines aussi).
    let capped: Vec<u32> = wanted
        .iter()
        .map(|w| (*w).min(MAX_LIGHTS_PER_CLUSTER))
        .collect();
    let sum: usize = capped.iter().map(|c| *c as usize).sum();
    let scale = if sum > CLUSTER_INDEX_CAPACITY {
        CLUSTER_INDEX_CAPACITY as f64 / sum as f64
    } else {
        1.0
    };
    let mut total = 0usize;
    let mut headers = vec![[0u32; 2]; CLUSTER_COUNT];
    for (i, c) in capped.iter().enumerate() {
        let room = if scale < 1.0 {
            ((f64::from(*c) * scale) as u32).max(u32::from(*c > 0))
        } else {
            *c
        }
        .min((CLUSTER_INDEX_CAPACITY - total) as u32);
        headers[i] = [total as u32, room];
        total += room as usize;
    }
    let mut indices = vec![0u32; total];
    let mut visible = 0u32;
    let mut last = None;
    for &(light, cluster) in hits.iter().flatten() {
        let i = cluster as usize;
        let [start, room] = headers[i];
        if counts[i] < room {
            indices[(start + counts[i]) as usize] = light;
            counts[i] += 1;
            visible += u32::from(last != Some(light));
            last = Some(light);
        } else {
            dropped += 1;
        }
    }
    for (h, c) in headers.iter_mut().zip(&counts) {
        h[1] = *c;
    }
    Clusters {
        used: counts.iter().filter(|c| **c > 0).count() as u32,
        max_per_cluster: counts.iter().copied().max().unwrap_or(0),
        headers,
        indices,
        visible,
        dropped,
    }
}

/// Priorité d'une lumière vue de `camera` : forte, grande et proche d'abord.
#[must_use]
pub fn priority(light: &ClusterLight, camera: Vec3) -> f32 {
    let luma = light.color.dot(Vec3::new(0.2126, 0.7152, 0.0722)).max(0.0);
    let d = (light.position.distance(camera) - light.range).max(0.0);
    luma * light.range * light.range / (d * d + 1.0)
}

/// État de Myriade après la dernière image (outil MCP `get_myriade`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MyriadeStats {
    /// Actif dans la dernière image.
    pub active: bool,
    /// Lumières ponctuelles reçues (valides).
    pub lights: u32,
    /// Lumières passées par les grappes (hors cubemaps d'ombre).
    pub clustered: u32,
    /// Lumières dans le champ de la caméra.
    pub visible: u32,
    /// Lumières ombrées par cubemap (phase 20).
    pub shadow_mapped: u32,
    /// Lumières ombrées par lancer de rayons.
    pub ray_shadowed: u32,
    /// Rayons d'ombre par pixel.
    pub shadow_rays: u32,
    /// Tirage au sort des lumières visées (sinon les plus fortes du pixel).
    pub stochastic: bool,
    /// Rayons en demi-résolution (un pixel sur deux).
    pub half_res: bool,
    /// Les rayons ont un champ de distance (Lueur active) ; sinon pas d'ombre par rayon.
    pub ray_field: bool,
    /// Grappes non vides.
    pub clusters_used: u32,
    /// Plus grand nombre de lumières dans une grappe.
    pub max_per_cluster: u32,
    /// Entrées perdues faute de place.
    pub dropped: u32,
}

impl MyriadeStats {
    /// Version JSON (outil MCP `get_myriade`).
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "active": self.active,
            "lights": self.lights,
            "clustered": self.clustered,
            "visible": self.visible,
            "shadow_mapped": self.shadow_mapped,
            "ray_shadowed": self.ray_shadowed,
            "shadow_rays": self.shadow_rays,
            "stochastic": self.stochastic,
            "half_res": self.half_res,
            "ray_field": self.ray_field,
            "clusters": {
                "grid": [CLUSTER_X, CLUSTER_Y, CLUSTER_Z],
                "used": self.clusters_used,
                "max_per_cluster": self.max_per_cluster,
                "dropped": self.dropped,
            },
        })
    }
}

// --- GPU ---------------------------------------------------------------------------------

/// Liaison de l'uniforme de Myriade dans le groupe 0 du PBR.
pub(crate) const PARAMS_BINDING: u32 = 20;
/// Liaison du tampon unique de Myriade (un seul tampon de stockage : certains GPU n'en
/// acceptent que 4 par étape de shader) : lumières (8 mots chacune), puis `[début, nombre]`
/// par grappe, puis les indices.
pub(crate) const DATA_BINDING: u32 = 21;
/// Mots réservés aux lumières en tête du tampon.
const LIGHT_WORDS: usize = MAX_MYRIADE_LIGHTS * 8;
/// Premier mot des formes de lampes et des profils (phase 121).
pub(crate) const LAMP_WORDS_AT: usize = LIGHT_WORDS + CLUSTER_COUNT * 2 + CLUSTER_INDEX_CAPACITY;

/// Uniforme de Myriade (voir `pbr.wgsl`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct MyriadeParams {
    /// x, y, z : grille ; w : drapeaux (1 actif, 2 tirage au sort, 4 champ de rayons).
    pub grid: [u32; 4],
    /// x, y : taille de la cible ; z : plan proche ; w : tranches / ln(lointain / proche).
    pub screen: [f32; 4],
    /// x : rayons par pixel ; y : pas par rayon ; z : numéro d'image ; w : lumières.
    pub shadow: [u32; 4],
}

/// Une lumière dans le tampon GPU.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct LightGpu {
    /// xyz : position, w : portée.
    pos_range: [f32; 4],
    /// rgb : couleur × intensité, w : 1 si ombre par rayon.
    color_shadow: [f32; 4],
}

/// Tampons GPU de Myriade (taille fixe : pas de reconstruction des groupes de liaison).
pub(crate) struct MyriadeGpu {
    params: wgpu::Buffer,
    data: wgpu::Buffer,
}

fn storage(device: &wgpu::Device, label: &str, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size as wgpu::BufferAddress,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

impl MyriadeGpu {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.myriade_params"),
                size: std::mem::size_of::<MyriadeParams>() as wgpu::BufferAddress,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            data: storage(
                device,
                "se_render.myriade_data",
                (LAMP_WORDS_AT + LAMP_BUFFER_WORDS) * 4,
            ),
        }
    }

    /// Phase 121 : formes des lampes de l'image.
    pub(crate) fn write_shapes(&self, queue: &wgpu::Queue, words: &[f32]) {
        if !words.is_empty() {
            let at = (LAMP_WORDS_AT * 4) as wgpu::BufferAddress;
            queue.write_buffer(&self.data, at, bytemuck::cast_slice(words));
        }
    }

    /// Phase 121 : table des reflets de panneaux, écrite une fois.
    pub(crate) fn write_lobes(&self, queue: &wgpu::Queue) {
        let at = ((LAMP_WORDS_AT + LOBES_AT) * 4) as wgpu::BufferAddress;
        queue.write_buffer(&self.data, at, bytemuck::cast_slice(lobe_words()));
    }

    /// Phase 121 : profil mesuré n° `id`.
    pub(crate) fn write_profile(&self, queue: &wgpu::Queue, id: LightProfileId, table: &[f32]) {
        let at = ((LAMP_WORDS_AT + profile_offset(id)) * 4) as wgpu::BufferAddress;
        queue.write_buffer(&self.data, at, bytemuck::cast_slice(table));
    }

    /// Envoie l'uniforme, les lumières et les grappes de l'image.
    pub(crate) fn upload(
        &self,
        queue: &wgpu::Queue,
        params: &MyriadeParams,
        lights: &[ClusterLight],
        clusters: &Clusters,
    ) {
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(params));
        if params.grid[3] & 1 == 0 {
            return;
        }
        let raw: Vec<LightGpu> = lights
            .iter()
            .take(MAX_MYRIADE_LIGHTS)
            .map(|l| LightGpu {
                pos_range: l.position.extend(l.range).to_array(),
                color_shadow: l
                    .color
                    .extend((u32::from(l.ray_shadows) + 2 * l.shape) as f32)
                    .to_array(),
            })
            .collect();
        if !raw.is_empty() {
            queue.write_buffer(&self.data, 0, bytemuck::cast_slice(&raw));
        }
        let mut data: Vec<u32> = Vec::with_capacity(CLUSTER_COUNT * 2 + clusters.indices.len());
        let base = (LIGHT_WORDS + CLUSTER_COUNT * 2) as u32;
        for h in &clusters.headers {
            data.push(base + h[0]);
            data.push(h[1]);
        }
        data.resize(CLUSTER_COUNT * 2, 0);
        data.extend_from_slice(&clusters.indices);
        queue.write_buffer(
            &self.data,
            (LIGHT_WORDS * 4) as wgpu::BufferAddress,
            bytemuck::cast_slice(&data),
        );
    }

    /// Entrées du groupe 0 du PBR.
    pub(crate) fn bind_entries(&self) -> [wgpu::BindGroupEntry<'_>; 2] {
        [
            wgpu::BindGroupEntry {
                binding: PARAMS_BINDING,
                resource: self.params.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: DATA_BINDING,
                resource: self.data.as_entire_binding(),
            },
        ]
    }
}

/// WGSL : listes de lampes et formes de `pbr.wgsl` (liaisons 20 et 21 du groupe 0), pour un
/// autre rendu qui déclare `lights`. À placer derrière `effects::lights_source`.
pub(crate) fn lists_source() -> String {
    let pbr = include_str!("pbr.wgsl");
    let part = |from: &str, to: &str| {
        pbr.find(from)
            .and_then(|at| pbr.get(at..))
            .and_then(|rest| rest.get(..rest.find(to)?))
            .unwrap_or_default()
    };
    [
        part("struct MyriadeParams", "const MYRIADE_MAX_RAYS"),
        part("fn myriade_cluster(", "fn myriade_hash("),
        super::lamp::LAMP_WGSL,
    ]
    .join("\n")
}

/// Entrées de disposition du PBR pour Myriade (liaisons 20 et 21).
pub(crate) fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 2] {
    let buffer = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    [
        buffer(PARAMS_BINDING, wgpu::BufferBindingType::Uniform),
        buffer(
            DATA_BINDING,
            wgpu::BufferBindingType::Storage { read_only: true },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera() -> (Mat4, Mat4) {
        let cam = crate::Camera3d {
            position: Vec3::ZERO,
            target: Vec3::NEG_Z,
            fov_y: 60f32.to_radians(),
            near: 0.1,
            far: 200.0,
            ..crate::Camera3d::default()
        };
        (cam.view(), cam.projection(16.0 / 9.0))
    }

    fn light(x: f32, y: f32, z: f32, range: f32) -> ClusterLight {
        ClusterLight {
            position: Vec3::new(x, y, z),
            range,
            color: Vec3::ONE,
            ray_shadows: false,
            shape: 0,
            beam: None,
        }
    }

    /// Un projecteur ou un panneau quitte les grappes qu'il n'éclaire pas, jamais celle d'un
    /// point qu'il éclaire.
    #[test]
    fn a_beam_keeps_every_point_it_lights() {
        let (view, proj) = camera();
        let to_world = view.inverse();
        let unproject = proj.inverse();
        let mut seed = 7u32;
        let mut random = |lo: f32, hi: f32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            lo + (hi - lo) * (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let (mut lit, mut kept, mut all) = (0, 0, 0);
        for k in 0..60 {
            let shape = if k % 3 == 0 {
                LampShape::panel(2.0, 1.0)
            } else {
                LampShape::spot(20.0, random(25.0, 178.0))
            };
            let shape = LampShape {
                axis: Vec3::new(random(-1.0, 1.0), random(-1.0, 1.0), random(-1.0, 1.0))
                    .normalize_or(Vec3::NEG_Y),
                ..shape
            };
            let bulb = light(
                random(-20.0, 20.0),
                random(-5.0, 10.0),
                random(-60.0, 10.0),
                random(5.0, 50.0),
            );
            let lamp = ClusterLight {
                beam: Beam::of(&shape),
                ..bulb
            };
            assert!(lamp.beam.is_some());
            let count = |l| {
                let c = build_clusters(view, proj, 0.1, 200.0, &[l]);
                (c.indices.len(), c)
            };
            let (around, _) = count(bulb);
            let (few, clusters) = count(lamp);
            all += around;
            kept += few;
            for _ in 0..4000 {
                let (x, y) = (random(-1.0, 1.0), random(-1.0, 1.0));
                let depth = 0.1 * 2000f32.powf(random(0.0, 1.0));
                let ray = unproject.project_point3(Vec3::new(x, y, 0.5));
                let p = to_world.transform_point3(ray * (depth / -ray.z));
                let away = p - lamp.position;
                let cos = if shape.kind == LampKind::Spot {
                    shape.cones.1
                } else {
                    0.0
                };
                if away.length() >= lamp.range || away.normalize().dot(shape.axis) <= cos {
                    continue;
                }
                let tile = |v: f32, n: u32| (((v * 0.5 + 0.5) * n as f32) as u32).min(n - 1);
                let slice = depth_slice(depth, 0.1, 200.0).unwrap();
                let at = cluster_index(tile(x, CLUSTER_X), tile(-y, CLUSTER_Y), slice);
                assert_eq!(clusters.headers[at][1], 1, "{shape:?} {p}");
                lit += 1;
            }
        }
        assert!(lit > 5000, "{lit}");
        assert!(kept * 10 < all * 7, "{kept} grappes sur {all}");
    }

    #[test]
    fn slices_cover_near_to_far_in_order() {
        assert_eq!(depth_slice(0.1, 0.1, 200.0), Some(0));
        assert_eq!(depth_slice(200.0, 0.1, 200.0), Some(CLUSTER_Z - 1));
        assert_eq!(depth_slice(0.05, 0.1, 200.0), None);
        assert_eq!(depth_slice(f32::NAN, 0.1, 200.0), None);
        let a = depth_slice(5.0, 0.1, 200.0).unwrap();
        let b = depth_slice(50.0, 0.1, 200.0).unwrap();
        assert!(a < b);
    }

    #[test]
    fn light_in_front_lands_in_its_cluster_only() {
        let (view, proj) = camera();
        let c = build_clusters(view, proj, 0.1, 200.0, &[light(0.0, 0.0, -20.0, 1.0)]);
        assert_eq!(c.visible, 1);
        let slice = depth_slice(20.0, 0.1, 200.0).unwrap();
        // Centre de l'écran : tuiles 7-8 en x, 4 en y.
        let center = c.headers[cluster_index(7, 4, slice)];
        assert_eq!(center[1], 1);
        assert_eq!(c.indices[center[0] as usize], 0);
        // Coin de l'écran, même profondeur : rien.
        assert_eq!(c.headers[cluster_index(0, 0, slice)][1], 0);
        assert!(c.used < 20, "{} grappes", c.used);
    }

    #[test]
    fn lights_behind_or_outside_are_skipped() {
        let (view, proj) = camera();
        let c = build_clusters(
            view,
            proj,
            0.1,
            200.0,
            &[light(0.0, 0.0, 20.0, 2.0), light(500.0, 0.0, -20.0, 2.0)],
        );
        assert_eq!((c.visible, c.used), (0, 0));
    }

    #[test]
    fn light_around_camera_fills_its_slices_on_whole_screen() {
        let (view, proj) = camera();
        let c = build_clusters(view, proj, 0.1, 200.0, &[light(0.0, 0.0, 0.0, 3.0)]);
        assert_eq!(c.headers[cluster_index(0, 0, 0)][1], 1);
        assert_eq!(c.headers[cluster_index(15, 8, 0)][1], 1);
        assert_eq!(c.headers[cluster_index(0, 0, CLUSTER_Z - 1)][1], 0);
    }

    #[test]
    fn thousand_lights_stay_bounded() {
        let (view, proj) = camera();
        let lights: Vec<ClusterLight> = (0..1000)
            .map(|i| {
                let x = (i % 40) as f32 * 4.0 - 80.0;
                let z = -((i / 40) as f32 * 4.0) - 2.0;
                light(x, 2.0, z, 6.0)
            })
            .collect();
        let c = build_clusters(view, proj, 0.1, 200.0, &lights);
        assert!(c.visible > 300, "{} visibles", c.visible);
        assert!(c.max_per_cluster <= MAX_LIGHTS_PER_CLUSTER);
        assert!(c.indices.len() <= CLUSTER_INDEX_CAPACITY);
        for h in &c.headers {
            for k in 0..h[1] {
                assert!((c.indices[(h[0] + k) as usize] as usize) < lights.len());
            }
        }
    }

    #[test]
    fn sphere_test_keeps_every_cluster_a_light_reaches() {
        // Sur l'écran, chaque point dans la portée d'une lumière doit trouver cette lumière
        // dans sa grappe (comme le fait le shader), et les grappes sont moins chargées que
        // la boîte écran × profondeur de la sphère.
        let (view, proj) = camera();
        let lights: Vec<ClusterLight> = (0..200)
            .map(|i| {
                let x = (i % 20) as f32 * 3.0 - 30.0;
                let z = -((i / 20) as f32 * 6.0) - 4.0;
                light(x, (i % 3) as f32 - 1.0, z, 4.0)
            })
            .collect();
        let near = 0.1;
        let far = 200.0;
        let c = build_clusters(view, proj, near, far, &lights);
        let inv = proj.inverse();
        let mut checked = 0;
        for sx in 0..64 {
            for sy in 0..36 {
                for sd in 0..40 {
                    let ndc_x = -1.0 + (sx as f32 + 0.5) / 32.0;
                    let ndc_y = 1.0 - (sy as f32 + 0.5) / 18.0;
                    let d = 1.0 + sd as f32 * 1.5;
                    // Point vu au pixel (ndc_x, ndc_y) à la profondeur d.
                    let far_pt = inv.project_point3(Vec3::new(ndc_x, ndc_y, 0.5));
                    let p = far_pt * (d / -far_pt.z);
                    let tile_x =
                        (((ndc_x * 0.5 + 0.5) * CLUSTER_X as f32) as u32).min(CLUSTER_X - 1);
                    let tile_y =
                        (((0.5 - ndc_y * 0.5) * CLUSTER_Y as f32) as u32).min(CLUSTER_Y - 1);
                    let slice = depth_slice(d, near, far).unwrap();
                    let h = c.headers[cluster_index(tile_x, tile_y, slice)];
                    let list = &c.indices[h[0] as usize..(h[0] + h[1]) as usize];
                    for (i, l) in lights.iter().enumerate() {
                        if p.distance(l.position) < l.range * 0.999 {
                            checked += 1;
                            assert!(list.contains(&(i as u32)), "lumière {i} absente en {p}");
                        }
                    }
                }
            }
        }
        assert!(checked > 1000, "{checked}");
    }

    #[test]
    fn full_cluster_keeps_first_lights() {
        let (view, proj) = camera();
        let lights: Vec<ClusterLight> = (0..300).map(|_| light(0.0, 0.0, -20.0, 0.5)).collect();
        let c = build_clusters(view, proj, 0.1, 200.0, &lights);
        let slice = depth_slice(20.0, 0.1, 200.0).unwrap();
        let h = c.headers[cluster_index(7, 4, slice)];
        assert_eq!(h[1], MAX_LIGHTS_PER_CLUSTER);
        assert_eq!(c.indices[h[0] as usize], 0);
        assert!(c.dropped > 0);
    }

    #[test]
    fn shader_uses_the_same_buffer_layout() {
        let wgsl = include_str!("pbr.wgsl");
        assert!(wgsl.contains(&format!("MYRIADE_LIGHT_WORDS: u32 = {LIGHT_WORDS}u")));
        assert!(wgsl.contains(&format!("MYRIADE_LAMP_WORDS: u32 = {LAMP_WORDS_AT}u")));
    }

    #[test]
    fn priority_prefers_close_bright_lights() {
        let near = light(0.0, 0.0, -5.0, 4.0);
        let far = light(0.0, 0.0, -100.0, 4.0);
        assert!(priority(&near, Vec3::ZERO) > priority(&far, Vec3::ZERO));
    }
}
