//! Phase 174 : gravats sur la carte graphique. Demande un GPU ; sans GPU : ignoré, sauf si
//! `SE_REQUIRE_GPU=1`.
#![allow(clippy::unwrap_used)]

use glam::{Quat, Vec3};
use se_render::GpuContext;
use se_render::rubble::{Piece, PieceSample, RubbleFrame, RubblePool, RubbleRoom, RubbleSolid};

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless() {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            let need = std::env::var("SE_REQUIRE_GPU").is_ok_and(|v| v == "1");
            assert!(!need, "GPU requis : {e}");
            eprintln!("ignoré : {e}");
            None
        }
    }
}

const DT: f32 = 1.0 / 60.0;

fn room(pieces: u32, reach: f32) -> RubbleRoom {
    RubbleRoom {
        pieces,
        reach,
        floor: [33, 33],
        floor_corner: Vec3::new(-16.0, 0.0, -16.0),
        floor_step: 1.0,
        friction: 0.6,
        gravity: 9.81,
    }
}

fn piece(at: Vec3, half: Vec3) -> Piece {
    Piece {
        at,
        turn: Quat::IDENTITY,
        half,
        velocity: Vec3::ZERO,
        spin: Vec3::ZERO,
        density: 2300.0,
    }
}

struct Scene<'a> {
    gpu: &'a GpuContext,
    pool: RubblePool,
}

impl<'a> Scene<'a> {
    fn new(
        gpu: &'a GpuContext,
        room: RubbleRoom,
        solids: &[RubbleSolid],
        births: &[Piece],
    ) -> Self {
        let mut pool = RubblePool::new(gpu, room).unwrap();
        let floor = vec![0.0; 33 * 33];
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let frame = RubbleFrame {
            dt: 0.0,
            floor: &floor,
            solids: Some(solids),
            births,
        };
        pool.advance(gpu, &mut encoder, &frame);
        gpu.queue.submit([encoder.finish()]);
        Self { gpu, pool }
    }

    fn run(&mut self, seconds: f32) -> Vec<PieceSample> {
        for _ in 0..(seconds / DT).round() as u32 {
            let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
            let frame = RubbleFrame {
                dt: DT,
                floor: &[],
                solids: None,
                births: &[],
            };
            self.pool.advance(self.gpu, &mut encoder, &frame);
            self.gpu.queue.submit([encoder.finish()]);
        }
        self.pool.read(self.gpu).unwrap()
    }
}

/// Le point le plus bas d'un morceau.
fn lowest(p: &PieceSample) -> f32 {
    let m = glam::Mat3::from_quat(p.turn);
    p.at.y - (m.row(1).abs().dot(p.half))
}

#[test]
fn a_falling_piece_follows_the_law() {
    let Some(gpu) = gpu() else { return };
    let half = Vec3::new(0.1, 0.15, 0.2);
    let mut one = piece(Vec3::Y * 20.0, half);
    one.velocity = Vec3::X * 2.0;
    let mut scene = Scene::new(&gpu, room(4, 0.3), &[], &[one]);
    let p = scene.run(1.0)[0];
    assert!((p.at.y - (20.0 - 0.5 * 9.81)).abs() < 0.02, "{p:?}");
    assert!((p.at.x - 2.0).abs() < 1e-3, "{p:?}");
}

#[test]
fn a_stack_stays_up() {
    let Some(gpu) = gpu() else { return };
    let half = Vec3::splat(0.25);
    let births: Vec<Piece> = (0..5)
        .map(|i| piece(Vec3::Y * (0.25 + 0.5 * i as f32), half))
        .collect();
    let mut scene = Scene::new(&gpu, room(16, 0.45), &[], &births);
    let end = scene.run(10.0);
    for (p, b) in end.iter().zip(&births) {
        assert!(p.at.distance(b.at) < 0.02, "{end:#?}");
        assert!(p.velocity.length() < 0.01, "{p:?}");
    }
}

