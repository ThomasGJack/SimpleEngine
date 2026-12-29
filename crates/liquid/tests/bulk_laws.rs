//! Écoulement complet : comparé à des lois et à des mesures connues.

#![allow(clippy::unwrap_used)]

use glam::{Vec2, Vec3};
use se_liquid::bulk::{Bulk, Cooling, Liquid, Nozzle, Parcel, Thickness, laws};

fn liquid(density: f32, viscosity: f32, tension: f32) -> Liquid {
    Liquid {
        density,
        thickness: Thickness::Constant(viscosity),
        yield_stress: 0.0,
        tension,
        contact: 0.8,
        kelvin: 293.15,
        cooling: None,
    }
}

fn floor(p: Vec3) -> (f32, Vec3) {
    (p.y, Vec3::ZERO)
}

/// Intérieur d'une boîte ouverte en haut.
fn boxed(p: Vec3, low: Vec3, high: Vec3) -> f32 {
    (p.x - low.x)
        .min(high.x - p.x)
        .min(p.y - low.y)
        .min(p.z - low.z)
        .min(high.z - p.z)
}

/// Une cuve pleine reste immobile et garde son niveau.
#[test]
fn still_water_stays_still() {
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 0.005);
    let high = Vec3::new(0.08, 1.0, 0.08);
    bulk.fill(Vec3::ZERO, Vec3::new(0.08, 0.05, 0.08), |_| true);
    let walls = |p: Vec3| (boxed(p, Vec3::ZERO, high), Vec3::ZERO);
    let start = std::time::Instant::now();
    let steps = bulk.advance(1.0, &walls);
    let top = bulk.parcels.iter().map(|p| p.at.y).fold(0.0, f32::max);
    let mean = bulk.parcels.iter().map(|p| p.at.y).sum::<f32>() / bulk.parcels.len() as f32;
    let pace = bulk
        .parcels
        .iter()
        .map(|p| p.velocity.length())
        .sum::<f32>()
        / bulk.parcels.len() as f32;
    println!(
        "repos : haut {top:.4}, milieu {mean:.4}, vitesse {pace:.4} m/s, {steps} pas en {:?}, {:?}",
        start.elapsed(),
        bulk.effort()
    );
    assert!((mean - 0.025).abs() < 0.002);
    assert!(top < 0.058);
    assert!(pace < 0.03);
}

/// Les fils réservés aux liquides changent le temps de calcul, jamais le liquide.
#[test]
fn threads_of_their_own_do_not_change_the_liquid() {
    let fall = || {
        let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 0.004);
        bulk.fill(Vec3::ZERO, Vec3::new(0.06, 0.08, 0.06), |_| true);
        let high = Vec3::new(0.12, 1.0, 0.06);
        bulk.advance(0.2, &|p: Vec3| (boxed(p, Vec3::ZERO, high), Vec3::ZERO));
        assert!(bulk.parcels.len() > 5_000, "{} points", bulk.parcels.len());
        bulk.skin()
    };
    let shared = fall();
    se_core::set_beside_threads(3);
    let own = std::thread::spawn(move || se_core::par_beside(fall));
    assert!(
        shared == own.join().unwrap(),
        "le liquide dépend des fils qui le calculent"
    );
}

/// Une machine qui ne suit pas allonge les pas : moitié moins de calcul, le même volume, et une
/// vague qui avance presque aussi loin.
#[test]
fn hurried_water_halves_the_steps_and_keeps_its_course() {
    let dam = |hurries: bool| {
        let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 0.01);
        bulk.hurry(hurries);
        bulk.fill(Vec3::ZERO, Vec3::new(0.12, 0.12, 0.06), |_| true);
        let high = Vec3::new(2.0, 1.0, 0.06);
        let mut steps = 0;
        for _ in 0..15 {
            steps += bulk.advance(1.0 / 60.0, &|p: Vec3| {
                (boxed(p, Vec3::ZERO, high), Vec3::ZERO)
            });
        }
        let mut far: Vec<f32> = bulk.parcels.iter().map(|p| p.at.x).collect();
        far.sort_by(f32::total_cmp);
        (steps, bulk.volume(), far[far.len() * 95 / 100])
    };
    let (fine, long) = (dam(false), dam(true));
    println!("{fine:?} {long:?}");
    assert!(long.0 * 2 <= fine.0, "{} pas au lieu de {}", long.0, fine.0);
    assert!((long.1 / fine.1 - 1.0).abs() < 1e-4);
    assert!((long.2 / fine.2 - 1.0).abs() < 0.05);
}

