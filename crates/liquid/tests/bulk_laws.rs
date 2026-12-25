//! Écoulement complet : comparé à des lois et à des mesures connues.

use glam::{Vec2, Vec3};
use se_liquid::bulk::{Bulk, Cooling, Liquid, Nozzle, Parcel, Thickness};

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

/// Rupture d'un barrage deux fois plus haut que large : avance du front mesurée par Martin et Moyce (1952).
#[test]
fn a_broken_dam_runs_as_measured() {
    let a = 0.05715;
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), a / 14.0);
    bulk.fill(Vec3::ZERO, Vec3::new(a, 2.0 * a, 0.04), |_| true);
    let high = Vec3::new(1.0, 1.0, 0.04);
    let walls = |p: Vec3| (boxed(p, Vec3::ZERO, high), Vec3::ZERO);
    let unit = (a / (2.0 * 9.81)).sqrt();
    // Temps et front, en grandeurs sans dimension.
    let known = [
        (0.84, 1.22),
        (1.19, 1.44),
        (1.43, 1.67),
        (1.63, 1.89),
        (1.83, 2.11),
        (2.20, 2.56),
        (2.51, 3.0),
        (2.83, 3.44),
        (3.17, 3.89),
    ];
    let mut now = 0.0;
    for (t, front) in known {
        bulk.advance((t - now) * unit, &walls);
        now = t;
        let mut far: Vec<f32> = bulk.parcels.iter().map(|p| p.at.x).collect();
        far.sort_by(f32::total_cmp);
        let seen = far[far.len() * 995 / 1000] / a;
        // Le liquide mesuré part en retard : sa porte met du temps à s'ouvrir.
        assert!((seen / front - 1.0).abs() < 0.17, "{seen} pour {front}");
        println!("barrage : t {t:.2}, front {seen:.2}, mesuré {front:.2}");
    }
    println!("{:?}", bulk.effort());
}

/// Une nappe visqueuse sur une pente coule à la vitesse de Nusselt : ρ g sin θ h² / 2η.
#[test]
fn a_thick_film_runs_down_a_slope_at_the_known_pace() {
    let angle = 25.0_f32.to_radians();
    let (h, viscosity) = (0.012, 10.0);
    let mut bulk = Bulk::new(liquid(1420.0, viscosity, 0.0), 0.002);
    let down = Vec3::new(angle.cos(), -angle.sin(), 0.0);
    let up = Vec3::new(angle.sin(), angle.cos(), 0.0);
    // Très longue : le milieu ne voit pas les bords.
    bulk.fill(
        Vec3::new(-0.07, -0.05, 0.0),
        Vec3::new(0.07, 0.05, 0.08),
        |p| (0.0..h).contains(&p.dot(up)) && p.dot(down).abs() < 0.06,
    );
    let walls = |p: Vec3| {
        // Côtés glissants impossibles : la nappe est large, on regarde son milieu.
        (p.dot(up), Vec3::ZERO)
    };
    let low = bulk.parcels.len();
    bulk.advance(0.1, &walls);
    let mut layers = [(0.0_f32, 0); 6];
    for p in &bulk.parcels {
        if p.at.dot(down).abs() < 0.015 && (0.035..0.045).contains(&p.at.z) {
            let y = p.at.dot(up) / h;
            let n = (y * 6.0) as usize;
            if n < 6 {
                layers[n].0 += p.velocity.dot(down);
                layers[n].1 += 1;
            }
        }
    }
    let top = 1420.0 * 9.81 * angle.sin() * h * h / (2.0 * viscosity);
    for (n, (sum, count)) in layers.iter().enumerate() {
        let y = (n as f32 + 0.5) / 6.0;
        let (seen, law) = (sum / *count as f32, top * (2.0 * y - y * y));
        assert!(
            y < 0.2 || (seen / law - 1.0).abs() < 0.25,
            "{seen} pour {law}"
        );
        println!(
            "pente : hauteur {y:.2}, vitesse {:.4}, loi {:.4}",
            sum / *count as f32,
            top * (2.0 * y - y * y)
        );
    }
    println!("{low} {:?}", bulk.effort());
}

/// Une flaque visqueuse s'étale comme t^(1/8) (Huppert, 1982).
#[test]
fn a_thick_puddle_spreads_at_the_known_pace() {
    let viscosity = 10.0;
    let mut bulk = Bulk::new(liquid(1420.0, viscosity, 0.0), 0.0025);
    let (r, h) = (0.03, 0.03);
    bulk.fill(Vec3::new(-r, 0.0, -r), Vec3::new(r, h, r), |p| {
        p.x.hypot(p.z) < r
    });
    let volume = bulk.volume();
    let mut now = 0.0;
    for t in [0.5_f32, 1.0, 2.0] {
        bulk.advance(t - now, &floor);
        now = t;
        let mut far: Vec<f32> = bulk.parcels.iter().map(|p| p.at.x.hypot(p.at.z)).collect();
        far.sort_by(f32::total_cmp);
        let seen = far[far.len() * 998 / 1000];
        let law = 0.894
            * (9.81 * volume.powi(3) / (3.0 * viscosity / 1420.0)).powf(0.125)
            * t.powf(0.125);
        assert!((seen / law - 1.0).abs() < 0.07, "{seen} pour {law}");
        println!(
            "flaque : {t} s, rayon {seen:.4}, loi {law:.4}, {:?}",
            bulk.effort()
        );
    }
}

/// Une goutte étirée oscille à la fréquence de Rayleigh.
#[test]
fn a_drop_rings_at_the_known_pitch() {
    let r = 0.01_f32;
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 0.00125);
    bulk.gravity = Vec3::ZERO;
    let stretch = Vec3::new(1.0 / 1.1_f32.sqrt(), 1.1, 1.0 / 1.1_f32.sqrt());
    bulk.fill(Vec3::splat(-1.3 * r), Vec3::splat(1.3 * r), |p| {
        (p / stretch).length() < r
    });
    let walls = |_: Vec3| (1.0, Vec3::ZERO);
    let period = std::f32::consts::TAU / (8.0 * 0.072 / (998.0 * r.powi(3))).sqrt();
    let mut shape = Vec::new();
    for _ in 0..60 {
        bulk.advance(period / 40.0, &walls);
        let (mut tall, mut wide) = (0.0, 0.0);
        for p in &bulk.parcels {
            tall += p.at.y * p.at.y;
            wide += (p.at.x * p.at.x + p.at.z * p.at.z) / 2.0;
        }
        shape.push((tall / wide).sqrt());
    }
    // Le creux est à une demi-période : quarante relevés par période.
    let low = (0..40)
        .min_by(|a, b| shape[*a].total_cmp(&shape[*b]))
        .unwrap();
    assert!((19..=22).contains(&low), "{low}");
    println!(
        "goutte : période {period:.4} s, {shape:.3?} {:?}",
        bulk.effort()
    );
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
