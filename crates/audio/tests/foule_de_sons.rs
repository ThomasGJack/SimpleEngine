//! Beaucoup de sons à la fois : rien ne s'accumule, et le plus fort s'entend toujours.

#![allow(clippy::unwrap_used)]

use std::path::Path;

use glam::Vec3;
use se_audio::contact::{
    BodySpec, Burst, Explosion, Outline, Support, WorldRub, WorldSound, WorldSoundKind,
    WorldSounds, hear_knock,
};
use se_audio::{AudioEmitter, AudioEngine, Bus, Listener, SpatialAudio};
use se_ecs::Transform3d;
use se_ecs::world::World;
use se_matter::Library;

const DT: f32 = 1.0 / 60.0;

struct Room {
    world: World,
    audio: AudioEngine,
    spatial: SpatialAudio,
}

impl Room {
    fn new() -> Self {
        let mut world = World::new();
        world.insert_resource(WorldSounds::default());
        let mut spatial = SpatialAudio::new();
        spatial.listen_from(Some(Listener::new(Vec3::ZERO, Vec3::X)));
        Self {
            world,
            audio: AudioEngine::new_silent().unwrap(),
            spatial,
        }
    }

    /// Une image de jeu, et le son qu'elle dure. Renvoie les avertissements.
    fn frame(&mut self) -> Vec<String> {
        let report = self
            .spatial
            .sync(&mut self.world, &mut self.audio, Path::new("assets"), DT);
        self.audio.render_silent(6);
        report.warnings
    }

    fn knock(&mut self, speed: f32, distance: f32, seed: u32) {
        let crate_of = |material: &str, side: f32, mass| BodySpec {
            material: material.to_owned(),
            outline: Outline::Box(Vec3::splat(side)),
            mass,
            wall: None,
            support: Support::Free,
            fill: 0.0,
        };
        let sound = hear_knock(
            Library::builtin().unwrap(),
            WorldSoundKind::Impact,
            [
                (crate_of("steel", 0.2, Some(3.0)), 1.0),
                (crate_of("concrete", 5.0, None), 1.0),
            ],
            Vec3::X * distance,
            speed,
            seed,
        )
        .unwrap();
        self.world.resource_mut::<WorldSounds>().push(sound);
    }
}

/// Une longue partie de chocs : chaque son terminé rend sa place.
#[test]
fn finished_knocks_give_their_memory_back() {
    let mut room = Room::new();
    for i in 0..300 {
        room.knock(2.0, 3.0, i);
        room.frame();
        for _ in 0..3 {
            room.frame();
        }
    }
    for _ in 0..60 * 8 {
        room.frame();
    }
    assert_eq!(room.audio.voice_count(), 0, "sons gardés après leur fin");
}

/// Trente-deux petits chocs résonnent encore quand un mur éclate à côté.
#[test]
fn a_loud_crash_is_heard_over_a_rain_of_small_knocks() {
    let mut room = Room::new();
    for i in 0..5 {
        for j in 0..8 {
            room.knock(0.3, 12.0, i * 8 + j);
        }
        room.frame();
    }
    let before = loudest(&room);
    let whole = BodySpec {
        material: "glass".to_owned(),
        outline: Outline::Box(Vec3::new(1.0, 2.0, 0.006)),
        mass: Some(30.0),
        wall: None,
        support: Support::Free,
        fill: 0.0,
    };
    let shard = BodySpec {
        outline: Outline::Box(Vec3::new(0.1, 0.1, 0.006)),
        mass: Some(0.15),
        ..whole.clone()
    };
    room.world.resource_mut::<WorldSounds>().push(WorldSound {
        kind: WorldSoundKind::Break,
        position: Vec3::X * 2.0,
        facing: None,
        bodies: [shard, whole],
        speed: 0.0,
        volume: 1.0,
        level: 95.0,
        seed: 1,
        source: None,
        burst: Some(Burst {
            pieces: 40,
            energy: 50.0,
        }),
    });
    room.frame();
    let after = loudest(&room);
    assert!(after > 2.0 * before, "casse muette : {before} puis {after}");
}

fn loudest(room: &Room) -> f32 {
    room.audio.voice_gains().into_iter().fold(0.0, f32::max)
}

/// Un son en boucle dont le fichier manque est signalé une fois, pas relu à chaque image.
#[test]
fn a_missing_looping_sound_is_reported_once() {
    let mut room = Room::new();
    let emitter = AudioEmitter {
        looping: true,
        playing: true,
        ..AudioEmitter::new("audio/absent.ogg")
    };
    let entity = room.world.spawn((emitter, Transform3d::default())).id();
    let told: usize = (0..30).map(|_| room.frame().len()).sum();
    assert_eq!(told, 1);
    // Corrigé dans l'éditeur : le nouveau nom est essayé.
    room.world.get_mut::<AudioEmitter>(entity).unwrap().sound = "audio/aussi.ogg".to_owned();
    assert_eq!(room.frame().len(), 1);
    // Coupé puis remis : le fichier a pu être ajouté entre-temps.
    room.world.get_mut::<AudioEmitter>(entity).unwrap().playing = false;
    room.frame();
    room.world.get_mut::<AudioEmitter>(entity).unwrap().playing = true;
    assert_eq!(room.frame().len(), 1);
}