/// Chaque point à moins de `margin` de sa loi.
fn follows(name: &str, margin: f32) {
    let run = laws::run(name).unwrap();
    assert!(!run.points.is_empty());
    for p in &run.points {
        println!(
            "{name} : à {:.2}, mesuré {:.4}, loi {:.4}",
            p.at, p.measured, p.expected
        );
    }
    let worst = run.worst().unwrap();
    assert!(worst.gap() < margin, "{name} : {worst:?}");
}

#[test]
fn a_broken_dam_runs_as_measured() {
    follows("dam", 0.17);
}

#[test]
fn a_thick_film_runs_down_a_slope_at_the_known_pace() {
    follows("slope", 0.25);
}

#[test]
fn a_thick_puddle_spreads_at_the_known_pace() {
    follows("puddle", 0.07);
}

#[test]
fn a_drop_rings_at_the_known_pitch() {
    follows("drop", 0.16);
}

fn nozzle(rate: f32, radius: f32, at: Vec3) -> Nozzle {
    let speed = rate / (std::f32::consts::PI * radius * radius);
    Nozzle {
        at,
        velocity: Vec3::NEG_Y * speed,
        radius,
        open: true,
        ..Nozzle::default()
    }
}

/// Un filet de miel s'enroule tout seul au-dessus de son tas, toujours dans le même sens.
#[test]
fn a_thread_of_honey_coils_by_itself() {
    let mut bulk = Bulk::new(liquid(1420.0, 14.0, 0.08), 0.0015);
    bulk.nozzles
        .push(nozzle(15e-6, 0.005, Vec3::new(0.0, 0.08, 0.0)));
    let (mut turned, mut before, mut wide) = (0.0_f32, Vec2::ZERO, 0.0_f32);
    for i in 0..60 {
        bulk.advance(0.02, &floor);
        let top = bulk
            .parcels
            .iter()
            .filter(|p| p.at.x.hypot(p.at.z) > 0.011)
            .map(|p| p.at.y)
            .fold(0.0, f32::max);
        let near: Vec<Vec3> = bulk
            .parcels
            .iter()
            .map(|p| p.at)
            .filter(|p| (p.y - top - 0.006).abs() < 0.002)
            .collect();
        let mean = near.iter().sum::<Vec3>() / near.len().max(1) as f32;
        let now = Vec2::new(mean.x, mean.z);
        if i > 25 {
            turned += before.angle_to(now);
            wide = wide.max(now.length());
        }
        before = now;
        // Rien ne jaillit du tas : son bord suit le reste.
        let leap = (bulk.parcels.iter())
            .map(|p| p.velocity.y)
            .fold(0.0, f32::max);
        assert!(leap < 0.5, "du miel monte à {leap} m/s");
    }
    let turns = (turned / std::f32::consts::TAU).abs();
    println!(
        "miel : {turns:.1} tours en 0,7 s, boucle de {:.1} mm",
        wide * 1e3
    );
    assert!((bulk.volume() / 18e-6 - 1.0).abs() < 0.01);
    assert!(turns > 2.0, "{turns}");
    assert!((0.0015..0.008).contains(&wide), "{wide}");
}

/// Le filet sort du bec sans à-coups : à une hauteur donnée, son épaisseur ne varie pas.
#[test]
fn a_thread_of_honey_is_smooth() {
    let mut bulk = Bulk::new(liquid(1420.0, 14.0, 0.08), 0.0015);
    bulk.nozzles
        .push(nozzle(15e-6, 0.005, Vec3::new(0.0, 0.08, 0.0)));
    bulk.advance(0.5, &floor);
    let (mut least, mut most) = (f32::MAX, 0.0_f32);
    for _ in 0..40 {
        bulk.advance(1.0 / 60.0, &floor);
        let slice = (bulk.parcels.iter())
            .filter(|p| (0.05..0.056).contains(&p.at.y))
            .count() as f32;
        (least, most) = (least.min(slice), most.max(slice));
    }
    println!("filet : de {least} à {most} particules dans la même tranche");
    assert!(most < 1.25 * least, "{least} à {most}");
}

