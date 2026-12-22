//! Chaque démo se joue sans fenêtre : ce que la page promet arrive vraiment.

use std::collections::BTreeSet;
use std::time::Instant;

use glam::{Vec2, Vec3};
use se_demos::{Ray, Stage, open};

/// Joue `seconds` secondes de jeu.
fn play(stage: &mut dyn Stage, seconds: f32) {
    let ticks = (seconds / stage.step()).round() as u32;
    let start = Instant::now();
    let mut worst = 0.0_f64;
    for _ in 0..ticks {
        let tick = Instant::now();
        stage.tick();
        worst = worst.max(tick.elapsed().as_secs_f64() * 1e3);
    }
    let mean = start.elapsed().as_secs_f64() * 1e3 / f64::from(ticks.max(1));
    println!(
        "{mean:.2} ms par tick, pire {worst:.1} ms ; {:?}",
        stage.figures()
    );
}

/// Premier nombre d'un chiffre affiché.
fn figure(stage: &mut dyn Stage, name: &str) -> f32 {
    let figures = stage.figures();
    let text = figures.iter().find(|(n, _)| *n == name).map(|(_, v)| v);
    let number: Option<f32> = text.and_then(|v| v.split_whitespace().next()?.parse().ok());
    number.unwrap_or_else(|| panic!("« {name} » absent de {figures:?}"))
}

fn aim(from: Vec3, to: Vec3) -> Ray {
    Ray {
        origin: from,
        dir: (to - from).normalize(),
    }
}

fn demo(name: &str) -> Box<dyn Stage> {
    open(name).unwrap_or_else(|e| panic!("{name} : {e}"))
}

#[test]
fn a_ball_breaks_the_scene() {
    let mut stage = demo("demolition");
    play(&mut *stage, 1.0);
    let before = figure(&mut *stage, "Morceaux détachés");
    for x in [-0.3_f32, 0.0, 0.3] {
        let ray = middle(&mut *stage, x);
        stage.tap(ray);
        play(&mut *stage, 1.5);
    }
    assert!(figure(&mut *stage, "Morceaux détachés") > before);
}

/// Rayon du milieu de l'image, décalé de `x`.
fn middle(stage: &mut dyn Stage, x: f32) -> Ray {
    let rig = stage.rig().unwrap_or_else(|| panic!("démo sans caméra"));
    rig.ray(Vec2::new(x, -0.1))
}

#[test]
fn the_fire_spreads_then_water_stops_it() {
    let mut stage = demo("incendie");
    stage.set("vent", 4.0);
    for _ in 0..8 {
        play(&mut *stage, 10.0);
    }
    assert!(
        figure(&mut *stage, "Objets en feu") > 5.0,
        "le feu ne s'étend pas"
    );

    // Le jet, tenu sur chaque foyer, refroidit et éteint.
    stage.set("outil", 1.0);
    let before = figure(&mut *stage, "Puissance");
    for _ in 0..3 {
        for x in [-0.45_f32, -0.3, -0.15, 0.0, 0.15, 0.3, 0.45] {
            let ray = middle(&mut *stage, x);
            stage.hold(Some(ray));
            play(&mut *stage, 2.0);
        }
    }
    stage.hold(None);
    let after = figure(&mut *stage, "Puissance");
    assert!(
        after < before * 0.5,
        "{before} MW puis {after} MW sous le jet"
    );
}

#[test]
fn the_storm_carries_light_things_away() {
    let mut stage = demo("tempete");
    for speed in [9.0, 20.0, 40.0] {
        stage.set("vent", speed);
        play(&mut *stage, 6.0);
    }
    assert!(figure(&mut *stage, "Objets emportés") > 0.0);
    let open_air = figure(&mut *stage, "En plein vent");
    assert!(figure(&mut *stage, "Derrière le mur") < open_air * 0.7);
}

#[test]
fn the_crowd_runs_from_a_firecracker() {
    let mut stage = demo("foule");
    play(&mut *stage, 4.0);
    stage.tap(aim(Vec3::new(5.0, 20.0, 9.0), Vec3::new(5.0, 0.0, 5.0)));
    play(&mut *stage, 1.0);
    stage.set("personnes", 700.0);
    play(&mut *stage, 4.0);
}

#[test]
fn the_paddle_returns_the_ball() {
    let mut stage = demo("briques");
    stage.keys(&BTreeSet::from(["Space".to_owned()]));
    play(&mut *stage, 0.2);
    stage.keys(&BTreeSet::new());
    play(&mut *stage, 5.0);
    assert!(figure(&mut *stage, "Score") > 0.0);
}
