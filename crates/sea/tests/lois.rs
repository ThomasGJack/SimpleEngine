//! La mer face aux lois publiées.

use std::sync::Arc;

use glam::{DVec2, Vec2};
use se_sea::coast::{Coast, CoastPlan, Ground};
use se_sea::spectrum::{Shape, Train, dispersion, group_speed, wave_speed};
use se_sea::surf::run_up_2;
use se_sea::{Limits, SeaKey, SeaNow, Spread, WindSea, breaker_index, iribarren};

fn near(measured: f64, expected: f64, part: f64, what: &str) {
    let off = measured / expected - 1.0;
    println!(
        "{what} : {measured:.4} pour {expected:.4} ({:+.1} %)",
        100.0 * off
    );
    assert!(off.abs() <= part, "{what} : {measured} pour {expected}");
}

fn settled(u: f32) -> WindSea {
    WindSea::settled(Vec2::new(u, 0.0), Limits::default())
}

/// Hauteur significative relevée par une bouée immobile : quatre écarts types.
fn buoy(sea: impl Fn(f64) -> SeaNow, at: DVec2, minutes: u32) -> f64 {
    let heights: Vec<f64> = (0..minutes * 120)
        .map(|i| f64::from(sea(f64::from(i) * 0.5).at(at).rise))
        .collect();
    let mean = heights.iter().sum::<f64>() / heights.len() as f64;
    4.0 * (heights.iter().map(|h| (h - mean).powi(2)).sum::<f64>() / heights.len() as f64).sqrt()
}

#[test]
fn wind_makes_the_sea() {
    for (u, height, period) in [(10.0, 2.2, 7.5), (15.0, 5.0, 11.2), (20.0, 9.0, 15.0)] {
        let train = settled(u).train();
        near(f64::from(train.height), height, 0.1, "hauteur");
        near(f64::from(train.period), period, 0.1, "période");
        // La surface elle-même, pas seulement la formule.
        let spread = Spread::of_wind(&settled(u));
        let wind = Vec2::new(u, 0.0);
        let sea = |t| SeaNow::new(&spread, wind, t, None);
        near(buoy(sea, DVec2::new(12.0, -7.0), 120), height, 0.1, "bouée");
    }
}

#[test]
fn waves_travel_at_their_speed() {
    // Fond plat : la crête suivie d'un instant à l'autre va à la vitesse de sa longueur.
    for (period, depth) in [(6.0f32, 200.0f32), (8.0, 12.0), (12.0, 6.0), (10.0, 20.0)] {
        let ground = Ground::new(DVec2::splat(-600.0), 10.0, [241, 121], |p| {
            // Une rampe mène du large au plateau.
            let t = ((p.x + 500.0) / 500.0).clamp(0.0, 1.0) as f32;
            200.0 + (depth - 200.0) * t
        });
        let coast = CoastPlan::new(ground).map(|p| Arc::new(p.solve()));
        let train = Train {
            height: 0.05,
            period,
            toward: Vec2::from_angle(0.13),
        };
        let phase = |x: f64, t: f64| {
            let now = SeaNow::regular(train, t, coast.clone());
            now.at(DVec2::new(x, 0.0)).rise
        };
        // Longueur : deux passages à zéro en montant, vus d'un coup.
        let mut zeros = Vec::new();
        let mut last = phase(400.0, 0.0);
        for i in 1..3000 {
            let x = 400.0 + f64::from(i) * 0.25;
            let h = phase(x, 0.0);
            if last < 0.0 && h >= 0.0 {
                zeros.push(x - 0.25 * f64::from(h / (h - last)));
            }
            last = h;
        }
        let length = (zeros[zeros.len() - 1] - zeros[0]) / (zeros.len() - 1) as f64;
        // La crête avance selon X d'une longueur vue selon X par période.
        let speed = length / f64::from(period);
        let turned = |l: f64| {
            // La direction change avec le fond (Snell) : le nombre d'onde le long de Z est gardé.
            let kz =
                (2.0 * std::f64::consts::PI / f64::from(period)).powi(2) / 9.81 * 0.13f64.sin();
            let kx = 2.0 * std::f64::consts::PI / l;
            2.0 * std::f64::consts::PI / kx.hypot(kz)
        };
        let real = turned(length);
        near(
            real / f64::from(period),
            wave_speed(real, f64::from(depth)),
            0.02,
            "vitesse",
        );
        assert!(speed > 0.0);
    }
}