/// La peau d'un filet qui tombe vite entoure ses particules, là où elles viennent d'arriver.
#[test]
fn the_skin_of_a_fast_thread_follows_it() {
    let mud = Liquid {
        yield_stress: 38.0,
        ..liquid(1601.0, 2.1, 0.07)
    };
    let mut bulk = Bulk::new(mud, 0.0015);
    bulk.nozzles
        .push(nozzle(15e-6, 0.005, Vec3::new(0.0, 0.09, 0.0)));
    bulk.advance(0.6, &floor);
    let skin = bulk.skin();
    let within = |at: Vec3| (0.02..0.08).contains(&at.y);
    // Tranche par tranche, le rayon de la peau et celui des particules, en cellules.
    for n in 0..30 {
        let low = 0.02 + n as f32 * 0.002;
        let near = |at: Vec3| within(at) && (low..low + 0.002).contains(&at.y);
        let far = |at: Vec3| at.x.hypot(at.z) / 0.0015;
        let core = (bulk.parcels.iter().filter(|p| near(p.at)))
            .map(|p| far(p.at))
            .fold(0.0, f32::max);
        let around: Vec<f32> = (skin.points.iter().filter(|p| near(p.at)))
            .map(|p| far(p.at))
            .collect();
        assert!(!around.is_empty(), "filet coupé à {low} m");
        for r in around {
            assert!(
                (r - core).abs() < 1.0,
                "peau à {r}, liquide à {core}, hauteur {low} m"
            );
        }
    }
    let alone = skin.loose.iter().filter(|d| within(d.at)).count();
    assert_eq!(alone, 0, "gouttes isolées dans le filet");
}

/// L'épaisseur lue sous la peau d'une lame d'eau ne saute pas d'un point au suivant : sa couleur en
/// dépend, et un saut y dessine des rayures à la taille des cellules.
#[test]
fn a_falling_sheet_has_an_even_thickness() {
    let cell = 0.0055;
    let lean = Vec3::new(1.0, 0.13, 0.0).normalize();
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), cell);
    let middle = Vec3::new(0.05, 0.6, 0.1);
    let half = 0.006;
    bulk.fill(Vec3::new(-0.05, 0.4, 0.0), Vec3::new(0.15, 0.8, 0.2), |p| {
        (p - middle).dot(lean).abs() < half
    });
    bulk.advance(1.0 / 60.0, &floor);
    let skin = bulk.skin();
    let inside = |at: Vec3| (0.5..0.7).contains(&at.y) && (0.04..0.16).contains(&at.z);
    let thick: Vec<f32> = (skin.points.iter())
        .filter(|p| inside(p.at))
        .map(|p| p.thick)
        .collect();
    let mean = thick.iter().sum::<f32>() / thick.len() as f32;
    let spread =
        (thick.iter().map(|t| (t - mean).powi(2)).sum::<f32>() / thick.len() as f32).sqrt();
    println!(
        "lame : {:.2} mm en moyenne, écart type {:.2} mm",
        mean * 1e3,
        spread * 1e3
    );
    assert!((mean - 2.0 * half).abs() < 0.5 * cell, "{mean}");
    assert!(spread < 0.1 * cell, "{spread}");
}

/// Une lame amincie par sa chute, plus mince qu'une cellule, reste d'un seul tenant et tournée vers
/// l'air, vue d'en face un peu de haut.
#[test]
fn a_thin_falling_sheet_has_no_hole() {
    // À son ouverture, puis allégée au plus par une machine qui ne suit pas.
    assert_eq!([(1.5, false), (1.2, true)].map(holes_in_a_sheet), [0; 2]);
}

