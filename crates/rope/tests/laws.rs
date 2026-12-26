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

/// Poteau rond ou carré de 10 cm.
fn post(square: bool) -> Solid {
    let (shape, turn) = if square {
        (rp::SharedShape::cuboid(0.05, 2.0, 0.05), 0.3)
    } else {
        (rp::SharedShape::cylinder(2.0, 0.05), 0.0)
    };
    Solid::fixed(1, shape, DVec3::ZERO, DQuat::from_rotation_y(turn), 0.4)
}

/// Une corde courte entièrement couchée contre l'objet qu'elle tient ne fait pas arrêter le calcul.
#[test]
fn a_rope_lying_wholly_on_its_load_keeps_running() {
    let post = post(true);
    let law = RopeKind::Rope
        .law(f64::from(RopeKind::Rope.usual()), None)
        .unwrap();
    let at: Vec<DVec3> = (0..=4)
        .map(|i| DVec3::new(0.0, 0.1 * f64::from(i), 0.0))
        .collect();
    let owner = Some(post.owner);
    for skip in [[None, owner], [owner, None], [owner, owner]] {
        let mut chain = Chain::line(&at, law, None);
        chain.watch(std::slice::from_ref(&post), &[], (1.0 / 120.0, 0.0), skip);
        assert!(chain.nodes.iter().all(|n| n.at.is_finite()), "{skip:?}");
    }
}

/// Lance une corde de 4 m contre `post`, tirée par ses deux bouts : enfoncement le plus fort (m) de
/// ses brins, puis de ses points. `shift` : écart au départ usuel.
fn thrown(post: &Solid, kind: RopeKind, speed: f64, across: f64, shift: f64) -> [f64; 2] {
    let law = kind.law(f64::from(kind.usual()), None).unwrap();
    let at: Vec<DVec3> = (0..=10)
        .map(|i| DVec3::new(-1.0 + shift, 0.1, i as f64 * 0.4 - 2.0 + across))
        .collect();
    let mut w = Web::default();
    w.gravity = DVec3::Y * -G;
    w.chains.push(Chain::line(&at, law, None));
    for n in &mut w.chains[0].nodes {
        n.velocity = DVec3::X * speed;
    }
    let h = 1.0 / 120.0;
    let posts = std::slice::from_ref(post);
    let (mut deepest, mut nodes) = (0.0f64, 0.0f64);
    for _ in 0..240 {
        let c = &mut w.chains[0];
        c.refine(Grain {
            longest: 0.4,
            shortest: 0.4,
        });
        let cuts = (c.haste(posts, &[], (h, 0.0)) / 0.03)
            .ceil()
            .clamp(1.0, 16.0);
        let h = h / cuts;
        for _ in 0..cuts as usize {
            let c = &mut w.chains[0];
            c.watch(posts, &[], (h, 0.0), [None, None]);
            // Les deux bouts sont tirés à travers le poteau.
            let last = c.nodes.len() - 1;
            for i in [0, last] {
                c.nodes[i].load = DVec3::X * 200.0;
            }
            w.step(h, posts, 0.0);
        }
        for s in w.chains[0].nodes.windows(2) {
            let ends = (s[0].at, s[1].at);
            let near = post.closest_on(&post.at, ends, f64::MAX);
            deepest = deepest.max(near.map_or(0.0, |(_, near)| -near.distance));
            for n in s {
                let near = post.nearest(&post.at, n.at, DVec3::ZERO);
                nodes = nodes.max(near.map_or(0.0, |near| -near.distance));
            }
        }
        if w.chains[0].nodes.iter().all(|n| n.at.x > 0.2) {
            break;
        }
    }
    [deepest, nodes]
}

#[test]
fn a_rope_thrown_at_a_post_never_goes_through() {
    let kinds = [
        (RopeKind::Rope, 0.13),
        (RopeKind::SteelCable, 0.013),
        (RopeKind::Twine, 0.4),
    ];
    // Plusieurs départs légèrement décalés : un seul tirage peut passer par chance.
    let shifts = [0.0, -0.0336, -0.0126, 0.0147, 0.0294];
    std::thread::scope(|scope| {
        for (kind, across) in kinds {
            for square in [false, true] {
                scope.spawn(move || {
                    let post = post(square);
                    for speed in [5.0, 20.0, 40.0] {
                        for shift in shifts {
                            let [deepest, nodes] =
                                thrown(&post, kind, speed, across + 0.7 * shift, shift);
                            let what = format!(
                                "{} à {speed} m/s, poteau {}, décalage {shift} m : brins \
                                 enfoncés de {:.1} mm, points de {:.1} mm",
                                kind.label(),
                                if square { "carré" } else { "rond" },
                                deepest * 1e3,
                                nodes * 1e3
                            );
                            println!("{what}");
                            assert!(deepest < 0.02, "{what}");
                        }
                    }
                });
            }
        }
    });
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
