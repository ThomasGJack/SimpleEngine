//! Ressources GPU des ombres et de l'éclairage global (phase 20) : cartes d'ombre en cascades
//! et des lumières ponctuelles, sondes de GI (harmoniques sphériques L1), sonde de réflexion.

use super::lighting::{MAX_CASCADES, MAX_GI_PROBES, MAX_POINT_LIGHTS, MAX_SHADOWED_POINT_LIGHTS};
use super::post::HDR_FORMAT;
use super::renderer::DEPTH_FORMAT;
use super::shadow_pages::MAX_PIECES;
use crate::three::pipelines::RenderPipeline;

/// Écart entre deux emplacements d'un tampon à décalage dynamique.
pub(crate) const SLOT_STRIDE: u64 = 256;
/// Sondes capturées par lot (6 faces chacune, dans une texture de 192 couches).
pub(crate) const GI_CHUNK: u32 = 32;
/// Côté d'une face capturée par une sonde de GI.
pub(crate) const GI_CAPTURE_SIZE: u32 = 16;
/// Emplacement de la vue principale dans le tampon des vues.
pub(crate) const MAIN_VIEW: u32 = 0;
/// Premier emplacement des faces de la sonde de réflexion.
pub(crate) const ENV_VIEW_BASE: u32 = 1 + MAX_GI_PROBES * 6;
/// Nombre d'emplacements du tampon des vues.
pub(crate) const VIEW_SLOTS: u32 = ENV_VIEW_BASE + 6;
/// Emplacements du tampon des passes d'ombre : cascades puis faces des lumières ponctuelles.
pub(crate) const SHADOW_SLOTS: u32 = (MAX_CASCADES + MAX_SHADOWED_POINT_LIGHTS * 6) as u32;
/// Phase 93 : emplacement de la vue de la pré-passe des occulteurs (caméra principale),
/// après ceux des ombres.
pub(crate) const OCCLUDER_SLOT: u32 = SHADOW_SLOTS;
/// Emplacement de la vue de dessus qui abrite de la pluie, après celui des occulteurs.
pub(crate) const COVER_SLOT: u32 = SHADOW_SLOTS + 1;
/// Morceaux des cascades redessinés seuls (`shadow_pages`), après l'abri.
const PIECE_SLOTS: u32 = COVER_SLOT + 1;
/// Nombre d'emplacements du tampon des passes d'ombre.
pub(crate) const ALL_SHADOW_SLOTS: u32 = PIECE_SLOTS + (MAX_CASCADES * MAX_PIECES) as u32;
/// Format de la texture des harmoniques sphériques (mélangeable : hystérésis).
pub(crate) const SH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Emplacement de la vue de la face `face` de la sonde de GI `probe`.
pub(crate) fn gi_view_slot(probe: u32, face: u32) -> u32 {
    1 + probe * 6 + face
}

/// Emplacement de la passe d'ombre de la face `face` de la lumière ombrée n° `slot`.
pub(crate) fn point_shadow_slot(slot: usize, face: usize) -> u32 {
    (MAX_CASCADES + slot * 6 + face) as u32
}

/// Emplacement du morceau `piece` de la cascade `cascade`.
pub(crate) fn piece_slot(cascade: usize, piece: usize) -> u32 {
    PIECE_SLOTS + (cascade * MAX_PIECES + piece) as u32
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PointLightRaw {
    pub pos_range: [f32; 4],
    pub color_shadow: [f32; 4],
    /// x : numéro de forme (`lamp.wgsl`), 0 pour une ampoule simple.
    pub shape: [f32; 4],
}

/// Toutes les lumières de l'image (voir `Lights` dans pbr.wgsl).
#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct LightsUniform {
    pub sun_dir: [f32; 4],
    pub sun_color: [f32; 4],
    pub ambient: [f32; 4],
    pub sky: [f32; 4],
    pub main_cam_pos: [f32; 4],
    pub main_cam_fwd: [f32; 4],
    pub cascade_vp: [[[f32; 4]; 4]; MAX_CASCADES],
    pub cascade_far: [f32; 4],
    pub cascade_texel: [f32; 4],
    pub shadow: [f32; 4],
    pub points: [PointLightRaw; MAX_POINT_LIGHTS],
    pub point_vp: [[[f32; 4]; 4]; MAX_SHADOWED_POINT_LIGHTS * 6],
    pub gi_origin: [f32; 4],
    pub gi_spacing: [f32; 4],
    pub gi_counts: [f32; 4],
    pub baked_air: [f32; 4],
    pub baked_counts: [u32; 4],
    pub probe: [f32; 4],
    /// Phase 149 : table d'énergie des matériaux (`brdf.wgsl`).
    pub brdf_table: [[u32; 4]; 264],
    /// Phase 212 : étendue d'eau la plus proche, milieu de sa surface (w : 1 si elle existe).
    pub pool_center: [f32; 4],
    /// Sa largeur, sa profondeur et sa longueur.
    pub pool_size: [f32; 4],
    /// Absorption de l'eau, par mètre.
    pub pool_sigma: [f32; 4],
    /// Place du coin de chaque cascade dans sa carte (xy, 0 à 1) : voir `shadow_pages`.
    pub cascade_turn: [[f32; 4]; MAX_CASCADES],
    /// Eau la plus proche, rivières et lacs compris : milieu (X, Z), niveau, 1 si elle existe.
    pub drowned: [f32; 4],
    /// Sa demi-largeur et sa demi-longueur.
    pub drowned_half: [f32; 4],
}

