//! Audit de fiabilité : une erreur wgpu ne fait plus planter un build release, et reste
//! fatale en mode strict (développement, CI).

#![allow(clippy::unwrap_used)]

use se_render::{GpuContext, GpuHealth};

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless() {
        Ok(g) => Some(g),
        Err(e) if std::env::var("SE_REQUIRE_GPU").as_deref() != Ok("1") => {
            eprintln!("test GPU ignoré : {e}");
            None
        }
        Err(e) => panic!("{e}"),
    }
}

/// Erreur de validation garantie : un tampon mappé à la création doit avoir une taille
/// multiple de 4.
fn invalid_buffer(gpu: &GpuContext) {
    let _ = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("test.invalide"),
        size: 3,
        usage: wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: true,
    });
}

#[test]
fn validation_error_is_counted_without_panic_when_tolerant() {
    let Some(gpu) = gpu() else { return };
    gpu.health.set_strict(false);
    invalid_buffer(&gpu);
    let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
    let report = gpu.health.report();
    assert_eq!(report.validation_errors, 1, "{report:?}");
    assert!(report.last_error.is_some());
    assert!(report.lost.is_none());
}

#[test]
fn validation_error_panics_in_strict_mode() {
    let Some(gpu) = gpu() else { return };
    gpu.health.set_strict(true);
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| invalid_buffer(&gpu)));
    assert!(result.is_err(), "le mode strict doit paniquer");
}

#[test]
fn device_loss_is_reported_but_normal_destroy_is_not() {
    let health = GpuHealth::default();
    health.record_lost(wgpu::DeviceLostReason::Destroyed, "");
    assert!(health.lost().is_none());
    health.record_lost(wgpu::DeviceLostReason::Unknown, "TDR");
    let lost = health.lost().unwrap();
    assert!(lost.contains("perdu") && lost.contains("TDR"), "{lost}");
}