/// Trous d'une lame de `across` cellules d'épaisseur, pour 900 regards.
fn holes_in_a_sheet((across, hurries): (f32, bool)) -> usize {
    let radius = 0.0106;
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 2.0 * radius / across);
    bulk.hurry(hurries);
    let out = Vec3::new(0.75, 0.0, 0.0);
    bulk.nozzles.push(Nozzle {
        half: Vec3::new(0.0, 0.0, 0.12),
        velocity: out,
        ..nozzle(0.0, radius, Vec3::new(radius, 0.5 + radius, 0.0))
    });
    let walls = |p: Vec3| (p.x.max(p.y - 0.5).min(p.y), Vec3::ZERO);
    for _ in 0..60 {
        bulk.advance(1.0 / 60.0, &walls);
    }
    let skin = bulk.skin();
    let eye = Vec3::new(0.85, 0.53, 0.0).normalize();
    let up = Vec3::Z.cross(eye);
    let mut holes = 0;
    for k in 0..900 {
        let (row, column) = (k / 30, k % 30);
        let fall = 0.05 + 0.011 * row as f32;
        let at = Vec3::new(
            out.x * (2.0 * fall / 9.81_f32).sqrt(),
            0.52 - fall,
            (column as f32 / 29.0 - 0.5) * 0.16,
        );
        let seen = skin.triangles.as_chunks::<3>().0.iter().any(|t| {
            let p = t.map(|n| skin.points[n as usize]);
            let [a, b, c] = p.map(|p| Vec2::new((p.at - at).z, (p.at - at).dot(up)));
            let parts = [b.perp_dot(c), c.perp_dot(a), a.perp_dot(b)];
            let whole: f32 = parts.iter().sum();
            let near = (p[0].at - at).length() < 0.06;
            near && parts.iter().all(|w| w * whole > 0.0)
                && (0..3)
                    .map(|n| p[n].normal * parts[n] / whole)
                    .sum::<Vec3>()
                    .dot(eye)
                    > 0.0
        });
        holes += usize::from(!seen);
    }
    println!("lame de {across} cellules : {holes} trous pour 900 regards");
    holes
}

/// Quand le bord d'une chute change, seules les parois qu'il touche sont relevées : le résultat est
/// celui de tout relever, à la particule près.
#[test]
fn a_moving_lip_reads_only_the_walls_it_touches() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let radius = 0.0106;
    let fall = |everything: bool| {
        let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 2.0 * radius / 1.5);
        let read = AtomicUsize::new(0);
        let walls = |p: Vec3| {
            read.fetch_add(1, Ordering::Relaxed);
            (p.x.max(p.y - 0.5).min(p.y), Vec3::ZERO)
        };
        for n in 0..36 {
            // Le ruisseau grossit, sa lame accélère et s'épaissit.
            let more = n as f32 / 36.0;
            bulk.nozzles = vec![Nozzle {
                half: Vec3::new(0.0, 0.0, 0.05),
                velocity: Vec3::new(0.5 + 0.3 * more, 0.0, 0.0),
                ..nozzle(
                    0.0,
                    radius * (0.8 + 0.2 * more),
                    Vec3::new(radius, 0.5 + radius, 0.0),
                )
            }];
            if everything {
                bulk.walls_changed();
            }
            bulk.advance(1.0 / 60.0, &walls);
        }
        (bulk.parcels, read.into_inner())
    };
    let ((near, few), (all, many)) = (fall(false), fall(true));
    println!("parois lues : {few} au lieu de {many}");
    assert!(near == all, "le mouvement a changé");
    assert!(3 * few < many);
}

/// Aucune goutte ne va plus vite que sa chute : posée sur la flaque, elle en prend la vitesse.
#[test]
fn nothing_outruns_its_fall() {
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 0.0024);
    bulk.nozzles
        .push(nozzle(15e-6, 0.005, Vec3::new(0.0, 0.09, 0.0)));
    let tray = |p: Vec3| {
        let sides = 0.039 - p.x.abs().max(p.z.abs());
        (p.y.min(sides), Vec3::ZERO)
    };
    // v² = v0² + 2 g h, soit 1,34 m/s ; un creux de la flaque ajoute un peu de hauteur.
    let mut steps = 0;
    for _ in 0..90 {
        steps += bulk.advance(1.0 / 60.0, &tray);
        let fastest = (bulk.parcels.iter())
            .map(|p| p.velocity.length())
            .fold(0.0, f32::max);
        assert!(fastest < 2.5, "{fastest} m/s");
    }
    assert!(steps < 90 * 4, "{steps} pas pour 90 images");
}

