//! Phase 181 : la chair des corps, mesurée sur la peau affichée pendant les sept chutes.

#![allow(clippy::unwrap_used)]

mod chute;

use chute::{DT, model, play};
use glam::{Mat4, Quat, Vec3};
use se_anim::flesh::field::{compare, network, refined};
use se_anim::flesh::{Build, FleshBody};
use se_anim::{Block, FallScene, ReferenceFall, Skeleton, palette};
use se_physics::{Physics3d, QueryFilter3d};

/// Images calculées entre deux ticks.
const FRAMES: usize = 3;

struct Point {
    at: Vec3,
    ids: [u32; 4],
    weights: [f32; 4],
}

/// Sommets de la peau, dans la pose de liaison.
fn points() -> Vec<Point> {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/corps_reference.glb");
    let glb = gltf::Gltf::open(path).unwrap();
    let data = glb.blob.as_deref().unwrap();
    let mut out = Vec::new();
    for primitive in glb.meshes().flat_map(|m| m.primitives()) {
        let reader = primitive.reader(|_| Some(data));
        let ids = reader.read_joints(0).unwrap().into_u16();
        let weights = reader.read_weights(0).unwrap().into_f32();
        for ((at, ids), weights) in reader.read_positions().unwrap().zip(ids).zip(weights) {
            out.push(Point {
                at: at.into(),
                ids: ids.map(u32::from),
                weights,
            });
        }
    }
    out
}

fn skinned(p: &Point, pose: &[Mat4]) -> Vec3 {
    let parts = p.ids.iter().zip(p.weights);
    parts
        .map(|(id, w)| pose[*id as usize].transform_point3(p.at) * w)
        .sum()
}

/// Profondeur de `p` dans le décor (m).
fn sunk(scene: &FallScene, p: Vec3) -> f32 {
    let depth = |b: &Block| {
        let turn = Quat::from_rotation_x(b.pitch.to_radians());
        let q = (turn.inverse() * (p - b.center)).abs();
        (b.half - q).min_element()
    };
    scene.blocks.iter().map(depth).fold(0.0, f32::max)
}

fn pose_at(skeleton: &Skeleton, a: &[Mat4], b: &[Mat4], t: f32) -> Vec<Mat4> {
    let mixed: Vec<Mat4> = (a.iter().zip(b)).map(|(a, b)| *a + (*b - *a) * t).collect();
    let mut out = Vec::new();
    palette(skeleton, &mixed, &mut out);
    out
}