#[test]
fn a_slope_holds_below_the_friction_angle_only() {
    let Some(gpu) = gpu() else { return };
    let run = |angle: f32| {
        let turn = Quat::from_rotation_z(angle);
        let slope = RubbleSolid {
            at: Vec3::Y * 5.0,
            turn,
            half: Vec3::new(8.0, 0.5, 4.0),
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
        };
        let half = Vec3::new(0.2, 0.1, 0.2);
        let mut p = piece(slope.at + turn * Vec3::Y * 0.6, half);
        p.turn = turn;
        let mut scene = Scene::new(&gpu, room(4, 0.31), &[slope], &[p]);
        scene.run(2.0)[0].at.distance(p.at)
    };
    // Frottement 0,6 : il glisse au-delà de 31°.
    let (held, slid) = (run(28f32.to_radians()), run(34f32.to_radians()));
    assert!(held < 0.01, "{held}");
    // g (sin a − µ cos a) t² / 2
    let expected = 9.81 * (34f32.to_radians().sin() - 0.6 * 34f32.to_radians().cos()) * 2.0;
    assert!((slid / expected - 1.0).abs() < 0.05, "{slid} {expected}");
}

#[test]
fn a_shock_keeps_the_momentum() {
    let Some(gpu) = gpu() else { return };
    let mut still = room(8, 0.4);
    still.gravity = 0.0;
    let mut a = piece(Vec3::new(-1.0, 5.0, 0.0), Vec3::splat(0.2));
    a.velocity = Vec3::X * 6.0;
    let mut b = piece(Vec3::new(1.0, 5.07, 0.05), Vec3::new(0.1, 0.2, 0.15));
    b.velocity = Vec3::NEG_X;
    b.turn = Quat::from_rotation_y(0.5);
    let mass = |p: &Piece| 8.0 * p.half.element_product() * p.density;
    let before = a.velocity * mass(&a) + b.velocity * mass(&b);
    let mut scene = Scene::new(&gpu, still, &[], &[a, b]);
    let end = scene.run(1.0);
    let after = end[0].velocity * mass(&a) + end[1].velocity * mass(&b);
    assert!(end[0].velocity.x < 5.0, "ils se sont touchés : {end:?}");
    assert!(
        (after - before).length() < 0.002 * before.length(),
        "{before} {after}"
    );
}

#[test]
fn a_heap_comes_to_rest_without_sinking() {
    let Some(gpu) = gpu() else { return };
    let mut luck = 7u32;
    let mut next = || {
        luck = luck.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (luck >> 8) as f32 / (1u32 << 24) as f32
    };
    let births: Vec<Piece> = (0..2000)
        .map(|i| {
            let half = Vec3::new(
                0.05 + 0.1 * next(),
                0.05 + 0.05 * next(),
                0.05 + 0.1 * next(),
            );
            let (x, z, y) = (i % 10, i / 10 % 10, i / 100);
            let at = Vec3::new(
                x as f32 * 0.4 - 2.0,
                1.0 + y as f32 * 0.4,
                z as f32 * 0.4 - 2.0,
            );
            let turn = Quat::from_euler(
                glam::EulerRot::XYZ,
                6.0 * next(),
                6.0 * next(),
                6.0 * next(),
            );
            Piece {
                turn,
                ..piece(at, half)
            }
        })
        .collect();
    let mut scene = Scene::new(&gpu, room(2000, 0.24), &[], &births);
    let end = scene.run(10.0);
    let sunk = end.iter().map(|p| -lowest(p)).fold(0.0, f32::max);
    let mut speeds: Vec<f32> = end.iter().map(|p| p.velocity.length()).collect();
    speeds.sort_by(f32::total_cmp);
    let high = end.iter().map(|p| p.at.y).fold(0.0, f32::max);
    eprintln!(
        "enfoncement {sunk}, vitesse médiane {}, 99 % {}, max {}, hauteur {high}",
        speeds[1000], speeds[1980], speeds[1999]
    );
    assert!(end.iter().all(|p| p.at.is_finite()));
    assert!(sunk < 0.02, "{sunk}");
    assert!(speeds[1980] < 0.05, "{}", speeds[1980]);
    // Un vrai tas, pas une couche : ils se portent les uns les autres.
    assert!(high > 0.5, "{high}");
}

