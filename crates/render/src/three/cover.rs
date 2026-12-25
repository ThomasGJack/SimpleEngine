//! Abri de la pluie et de la neige : une carte de profondeur vue de dessus, autour de la caméra.
//! Ce qui est sous un toit, un pont ou un porche reste sec, sans flaque ni neige, et aucune
//! goutte ne tombe dans les pièces. La carte n'est dessinée que s'il pleut, neige ou si le sol est
//! encore mouillé, et elle est gardée tant que rien n'y change.
//!
//! Les objets qui bougent, les personnages et les surfaces transparentes n'abritent pas.

use std::collections::HashSet;

use glam::{DVec3, Mat4, Vec3, Vec4};

use crate::GpuContext;
use crate::three::ModelInstance;
use crate::three::lights_gpu::DepthArray;
use crate::three::renderer::Frame3d;

/// Demi-côté de la carte (m).
const HALF: f32 = 64.0;
/// Pas de déplacement de la carte : elle ne change que quand la caméra passe une case.
const STEP: f64 = 16.0;
/// Hauteur couverte au-dessus et au-dessous de la caméra (m).
const ABOVE: f32 = 200.0;
const BELOW: f32 = 100.0;
/// Points par côté (12,5 cm).
const SIDE: u32 = 1024;

/// Carte et uniforme de l'abri.
pub(crate) struct CoverMap {
    map: DepthArray,
    uniform: wgpu::Buffer,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CoverUniform {
    area: [f32; 4],
    span: [f32; 4],
}

/// Place de la carte pour une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct CoverView {
    /// Centre de la carte, à hauteur de la caméra (repère de l'image).
    pub center: Vec3,
}

/// WGSL : fonction `open_sky`, carte et uniforme aux liaisons données.
pub(crate) fn source(group: u32, [map, data]: [u32; 2]) -> String {
    include_str!("cover.wgsl")
        .replace("@group(COVER)", &format!("@group({group})"))
        .replace("B_COVER_MAP", &map.to_string())
        .replace("B_COVER_DATA", &data.to_string())
}

impl CoverView {
    /// Demi-côté de la carte (m).
    pub(crate) const HALF: f32 = HALF;
    /// Taille d'un point de la carte (m).
    pub(crate) const TEXEL: f32 = 2.0 * HALF / SIDE as f32;

    /// Carte dont a besoin `frame`, s'il tombe quelque chose ou s'il reste de l'eau ou de la
    /// neige. `origin` : place de l'origine de l'image dans le monde.
    pub(crate) fn of(frame: &Frame3d<'_>, origin: DVec3) -> Option<Self> {
        let sky = frame.sky.as_ref()?;
        let wet = || {
            frame
                .clouds
                .is_some_and(|c| sky.living && c.wet.texels.iter().any(|t| t[0] > 0.002))
        };
        if sky.precipitation <= 0.0 && sky.snow_cover <= 0.0 && !wet() {
            return None;
        }
        let eye = frame.shared_camera().position.as_dvec3() + origin;
        let center = (eye / STEP).round() * STEP - origin;
        center.is_finite().then(|| Self {
            center: center.as_vec3(),
        })
    }

    /// Vue de dessus : X vers la droite, Z vers le bas de l'image, profondeur vers le sol.
    pub(crate) fn view_proj(self) -> Mat4 {
        let (c, range) = (self.center, ABOVE + BELOW);
        Mat4::from_cols(
            Vec4::new(1.0 / HALF, 0.0, 0.0, 0.0),
            Vec4::new(0.0, 0.0, -1.0 / range, 0.0),
            Vec4::new(0.0, -1.0 / HALF, 0.0, 0.0),
            Vec4::new(-c.x / HALF, c.z / HALF, (c.y + ABOVE) / range, 1.0),
        )
    }
}

impl CoverMap {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        Self {
            map: DepthArray::new(device, "se_render.cover", 1, 1),
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.cover_uniform"),
                size: std::mem::size_of::<CoverUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
        }
    }

    /// Envoie la place de la carte. Renvoie `true` si la texture vient d'être créée.
    pub(crate) fn prepare(&mut self, gpu: &GpuContext, view: Option<CoverView>) -> bool {
        let uniform = view.map_or(bytemuck::Zeroable::zeroed(), |v| CoverUniform {
            area: [v.center.x, v.center.z, HALF, 1.0],
            span: [v.center.y + ABOVE, ABOVE + BELOW, 0.0, 0.0],
        });
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let new = view.is_some() && self.map.size != SIDE;
        if new {
            self.map = DepthArray::new(&gpu.device, "se_render.cover", SIDE, 1);
        }
        new
    }

    /// Carte vue comme une texture simple, et uniforme.
    pub(crate) fn bindings(&self) -> (&wgpu::TextureView, &wgpu::Buffer) {
        let view = self.map.layer_views.first().unwrap_or(&self.map.view);
        (view, &self.uniform)
    }
}

/// Disposition de la carte et de son uniforme, dans un groupe à part.
pub(crate) fn layout(device: &wgpu::Device) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.cover_layout"),
        entries: &[
            entry(
                0,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Depth,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
            ),
            entry(
                1,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            ),
        ],
    })
}

/// Groupe de [`layout`].
pub(crate) fn group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    (map, uniform): (&wgpu::TextureView, &wgpu::Buffer),
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("se_render.cover_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(map),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: uniform.as_entire_binding(),
            },
        ],
    })
}

/// Objets de l'image qui bougent : une voiture qui passe ne sèche pas la route.
pub(crate) fn moving(frame: &Frame3d<'_>) -> HashSet<*const ModelInstance> {
    frame
        .movers
        .iter()
        .filter_map(|m| frame.instances.get(m.instance as usize))
        .map(std::ptr::from_ref)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_looks_straight_down() {
        let view = CoverView {
            center: Vec3::new(16.0, 32.0, -48.0),
        };
        let m = view.view_proj();
        // Un coin de la carte, tout en haut : même place que le calcul de `cover_at`.
        let corner = m.project_point3(view.center + Vec3::new(-HALF, ABOVE, -HALF));
        assert!(
            corner.distance(Vec3::new(-1.0, 1.0, 0.0)) < 1e-5,
            "{corner}"
        );
        let floor = m.project_point3(view.center + Vec3::new(HALF, -BELOW, HALF));
        assert!(floor.distance(Vec3::new(1.0, -1.0, 1.0)) < 1e-5, "{floor}");
    }
}