#[test]
fn flesh_squashes_without_crossing_the_ground_nor_losing_volume() {
    let skeleton = model();
    let body = skeleton.body.clone().unwrap();
    let points = points();
    let mut wrong = Vec::new();
    for fall in ReferenceFall::ALL {
        let scene = fall.scene();
        let run = play(&scene, &skeleton);
        let physics = run.world.resource::<Physics3d>();
        let filter = QueryFilter3d::solid_ground().excluding(run.entity);
        let mut flesh = FleshBody::new(&skeleton, Build::default()).unwrap();
        for i in 0..flesh.len() {
            flesh.set_level(&body, i, 3);
        }
        let (mut bare, mut deep, mut reach, mut volume) =
            (0.0f32, (0.0f32, 0.0, 0), 0.0f32, 0.0f32);
        let mut spent = std::time::Duration::ZERO;
        let mut frames = 0;
        for pair in run.poses.windows(2) {
            for f in 0..FRAMES {
                let t = (f + 1) as f32 / FRAMES as f32;
                let pose = pose_at(&skeleton, &pair[0].1, &pair[1].1, t);
                let start = std::time::Instant::now();
                flesh.look_around(&body, physics.rapier(), &filter, &Mat4::IDENTITY, &pose);
                flesh.step(&body, &Mat4::IDENTITY, &pose, DT / FRAMES as f32);
                spent += start.elapsed();
                frames += 1;
                for i in 0..flesh.len() {
                    volume = volume.max((flesh.volume(i) - 1.0).abs());
                    reach = reach.max(flesh.reach(i));
                }
                // Avant la chute, c'est le pas en cours qui peut entrer dans le sol.
                if f + 1 < FRAMES || pair[1].0 < 0.1 {
                    continue;
                }
                for (k, p) in points.iter().enumerate() {
                    let at = skinned(p, &pose);
                    bare = bare.max(sunk(&scene, at));
                    let d = sunk(&scene, at + flesh.displace(p.at, p.ids, p.weights, &pose));
                    if d > deep.0 {
                        deep = (d, pair[1].0, k);
                    }
                }
            }
        }
        // Corps posé : la chair finit de se tasser, puis ne coûte plus rien.
        let last = &run.poses.last().unwrap().1;
        let pose = pose_at(&skeleton, last, last, 1.0);
        let mut settled = 0;
        while (0..flesh.len()).any(|i| flesh.awake(i)) && settled < 180 {
            flesh.look_around(&body, physics.rapier(), &filter, &Mat4::IDENTITY, &pose);
            flesh.step(&body, &Mat4::IDENTITY, &pose, 1.0 / 60.0);
            settled += 1;
        }
        let asleep = (0..flesh.len()).filter(|i| !flesh.awake(*i)).count();
        let heaviest = |k: usize| {
            let p = &points[k];
            let j = (0..4)
                .max_by(|a, b| p.weights[*a].total_cmp(&p.weights[*b]))
                .unwrap();
            let node = skeleton.skins[0].joints[p.ids[j] as usize];
            skeleton.nodes[node].name.clone()
        };
        println!(
            "{:<26} dans le décor {:.1} mm sans chair, {:.1} mm avec (à {:.2} s, {})  écart {:.0} mm  volume {:.2} %  {:.0} µs par image  endormies {asleep}/{} après {settled} images",
            fall.label(),
            bare * 1e3,
            deep.0 * 1e3,
            deep.1,
            heaviest(deep.2),
            reach * 1e3,
            volume * 100.0,
            spent.as_secs_f64() * 1e6 / f64::from(frames),
            flesh.len(),
        );
        if deep.0 > 0.005 || volume > 0.03 || asleep < flesh.len() {
            wrong.push(fall.label());
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Un corps écrasé au sol puis soulevé reprend la forme qu'il aurait sans y avoir touché.
#[test]
fn flesh_recovers_its_shape_within_a_second() {
    let skeleton = model();
    let body = skeleton.body.clone().unwrap();
    let points = points();
    let run = play(&ReferenceFall::Flat.scene(), &skeleton);
    let physics = run.world.resource::<Physics3d>();
    let filter = QueryFilter3d::solid_ground().excluding(run.entity);
    let last = &run.poses.last().unwrap().1;
    let pose = pose_at(&skeleton, last, last, 1.0);
    let new = || {
        let mut flesh = FleshBody::new(&skeleton, Build::default()).unwrap();
        for i in 0..flesh.len() {
            flesh.set_level(&body, i, 3);
            flesh.kick(i, &pose, Vec3::ZERO);
        }
        flesh
    };
    let advance = |flesh: &mut FleshBody, up: f32, frames: usize| {
        let root = Mat4::from_translation(Vec3::Y * up);
        for _ in 0..frames {
            flesh.look_around(&body, physics.rapier(), &filter, &root, &pose);
            flesh.step(&body, &root, &pose, 1.0 / 60.0);
        }
    };
    let (mut pressed, mut free) = (new(), new());
    advance(&mut pressed, 0.0, 120);
    advance(&mut free, 1.0, 120);
    let gap = |a: &FleshBody| {
        let far = points.iter().map(|p| {
            let at = |f: &FleshBody| f.displace(p.at, p.ids, p.weights, &pose);
            (at(a) - at(&free)).length()
        });
        far.fold(0.0f32, f32::max)
    };
    let squashed = gap(&pressed);
    advance(&mut pressed, 1.0, 60);
    let left = gap(&pressed);
    println!(
        "écrasée de {:.1} mm, {:.1} mm une seconde après",
        squashed * 1e3,
        left * 1e3
    );
    assert!(squashed > 0.015, "{squashed}");
    assert!(left < 0.002, "{left}");
}

/// Écart entre une chair allégée et la chair la plus fine, sur la peau affichée.
#[test]
fn lighter_flesh_stays_close_to_the_finest() {
    let skeleton = model();
    let body = skeleton.body.clone().unwrap();
    let points = points();
    let run = play(&ReferenceFall::Flat.scene(), &skeleton);
    let physics = run.world.resource::<Physics3d>();
    let filter = QueryFilter3d::solid_ground().excluding(run.entity);
    let mut all: Vec<FleshBody> = (0..4)
        .map(|level| {
            let mut flesh = FleshBody::new(&skeleton, Build::default()).unwrap();
            for i in 0..flesh.len() {
                flesh.set_level(&body, i, level);
            }
            flesh
        })
        .collect();
    let mut gaps: [Vec<f32>; 3] = Default::default();
    let mut spent = [0.0f64; 4];
    for pair in run.poses.windows(2) {
        for f in 1..=FRAMES {
            let pose = pose_at(&skeleton, &pair[0].1, &pair[1].1, f as f32 / FRAMES as f32);
            for (flesh, spent) in all.iter_mut().zip(&mut spent) {
                flesh.look_around(&body, physics.rapier(), &filter, &Mat4::IDENTITY, &pose);
                let start = std::time::Instant::now();
                flesh.step(&body, &Mat4::IDENTITY, &pose, DT / FRAMES as f32);
                *spent += start.elapsed().as_secs_f64();
            }
            for p in points.iter().step_by(5) {
                let at = |f: &FleshBody| f.displace(p.at, p.ids, p.weights, &pose);
                let best = at(&all[3]);
                for (gaps, flesh) in gaps.iter_mut().zip(&all) {
                    gaps.push((at(flesh) - best).length());
                }
            }
        }
    }
    let frames = (run.poses.len() - 1) * FRAMES;
    let mut kept = [0.0; 3];
    for (k, gaps) in gaps.iter_mut().enumerate() {
        gaps.sort_unstable_by(f32::total_cmp);
        let at = |part: f64| gaps[((gaps.len() - 1) as f64 * part) as usize] * 1e3;
        kept[k] = at(0.95);
        println!(
            "niveau {k} : 95 % des sommets à moins de {:.2} mm, 99 % à moins de {:.2} mm, pire {:.1} mm",
            at(0.95),
            at(0.99),
            at(1.0)
        );
    }
    println!(
        "µs par image : {:.0?}",
        spent.map(|s| s * 1e6 / frames as f64)
    );
    // Critère de la phase : la chair allégée à moins de 2 mm de la complète.
    assert!(
        kept[2] < 2.0 && kept[2] <= kept[1] && kept[1] <= kept[0],
        "{kept:?}"
    );
}

/// Phase 213 : dans une situation étrangère, le calcul exact revient sans que la peau saute, puis
/// rend la main.
#[test]
fn a_foreign_situation_brings_the_exact_flesh_back() {
    let skeleton = model();
    let body = skeleton.body.clone().unwrap();
    let points = points();
    let learned = network().unwrap();
    let run = play(&ReferenceFall::Flat.scene(), &skeleton);
    let physics = run.world.resource::<Physics3d>();
    let filter = QueryFilter3d::solid_ground().excluding(run.entity);
    let pose = pose_at(
        &skeleton,
        &run.poses.last().unwrap().1,
        &run.poses.last().unwrap().1,
        0.0,
    );
    let at = |f: &FleshBody, p: &Point| f.displace(p.at, p.ids, p.weights, &pose);
    let mut flesh = FleshBody::new(&skeleton, Build::default()).unwrap();
    flesh.aid(&body, Some(learned.clone()));
    for i in 0..flesh.len() {
        flesh.set_detail(&body, i, flesh.wanted(i, 4));
        assert!(flesh.detail(i) < 4, "la nappe apprise est plus légère");
    }
    for _ in 0..30 {
        flesh.look_around(&body, physics.rapier(), &filter, &Mat4::IDENTITY, &pose);
        flesh.step(&body, &Mat4::IDENTITY, &pose, 1.0 / 60.0);
    }
    assert!((0..flesh.len()).all(|i| !flesh.foreign(i)));
    let pressed = (0..flesh.len()).max_by(|a, b| flesh.reach(*a).total_cmp(&flesh.reach(*b)));
    let pressed = pressed.unwrap();
    let before = refined(&flesh, &body, &learned).0;
    // Un coup de 60 m/s : jamais vu à l'entraînement.
    flesh.kick(pressed, &pose, Vec3::new(0.0, 60.0, 0.0));
    flesh.step(&body, &Mat4::IDENTITY, &pose, 1e-6);
    assert!(flesh.foreign(pressed));
    assert_eq!(flesh.detail(pressed), 4);
    assert_eq!(flesh.wanted(pressed, 1), 4);
    let after = refined(&flesh, &body, &learned).0;
    let jump = |a: &FleshBody, b: &FleshBody| {
        let gaps = points.iter().map(|p| at(a, p).distance(at(b, p)));
        gaps.fold(0.0f32, f32::max)
    };
    let gap = jump(&before, &after);
    println!("retour au calcul exact : {:.3} mm", gap * 1e3);
    // La moitié de l'écart admis par la phase.
    assert!(gap < 1e-3, "{gap}");
    // Couper le réseau d'un corps ne se voit pas non plus.
    let mut alone = flesh.clone();
    alone.aid(&body, None);
    assert!(jump(&after, &refined(&alone, &body, &learned).0) < 1e-3);
    // Le calme revient : le réseau aussi.
    for _ in 0..240 {
        flesh.look_around(&body, physics.rapier(), &filter, &Mat4::IDENTITY, &pose);
        flesh.step(&body, &Mat4::IDENTITY, &pose, 1.0 / 60.0);
    }
    assert!(!flesh.foreign(pressed));
}

/// Phase 213 : un corps couché, chair exacte et chair apprise.
#[test]
fn learned_flesh_stays_close_to_the_exact_one() {
    let skeleton = model();
    let run = play(&ReferenceFall::Flat.scene(), &skeleton);
    let physics = run.world.resource::<Physics3d>();
    let filter = QueryFilter3d::solid_ground().excluding(run.entity);
    let last = &run.poses.last().unwrap().1;
    let pose = pose_at(&skeleton, last, last, 0.0);
    let found = compare(
        &skeleton,
        Build::default(),
        (&Mat4::IDENTITY, &pose),
        (physics.rapier(), &filter),
        points().into_iter().map(|p| (p.at, p.ids, p.weights)),
        &network().unwrap(),
    )
    .unwrap();
    println!("{found:?}");
    assert!(found.gap_mm[0] < 2.0 && found.foreign == 0 && found.known > 0.95);
    assert!(found.gap_mm[0] > 0.0);
}
