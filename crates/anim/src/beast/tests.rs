use std::sync::Arc;

use glam::{DVec3, Vec3};

use super::*;

/// Bout du canon de la patte `leg` dans la pose montrée.
fn hoof(bones: &BeastBones, pose: &[glam::Mat4], leg: &LegBones) -> Vec3 {
    let i = leg.first + 2;
    pose[i].transform_point3(leg.joints[3] - bones.at[i])
}

struct Walk {
    slip: f32,
    stances: usize,
    fastest: Pace,
}

/// Fait marcher une bête pendant `seconds`, à la vitesse `speed(t)` et au cap `yaw(t)`.
fn walk(
    model: &str,
    seconds: f32,
    speed: impl Fn(f32) -> f32,
    yaw: impl Fn(f32) -> f32,
    ground: impl Fn(DVec3) -> Option<f64>,
) -> Walk {
    let bones = Arc::new(BeastBones::new(BeastShape::of(model).expect(model)));
    let mut at = Shown {
        at: DVec3::new(0.0, ground(DVec3::ZERO).unwrap_or(0.0), 0.0),
        yaw: yaw(0.0),
        scale: 1.0,
    };
    let mut state = BeastState::standing(Arc::clone(&bones), at, 5);
    let mut held: Vec<Option<(Vec3, f32)>> = vec![None; bones.legs.len()];
    let mut out = Walk {
        slip: 0.0,
        stances: 0,
        fastest: Pace::Stand,
    };
    let dt = 1.0 / 60.0;
    for i in 0..(seconds / dt) as usize {
        let t = i as f32 * dt;
        at.yaw = yaw(t);
        let ahead = glam::Quat::from_rotation_y(at.yaw) * Vec3::NEG_Z;
        at.at += (ahead * speed(t) * dt).as_dvec3();
        at.at.y = ground(at.at).unwrap_or(at.at.y);
        state.step(at, dt, Doing::Calm, Some(&ground));
        let pose = state.pose(DVec3::ZERO);
        assert!(pose.iter().all(|m| m.is_finite()), "{model} à {t} s");
        out.fastest = match (out.fastest, state.pace()) {
            (Pace::Gallop, _) => Pace::Gallop,
            (_, now) => now,
        };
        for (k, leg) in bones.legs.iter().enumerate() {
            let shown = hoof(&bones, &pose, leg);
            held[k] = match held[k] {
                _ if !state.planted(k) => None,
                None => {
                    out.stances += 1;
                    Some((shown, 0.0))
                }
                Some((first, _)) => {
                    let far = (shown - first).length();
                    out.slip = out.slip.max(far);
                    Some((first, far))
                }
            };
        }
    }
    out
}

/// Critère de la phase : moins d'un centimètre de glissement par appui, à toutes les allures.
#[test]
fn planted_hooves_do_not_slide() {
    let flat = |_: DVec3| Some(0.0);
    for (model, _) in BEASTS {
        let bones = BeastBones::new(BeastShape::of(model).expect(model));
        let hip = bones.shape.leg_length();
        for fr in [0.05f32, 0.25, 0.6, 1.8, 4.0, 9.0] {
            let top = gait::speed_at(fr, hip);
            let it = walk(model, 8.0, |t| top * (t / 2.0).min(1.0), |_| 0.0, flat);
            eprintln!(
                "{model} Fr {fr} ({top:.1} m/s) : {:?}, {} appuis, {:.1} mm",
                it.fastest,
                it.stances,
                it.slip * 1000.0
            );
            assert!(it.stances > 8, "{model} : {} appuis", it.stances);
            assert!(it.slip < 0.01, "{model} Fr {fr} : {} m", it.slip);
        }
    }
}

#[test]
fn hooves_hold_on_bumps_and_in_turns() {
    let hills = |p: DVec3| Some(0.12 * (p.x * 0.9).sin() + 0.10 * (p.z * 1.3).cos());
    for model in [
        "@cerf",
        "@cheval",
        "@loup",
        "@bete:cerf:1.5:2.2:0.5:6:445566",
    ] {
        for speed in [1.0f32, 3.0, 7.0] {
            let turn = |t: f32| 0.9 * (t * 0.8).sin();
            let it = walk(model, 10.0, |t| speed * t.min(1.0), turn, hills);
            eprintln!("{model} {speed} m/s : {:.1} mm", it.slip * 1000.0);
            assert!(it.slip < 0.01, "{model} {speed} : {}", it.slip);
        }
    }
}

#[test]
fn a_beast_stops_with_its_feet_under_it() {
    let bones = Arc::new(BeastBones::new(BeastShape::of("@cerf").expect("cerf")));
    let mut at = Shown {
        at: DVec3::ZERO,
        yaw: 0.0,
        scale: 1.0,
    };
    let flat = |_: DVec3| Some(0.0);
    let mut state = BeastState::standing(Arc::clone(&bones), at, 1);
    for i in 0..400 {
        if i < 200 {
            at.at.z -= 0.05;
        }
        state.step(at, 1.0 / 60.0, Doing::Calm, Some(&flat));
    }
    for (i, leg) in bones.legs.iter().enumerate() {
        let hoof = state.hoof(i).unwrap_or_default() - at.at;
        assert!(state.planted(i) && hoof.y.abs() < 1e-6);
        let away = (hoof.as_vec3() - leg.joints[3]).with_y(0.0).length();
        assert!(away < 0.2, "patte {i} à {away} m de sa place");
    }
}

