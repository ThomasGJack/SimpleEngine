//! Phase 79 (Allure, motion matching), sans réseau : un PNJ court, tourne à 90° puis
//! s'arrête, mené par sa seule vitesse voulue. Vérifié à chaque tick : aucun pied en appui
//! ne glisse, longueurs d'os intactes, pas de saut de pose ; clips choisis dans l'ordre
//! attendu ; arrêt complet face à la nouvelle direction.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use bevy_ecs::entity::Entity;
use glam::{Mat4, Vec3};
use se_anim::{
    Allure, AnimAssets, LocalPose, MotionDbCache, evaluate_entity, install_anim, predict_allure,
};
use se_core::Engine;
use se_ecs::{Model3d, Transform3d};

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

const MODEL: &str = "models/personnage.glb";

#[test]
fn database_knows_clip_speeds() {
    let cache = MotionDbCache::default();
    let db = cache.get(&AnimAssets::new(assets()), MODEL, &[]).unwrap();
    let speed = |name: &str| db.clips[db.clip_index(name).unwrap()].velocity;
    assert!(speed("repos").length() < 0.01);
    let walk = speed("marche");
    let run = speed("course");
    let back = speed("recul");
    println!(
        "marche {walk}, course {run}, recul {back}, {} poses",
        db.frames.len()
    );
    assert!(
        (walk.z + 1.1).abs() < 0.1,
        "marche vers −Z ≈ 1,1 m/s : {walk}"
    );
    assert!((run.z + 2.3).abs() < 0.25, "course ≈ 2,3 m/s : {run}");
    assert!(back.z > 0.4, "recul vers +Z : {back}");
    assert!(db.frames.len() > 100);
    let err = cache
        .get(&AnimAssets::new(assets()), MODEL, &["vol".into()])
        .unwrap_err()
        .to_string();
    assert!(err.contains("course"), "l'erreur liste les clips : {err}");
}

struct Foot {
    start: Option<Vec3>,
    worst: f32,
}

/// Plusieurs découpages (les ordres arrivent à n'importe quel tick, donc à n'importe quelle
/// phase du pas).
#[test]
fn npc_runs_turns_and_stops_without_sliding() {
    for idle in [20_u32, 21, 23, 26] {
        for run in [55_u32, 58, 60, 63] {
            scenario([
                (idle, [0.0; 3]),
                (run, [0.0, 0.0, -2.3]),
                (60 + idle % 3, [2.3, 0.0, 0.0]),
                (60, [0.0; 3]),
            ]);
        }
    }
}

