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

/// Valeurs de 2 / (π·x·|Hₙ'(x)|²) intégrées à part, par les formules de Bessel.
#[test]
fn a_lobed_ring_is_as_silent_as_bessel_says() {
    for (x, n, expected) in [
        (0.37, 2, 6.829e-4),
        (1.84, 4, 8.037e-3),
        (2.405, 2, 1.0),
        (2.9, 5, 2.957e-2),
        (4.06, 6, 8.872e-2),
    ] {
        let found = super::body::lobed(x, n);
        assert!((found / expected - 1.0).abs() < 0.01, "{x}, {n} : {found}");
    }
}

fn plate(id: &str, size: Vec3) -> SoundBody {
    let s = substance(id);
    let mass = s.density * size.element_product();
    SoundBody::new(s, Outline::Box(size), Some(mass), None)
}

#[test]
fn a_held_or_resting_object_rings_shorter() {
    let free = plate("steel", Vec3::new(0.3, 0.2, 0.004));
    let first = |s: Support| free.supported(s).modes()[0];
    let [hung, dropped, resting, held] = [
        Support::Free,
        Support::Dropped,
        Support::Resting,
        Support::Held,
    ]
    .map(first);
    assert!(hung.t60() > 2.0 * dropped.t60());
    assert!(dropped.t60() > resting.t60() && resting.t60() > held.t60());
    assert!((hung.hz - held.hz).abs() < 1e-3, "la note ne change pas");
}

#[test]
fn a_full_glass_sounds_lower_than_an_empty_one() {
    let glass = SoundBody::new(
        substance("glass"),
        Outline::Tube(0.035, 0.1),
        Some(0.2),
        Some(0.002),
    );
    assert!(matches!(glass.form, Form::Vessel { .. }));
    let note = |fill: f32| glass.filled(fill).modes()[0].hz;
    assert!(note(0.5) < note(0.0) && note(0.5) > 0.9 * note(0.0));
    assert!(note(1.0) < 0.8 * note(0.0), "{} {}", note(1.0), note(0.0));
}

#[test]
fn twice_the_force_is_six_decibels_louder() {
    let object = plate("aluminium", Vec3::new(0.4, 0.35, 0.002));
    let hammer = SoundBody::new(substance("steel"), Outline::Ball(0.008), Some(0.0168), None);
    let level = |v: f32| strike(&object, &hammer, v, 3).level;
    let gain = level(1.0) - level(0.5);
    // Plus vite, le contact est aussi plus bref : un peu plus que les 6 dB de la force.
    assert!((6.0..8.0).contains(&gain), "{gain} dB");
}

#[test]
fn a_stopped_ball_pushes_the_air_before_it_rings() {
    let steel = substance("steel");
    let shape = Outline::Ball(0.05);
    let ball = SoundBody::new(steel, shape, Some(steel.density * shape.volume()), None);
    let mut hit = strike(&ball, &floor("steel"), 1.0, 1);
    hit.partials.clear();
    let peak = hit.pressures().iter().fold(0.0_f32, |m, p| m.max(p.abs()));
    // Arrêt instantané : ρ·c·v·a/r, en moyenne sur les directions.
    let limit = 413.0 * 0.05 * hit.thuds[0].unwrap().speed / 3.0_f32.sqrt();
    println!("{peak} Pa, au plus {limit}");
    assert!(
        peak < limit && peak > 0.1 * limit,
        "{peak} Pa, au plus {limit}"
    );
}

#[test]
fn a_plate_is_louder_from_the_front_than_from_the_edge() {
    let object = plate("steel", Vec3::new(0.3, 0.2, 0.003));
    let seen = |facing| strike_seen(&object, &floor("concrete"), 1.0, 5, facing).level;
    assert!(seen(Some(1.0)) > seen(None) && seen(None) > seen(Some(0.0)));
}

#[test]
fn a_step_has_a_heel_then_a_toe_and_follows_weight_and_floor() {
    let foot = |weight: f32, sole: &str| {
        let library = Library::builtin().unwrap();
        foot(sole.to_owned(), weight).body(library).unwrap()
    };
    let walk = heel_speed(1.4);
    let rubber = foot(75.0, "rubber_floor");
    let one = step(&rubber, &floor("concrete"), walk, 1);
    let gap = one.toe.as_ref().unwrap().1;
    assert!((0.08..0.15).contains(&gap), "{gap} s");
    let running = step(&rubber, &floor("concrete"), heel_speed(4.0), 1);
    assert!(running.toe.is_none());
    let level =
        |weight, sole: &str, ground: &str| step(&foot(weight, sole), &floor(ground), walk, 1).level;
    for ground in ["concrete", WOOD, "steel", "carpet"] {
        for sole in ["rubber_floor", "leather", "wood_oak_white_white"] {
            let s = step(&foot(75.0, sole), &floor(ground), walk, 1);
            println!(
                "{sole} sur {ground} : {:.0} dB, talon {:.0} dB, {:.0} Hz",
                s.level,
                strike(&foot(75.0, sole), &floor(ground), walk, 1).level,
                s.heel.brightness()
            );
        }
        let heavier = level(110.0, "rubber_floor", ground) - level(50.0, "rubber_floor", ground);
        println!("{ground} : {heavier:+.1} dB de 50 à 110 kg");
        // Sur une dalle, un choc plus lourd dure plus longtemps sans être plus fort.
        assert!(heavier > if ground == "concrete" { -1.0 } else { 2.0 });
    }
    // Un plancher résonne, une dalle non.
    assert!(level(75.0, "rubber_floor", WOOD) > level(75.0, "rubber_floor", "concrete"));
}