#[test]
fn a_grazing_beast_touches_the_grass() {
    for (model, _) in BEASTS {
        let bones = Arc::new(BeastBones::new(BeastShape::of(model).expect(model)));
        let at = Shown {
            at: DVec3::ZERO,
            yaw: 0.7,
            scale: 1.0,
        };
        let mut state = BeastState::standing(Arc::clone(&bones), at, 1);
        for _ in 0..240 {
            state.step(at, 1.0 / 60.0, Doing::Graze, Some(&|_| Some(0.0)));
        }
        let pose = state.pose(DVec3::ZERO);
        let snout = Vec3::new(0.0, -0.5, -1.0).normalize() * bones.shape.head * 0.84;
        let mouth = pose[bones::bone::HEAD].transform_point3(snout);
        eprintln!("{model} : museau à {:.0} mm du sol", mouth.y * 1000.0);
        let near = 0.12 * bones.shape.shoulder;
        assert!(
            (-0.4 * near..near).contains(&mouth.y),
            "{model} : {}",
            mouth.y
        );
    }
}

/// Critère de la phase : allures changées au Froude publié, à 20 % près.
#[test]
fn paces_change_at_the_published_froude() {
    for (model, shape) in BEASTS {
        let m = measure(shape);
        eprintln!("{model} : {m:?}");
        assert!(m.slip < 0.01 && m.stances > 20, "{model} : {m:?}");
        if shape.hops {
            continue;
        }
        let (trot, gallop) = (m.trot.unwrap_or_default(), m.gallop.unwrap_or_default());
        assert!((trot.0 / 0.35 - 1.0).abs() < 0.2, "{model} : {m:?}");
        assert!((gallop.0 / 2.5 - 1.0).abs() < 0.2, "{model} : {m:?}");
    }
}

/// Garder les sabots à leur place ne doit pas faire tressauter le corps d'une image à l'autre.
#[test]
fn the_body_moves_without_jerks() {
    let mut worst = 0.0f32;
    for (model, shape) in BEASTS {
        let bones = Arc::new(BeastBones::new(shape));
        let hip = shape.leg_length();
        for fr in [0.1f32, 0.3, 1.0, 2.0, 5.0] {
            let speed = gait::speed_at(fr, hip);
            let mut at = Shown {
                at: DVec3::ZERO,
                yaw: 0.0,
                scale: 1.0,
            };
            let mut state = BeastState::standing(Arc::clone(&bones), at, 2);
            // Une petite bête fait des pas plus rapides : même nombre d'images par foulée.
            let dt = (hip / 0.97).sqrt() / 60.0;
            let mut seen: Vec<f32> = Vec::new();
            for i in 0..480 {
                at.at.z -= f64::from(speed * (i as f32 / 120.0).min(1.0) * dt);
                state.step(at, dt, Doing::Calm, Some(&|_| Some(0.0)));
                seen.push(state.pose(DVec3::ZERO)[bones::bone::BODY].w_axis.y);
            }
            let calm = &seen[240..];
            let jerk = (calm.windows(3))
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs() / hip)
                .fold(0.0, f32::max);
            let (low, high) =
                (calm.iter()).fold((f32::MAX, 0.0f32), |a, y| (a.0.min(*y), a.1.max(*y)));
            let swing = (high - low) / hip;
            eprintln!("{model} Fr {fr} : balancement {swing:.3} hanche, à-coup {jerk:.4}");
            worst = worst.max(jerk);
            assert!(
                swing < if shape.hops { 0.4 } else { 0.2 },
                "{model} Fr {fr} : {swing}"
            );
        }
    }
    assert!(worst < 0.05, "{worst}");
}

/// Une bête découverte en pleine course galope dès sa première image, sabots posés au sol.
#[test]
fn a_beast_seen_for_the_first_time_is_already_in_its_gait() {
    let bones = Arc::new(BeastBones::new(BeastShape::of("@cerf").unwrap()));
    let at = Shown {
        at: DVec3::new(100.0, 0.0, -40.0),
        yaw: 0.0,
        scale: 1.0,
    };
    let flat = |_: DVec3| Some(0.0);
    let seen = |speed: f32, doing| {
        let way = (Vec3::NEG_Z * speed, doing);
        BeastState::arriving(Arc::clone(&bones), at, way, 3, Some(&flat))
    };
    let runner = seen(11.0, Doing::Run);
    assert_eq!(runner.pace(), Pace::Gallop);
    let rest = seen(0.0, Doing::Calm).pose(at.at);
    let run = runner.pose(at.at);
    let moved = (bones.legs.iter())
        .map(|leg| hoof(&bones, &run, leg).distance(hoof(&bones, &rest, leg)))
        .fold(0.0, f32::max);
    assert!(moved > 0.2, "les pattes courent : {moved} m");
    let head = |doing| seen(0.0, doing).pose(at.at)[bones::bone::HEAD].w_axis.y;
    assert!(head(Doing::Graze) < head(Doing::Alert) - 0.5, "tête au sol");
}
