//! Validation de la phase 126 : mémoire des clips divisée par quatre au moins, écart de pose
//! sous un millimètre, clips lus au premier usage et rendus au-delà du budget.
//!
//! L'écart est mesuré ici sans passer par le code de compression : poses d'origine et poses du
//! jeu, à 240 images par seconde, aux os et sur la peau à 10 cm autour.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use glam::{Mat4, Quat, Vec3, Vec4};
use se_anim::{
    AnimChannel, AnimProperty, AnimationClip, Interpolation, LocalPose, NodeData, PoseJob,
    Skeleton, clip_memory, load_skeleton_glb, original_curves, sample_poses, set_clip_budget,
};

/// Le budget des clips est commun à tout le programme.
static ALONE: Mutex<()> = Mutex::new(());

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn glb_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            glb_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "glb") {
            out.push(path);
        }
    }
    out.sort();
}

/// Plus grand écart (m) entre deux clips du même squelette.
fn worst_gap(s: &Skeleton, a: &AnimationClip, b: &AnimationClip) -> f32 {
    let steps = ((a.duration * 240.0).ceil() as usize).max(1);
    let mut worst = 0.0f32;
    for i in 0..=steps {
        let t = a.duration * i as f32 / steps as f32;
        let pose = |c| LocalPose::sample(s, c, t, false).globals(s, Mat4::IDENTITY);
        for (a, b) in pose(a).iter().zip(&pose(b)) {
            // Points de la peau à 10 cm, dans l'échelle du modèle.
            let scale = a.x_axis.truncate().length().max(1e-6);
            for p in [Vec3::ZERO, Vec3::X, Vec3::Y, Vec3::Z] {
                let p = p * 0.1 / scale;
                worst = worst.max(a.transform_point3(p).distance(b.transform_point3(p)));
            }
        }
    }
    worst
}

#[test]
fn engine_clips_take_a_quarter_of_the_memory_within_a_millimetre() {
    let _alone = ALONE.lock();
    let mut files = Vec::new();
    glb_files(&assets(), &mut files);
    let (mut raw, mut packed, mut worst, mut clips) = (0, 0, 0.0f32, 0);
    for file in files {
        let original = original_curves(&std::fs::read(&file).unwrap()).unwrap();
        let skeleton = load_skeleton_glb(&file).unwrap();
        assert_eq!(original.len(), skeleton.clips.len());
        let (mut file_raw, mut file_packed) = (0, 0);
        for (channels, clip) in original.into_iter().zip(&skeleton.clips) {
            assert!(!clip.keys.usage().loaded, "rien n'est lu avant usage");
            let reference = AnimationClip {
                name: clip.name.clone(),
                duration: clip.duration,
                keys: channels.into(),
                ..AnimationClip::default()
            };
            let gap = worst_gap(&skeleton, &reference, clip);
            let usage = clip.keys.usage();
            assert!(usage.loaded);
            assert!(
                gap < 0.001,
                "{} « {} » : {} mm",
                file.display(),
                clip.name,
                gap * 1000.0
            );
            worst = worst.max(gap);
            file_raw += usage.raw_bytes;
            file_packed += usage.bytes;
            clips += 1;
        }
        if file_raw > 0 {
            println!(
                "{} : {} → {} o (÷ {:.1})",
                file.file_name().unwrap().display(),
                file_raw,
                file_packed,
                file_raw as f64 / file_packed as f64
            );
        }
        raw += file_raw;
        packed += file_packed;
    }
    println!(
        "{clips} clips : {raw} → {packed} o (÷ {:.1}), écart {:.3} mm",
        raw as f64 / packed as f64,
        worst * 1000.0
    );
    assert!(clips > 10);
    assert!(raw >= 4 * packed, "{raw} → {packed}");
}