/// De l'eau ne traverse pas une paroi de 2 mm, plus mince ou plus épaisse que les cellules.
#[test]
fn water_stays_in_a_thin_walled_tray() {
    for cell in [0.0015_f32, 0.0024] {
        let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), cell);
        let low = Vec3::new(-0.039, 0.0, -0.039);
        bulk.fill(low, Vec3::new(0.039, 0.009, 0.039), |_| true);
        // Une paroi plus mince qu'une cellule compte pour une cellule (`NearSolid::gap`).
        let pad = (0.5 * cell - 0.001).max(0.0);
        let slab = |a: f32, y: f32, z: f32| {
            let q = Vec3::new(a.abs() - 0.001, (y - 0.02).abs() - 0.02, z.abs() - 0.04);
            q.max(Vec3::ZERO).length() + q.max_element().min(0.0) - pad
        };
        bulk.advance(0.4, &|p: Vec3| {
            let sides = [
                slab(p.x - 0.04, p.y, p.z),
                slab(p.x + 0.04, p.y, p.z),
                slab(p.z - 0.04, p.y, p.x),
                slab(p.z + 0.04, p.y, p.x),
            ];
            (sides.into_iter().fold(p.y, f32::min), Vec3::ZERO)
        });
        let out = (bulk.parcels.iter())
            .filter(|p| p.at.x.abs().max(p.at.z.abs()) > 0.041)
            .count();
        assert_eq!(out, 0, "cellules de {cell} m");
    }
}

/// Une boue s'arrête sur une pente quand son poids ne vainc plus son seuil : h = τ / ρ g sin θ.
#[test]
fn mud_stops_on_a_slope() {
    let angle = 15.0_f32.to_radians();
    let down = Vec3::new(angle.cos(), -angle.sin(), 0.0);
    let up = Vec3::new(angle.sin(), angle.cos(), 0.0);
    let walls = |p: Vec3| (p.dot(up), Vec3::ZERO);
    let limit = 38.0 / (1601.0 * 9.81 * angle.sin());
    let slide = |h: f32| {
        let mud = Liquid {
            yield_stress: 38.0,
            ..liquid(1601.0, 2.1, 0.0)
        };
        let mut bulk = Bulk::new(mud, h / 5.0);
        let half = 5.0 * h;
        bulk.fill(Vec3::splat(-1.3 * half), Vec3::splat(1.3 * half), |p| {
            (0.0..h).contains(&p.dot(up)) && p.dot(down).abs() < half && p.z.abs() < half
        });
        bulk.advance(0.5, &walls);
        let place = |b: &Bulk| {
            b.parcels.iter().map(|p| p.at.dot(down)).sum::<f32>() / b.parcels.len() as f32
        };
        let from = place(&bulk);
        bulk.advance(0.5, &walls);
        (place(&bulk) - from) / 0.5
    };
    let (thin, thick) = (slide(0.5 * limit), slide(2.0 * limit));
    println!("boue : limite {limit:.4} m, mince {thin:.5} m/s, épaisse {thick:.5} m/s");
    assert!(thin.abs() < 0.0005);
    assert!(thick > 10.0 * thin.abs());
}

