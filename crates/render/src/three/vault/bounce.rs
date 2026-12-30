//! Phase 159 — rebonds : quelques rayons par image traversent les nuages de goutte en goutte, et
//! corrigent peu à peu la lumière que la Voûte leur donne (`bounce.wgsl`).
//!
//! La mesure est rangée par direction, vue depuis une ancre qui suit le vent. Tourner la tête ne
//! la perd pas ; avancer la redresse de temps en temps.

use glam::Vec3;

use super::{Before, COLOR, JUMP, Mirror, SkyGroups, full_screen, module, pass, source, target};
use crate::GpuContext;
use crate::three::pipelines::{Job, Later, RenderPipeline};

/// Points par côté de la carte des directions : 1,6° chacun.
const SIDE: u32 = 128;
const SUMS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;
/// Trajets en cours, repris à l'image suivante.
const PATHS: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
/// Rayons retenus par point : environ une minute de mesure en « moyen ».
const WINDOW: f32 = 1024.0;
/// Lectures du nuage par point mesuré et par image : un trajet entier en demande environ 300.
const BUDGET: f32 = 48.0;
/// Distance (m) entre la caméra et l'ancre au-delà de laquelle la carte est redressée.
const DRIFT: f32 = 60.0;
/// Rotation du soleil (radians) qui efface la moitié de la mesure.
const SUN_TURN: f32 = 0.05;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BounceUniform {
    moved: [f32; 4],
    count: [f32; 4],
    show: [f32; 4],
}

/// Pipelines de la mesure et du rapport.
pub(super) struct BouncePipelines {
    layout: wgpu::BindGroupLayout,
    /// La mesure, puis le rapport. Compilés à côté du jeu : l'image s'en passe en attendant.
    both: Later<[RenderPipeline; 2]>,
}

impl BouncePipelines {
    pub(super) fn new(
        device: &wgpu::Device,
        [nature, clouds, vault]: [&wgpu::BindGroupLayout; 3],
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("se_render.vault_bounce_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                super::texture_entry(1, false),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let own = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("se_render.vault_bounce"),
            bind_group_layouts: &[Some(nature), Some(clouds), Some(vault), Some(&layout)],
            immediate_size: 0,
        });
        let device = device.clone();
        let both = Later::new(move || {
            let shader = module(
                &device,
                "se_render.vault_bounce",
                source(
                    true,
                    concat!(
                        include_str!("../clouds/paths.wgsl"),
                        "\n",
                        include_str!("../half.wgsl"),
                        "\n",
                        include_str!("bounce.wgsl")
                    ),
                ),
            );
            [("fs_bounce", &[SUMS, PATHS][..]), ("fs_ratio", &[COLOR])]
                .map(|(entry, formats)| full_screen(&device, &own, (&shader, entry), formats))
        });
        Self { layout, both }
    }

    pub(super) fn ready(&self) -> bool {
        self.both.ready()
    }

    /// Les compile tout de suite.
    pub(super) fn finish(&self) {
        self.both.get();
    }

    /// Ce qu'il reste à compiler.
    pub(super) fn jobs(&self) -> Vec<Job> {
        let mut jobs = Vec::new();
        self.both.plan(&mut jobs);
        jobs
    }
}

/// Mesure d'un point de vue.
pub(super) struct Bounces {
    uniform: wgpu::Buffer,
    sums: [wgpu::TextureView; 2],
    paths: [wgpu::TextureView; 2],
    /// Groupes qui lisent chaque carte cumulée et ses trajets en cours.
    groups: [wgpu::BindGroup; 2],
    /// Rapport à appliquer, lu par la Voûte.
    pub(super) ratio: wgpu::TextureView,
    current: usize,
    count: u32,
    /// Ancre vue de l'œil, dans le repère des nuages.
    pub(super) anchor: Vec3,
    before: Option<Before>,
    moved: Option<Vec3>,
    keep: f32,
}

impl Bounces {
    pub(super) fn new(device: &wgpu::Device, pipelines: &BouncePipelines) -> Self {
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("se_render.vault_bounce"),
            size: std::mem::size_of::<BounceUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sums =
            [(); 2].map(|()| target(device, "se_render.vault_bounce_sums", (SIDE, SIDE), SUMS));
        let paths =
            [(); 2].map(|()| target(device, "se_render.vault_bounce_paths", (SIDE, SIDE), PATHS));
        let groups = [0, 1].map(|k: usize| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.vault_bounce"),
                layout: &pipelines.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&sums[k]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&paths[k]),
                    },
                ],
            })
        });
        Self {
            uniform,
            sums,
            paths,
            groups,
            ratio: target(device, "se_render.vault_bounced", (SIDE, SIDE), COLOR),
            current: 0,
            count: 0,
            anchor: Vec3::ZERO,
            before: None,
            moved: None,
            keep: 0.0,
        }
    }

    /// Suit la caméra et le vent jusqu'à l'image `now`.
    pub(super) fn follow(&mut self, now: Before, sky: &crate::Sky) {
        (self.moved, self.keep) = (None, 0.0);
        if let Some(before) = self.before.replace(now) {
            let step = before.path(&now, sky, true);
            if step.is_finite() && f64::from(step.length()) < JUMP {
                self.anchor -= step;
                let turn = before.to_sun.angle_between(now.to_sun);
                self.keep = 0.5f32.powf(turn / SUN_TURN);
            }
        }
        if self.keep <= 0.0 {
            self.anchor = Vec3::ZERO;
        } else if self.anchor.length() > DRIFT {
            // La nouvelle ancre est l'œil : vue de l'ancienne, elle est à l'opposé.
            self.moved = Some(-self.anchor);
            self.anchor = Vec3::ZERO;
        }
    }

    /// Tire les rayons de l'image et met le rapport à jour. `vault` : groupe de la Voûte, sans la
    /// carte des rapports. `effort` : carrés de la
    /// carte mesurés à cette image, sur 16 ; au-delà de 16, les trajets avancent d'autant plus.
    pub(super) fn measure(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (pipelines, shared, vault): (&BouncePipelines, SkyGroups<'_>, &wgpu::BindGroup),
        (effort, mirror): (u32, Mirror),
    ) {
        let uniform = BounceUniform {
            moved: self.moved.map_or([0.0; 4], |m| m.extend(1.0).to_array()),
            count: [self.keep, WINDOW, effort.min(16) as f32, self.count as f32],
            show: [
                match mirror {
                    Mirror::None | Mirror::Around => 0.0,
                    Mirror::Still => 1.0,
                    Mirror::Rough => 2.0,
                },
                BUDGET * effort.max(16) as f32 / 16.0,
                0.0,
                0.0,
            ],
        };
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        // Le numéro d'image passe par un nombre à virgule : il reste exact jusqu'à 2^24.
        self.count = (self.count + 1) % (1 << 24);
        let [measure, ratio] = pipelines.both.get();
        let old = self.current;
        self.current = 1 - old;
        let draw = |mut pass: wgpu::RenderPass<'_>, pipeline: &RenderPipeline, own| {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, shared.nature, &[]);
            pass.set_bind_group(1, shared.clouds, &[]);
            pass.set_bind_group(2, vault, &[]);
            pass.set_bind_group(3, own, &[]);
            pass.draw(0..3, 0..1);
        };
        let new = pass(
            encoder,
            "se_render.vault_bounce",
            [&self.sums[self.current], &self.paths[self.current]],
        );
        draw(new, measure, &self.groups[old]);
        let shown = pass(encoder, "se_render.vault_bounced", [&self.ratio]);
        draw(shown, ratio, &self.groups[self.current]);
    }
}