/// Capture de mouvement : 50 os (doigts compris), 60 images par seconde, tremblement du
/// capteur, bassin qui traverse la pièce.
fn capture(seconds: f32) -> (Skeleton, AnimationClip) {
    let mut s = Skeleton::default();
    let bone = |s: &mut Skeleton, parent: Option<usize>, t: Vec3| {
        s.nodes.push(NodeData {
            name: format!("os {}", s.nodes.len()),
            parent,
            translation: t,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        });
        s.nodes.len() - 1
    };
    let hips = bone(&mut s, None, Vec3::Y);
    let mut spine = hips;
    for _ in 0..5 {
        spine = bone(&mut s, Some(spine), Vec3::Y * 0.12);
    }
    for side in [-1.0, 1.0] {
        let x = Vec3::X * side;
        let mut leg = bone(&mut s, Some(hips), x * 0.1);
        for _ in 0..3 {
            leg = bone(&mut s, Some(leg), Vec3::NEG_Y * 0.4);
        }
        let mut arm = bone(&mut s, Some(spine), x * 0.18);
        for _ in 0..2 {
            arm = bone(&mut s, Some(arm), x * 0.28);
        }
        for finger in 0..5 {
            let mut f = bone(&mut s, Some(arm), x * 0.09 + Vec3::Z * 0.02 * finger as f32);
            for _ in 0..2 {
                f = bone(&mut s, Some(f), x * 0.03);
            }
        }
    }
    let frames = (seconds * 60.0) as usize + 1;
    let times: Vec<f32> = (0..frames).map(|f| f as f32 / 60.0).collect();
    let mut seed = 7u32;
    let mut noise = || {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
    };
    let mut channels = Vec::new();
    for (node, bone) in s.nodes.iter().enumerate() {
        let k = node as f32;
        // Les doigts bougent peu et restent souvent immobiles.
        let amplitude = if node > 20 { 0.25 } else { 0.7 };
        channels.push(AnimChannel {
            node,
            property: AnimProperty::Rotation,
            interpolation: Interpolation::Linear,
            times: times.clone(),
            values: times
                .iter()
                .map(|t| {
                    let swing = (t * (1.3 + 0.07 * k) + k).sin().powi(3);
                    let q = Quat::from_euler(
                        glam::EulerRot::XYZ,
                        amplitude * swing + 2e-4 * noise(),
                        0.4 * amplitude * (t * 0.9 + k).sin(),
                        0.2 * amplitude * (t * 0.37 + k).cos(),
                    );
                    Vec4::from(q)
                })
                .collect(),
        });
        channels.push(AnimChannel {
            node,
            property: AnimProperty::Translation,
            interpolation: Interpolation::Linear,
            times: times.clone(),
            values: times
                .iter()
                .map(|t| {
                    let moved = if node == 0 {
                        Vec3::new((t * 0.5).sin() * 3.0, (t * 9.0).sin() * 0.03, t * 1.2)
                    } else {
                        Vec3::ZERO
                    };
                    (bone.translation + moved).extend(0.0)
                })
                .collect(),
        });
    }
    let clip = AnimationClip {
        name: "capture".to_owned(),
        duration: times[frames - 1],
        keys: channels.into(),
        ..AnimationClip::default()
    };
    (s, clip)
}

#[test]
fn a_noisy_minute_of_motion_capture_stays_within_a_millimetre() {
    let _alone = ALONE.lock();
    let (skeleton, original) = capture(60.0);
    let mut packed = original.clone();
    let start = std::time::Instant::now();
    packed.compress(&skeleton);
    let took = start.elapsed();
    let usage = packed.keys.usage();
    let gap = worst_gap(&skeleton, &original, &packed);
    let time = |clip| {
        let start = std::time::Instant::now();
        for i in 0..2000 {
            std::hint::black_box(LocalPose::sample(&skeleton, clip, i as f32 * 0.029, false));
        }
        start.elapsed()
    };
    println!(
        "2 000 lectures : {:?} sans compression, {:?} compressé",
        time(&original),
        time(&packed)
    );
    println!(
        "{} → {} o (÷ {:.1}), écart {:.3} mm (annoncé {:.3}), compressé en {took:?}",
        usage.raw_bytes,
        usage.bytes,
        usage.raw_bytes as f64 / usage.bytes as f64,
        gap * 1000.0,
        usage.error * 1000.0
    );
    assert!(usage.raw_bytes >= 4 * usage.bytes);
    assert!(gap < 0.001);
}

