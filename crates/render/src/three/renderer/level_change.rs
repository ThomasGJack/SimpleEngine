//! Changement de palier de la qualité automatique sans figer une image (phase 184).
//!
//! Un palier change la taille des cibles de l'image et des cartes d'ombre. Les recréer prend
//! plusieurs millisecondes, juste quand le temps manque : un fil les crée pendant que l'image garde
//! le palier d'avant, puis tout change d'un coup.

use super::parallel::BackgroundJob;
use super::*;
use crate::three::post::{TargetLayout, Targets};
use crate::three::raytrace::hybrid::Targets as RayTargets;

/// Images gardées avant de rendre des textures : la carte s'en sert encore.
const LAST_USE: u32 = 4;

/// Textures d'un palier : prêtes d'avance, ou qui ne servent plus.
#[derive(Default)]
pub(super) struct Spares {
    pub(super) targets: Option<Targets>,
    pub(super) sun: Option<DepthArray>,
    pub(super) points: Option<DepthArray>,
    /// Les deux tracés de rayons.
    rays: [Option<RayTargets>; 2],
}

impl Spares {
    fn is_empty(&self) -> bool {
        self.targets.is_none()
            && self.sun.is_none()
            && self.points.is_none()
            && self.rays.iter().all(Option::is_none)
    }

    fn textures(&self) -> Vec<&wgpu::Texture> {
        let shadows = self.sun.iter().chain(&self.points).map(DepthArray::texture);
        let mut all: Vec<_> = shadows.collect();
        all.extend(self.targets.iter().flat_map(Targets::textures));
        all.extend(self.rays.iter().flatten().flat_map(RayTargets::textures));
        all
    }

    /// La carte d'ombre `(taille, couches)`, prête ou créée.
    pub(super) fn depth(
        spare: &mut Option<DepthArray>,
        device: &wgpu::Device,
        label: &str,
        size: (u32, u32),
    ) -> DepthArray {
        (spare.take())
            .filter(|d| (d.size, d.layers) == size)
            .unwrap_or_else(|| DepthArray::new(device, label, size.0, size.1))
    }
}

/// Textures effacées par envoi : l'image en cours attend au plus la fin d'un envoi pour faire le sien.
const PER_SUBMIT: usize = 4;

/// Efface les textures neuves. Leur premier usage oblige le pilote à leur donner leur place et wgpu à
/// les remettre à zéro : autant de millisecondes d'envoi en moins pour l'image qui s'en sert.
fn first_use(device: &wgpu::Device, queue: &wgpu::Queue, textures: &[&wgpu::Texture]) {
    for some in textures.chunks(PER_SUBMIT) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("se_render.level_first_use"),
        });
        for texture in some {
            for (mip, layer) in (0..texture.mip_level_count())
                .flat_map(|m| (0..texture.depth_or_array_layers()).map(move |l| (m, l)))
            {
                clear(&mut encoder, texture, mip, layer);
            }
        }
        queue.submit([encoder.finish()]);
    }
}

fn clear(encoder: &mut wgpu::CommandEncoder, texture: &wgpu::Texture, mip: u32, layer: u32) {
    let view = &texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2),
        base_mip_level: mip,
        mip_level_count: Some(1),
        base_array_layer: layer,
        array_layer_count: Some(1),
        ..Default::default()
    });
    let depth = texture.format().has_depth_aspect();
    let color = [Some(wgpu::RenderPassColorAttachment {
        view,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    })];
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("se_render.level_first_use"),
        color_attachments: if depth { &[] } else { &color },
        depth_stencil_attachment: depth.then_some(wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}

/// Palier montré, et celui qui se prépare.
#[derive(Default)]
pub(super) struct LevelChange {
    shown: u8,
    next: Option<(u8, BackgroundJob<Spares>)>,
    pub(super) spares: Spares,
    /// Textures remplacées par cette image, puis celles qui attendent que la carte les lâche : les
    /// rendre prend aussi du temps, sur un autre fil donc.
    pub(super) retired: Spares,
    waiting: Vec<(u32, Spares)>,
}

impl LevelChange {
    fn clean(&mut self) {
        let old = std::mem::take(&mut self.retired);
        if !old.is_empty() {
            self.waiting.push((0, old));
        }
        for (age, _) in &mut self.waiting {
            *age += 1;
        }
        for (_, old) in self.waiting.extract_if(.., |(age, _)| *age > LAST_USE) {
            BackgroundJob::spawn(move || drop(old));
        }
    }
}

