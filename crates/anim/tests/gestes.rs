//! Phase 202 : les gestes du corps, mesurés sur la pose affichée.

mod gestes_scenes;

use gestes_scenes::Stage;
use se_anim::gesture_report;
use se_ecs::{Gesture, GestureKind};

/// Trois appuis sur quatre, la main et le pied sur leur prise.
#[test]
fn sur_une_paroi_trois_appuis_sur_quatre_tiennent() {
    for (name, kind, least) in [
        ("mur", GestureKind::ClimbWall, 3),
        ("corde", GestureKind::ClimbPole, 3),
        ("echelle", GestureKind::ClimbLadder, 2),
    ] {
        let mut s = Stage::named(name).unwrap();
        let (mut seen, mut moves) = (0, 0);
        let (mut hand, mut foot) = (Vec::new(), Vec::new());
        for _ in 0..160 {
            s.step();
            let Some(r) = gesture_report(&s.engine.world, s.who).filter(|r| r.kind == kind) else {
                continue;
            };
            seen += 1;
            if r.supports < 4 {
                moves += 1;
            }
            assert!(r.supports >= least, "{name} : {r:?} à {:.2} s", s.time);
            // Le temps que le corps se colle à la paroi.
            if seen > 10 {
                hand.push(r.hand_gap);
                foot.push(r.foot_gap);
            }
        }
        assert!(seen > 60 && moves > 20, "{name} : {seen} pas, {moves}");
        for (what, gaps) in [("main", &mut hand), ("pied", &mut foot)] {
            gaps.sort_by(f32::total_cmp);
            let (middle, worst) = (gaps[gaps.len() / 2], gaps[gaps.len() * 95 / 100]);
            println!("{name} {what} : médiane {middle:.3} m, 95 % {worst:.3} m");
            assert!(
                middle < 0.02 && worst < 0.08,
                "{name} {what} {middle} {worst}"
            );
        }
    }
}

#[test]
fn chaque_nage_a_son_geste() {
    for (name, kind) in [
        ("surplace", GestureKind::Tread),
        ("crawl", GestureKind::Crawl),
        ("brasse", GestureKind::Breaststroke),
        ("plongee", GestureKind::Dive),
        ("noye", GestureKind::Drift),
    ] {
        let mut s = Stage::named(name).unwrap();
        for _ in 0..60 {
            s.step();
        }
        let g = *s.engine.world.get::<Gesture>(s.who).unwrap();
        assert_eq!(g.kind, kind, "{name} : pieds à {}", s.feet());
    }
}
