//! Phase 159 : le ciel vivant seul, pour comparer sa lumière à une image de référence.

use super::*;
use crate::SkyVault;
use crate::three::vault::Mirror;

/// Calcul demandé pour le ciel seul.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkyRender {
    /// Comme à l'écran, avec ce nombre de pas.
    Steps(u32),
    /// Référence, goutte à goutte : échantillons par pixel, et numéro de l'image à cumuler.
    Reference(u32, u32),
    /// Une image de jeu de la Voûte (phase 106), à la suite de la précédente si `continuous`.
    Game(SkyVault, u32),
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
        self.nature.prepare(gpu, &sky, &frame.camera, size, &[]);
        if self.clouds.wake(gpu, self.nature.shared().0, None) {
            self.rebuild_groups(&gpu.device);
        }
        let (steps, seed) = match how {
            SkyRender::Game(vault, steps) => {
                self.draw_vault_alone(
                    gpu,
                    encoder,
                    (target, size),
                    (&sky, clouds, frame),
                    (vault, steps),
                );
                return true;
            }
            SkyRender::Steps(n) => (n, 0),
            SkyRender::Reference(n, k) => (n, k),
        };
        self.clouds.seed(seed);
        self.clouds.prepare(
            gpu,
            encoder,
            self.nature.shared().1,
            (&sky, clouds, frame.camera.position),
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

    /// Ciel de la Voûte seul, comme dans un jeu.
    fn draw_vault_alone(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        (target, size): (&wgpu::TextureView, (u32, u32)),
        (sky, clouds, frame): (&Sky, &CloudScene, &Frame3d<'_>),
        (settings, steps): (SkyVault, u32),
    ) {
        let layouts = [self.nature.shared().0, self.clouds.shared().0];
        self.vault.wake(&gpu.device, true, 1);
        self.vault.wake_bounce(&gpu.device, layouts, true);
        self.clouds.prepare(
            gpu,
            encoder,
            self.nature.shared().1,
            (sky, clouds, frame.camera.position),
            (steps, frame.continuous),
        );
        if !frame.continuous {
            self.vault.rest();
        }
        let groups = SkyGroups {
            nature: self.nature.shared().1,
            clouds: self.clouds.shared().1,
        };
        self.vault.prepare(
            gpu,
            encoder,
            groups,
            &VaultInput {
                sky,
                clouds: Some(clouds),
                camera: &frame.camera,
                origin: frame.origin,
                size,
                settings,
                view: 0,
                mirror: Mirror::None,
                level: None,
                depth: None,
            },
        );
        self.vault.draw_alone(gpu, encoder, groups, target);
    }
}