/// Plage droite de pente `slope`, la mer à −X.
fn beach(slope: f32, deep: f32, cell: f32) -> Coast {
    // Assez de sable pour que le bord de la carte, qui rejoint le large, reste loin de l'eau.
    let long = deep / slope + 200.0;
    let size = [((long + 300.0) / cell) as u32, 40];
    let ground = Ground::new(
        DVec2::new(-f64::from(long), -20.0 * f64::from(cell)),
        cell,
        size,
        |p| (-p.x as f32 * slope).min(deep),
    );
    let Some(plan) = CoastPlan::new(ground) else {
        panic!("fond trop profond");
    };
    plan.solve()
}

/// Hauteur crête à creux d'une vague régulière en chaque point, du large au bord.
fn heights(coast: &Arc<Coast>, train: Train, slope: f32) -> Vec<(f32, f32)> {
    let steps = 40;
    let seas: Vec<SeaNow> = (0..steps)
        .map(|i| {
            let t = f64::from(train.period) * f64::from(i) / f64::from(steps);
            SeaNow::regular(train, t, Some(coast.clone()))
        })
        .collect();
    (1..400)
        .map(|i| {
            let depth = i as f32 * 0.02 * train.height;
            let p = DVec2::new(f64::from(-depth / slope), 0.0);
            let all = seas.iter().map(|s| s.at(p).rise);
            let (low, high) = all.fold((9e9f32, -9e9f32), |m, h| (m.0.min(h), m.1.max(h)));
            (depth, high - low)
        })
        .collect()
}

#[test]
fn waves_break_where_battjes_saw_them() {
    for (height, period, slope) in [
        (1.0, 8.0, 0.02),
        (2.0, 10.0, 0.05),
        (1.0, 6.0, 0.1),
        (1.5, 12.0, 0.033),
    ] {
        let coast = Arc::new(beach(slope, 60.0, 4.0f32.min(0.3 / slope)));
        let train = Train {
            height,
            period,
            toward: Vec2::X,
        };
        let profile = heights(&coast, train, slope);
        // Le point de déferlement est celui où la vague est la plus haute.
        let (depth, tall) = profile
            .iter()
            .copied()
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap();
        let length = 9.81 * period * period / std::f32::consts::TAU;
        let xi = iribarren(slope, height, length);
        near(
            f64::from(tall / depth),
            f64::from(breaker_index(xi)),
            0.2,
            "hauteur / profondeur",
        );
        // Avant de se briser, elle a grandi.
        assert!(tall > 1.02 * height, "{tall} pour {height}");
    }
}

#[test]
fn water_climbs_the_sand_as_measured() {
    for (u, slope) in [(10.0, 0.08), (8.0, 0.04)] {
        let coast = Arc::new(beach(slope, 60.0, (0.3 / slope).min(4.0)));
        let sea = settled(u);
        let spread = Spread::of_wind(&sea);
        // Plus haut point mouillé à chaque instant, sur 20 minutes ; chaque sommet est une montée.
        let reach: Vec<f32> = (0..2400)
            .map(|i| {
                let now = SeaNow::new(&spread, sea.wind, f64::from(i) * 0.5, Some(coast.clone()));
                (0..60)
                    .map(|j| j as f32 * 0.05 - 0.5)
                    .filter(|z| now.at(DVec2::new(f64::from(z / slope), 0.0)).rise > *z)
                    .fold(-1.0, f32::max)
            })
            .collect();
        let mut tops: Vec<f32> = reach
            .windows(3)
            .filter(|w| w[1] > w[0] && w[1] >= w[2])
            .map(|w| w[1])
            .collect();
        tops.sort_by(f32::total_cmp);
        let rare = tops[(tops.len() as f32 * 0.98) as usize];
        let train = sea.train();
        let expected = run_up_2(
            slope,
            train.height,
            9.81 * train.period.powi(2) / std::f32::consts::TAU,
        );
        // Stockdon donne 38 cm d'écart type à sa propre loi.
        println!(
            "montée {rare:.2} m pour {expected:.2} m, {} vagues",
            tops.len()
        );
        assert!((rare - expected).abs() < 0.38, "{rare} {expected}");
    }
}

