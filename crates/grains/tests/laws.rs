//! Sable, neige et boue face aux lois et aux mesures.

use glam::Vec3;
use se_grains::laws::run;
use se_grains::{Heap, Matter, Shape, Solid};

fn check(name: &str) {
    let points = run(name).unwrap_or_default();
    assert!(!points.is_empty());
    for p in points {
        assert!(
            p.holds(),
            "{name}, {} : {} au lieu de {} ± {}",
            p.what,
            p.measured,
            p.expected,
            p.tolerance
        );
    }
}

#[test]
fn sand_slides_above_its_angle_only() {
    check("friction");
}

#[test]
fn a_column_of_sand_spreads_as_measured() {
    check("column");
}

#[test]
fn poured_sand_stops_at_its_angle() {
    check("heap");
}

#[test]
fn a_block_of_snow_stands() {
    check("standing");
}

#[test]
fn snow_packs_as_measured() {
    check("packing");
}

#[test]
fn mud_flows_as_computed() {
    check("mud");
}

#[test]
fn thick_mud_flows_as_computed() {
    check("thick_mud");
}

/// Bac fermé de 20 cm, rempli sur 10 cm.
fn tray(matter: Matter) -> (Heap, impl Fn(Vec3) -> f32 + Sync) {
    let mut heap = Heap::new(matter, 0.02);
    heap.fill(Vec3::new(-0.1, 0.0, -0.1), Vec3::new(0.1, 0.1, 0.1), |_| {
        true
    });
    let walls = |p: Vec3| p.y.min(0.1 - p.x.abs()).min(0.1 - p.z.abs());
    (heap, walls)
}

#[test]
fn the_ground_carries_a_solid_with_the_force_it_reports() {
    let (mut heap, walls) = tray(Matter::sand());
    heap.advance(0.2, &walls, &mut []);
    // Une boule de 3 kg posée : l'effort rendu finit par la porter.
    let mut ball = [Solid::new(Shape::Ball(0.04), Vec3::Y * 0.14)];
    let dt = 0.002;
    let mut felt = Vec::new();
    for _ in 0..400 {
        let push = heap.advance(dt, &walls, &mut ball);
        ball[0].velocity += (push[0].force / 3.0 + heap.gravity) * dt;
        felt.push(push[0].force.y);
    }
    let force = felt[200..].iter().sum::<f32>() / 200.0;
    assert!((force / (3.0 * 9.81) - 1.0).abs() < 0.05, "{force} N");
    assert!(ball[0].at.y > 0.06, "au fond : {}", ball[0].at);
    assert!(ball[0].velocity.length() < 0.05);
}

#[test]
fn nothing_leaves_a_closed_tray() {
    for matter in [Matter::sand(), Matter::snow(), Matter::mud()] {
        let (mut heap, walls) = tray(matter);
        let mass = heap.mass();
        heap.gravity.x = 3.0;
        heap.advance(0.5, &walls, &mut []);
        assert_eq!(heap.mass(), mass);
        for g in &heap.grains {
            assert!(walls(g.at) > -heap.cell(), "sorti : {}", g.at);
        }
        // Le volume occupé reste celui de départ, à la dilatation du sable près.
        let middle = heap.grains.iter().map(|g| g.at.y).sum::<f32>() / heap.grains.len() as f32;
        assert!((0.045..0.062).contains(&middle), "hauteur moyenne {middle}");
    }
}

#[test]
fn the_same_start_gives_the_same_end() {
    let end = || {
        let (mut heap, walls) = tray(Matter::mud());
        heap.gravity.x = 3.0;
        heap.advance(0.1, &walls, &mut []);
        heap.grains
    };
    assert_eq!(end(), end());
}