fn scenario(plan: [(u32, [f32; 3]); 4]) {
    println!("découpage {:?}", plan.map(|p| p.0));
    let mut engine = Engine::new(20.0).unwrap();
    install_anim(&mut engine, assets(), true).unwrap();
    let npc: Entity = engine
        .world
        .spawn((
            Transform3d::IDENTITY,
            Model3d::new(MODEL),
            Allure::default(),
        ))
        .id();
    let skeleton = engine
        .world
        .resource::<AnimAssets>()
        .skeleton(MODEL)
        .unwrap();
    let bone_len = |g: &[Mat4], i: usize| {
        let p = skeleton.nodes[i].parent?;
        Some((g[i].w_axis - g[p].w_axis).truncate().length())
    };
    // Longueur de chaque os dans les clips d'origine (min, max) : une pose mélangée ne doit
    // jamais étirer ni écraser un os au-delà.
    let mut ranges = vec![(f32::MAX, f32::MIN); skeleton.nodes.len()];
    for clip in &skeleton.clips {
        for k in 0..=40 {
            let g = LocalPose::sample(&skeleton, clip, clip.duration * k as f32 / 40.0, true)
                .globals(&skeleton, Mat4::IDENTITY);
            for (i, r) in ranges.iter_mut().enumerate() {
                if let Some(l) = bone_len(&g, i) {
                    *r = (r.0.min(l), r.1.max(l));
                }
            }
        }
    }
    let feet = [
        skeleton.node_index("pied.G").unwrap(),
        skeleton.node_index("pied.D").unwrap(),
    ];
    let mut slip = [
        Foot {
            start: None,
            worst: 0.0,
        },
        Foot {
            start: None,
            worst: 0.0,
        },
    ];
    // Extension des jambes (hanche → cheville) : jamais plus pliée que dans les clips.
    let legs = [
        (skeleton.node_index("cuisse.G").unwrap(), feet[0]),
        (skeleton.node_index("cuisse.D").unwrap(), feet[1]),
    ];
    let mut min_reach = f32::MAX;
    for clip in &skeleton.clips {
        for k in 0..=40 {
            let g = LocalPose::sample(&skeleton, clip, clip.duration * k as f32 / 40.0, true)
                .globals(&skeleton, Mat4::IDENTITY);
            for (a, b) in legs {
                min_reach = min_reach.min((g[a].w_axis - g[b].w_axis).truncate().length());
            }
        }
    }
    let mut worst_reach = f32::MAX;
    let mut clips: Vec<String> = Vec::new();
    let mut previous_model: Option<Vec<Vec3>> = None;
    let mut worst_jump = 0.0_f32;
    for (ticks, velocity) in plan {
        engine.world.get_mut::<Allure>(npc).unwrap().velocity = velocity;
        for _ in 0..ticks {
            engine.tick();
            let allure = engine.world.get::<Allure>(npc).unwrap().clone();
            if clips.last().map(String::as_str) != Some(allure.current_clip()) {
                clips.push(allure.current_clip().to_owned());
            }
            let pose = evaluate_entity(&engine.world, npc, 0.0, None).unwrap();
            for (i, _) in skeleton.nodes.iter().enumerate() {
                if let Some(a) = bone_len(&pose.globals, i) {
                    let (lo, hi) = ranges[i];
                    assert!(
                        a > lo - 2e-3 && a < hi + 2e-3,
                        "os {i} : {a} hors de [{lo}, {hi}]"
                    );
                }
            }
            for m in &pose.globals {
                assert!(m.is_finite(), "pose invalide");
            }
            for (a, b) in legs {
                let reach = (pose.globals[a].w_axis - pose.globals[b].w_axis)
                    .truncate()
                    .length();
                worst_reach = worst_reach.min(reach);
            }
            // Saut de pose : déplacement d'un os entre deux ticks, repère du personnage.
            let inv = pose.root.inverse();
            let model: Vec<Vec3> = pose
                .globals
                .iter()
                .map(|g| (inv * *g).w_axis.truncate())
                .collect();
            if let Some(prev) = &previous_model {
                for (a, b) in prev.iter().zip(&model) {
                    worst_jump = worst_jump.max(a.distance(*b));
                }
            }
            previous_model = Some(model);
            for (f, s) in feet.iter().zip(slip.iter_mut()) {
                let p = pose.globals[*f].w_axis.truncate();
                if p.y < 0.086 {
                    let start = *s.start.get_or_insert(p);
                    let d = Vec3::new(p.x - start.x, 0.0, p.z - start.z).length();
                    s.worst = s.worst.max(d);
                } else {
                    s.start = None;
                }
            }
        }
    }
    let t = *engine.world.get::<Transform3d>(npc).unwrap();
    let allure = engine.world.get::<Allure>(npc).unwrap();
    println!(
        "jambe la plus pliée {worst_reach:.3} m (clips : {min_reach:.3}) ; clips {clips:?}, fin {} lacet {:.1}°, glissement G {:.4} D {:.4} m, saut max {:.3} m, {} transitions",
        t.translation,
        t.rotation.y,
        slip[0].worst,
        slip[1].worst,
        worst_jump,
        allure.track.transitions
    );
    assert!(clips.iter().any(|c| c == "course"), "{clips:?}");
    assert_eq!(clips.last().map(String::as_str), Some("repos"), "{clips:?}");
    assert!(
        !clips.iter().any(|c| c == "recul"),
        "pas de recul : {clips:?}"
    );
    for s in &slip {
        assert!(s.worst < 0.02, "pied qui glisse de {} m", s.worst);
    }
    assert!(worst_jump < 0.25, "saut de pose {worst_jump} m");
    assert!(
        worst_reach > min_reach - 0.03,
        "jambe trop pliée : {worst_reach} < {min_reach}"
    );
    assert!(
        (t.rotation.y + 90.0).abs() < 2.0,
        "face à +X : {}",
        t.rotation.y
    );
    assert!(
        t.translation.z < -3.0,
        "a couru vers −Z : {}",
        t.translation
    );
    assert!(t.translation.x > 2.5, "puis vers +X : {}", t.translation);
    // Arrêt : immobile sur les 20 derniers ticks.
    let before = t.translation;
    engine.run_ticks(20);
    let after = engine.world.get::<Transform3d>(npc).unwrap().translation;
    assert!(before.distance(after) < 0.01, "{before} → {after}");
}

/// Joueur (déplacement externe à 4 m/s, règle réseau) : Allure suit sa vitesse réelle et
/// règle la vitesse de lecture ; la prédiction du client, avec les mêmes positions aux
/// mêmes ticks, trouve exactement les mêmes clips que le serveur.
#[test]
fn player_prediction_matches_the_server() {
    let mut engine = Engine::new(20.0).unwrap();
    install_anim(&mut engine, assets(), true).unwrap();
    let allure = Allure {
        drive_root: false,
        ..Allure::default()
    };
    let player = engine
        .world
        .spawn((Transform3d::IDENTITY, Model3d::new(MODEL), allure.clone()))
        .id();
    let db = MotionDbCache::default()
        .get(&AnimAssets::new(assets()), MODEL, &[])
        .unwrap();
    let mut predicted = allure;
    let mut position = Vec3::ZERO;
    let mut clips = Vec::new();
    for tick in 0..120_u64 {
        // Le jeu déplace le joueur : 4 m/s vers −Z, puis arrêt.
        if (10..70).contains(&tick) {
            position.z -= 4.0 * 0.05;
        }
        engine
            .world
            .get_mut::<Transform3d>(player)
            .unwrap()
            .translation = position;
        engine.tick();
        let server = engine.world.get::<Allure>(player).unwrap().clone();
        predict_allure(&mut predicted, &db, position, 0.0, tick as f64);
        assert_eq!(
            predicted.predicted.as_ref(),
            Some(&server.track),
            "tick {tick}"
        );
        if clips.last().map(String::as_str) != Some(server.current_clip()) {
            clips.push(server.current_clip().to_owned());
        }
        if tick == 60 {
            let p = server.track.current.as_ref().unwrap();
            assert_eq!(p.clip, "course", "{clips:?}");
            assert!(p.rate > 1.5, "lecture accélérée pour 4 m/s : {}", p.rate);
        }
    }
    println!("clips du joueur : {clips:?}");
    assert_eq!(clips.last().map(String::as_str), Some("repos"), "{clips:?}");
}