/// L'eau qui monte sur le sable reste reliée à la mer : pas de crête seule en haut de la plage.
#[test]
fn climbing_water_stays_in_one_piece() {
    for (u, slope) in [(15.0, 0.04), (10.0, 0.08)] {
        let coast = Arc::new(beach(slope, 60.0, (0.3 / slope).min(4.0)));
        let sea = settled(u);
        let spread = Spread::of_wind(&sea);
        let mut torn = 0;
        for i in 0..600 {
            let now = SeaNow::new(&spread, sea.wind, f64::from(i) * 0.5, Some(coast.clone()));
            let wet = |j: usize| {
                let z = j as f32 * 0.05;
                now.at(DVec2::new(f64::from(z / slope), 0.0)).rise > z + 0.02
            };
            let pieces = (1..80).filter(|j| wet(*j) && !wet(j - 1)).count();
            torn += usize::from(pieces > 0);
        }
        println!("{u} m/s : eau en plusieurs morceaux {torn} fois sur 600");
        assert!(torn < 30, "{torn}");
    }
}

#[test]
fn an_island_shelters_and_a_cape_turns_the_waves() {
    let ground = Ground::new(DVec2::splat(-1000.0), 10.0, [201, 201], |p| {
        let far = p.length() as f32;
        // Île ronde de 200 m de rayon, bords raides.
        ((far - 200.0) * 0.6).clamp(-20.0, 60.0)
    });
    let coast = Arc::new(CoastPlan::new(ground).unwrap().solve());
    let train = Train {
        height: 1.0,
        period: 8.0,
        toward: Vec2::X,
    };
    let sea = SeaNow::regular(train, 0.0, Some(coast));
    let tall = |x: f64, z: f64| sea.around(DVec2::new(x, z)).deviation() * 8f32.sqrt();
    let (open, behind) = (
        tall(-700.0, 0.0),
        (-4..=4)
            .map(|i| tall(400.0, f64::from(i) * 30.0))
            .sum::<f32>()
            / 9.0,
    );
    println!(
        "devant {open:.2}, derrière {behind:.2}, au large du côté {:.2}",
        tall(0.0, 700.0)
    );
    assert!((open - 1.0).abs() < 0.2);
    assert!(behind < 0.5 * open);
}

#[test]
fn a_shift_of_wind_builds_then_calms_the_sea() {
    let limits = Limits::default();
    let calm = SeaKey::settled(Vec2::new(5.0, 0.0), limits);
    let storm = Vec2::new(20.0, 0.0);
    let hour = calm.after(storm, limits, 3600.0);
    let day = (0..48).fold(calm, |k, _| k.after(storm, limits, 1800.0 * 2.0));
    assert!(hour.height() > calm.height() && hour.height() < 0.5 * day.height());
    near(f64::from(day.height()), 9.0, 0.1, "après deux jours");
    // Une seule fois ou en petits pas : la même mer.
    let steps = (0..60).fold(calm, |k, _| k.after(storm, limits, 60.0));
    near(
        f64::from(steps.height()),
        f64::from(hour.height()),
        0.02,
        "en petits pas",
    );
    let after = day.after(Vec2::new(5.0, 0.0), limits, 600.0);
    assert!(
        after.height() > 0.9 * day.height(),
        "la houle reste : {}",
        after.height()
    );
    let later = (0..72).fold(after, |k, _| k.after(Vec2::new(5.0, 0.0), limits, 3600.0));
    assert!(later.height() < 1.0, "{}", later.height());
}

