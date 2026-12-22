//! Phase 159 : le ciel vivant seul, pour comparer sa lumière à une image de référence.

use super::*;

/// Calcul demandé pour le ciel seul.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkyRender {
    /// Comme à l'écran, avec ce nombre de pas.
    Steps(u32),
    /// Référence, goutte à goutte : échantillons par pixel, et numéro de l'image à cumuler.
    Reference(u32, u32),
}

impl Renderer3d {
    /// Dessine le ciel vivant de `frame` dans `target` (Rgba32Float, `size` pixels), sans objets
    /// ni post-traitement. Sans effet si l'image n'a pas de ciel vivant.
    pub(crate) fn draw_sky_alone(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (target, size): (&wgpu::TextureView, (u32, u32)),
        frame: &Frame3d<'_>,
        how: SkyRender,
    ) -> bool {
        let (Some(sky), Some(clouds)) = (frame.sky.filter(|s| s.living), frame.clouds) else {
            return false;
        };
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        self.nature.prepare(gpu, &sky, &frame.camera, aspect, &[]);
        if self.clouds.wake(gpu, self.nature.shared().0, None) {
            self.rebuild_groups(&gpu.device);
        }
        let (steps, seed) = match how {
            SkyRender::Steps(n) => (n, 0),
            SkyRender::Reference(n, k) => (n, k),
        };
        self.clouds.seed(seed);
        self.clouds.prepare(
            gpu,
            encoder,
            self.nature.shared().1,
            (&sky, clouds),
            (steps, seed > 0),
        );
        self.clouds.draw_alone(
            gpu,
            encoder,
            self.nature.shared(),
            (target, wgpu::TextureFormat::Rgba32Float),
            matches!(how, SkyRender::Reference(..)),
        );
        true
    }
}
