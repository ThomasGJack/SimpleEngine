//! Validation du tissu (phase 32) : inférence NeDO contre PyTorch, WGSL contre CPU sur un
//! carré qui tombe, et tissu qui ne traverse pas une capsule du corps.
//!
//! Tests GPU ignorés sans carte (lavapipe suffit), sauf si `SE_REQUIRE_GPU=1`.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::{DVec3, Vec3};
use se_cloth::{
    Capsule, ClothModel, ClothParams, CpuCloth, Csr, GpuCloth, NedoHistory, NedoWeights,
    SolverKind, forward_cpu,
};
use se_render::GpuContext;
use serde_json::Value;

fn root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn weights() -> NedoWeights {
    NedoWeights::from_file(root().join("assets/nedo/nedo-2026-12-05.senedo")).unwrap()
}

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

fn vec3s(v: &Value) -> Vec<DVec3> {
    let f: Vec<f64> = v
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    f.chunks(3).map(|c| DVec3::new(c[0], c[1], c[2])).collect()
}

#[test]
fn cpu_inference_matches_pytorch_reference() {
    let w = weights();
    let text = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/nedo_reference.json"),
    )
    .unwrap();
    let r: Value = serde_json::from_str(&text).unwrap();
    let n = r["vertices"].as_u64().unwrap() as usize;
    let mut neighbors = Csr {
        ptr: vec![0],
        items: Vec::new(),
    };
    for row in r["neighbors"].as_array().unwrap() {
        for j in row.as_array().unwrap() {
            neighbors.items.push(j.as_u64().unwrap() as u32);
        }
        neighbors.ptr.push(neighbors.items.len() as u32);
    }
    let mut pinned = vec![false; n];
    for p in r["pinned"].as_array().unwrap() {
        pinned[p.as_u64().unwrap() as usize] = true;
    }
    let mut worst = 0.0f64;
    for step in r["steps"].as_array().unwrap() {
        let ls: Vec<f64> = step["log_scale"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect();
        let history = NedoHistory {
            last_gradient: vec3s(&step["last_gradient"]),
            last_update: vec3s(&step["last_update"]),
            log_scale: [ls[0], ls[1], ls[2]],
        };
        let out = forward_cpu(&w, &neighbors, &vec3s(&step["gradient"]), &history, &pinned);
        let expected = vec3s(&step["update"]);
        let scale = expected
            .iter()
            .map(|e| e.abs().max_element())
            .fold(0.0, f64::max);
        for (a, b) in out.update.iter().zip(&expected) {
            worst = worst.max((*a - *b).abs().max_element() / scale);
        }
        for (a, b) in out
            .log_scale
            .iter()
            .zip(step["new_log_scale"].as_array().unwrap())
        {
            assert!(
                (a - b.as_f64().unwrap()).abs() < 1e-4,
                "log_scale {a} / {b}"
            );
        }
    }
    assert!(worst < 1e-4, "écart relatif à PyTorch : {worst}");
}

fn compare_gpu_cpu(solver: SolverKind, substeps: u32) {
    let Some(gpu) = gpu() else { return };
    let model = ClothModel::square(0.5, 8, 1.0, true).unwrap();
    let params = ClothParams {
        solver,
        ..ClothParams::default()
    };
    let w = (solver == SolverKind::Nedo).then(weights);
    let mut cpu = CpuCloth::new(model.clone(), params, w.clone());
    let gpu_cloth = GpuCloth::new(&gpu, &model, params, w.as_ref(), None).unwrap();
    assert_eq!(cpu.uses_nedo(), gpu_cloth.uses_nedo());
    let pins: Vec<Vec3> = (0..model.vertex_count())
        .filter(|&i| model.pinned[i])
        .map(|i| model.rest[i])
        .collect();
    for _ in 0..substeps {
        cpu.step(&pins, &[]);
    }
    gpu_cloth.step(&gpu, substeps, &pins, &[]);
    let g = gpu_cloth.positions(&gpu).unwrap();
    let c = cpu.positions();
    let moved = c
        .iter()
        .zip(&model.rest)
        .map(|(a, b)| a.distance(*b))
        .fold(0.0f32, f32::max);
    assert!(moved > 1e-5, "le tissu n'a pas bougé ({moved})");
    let worst = g
        .iter()
        .zip(&c)
        .map(|(a, b)| a.distance(*b))
        .fold(0.0f32, f32::max);
    eprintln!("{solver:?} : déplacement max {moved:.3e} m, écart WGSL/CPU {worst:.3e} m");
    assert!(worst < 1e-4, "écart WGSL / CPU : {worst} m");
}

