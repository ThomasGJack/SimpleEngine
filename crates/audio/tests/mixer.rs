//! Phase 128 : bus libres, atténuation, mixages par état du jeu, limiteur, reprise de la carte
//! son. Les mesures portent sur les échantillons envoyés à la carte.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_audio::{
    AudioEngine, AudioMonitor, Bus, Hearing, MixCheckOptions, MixDirector, MixerConfig,
    OutputTimings, SimulatedOutput, SpatialAudio, check_device_recovery, check_ducking, check_mix,
};

fn asset(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/audio")
        .join(name)
}

fn tone(secs: f32, level: f32) -> Vec<f32> {
    (0..(secs * 48_000.0) as usize)
        .map(|i| level * (i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin())
        .collect()
}

/// Crête de sortie sur `ms` millisecondes, après `skip_ms` d'attente.
fn peak(audio: &mut AudioEngine, skip_ms: usize, ms: usize) -> f32 {
    audio.render_silent(skip_ms * 48 / 128);
    let mut peak = 0.0_f32;
    audio.render_offline(ms * 48 / 128, |b| {
        peak = b.iter().fold(peak, |m, v| m.max(v.abs()));
    });
    peak
}

#[test]
fn two_hundred_sounds_never_saturate() {
    let config = MixerConfig::default();
    // Pire cas : 200 notes à pleine échelle ; puis de vrais sons, tous sur le même bus.
    let tones = check_mix(&config, &MixCheckOptions::default()).unwrap();
    assert!(tones.ok, "{tones:?}");
    assert!(tones.would_saturate > 80_000, "{tones:?}");
    assert!(tones.peak_out_db <= -0.99 && tones.peak_out_db > -3.0);
    let files = check_mix(
        &config,
        &MixCheckOptions {
            bus: Some("effects".into()),
            files: vec![asset("bounce.ogg"), asset("ui_accept.ogg")],
            secs: 1.0,
            ..MixCheckOptions::default()
        },
    )
    .unwrap();
    assert!(files.ok && files.would_saturate > 0, "{files:?}");
    // Contre-épreuve : sans limiteur, le même mixage sature.
    let mut off = config;
    off.limiter.enabled = false;
    let raw = check_mix(&off, &MixCheckOptions::default()).unwrap();
    assert!(!raw.ok && raw.saturated > 80_000, "{raw:?}");
}

#[test]
fn music_drops_under_voice_and_comes_back() {
    let r = check_ducking(&MixerConfig::default(), "voice", "music").unwrap();
    assert!((r.during_db + 10.0).abs() < 0.2, "{r:?}");
    assert!(r.after_db.abs() < 0.1, "{r:?}");
    let r = check_ducking(&MixerConfig::default(), "voice", "effects").unwrap();
    assert!(r.during_db.abs() < 0.1, "{r:?}");
    // Voix coupée par le joueur : la musique ne baisse pas pour rien.
    let mut audio = AudioEngine::new_silent().unwrap();
    audio.set_volume(Bus::Voice, 0.0);
    audio.play_pcm(Bus::Music, &tone(3.0, 0.2), 48_000).unwrap();
    audio.play_pcm(Bus::Voice, &tone(3.0, 0.5), 48_000).unwrap();
    assert!((peak(&mut audio, 1000, 500) - 0.2).abs() < 0.01);
}

#[test]
fn project_buses_follow_their_parent() {
    let config = MixerConfig::parse(
        "version = 1\n[[buses]]\nname = \"footsteps\"\nparent = \"effects\"\nvolume = 0.5\n",
    )
    .unwrap();
    let mut audio = AudioEngine::new_silent().unwrap();
    assert!(audio.bus("footsteps").is_err());
    audio.set_mixer(&config).unwrap();
    let steps = audio.bus("footsteps").unwrap();
    assert_eq!(audio.bus_name(steps), "footsteps");
    audio.play_pcm(steps, &tone(4.0, 0.8), 48_000).unwrap();
    assert!((peak(&mut audio, 200, 200) - 0.4).abs() < 0.01);
    audio.set_volume(Bus::Effects, 0.5);
    assert!((peak(&mut audio, 200, 200) - 0.2).abs() < 0.01);
    // Retiré de la console : ses sons finissent, son nom n'existe plus.
    audio.set_mixer(&MixerConfig::default()).unwrap();
    assert!(peak(&mut audio, 100, 100) > 0.1);
    let err = audio.bus("footsteps").unwrap_err().to_string();
    assert!(err.contains("music, effects, ui, voice"), "{err}");
    audio.set_mixer(&config).unwrap();
    assert_eq!(audio.bus("footsteps").unwrap(), steps);
}

#[test]
fn radio_sounds_like_a_small_speaker() {
    let level = |bus: Bus, hz: f32| {
        let mut audio = AudioEngine::new_silent().unwrap();
        let samples: Vec<f32> = (0..48_000)
            .map(|i| 0.5 * (i as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin())
            .collect();
        audio.play_pcm(bus, &samples, 48_000).unwrap();
        peak(&mut audio, 300, 300)
    };
    assert!(level(Bus::Radio, 1000.0) > 0.45);
    assert!(level(Bus::Radio, 60.0) < 0.05);
    assert!(level(Bus::Radio, 15_000.0) < 0.06);
    assert!(level(Bus::Effects, 60.0) > 0.45);
}

#[test]
fn world_mix_is_applied_with_its_fade_and_measured() {
    let mut world = World::new();
    world.insert_resource(MixDirector::default());
    let mut audio = AudioEngine::new_silent().unwrap();
    let mut spatial = SpatialAudio::new();
    audio
        .play_pcm(Bus::Effects, &tone(9.0, 0.4), 48_000)
        .unwrap();
    assert!(spatial.sync_mix(&mut world, &mut audio, 0.1).is_empty());
    assert!((peak(&mut audio, 100, 100) - 0.4).abs() < 0.01);
    world
        .resource_mut::<MixDirector>()
        .request("pause", Some(1.0))
        .unwrap();
    spatial.sync_mix(&mut world, &mut audio, 0.1);
    let half = peak(&mut audio, 450, 50);
    assert!((0.15..0.26).contains(&half), "{half}");
    assert!(peak(&mut audio, 700, 100) < 1e-4);
    spatial.sync_mix(&mut world, &mut audio, 1.0);
    let monitor = world.resource::<AudioMonitor>();
    assert_eq!(monitor.levels.mix, "pause");
    assert!(monitor.levels.buses.iter().any(|b| b.name == "ambience"));
    world.resource_mut::<MixDirector>().release(None);
    spatial.sync_mix(&mut world, &mut audio, 0.1);
    assert!((peak(&mut audio, 800, 100) - 0.4).abs() < 0.01);
}

#[test]
fn echo_follows_the_volume_of_its_bus() {
    let mut audio = AudioEngine::new_silent().unwrap();
    audio.set_volume(Bus::Effects, 0.0);
    let heard = Hearing {
        distance: 1.0,
        gain: 1.0,
        pan: 0.0,
        obstacles: 0,
        transmission: 1.0,
        cutoff_hz: 20_000.0,
        reverb_send: 1.0,
        ..Hearing::default()
    };
    audio
        .play_spatial(Bus::Effects, asset("bounce.ogg"), true, &heard)
        .unwrap();
    assert!(peak(&mut audio, 0, 1000) < 1e-4);
    audio.set_volume(Bus::Effects, 1.0);
    assert!(peak(&mut audio, 100, 1000) > 0.01);
}

fn quick() -> OutputTimings {
    OutputTimings {
        watch: Duration::from_millis(30),
        retry: Duration::from_millis(30),
        max_retry: Duration::from_millis(100),
        stall: Duration::from_millis(400),
    }
}

/// Attend un son sur la carte ; renvoie sa crête.
fn listen(card: &SimulatedOutput) -> f32 {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
        let peak = card.take_peak();
        if peak > 0.001 {
            return peak;
        }
    }
    0.0
}

#[test]
fn unplugged_headset_comes_back_alone() {
    let r = check_device_recovery(
        &MixerConfig::default(),
        Some(&asset("music_exploration.ogg")),
    )
    .unwrap();
    assert!(r.ok, "{r:?}");
}

#[test]
fn device_plugged_after_launch_changed_or_frozen() {
    let card = SimulatedOutput::new();
    let mut audio = AudioEngine::with_output(card.factory(), quick()).unwrap();
    audio.set_volume(Bus::Effects, 0.5);
    audio
        .play_pcm(Bus::Effects, &tone(60.0, 0.6), 48_000)
        .unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let status = audio.device_status().unwrap();
    assert!(status.device.is_none());
    assert!(status.last_problem.unwrap().contains("aucun périphérique"));
    // Apparaît après le lancement : le son en cours et le volume choisi sont là.
    card.plug("casque", 44_100);
    assert!(listen(&card) > 0.0);
    std::thread::sleep(Duration::from_millis(100));
    let _ = card.take_peak();
    assert!((listen(&card) - 0.3).abs() < 0.02);
    // Autre périphérique par défaut, autre fréquence.
    card.plug("enceintes", 96_000);
    assert!(listen(&card) > 0.0);
    std::thread::sleep(Duration::from_millis(100));
    let status = audio.device_status().unwrap();
    assert_eq!(status.device.unwrap().name, "enceintes");
    assert_eq!(status.recoveries, 2);
    // Pilote figé sans erreur : détecté, puis repris dès qu'il répond.
    card.freeze();
    std::thread::sleep(Duration::from_millis(900));
    assert!(
        audio
            .device_status()
            .unwrap()
            .last_problem
            .unwrap()
            .contains("ne répond plus")
    );
    card.plug("enceintes", 96_000);
    assert!(listen(&card) > 0.0);
}

/// Phase 147 : le téléphone passe à une autre application, puis revient au jeu.
#[test]
fn background_app_releases_the_card_and_resumes() {
    let card = SimulatedOutput::new();
    card.plug("haut-parleur", 48_000);
    let mut audio = AudioEngine::with_output(card.factory(), quick()).unwrap();
    // Plus court que l'absence : s'il jouait dans le vide, il serait fini au retour.
    audio
        .play_pcm(Bus::Effects, &tone(1.5, 0.6), 48_000)
        .unwrap();
    assert!(listen(&card) > 0.0);
    audio.set_suspended(true);
    std::thread::sleep(Duration::from_millis(500));
    let _ = card.take_peak();
    std::thread::sleep(Duration::from_millis(1500));
    assert!(card.take_peak() == 0.0, "la carte son n'est plus alimentée");
    assert!(audio.device_status().unwrap().device.is_none());
    audio.set_suspended(false);
    assert!(listen(&card) > 0.0, "le son reprend où il en était");
    assert!(audio.device_status().unwrap().last_problem.is_none());
}
