//! Tissu vivant (phase 189) : la carte graphique suit le processeur.
//!
//! Essais ignorés sans carte (lavapipe suffit), sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use glam::{Mat4, Vec3};
use se_cloth::living::trial::{Air, Measures, Runner};
use se_cloth::living::{Breeze, Cut, Drive, Fabric, GpuLoom, Loom, Shape, Wear, nearest, sheet};
use se_render::GpuContext;

fn gpu() -> Option<GpuContext> {
    match GpuContext::new_headless() {
        Ok(g) => Some(g),
        Err(e) => {
            assert!(
                std::env::var("SE_REQUIRE_GPU").is_err(),
                "GPU exigé (SE_REQUIRE_GPU) : {e}"
            );
            eprintln!("pas de GPU, test ignoré : {e}");
            None
        }
    }
}

fn runner() -> Runner {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/course.bin");
    Runner::read(&std::fs::read(path).unwrap()).unwrap()
}

/// Écart médian, et écart que 95 % des sommets ne dépassent pas (m).
fn apart(a: &[Vec3], b: &[Vec3]) -> (f32, f32) {
    let mut all: Vec<f32> = a.iter().zip(b).map(|(p, q)| p.distance(*q)).collect();
    all.sort_by(f32::total_cmp);
    (all[all.len() / 2], all[all.len() * 95 / 100])
}

#[test]
fn the_gpu_dresses_the_runner_like_the_cpu() {
    let Some(gpu) = gpu() else { return };
    let runner = runner();
    let breeze = Runner::breeze(Air::Headwind);
    for level in [0, 1] {
        let wears = runner.outfit(1).unwrap();
        let mut cpu = Loom::dressed(runner.body(), &wears, level, runner.bones(0));
        for piece in &mut cpu.pieces {
            piece.air = Some(breeze);
        }
        let mut loom = GpuLoom::new(&gpu);
        let id = loom
            .add(&gpu, Some(runner.body()), &wears, vec![None, None])
            .unwrap()
            .unwrap();
        for n in 1..=2 - level {
            let bones = runner.bones(n * 2);
            if n == 1 {
                loom.frame(&gpu, &[drive(id, runner.bones(0), level, breeze)], 0);
            }
            cpu.follow(&wears, 14, bones);
            loom.frame(&gpu, &[drive(id, bones, level, breeze)], 14);
            for (k, piece) in cpu.pieces.iter().enumerate() {
                let found = loom.read(&gpu, id, k).unwrap().unwrap();
                let (mean, most) = apart(&piece.x, &found.x);
                eprintln!(
                    "niveau {level}, image {n}, pièce {k} : {:.3} mm au milieu, {:.2} pour 95 %",
                    mean * 1000.0,
                    most * 1000.0
                );
                // Un appui sur une arête choisit l'une ou l'autre face selon l'arrondi.
                assert!(mean < 1e-4 && most < 5e-3, "{mean} {most}");
            }
        }
    }
}

/// Ourlets, écarts et passage de la fiche `14_tissu.md`, tolérances de la feuille de route.
fn like_the_reference(m: &Measures) {
    let near = |name: &str, found: f32, wanted: f32, tolerance: f32| {
        assert!(
            (found - wanted).abs() <= tolerance,
            "{name} : {found:.3}, attendu {wanted} à {tolerance} près ({m:?})"
        );
    };
    near("ourlet du dos", m.back_hem[0], 0.886, 0.02);
    near("montée de l'ourlet du dos", m.back_hem[1], 0.121, 0.02);
    near("battements", m.beats, 2.0, 0.0);
    near("ourlet de devant", m.front_hem[0], 0.854, 0.02);
    near("montée de l'ourlet de devant", m.front_hem[1], 0.119, 0.02);
    near("écart du dos", m.gaps[1], 0.033, 0.01);
    near("écart du bas du dos", m.low_back, 0.071, 0.02);
    near("ventre", m.belly, 0.003, 0.01);
    near("allongement", m.stretch, 0.15, 0.05);
    assert!(m.deepest > -0.002, "le tissu entre dans le corps : {m:?}");
}

#[test]
fn the_runner_wears_his_clothes_like_the_reference() {
    let runner = runner();
    let [windy, calm] = std::thread::scope(|s| {
        [Air::Headwind, Air::Calm]
            .map(|air| {
                let runner = &runner;
                s.spawn(move || {
                    runner
                        .run(air, 12, [0, 0], |loom, wears, steps, bones| {
                            loom.follow(wears, steps, bones);
                        })
                        .unwrap()
                })
            })
            .map(|run| run.join().unwrap())
    });
    like_the_reference(&windy);
    like_the_reference(&calm);
    // Courir dans l'air calme ou sur place face au vent, c'est la même chose.
    for (a, b) in [
        (windy.back_hem, calm.back_hem),
        (windy.front_hem, calm.front_hem),
    ] {
        assert!((a[0] - b[0]).abs() < 0.02, "{windy:?} {calm:?}");
    }
}

#[test]
fn the_gpu_runner_wears_them_the_same() {
    let Some(gpu) = gpu() else { return };
    let runner = runner();
    let mut loom = GpuLoom::new(&gpu);
    let mut id = None;
    let found = runner
        .run(Air::Headwind, 8, [0, 0], |cpu, wears, steps, bones| {
            let air = cpu.pieces[0].air.unwrap();
            let id = *id.get_or_insert_with(|| {
                let id = loom
                    .add(&gpu, Some(runner.body()), wears, vec![None, None])
                    .unwrap()
                    .unwrap();
                loom.frame(&gpu, &[drive(id, runner.bones(0), 0, air)], 0);
                id
            });
            loom.frame(&gpu, &[drive(id, bones, 0, air)], steps);
            for k in 0..2 {
                let s = loom.read(&gpu, id, k).unwrap().unwrap();
                cpu.copy_state(k, &s.x, &s.v, [&s.skin, &s.limb]);
            }
        })
        .unwrap();
    like_the_reference(&found);
}