#[test]
fn wgsl_matches_cpu_classic_square() {
    compare_gpu_cpu(SolverKind::Classique, 20);
}

#[test]
fn wgsl_matches_cpu_nedo_square() {
    compare_gpu_cpu(SolverKind::Nedo, 20);
}

fn drape(solver: SolverKind) -> f32 {
    let model = ClothModel::square(0.6, 10, 1.0, false).unwrap();
    let capsule = Capsule {
        a: Vec3::new(-0.5, 0.85, 0.0),
        b: Vec3::new(0.5, 0.85, 0.0),
        radius: 0.1,
    };
    let params = ClothParams {
        solver,
        ..ClothParams::default()
    };
    let w = (solver == SolverKind::Nedo).then(weights);
    let mut cpu = CpuCloth::new(model, params, w);
    let mut worst = f32::MAX;
    for _ in 0..300 {
        cpu.step(&[], &[capsule]);
        for p in cpu.positions() {
            worst = worst.min(capsule.distance(p));
        }
    }
    // Le tissu est bien tombé sur la capsule (le centre repose dessus).
    let lowest = cpu.positions().iter().map(|p| p.y).fold(f32::MAX, f32::min);
    assert!(lowest < 0.9, "le tissu n'est pas tombé (y min {lowest})");
    worst
}

#[test]
fn cloth_does_not_cross_capsule() {
    for solver in [SolverKind::Classique, SolverKind::Nedo] {
        let worst = drape(solver);
        eprintln!("{solver:?} : distance min à la capsule {worst:.4} m");
        assert!(worst > -1e-3, "{solver:?} : le tissu traverse ({worst} m)");
    }
}

#[test]
fn gpu_cloth_does_not_cross_capsule() {
    let Some(gpu) = gpu() else { return };
    let model = ClothModel::square(0.6, 10, 1.0, false).unwrap();
    let capsule = Capsule {
        a: Vec3::new(-0.5, 0.85, 0.0),
        b: Vec3::new(0.5, 0.85, 0.0),
        radius: 0.1,
    };
    let w = weights();
    let cloth = GpuCloth::new(&gpu, &model, ClothParams::default(), Some(&w), None).unwrap();
    let mut worst = f32::MAX;
    for _ in 0..30 {
        cloth.step(&gpu, 10, &[], &[capsule]);
        for p in cloth.positions(&gpu).unwrap() {
            worst = worst.min(capsule.distance(p));
        }
    }
    eprintln!("GPU NeDO : distance min à la capsule {worst:.4} m");
    assert!(worst > -1e-3, "le tissu traverse ({worst} m)");
}

/// Drapeau vertical de `size` m, attaché par le bord x = 0.
fn flag(size: [f32; 2], cells: [u32; 2]) -> ClothModel {
    let mut positions = Vec::new();
    for j in 0..=cells[1] {
        for i in 0..=cells[0] {
            positions.push(Vec3::new(
                size[0] * i as f32 / cells[0] as f32,
                -size[1] * j as f32 / cells[1] as f32,
                0.0,
            ));
        }
    }
    let row = cells[0] + 1;
    let indices: Vec<u32> = (0..cells[1])
        .flat_map(|j| (0..cells[0]).map(move |i| j * row + i))
        .flat_map(|a| [a, a + row, a + 1, a + 1, a + row, a + row + 1])
        .collect();
    ClothModel::new("drapeau", &positions, &indices, |p| p.x <= 1e-4).unwrap()
}

fn flag_params() -> ClothParams {
    ClothParams {
        density: 0.12,
        tri_ke: 400.0,
        tri_ka: 400.0,
        iterations: 16,
        solver: SolverKind::Classique,
        ..ClothParams::default()
    }
}

