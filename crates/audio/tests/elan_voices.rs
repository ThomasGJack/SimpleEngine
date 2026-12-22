//! Phase 102 (Élan 5) : voix virtuelles au-delà d'un plafond, musique décodée en flux.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_audio::{AudioEngine, Bus, Hearing};

fn asset(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/audio")
        .join(name)
}

fn hearing(gain: f32) -> Hearing {
    Hearing {
        distance: 10.0,
        gain,
        pan: 0.0,
        obstacles: 0,
        transmission: 1.0,
        cutoff_hz: 20_000.0,
        reverb_send: 0.1,
        ..Hearing::default()
    }
}

#[test]
fn only_the_loudest_voices_are_mixed_and_virtual_ones_come_back_in_place() {
    let mut audio = AudioEngine::new_silent().unwrap();
    audio.set_max_real_voices(8);
    let radio = asset("radio.ogg");
    let ids: Vec<_> = (0..20)
        .map(|i| {
            audio
                .play_spatial(Bus::Effects, &radio, true, &hearing(0.02 + i as f32 * 0.04))
                .unwrap()
        })
        .collect();
    let stats = audio.voice_stats();
    assert_eq!(
        (stats.voices, stats.real, stats.virtual_voices),
        (20, 8, 12)
    );
    // Les 8 plus fortes sont jouées.
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(audio.voice_is_real(*id), i >= 12, "voix {i}");
    }
    // Une voix virtuelle devient la plus forte : elle remplace la plus faible des réelles.
    audio.update_voice(ids[0], &hearing(1.0));
    for _ in 0..30 {
        audio.render_silent(4);
        audio.rebalance(1.0 / 60.0);
    }
    assert!(audio.voice_is_real(ids[0]));
    assert!(!audio.voice_is_real(ids[12]));
    assert_eq!(audio.voice_stats().real, 8);
    assert!(audio.voice_stats().revived >= 1);
    // Inaudible : jamais mixée, même sous le plafond.
    audio.update_voice(ids[0], &hearing(0.0));
    audio.set_max_real_voices(32);
    assert!(!audio.voice_is_real(ids[0]));
    assert_eq!(audio.voice_stats().real, 19);
    // L'arrêt libère tout.
    for id in ids {
        audio.stop_voice(id);
    }
    assert_eq!(audio.voice_stats().voices, 0);
}

#[test]
fn a_virtual_one_shot_ends_on_time() {
    let mut audio = AudioEngine::new_silent().unwrap();
    audio.set_max_real_voices(0);
    let bounce = asset("bounce.ogg");
    let duration = se_audio::sound_info(&bounce).unwrap().duration_secs;
    let id = audio
        .play_spatial(Bus::Effects, &bounce, false, &hearing(0.8))
        .unwrap();
    assert!(!audio.voice_is_real(id));
    assert!(!audio.voice_finished(id));
    let steps = (duration * 60.0).ceil() as usize + 2;
    for _ in 0..steps {
        audio.rebalance(1.0 / 60.0);
    }
    assert!(
        audio.voice_finished(id),
        "son court terminé pendant qu'il était virtuel"
    );
}

#[test]
fn music_is_streamed_and_crossfades() {
    let mut audio = AudioEngine::new_silent().unwrap();
    audio
        .crossfade_music(Some(&asset("music_exploration.ogg")), 0.5)
        .unwrap();
    audio.render_silent(8);
    audio
        .crossfade_music(Some(&asset("music_combat.ogg")), 0.5)
        .unwrap();
    audio.render_silent(8);
    assert_eq!(
        audio.current_music(),
        Some(asset("music_combat.ogg").as_path())
    );
    let err = audio
        .crossfade_music(Some(&asset("absente.ogg")), 0.5)
        .unwrap_err()
        .to_string();
    assert!(err.contains("absente.ogg"), "{err}");
    // En cas d'erreur, la musique en cours continue.
    assert_eq!(
        audio.current_music(),
        Some(asset("music_combat.ogg").as_path())
    );
}

/// Phase 171 : une voix plus aiguë va plus vite, virtuelle ou non ; hors bornes, elle est
/// ramenée à une hauteur audible.
#[test]
fn a_higher_voice_plays_faster() {
    let mut audio = AudioEngine::new_silent().unwrap();
    audio.set_max_real_voices(0);
    let bounce = asset("bounce.ogg");
    let duration = se_audio::sound_info(&bounce).unwrap().duration_secs;
    let id = audio
        .play_spatial(Bus::Effects, &bounce, false, &hearing(0.8))
        .unwrap();
    assert_eq!(audio.voice_pitch(id), Some(1.0));
    assert!(audio.set_voice_pitch(id, 2.0));
    let steps = (duration * 0.5 * 60.0).ceil() as usize + 2;
    for _ in 0..steps {
        audio.rebalance(1.0 / 60.0);
    }
    assert!(
        audio.voice_finished(id),
        "deux fois plus vite, donc deux fois plus court"
    );

    let id = audio
        .play_spatial(Bus::Effects, &bounce, true, &hearing(0.8))
        .unwrap();
    audio.set_voice_pitch(id, f32::NAN);
    assert_eq!(audio.voice_pitch(id), Some(1.0));
    audio.set_voice_pitch(id, 100.0);
    assert_eq!(audio.voice_pitch(id), Some(8.0));
}
