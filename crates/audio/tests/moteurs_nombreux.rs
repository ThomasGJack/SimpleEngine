//! Beaucoup de voitures à la fois : coût du calcul des moteurs, Doppler et silence d'une
//! voiture garée.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use glam::{DVec3, Vec3};
use se_audio::motor::spectrum_peak;
use se_audio::{
    AudioEngine, ENGINE_SOUND_PRESETS, EngineDrive, EngineSound, Listener, Listening, SpatialAudio,
    TyreGround, TyreNoise,
};
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;

const RATE: usize = 48_000;
const DT: f32 = 0.05;

struct Stage {
    world: World,
    audio: AudioEngine,
    spatial: SpatialAudio,
}

impl Stage {
    fn new() -> Self {
        let mut audio = AudioEngine::new_silent().unwrap();
        audio.set_listening(Listening::Speakers);
        let mut spatial = SpatialAudio::new();
        spatial.listen_from(Some(Listener::new(Vec3::ZERO, Vec3::X)));
        Self {
            world: World::new(),
            audio,
            spatial,
        }
    }

    fn car(&mut self, preset: &str, at: Vec3) -> Entity {
        let design = Arc::new(EngineSound::preset(preset).unwrap());
        let drive = EngineDrive {
            rpm: 0.6 * design.redline_rpm,
            load: 0.9,
            speed: 25.0,
            ..EngineDrive::idle(design)
        };
        self.world
            .spawn((drive, Transform3d::at(at.as_dvec3())))
            .id()
    }

    /// Une image : le temps passé à préparer et à calculer, et le son (gauche).
    fn frame(&mut self, out: &mut Vec<f32>) -> (f32, f32) {
        let start = Instant::now();
        let report = self
            .spatial
            .sync(&mut self.world, &mut self.audio, Path::new("."), DT);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        let sync = start.elapsed().as_secs_f32();
        let start = Instant::now();
        let mut n = 0;
        let blocks = (DT * RATE as f32) as usize / 128;
        self.audio.render_offline(blocks.max(1), |block| {
            for [l, _] in block.as_chunks::<2>().0 {
                out.push(*l);
                n += 1;
            }
        });
        (
            sync,
            start.elapsed().as_secs_f32() / (n as f32 / RATE as f32),
        )
    }
}

fn level(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// Mesure : `cargo test -p se_audio --release --test moteurs_nombreux -- --ignored --nocapture`.
#[test]
#[ignore = "mesure, à lancer en version optimisée"]
fn cost_of_many_engines() {
    for (count, skids) in [
        (1, 0),
        (1, 1),
        (8, 0),
        (8, 8),
        (32, 0),
        (32, 32),
        (100, 0),
        (300, 0),
    ] {
        let mut stage = Stage::new();
        for i in 0..count {
            let name = ENGINE_SOUND_PRESETS[i % ENGINE_SOUND_PRESETS.len()].0;
            let a = i as f32 * 2.4;
            let r = 6.0 + 3.0 * (i as f32).sqrt() * 3.0;
            let car = stage.car(name, Vec3::new(a.cos() * r, 0.0, a.sin() * r));
            if i < skids {
                let mut drive = stage.world.get_mut::<EngineDrive>(car).unwrap();
                drive.tyres = [TyreNoise {
                    slide: 7.0,
                    load: 1.0,
                    loose: 1.0,
                    ground: TyreGround::Asphalt,
                }; 4];
            }
        }
        let mut out = Vec::new();
        for _ in 0..10 {
            stage.frame(&mut out);
        }
        let (mut sync, mut cpu) = (0.0, 0.0);
        for _ in 0..40 {
            let (s, c) = stage.frame(&mut out);
            sync += s / 40.0;
            cpu += c / 40.0;
        }
        println!(
            "{count} voitures dont {skids} en dérapage : image {:.3} ms, fil du son {:.1} % d'un cœur",
            sync * 1000.0,
            cpu * 100.0
        );
    }
}

#[test]
fn a_hundred_engines_stay_under_the_ceiling() {
    let mut stage = Stage::new();
    for i in 0..100 {
        let a = i as f32 * 2.4;
        stage.car("sportive", Vec3::new(a.cos() * 9.0, 0.0, a.sin() * 9.0));
    }
    let mut out = Vec::new();
    for _ in 0..20 {
        stage.frame(&mut out);
    }
    let peak = out.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
    assert!(peak <= 1.0 && out.iter().all(|s| s.is_finite()), "{peak}");
    assert!(level(&out[out.len() / 2..]) > 0.02);
}

/// Une voiture qui passe à 40 m/s : plus aiguë en venant, plus grave en partant, dans le rapport
/// (343 + v) / (343 − v).
#[test]
fn a_passing_car_drops_in_pitch() {
    let mut stage = Stage::new();
    let car = stage.car("berline", Vec3::new(3.0, 0.0, -90.0));
    let speed = 40.0;
    let (mut coming, mut leaving) = (Vec::new(), Vec::new());
    let mut z = -90.0_f64;
    while z < 90.0 {
        z += f64::from(speed * DT);
        stage
            .world
            .entity_mut(car)
            .insert(Transform3d::at(DVec3::new(3.0, 0.0, z)));
        let mut skip = Vec::new();
        let out = if (-75.0..-25.0).contains(&z) {
            &mut coming
        } else if (25.0..75.0).contains(&z) {
            &mut leaving
        } else {
            &mut skip
        };
        stage.frame(out);
    }
    let design = EngineSound::preset("berline").unwrap();
    let firing = design.firing_hz(0.6 * design.redline_rpm);
    let find = |s: &[f32]| spectrum_peak(s, RATE as u32, firing * 0.8, firing * 1.25).hz;
    let (up, down) = (find(&coming) / firing, find(&leaving) / firing);
    let (want_up, want_down) = (343.0 / (343.0 - speed), 343.0 / (343.0 + speed));
    assert!((up / want_up - 1.0).abs() < 0.02, "{up} contre {want_up}");
    assert!(
        (down / want_down - 1.0).abs() < 0.02,
        "{down} contre {want_down}"
    );
}

#[test]
fn a_stopped_engine_fades_out() {
    let mut stage = Stage::new();
    let car = stage.car("muscle", Vec3::new(0.0, 0.0, -5.0));
    let mut out = Vec::new();
    for _ in 0..10 {
        stage.frame(&mut out);
    }
    assert!(level(&out[out.len() / 2..]) > 0.01);
    stage.world.entity_mut(car).remove::<EngineDrive>();
    for _ in 0..30 {
        out.clear();
        stage.frame(&mut out);
    }
    assert!(level(&out) < 1e-3, "{}", level(&out));
}
