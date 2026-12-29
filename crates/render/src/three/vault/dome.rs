//! Nuages que reflètent les liquides versés. Une goutte ou une flaque bombée renvoie le ciel de
//! tous les côtés : ses nuages sont rangés par direction, et refaits par bandes.

use super::*;

/// Côté de l'image : un pixel couvre environ un demi-degré, dix fois moins que le plus petit
/// motif des nuages du ciel simple.
const SIDE: u32 = 512;
/// Bandes de l'image, dont une est refaite à chaque image de jeu.
const BANDS: u32 = 32;
/// Temps (s) sans liquide à l'écran au-delà duquel tout est refait.
const FORGOTTEN: f32 = 1.0;
/// Changement de la couverture nuageuse au-delà duquel tout est refait.
const COVER: f32 = 0.05;

/// Ce que montrent les nuages rangés.
#[derive(Debug, Clone, Copy)]
struct Seen {
    before: Before,
    cover: f32,
    living: bool,
    flashing: bool,
}

/// Nuages rangés par direction, pour un point de vue.
pub(super) struct Dome {
    pub(super) uniform: wgpu::Buffer,
    pub(super) layer: wgpu::TextureView,
    group: wgpu::BindGroup,
    seen: Option<Seen>,
    band: u32,
}

impl Dome {
    pub(super) fn new(vault: &Vault, device: &wgpu::Device) -> Self {
        let uniform = uniform_buffer(device);
        let [r, m] = &vault.air;
        let empty = &vault.dummy;
        let group = bind(
            device,
            &vault.layout,
            (&uniform, &vault.sampler),
            [r, m, empty, empty, empty],
            empty,
        );
        Self {
            uniform,
            layer: target(device, "se_render.vault_dome", (SIDE, SIDE), COLOR),
            group,
            seen: None,
            band: 0,
        }
    }

    /// Rangées à refaire pour cette image, et leur nombre.
    fn due(&mut self, input: &VaultInput<'_>) -> (u32, u32) {
        let now = Seen {
            before: Before::new(input, true),
            cover: input.sky.cloud_cover,
            living: input.clouds.is_some(),
            flashing: flashes(input),
        };
        let follows = self.seen.replace(now).is_some_and(|old| old.follows(&now));
        if !follows {
            self.band = 0;
            return (0, SIDE);
        }
        let rows = SIDE / BANDS;
        let top = self.band * rows;
        self.band = (self.band + 1) % BANDS;
        (top, rows)
    }

    /// Refait les nuages de cette image. L'uniforme du ciel et celui des nuages sont prêts.
    pub(super) fn follow(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (pipeline, shared): (&RenderPipeline, SkyGroups<'_>),
        input: &VaultInput<'_>,
    ) {
        let (top, rows) = self.due(input);
        let side = SIDE as f32;
        let uniform = VaultUniform {
            sizes: [side; 4],
            eye: Before::new(input, true).eye.extend(3.0).to_array(),
            ..bytemuck::Zeroable::zeroed()
        };
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("se_render.vault_dome"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.layer,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_scissor_rect(0, top, SIDE, rows);
        shared.draw(pass, pipeline, &self.group);
    }
}

impl Seen {
    /// Vrai si les bandes déjà faites valent encore pour `now`.
    fn follows(&self, now: &Self) -> bool {
        let time = now.before.time - self.before.time;
        // Un éclair dure moins longtemps que le tour des bandes.
        !self.flashing
            && !now.flashing
            && (0.0..FORGOTTEN).contains(&time)
            && self.living == now.living
            && (now.cover - self.cover).abs() < COVER
            && (now.before.world_eye - self.before.world_eye).length() < ROUGH_PATH
            && self.before.to_sun.dot(now.before.to_sun) > 0.999_9
    }
}