/// Part gardée à chaque rebond tant que les rayons n'ont pas lu le bassin : un carrelage pâle.
pub(crate) const POOL_ALBEDO: f32 = 0.5;

impl LightsUniform {
    /// Ce que l'eau de `pool_center` garde d'une lumière à chaque rebond, dans un bassin de couleur
    /// moyenne `color` : absorption sur la corde moyenne d'une boîte (4 V / S), et sortie par la
    /// surface, qui rend 47 % d'une lumière diffuse venue d'en dessous. Une lumière partie surtout du
    /// fond rencontre la surface 1,8 fois plus souvent que sa part de l'aire : réglé contre l'image de
    /// référence d'une piscine.
    pub(crate) fn set_pool_color(&mut self, color: glam::Vec3) {
        let [x, y, z, _] = self.pool_size;
        let around = 2.0 * (x * z + y * (x + z)).max(1e-6);
        let chord = 4.0 * x * y * z / around;
        let held = 1.0 - 0.53 * 1.8 * (x * z / around);
        let color = color * held * (-glam::Vec3::from_slice(&self.pool_sigma) * chord).exp();
        self.pool_center[3] = 1.0 + color.x;
        self.pool_size[3] = color.y;
        self.pool_sigma[3] = color.z;
    }
}

/// Noms des cartes d'ombre du soleil et des lampes.
pub(crate) const SUN_SHADOWS: &str = "se_render.sun_shadows";
pub(crate) const POINT_SHADOWS: &str = "se_render.point_shadows";

/// Tableau de textures de profondeur (cartes d'ombre) avec une vue par couche.
pub(crate) struct DepthArray {
    pub size: u32,
    pub layers: u32,
    pub view: wgpu::TextureView,
    pub layer_views: Vec<wgpu::TextureView>,
    _texture: wgpu::Texture,
}

impl DepthArray {
    pub fn new(device: &wgpu::Device, label: &str, size: u32, layers: u32) -> Self {
        let size = size.max(1);
        let layers = layers.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layer_views = (0..layers)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        Self {
            size,
            layers,
            view,
            layer_views,
            _texture: texture,
        }
    }
}

/// Format de [`TintArray`] : couleur laissée, profondeur de la vitre la plus proche du soleil.
pub(crate) const SUN_TINT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Phase 121 : cartes de teinte du soleil, une couche par cascade.
pub(crate) struct TintArray {
    pub size: u32,
    pub layers: u32,
    pub view: wgpu::TextureView,
    pub layer_views: Vec<wgpu::TextureView>,
}

impl TintArray {
    pub fn new(device: &wgpu::Device, size: u32, layers: u32) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.sun_tint"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: SUN_TINT_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = |dimension, base_array_layer, array_layer_count| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(dimension),
                base_array_layer,
                array_layer_count,
                ..Default::default()
            })
        };
        Self {
            size,
            layers,
            view: view(wgpu::TextureViewDimension::D2Array, 0, None),
            layer_views: (0..layers)
                .map(|k| view(wgpu::TextureViewDimension::D2, k, Some(1)))
                .collect(),
        }
    }
}

/// Cubemap HDR de la sonde de réflexion (avec mips) et sa profondeur de capture.
pub(crate) struct EnvCube {
    pub size: u32,
    pub mips: u32,
    /// Vue cube complète (lecture dans le shader PBR).
    pub cube_view: wgpu::TextureView,
    /// `face_mips[face][mip]` : vue 2D d'une face à un niveau.
    pub face_mips: Vec<Vec<wgpu::TextureView>>,
    pub depth: wgpu::TextureView,
    /// Faces capturées au moins une fois depuis la création.
    pub captured: [bool; 6],
    _texture: wgpu::Texture,
    _depth: wgpu::Texture,
}

