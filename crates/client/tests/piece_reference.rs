//! Phase 186 — une seule échelle de lumière, le luxmètre et l'exposition automatique, sur la
//! pièce de référence.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::fidelity::room::{with_room, with_room_set};
use glam::Vec3;
use se_ecs::{ExposureOverride, LightScaleMode, RenderQuality, RenderSettings};
use se_render::{
    CANDELA_PER_UNIT, CompareSettings, Frame3d, HdrImage, ImageData, LightProbe, MeterSettings,
    OffscreenRenderer, PathTraceSettings, REAL_DAYLIGHT, RenderError, compare_images,
};

const SIZE: (u32, u32) = (160, 90);
const DAY: &str = "piece_reference_jour";
const NIGHT: &str = "piece_reference_nuit";

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

/// Lumière moyenne d'une image.
fn mean(image: &HdrImage) -> f32 {
    image.mean()[1]
}

/// Image isolée : rien ne reste de l'image précédente.
fn shot(r: &mut OffscreenRenderer, frame: &Frame3d<'_>) -> Result<ImageData, RenderError> {
    let mut alone = frame.clone();
    alone.continuous = false;
    r.render_3d(&alone)
}

fn exposed(s: &mut RenderSettings, scale: LightScaleMode, compensation: f32) {
    s.quality = Some(RenderQuality::Medium);
    s.light_scale = Some(scale);
    s.exposure = Some(ExposureOverride {
        auto: Some(false),
        compensation: Some(compensation),
        ..ExposureOverride::default()
    });
}

/// Même pièce au soleil, sans lampe : changer d'échelle ne change que l'unité.
#[test]
fn the_real_scale_keeps_the_daylight_image() {
    let mut r = OffscreenRenderer::new(SIZE.0, SIZE.1).unwrap();
    let mut draw = |scale, compensation| -> ImageData {
        let set = move |s: &mut RenderSettings| exposed(s, scale, compensation);
        with_room_set(&mut r, &assets(), DAY, (SIZE, &set), shot).unwrap()
    };
    let day = 3.8783;
    let classic = draw(LightScaleMode::Classic, day);
    let real = draw(LightScaleMode::Real, day - REAL_DAYLIGHT.log2());
    let gap = compare_images(&classic, &real, CompareSettings::default()).unwrap();
    assert!(gap.mean < 0.01, "écart {}", gap.mean);
}

/// Exposition automatique : la pièce de jour et la même la nuit se lisent toutes les deux, et la
/// nuit reste plus sombre.
#[test]
fn the_eye_reads_the_room_by_day_and_by_night() {
    let mut r = OffscreenRenderer::new(SIZE.0, SIZE.1).unwrap();
    let mut shown = |room| {
        let set = |s: &mut RenderSettings| {
            exposed(s, LightScaleMode::Real, 0.0);
            s.exposure = None;
        };
        let image = with_room_set(&mut r, &assets(), room, (SIZE, &set), shot).unwrap();
        let data = image.rgba();
        data.as_chunks::<4>()
            .0
            .iter()
            .map(|p| f64::from(p[1]))
            .sum::<f64>()
            / (data.len() / 4) as f64
    };
    let (day, night) = (shown(DAY), shown(NIGHT));
    assert!((60.0..200.0).contains(&day), "jour {day}");
    assert!((40.0..200.0).contains(&night), "nuit {night}");
    assert!(night < day, "jour {day}, nuit {night}");
}

/// Le calcul exact donne la même lumière aux deux échelles, à l'unité près.
#[test]
fn the_reference_follows_the_scale() {
    let mut r = OffscreenRenderer::new(SIZE.0, SIZE.1).unwrap();
    if !r.gpu().ray_tracing().ray_query {
        return;
    }
    let settings = PathTraceSettings {
        samples: 64,
        bounces: 4,
    };
    let mut light = |scale, ev| {
        let set = move |s: &mut RenderSettings| exposed(s, scale, ev);
        with_room_set(&mut r, &assets(), DAY, (SIZE, &set), |r, f| {
            r.render_reference(f, settings)
        })
        .map(|out| mean(&out.hdr))
        .unwrap()
    };
    let ratio = light(LightScaleMode::Real, -4.3) / light(LightScaleMode::Classic, 3.9);
    assert!((ratio / REAL_DAYLIGHT - 1.0).abs() < 0.02, "{ratio}");
}

/// Bords sud (au sol) et nord (sur le tapis) de la tache de soleil : 2 cm au plus de la géométrie.
#[test]
fn the_sun_patch_ends_where_geometry_says() {
    const STEP: f32 = 0.005;
    let mut r = OffscreenRenderer::new(SIZE.0, SIZE.1).unwrap();
    if !r.gpu().ray_tracing().ray_query {
        return;
    }
    let line: Vec<f32> = (0..=240u16).map(|i| 0.9 - STEP * f32::from(i)).collect();
    let probes: Vec<LightProbe> = line
        .iter()
        .map(|z| LightProbe::Received {
            // Le tapis (1,2 cm) commence à z = 0,75.
            position: Vec3::new(0.2, if *z > 0.75 { 0.0 } else { 0.012 }, *z),
            normal: Vec3::Y,
        })
        .collect();
    let settings = MeterSettings {
        bounces: &[0],
        precision: 0.05,
        max_samples: 1 << 14,
    };
    let look = (SIZE, RenderQuality::Low);
    let read = with_room(&mut r, &assets(), DAY, look, |r, frame| {
        r.measure_light(frame, &probes, &settings)
    })
    .unwrap();
    let lux: Vec<f32> = read[0]
        .iter()
        .map(|l| l.value() * CANDELA_PER_UNIT)
        .collect();
    let half = lux.iter().fold(0.0, |a: f32, b| a.max(*b)) * 0.5;
    assert!((25_000.0..29_000.0).contains(&half), "{half} lux");
    let south = line[lux.iter().position(|l| *l > half).unwrap()];
    let north = line[lux.iter().rposition(|l| *l > half).unwrap()];
    println!("tache de z = {south:.3} à {north:.3} m");
    assert!((south - 0.78).abs() < 0.02, "bord sud à {south}");
    assert!((north + 0.15).abs() < 0.02, "bord nord à {north}");
}
