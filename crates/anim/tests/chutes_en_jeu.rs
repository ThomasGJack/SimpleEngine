//! Phase 181 : les sept chutes de référence, montées et lancées dans un moteur de jeu complet
//! (marche, attente, élan, mesures), et non sur le corps seul comme `chutes_reference`.

#![allow(clippy::unwrap_used)]

use se_anim::falls::{FallOrder, REFERENCE_MASS, ReferenceFall, stride_of};
use se_anim::flesh::{BodyGauges, BodyReport, StudyView};
use se_command::{Command, EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::Model3d;

const MODEL: &str = "models/corps_reference.glb";

fn engine() -> Engine {
    let assets = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let mut engine = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_anim::install_anim(&mut engine, assets, true).unwrap();
    engine
}

fn play(fall: ReferenceFall, yaw: f32) -> BodyReport {
    play_scene(&fall.scene(), yaw)
}

fn play_scene(scene: &se_anim::FallScene, yaw: f32) -> BodyReport {
    play_with(scene, yaw, None)
}

fn play_with(
    scene: &se_anim::FallScene,
    yaw: f32,
    solver: Option<se_physics::SolverKind>,
) -> BodyReport {
    let mut engine = engine();
    engine.world.spawn(se_physics::PhysicsBudget {
        solver,
        ..se_physics::PhysicsBudget::default()
    });
    let run = |engine: &mut Engine, command: Command| {
        let registry = engine.registry.clone();
        command.apply_forward(&mut engine.world, &registry).unwrap();
    };
    let model = serde_json::to_value(Model3d::new(MODEL)).unwrap();
    let person = Command::CreateEntity {
        id: Some(EntityId(1)),
        components: [("Model3d".to_owned(), model)].into_iter().collect(),
        scene_order: None,
    };
    run(&mut engine, person);
    let entity = entity_by_id(&mut engine.world, EntityId(1)).unwrap();
    let order = FallOrder {
        id: Some(EntityId(1)),
        model: MODEL,
        cube: MODEL,
        place: None,
        yaw: Some(yaw),
        view: Some(StudyView::Muscles),
        stride: stride_of(&engine.world, entity),
    };
    let (_, commands) = order.commands(scene, &mut engine.world).unwrap();
    for command in commands {
        run(&mut engine, command);
    }
    let mass = serde_json::json!(REFERENCE_MASS);
    let mut body = (engine.registry.get(&engine.world, entity, "ActiveRagdoll"))
        .unwrap()
        .unwrap();
    body["mass"] = mass;
    body["down_time"] = serde_json::json!(60.0);
    let command = Command::SetComponent {
        id: EntityId(1),
        name: "ActiveRagdoll".into(),
        value: body,
    };
    run(&mut engine, command);
    for _ in 0..(scene.seconds / 0.05) as usize + 10 {
        engine.tick();
    }
    engine.world.resource::<BodyGauges>().0[&entity]
        .report
        .clone()
}

#[test]
fn the_seven_falls_match_the_video_inside_a_game() {
    let mut wrong = Vec::new();
    for fall in ReferenceFall::ALL {
        let scene = fall.scene();
        for yaw in [0.0, 75.0] {
            let r = play(fall, yaw);
            let speed = r.peak_pelvis_speed / scene.pelvis_speed - 1.0;
            let force = r.peak_ground_force / scene.ground_force - 1.0;
            let line = format!(
                "{:9} {yaw:3} : bassin {:.2} m/s ({:+.0} %), force {:.1} kN ({:+.0} %), chair {:.0} mm, posé {:.0} N",
                fall.id(),
                r.peak_pelvis_speed,
                speed * 100.0,
                r.peak_ground_force * 1e-3,
                force * 100.0,
                r.peak_deformation(),
                r.ground_force,
            );
            println!("{line}");
            if speed.abs() > 0.15 || force.abs() > 0.30 {
                wrong.push(line);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Le même départ, tourné : seuls les arrondis changent. Mesure la part de hasard d'une chute.
#[test]
#[ignore = "mesure à lire, sans borne"]
fn how_much_a_fall_depends_on_rounding() {
    for fall in ReferenceFall::ALL {
        let scene = fall.scene();
        let runs: Vec<BodyReport> = std::thread::scope(|s| {
            let threads: Vec<_> = (0..16)
                .map(|k| s.spawn(move || play(fall, k as f32 * 22.5)))
                .collect();
            threads.into_iter().map(|t| t.join().unwrap()).collect()
        });
        let line = |f: &dyn Fn(&BodyReport) -> f32| {
            let mut v: Vec<f32> = runs.iter().map(f).collect();
            v.sort_by(f32::total_cmp);
            v.iter()
                .map(|x| format!("{x:+.0}"))
                .collect::<Vec<_>>()
                .join(" ")
        };
        println!(
            "{:9} bassin % : {}",
            fall.id(),
            line(&|r| (r.peak_pelvis_speed / scene.pelvis_speed - 1.0) * 100.0)
        );
        println!(
            "{:9} force  % : {}",
            "",
            line(&|r| (r.peak_ground_force / scene.ground_force - 1.0) * 100.0)
        );
    }
}

/// Les muscles sont réglés avec Rapier : une scène qui impose le solveur maison garde la même
/// chute, au chiffre près (phase 174). Seul l'effort d'un muscle au repos peut bouger d'un
/// millième.
#[test]
fn a_fall_is_the_same_whatever_solver_the_scene_picks() {
    let scene = ReferenceFall::Faint.scene();
    let fall = |solver| play_with(&scene, 0.0, Some(solver));
    let (rapier, own) = (
        fall(se_physics::SolverKind::Rapier),
        fall(se_physics::SolverKind::Simple),
    );
    let fall = |r: &BodyReport| {
        let body = (r.seconds, r.pelvis_speed, r.peak_pelvis_speed);
        format!(
            "{body:?} {:?} {:?} {:?}",
            r.ground_force, r.peak_ground_force, r.limbs
        )
    };
    assert_eq!(fall(&own), fall(&rapier));
    for (a, b) in own.muscles.iter().zip(&rapier.muscles) {
        for side in 0..2 {
            assert!((a.2[side] - b.2[side]).abs() < 1e-3, "{a:?} et {b:?}");
        }
    }
}