#[test]
fn unused_clips_give_their_memory_back_and_come_back_identical() {
    let _alone = ALONE.lock();
    let s = load_skeleton_glb(&assets().join("models/personnage.glb")).unwrap();
    let pose = |i: usize| LocalPose::sample(&s, &s.clips[i], 0.3, true);
    let first = pose(0);
    let _second = pose(1);
    let before = clip_memory();
    assert!(s.clips[0].keys.usage().loaded);
    // Encore joués : gardés malgré un budget nul.
    set_clip_budget(0);
    assert!(s.clips[1].keys.usage().loaded);
    // Six secondes de jeu sans eux (à 20 ticks par seconde).
    for _ in 0..120 {
        se_anim::next_clip_frame();
    }
    set_clip_budget(0);
    assert!(!s.clips[0].keys.usage().loaded);
    assert!(!s.clips[1].keys.usage().loaded);
    let after = clip_memory();
    assert!(after.unloads >= before.unloads + 2 && after.bytes < before.bytes);
    set_clip_budget(se_anim::DEFAULT_CLIP_BUDGET);
    assert_eq!(pose(0), first, "relu à l'identique");
    // Le même fichier ouvert deux fois : une seule copie des clips.
    let again = load_skeleton_glb(&assets().join("models/personnage.glb")).unwrap();
    assert!(again.clips[0].keys.usage().loaded);
}

#[test]
fn a_model_exported_again_is_found_by_names() {
    let _alone = ALONE.lock();
    let dir = std::env::temp_dir().join(format!("se_clips_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("m.glb");
    std::fs::copy(assets().join("models/personnage.glb"), &path).unwrap();
    let s = load_skeleton_glb(&path).unwrap();
    // Réécrit avant que le clip ait été joué, avec un clip de plus.
    let baked = AnimationClip {
        name: "ajout".to_owned(),
        ..s.clips[1].clone()
    };
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(
        &path,
        se_anim::pantin::export_glb(&bytes, &s, &baked).unwrap(),
    )
    .unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(later)
        .unwrap();
    let i = s.clip_index("salut").unwrap();
    let now = LocalPose::sample(&s, &s.clips[i], 0.5, false);
    let engine = load_skeleton_glb(&assets().join("models/personnage.glb")).unwrap();
    let expected = LocalPose::sample(&engine, &engine.clips[i], 0.5, false);
    for (a, b) in now.nodes.iter().zip(&expected.nodes) {
        assert!(a.rotation.angle_between(b.rotation) < 2e-3);
        assert!(a.translation.distance(b.translation) < 1e-3);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn poses_are_the_same_on_one_core_and_on_all() {
    let _alone = ALONE.lock();
    let s = load_skeleton_glb(&assets().join("models/personnage.glb")).unwrap();
    let count = s.joint_count();
    // Une case libre avant chaque pose : elle doit rester intacte.
    let jobs: Vec<PoseJob<'_>> = (0..2000)
        .map(|i| PoseJob {
            skeleton: &s,
            clip: Some(i % s.clips.len()),
            time: i as f32 * 0.013,
            looping: true,
            start: i * (count + 1) + 1,
        })
        .collect();
    let run = |threads| {
        se_core::set_worker_threads(threads);
        let mut palette = vec![Mat4::ZERO; jobs.len() * (count + 1)];
        sample_poses(&jobs, &mut palette);
        let start = std::time::Instant::now();
        sample_poses(&jobs, &mut palette);
        println!("2 000 poses, {threads} fil(s) : {:?}", start.elapsed());
        palette
    };
    let one = run(1);
    let all = run(4);
    se_core::set_worker_threads(0);
    assert_eq!(one, all);
    let mut alone = Vec::new();
    s.sample_pose(jobs[7].clip, jobs[7].time, true, &mut alone);
    assert_eq!(all[jobs[7].start..jobs[7].start + count], alone[..]);
    assert_eq!(all[jobs[7].start - 1], Mat4::ZERO);
}

#[test]
fn animation_tells_the_common_budget_what_it_costs() {
    let mut engine = se_core::Engine::new(20.0).unwrap();
    se_detail::install_detail(&mut engine);
    se_anim::install_anim(&mut engine, assets(), true).unwrap();
    engine.world.insert_resource(se_core::SimLodConfig {
        enabled: true,
        ..se_core::SimLodConfig::default()
    });
    engine.world.spawn((
        se_ecs::Transform3d::from_xyz(5000.0, 0.0, 0.0),
        se_core::SimLod::default(),
    ));
    engine.world.spawn((
        se_ecs::Transform3d::default(),
        se_core::SimViewer::default(),
    ));
    engine.tick();
    let detail = engine.world.resource::<se_detail::Detail>();
    let told = detail.others().iter().find(|o| o.name == "animation");
    let told = told.unwrap();
    assert!(told.ms > 0.0);
    assert!(told.eased.as_ref().unwrap().ends_with(": 1"));
}
