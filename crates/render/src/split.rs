//! Écran partagé (phase 131) : plusieurs vues d'une même scène dans une image.
//!
//! Chaque vue est rendue dans sa propre texture, puis posée à sa place dans l'image. Une vue
//! part au GPU dans son propre lot de commandes : les tampons du moteur (caméra, instances)
//! sont réécrits entre deux vues. Un trait noir de [`SPLIT_GAP`] pixels sépare les vues.

use crate::{Frame3d, GpuContext, RenderError, Renderer3d, SpriteRenderer};

/// Largeur du trait noir entre deux vues, en pixels.
pub const SPLIT_GAP: u32 = 2;

/// Nombre maximal de vues dans une image.
pub const MAX_SPLIT_VIEWS: usize = 8;

/// Rectangle d'une vue en part de l'image (0 à 1), depuis le coin haut gauche.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViewRect {
    /// Bord gauche.
    pub x: f32,
    /// Bord haut.
    pub y: f32,
    /// Largeur.
    pub width: f32,
    /// Hauteur.
    pub height: f32,
}

impl ViewRect {
    /// Toute l'image.
    pub const FULL: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    /// Rectangle (gauche, haut, largeur, hauteur), ramené dans l'image.
    #[must_use]
    pub fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        let unit = |v: f32| {
            if v.is_finite() {
                v.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let (x, y) = (unit(x), unit(y));
        Self {
            x,
            y,
            width: unit(width).min(1.0 - x),
            height: unit(height).min(1.0 - y),
        }
    }

    /// Pixels (gauche, haut, largeur, hauteur) dans une image de taille `size`. Les bords
    /// intérieurs laissent la place du trait entre les vues.
    #[must_use]
    pub fn pixels(&self, size: (u32, u32)) -> (u32, u32, u32, u32) {
        let span = |start: f32, length: f32, total: u32| {
            let edge = |v: f32| (v * total as f32).round().clamp(0.0, total as f32) as u32;
            let (mut lo, mut hi) = (edge(start), edge(start + length));
            if lo > 0 {
                lo += SPLIT_GAP / 2;
            }
            if hi < total {
                hi = hi.saturating_sub(SPLIT_GAP / 2);
            }
            let lo = lo.min(total.saturating_sub(1));
            (lo, hi.saturating_sub(lo).max(1).min(total.max(1) - lo))
        };
        let (x, width) = span(self.x, self.width, size.0);
        let (y, height) = span(self.y, self.height, size.1);
        (x, y, width, height)
    }

    /// Place de `count` vues : plein écran, moitiés gauche / droite, puis grille (la dernière
    /// ligne incomplète est étirée sur toute la largeur).
    #[must_use]
    pub fn layout(count: usize) -> Vec<Self> {
        let count = count.clamp(1, MAX_SPLIT_VIEWS);
        let columns = if count == 1 {
            1
        } else if count <= 4 {
            2
        } else {
            3
        };
        let rows = count.div_ceil(columns);
        (0..count)
            .map(|i| {
                let (row, column) = (i / columns, i % columns);
                let in_row = (count - row * columns).min(columns);
                let (w, h) = (1.0 / in_row as f32, 1.0 / rows as f32);
                Self::new(column as f32 * w, row as f32 * h, w, h)
            })
            .collect()
    }
}

/// Ce que reçoit le dessin d'une vue ([`SplitDraw`]).
pub struct SplitView<'a> {
    /// Indice de la vue.
    pub index: usize,
    /// Contexte GPU.
    pub gpu: &'a GpuContext,
    /// Moteur de sprites.
    pub sprites: &'a mut SpriteRenderer,
    /// Moteur 3D, s'il a déjà été créé.
    pub three: Option<&'a mut Renderer3d>,
    /// Encodeur de cette vue.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Texture de la vue.
    pub target: &'a wgpu::TextureView,
    /// Taille de la vue en pixels.
    pub size: (u32, u32),
}

/// Dessin d'une vue d'écran partagé, appelé une fois par vue.
pub type SplitDraw<'a> = dyn FnMut(SplitView<'_>) -> Result<(), RenderError> + 'a;

/// Dessine l'image 3D de la vue (rien s'il en manque une).
pub(crate) fn draw_frame(view: SplitView<'_>, frames: &[Frame3d<'_>]) -> Result<(), RenderError> {
    match (view.three, frames.get(view.index)) {
        (Some(three), Some(frame)) => {
            three.draw(view.gpu, view.encoder, view.target, view.size, frame)
        }
        _ => Ok(()),
    }
}