/// Lac Michigan, bouée NDBC 45007 (domaine public) : fréquences (Hz) et densités (m²/Hz).
const BANDS: [f64; 47] = [
    0.02, 0.0325, 0.0375, 0.0425, 0.0475, 0.0525, 0.0575, 0.0625, 0.0675, 0.0725, 0.0775, 0.0825,
    0.0875, 0.0925, 0.1, 0.11, 0.12, 0.13, 0.14, 0.15, 0.16, 0.17, 0.18, 0.19, 0.2, 0.21, 0.22,
    0.23, 0.24, 0.25, 0.26, 0.27, 0.28, 0.29, 0.3, 0.31, 0.32, 0.33, 0.34, 0.35, 0.365, 0.385,
    0.405, 0.425, 0.445, 0.465, 0.485,
];
const SOUTH: [f64; 47] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.02, 0.04, 0.03, 0.03, 0.04, 0.07, 0.25,
    0.88, 5.19, 5.27, 2.49, 2.6, 1.64, 2.02, 1.12, 1.16, 1.2, 0.63, 0.47, 0.67, 0.3, 0.49, 0.57,
    0.21, 0.17, 0.22, 0.17, 0.3, 0.08, 0.11, 0.2, 0.1, 0.06, 0.05, 0.04, 0.02, 0.04,
];

const NORTH: [f64; 47] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.03, 0.43, 1.27, 2.98, 10.59, 9.59,
    5.55, 4.53, 5.27, 3.61, 2.65, 2.0, 1.35, 1.79, 1.12, 1.06, 0.45, 0.54, 0.37, 0.35, 0.48, 0.28,
    0.42, 0.33, 0.24, 0.13, 0.18, 0.13, 0.1, 0.11, 0.09, 0.07, 0.03, 0.05, 0.04, 0.03,
];
const WEST: [f64; 47] = [
    0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.01, 0.02, 0.01, 0.06, 0.26,
    0.67, 2.02, 4.66, 4.3, 3.41, 2.35, 1.76, 1.29, 0.73, 0.89, 1.0, 0.38, 0.61, 0.54, 0.44, 0.32,
    0.31, 0.16, 0.18, 0.12, 0.11, 0.13, 0.07, 0.08, 0.04, 0.05, 0.04, 0.03, 0.03,
];

/// Heure, spectre, vent moyen des douze heures d'avant (m/s, à 3,8 m), distance à la côte au vent
/// (m), période de pic (s).
const SEAS: [(&str, [f64; 47], f32, f32, f64); 3] = [
    ("18 octobre 2020, 8 h UTC", SOUTH, 12.8, 117_000.0, 7.14),
    ("1er décembre 2020, 2 h UTC", NORTH, 14.2, 190_000.0, 9.09),
    ("19 novembre 2022, 10 h UTC", WEST, 12.0, 73_000.0, 6.25),
];