/// Voix reçue par petits blocs, un par image : la note sort d'une traite, sans trou ni
/// claquement, même quand les images sont irrégulières.
#[test]
fn a_voice_received_in_pieces_plays_without_cracks() {
    const RATE: u32 = 16_000;
    let mut audio = AudioEngine::new_silent().unwrap();
    let (mut sent, mut played, mut now) = (0u32, 0u32, 0.0f32);
    let mut heard: Vec<f32> = Vec::new();
    for frame in 0..180u32 {
        // De 9 à 25 ms, comme un jeu chargé.
        let dt = 0.009 + 0.004 * (frame * 7 % 5) as f32;
        now += dt;
        let due = (now * RATE as f32) as u32;
        let block: Vec<f32> = (sent..due)
            .map(|i| 0.4 * (i as f32 * 220.0 * std::f32::consts::TAU / RATE as f32).sin())
            .collect();
        sent = due;
        audio.stream_pcm(Bus::Voice, &block, RATE).unwrap();
        // La carte son avance par blocs de 128 images à 48 kHz.
        let blocks = (now * 48_000.0 / 128.0) as u32 - played;
        played += blocks;
        audio.render_offline(blocks as usize, |out| heard.extend(out.iter().step_by(2)));
    }
    let start = heard.iter().position(|v| v.abs() > 0.05).unwrap();
    let steady = &heard[start + 2_000..];
    // Plus grande pente d'un sinus de cette hauteur ; un claquement la dépasse de loin.
    let peak = steady.iter().fold(0.0f32, |a, v| a.max(v.abs()));
    let slope = peak * 220.0 * std::f32::consts::TAU / 48_000.0;
    let worst = steady
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1.3 * slope, "claquement : {worst} contre {slope}");
    // Aucun trou : chaque période de la note monte à pleine hauteur.
    let quiet = steady
        .as_chunks::<240>()
        .0
        .iter()
        .filter(|c| c.iter().fold(0.0f32, |a, v| a.max(v.abs())) < 0.8 * peak)
        .count();
    assert_eq!(quiet, 0, "trous dans la voix");
}

/// Une explosion au loin s'entend, après le temps que le son met à venir.
#[test]
fn a_far_explosion_is_heard_after_its_travel_time() {
    let mut room = Room::new();
    let explosion = Explosion {
        position: Vec3::X * 343.0,
        energy: 4.6e6,
        source: None,
    };
    let sound = explosion.sound(1);
    room.world.resource_mut::<WorldSounds>().push(sound);
    let mut first = None;
    for i in 0..60 * 3 {
        room.spatial
            .sync(&mut room.world, &mut room.audio, Path::new("assets"), DT);
        let mut loud = false;
        room.audio
            .render_offline(6, |block| loud |= block.iter().any(|s| s.abs() > 0.01));
        if loud && first.is_none() {
            first = Some(i as f32 * DT);
        }
    }
    let first = first.expect("explosion muette");
    assert!((first - 1.0).abs() < 0.1, "arrivée à {first} s");
}

/// Une fuite souffle tant qu'elle dure, puis rend sa place.
#[test]
fn a_leak_is_heard_until_it_stops() {
    let mut room = Room::new();
    let leak = WorldRub::jet(1, Vec3::X * 3.0, 4000.0, 95.0);
    room.world
        .resource_mut::<WorldSounds>()
        .set_rubs(vec![leak]);
    let begin = std::time::Instant::now();
    // Le souffle se calcule sur un autre fil.
    while loudest(&room) < 0.05 {
        assert!(begin.elapsed().as_secs() < 20, "fuite muette");
        room.frame();
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    room.world.resource_mut::<WorldSounds>().set_rubs(vec![]);
    for _ in 0..60 {
        room.frame();
    }
    assert_eq!(room.audio.voice_count(), 0);
}

#[test]
fn the_common_budget_knows_what_sound_costs() {
    let mut room = Room::new();
    room.world.insert_resource(se_detail::Detail::default());
    room.frame();
    let detail = room.world.resource::<se_detail::Detail>();
    let told = detail.others().iter().find(|o| o.name == "sound").unwrap();
    assert_eq!((told.label, &told.eased), ("son", &None));
    assert!(told.ms > 0.0);
}
