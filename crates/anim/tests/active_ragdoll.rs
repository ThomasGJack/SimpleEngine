//! Ragdoll actif (phase 33 bis) sur le personnage de test : petite poussée = se rattrape ;
//! grosse poussée = chute avec les mains en avant (elles touchent le sol avant la tête),
//! puis relevé plus loin ; dans un escalier aussi ; déterministe.

#![allow(clippy::unwrap_used)]

use glam::{Mat4, Vec3};
use se_anim::active_ragdoll::step;
use se_anim::{ActiveRagdoll, FlatGround, GroundQuery, LocalPose, RagdollState, load_skeleton_glb};

fn model() -> se_anim::Skeleton {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets/models/personnage.glb");
    load_skeleton_glb(&path).unwrap()
}

/// Escalier qui descend vers −Z (devant le personnage, qui regarde vers −Z) : marches de
/// 15 cm tous les 30 cm à partir de z = −0.5.
struct Stairs;
impl GroundQuery for Stairs {
    fn ground_height(&self, _x: f32, z: f32, from_y: f32) -> Option<f32> {
        let steps = ((-z - 0.5) / 0.3).floor().clamp(0.0, 10.0);
        let h = -0.15 * steps;
        (h <= from_y).then_some(h)
    }
}

#[derive(Debug, Default)]
struct Report {
    states: Vec<RagdollState>,
    max_state_fall: bool,
    hand_first: Option<bool>,
    final_root: Vec3,
    final_state: RagdollState,
    min_head_clearance: f32,
}

fn run(
    push: [f32; 3],
    ground: &dyn GroundQuery,
    start: Vec3,
    ticks: usize,
) -> (Report, ActiveRagdoll) {
    let s = model();
    let clip = s.clip_index("repos").map(|i| s.clips[i].clone());
    let dt = 0.05;
    let mut root = start;
    let mut rag = ActiveRagdoll::default();
    let mut sim = None;
    let mut report = Report {
        min_head_clearance: f32::MAX,
        ..Report::default()
    };
    let head = s.node_index("tete").unwrap();
    let torso = s.node_index("torse").unwrap();
    let hands = [
        s.node_index("main.G").unwrap(),
        s.node_index("main.D").unwrap(),
    ];
    for tick in 0..ticks {
        let t = tick as f32 * dt;
        let pose = clip.as_ref().map_or_else(
            || LocalPose::rest(&s),
            |c| LocalPose::sample(&s, c, t, true),
        );
        let targets = pose.globals(&s, Mat4::from_translation(root));
        if tick == 5 {
            rag.push = push;
        }
        let out = step(&mut rag, &mut sim, &s, &targets, ground, dt);
        if let Some(r) = out.new_root {
            root = r;
        }
        if report.states.last() != Some(&rag.state) {
            report.states.push(rag.state);
        }
        if rag.state == RagdollState::Falling {
            report.max_state_fall = true;
        }
        if rag.drives_pose() {
            let touch = |i: usize| {
                let p = Vec3::from(rag.points[i]);
                let g = ground.ground_height(p.x, p.z, p.y + 1.0).unwrap_or(-10.0);
                p.y - g
            };
            let head_c = touch(head).min(touch(torso));
            report.min_head_clearance = report.min_head_clearance.min(touch(head));
            let hand_c = hands.iter().map(|&h| touch(h)).fold(f32::MAX, f32::min);
            if report.hand_first.is_none() && (hand_c < 0.12 || head_c < 0.12) {
                report.hand_first = Some(hand_c < 0.12 && hand_c <= head_c);
            }
        }
    }
    report.final_root = root;
    report.final_state = rag.state;
    (report, rag)
}

#[test]
fn light_push_recovers_without_falling() {
    let (r, _) = run([0.0, 0.0, -0.6], &FlatGround(0.0), Vec3::ZERO, 120);
    println!("{r:?}");
    assert!(!r.max_state_fall, "{r:?}");
    assert!(r.states.contains(&RagdollState::Stumbling), "{r:?}");
    assert_eq!(r.final_state, RagdollState::Standing, "{r:?}");
}

#[test]
fn strong_push_falls_protects_and_gets_up() {
    let (r, rag) = run([0.0, 0.0, -3.0], &FlatGround(0.0), Vec3::ZERO, 240);
    println!("{r:?}");
    assert!(r.max_state_fall, "{r:?}");
    assert!(r.states.contains(&RagdollState::Down), "{r:?}");
    assert!(r.states.contains(&RagdollState::GettingUp), "{r:?}");
    assert_eq!(r.final_state, RagdollState::Standing, "{r:?}");
    assert_eq!(
        r.hand_first,
        Some(true),
        "les mains doivent toucher le sol en premier : {r:?}"
    );
    assert!(
        r.final_root.z < -0.3,
        "relevé plus loin dans le sens de la poussée : {r:?}"
    );
    assert_eq!(rag.falls, 1);
}

#[test]
fn pushed_down_the_stairs_catches_with_arms_and_gets_up() {
    let (r, _) = run([0.0, 0.0, -2.5], &Stairs, Vec3::new(0.0, 0.0, -0.3), 300);
    println!("{r:?}");
    assert!(r.max_state_fall, "{r:?}");
    assert_eq!(r.hand_first, Some(true), "{r:?}");
    assert_eq!(r.final_state, RagdollState::Standing, "{r:?}");
    // Relevé sur une marche plus basse.
    assert!(r.final_root.y < -0.1, "{r:?}");
    assert!(r.min_head_clearance > 0.0, "{r:?}");
}

#[test]
fn deterministic() {
    let a = run([0.4, 0.0, -3.0], &Stairs, Vec3::new(0.0, 0.0, -0.3), 150).1;
    let b = run([0.4, 0.0, -3.0], &Stairs, Vec3::new(0.0, 0.0, -0.3), 150).1;
    assert_eq!(a, b);
}