#[test]
fn a_real_buoy_agrees() {
    let width = |i: usize| {
        let edge = |a: usize, b: usize| f64::midpoint(BANDS[a], BANDS[b]);
        let low = if i == 0 { BANDS[0] } else { edge(i - 1, i) };
        let high = if i == 46 { BANDS[46] } else { edge(i, i + 1) };
        high - low
    };
    for (when, seen, wind, fetch, peak) in SEAS {
        let real = 4.0 * (0..47).map(|i| seen[i] * width(i)).sum::<f64>().sqrt();
        // L'anémomètre est à 3,8 m ; à 10 m, le vent est plus fort (loi de puissance 0,11).
        let u = wind * (10.0f32 / 3.8).powf(0.11);
        let limits = Limits {
            fetch: Some(fetch),
            duration: Some(12.0 * 3600.0),
        };
        let sea = WindSea::settled(Vec2::new(0.0, -u), limits);
        println!("{when}");
        near(f64::from(sea.train().height), real, 0.2, "bouée réelle");
        near(
            f64::from(sea.train().period),
            peak,
            0.2,
            "période de la bouée",
        );
        let shape = Shape::of_wind(&sea);
        let same = (0..47)
            .map(|i| (shape.at(BANDS[i]) * seen[i]).sqrt() * width(i))
            .sum::<f64>();
        let ours = (0..47).map(|i| shape.at(BANDS[i]) * width(i)).sum::<f64>();
        let alike = same / (ours * real * real / 16.0).sqrt();
        println!("ressemblance des spectres : {alike:.3}");
        assert!(alike > 0.9);
        // La bouée virtuelle, posée sur la surface.
        let spread = Spread::of_wind(&sea);
        let now = |t| SeaNow::new(&spread, sea.wind, t, None);
        near(
            buoy(now, DVec2::new(5.0, 9.0), 60),
            real,
            0.2,
            "bouée virtuelle",
        );
    }
}

#[test]
fn waves_turn_toward_the_beach() {
    // Pente droite : le nombre d'onde le long du bord est gardé (Snell) et l'énergie qui arrive
    // en travers aussi.
    let slope = 0.03;
    let long = 60.0 / slope + 200.0;
    let ground = Ground::new(
        DVec2::new(-f64::from(long), -1200.0),
        12.0,
        [195, 200],
        |p| (-p.x as f32 * slope).min(60.0),
    );
    let started = std::time::Instant::now();
    let coast = Arc::new(CoastPlan::new(ground).unwrap().solve());
    println!(
        "trajets : {:.0} ms sur un fil",
        started.elapsed().as_secs_f64() * 1e3
    );
    let omega = std::f64::consts::TAU / 9.0;
    let toward = Vec2::from_angle(0.6);
    let far = dispersion(omega, 1e4);
    let speed = |d| group_speed(omega, dispersion(omega, d), d);
    for depth in [20.0, 10.0, 5.0, 3.0] {
        let p = DVec2::new(-depth / f64::from(slope), 0.0);
        let bend = coast
            .felt(p)
            .of(se_sea::coast::Slot::of(omega as f32, toward));
        let k = toward * far as f32 + bend.turn;
        let kept = far * f64::from(toward.y);
        let real = dispersion(omega, depth);
        let angle = (kept / real).asin();
        println!(
            "{depth} m : {:.1}° pour {:.1}°",
            k.to_angle().to_degrees(),
            angle.to_degrees()
        );
        assert!((f64::from(k.to_angle()) - angle).abs() < 2f64.to_radians());
        near(f64::from(k.length()), real, 0.02, "nombre d'onde");
        let turned = (0.6f64.cos() / angle.cos()).sqrt();
        let tall = (speed(1e4) / speed(depth)).sqrt() * turned;
        near(f64::from(bend.gain), tall, 0.05, "hauteur");
    }
}

#[test]
fn hundred_boats_read_the_sea() {
    let spread = Spread::of_wind(&settled(15.0));
    let start = std::time::Instant::now();
    let mut sum = 0.0;
    const TICKS: u32 = 50;
    for t in 0..TICKS {
        let sea = SeaNow::new(&spread, Vec2::new(15.0, 0.0), f64::from(t) * 0.05, None);
        for b in 0..100 {
            let patch = sea.around(DVec2::new(f64::from(b) * 37.0, f64::from(b % 7) * 90.0));
            for i in 0..15 {
                sum += patch.height(Vec2::new((i % 3) as f32 * 2.0, (i / 3) as f32 * 3.0));
            }
        }
    }
    let ms = start.elapsed().as_secs_f64() * 1e3 / f64::from(TICKS);
    println!("100 bateaux : {ms:.3} ms par tick ({sum:.1})");
}
