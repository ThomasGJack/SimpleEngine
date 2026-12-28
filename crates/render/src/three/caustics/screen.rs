//! Caustiques du temps réel : moyenne dans le temps, lissage et ajout à l'image.

use glam::{Mat4, Vec3};

use super::MOST_WATERS;
use crate::GpuContext;
use crate::three::pipelines::{ComputePipeline, Later, RenderPipeline};
use crate::three::post::HDR_FORMAT;

/// Part de l'image courante, au plus, dès qu'une précédente existe.
const NEWEST: f32 = 0.35;
/// Images d'une moyenne, au plus, quand rien ne bouge.
const LONGEST: u32 = 64;
/// Au-delà, le grain a disparu : le lissage effacerait seulement les détails.
const SHARP: u32 = 32;
/// Tour (rad) et changement de couleur du soleil permis le temps d'une moyenne : la moitié de son
/// disque, 2 %. L'heure du jour avance ainsi sans l'interrompre.
const SUN_TURN: f32 = 0.004_6;
const SUN_CHANGE: f32 = 0.02;
/// Le soleil n'avance qu'à chaque tick : son allure est lissée sur ce nombre d'images.
const SUN_PACE: f32 = 16.0;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ScreenRaw {
    inv_view_proj: [[f32; 4]; 4],
    prev_view_proj: [[f32; 4]; 4],
    camera: [f32; 4],
    prev_camera: [f32; 4],
    size: [u32; 4],
    pools: [[f32; 4]; 2 * MOST_WATERS],
}

struct Pipelines {
    layout: wgpu::BindGroupLayout,
    gather: ComputePipeline,
    blur: [ComputePipeline; 3],
}

struct Targets {
    size: (u32, u32),
    /// Trois entiers par pixel, remplis par `cs_photons`.
    photons: wgpu::Buffer,
    /// Moyennes de l'image précédente et de celle-ci, puis deux étapes du lissage.
    views: [wgpu::TextureView; 4],
}

/// Une image à éclairer.
pub(crate) struct ScreenInput<'a> {
    pub depth: &'a wgpu::TextureView,
    pub view_proj: Mat4,
    pub eye: Vec3,
    /// Unités entières par unité de lumière.
    pub units: f32,
    /// Change avec les objets, les lampes et l'eau ; pas avec la caméra ni le soleil.
    pub key: u64,
    /// Sens et couleur du soleil.
    pub sun: (Vec3, Vec3),
    /// Part de l'image courante dans la moyenne, au moins (0 : rien ne bouge).
    pub floor: f32,
    /// Image isolée ou coupure.
    pub reset: bool,
    /// Étendues d'eau et lissage de leur fond (`Screen.pools`).
    pub pools: [[f32; 4]; 2 * MOST_WATERS],
}

pub(crate) struct CausticScreen {
    device: wgpu::Device,
    pipelines: Later<Pipelines>,
    add_layout: wgpu::BindGroupLayout,
    /// Ajout à l'image, par nombre d'échantillons.
    add: Vec<(u32, Later<RenderPipeline>)>,
    uniform: wgpu::Buffer,
    targets: Option<Targets>,
    current: usize,
    past: Option<(Mat4, Vec3)>,
    key: u64,
    /// Soleil de l'image précédente, et part de l'image courante que son allure demande.
    sun: (Vec3, Vec3),
    pace: f32,
    /// Images de la moyenne en cours.
    frames: u32,
}

#[cfg(test)]
pub(crate) fn screen_source_compute() -> String {
    part_of(false)
}

#[cfg(test)]
pub(crate) fn screen_source_add() -> String {
    part_of(true)
}

/// `screen.wgsl` sans la partie de l'autre passe : elles se partagent les mêmes liaisons.
fn part_of(add: bool) -> String {
    let source = include_str!("screen.wgsl");
    let at = source.find("@group(0) @binding(0) var shown").unwrap_or(0);
    let (compute, draw) = source.split_at(at);
    (if add { draw } else { compute }).to_owned()
}

fn entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}

const TEXTURE: wgpu::BindingType = wgpu::BindingType::Texture {
    sample_type: wgpu::TextureSampleType::Float { filterable: false },
    view_dimension: wgpu::TextureViewDimension::D2,
    multisampled: false,
};

