use glam::Vec3;
use se_liquid::bulk::{Bulk, Liquid, Nozzle, Thickness};
#[test]
fn essai() {
    let v = |n: &str, d: f32| {
        std::env::var(n)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(d)
    };
    let mut l = Liquid {
        density: 1420.0,
        thickness: Thickness::Constant(v("ETA", 14.0)),
        yield_stress: 0.0,
        tension: v("TEN", 0.08),
        contact: 0.8,
        kelvin: 293.15,
        cooling: None,
    };
    l.density = v("RHO", 1420.0);
    let mut bulk = Bulk::new(l, v("DX", 0.002));
    let (q, r) = (v("Q", 45e-6), v("R", 0.005));
    bulk.nozzles.push(Nozzle {
        at: Vec3::new(0.0, v("H", 0.16), 0.0),
        velocity: Vec3::NEG_Y * q / (std::f32::consts::PI * r * r),
        radius: r,
        open: true,
    });
    let start = std::time::Instant::now();
    let mut steps = 0;
    let mut path = String::new();
    let mut last = String::new();
    for i in 0..(v("T", 1.0) / 0.02) as u32 {
        steps += bulk.advance(0.02, &|p: Vec3| {
            (
                p.y.min(0.055 - p.x.abs()).min(0.055 - p.z.abs()),
                Vec3::ZERO,
            )
        });
        let top = bulk
            .parcels
            .iter()
            .filter(|p| p.at.x.hypot(p.at.z) > 2.2 * r)
            .map(|p| p.at.y)
            .fold(0.0, f32::max);
        let near: Vec<_> = bulk
            .parcels
            .iter()
            .filter(|p| (p.at.y - top - 0.006).abs() < 0.002)
            .collect();
        let m = near.iter().map(|p| p.at).sum::<Vec3>() / near.len().max(1) as f32 * 1000.0;
        path += &format!("({:.1},{:.1}) ", m.x, m.z);
        let t0 = std::time::Instant::now();
        let skin = bulk.skin();
        last = format!(
            "{i} tas {top:.4} {:?} parcels {} skin {:?} pts {} loose {}",
            bulk.effort(),
            bulk.parcels.len(),
            t0.elapsed(),
            skin.points.len(),
            skin.loose.len()
        );
    }
    println!("{:?} {steps} pas {last}", start.elapsed());
    if std::env::var("P").is_ok() {
        println!("{path}");
    }
}