#[test]
fn wgsl_matches_cpu_in_the_wind() {
    let Some(gpu) = gpu() else { return };
    let model = flag([0.8, 0.5], [8, 5]);
    let mut cpu = CpuCloth::new(model.clone(), flag_params(), None);
    let mut on_gpu = GpuCloth::new(&gpu, &model, flag_params(), None, None).unwrap();
    let pins: Vec<Vec3> = (0..model.vertex_count())
        .filter(|&i| model.pinned[i])
        .map(|i| model.rest[i])
        .collect();
    let air = se_cloth::ClothAir {
        wind: Vec3::new(4.0, 0.0, 6.0),
        flutter: 0.8,
        time: 12.3,
        ..se_cloth::ClothAir::default()
    };
    cpu.set_air(Some(air));
    on_gpu.set_air(Some(air));
    for _ in 0..30 {
        cpu.step(&pins, &[]);
    }
    on_gpu.step(&gpu, 30, &pins, &[]);
    let worst = on_gpu
        .positions(&gpu)
        .unwrap()
        .iter()
        .zip(&cpu.positions())
        .map(|(a, b)| a.distance(*b))
        .fold(0.0f32, f32::max);
    assert!(worst < 1e-3, "écart WGSL / CPU : {worst} m");
}

/// Un drapeau pend sans vent, se tend sous le vent et du côté où l'air va, et bat.
#[test]
fn a_flag_hangs_then_streams_downwind() {
    let model = flag([1.5, 1.0], [12, 8]);
    let pins: Vec<Vec3> = (0..model.vertex_count())
        .filter(|&i| model.pinned[i])
        .map(|i| model.rest[i])
        .collect();
    let run = |speed: f32| {
        let mut cloth = CpuCloth::new(model.clone(), flag_params(), None);
        // Un tissu parfaitement plat ne plie pas : il part un peu froissé.
        let creased: Vec<Vec3> = model
            .rest
            .iter()
            .map(|p| *p + Vec3::Z * 0.03 * p.x * (7.0 * p.x + 5.0 * p.y).sin())
            .collect();
        cloth.set_positions(&creased);
        let heading = Vec3::new(0.6, 0.0, 0.8);
        let (mut mean, mut low, mut high) = (Vec3::ZERO, f32::MAX, f32::MIN);
        let mut stretch = 0.0f32;
        for n in 0..1500 {
            cloth.set_air(Some(se_cloth::ClothAir {
                wind: heading * speed,
                flutter: 1.5,
                time: f64::from(n) / 300.0,
                ..se_cloth::ClothAir::default()
            }));
            cloth.step(&pins, &[]);
            if n >= 1200 {
                let x = cloth.positions();
                let free = x[12 + 13 * 4];
                mean += free / 300.0;
                let across = free.dot(Vec3::new(-0.8, 0.0, 0.6));
                (low, high) = (low.min(across), high.max(across));
                stretch = stretch.max(x[11].distance(x[12]) / 0.125 - 1.0);
            }
        }
        (mean.dot(heading), high - low, stretch)
    };
    for speed in [0.0, 2.0, 6.0, 12.0, 20.0] {
        let (reach, beat, stretch) = run(speed);
        eprintln!("{speed} m/s : {reach:.2} m sous le vent, battement {beat:.2} m, {stretch:.3}");
        if speed == 0.0 {
            assert!(reach < 0.6, "{reach}");
        }
        if speed >= 6.0 {
            assert!(stretch < 0.03 && reach > 1.1, "{speed} m/s : {reach}");
            assert!((0.1..0.9).contains(&beat), "{speed} m/s : {beat}");
        }
    }
}

/// Un tissu chiffonné en un point puis pris dans un ouragan se déplie sans diverger.
#[test]
fn a_crushed_cloth_recovers_in_a_hurricane() {
    let model = flag([0.3, 0.3], [12, 12]);
    let pins: Vec<Vec3> = (0..model.vertex_count())
        .filter(|&i| model.pinned[i])
        .map(|i| model.rest[i])
        .collect();
    let mut cloth = CpuCloth::new(model.clone(), flag_params(), None);
    let crushed: Vec<Vec3> = (model.rest.iter().enumerate())
        .map(|(i, p)| Vec3::new(p.x * 1e-4, p.y * 1e-4, 1e-5 * (i % 3) as f32))
        .collect();
    cloth.set_positions(&crushed);
    cloth.set_air(Some(se_cloth::ClothAir {
        wind: Vec3::X * 45.0,
        flutter: 0.3,
        ..se_cloth::ClothAir::default()
    }));
    for _ in 0..600 {
        cloth.step(&pins, &[]);
    }
    for p in cloth.positions() {
        assert!(p.is_finite() && p.length() < 1.0, "{p}");
    }
}
