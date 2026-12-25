//! Coût de cent sons de contact joués en même temps (phase 195).
#![allow(clippy::unwrap_used)]

use std::time::Instant;

use glam::Vec3;
use se_audio::contact::{Outline, RATE, SoundBody, Substance, strike};
use se_audio::{Acoustics, AudioEngine, Bus, Listener, Source};
use se_matter::Library;

/// Critère : moins de 1 ms d'un cœur par bloc de 10 ms de son, sur le PC fixe. Lancer en
/// `--release` ; en debug, seul l'ordre de grandeur est vérifié.
#[test]
fn a_hundred_contacts_at_once_are_cheap() {
    let library = Library::builtin().unwrap();
    let body = |id: &str, side: f32, mass| {
        let s = Substance::of(library.material(id).unwrap()).unwrap();
        SoundBody::new(
            s,
            Outline::Box(Vec3::new(side, side * 0.7, 0.01)),
            mass,
            None,
        )
    };
    let floor = body("concrete", 5.0, None);
    let materials = ["steel", "glass", "oak", "aluminium", "pmma"];
    let start = Instant::now();
    let sounds: Vec<_> = (0..100_u32)
        .map(|i| {
            let id = materials[i as usize % materials.len()];
            #[allow(clippy::cast_precision_loss)]
            let side = 0.1 + 0.004 * i as f32;
            strike(&body(id, side, Some(0.5)), &floor, 2.0, i + 1).render()
        })
        .collect();
    let made = start.elapsed().as_secs_f64() * 1000.0;
    let mut engine = AudioEngine::new_silent().unwrap();
    let (acoustics, listener) = (Acoustics::default(), Listener::flat(Vec3::ZERO));
    for (i, sound) in sounds.iter().enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let angle = i as f32;
        let source = Source {
            position: Vec3::new(angle.cos(), 0.0, angle.sin()) * 3.0,
            volume: 0.2,
            min_distance: 1.0,
            max_distance: 60.0,
            velocity: Vec3::ZERO,
        };
        let heard = acoustics.hear(&listener, &source);
        engine
            .play_shot(Bus::Effects, &sound.samples, RATE, &heard)
            .unwrap();
    }
    assert_eq!(engine.voice_stats().real, 100);
    engine.render_offline(1, |_| {});
    // 128 images par bloc : 375 blocs font une seconde.
    let start = Instant::now();
    let blocks = 75;
    engine.render_offline(blocks, |_| {});
    #[allow(clippy::cast_precision_loss)]
    let cost = start.elapsed().as_secs_f64() * 1000.0 / (blocks as f64 * 128.0 / 480.0);
    println!(
        "{cost:.3} ms par bloc de 10 ms ; {:.2} ms pour calculer un son",
        made / 100.0
    );
    let limit = if cfg!(debug_assertions) { 60.0 } else { 1.0 };
    assert!(cost < limit, "{cost} ms par bloc de 10 ms");
}
