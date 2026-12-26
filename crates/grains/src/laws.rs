//! Sable, neige et boue face à des lois et à des mesures connues.
//!
//! Lancé par les essais (`tests/laws.rs`) et par `examples/essais_grains.rs`.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use crate::{Grain, Heap, Matter, Nature, Shape, Solid};

/// Essais de ce module, dans l'ordre de [`run`].
pub const LAWS: [&str; 7] = [
    "friction",
    "column",
    "heap",
    "standing",
    "packing",
    "mud",
    "thick_mud",
];

/// Un point mesuré face à sa loi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LawPoint {
    /// Ce qui est mesuré, avec son unité.
    pub what: &'static str,
    /// Mesure.
    pub measured: f32,
    /// Loi ou mesure publiée.
    pub expected: f32,
    /// Écart accepté, dans la même unité.
    pub tolerance: f32,
}

impl LawPoint {
    /// Vrai si la mesure est assez près de la loi.
    #[must_use]
    pub fn holds(&self) -> bool {
        (self.measured - self.expected).abs() <= self.tolerance
    }
}

/// Lance l'essai `name` de [`LAWS`] ; `None` s'il n'existe pas.
#[must_use]
pub fn run(name: &str) -> Option<Vec<LawPoint>> {
    match name {
        "friction" => Some(friction()),
        "column" => Some(column()),
        "heap" => Some(poured_heap()),
        "standing" => Some(standing()),
        "packing" => Some(packing()),
        "mud" => Some(mud()),
        "thick_mud" => Some(thick_mud()),
        _ => None,
    }
}

fn floor(p: Vec3) -> f32 {
    p.y
}

/// Valeur de rang `part` (0 à 1).
fn rank(mut values: Vec<f32>, part: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    let place = (values.len() as f32 * part) as usize;
    values.get(place).copied().unwrap_or(f32::NAN)
}

fn mean(values: impl Iterator<Item = f32>) -> f32 {
    let (sum, count) = values.fold((0.0, 0.0), |(s, n), v| (s + v, n + 1.0));
    sum / count
}

/// Pesanteur vue d'un fond penché de `degrees`.
fn tilted(degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    9.81 * Vec3::new(sin, -cos, 0.0)
}

/// Deux parois sans frottement, en travers de Z.
fn sides(wide: f32) -> [Solid; 2] {
    [-1.0, wide + 1.0].map(|z| Solid {
        friction: 0.0,
        ..Solid::new(Shape::Block(Vec3::new(9.0, 9.0, 1.0), 0.0), Vec3::Z * z)
    })
}

/// Couche sans fin d'épaisseur `deep`, et ses parois.
fn layer(matter: Matter, cell: f32, deep: f32) -> (Heap, [Solid; 2]) {
    let mut heap = Heap::new(matter, cell);
    heap.repeat(3);
    heap.ground_friction = None;
    let wide = 4.0 * cell;
    heap.fill(Vec3::ZERO, Vec3::new(12.0 * cell, deep, wide), |_| true);
    (heap, sides(wide))
}

/// Cylindre de 20 cm de haut et de large, posé sur le sol.
fn cylinder(matter: Matter, cell: f32) -> Heap {
    let mut heap = Heap::new(matter, cell);
    heap.fill(Vec3::new(-0.1, 0.0, -0.1), Vec3::new(0.1, 0.2, 0.1), |p| {
        p.x.hypot(p.z) < 0.1
    });
    heap
}

fn spread(heap: &Heap, part: f32) -> f32 {
    rank(
        heap.grains.iter().map(|g| g.at.x.hypot(g.at.z)).collect(),
        part,
    )
}

fn height(heap: &Heap, within: f32) -> f32 {
    let middle = |g: &&Grain| g.at.x.hypot(g.at.z) < within;
    rank(
        heap.grains.iter().filter(middle).map(|g| g.at.y).collect(),
        0.98,
    )
}