/// Une lave refroidit par sa surface et finit par se figer.
#[test]
fn lava_cools_and_stiffens() {
    let lava = Liquid {
        kelvin: 1473.0,
        thickness: Thickness::Vogel {
            a: -4.55,
            b: 5976.0,
            c: 561.0,
        },
        cooling: Some(Cooling {
            heat: 1225.0,
            emissivity: 0.95,
            air: 30.0,
        }),
        ..liquid(2600.0, 0.0, 0.36)
    };
    println!(
        "lave : {:.0} Pa.s à 1 200 °C, {:.0} à 1 000 °C",
        lava.thickness.at(1473.0),
        lava.thickness.at(1273.0)
    );
    let mut bulk = Bulk::new(lava, 0.004);
    bulk.fill(
        Vec3::new(-0.03, 0.0, -0.03),
        Vec3::new(0.03, 0.03, 0.03),
        |p| p.x.hypot(p.z) < 0.03,
    );
    let edge = |b: &Bulk| {
        b.parcels
            .iter()
            .map(|p| p.at.x.hypot(p.at.z))
            .fold(0.0, f32::max)
    };
    bulk.advance(2.0, &floor);
    let early = edge(&bulk);
    let coldest = bulk
        .parcels
        .iter()
        .map(|p| p.kelvin)
        .fold(f32::MAX, f32::min);
    let hottest = bulk.parcels.iter().map(|p| p.kelvin).fold(0.0, f32::max);
    println!("lave : rayon {early:.4}, de {coldest:.0} à {hottest:.0} K");
    assert!(coldest < 1445.0);
    assert!(hottest > 1460.0);
}

/// Une lave de 100 Pa.s se verse sans que sa tension de surface en fasse sauter des éclats.
#[test]
fn lava_pours_without_throwing_drops() {
    let mut bulk = Bulk::new(liquid(2600.0, 100.0, 0.36), 0.0015);
    bulk.nozzles
        .push(nozzle(15e-6, 0.005, Vec3::new(0.0, 0.08, 0.0)));
    for _ in 0..80 {
        bulk.advance(1.0 / 120.0, &floor);
        let leap = (bulk.parcels.iter())
            .map(|p| p.velocity.y)
            .fold(0.0, f32::max);
        assert!(leap < 0.1, "de la lave monte à {leap} m/s");
    }
}

/// La peau est fermée, tournée vers l'air, et enferme le volume du liquide.
#[test]
fn the_skin_holds_the_liquid() {
    let volume = |bulk: &Bulk| {
        let skin = bulk.skin();
        let six: f32 = (skin.triangles.as_chunks::<3>().0.iter())
            .map(|t| {
                let [a, b, c] = t.map(|i| skin.points[i as usize].at);
                a.dot(b.cross(c))
            })
            .sum();
        (six / 6.0, skin.loose.len())
    };
    for (name, size) in [
        ("boule", Vec3::splat(0.03)),
        ("film", Vec3::new(0.06, 0.004, 0.06)),
        ("filet", Vec3::new(0.005, 0.06, 0.005)),
    ] {
        let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.0), 0.002);
        bulk.gravity = Vec3::ZERO;
        bulk.fill(Vec3::ZERO, size, |p| {
            name == "film"
                || ((p - size / 2.0) / size)
                    .with_y(if name == "boule" {
                        (p.y - size.y / 2.0) / size.y
                    } else {
                        0.0
                    })
                    .length()
                    < 0.5
        });
        bulk.advance(1e-4, &|_| (1.0, Vec3::ZERO));
        let (held, loose) = volume(&bulk);
        println!(
            "{name} : {:.3} du volume, {loose} gouttes seules",
            held / bulk.volume()
        );
        assert!(
            (if name == "filet" { 0.6 } else { 0.9 }..1.1).contains(&(held / bulk.volume())),
            "{name}"
        );
        assert_eq!(loose, 0);
    }
}

/// La chaleur fluidifie comme mesuré : miel (Kamboj et al., 2020), huile (Macedo et al., 2013),
/// eau (IAPWS).
#[test]
fn heat_thins_liquids_as_measured() {
    let library = se_matter::Library::builtin().expect("bibliothèque");
    for (name, from, to, ratio) in [
        ("honey", 20.0, 30.0, 13.9 / 4.2),
        ("honey", 10.0, 20.0, 57.0 / 13.9),
        ("sunflower_oil", 24.0, 40.0, 66.0 / 38.0),
        ("water", 20.0, 40.0, 1.0016 / 0.6527),
    ] {
        let fluid = library.fluid(name).expect("fluide");
        let at = |celsius: f64| fluid.viscosity_at(celsius + 273.15);
        let found = at(from) / at(to);
        println!("{name}, de {from} à {to} °C : {found:.2} fois plus fluide, mesuré {ratio:.2}");
        assert!(
            (found / ratio - 1.0).abs() < 0.15,
            "{name} : {found} au lieu de {ratio}"
        );
    }
}

