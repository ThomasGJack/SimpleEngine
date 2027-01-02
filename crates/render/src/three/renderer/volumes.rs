//! Phase 123 : fumée et feu volumétriques dans le déroulé d'une image.

use super::*;
use crate::three::effects::Obstacle;
use crate::three::effects::SceneInputs;
use crate::three::volume::{
    FireTrial, FireTrialAsk, GasState, VolumeInput, VolumeReport, VolumeScene, VolumeSystem,
};

/// Éclairement du sol par le soleil et le ciel (unités du moteur).
fn daylight(light: &DirectionalLight) -> f32 {
    let luma = Vec3::new(0.2126, 0.7152, 0.0722);
    let sun = light.color.dot(luma) * light.intensity.max(0.0);
    sun * (-light.direction.normalize_or(Vec3::NEG_Y).y).max(0.0)
        + std::f32::consts::PI * light.ambient.dot(luma)
}

impl Renderer3d {
    /// Enregistre dans `encoder` le dessin de `frame` vers `final_target` (taille
    /// `target_size`) : ombre, scène HDR, puis toute la chaîne de post-traitement de
    /// `frame.post`, et enfin le style de l'image (phase 23) s'il est actif.
    ///
    /// Les volumes de fumée et de feu sont simulés d'abord : leurs flammes sont des lumières
    /// de la scène comme les autres.
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`] si une instance référence un modèle non chargé.
    pub fn draw(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        final_target: &wgpu::TextureView,
        target_size: (u32, u32),
        frame: &Frame3d<'_>,
    ) -> Result<(), RenderError> {
        self.follow_origin(frame.origin);
        // Le second œil d'une image stéréo montre l'état calculé pour le premier.
        if !frame.stereo.is_some_and(|s| s.second) {
            if !frame.volumes.is_empty() {
                self.timer.open_frame(&gpu.device, &gpu.queue);
            }
            self.volume_lights = self.volumes.simulate(
                gpu,
                &VolumeInput {
                    camera: frame.shared_camera(),
                    systems: frame.volumes,
                    obstacles: frame.obstacles,
                    grounds: frame.grounds,
                    time: frame.time,
                    continuous: frame.continuous,
                    quality: frame.post.quality,
                    daylight: daylight(&frame.light),
                },
            );
            if !frame.volumes.is_empty() {
                (self.timer).close_work(&gpu.device, &gpu.queue, "feux et fumées (calcul)");
            }
        }
        if !frame.stereo.is_some_and(|s| s.second) {
            self.draw_feeds(gpu, frame)?;
        }
        if self.volume_lights.is_empty() {
            return self.draw_frame(gpu, encoder, final_target, target_size, frame);
        }
        // Les flammes passent devant : elles ont une ombre avant les lampes plus lointaines.
        let mut lights = self.volume_lights.clone();
        lights.extend_from_slice(frame.point_lights);
        let lit = Frame3d {
            point_lights: &lights,
            ..frame.clone()
        };
        self.draw_frame(gpu, encoder, final_target, target_size, &lit)
    }

    /// Mesures des volumes de fumée et de feu, par `key` ([`VolumeSystem::key`]).
    ///
    /// [`VolumeSystem::key`]: crate::three::VolumeSystem::key
    #[must_use]
    pub fn volume_reports(&self) -> Vec<(u64, VolumeReport)> {
        self.volumes.reports()
    }

    /// Température, vitesse et fumée du volume `key` en plusieurs points du monde ; `None`
    /// hors de sa zone. Attend le GPU : pour mesurer, pas à chaque image.
    #[must_use]
    pub fn probe_volume(
        &self,
        gpu: &GpuContext,
        key: u64,
        points: &[Vec3],
    ) -> Vec<Option<GasState>> {
        self.volumes.probe(gpu, key, points)
    }

    /// Qualité des feux de la dernière image.
    #[must_use]
    pub fn volume_quality(&self) -> Quality {
        self.volumes.quality
    }

    /// Phase 191 : fait brûler `system` à part, comme dans un laboratoire, et le mesure. Attend le
    /// GPU ; l'image et les feux affichés ne changent pas. `None` si le GPU ne répond pas.
    #[must_use]
    pub fn fire_trial(
        &self,
        gpu: &GpuContext,
        system: &VolumeSystem,
        obstacles: &[Obstacle],
        ask: &FireTrialAsk,
    ) -> Option<FireTrial> {
        self.volumes.trial(gpu, system, obstacles, ask)
    }

    /// Particules vivantes de l'émetteur `key` ; `None` s'il est inconnu. Attend le GPU : pour
    /// mesurer, pas à chaque image.
    #[must_use]
    pub fn probe_particles(
        &self,
        gpu: &GpuContext,
        key: u64,
    ) -> Option<crate::three::ParticleReport> {
        self.effects.probe(gpu, key)
    }

    /// Lumière dans la fumée, une fois les cartes d'ombre de l'image dessinées.
    pub(super) fn light_volumes(&self, gpu: &GpuContext, encoder: &mut wgpu::CommandEncoder) {
        self.volumes.light(
            gpu,
            encoder,
            &VolumeScene {
                lights: &self.lights_buffer,
                sun_shadows: &self.sun_shadows.view,
                point_shadows: &self.point_shadows.view,
            },
        );
    }

    /// Lumières, ombres et profondeur de l'image pour les particules.
    pub(super) fn bind_particles(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        size: (u32, u32),
    ) {
        let Some((depth, _)) = self.post.scene_views() else {
            return;
        };
        self.effects.bind_scene(
            gpu,
            &SceneInputs {
                lights: &self.lights_buffer,
                sun_shadows: &self.sun_shadows.view,
                point_shadows: &self.point_shadows.view,
                depth,
            },
        );
        self.effects.gather_veils(gpu, encoder, size, depth);
    }
}
