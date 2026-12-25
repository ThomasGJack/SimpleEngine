//! Caméras montrées dans les panneaux de la scène : écran de recul, rétroviseur, surveillance.

use super::*;

/// Réglages d'une petite caméra : l'éclairage de l'image principale, sans ce qui s'accumule
/// d'une image à l'autre ni ce qui coûte plus que l'écran ne peut montrer.
fn feed_settings(post: &PostSettings) -> PostSettings {
    let mut post = post.clone();
    // Le MSAA garde sa valeur : en changer ferait compiler d'autres pipelines en pleine partie.
    post.anti_aliasing = AntiAliasing::Fxaa;
    post.render_scale = 1.0;
    post.motion_blur.enabled = false;
    post.depth_of_field.enabled = false;
    post.ssr.enabled = false;
    post.ray_tracing = crate::three::RayTracingSettings::default();
    post
}

impl Renderer3d {
    /// Redessine les caméras des panneaux de `frame` dont l'image est trop vieille. Chacune part
    /// au GPU dans son propre lot : les tampons du moteur servent ensuite à l'image principale.
    pub(super) fn draw_feeds(
        &mut self,
        gpu: &GpuContext,
        frame: &Frame3d<'_>,
    ) -> Result<(), RenderError> {
        let feeds = frame.panels.iter().filter(|p| p.opacity > 0.0);
        let mut shown = 0;
        for (index, (id, feed)) in feeds.filter_map(|p| Some((p.id, p.feed?))).enumerate() {
            shown = index + 1;
            let dt = frame.continuous.then_some(frame.dt.max(0.0));
            let Some((target, size)) = self
                .panels
                .as_mut()
                .and_then(|p| p.feed_target(&gpu.device, id, dt))
            else {
                continue;
            };
            if self.feed_histories.len() <= index {
                self.feed_histories
                    .resize_with(index + 1, ViewHistory::default);
            }
            let view = Frame3d {
                camera: feed.camera,
                post: feed_settings(&frame.post),
                upscaling: Upscaling::default(),
                dt: 0.0,
                panels: &[],
                movers: &[],
                stereo: None,
                ..frame.clone()
            };
            let mut encoder = gpu
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("se_render.feed_encoder"),
                });
            let split = self.split;
            self.post.swap_history(&mut self.feed_histories[index]);
            self.forget_camera();
            // Une vue de plus dans l'image : pas de cartes d'ombre gardées pour elle.
            self.split = (split.1.max(1), split.1.max(1) + 1);
            // Une capture isolée recalcule tout : elle ne dépend pas de l'image d'avant.
            self.borrows_light = frame.continuous;
            let drawn = self.draw_frame(gpu, &mut encoder, &target, size, &view);
            self.borrows_light = false;
            self.split = split;
            self.forget_camera();
            self.post.swap_history(&mut self.feed_histories[index]);
            drawn?;
            gpu.queue.submit([encoder.finish()]);
        }
        self.feed_histories.truncate(shown);
        Ok(())
    }

    /// Oublie la pyramide de profondeur et les cartes d'ombre : elles suivaient l'autre caméra.
    fn forget_camera(&mut self) {
        self.maille.invalidate_hzb();
        self.shadow_cache.clear();
    }
}