impl EnvCube {
    pub fn new(device: &wgpu::Device, size: u32) -> Self {
        let size = size.max(1);
        let mips = 32 - size.leading_zeros();
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.env_cube"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 6,
            },
            mip_level_count: mips,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let cube_view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::Cube),
            ..Default::default()
        });
        let face_mips = (0..6)
            .map(|face| {
                (0..mips)
                    .map(|mip| {
                        texture.create_view(&wgpu::TextureViewDescriptor {
                            dimension: Some(wgpu::TextureViewDimension::D2),
                            base_array_layer: face,
                            array_layer_count: Some(1),
                            base_mip_level: mip,
                            mip_level_count: Some(1),
                            ..Default::default()
                        })
                    })
                    .collect()
            })
            .collect();
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.env_depth"),
            size: wgpu::Extent3d {
                width: size,
                height: size,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        Self {
            size,
            mips,
            cube_view,
            face_mips,
            depth: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            captured: [false; 6],
            _texture: texture,
            _depth: depth,
        }
    }
}

/// Textures de capture des sondes de GI (un lot de [`GI_CHUNK`] sondes).
pub(crate) struct GiCapture {
    /// Vue tableau (lecture par la projection SH).
    pub array_view: wgpu::TextureView,
    /// Une vue par couche (sonde × 6 + face).
    pub layer_views: Vec<wgpu::TextureView>,
    /// Profondeurs des mêmes couches (visibilité des sondes).
    pub depth_view: wgpu::TextureView,
    pub layer_depths: Vec<wgpu::TextureView>,
    _color: wgpu::Texture,
    _depth: wgpu::Texture,
}

impl GiCapture {
    pub fn new(device: &wgpu::Device) -> Self {
        let layers = GI_CHUNK * 6;
        let color = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.gi_capture"),
            size: wgpu::Extent3d {
                width: GI_CAPTURE_SIZE,
                height: GI_CAPTURE_SIZE,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: HDR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let array_view = color.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let by_layer = |texture: &wgpu::Texture| {
            (0..layers)
                .map(|layer| {
                    texture.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2),
                        base_array_layer: layer,
                        array_layer_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect()
        };
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.gi_capture_depth"),
            size: wgpu::Extent3d {
                width: GI_CAPTURE_SIZE,
                height: GI_CAPTURE_SIZE,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            array_view,
            layer_views: by_layer(&color),
            depth_view: depth.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            }),
            layer_depths: by_layer(&depth),
            _color: color,
            _depth: depth,
        }
    }
}

/// Crée un tampon uniforme découpé en `slots` emplacements de [`SLOT_STRIDE`] octets.
pub(crate) fn slot_buffer(device: &wgpu::Device, label: &str, slots: u32) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: u64::from(slots) * SLOT_STRIDE,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Écrit `items` (emplacement, valeur) dans un tampon à emplacements, en regroupant les
/// emplacements consécutifs en une seule copie.
pub(crate) fn write_slots<T: bytemuck::Pod>(
    queue: &wgpu::Queue,
    buffer: &wgpu::Buffer,
    items: &[(u32, T)],
) {
    let stride = SLOT_STRIDE as usize;
    let mut start = 0;
    while start < items.len() {
        let mut end = start + 1;
        while end < items.len() && items[end].0 == items[end - 1].0 + 1 {
            end += 1;
        }
        let mut bytes = vec![0u8; (end - start) * stride];
        for (i, (_, value)) in items[start..end].iter().enumerate() {
            let raw = bytemuck::bytes_of(value);
            bytes[i * stride..i * stride + raw.len()].copy_from_slice(raw);
        }
        queue.write_buffer(
            buffer,
            u64::from(items[start].0) * SLOT_STRIDE,
            bytemuck::cast_slice(&bytes),
        );
        start = end;
    }
}

/// Pipeline plein écran (triangle unique) sans profondeur.
pub(crate) fn fullscreen_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::BindGroupLayout,
    (shader, fs_entry): (&wgpu::ShaderModule, &str),
    target: wgpu::ColorTargetState,
) -> RenderPipeline {
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some(label),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_fullscreen"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some(fs_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(target)],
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
    fn uniform_sizes_match_wgsl() {
        assert_eq!(std::mem::size_of::<LightsUniform>(), 11776);
    }

    #[test]
    fn slots_do_not_overlap() {
        assert_eq!(gi_view_slot(0, 0), 1);
        assert_eq!(gi_view_slot(MAX_GI_PROBES - 1, 5), ENV_VIEW_BASE - 1);
        assert_eq!(
            point_shadow_slot(MAX_SHADOWED_POINT_LIGHTS - 1, 5),
            SHADOW_SLOTS - 1
        );
        assert_eq!(point_shadow_slot(0, 0), MAX_CASCADES as u32);
    }
}
