//! Bus séparés, musique en boucle et erreurs lisibles, sur le moteur muet (pas de carte son en CI).

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_audio::{AudioEngine, AudioOutput, AudioSettings, Bus};

fn asset(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/audio")
        .join(name)
}

#[test]
fn buses_are_independent() {
    let mut audio = AudioEngine::new_silent().unwrap();
    assert_eq!(audio.output(), AudioOutput::Silent);
    audio.set_volume(Bus::Music, 0.2);
    audio.set_volume(Bus::Effects, 0.9);
    assert_eq!(audio.volume(Bus::Music), 0.2);
    assert_eq!(audio.volume(Bus::Effects), 0.9);
    assert_eq!(audio.volume(Bus::Ui), 1.0);

    audio.play(Bus::Effects, asset("bounce.ogg")).unwrap();
    audio.play(Bus::Effects, asset("bounce.ogg")).unwrap();
    audio.play(Bus::Ui, asset("ui_move.ogg")).unwrap();
    assert_eq!(audio.played_count(Bus::Effects), 2);
    assert_eq!(audio.played_count(Bus::Ui), 1);
    assert_eq!(audio.played_count(Bus::Music), 0);
}

#[test]
fn music_loops_and_is_not_restarted() {
    let mut audio = AudioEngine::new_silent().unwrap();
    let theme = asset("music_menu.ogg");
    audio.play_music(&theme).unwrap();
    audio.play_music(&theme).unwrap();
    assert_eq!(audio.played_count(Bus::Music), 1);
    assert_eq!(audio.current_music(), Some(theme.as_path()));
    audio.stop_music();
    assert_eq!(audio.current_music(), None);
}

#[test]
fn settings_apply_to_engine() {
    let mut audio = AudioEngine::new_silent().unwrap();
    let mut settings = AudioSettings::default();
    settings.set_volume(Bus::Music, 0.0);
    settings.set_volume(Bus::Effects, 0.4);
    settings.apply(&mut audio);
    assert_eq!(audio.volume(Bus::Music), 0.0);
    assert_eq!(audio.volume(Bus::Effects), 0.4);
}

#[test]
fn missing_sound_is_readable() {
    let mut audio = AudioEngine::new_silent().unwrap();
    let err = audio
        .play(Bus::Effects, asset("absent.ogg"))
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("absent.ogg") && err.contains(".ogg, .wav"),
        "{err}"
    );
}

#[test]
fn sound_info_measures_assets() {
    let info = se_audio::sound_info(asset("music_menu.ogg")).unwrap();
    assert!(
        info.duration_secs > 15.0 && info.duration_secs < 25.0,
        "{info:?}"
    );
    assert!(info.peak > 0.1 && info.rms > 0.01, "{info:?}");
    assert!(se_audio::sound_info(asset("absent.ogg")).is_err());
}

#[test]
fn pcm_blocks_play_on_a_bus() {
    let mut audio = AudioEngine::new_silent().unwrap();
    let block: Vec<f32> = (0..160).map(|i| (i as f32 * 0.3).sin() * 0.5).collect();
    audio.play_pcm(Bus::Effects, &block, 8000).unwrap();
    audio.play_pcm(Bus::Effects, &[], 8000).unwrap();
    assert_eq!(audio.played_count(Bus::Effects), 1);
    assert!(audio.play_pcm(Bus::Effects, &block, 0).is_err());
}
