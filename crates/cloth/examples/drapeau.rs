//! Drapeau de 1,5 × 1 m dans le vent du moteur, comparé à la fiche `14_tissu.md`.
//!
//! `cargo run --release -p se_cloth --example drapeau [-- secondes]`

use std::sync::Arc;

use glam::Vec3;
use se_cloth::living::{Breeze, Cut, Fabric, Loom, Piece, Pose, STEP, Shape, sheet};

fn wind(speed: f32, gusts: f32) -> se_wind::WindField {
    let mut world = se_ecs::world::World::new();
    // 87 % du vent à 10 m reste au milieu du drapeau, à 5,1 m du sol.
    world.spawn(se_ecs::Environment {
        wind: [speed / 0.874, 0.0],
        gusts,
        roughness: 0.05,
        ..Default::default()
    });
    se_wind::refresh_field(&mut world);
    world.resource::<se_wind::WindField>().clone()
}

fn main() {
    let args: Vec<f32> = std::env::args()
        .skip(1)
        .filter_map(|a| a.parse().ok())
        .collect();
    let seconds = args.first().copied().unwrap_or(130.0);
    let sway = args.get(1).copied().unwrap_or(0.08);
    let runs: Vec<_> = [(3.0, 2.0), (7.0, 1.3), (14.0, 1.3)]
        .into_iter()
        .map(|(speed, gusts)| std::thread::spawn(move || run(speed, gusts, seconds, sway)))
        .collect();
    for run in runs {
        println!("{}", run.join().unwrap_or_default());
    }
}

fn run(speed: f32, gusts: f32, seconds: f32, sway: f32) -> String {
    let (points, faces) = sheet([1.5, 1.0], [9, 6]);
    let shape = Arc::new(
        Shape::new(
            "drapeau",
            Fabric::named("polyester").unwrap_or_default(),
            &points,
            &faces,
            |_| (Cut::Along(Vec3::X), 1.0),
            2,
            |p| if p.x < 1e-4 { 1.0 } else { 0.0 },
        )
        .unwrap_or_else(|e| panic!("{e}")),
    );
    let place = Vec3::new(0.0, 5.6, 0.0);
    let field = wind(speed, gusts);
    let start: Vec<Vec3> = shape
        .rest
        .iter()
        .map(|p| place + *p + Vec3::Z * 0.03 * p.x * (7.0 * p.x + 5.0 * p.y).sin())
        .collect();
    let level = std::env::var("LEVEL")
        .ok()
        .and_then(|l| l.parse().ok())
        .unwrap_or(2);
    let mut loom = Loom::new(None);
    let mut piece = Piece::new(Arc::clone(&shape), level, start);
    let mut air = Breeze::even(Vec3::ZERO);
    air.corners = [
        place + Vec3::new(0.0, -1.2, -0.6),
        place + Vec3::new(1.5, 0.2, 0.6),
    ];
    air.flutter = 1.5;
    air.sway = sway;
    piece.air = Some(air);
    loom.add(piece);
    // Bout : milieu du bord libre.
    let tip = shape.rest[..loom.pieces[0].x.len()]
        .iter()
        .enumerate()
        .min_by(|a, b| {
            let d = |p: &Vec3| p.distance(Vec3::new(1.5, -0.5, 0.0));
            d(a.1).total_cmp(&d(b.1))
        })
        .map_or(0, |(i, _)| i);
    let clock = std::time::Instant::now();
    let (mut mean, mut frames, mut swing, mut windows) = (Vec3::ZERO, 0, 0.0, 0);
    let (mut lo, mut hi) = (f32::MAX, f32::MIN);
    let (mut stretch, mut felt) = (0.0f32, Vec3::ZERO);
    let (mut high, mut middle, mut energy) = (0.0, 0.0, 0.0);
    let mut rough = Vec3::ZERO;
    for n in 0..(seconds * 60.0) as u32 {
        let time = n as f32 / 60.0;
        let now = field.later(time);
        if let Some(air) = &mut loom.pieces[0].air {
            for k in 0..8 {
                let pick = |b: usize, lo: f32, hi: f32| if k >> b & 1 == 0 { lo } else { hi };
                let [a, b] = air.corners;
                air.wind[k] = now.at(Vec3::new(
                    pick(0, a.x, b.x),
                    pick(1, a.y, b.y),
                    pick(2, a.z, b.z),
                ));
            }
        }
        loom.frame((1.0 / 60.0 / STEP).round() as u32, Pose::default());
        if time < 10.0 {
            continue;
        }
        let at = loom.pieces[0].x[tip] - place;
        let w = now.at(place + Vec3::new(0.75, -0.5, 0.0));
        felt += w;
        rough += w * w;
        mean += at;
        frames += 1;
        (lo, hi) = (lo.min(at.z), hi.max(at.z));
        if frames % 60 == 0 {
            swing += hi - lo;
            windows += 1;
            (lo, hi) = (f32::MAX, f32::MIN);
            let mut all = loom.pieces[0].stretch();
            all.sort_by(f32::total_cmp);
            high += all[all.len() * 99 / 100];
            middle += all[all.len() / 2];
            energy += loom.pieces[0].v.iter().map(|v| v.length()).sum::<f32>()
                / loom.pieces[0].v.len() as f32;
            stretch = stretch.max(loom.pieces[0].stretch().into_iter().fold(0.0, f32::max));
        }
    }
    let mean = mean / frames as f32;
    let felt = felt / frames as f32;
    let rough = (rough / frames as f32 - felt * felt).max(Vec3::ZERO);
    format!(
        "{speed:>4} m/s : hauteur {:.3} m, portée {:.3} m, débattement {:.2} m, allongement {:.1} % au plus, {:.1} % (99 %), {:.1} % (milieu), vitesse {:.1} m/s, vent {:.2} ({:.0} % {:.0} % {:.0} %), {:.1} s de calcul",
        mean.y + 1.0,
        mean.x,
        swing / windows.max(1) as f32,
        (stretch - 1.0) * 100.0,
        (high / windows as f32 - 1.0) * 100.0,
        (middle / windows as f32 - 1.0) * 100.0,
        energy / windows as f32,
        felt.x,
        rough.x.sqrt() / speed * 100.0,
        rough.y.sqrt() / speed * 100.0,
        rough.z.sqrt() / speed * 100.0,
        clock.elapsed().as_secs_f32()
    )
}