fn drive(id: se_cloth::living::OutfitId, bones: &[Mat4], level: usize, air: Breeze) -> Drive<'_> {
    Drive {
        id,
        bones,
        pieces: vec![(level, Some(air)); 2],
        shift: Vec3::ZERO,
        reset: false,
        pull: 0.0,
        quiet: 0,
    }
}

#[test]
fn the_gpu_waves_the_flag_like_the_cpu() {
    let Some(gpu) = gpu() else { return };
    let (points, faces) = sheet([1.5, 1.0], [9, 6]);
    let shape = Arc::new(
        Shape::new(
            "drapeau",
            Fabric::named("polyester").unwrap(),
            &points,
            &faces,
            |_| (Cut::Along(Vec3::X), 1.0),
            2,
            |p| if p.x < 1e-4 { 1.0 } else { 0.0 },
        )
        .unwrap(),
    );
    let wear = Wear::new(Arc::clone(&shape), None, None, None);
    let bones = [Mat4::from_translation(Vec3::new(0.0, 5.0, 0.0))];
    let mut air = Breeze::even(Vec3::new(7.0, 0.5, 1.0));
    air.flutter = 1.5;
    let mut cpu = Loom::new(None);
    let mut piece = se_cloth::living::Piece::worn(&wear, 2, &bones);
    piece.air = Some(air);
    cpu.add(piece);
    let mut loom = GpuLoom::new(&gpu);
    let id = loom
        .add(&gpu, None, std::slice::from_ref(&wear), vec![None])
        .unwrap()
        .unwrap();
    for n in 0..6 {
        let steps = if n == 0 { 0 } else { 14 };
        cpu.follow(std::slice::from_ref(&wear), steps, &bones);
        let mut drive = drive(id, &bones, 2, air);
        drive.pieces.truncate(1);
        loom.frame(&gpu, &[drive], steps);
        for _ in 0..steps {
            air.advance(se_cloth::living::STEP);
        }
        let found = loom.read(&gpu, id, 0).unwrap().unwrap();
        let (mean, most) = apart(&cpu.pieces[0].x, &found.x);
        eprintln!(
            "image {n} : {:.3} mm, {:.2} mm",
            mean * 1000.0,
            most * 1000.0
        );
        assert!(mean < 2e-4, "{mean}");
    }
}

/// Où la droite partant de `from` vers `to` perce un triangle (distance signée).
fn pierced(from: Vec3, to: Vec3, [a, b, c]: [Vec3; 3]) -> Option<f32> {
    let (ab, ac) = (b - a, c - a);
    let h = to.cross(ac);
    let det = ab.dot(h);
    if det.abs() < 1e-12 {
        return None;
    }
    let s = from - a;
    let u = s.dot(h) / det;
    let q = s.cross(ab);
    let v = to.dot(q) / det;
    (u >= 0.0 && v >= 0.0 && u + v <= 1.0).then(|| ac.dot(q) / det)
}

/// Sommets du short posés sur le t-shirt au lieu d'être dessous : en s'éloignant de la peau on ne
/// croise plus le t-shirt, en y revenant on le croise.
fn over_the_shirt(loom: &Loom, skin: &[Vec3]) -> usize {
    let (short, shirt) = (&loom.pieces[0], &loom.pieces[1]);
    let body = loom.body.as_ref().unwrap();
    let panels: Vec<[Vec3; 3]> = (shirt.shape.levels[shirt.level].panels.iter())
        .map(|p| p.corners.map(|i| shirt.x[i as usize]))
        .collect();
    let low = shirt.x.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    (short.x.iter().filter(|p| p.y > low))
        .filter(|p| {
            let faces = (body.faces.iter()).map(|f| f.map(|i| skin[i as usize]));
            let close = faces
                .filter(|t| t[0].distance_squared(**p) < 0.01)
                .min_by(|a, b| {
                    let away = |t: &[Vec3; 3]| nearest(**p, *t).0.distance(**p);
                    away(a).total_cmp(&away(b))
                });
            let Some([a, b, c]) = close else { return false };
            let out = (b - a).cross(c - a).normalize_or_zero();
            let hits: Vec<f32> = (panels.iter())
                .filter(|t| t[0].distance_squared(**p) < 0.0144)
                .filter_map(|t| pierced(**p, out, *t))
                .collect();
            hits.iter().all(|h| *h < 0.0) && hits.iter().any(|h| *h > -0.05)
        })
        .count()
}

/// Le short reste sous le t-shirt pendant la course : 1 sommet sur 100 au plus par-dessus, en
/// moyenne, près de l'ourlet.
#[test]
fn the_short_stays_under_the_shirt() {
    let runner = runner();
    let wears = runner.outfit(1).unwrap();
    let mut loom = Loom::dressed(runner.body(), &wears, 1, runner.bones(0));
    for piece in &mut loom.pieces {
        piece.air = Some(Runner::breeze(Air::Headwind));
    }
    let mut over = Vec::new();
    for n in 1..=150 {
        let bones = runner.bones(n * 2);
        loom.follow(&wears, 15, bones);
        if n > 40 && n % 5 == 0 {
            over.push(over_the_shirt(&loom, &runner.body().posed(bones).0));
        }
    }
    let mean = over.iter().sum::<usize>() as f32 / over.len() as f32;
    let share = mean / loom.pieces[0].x.len() as f32;
    assert!(
        share < 0.01,
        "{:.1} % du short dehors : {over:?}",
        share * 100.0
    );
}
