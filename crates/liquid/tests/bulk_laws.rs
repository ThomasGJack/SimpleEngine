//! Écoulement complet : comparé à des lois et à des mesures connues.

use glam::Vec3;
use se_liquid::bulk::{Bulk, Liquid, Nozzle, Thickness};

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
    for t in [0.5_f32, 1.0, 2.0, 4.0] {
        bulk.advance(t - now, &floor);
        now = t;
        let mut far: Vec<f32> = bulk.parcels.iter().map(|p| p.at.x.hypot(p.at.z)).collect();
        far.sort_by(f32::total_cmp);
        let seen = far[far.len() * 998 / 1000];
        let law = 0.894
            * (9.81 * volume.powi(3) / (3.0 * viscosity / 1420.0)).powf(0.125)
            * t.powf(0.125);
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
    println!(
        "goutte : période {period:.4} s, {shape:.3?} {:?}",
        bulk.effort()
    );
}

/// Miel versé : le filet s'amincit, touche, s'entasse et s'enroule.
#[test]
fn honey_coils() {
    let mut bulk = Bulk::new(liquid(1420.0, 14.0, 0.08), 0.002);
    let (q, r) = (45e-6, 0.005_f32);
    let v = q / (std::f32::consts::PI * r * r);
    bulk.nozzles.push(Nozzle {
        at: Vec3::new(0.0, 0.16, 0.0),
        velocity: Vec3::NEG_Y * v,
        radius: r,
        open: true,
    });
    let start = std::time::Instant::now();
    for i in 0..24 {
        let steps = bulk.advance(0.05, &floor);
        // Où passe le filet, un centimètre au-dessus du tas.
        let top = bulk
            .parcels
            .iter()
            .filter(|p| p.at.x.hypot(p.at.z) > 0.008)
            .map(|p| p.at.y)
            .fold(0.0, f32::max);
        let near: Vec<_> = bulk
            .parcels
            .iter()
            .filter(|p| (p.at.y - top - 0.01).abs() < 0.002)
            .collect();
        let mean = near.iter().map(|p| p.at).sum::<Vec3>() / near.len().max(1) as f32;
        let wide = bulk
            .parcels
            .iter()
            .filter(|p| p.at.y < 0.01)
            .map(|p| p.at.x.hypot(p.at.z))
            .fold(0.0, f32::max);
        println!(
            "miel {:.2} s : tas {top:.4}, rayon {wide:.4}, filet ({:.4}, {:.4}) {} pas {steps}, volume {:.2} {:?}",
            0.05 * (i + 1) as f32,
            mean.x,
            mean.z,
            near.len(),
            bulk.volume() / (q * 0.05 * (i + 1) as f32),
            bulk.effort()
        );
    }
    println!("{:?}", start.elapsed());
}
