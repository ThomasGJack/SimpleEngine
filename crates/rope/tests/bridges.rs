//! Ponts suspendus : dimensions, flèche, vibration et charge de rupture.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use glam::DVec3;
use se_ecs::SuspensionBridge;
use se_rope::bridge::{Load, Span, capacity, plan, queue};
use se_rope::web::Web;

fn road() -> SuspensionBridge {
    SuspensionBridge {
        span: 200.0,
        ..SuspensionBridge::default()
    }
}

/// Le pont part en équilibre : à vide, il ne bouge pas d'un millimètre.
#[test]
fn an_empty_bridge_starts_at_rest() {
    let mut web = Web::default();
    for b in [
        road(),
        SuspensionBridge {
            planks: true,
            width: 2.0,
            ..SuspensionBridge::default()
        },
    ] {
        let mut s = Span::new(plan(&b).unwrap(), DVec3::ZERO, DVec3::X).unwrap();
        for _ in 0..120 {
            s.blow(|_| DVec3::ZERO);
            assert!(!s.step(&mut web, 1.0 / 60.0, &[]));
        }
        println!("{:?} {} {}", s.plan, s.dip(), s.strain());
        assert!(s.dip() < 0.002, "{}", s.dip());
        assert!((0.05..0.45).contains(&s.strain()), "{}", s.strain());
    }
}

/// Charge répartie : la tension du câble suit H = w L² / 8 f.
#[test]
fn a_full_load_pulls_as_the_parabola_says() {
    let mut web = Web::default();
    let b = road();
    let p = plan(&b).unwrap();
    let mut s = Span::new(p.clone(), DVec3::ZERO, DVec3::X).unwrap();
    let loads: Vec<Load> = (0..400)
        .map(|i| Load {
            along: -99.75 + 0.5 * f64::from(i),
            aside: 0.0,
            mass: 0.5 * p.load,
        })
        .collect();
    s.carry(&loads);
    s.rest(&mut web);
    let sag = p.sag + s.dip();
    let w = p.deck_mass + p.load + 2.0 * s.chain.laws[0].mass;
    let expected = 0.5 * w * 9.81 * p.span.powi(2) / (8.0 * sag);
    let middle = s
        .chain
        .segments
        .iter()
        .filter(|s| s.law == 0)
        .map(|s| s.tension)
        .fold(f64::MAX, f64::min);
    println!("{middle} {expected} dip {}", s.dip());
    assert!((middle / expected - 1.0).abs() < 0.03);
}

/// La réponse donnée au débutant est celle que le pont donne quand on y pose les voitures.
#[test]
fn it_breaks_with_the_announced_number_of_cars() {
    // Une passerelle dont les câbles ont été choisis trop fins.
    let weak = SuspensionBridge {
        span: 60.0,
        width: 3.0,
        cable: Some(0.012),
        planks: true,
        ..SuspensionBridge::default()
    };
    let told = capacity(&weak, 1500.0).unwrap();
    println!("{told:?}");
    println!("{:?}", capacity(&road(), 1500.0).unwrap());
    let breaks = told.breaks_at.unwrap();
    assert!((2..told.room).contains(&breaks), "{told:?}");
    let p = plan(&weak).unwrap();
    for (count, holds) in [(breaks - 1, true), (breaks, false)] {
        let mut web = Web::default();
        let mut s = Span::new(p.clone(), DVec3::ZERO, DVec3::X).unwrap();
        let mut broke = false;
        // Posées en douceur, en vingt secondes, puis laissées là dix secondes.
        for t in 0..1800 {
            let x = f64::from(t.min(1200)) / 1200.0;
            let share = x * x * (3.0 - 2.0 * x);
            let loads: Vec<Load> = (queue(&p)[..count].iter())
                .flat_map(|[along, aside]| {
                    [-1.3, 1.3].map(|x| Load {
                        along: along + x,
                        aside: *aside,
                        mass: 750.0 * share,
                    })
                })
                .collect();
            s.carry(&loads);
            s.blow(|_| DVec3::ZERO);
            broke |= s.step(&mut web, 1.0 / 60.0, &[]);
        }
        println!("{count} {} {}", s.strain(), s.dip());
        assert_eq!(broke, !holds, "{count} voitures");
        assert_eq!(s.gives_way(), !holds);
    }
}

/// Une rupture n'en entraîne pas d'autres sans raison : le tablier parti, les câbles restent.
#[test]
fn cables_outlive_the_deck() {
    let b = SuspensionBridge {
        span: 40.0,
        width: 4.0,
        ..SuspensionBridge::default()
    };
    let mut web = Web::default();
    let mut s = Span::new(plan(&b).unwrap(), DVec3::ZERO, DVec3::X).unwrap();
    let (mut cut, mut fell) = (0, false);
    for _ in 0..600 {
        s.carry(&[Load {
            along: -3.0,
            aside: -0.5,
            mass: 200_000.0,
        }]);
        s.blow(|_| DVec3::ZERO);
        s.step(&mut web, 1.0 / 60.0, &[]);
        if !fell {
            cut = s.chain.segments.iter().filter(|s| s.cut()).count();
            if s.gives_way() {
                s.drop_deck();
                fell = true;
            }
        }
    }
    let after = s.chain.segments.iter().filter(|s| s.law < 2 && s.cut());
    assert!(fell && after.count() < cut + 4, "{cut}");
}
