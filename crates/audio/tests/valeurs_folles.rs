//! Une scène, une IA ou un réseau abîmé peut donner n'importe quelle taille ou position : le
//! mélange reste fini, et une valeur folle ne rend pas muet le reste du jeu.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use glam::Vec3;
use se_audio::contact::{BodySpec, Outline, Support, WorldSoundKind, WorldSounds, hear_knock};
use se_audio::{
    AudioEmitter, AudioEngine, AudioListener, AudioOccluder, Bus, Listening, ReverbZone,
    SpatialAudio,
};
use se_ecs::world::World;
use se_ecs::{Transform3d, Water};
use se_matter::Library;

const DT: f32 = 1.0 / 60.0;

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z ^ (z >> 27)
    }

    fn below(&mut self, n: u64) -> usize {
        usize::try_from((self.next() >> 8) % n).unwrap()
    }

    /// Une valeur ordinaire, ou une folle une fois sur six.
    fn number(&mut self) -> f32 {
        const MAD: [f32; 9] = [
            0.0,
            -0.0,
            -3.0,
            1e-30,
            1e12,
            f32::MAX,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NAN,
        ];
        if self.below(6) == 0 {
            MAD[self.below(9)]
        } else {
            self.below(4000) as f32 / 200.0 - 5.0
        }
    }

    fn vector(&mut self) -> Vec3 {
        Vec3::new(self.number(), self.number(), self.number())
    }

    fn pose(&mut self) -> Transform3d {
        let mut t = Transform3d {
            translation: self.vector(),
            ..Transform3d::default()
        };
        if self.below(3) == 0 {
            t.rotation = self.vector();
            t.scale = self.vector();
        }
        t
    }
}

fn sound() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn random_world(dice: &mut Dice, file: &str) -> World {
    let mut world = World::new();
    world.insert_resource(WorldSounds::default());
    world.spawn((AudioListener::default(), dice.pose()));
    for _ in 0..4 {
        let emitter = AudioEmitter {
            volume: dice.number(),
            min_distance: dice.number(),
            max_distance: dice.number(),
            pitch: dice.number(),
            ..AudioEmitter::new(file)
        };
        world.spawn((emitter, dice.pose()));
    }
    for _ in 0..3 {
        let material = ["wood", "door", "concrete"][dice.below(3)].to_owned();
        let occluder = AudioOccluder {
            size: dice.vector(),
            material: (dice.below(2) == 0).then_some(material),
            absorption: (dice.below(2) == 0).then(|| dice.number()),
            gap: (dice.below(2) == 0).then(|| dice.number()),
        };
        world.spawn((occluder, dice.pose()));
    }
    let zone = ReverbZone {
        size: dice.vector() * 4.0,
        preset: ["auto", "cave", "room"][dice.below(3)].to_owned(),
        mix: (dice.below(2) == 0).then(|| dice.number()),
    };
    world.spawn((zone, dice.pose()));
    if dice.below(3) == 0 {
        let mut water: Water = serde_json::from_str(r#"{ "size": [1, 1] }"#).unwrap();
        water.size = [dice.number(), dice.number()];
        world.spawn((water, dice.pose()));
    }
    world
}

fn peak(audio: &mut AudioEngine, blocks: usize) -> f32 {
    let mut peak = 0.0_f32;
    audio.render_offline(blocks, |block| {
        for s in block {
            assert!(s.is_finite(), "échantillon {s}");
            peak = peak.max(s.abs());
        }
    });
    peak
}

#[test]
fn mad_values_never_reach_the_sound_card() {
    let assets = sound();
    let file = "audio/bounce.ogg";
    let tone: Vec<f32> = (0..24_000).map(|i| (i as f32 * 0.06).sin() * 0.3).collect();
    for seed in 0..15 {
        let mut dice = Dice(seed);
        let mut audio = AudioEngine::new_silent().unwrap();
        audio.set_listening([Listening::Headphones, Listening::Speakers][dice.below(2)]);
        let mut spatial = SpatialAudio::new();
        let started = Instant::now();
        for _ in 0..4 {
            let mut world = random_world(&mut dice, file);
            for _ in 0..5 {
                let body = |dice: &mut Dice| BodySpec {
                    material: "steel".to_owned(),
                    outline: Outline::Box(dice.vector()),
                    mass: (dice.below(2) == 0).then(|| dice.number()),
                    wall: (dice.below(3) == 0).then(|| dice.number()),
                    support: Support::Free,
                    fill: 0.0,
                };
                let bodies = [
                    (body(&mut dice), dice.number()),
                    (body(&mut dice), dice.number()),
                ];
                let (at, speed) = (dice.vector(), dice.number());
                let library = Library::builtin().unwrap();
                let kind = WorldSoundKind::Impact;
                if let Some(knock) = hear_knock(library, kind, bodies, at, speed, seed as u32) {
                    world.resource_mut::<WorldSounds>().push(knock);
                }
                spatial.sync(&mut world, &mut audio, &assets, DT);
                let peak = peak(&mut audio, 6);
                assert!(peak <= 1.0, "graine {seed} : crête {peak}");
            }
        }
        // Retour à une scène vide : un son ordinaire s'entend toujours.
        let mut calm = World::new();
        spatial.sync(&mut calm, &mut audio, &assets, DT);
        peak(&mut audio, 400);
        audio.play_pcm(Bus::Effects, &tone, 48_000).unwrap();
        let heard = peak(&mut audio, 60);
        assert!(heard > 0.05, "graine {seed} : moteur muet ({heard})");
        let spent = started.elapsed();
        assert!(spent < Duration::from_secs(8), "graine {seed} : {spent:?}");
    }
}

/// Une feuille d'un demi-millimètre qui tombe sonne comme une autre.
#[test]
fn a_sheet_thinner_than_a_millimetre_can_be_struck() {
    let library = Library::builtin().unwrap();
    let sheet = BodySpec {
        material: "steel".to_owned(),
        outline: Outline::Box(Vec3::new(0.3, 0.0005, 0.2)),
        mass: Some(0.24),
        wall: None,
        support: Support::Free,
        fill: 0.0,
    };
    let ground = BodySpec {
        material: "concrete".to_owned(),
        outline: Outline::Box(Vec3::new(20.0, 1.0, 20.0)),
        mass: None,
        wall: None,
        support: Support::Free,
        fill: 0.0,
    };
    let bodies = [(sheet, 1.0), (ground, 1.0)];
    let knock = hear_knock(library, WorldSoundKind::Impact, bodies, Vec3::ZERO, 3.0, 1).unwrap();
    assert!((30.0..110.0).contains(&knock.level), "{} dB", knock.level);
}

/// Décocher « en boucle » pendant que le son joue l'arrête à la fin.
#[test]
fn a_loop_switched_off_ends() {
    let mut audio = AudioEngine::new_silent().unwrap();
    let mut spatial = SpatialAudio::new();
    let mut world = World::new();
    let radio = world
        .spawn((
            AudioEmitter::new("audio/bounce.ogg"),
            Transform3d::default(),
        ))
        .id();
    let mut play = |world: &mut World, frames: usize| {
        for _ in 0..frames {
            spatial.sync(world, &mut audio, &sound(), DT);
            audio.render_silent(6);
        }
        audio.voice_count()
    };
    assert_eq!(play(&mut world, 120), 1);
    world.get_mut::<AudioEmitter>(radio).unwrap().looping = false;
    assert_eq!(play(&mut world, 240), 0);
}