fn pipelines(device: &wgpu::Device) -> Pipelines {
    let buffer = |ty| wgpu::BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    let compute = wgpu::ShaderStages::COMPUTE;
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("se_render.caustics_screen"),
        entries: &[
            entry(0, compute, buffer(wgpu::BufferBindingType::Uniform)),
            entry(
                1,
                compute,
                buffer(wgpu::BufferBindingType::Storage { read_only: true }),
            ),
            entry(2, compute, TEXTURE),
            entry(3, compute, TEXTURE),
            entry(
                4,
                compute,
                wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format: wgpu::TextureFormat::Rgba16Float,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
            ),
        ],
    });
    let compute_module = module(device, "se_render.caustics_screen", false);
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("se_render.caustics_screen"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let make = |entry_point: &str, constants: &[(&str, f64)]| {
        crate::three::pipelines::compute(
            device,
            &wgpu::ComputePipelineDescriptor {
                label: Some("se_render.caustics_screen"),
                layout: Some(&pipeline_layout),
                module: &compute_module,
                entry_point: Some(entry_point),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants,
                    ..Default::default()
                },
                cache: None,
            },
        )
    };
    let gather = make("cs_gather", &[]);
    let blur = [1.0, 2.0, 0.0].map(|step| make("cs_blur", &[("STEP", step)]));
    Pipelines {
        layout,
        gather,
        blur,
    }
}

fn module(device: &wgpu::Device, label: &str, add: bool) -> wgpu::ShaderModule {
    device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(part_of(add).into()),
    })
}

impl CausticScreen {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let own = device.clone();
        Self {
            device: device.clone(),
            pipelines: Later::new(move || pipelines(&own)),
            add_layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("se_render.caustics_add"),
                entries: &[entry(0, wgpu::ShaderStages::FRAGMENT, TEXTURE)],
            }),
            add: Vec::new(),
            uniform: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.caustics_screen"),
                size: std::mem::size_of::<ScreenRaw>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            targets: None,
            current: 0,
            past: None,
            key: 0,
            sun: (Vec3::ZERO, Vec3::ZERO),
            pace: 0.0,
            frames: 0,
        }
    }

    /// Tout est compilé pour une image à `msaa` échantillons.
    pub(crate) fn ready(&self, msaa: u32) -> bool {
        self.pipelines.ready() && self.add.iter().any(|(n, p)| *n == msaa && p.ready())
    }

    /// Ajoute à `jobs` ce qui manque pour une image à `msaa` échantillons.
    pub(crate) fn plan(&mut self, msaa: u32, jobs: &mut Vec<crate::three::pipelines::Job>) {
        self.pipelines.plan(jobs);
        add_slot(&mut self.add, &self.device, &self.add_layout, msaa).plan(jobs);
    }

    /// Aucune caustique à cette image : la moyenne repart de zéro et la mémoire est rendue.
    pub(crate) fn rest(&mut self) {
        self.targets = None;
        self.past = None;
        self.frames = 0;
    }

    /// Photons par pixel de l'image, à zéro.
    pub(crate) fn photons(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        size: (u32, u32),
    ) -> wgpu::Buffer {
        if let Some(t) = self.targets.as_ref().filter(|t| t.size == size) {
            encoder.clear_buffer(&t.photons, 0, None);
            return t.photons.clone();
        }
        let view = |label| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0.max(1),
                        height: size.1.max(1),
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING
                        | wgpu::TextureUsages::STORAGE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let photons = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.caustics_photons"),
            size: u64::from(size.0.max(1)) * u64::from(size.1.max(1)) * 12,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.past = None;
        self.frames = 0;
        self.targets = Some(Targets {
            size,
            photons: photons.clone(),
            views: [
                view("se_render.caustics_past"),
                view("se_render.caustics_now"),
                view("se_render.caustics_smooth_a"),
                view("se_render.caustics_smooth_b"),
            ],
        });
        photons
    }

    /// Moyenne, lissage, puis ajout à `target`.
    pub(crate) fn show(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        input: &ScreenInput<'_>,
        (target, msaa): (wgpu::RenderPassColorAttachment<'_>, u32),
    ) {
        let device = &gpu.device;
        let Some(t) = self.targets.as_ref() else {
            return;
        };
        if input.reset {
            self.past = None;
        }
        let step = sun_step(self.sun, input.sun);
        self.sun = input.sun;
        if input.key != self.key || self.past.is_none() || step > NEWEST {
            self.key = input.key;
            self.frames = 0;
            self.pace = 0.0;
        } else {
            self.pace += (step - self.pace) / SUN_PACE;
        }
        self.frames = (self.frames + 1).min(LONGEST);
        // Un objet qui bouge change la clé à chaque image : la moyenne reste alors courte, sans
        // repartir de zéro.
        let mut blend = 1.0 / self.frames as f32;
        if self.past.is_some() {
            blend = blend.min(NEWEST).max(input.floor).max(self.pace);
        }
        let (past_view, past_eye) = self.past.unwrap_or((input.view_proj, input.eye));
        let raw = ScreenRaw {
            inv_view_proj: input.view_proj.inverse().to_cols_array_2d(),
            prev_view_proj: past_view.to_cols_array_2d(),
            camera: input.eye.extend(blend).to_array(),
            prev_camera: past_eye
                .extend(f32::from(u8::from(self.past.is_some())))
                .to_array(),
            size: [t.size.0, t.size.1, input.units.to_bits(), 0],
            pools: input.pools,
        };
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&raw));
        self.past = Some((input.view_proj, input.eye));
        let (before, now) = (self.current, 1 - self.current);
        self.current = now;
        let p = self.pipelines.get();
        let [w, h] = [t.size.0.div_ceil(8), t.size.1.div_ceil(8)];
        let view = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let mut run = |pipeline: &ComputePipeline, from: usize, to: usize| {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.caustics_screen"),
                layout: &p.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: t.photons.as_entire_binding(),
                    },
                    view(2, input.depth),
                    view(3, &t.views[from]),
                    view(4, &t.views[to]),
                ],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("se_render.caustics_screen"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w, h, 1);
        };
        run(&p.gather, before, now);
        let mut shown = now;
        // Une part `b` à chaque image vaut une moyenne de `2 / b` images.
        if input.floor > 0.0 || self.frames < SHARP || self.pace * SHARP as f32 > 2.0 {
            run(&p.blur[0], now, 2);
            run(&p.blur[1], 2, 3);
            shown = 3;
            if input.pools.iter().step_by(2).any(|row| row[3] > 0.0) {
                run(&p.blur[2], 3, 2);
                shown = 2;
            }
        }
        let add = add_slot(&mut self.add, &self.device, &self.add_layout, msaa).get();
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("se_render.caustics_add"),
            layout: &self.add_layout,
            entries: &[view(0, &t.views[shown])],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.caustics_add"),
            color_attachments: &[Some(target)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(add);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Part de l'image courante qui garde la moyenne assez près d'un soleil passé de l'un à l'autre.
fn sun_step((dir, color): (Vec3, Vec3), (new_dir, new_color): (Vec3, Vec3)) -> f32 {
    let change = color.distance(new_color) / color.max_element().max(1e-6);
    (dir.distance(new_dir) / SUN_TURN).max(change / SUN_CHANGE)
}

/// L'ajout à `msaa` échantillons, prévu la première fois.
fn add_slot<'a>(
    slots: &'a mut Vec<(u32, Later<RenderPipeline>)>,
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    msaa: u32,
) -> &'a Later<RenderPipeline> {
    let at = slots.iter().position(|(n, _)| *n == msaa);
    let at = at.unwrap_or_else(|| {
        let (own, layout) = (device.clone(), layout.clone());
        slots.push((msaa, Later::new(move || add_pipeline(&own, &layout, msaa))));
        slots.len() - 1
    });
    &slots[at].1
}