struct SplitTarget {
    size: (u32, u32),
    view: wgpu::TextureView,
    group: wgpu::BindGroup,
}

/// Textures des vues et pose dans l'image finale.
pub(crate) struct SplitScreen {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
    format: wgpu::TextureFormat,
    targets: Vec<SplitTarget>,
}

impl SplitScreen {
    pub fn new(gpu: &GpuContext, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let module = device.create_shader_module(wgpu::include_wgsl!("split.wgsl"));
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.split_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.split_pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("se_render.split"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(format.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout,
            pipeline,
            format,
            targets: Vec::new(),
        }
    }

    fn ensure_target(&mut self, gpu: &GpuContext, index: usize, size: (u32, u32)) {
        if self.targets.get(index).is_some_and(|t| t.size == size) {
            return;
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.split_view"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.split_group"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let target = SplitTarget { size, view, group };
        match self.targets.get_mut(index) {
            Some(t) => *t = target,
            None => self.targets.push(target),
        }
    }

    /// Dessine chaque vue avec `draw` (soumise aussitôt), puis enregistre dans `encoder` leur
    /// pose dans `target`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gpu: &GpuContext,
        sprites: &mut SpriteRenderer,
        mut three: Option<&mut Renderer3d>,
        encoder: &mut wgpu::CommandEncoder,
        (target, size): (&wgpu::TextureView, (u32, u32)),
        rects: &[ViewRect],
        draw: &mut SplitDraw<'_>,
    ) -> Result<(), RenderError> {
        let rects = &rects[..rects.len().min(MAX_SPLIT_VIEWS)];
        self.targets.truncate(rects.len());
        let places: Vec<_> = rects.iter().map(|r| r.pixels(size)).collect();
        for (index, &(_, _, width, height)) in places.iter().enumerate() {
            self.ensure_target(gpu, index, (width, height));
            let mut view_encoder =
                gpu.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("se_render.split_view_encoder"),
                    });
            if let Some(three) = three.as_deref_mut() {
                three.select_view(index, rects.len());
            }
            let drawn = draw(SplitView {
                index,
                gpu,
                sprites: &mut *sprites,
                three: three.as_deref_mut(),
                encoder: &mut view_encoder,
                target: &self.targets[index].view,
                size: (width, height),
            });
            if let Err(e) = drawn {
                if let Some(three) = three {
                    three.select_view(0, 1);
                }
                return Err(e);
            }
            gpu.queue.submit([view_encoder.finish()]);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.split_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        for (t, &(x, y, width, height)) in self.targets.iter().zip(&places) {
            pass.set_viewport(x as f32, y as f32, width as f32, height as f32, 0.0, 1.0);
            pass.set_bind_group(0, &t.group, &[]);
            pass.draw(0..3, 0..1);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_cover_the_image_without_overlap() {
        for count in 1..=MAX_SPLIT_VIEWS {
            let rects = ViewRect::layout(count);
            assert_eq!(rects.len(), count);
            let area: f32 = rects.iter().map(|r| r.width * r.height).sum();
            assert!((area - 1.0).abs() < 1e-4, "{count} vues : {area}");
            // Aucun pixel dans deux vues.
            let size = (97, 61);
            let mut hits = vec![0_u8; 97 * 61];
            for r in &rects {
                let (x, y, w, h) = r.pixels(size);
                assert!(x + w <= size.0 && y + h <= size.1);
                for row in y..y + h {
                    for column in x..x + w {
                        hits[(row * size.0 + column) as usize] += 1;
                    }
                }
            }
            assert!(hits.iter().all(|&n| n <= 1), "{count} vues se chevauchent");
        }
        assert_eq!(ViewRect::layout(1), [ViewRect::FULL]);
        assert_eq!(ViewRect::FULL.pixels((640, 480)), (0, 0, 640, 480));
        assert_eq!(
            ViewRect::layout(2)[1].pixels((640, 480)),
            (321, 0, 319, 480)
        );
    }

    #[test]
    fn bad_rects_stay_inside() {
        let r = ViewRect::new(0.8, f32::NAN, 2.0, 0.5);
        let (x, y, w, h) = r.pixels((100, 100));
        assert!(x + w <= 100 && y + h <= 100 && w >= 1 && h >= 1);
        let tiny = ViewRect::new(1.0, 1.0, 0.0, 0.0).pixels((1, 1));
        assert_eq!(tiny, (0, 0, 1, 1));
    }
}