/// Volume, centre et vitesse moyenne.
fn look(b: &Bulk) -> (f32, Vec3, Vec3) {
    let count: f32 = b.parcels.iter().map(|p| p.weight).sum();
    let mean =
        |f: fn(&Parcel) -> Vec3| b.parcels.iter().map(|p| f(p) * p.weight).sum::<Vec3>() / count;
    (b.volume(), mean(|p| p.at), mean(|p| p.velocity))
}

/// De gros grains au cœur d'une cuve : même volume, même mouvement et même niveau que tout au plus fin.
#[test]
fn a_coarse_core_flows_like_a_fine_one() {
    let high = Vec3::new(0.2, 1.0, 0.1);
    let walls = |p: Vec3| (boxed(p, Vec3::ZERO, high), Vec3::ZERO);
    for (name, density, viscosity) in [("eau", 998.0, 1e-3), ("miel", 1420.0, 10.0)] {
        let mut eased = Bulk::new(liquid(density, viscosity, 0.07), 0.005);
        eased.fill(Vec3::ZERO, Vec3::new(0.1, 0.12, 0.1), |_| true);
        let mut fine = eased.clone();
        fine.ease_core(false);
        let volume = fine.volume();
        for n in 1..=6 {
            eased.advance(0.1, &walls);
            fine.advance(0.1, &walls);
            let (a, b) = (look(&eased), look(&fine));
            println!(
                "{name} à {:.1} s : centre {:.4} et {:.4} m, vitesse {:.3} et {:.3} m/s, {} et {} particules",
                n as f32 * 0.1,
                a.1,
                b.1,
                a.2,
                b.2,
                eased.parcels.len(),
                fine.parcels.len()
            );
            assert!((a.0 / volume - 1.0).abs() < 1e-5);
            // À 3 % de la cuve et de la hauteur d'eau.
            let far = (a.1 - b.1).abs();
            assert!(far.x < 0.03 * 0.2, "{name} : {} et {}", a.1, b.1);
            assert!(far.y < 0.03 * 0.06, "{name} : {} et {}", a.1, b.1);
        }
        assert!(eased.parcels.len() < fine.parcels.len());
    }
}

/// Changer de finesse garde le volume, l'élan, le centre et le niveau du liquide.
#[test]
fn a_change_of_detail_keeps_what_matters() {
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 0.004);
    let walls = |p: Vec3| {
        let high = Vec3::new(0.08, 1.0, 0.08);
        (boxed(p, Vec3::ZERO, high), Vec3::ZERO)
    };
    bulk.fill(Vec3::ZERO, Vec3::new(0.04, 0.06, 0.08), |_| true);
    bulk.advance(0.1, &walls);
    let before = look(&bulk);
    let mut same = bulk.clone();
    for change in [Bulk::coarsen, Bulk::refine, Bulk::refine, Bulk::coarsen] {
        change(&mut bulk);
        let after = look(&bulk);
        assert!(
            (after.0 / before.0 - 1.0).abs() < 1e-4,
            "volume {} puis {}",
            before.0,
            after.0
        );
        assert!(
            after.1.distance(before.1) < 1e-4,
            "centre {} puis {}",
            before.1,
            after.1
        );
        assert!(
            after.2.distance(before.2) < 2e-3,
            "élan {} puis {}",
            before.2,
            after.2
        );
    }
    // La suite est celle du même liquide laissé tranquille.
    bulk.advance(1.5, &walls);
    same.advance(1.5, &walls);
    let (mean, own) = (look(&bulk).1.y, look(&same).1.y);
    println!("niveau moyen {mean:.4}, sans changement {own:.4}");
    assert!((mean / own - 1.0).abs() < 0.03);
}
