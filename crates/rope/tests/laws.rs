//! Lois exactes, sans moteur autour (`se_rope::trials`), et corde lancée contre un poteau.
#![allow(clippy::unwrap_used)]

use glam::{DQuat, DVec3};
use se_ecs::RopeKind;
use se_physics::rapier3d::prelude as rp;
use se_rope::matter::RopeMatter;
use se_rope::mesh::Grain;
use se_rope::solid::Solid;
use se_rope::trials;
use se_rope::web::{Chain, Web};

const G: f64 = 9.81;

#[test]
fn a_hanging_cable_is_a_catenary() {
    for n in [8, 12, 24] {
        let [sag, low, high] = trials::catenary(n);
        println!("n={n} flèche {sag:?}, tensions {low:?} {high:?}");
        assert!(low.error().abs() < 0.01 && high.error().abs() < 0.01);
        assert!(sag.error().abs() < if n > 8 { 0.01 } else { 0.03 });
    }
}

#[test]
fn a_taut_cable_vibrates_at_its_own_pitch() {
    for n in [8, 12, 16] {
        let pitch = trials::pitch(n, 240.0);
        println!("n={n} : {pitch:?}");
        assert!(pitch.error().abs() < 0.02);
    }
}

#[test]
fn a_wrapped_rope_holds_as_the_capstan_law_says() {
    for (turns, radius) in [(0.5, 0.1), (1.0, 0.1), (1.0, 0.03), (2.0, 0.1)] {
        let ratio = trials::capstan(turns, radius);
        println!("{turns} tour(s), rayon {radius} : {ratio:?}");
        assert!(ratio.error().abs() < 0.05);
    }
}

#[test]
fn a_rope_breaks_at_strength_times_section() {
    for kind in RopeKind::ALL {
        let load = trials::rupture(kind).unwrap();
        println!("{} : {load:?}", kind.label());
        assert!(load.error().abs() < 0.05);
    }
}

#[test]
fn a_rope_thrown_at_a_post_never_goes_through() {
    let mut worst = 0.0f64;
    for speed in [5.0, 20.0, 40.0] {
        for (post, name) in [
            (
                Solid::fixed(
                    1,
                    rp::SharedShape::cylinder(2.0, 0.05),
                    DVec3::ZERO,
                    DQuat::IDENTITY,
                    0.4,
                ),
                "rond",
            ),
            (
                Solid::fixed(
                    1,
                    rp::SharedShape::cuboid(0.05, 2.0, 0.05),
                    DVec3::ZERO,
                    DQuat::from_rotation_y(0.3),
                    0.4,
                ),
                "carré",
            ),
        ] {
            for (kind, across) in [
                (RopeKind::Rope, 0.13),
                (RopeKind::SteelCable, 0.013),
                (RopeKind::Twine, 0.4),
            ] {
                let law = kind.law(f64::from(kind.usual()), None).unwrap();
                let at: Vec<DVec3> = (0..=10)
                    .map(|i| DVec3::new(-1.0, 0.1, i as f64 * 0.4 - 2.0 + across))
                    .collect();
                let mut w = Web::default();
                w.gravity = DVec3::Y * -G;
                w.chains.push(Chain::line(&at, law, None));
                for n in &mut w.chains[0].nodes {
                    n.velocity = DVec3::X * speed;
                }
                let h = 1.0 / 120.0;
                let (mut deepest, mut nodes) = (0.0f64, 0.0f64);
                for _ in 0..240 {
                    let c = &mut w.chains[0];
                    c.refine(Grain {
                        longest: 0.4,
                        shortest: 0.4,
                    });
                    let cuts = (c.haste(std::slice::from_ref(&post), &[], (h, 0.0)) / 0.03)
                        .ceil()
                        .clamp(1.0, 16.0);
                    let h = h / cuts;
                    for _ in 0..cuts as usize {
                        let c = &mut w.chains[0];
                        c.watch(std::slice::from_ref(&post), &[], (h, 0.0), [None, None]);
                        // Les deux bouts sont tirés à travers le poteau.
                        let last = c.nodes.len() - 1;
                        for i in [0, last] {
                            c.nodes[i].load = DVec3::X * 200.0;
                        }
                        w.step(h, std::slice::from_ref(&post), 0.0);
                    }
                    for s in w.chains[0].nodes.windows(2) {
                        let (_, near) = post
                            .closest_on(&post.at, (s[0].at, s[1].at), f64::MAX)
                            .unwrap();
                        deepest = deepest.max(-near.distance);
                        for n in s {
                            nodes = nodes
                                .max(-post.nearest(&post.at, n.at, DVec3::ZERO).unwrap().distance);
                        }
                    }
                    if w.chains[0].nodes.iter().all(|n| n.at.x > 0.2) {
                        break;
                    }
                }
                // Une corde passée au travers aurait tous ses points derrière, sans contour.
                println!(
                    "{} à {speed} m/s, poteau {name} : enfoncée de {:.1} mm (points {:.1})",
                    kind.label(),
                    deepest * 1e3,
                    nodes * 1e3
                );
                worst = worst.max(deepest);
            }
        }
    }
    assert!(worst < 0.02);
}

#[test]
fn four_strands_share_the_load() {
    let [pull, lift] = trials::four_strands(0.0).unwrap();
    assert!(pull.error().abs() < 0.02, "{pull:?}");
    assert!((lift.measured - lift.expected).abs() < 0.03, "{lift:?}");
    // Des axes qui frottent coûtent quelques pour cent.
    let [pull, _] = trials::four_strands(0.01).unwrap();
    assert!((0.03..0.12).contains(&pull.error()), "{pull:?}");
}
