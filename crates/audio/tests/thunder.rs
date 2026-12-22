//! Phase 159 : on entend le tonnerre après l'éclair, avec le retard du son.

#![allow(clippy::unwrap_used)]

use bevy_ecs::world::World;
use glam::Vec3;
use se_audio::{AudioEngine, Bus, SpatialAudio};
use se_ecs::{Environment, LivingSky, WeatherSystem, WeatherSystemKind};
use se_sky::SkyNow;

#[test]
fn thunder_follows_lightning_at_the_speed_of_sound() {
    let env = Environment::default();
    let mut sky = LivingSky::default();
    sky.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [2000.0, 0.0])
    });
    sky.advance(1500.0, &env);
    // Un éclair isolé : rien dans les 25 s d'avant ni juste après.
    let far = sky.clock + 3600.0;
    let strikes = SkyNow::new(&sky, &env).strikes(sky.clock, far);
    let alone = strikes
        .windows(3)
        .find(|w| w[1].at - w[0].at > 25.0 && w[2].at - w[1].at > 15.0)
        .unwrap()[1];
    sky.advance((alone.at - sky.clock) as f32 - 1.0, &env);
    let mut world = World::new();
    let entity = world.spawn((env, sky)).id();
    let mut engine = AudioEngine::new_silent().unwrap();
    let mut audio = SpatialAudio::new();
    let assets = std::path::Path::new(".");
    let dt = 1.0 / 60.0;
    let mut heard = None;
    for i in 0..60 * 16 {
        let mut sky = world.get_mut::<LivingSky>(entity).unwrap();
        sky.advance(dt, &env);
        let since = sky.clock - alone.at;
        let report = audio.sync(&mut world, &mut engine, assets, dt);
        if report.thunders > 0 {
            heard = Some(since);
            break;
        }
        assert!(i < 60 * 16 - 1, "tonnerre jamais entendu");
    }
    let expected = alone.thunder_delay(Vec3::ZERO, 20.0);
    let heard = heard.unwrap() as f32;
    assert!(
        (heard - expected).abs() < 0.2,
        "{heard} s, attendu {expected} s"
    );
    assert_eq!(engine.played_count(Bus::Ambience), 1);
}

/// En ligne, l'horloge du ciel recule d'un rien quand elle se recale sur le serveur : le tonnerre
/// ne s'entend pas deux fois pour autant.
#[test]
fn a_clock_set_back_does_not_repeat_the_thunder() {
    let env = Environment::default();
    let mut sky = LivingSky::default();
    sky.add(WeatherSystem {
        velocity: Some([0.0, 0.0]),
        life: 0.0,
        ..WeatherSystem::of_kind(WeatherSystemKind::Storm, [2000.0, 0.0])
    });
    sky.advance(1500.0, &env);
    let strikes = SkyNow::new(&sky, &env).strikes(sky.clock, sky.clock + 3600.0);
    let alone = strikes
        .windows(3)
        .find(|w| w[1].at - w[0].at > 25.0 && w[2].at - w[1].at > 25.0)
        .unwrap()[1];
    sky.advance((alone.at - sky.clock) as f32 - 1.0, &env);
    let mut world = World::new();
    let entity = world.spawn((env, sky)).id();
    let mut engine = AudioEngine::new_silent().unwrap();
    let mut audio = SpatialAudio::new();
    let dt = 0.05;
    let mut heard = 0;
    let mut set_back = 0;
    for _ in 0..20 * 20 {
        let mut sky = world.get_mut::<LivingSky>(entity).unwrap();
        sky.advance(dt, &env);
        // Deux fois juste après l'éclair, l'horloge recule d'un dixième de seconde.
        if set_back < 2 && sky.clock > alone.at + 0.02 {
            sky.advance(-0.12, &env);
            set_back += 1;
        }
        let report = audio.sync(&mut world, &mut engine, std::path::Path::new("."), dt);
        heard += report.thunders;
    }
    assert_eq!((set_back, heard), (2, 1));
}
