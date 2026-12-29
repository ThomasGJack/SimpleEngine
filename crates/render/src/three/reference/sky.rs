//! Ciel de la scène rangé dans une table (direction → luminance), lu par tous les rayons qui se
//! perdent : image de référence (phase 149) et reflets temps réel (phase 121).

use super::{bind, buffer_type, layout_entry, pipeline};
use crate::GpuContext;
use crate::three::pipelines::ComputePipeline;

/// Taille de la table (`SKY_WIDTH` et `SKY_HEIGHT` de `sky.wgsl`).
pub(crate) const SKY_SIZE: (u32, u32) = (1024, 512);

/// Lecture de la table (WGSL) ; le shader déclare `sky_table`.
pub(crate) const SKY_LOOKUP_WGSL: &str = include_str!("sky_lookup.wgsl");

pub(super) fn sky_source() -> String {
    format!(
        "{}\n{}\n{}",
        include_str!("../nature/common.wgsl"),
        // Sans les astres : la référence tire le soleil à part, et une étoile n'éclaire rien.
        "fn celestial(rd: vec3<f32>, sky: vec3<f32>, disk: f32) -> vec3<f32> { return sky; }",
        include_str!("sky.wgsl")
    )
}

/// Table du ciel et son calcul.
pub(crate) struct SkyTable {
    layout: wgpu::BindGroupLayout,
    bake: ComputePipeline,
    pub(crate) buffer: wgpu::Buffer,
    key: Option<u64>,
    /// Images depuis le dernier calcul.
    age: u32,
    /// Dernière image comptée.
    seen: u32,
}

impl SkyTable {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        use wgpu::BufferBindingType::{Storage, Uniform};
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.sky_table_layout"),
            entries: &[
                layout_entry(0, buffer_type(Uniform)),
                layout_entry(1, buffer_type(Storage { read_only: false })),
            ],
        });
        Self {
            bake: pipeline(
                device,
                "se_render.sky_table",
                &[&layout],
                sky_source(),
                "cs_sky",
            ),
            layout,
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.sky_table"),
                size: u64::from(SKY_SIZE.0 * SKY_SIZE.1) * 16,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
            key: None,
            age: 0,
            seen: 0,
        }
    }

    /// Recalcule la table si le ciel (`nature` : ses réglages, `key` : leur empreinte) a changé,
    /// au plus une fois toutes les `every` images (0 : tout de suite). `frame` : numéro de l'image, que
    /// plusieurs passes peuvent demander sans la compter deux fois.
    pub(crate) fn update(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (nature, key): (&wgpu::Buffer, u64),
        (frame, every): (u32, u32),
    ) {
        if self.seen != frame {
            self.seen = frame;
            self.age = self.age.saturating_add(1);
        }
        if self.key == Some(key) || (self.key.is_some() && self.age < every) {
            return;
        }
        self.key = Some(key);
        self.age = 0;
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.sky_table_group"),
            layout: &self.layout,
            entries: &[bind(0, nature), bind(1, &self.buffer)],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("se_render.sky_table"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.bake);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(SKY_SIZE.0.div_ceil(8), SKY_SIZE.1.div_ceil(8), 1);
    }
}