/// Couche de sable lancée sur une pente : le frottement se lit sur ce qu'elle gagne ou perd de
/// vitesse. Plus raide que l'angle du sable, elle accélère ; moins raide, elle s'arrête.
#[must_use]
pub fn friction() -> Vec<LawPoint> {
    let on = |degrees: f32| {
        let (mut heap, mut sides) = layer(Matter::sand(), 0.01, 0.08);
        for k in 1..=30 {
            heap.gravity = tilted(degrees * (k as f32 / 25.0).min(1.0));
            heap.advance(0.01, &floor, &mut sides);
        }
        for g in &mut heap.grains {
            g.velocity.x += 0.3;
        }
        heap.advance(0.2, &floor, &mut sides);
        let speed = |heap: &Heap| mean(heap.grains.iter().map(|g| g.velocity.x));
        let before = speed(&heap);
        heap.advance(0.3, &floor, &mut sides);
        let gain = (speed(&heap) - before) / 0.3;
        let slope = degrees.to_radians();
        (slope.tan() - gain / (9.81 * slope.cos()))
            .atan()
            .to_degrees()
    };
    [("angle à 33,5° (°)", 33.5), ("angle à 34,5° (°)", 34.5)]
        .map(|(what, degrees)| LawPoint {
            what,
            measured: on(degrees),
            expected: 34.0,
            tolerance: 0.5,
        })
        .to_vec()
}

/// Colonne de sable lâchée d'un coup : étalement et hauteur mesurés par Lube et al. (2004) et
/// Lajeunesse et al. (2004).
#[must_use]
pub fn column() -> Vec<LawPoint> {
    let mut heap = cylinder(Matter::sand(), 0.0125);
    heap.advance(0.9, &floor, &mut []);
    vec![
        LawPoint {
            what: "rayon (m)",
            measured: spread(&heap, 0.995),
            expected: 0.293,
            tolerance: 0.044,
        },
        LawPoint {
            what: "hauteur (m)",
            measured: height(&heap, 0.025),
            expected: 0.085,
            tolerance: 0.021,
        },
    ]
}

/// Sable versé doucement au sommet de son tas : la pente où il s'arrête.
#[must_use]
pub fn poured_heap() -> Vec<LawPoint> {
    let cell = 0.015;
    let mut heap = Heap::new(Matter::sand(), cell);
    heap.ground_friction = None;
    let (spout, fall, dt) = (3.5 * cell, 0.15, 0.01);
    let (mut owed, mut count) = (0.0, 0);
    for _ in 0..500 {
        let below = |g: &&Grain| g.at.x.hypot(g.at.z) < 0.7 * spout && g.strain.swell < 0.0;
        let top = rank(
            heap.grains.iter().filter(below).map(|g| g.at.y).collect(),
            0.9,
        );
        let from = if top.is_nan() { 0.015 } else { top + 0.015 };
        owed += PI * spout * spout * fall * dt / heap.grain_volume();
        while owed > 1.0 {
            owed -= 1.0;
            count += 1;
            let draw = |ratio: f64| (f64::from(count) * ratio).fract() as f32;
            let (sin, cos) = (draw(0.618_034) * TAU).sin_cos();
            let far = spout * draw(0.754_877_67).sqrt();
            heap.grains.push(Grain {
                at: Vec3::new(far * cos, from + draw(0.569_840_3) * fall * dt, far * sin),
                velocity: Vec3::NEG_Y * fall,
                ..Grain::default()
            });
        }
        heap.advance(dt, &floor, &mut []);
    }
    heap.advance(1.0, &floor, &mut []);
    vec![LawPoint {
        what: "angle du tas (°)",
        measured: slope(&heap),
        expected: 34.0,
        tolerance: 2.0,
    }]
}

/// Pente des flancs d'un tas centré sur l'axe Y (°), entre un cinquième et trois quarts de sa
/// hauteur.
#[must_use]
pub fn slope(heap: &Heap) -> f32 {
    let cell = heap.cell();
    let mut rings: Vec<Vec<f32>> = Vec::new();
    for g in &heap.grains {
        let i = (g.at.x.hypot(g.at.z) / cell) as usize;
        if i >= rings.len() {
            rings.resize(i + 1, Vec::new());
        }
        rings[i].push(g.at.y);
    }
    let line: Vec<(f32, f32)> = rings
        .into_iter()
        .enumerate()
        .map(|(i, mut ring)| {
            ring.sort_by(f32::total_cmp);
            // Un grain par demi-cellule carrée affleure : la surface est au milieu de ceux-là.
            let skin = (4.0 * PI * (2.0 * i as f32 + 1.0)) as usize;
            let top = ring.get(ring.len().saturating_sub(skin / 2));
            ((i as f32 + 0.5) * cell, top.copied().unwrap_or(0.0))
        })
        .collect();
    let top = line.get(1).map_or(0.0, |p| p.1);
    let kept: Vec<_> = line
        .into_iter()
        .filter(|p| p.1 > 0.2 * top && p.1 < 0.75 * top)
        .collect();
    let (x, y) = (
        mean(kept.iter().map(|p| p.0)),
        mean(kept.iter().map(|p| p.1)),
    );
    let along = |f: &dyn Fn(&(f32, f32)) -> f32| kept.iter().map(f).sum::<f32>();
    let fall = along(&|p| (p.0 - x) * (p.1 - y)) / along(&|p| (p.0 - x).powi(2));
    (-fall).atan().to_degrees()
}