impl Renderer3d {
    /// Palier à appliquer à cette image quand le budget demande `wanted` ; `asked` : réglages sans
    /// aucun palier.
    pub(super) fn follow_level(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        asked: &PostSettings,
        wanted: u8,
        out_size: (u32, u32),
    ) -> u8 {
        self.level_change.spares = Spares::default();
        if let Some(rt) = self.rt.as_mut() {
            self.level_change.retired.rays = rt.hybrid.exchange([None, None]);
        }
        self.level_change.clean();
        if let Some((level, job)) = self.level_change.next.take() {
            if !job.is_finished() {
                self.level_change.next = Some((level, job));
                self.budget.hold();
                return self.level_change.shown;
            }
            // Un fil qui échoue ne laisse rien : l'image crée alors ses textures elle-même.
            self.level_change.spares = job.wait().unwrap_or_default();
            if let Some(rt) = self.rt.as_mut() {
                let rays = std::mem::take(&mut self.level_change.spares.rays);
                rt.hybrid.exchange(rays);
            }
            self.level_change.shown = level;
            self.budget.hold();
            return level;
        }
        let shown = self.level_change.shown;
        // Écran partagé, panneau : les cibles changent d'une vue à l'autre.
        if wanted == shown || self.split.1 > 1 || self.borrows_light || !self.post.has_targets() {
            self.level_change.shown = wanted;
            return wanted;
        }
        let mut settings = asked.clone();
        apply_level(&mut settings, wanted);
        if self.path_lit(frame, &settings) {
            settings.msaa = 1;
        }
        settings.msaa = self.post.msaa_for(settings.msaa);
        if frame.upscaling.is_active() && frame.upscaling.mode == UpscaleMode::Temporal {
            settings.anti_aliasing = AntiAliasing::Taa;
        }
        let layout = self.layout_of(gpu, frame, &settings, out_size);
        let rays = (self.rt.as_ref())
            .filter(|_| settings.ray_tracing.wants_hybrid())
            .map_or([None, None], |rt| {
                let rays = &settings.ray_tracing;
                (rt.hybrid).shapes(layout.size, rays.bounce_light, rays.reflections)
            });
        let layout = (!self.post.has_layout(layout)).then_some(layout);
        let shadows = settings.shadows;
        // Couches du soleil par cascade : deux avec les ombres par rayons.
        let per_cascade = self.sun_shadows.layers / self.sun_cascades.max(1);
        let sun = (shadows.resolution, shadows.cascades * per_cascade.max(1));
        let sun = (self.sun_shadows.size > 1
            && sun != (self.sun_shadows.size, self.sun_shadows.layers))
            .then_some(sun);
        let points = (shadows.point_resolution, self.point_shadows.layers);
        let points = (shadows.point_shadows
            && self.point_shadows.size > 1
            && points.0 != self.point_shadows.size)
            .then_some(points);
        let (device, queue) = (gpu.device.clone(), gpu.queue.clone());
        let display = self.post.display_format();
        let job = BackgroundJob::spawn(move || {
            let spares = Spares {
                targets: layout.map(|layout| Targets::new(&device, layout, display)),
                sun: sun.map(|(size, n)| DepthArray::new(&device, SUN_SHADOWS, size, n)),
                rays: rays.map(|shape| shape.map(|shape| shape.build(&device))),
                points: points.map(|(size, n)| DepthArray::new(&device, POINT_SHADOWS, size, n)),
            };
            first_use(&device, &queue, &spares.textures());
            spares
        });
        self.level_change.next = Some((wanted, job));
        self.budget.hold();
        shown
    }

    /// Phase 121 : une seule caméra à la fois (historique), sans MSAA (la TAA lisse les bords).
    pub(super) fn path_lit(&self, frame: &Frame3d<'_>, settings: &PostSettings) -> bool {
        settings.ray_tracing.wants_path_lighting()
            && self.rt.is_some()
            && frame.stereo.is_none()
            && self.split.1 <= 1
    }

