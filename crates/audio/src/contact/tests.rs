#![allow(clippy::unwrap_used)]

use glam::Vec3;
use se_matter::Library;

use super::body::{bar_hz, plate_hz};
use super::*;

fn substance(id: &str) -> Substance {
    Substance::of(Library::builtin().unwrap().material(id).unwrap()).unwrap()
}

fn cube(id: &str, side: f32, mass: f32) -> SoundBody {
    SoundBody::new(
        substance(id),
        Outline::Box(Vec3::splat(side)),
        Some(mass),
        None,
    )
}

fn floor(id: &str) -> SoundBody {
    SoundBody::new(
        substance(id),
        Outline::Box(Vec3::new(20.0, 0.5, 20.0)),
        None,
        None,
    )
}

const WOOD: &str = "wood_pine_eastern_white";

#[test]
#[ignore = "affichage"]
fn show() {
    let bodies = [
        ("caisse bois 60 cm 25 kg", cube(WOOD, 0.6, 25.0)),
        ("caisse acier 60 cm 60 kg", cube("steel", 0.6, 60.0)),
        (
            "bille verre 2 cm",
            SoundBody::new(substance("glass"), Outline::Ball(0.01), Some(0.0105), None),
        ),
        (
            "bouteille verre",
            SoundBody::new(
                substance("glass"),
                Outline::Tube(0.04, 0.25),
                Some(0.5),
                None,
            ),
        ),
        (
            "barre acier 1 m",
            SoundBody::new(
                substance("steel"),
                Outline::Box(Vec3::new(1.0, 0.02, 0.02)),
                Some(3.15),
                None,
            ),
        ),
        (
            "balle caoutchouc",
            SoundBody::new(substance("rubber"), Outline::Ball(0.1), Some(4.0), None),
        ),
        ("pavé granit 20 cm", cube("granite", 0.2, 21.0)),
        (
            "bidon acier",
            SoundBody::new(
                substance("steel"),
                Outline::Tube(0.29, 0.88),
                Some(18.0),
                None,
            ),
        ),
    ];
    for g in [
        "steel",
        "concrete",
        "wood_oak_white_white",
        "sand",
        "carpet",
    ] {
        for (name, b) in &bodies {
            let s = strike(b, &floor(g), 3.0, 1);
            let t = std::time::Instant::now();
            let r = s.render();
            let ms = t.elapsed().as_secs_f32() * 1e3;
            let r2 = scrape(b, &floor(g), RubKind::Slide, 1.0, b.mass * 9.81, 1);
            let t = std::time::Instant::now();
            std::hint::black_box(r2.render());
            println!(
                "{g:22} {name:26} {:5.1} dB  contact {:6.3} ms  t60 {:.2} s  {:5.0} Hz  {} modes, {:.2} s en {ms:.1} ms | traîné {:.0} dB {:.1} ms",
                s.level,
                s.contact * 1e3,
                s.t60(),
                s.brightness(),
                s.partials.len(),
                r.samples.len() as f32 / RATE as f32,
                r2.level,
                t.elapsed().as_secs_f32() * 1e3
            );
        }
    }
}

#[test]
fn a_plate_and_a_bar_ring_at_their_textbook_pitch() {
    let steel = substance("steel");
    // Tôle d'acier 1 × 1 m de 2 mm appuyée : D = 153,8 N·m, f11 = π·√(D/ρt) = 9,82 Hz.
    let f = plate_hz(&steel, [1.0, 1.0], 0.002, 1, 1);
    assert!((f / 9.82 - 1.0).abs() < 0.01, "{f}");
    // Barre d'acier libre de 1 m et 10 mm : 1,028·(t/L²)·√(E/ρ) = 53,1 Hz, puis 2,757 fois.
    let first = bar_hz(&steel, 1.0, 0.01, 1);
    assert!((first / 53.1 - 1.0).abs() < 0.01, "{first}");
    let ratio = bar_hz(&steel, 1.0, 0.01, 2) / first;
    assert!((ratio - 2.757).abs() < 0.01, "{ratio}");
}

#[test]
fn a_wooden_crate_dropped_on_metal_sounds_right_without_any_script() {
    let check = check_world_sounds().unwrap();
    println!("{:#?}\n{:#?}", check.measures, check.recognized);
    let d = &check.drop;
    println!("crête {} calme {}", d.peak, d.quiet_at_rest);
    for k in &d.knocks {
        println!("{:?} {:.2} m/s {:.0} dB", k.kind, k.speed, k.level);
    }
    assert!(check.ok);
}

#[test]
fn glass_breaks_bright_wood_and_brick_break_dull() {
    let shard = |id: &str, size: Vec3| {
        let s = substance(id);
        SoundBody::new(
            s,
            Outline::Box(size),
            Some(s.density * size.element_product()),
            None,
        )
    };
    let burst = |energy: f32| Burst { pieces: 30, energy };
    let glass = shard("glass", Vec3::new(0.12, 0.12, 0.004));
    let brick = shard("brick", Vec3::new(0.25, 0.2, 0.1));
    let wood = shard("wood_oak_white_white", Vec3::new(0.4, 0.1, 0.018));
    let [g, b, w] = [(&glass, 6.0), (&brick, 20.0), (&wood, 20.0)]
        .map(|(body, energy)| shatter(body, burst(energy), 5));
    for (name, s) in [("verre", &g), ("brique", &b), ("bois", &w)] {
        println!(
            "{name} : {:.0} dB, {:.0} Hz, {:.2} s",
            s.level,
            s.brightness(),
            s.t60()
        );
        assert!((80.0..130.0).contains(&s.level), "{name} : {} dB", s.level);
    }
    assert!(g.brightness() > 1.5 * w.brightness());
    assert!(g.t60() > 2.0 * w.t60() && g.t60() > 2.0 * b.t60());
    // Cent fois plus d'énergie : 20 dB de plus, à la même hauteur.
    let louder = shatter(&glass, burst(600.0), 5);
    assert!((louder.level - g.level - 20.0).abs() < 0.1);
    assert!((louder.brightness() / g.brightness() - 1.0).abs() < 1e-3);
    // De petits éclats sonnent plus haut que de grands.
    let small = shatter(&shard("glass", Vec3::new(0.05, 0.05, 0.004)), burst(6.0), 5);
    assert!(small.brightness() > g.brightness());
    let start = std::time::Instant::now();
    let sound = g.render();
    println!(
        "{} échantillons en {:?}",
        sound.samples.len(),
        start.elapsed()
    );
    assert!(sound.samples.iter().all(|s| s.is_finite()));
}
