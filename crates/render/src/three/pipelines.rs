//! Phase 120 : création des pipelines du moteur 3D, comptée et chronométrée.
//!
//! Compiler un shader prend de quelques millisecondes à plusieurs centaines : en pleine partie,
//! l'image se fige. [`Renderer3d::prepare_pipelines`](super::Renderer3d::prepare_pipelines) les
//! crée tous avant la première image, et le profil
//! ([`RenderProfile::pipelines_created`](super::RenderProfile)) signale ceux qui y échappent.

use std::cell::Cell;

use crate::clock::Instant;

thread_local! {
    /// Pipelines créés par ce fil et temps passé (ms). Par fil : deux moteurs de rendu qui
    /// tournent en même temps (tests) ne se mélangent pas.
    static CREATED: Cell<(u32, f32)> = const { Cell::new((0, 0.0)) };
}

fn timed<T>(create: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = create();
    let ms = start.elapsed().as_secs_f32() * 1000.0;
    CREATED.with(|c| {
        let (count, total) = c.get();
        c.set((count + 1, total + ms));
    });
    out
}

/// Crée un pipeline de dessin.
pub(crate) fn render(
    device: &wgpu::Device,
    desc: &wgpu::RenderPipelineDescriptor<'_>,
) -> wgpu::RenderPipeline {
    timed(|| device.create_render_pipeline(desc))
}

/// Crée un pipeline de calcul.
pub(crate) fn compute(
    device: &wgpu::Device,
    desc: &wgpu::ComputePipelineDescriptor<'_>,
) -> wgpu::ComputePipeline {
    timed(|| device.create_compute_pipeline(desc))
}

/// Pipelines créés sur ce fil depuis l'appel précédent, et temps passé (ms).
pub(crate) fn take() -> (u32, f32) {
    CREATED.with(Cell::take)
}