    /// Cibles d'une image de `out_size` pixels à l'écran, avec ces réglages.
    pub(super) fn layout_of(
        &self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
        settings: &PostSettings,
        out_size: (u32, u32),
    ) -> TargetLayout {
        let scale = settings.render_scale;
        let most = gpu.max_texture_size();
        let side = |n: u32| ((n as f32 * scale).round() as u32).clamp(1, most);
        let size = (side(out_size.0), side(out_size.1));
        let fsr = frame.upscaling.is_active() && frame.upscaling.mode == UpscaleMode::Fsr1;
        // TAA à échelle réduite (sans FSR) = TAAU : historique et passes suivantes à la
        // taille de sortie.
        let temporal =
            settings.anti_aliasing == AntiAliasing::Taa && !fsr && size != out_size && scale < 1.0;
        TargetLayout {
            size,
            post_size: if temporal { out_size } else { size },
            msaa: settings.msaa,
            bloom_levels: settings.bloom.levels,
            half_res: settings.half_res_effects,
            motion: self.path_lit(frame, settings)
                || (settings.ray_tracing.wants_hybrid() && self.rt.is_some())
                || settings.anti_aliasing == AntiAliasing::Taa
                || settings.motion_blur.enabled
                || settings.camera.is_some_and(|c| c.motion_blur),
            pose: settings.camera.is_some_and(|c| c.motion_blur),
            lens: settings.camera.is_some_and(|c| c.depth_blur),
            zones: settings.camera.is_some_and(|c| c.shadow_lift > 0.0),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::OffscreenRenderer;
    use crate::three::post::Quality;

    /// Une baisse garde l'image d'avant tant que les textures se préparent, puis passe d'un coup.
    /// Avec `--nocapture` : temps du processeur de chaque image hors envoi, carte au repos.
    #[test]
    fn a_quality_step_prepares_its_textures_beside_the_image() {
        const SIZE: (u32, u32) = (640, 360);
        let mut r = match OffscreenRenderer::new(SIZE.0, SIZE.1) {
            Ok(r) => r,
            Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
                eprintln!("test GPU ignoré : {e}");
                return;
            }
            Err(e) => panic!("GPU requis (SE_REQUIRE_GPU=1) : {e}"),
        };
        let cube = r.load_model(&ModelData::cube(1.0, [1.0; 4])).unwrap();
        let instances = [ModelInstance::new(cube, Mat4::IDENTITY)];
        let camera = Camera3d::look_at(Vec3::new(2.0, 2.0, 4.0), Vec3::ZERO);
        let mut frame = Frame3d::new(camera, &instances);
        frame.post = PostSettings::preset(Quality::High);
        frame.post.budget.enabled = true;
        frame.post.budget.target_ms = 1e6;
        frame.continuous = true;
        frame.dt = 1e-3;
        let draw = |r: &mut OffscreenRenderer| {
            let poll = wgpu::PollType::wait_indefinitely();
            r.gpu().device.poll(poll).unwrap();
            r.draw_3d(&frame).unwrap();
            // L'envoi à part : un GPU logiciel y fait une partie du dessin.
            let p = r.renderer_3d().unwrap().profile();
            let submit = p.cpu_stages.iter().filter(|s| s.name.contains("submit"));
            let submit = submit.map(|s| s.ms).sum::<f32>();
            (p.cpu_ms - submit, submit)
        };
        for _ in 0..12 {
            draw(&mut r);
        }
        let shadows = r.renderer_3d().unwrap().sun_shadows.size;
        for level in [2_u8, 4, 6, 0] {
            r.renderer_3d().unwrap().budget = BudgetController::at(level);
            let before = r.renderer_3d().unwrap().level_change.shown;
            let first = draw(&mut r);
            let three = r.renderer_3d().unwrap();
            assert_eq!(three.level_change.shown, before, "le palier attend");
            let ready = |r: &mut OffscreenRenderer| {
                let next = &r.renderer_3d().unwrap().level_change.next;
                next.as_ref().is_some_and(|(_, job)| job.is_finished())
            };
            while !ready(&mut r) {
                std::thread::yield_now();
            }
            let change = draw(&mut r);
            let after = draw(&mut r);
            println!(
                "palier {level} (processeur, envoi) : {first:.2?} ms, puis {change:.2?} au passage, puis {after:.2?}"
            );
            let three = r.renderer_3d().unwrap();
            assert_eq!(three.level_change.shown, level);
            let spares = &three.level_change.spares;
            assert!(spares.targets.is_none() && spares.sun.is_none(), "servis");
            assert_eq!(r.gpu().health.report().validation_errors, 0);
        }
        assert_eq!(r.renderer_3d().unwrap().sun_shadows.size, shadows);
    }
}