fn add_pipeline(
    device: &wgpu::Device,
    add_layout: &wgpu::BindGroupLayout,
    msaa: u32,
) -> RenderPipeline {
    let module = module(device, "se_render.caustics_add", true);
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("se_render.caustics_add"),
        bind_group_layouts: &[Some(add_layout)],
        immediate_size: 0,
    });
    let one = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    crate::three::pipelines::render(
        device,
        &wgpu::RenderPipelineDescriptor {
            label: Some("se_render.caustics_add"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_add"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState {
                count: msaa,
                ..Default::default()
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_add"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: HDR_FORMAT,
                    blend: Some(wgpu::BlendState {
                        color: one,
                        alpha: one,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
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
    fn the_hour_passes_without_restarting_the_average() {
        // Une journée de 24 minutes, à 20 ticks par seconde ; puis un saut d'une heure.
        let turn = std::f32::consts::TAU / 1440.0 / 20.0;
        let at = |a: f32| (Vec3::new(a.cos(), -a.sin(), 0.0), Vec3::ONE);
        let slow = sun_step(at(1.0), at(1.0 + turn));
        assert!(slow < NEWEST && slow / 3.0 * SHARP as f32 <= 2.0, "{slow}");
        assert!(sun_step(at(1.0), at(1.0 + std::f32::consts::TAU / 24.0)) > 1.0);
        assert_eq!(sun_step(at(1.0), at(1.0)), 0.0);
    }

    #[test]
    fn uniform_has_the_wgsl_size() {
        assert_eq!(std::mem::size_of::<ScreenRaw>(), 2 * 64 + 11 * 16);
        assert!(part_of(true).contains("fs_add") && !part_of(false).contains("fs_add"));
    }
}