/// Cylindre de neige démoulé : il reste debout.
#[must_use]
pub fn standing() -> Vec<LawPoint> {
    let mut heap = cylinder(Matter::snow(), 0.02);
    heap.advance(0.5, &floor, &mut []);
    vec![LawPoint {
        what: "hauteur du cylindre (m)",
        measured: height(&heap, 0.1),
        expected: 0.2,
        tolerance: 0.01,
    }]
}

/// Neige écrasée dans une boîte : pression à trois masses volumiques (Abele et Gow, 1975).
#[must_use]
pub fn packing() -> Vec<LawPoint> {
    let (cell, deep) = (0.01, 0.12);
    let (mut heap, sides) = layer(Matter::snow(), cell, deep);
    let area = 48.0 * cell * cell;
    let speed = 0.4;
    let plate = Solid {
        velocity: Vec3::NEG_Y * speed,
        friction: 0.0,
        ..Solid::new(Shape::Block(Vec3::splat(5.0), 0.0), Vec3::Y * (deep + 5.0))
    };
    let mut solids = [sides[0], sides[1], plate];
    let mut now = 0.0;
    [
        ("pression à 435 kg/m³ (kPa)", 435.0, 70.0, 45.0),
        ("pression à 461 kg/m³ (kPa)", 461.0, 140.0, 28.0),
        ("pression à 570 kg/m³ (kPa)", 570.0, 280.0, 56.0),
    ]
    .map(|(what, density, expected, tolerance)| {
        let until = deep * (1.0 - heap.matter().density / density) / speed;
        let last = 0.005;
        heap.advance(until - now - last, &floor, &mut solids);
        let push = heap.advance(last, &floor, &mut solids);
        now = until;
        LawPoint {
            what,
            measured: push[2].force.y / area * 1e-3,
            expected,
            tolerance,
        }
    })
    .to_vec()
}

/// Vitesse en surface d'une couche de pâte sur une pente, face à la solution exacte.
fn sheet(matter: Matter, degrees: f32, deep: f32, cell: f32, lasting: f32) -> f32 {
    let (mut heap, mut sides) = layer(matter, cell, deep);
    heap.gravity = tilted(degrees);
    for g in &mut heap.grains {
        g.velocity.x = exact(&matter, degrees, deep, g.at.y);
    }
    heap.advance(lasting, &floor, &mut sides);
    let top = |g: &&Grain| g.at.y > deep - 2.0 * cell;
    mean(heap.grains.iter().filter(top).map(|g| g.velocity.x))
}

/// Vitesse établie à la hauteur `y` d'une couche de pâte (m/s).
fn exact(matter: &Matter, degrees: f32, deep: f32, y: f32) -> f32 {
    let Nature::Paste {
        yield_stress,
        consistency,
        index,
    } = matter.nature
    else {
        return 0.0;
    };
    let pull = matter.density * 9.81 * degrees.to_radians().sin();
    let power = 1.0 / index + 1.0;
    let over = |y: f32| (pull * (deep - y) - yield_stress).max(0.0);
    (over(0.0).powf(power) - over(y).powf(power)) / (power * pull * consistency.powf(1.0 / index))
}

/// Boue fluide sur une pente (Bingham).
#[must_use]
pub fn mud() -> Vec<LawPoint> {
    let (matter, degrees, deep) = (Matter::mud(), 10.0, 0.05);
    let expected = exact(&matter, degrees, deep, deep);
    vec![LawPoint {
        what: "vitesse en surface (m/s)",
        measured: sheet(matter, degrees, deep, 0.005, 2.5),
        expected,
        tolerance: 0.05 * expected,
    }]
}

/// Boue épaisse sur une pente (Herschel-Bulkley).
#[must_use]
pub fn thick_mud() -> Vec<LawPoint> {
    let matter = Matter {
        nature: Nature::Paste {
            yield_stress: 200.0,
            consistency: 15.0,
            index: 0.35,
        },
        ..Matter::mud()
    };
    let (degrees, deep) = (15.0, 0.07);
    let expected = exact(&matter, degrees, deep, deep);
    vec![LawPoint {
        what: "vitesse en surface (m/s)",
        measured: sheet(matter, degrees, deep, 0.007, 3.0),
        expected,
        tolerance: 0.1 * expected,
    }]
}