/// Dessine un tas dans la scène : il se voit, et son ombre tombe à côté de lui.
#[test]
fn a_heap_is_drawn_with_its_shadow() {
    use se_render::rubble::RubbleView;
    use se_render::{Camera3d, DirectionalLight, Frame3d, ModelData, ModelInstance, PostSettings};

    let (width, height) = (960usize, 540usize);
    let mut r = match se_render::OffscreenRenderer::new(width as u32, height as u32) {
        Ok(r) => r,
        Err(e) => {
            assert!(
                !std::env::var("SE_REQUIRE_GPU").is_ok_and(|v| v == "1"),
                "{e}"
            );
            return;
        }
    };
    let ground = r
        .load_model(&ModelData::plane(200.0, [0.45, 0.45, 0.45, 1.0]))
        .unwrap();
    let stone = r
        .load_model(&ModelData::cube(1.0, [0.6, 0.55, 0.5, 1.0]))
        .unwrap();
    let births: Vec<Piece> = (0..900)
        .map(|i| {
            let (x, y, z) = (i % 9, i / 81, (i / 9) % 9);
            let at = Vec3::new(x as f32 - 4.0, 1.0 + y as f32, z as f32 - 4.0) * 0.3;
            let size = 0.06 + 0.05 * ((i * 37 % 100) as f32 / 100.0);
            Piece {
                turn: Quat::from_rotation_y(i as f32) * Quat::from_rotation_x(i as f32 * 0.7),
                ..piece(at, Vec3::new(size, size * 0.8, size * 1.2))
            }
        })
        .collect();
    let floor = vec![0.0; 33 * 33];
    let view = RubbleView {
        corner: Vec3::ZERO,
        look: stone,
        patch: 1.0,
        broken: 1.0,
    };
    let mut shot = |shown: bool| {
        if shown {
            for k in 0..150 {
                let frame = RubbleFrame {
                    dt: DT,
                    floor: if k == 0 { &floor } else { &[] },
                    solids: None,
                    births: if k == 0 { &births } else { &[] },
                };
                let (gpu, renderer) = r.gpu_and_renderer_3d().unwrap();
                assert!(renderer.advance_rubble(gpu, 1, room(1000, 0.2), &view, &frame));
            }
        }
        let instances = [ModelInstance::new(ground, glam::Mat4::IDENTITY)];
        let camera = Camera3d::look_at(Vec3::new(0.0, 2.2, 6.0), Vec3::Y * 0.4);
        let mut post = PostSettings::default();
        post.exposure.auto = false;
        let frame = Frame3d {
            post,
            light: DirectionalLight {
                direction: Vec3::new(1.0, -0.8, -0.3).normalize(),
                ..DirectionalLight::default()
            },
            ..Frame3d::new(camera, &instances)
        };
        let image = r.render_3d(&frame).unwrap();
        if shown && let Ok(dir) = std::env::var("SE_SHOT_DIR") {
            let path = std::path::Path::new(&dir).join("gravats.png");
            std::fs::write(path, image.to_png().unwrap()).unwrap();
        }
        let pixels = image.rgba().as_chunks::<4>().0;
        pixels.iter().map(|p| i32::from(p[1])).collect::<Vec<_>>()
    };
    let (bare, heap) = (shot(false), shot(true));
    let count = |test: fn(i32) -> bool| {
        (bare.iter().zip(&heap))
            .filter(|(a, b)| test(*b - *a))
            .count()
    };
    let changed = count(|d| d.abs() > 8);
    assert!(changed > width * height / 40, "{changed} pixels changés");
    // L'ombre, sur le sol à droite du tas : une bande plus sombre qu'avant.
    let row = height * 6 / 10;
    let dark = (width / 2..width)
        .filter(|x| heap[row * width + x] < bare[row * width + x] - 20)
        .count();
    assert!(dark > 30, "{dark} pixels d'ombre");
}
