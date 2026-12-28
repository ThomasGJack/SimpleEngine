//! Sable, neige et boue face à des lois et à des mesures connues.
//!
//! Lancé par les essais (`tests/laws.rs`) et par `examples/essais_grains.rs`.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use crate::trials::{Record, WHEEL_LOAD, Walker, roll, step, underfoot};
use crate::{Grain, Heap, Matter, Nature, Shape, Solid};

/// Essais de ce module, dans l'ordre de [`run`].
pub const LAWS: [&str; 13] = [
    "friction",
    "column",
    "heap",
    "standing",
    "packing",
    "mud",
    "thick_mud",
    "long_mud",
    "slump",
    "long_slump",
    "step_sand",
    "step_snow",
    "wheel",
];

/// Un point mesuré face à sa loi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LawPoint {
    /// Nom court, unique dans son essai ; le tableau de fidélité cite « essai.nom ».
    pub key: &'static str,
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
        "long_mud" => Some(long_mud()),
        "slump" => Some(slump()),
        "long_slump" => Some(long_slump()),
        "step_sand" => Some(step_sand()),
        "step_snow" => Some(step_snow()),
        "wheel" => Some(wheel()),
        _ => None,
    }
}

fn floor(p: Vec3) -> f32 {
    p.y
}

/// Valeur de rang `part` (0 à 1).
pub(crate) fn rank(mut values: Vec<f32>, part: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    let place = (values.len() as f32 * part) as usize;
    values.get(place).copied().unwrap_or(f32::NAN)
}

fn mean(values: impl Iterator<Item = f32>) -> f32 {
    let (sum, count) = values.fold((0.0, 0.0), |(s, n), v| (s + v, n + 1.0));
    sum / count
}

/// Pesanteur vue d'un fond penché de `degrees`.
pub(crate) fn tilted(degrees: f32) -> Vec3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    9.81 * Vec3::new(sin, -cos, 0.0)
}

/// Couche sans fin d'épaisseur `deep`, large de quatre cellules.
pub(crate) fn layer(matter: Matter, cell: f32, deep: f32) -> Heap {
    band(matter, cell, deep, 4.0)
}

/// Couche sans fin d'épaisseur `deep`, large de `cells` cellules entre deux plans de reflet.
fn band(matter: Matter, cell: f32, deep: f32, cells: f32) -> Heap {
    let mut heap = Heap::new(matter, cell);
    heap.repeat(3);
    heap.ground_friction = None;
    let wide = cells * cell;
    heap.mirror[1] = [0.0, wide];
    heap.fill(Vec3::ZERO, Vec3::new(12.0 * cell, deep, wide), |_| true);
    heap
}

/// Cylindre de 20 cm de haut et de large, posé sur le sol.
fn cylinder(matter: Matter, cell: f32) -> Heap {
    let mut heap = Heap::new(matter, cell);
    heap.fill(Vec3::new(-0.1, 0.0, -0.1), Vec3::new(0.1, 0.2, 0.1), |p| {
        p.x.hypot(p.z) < 0.1
    });
    heap
}

/// Part de la matière encore au-dessus du fond : rien ne doit se perdre.
fn whole(share: f64) -> LawPoint {
    LawPoint {
        key: "kept",
        what: "matière gardée (%)",
        measured: (100.0 * share) as f32,
        expected: 100.0,
        tolerance: 0.1,
    }
}

fn kept(heap: &Heap, before: f64) -> LawPoint {
    let above = |g: &&Grain| g.at.is_finite() && g.at.y > -heap.cell();
    let share = heap.grains.iter().filter(above).count() as f64 / heap.grains.len() as f64;
    whole(heap.mass() * share / before)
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
        let mut heap = layer(Matter::sand(), 0.01, 0.08);
        for k in 1..=30 {
            heap.gravity = tilted(degrees * (k as f32 / 25.0).min(1.0));
            heap.advance(0.01, &floor, &mut []);
        }
        for g in &mut heap.grains {
            g.velocity.x += 0.3;
        }
        heap.advance(0.2, &floor, &mut []);
        let speed = |heap: &Heap| mean(heap.grains.iter().map(|g| g.velocity.x));
        let before = speed(&heap);
        heap.advance(0.3, &floor, &mut []);
        let gain = (speed(&heap) - before) / 0.3;
        let slope = degrees.to_radians();
        (slope.tan() - gain / (9.81 * slope.cos()))
            .atan()
            .to_degrees()
    };
    [
        ("still", "angle à 33,5° (°)", 33.5),
        ("flowing", "angle à 34,5° (°)", 34.5),
    ]
    .map(|(key, what, degrees)| LawPoint {
        key,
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
    let before = heap.mass();
    heap.advance(0.9, &floor, &mut []);
    vec![
        kept(&heap, before),
        LawPoint {
            key: "radius",
            what: "rayon (cm)",
            measured: 100.0 * spread(&heap, 0.995),
            expected: 29.3,
            tolerance: 4.4,
        },
        LawPoint {
            key: "height",
            what: "hauteur (cm)",
            measured: 100.0 * height(&heap, 0.025),
            expected: 8.5,
            tolerance: 2.1,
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
    let (mut owed, mut count) = (0.0, 0u32);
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
    let poured = f64::from(count) * f64::from(heap.grain_volume() * heap.matter().density);
    vec![
        LawPoint {
            key: "angle",
            what: "angle du tas (°)",
            measured: slope(&heap),
            expected: 34.0,
            tolerance: 2.0,
        },
        kept(&heap, poured),
    ]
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
    let before = heap.mass();
    heap.advance(0.5, &floor, &mut []);
    vec![
        LawPoint {
            key: "height",
            what: "hauteur du cylindre (cm)",
            measured: 100.0 * height(&heap, 0.1),
            expected: 20.0,
            tolerance: 1.0,
        },
        kept(&heap, before),
    ]
}

/// Neige écrasée dans une boîte : pression à trois masses volumiques (Abele et Gow, 1975).
#[must_use]
pub fn packing() -> Vec<LawPoint> {
    let (cell, deep) = (0.01, 0.12);
    let mut heap = layer(Matter::snow(), cell, deep);
    let area = 48.0 * cell * cell;
    let speed = 0.4;
    let plate = Solid {
        velocity: Vec3::NEG_Y * speed,
        friction: 0.0,
        ..Solid::new(Shape::Block(Vec3::splat(5.0), 0.0), Vec3::Y * (deep + 5.0))
    };
    let mut solids = [plate];
    let mut now = 0.0;
    [
        ("at_435", "pression à 435 kg/m³ (kPa)", 435.0, 70.0, 45.0),
        ("at_461", "pression à 461 kg/m³ (kPa)", 461.0, 140.0, 28.0),
        ("at_570", "pression à 570 kg/m³ (kPa)", 570.0, 280.0, 56.0),
    ]
    .map(|(key, what, density, expected, tolerance)| {
        let until = deep * (1.0 - heap.matter().density / density) / speed;
        let last = 0.005;
        heap.advance(until - now - last, &floor, &mut solids);
        let push = heap.advance(last, &floor, &mut solids);
        now = until;
        LawPoint {
            key,
            what,
            measured: push[0].force.y / area * 1e-3,
            expected,
            tolerance,
        }
    })
    .to_vec()
}

/// Vitesse en surface d'une couche de pâte sur une pente après `lasting` secondes. Elle part
/// arrêtée, ou déjà à la vitesse de la solution exacte.
fn sheet(
    matter: Matter,
    [degrees, deep, cell]: [f32; 3],
    lasting: f32,
    started: bool,
) -> Vec<LawPoint> {
    // Entre deux reflets trop proches, une coulée longue accélère : 0,88 m/s au bout de 20 s sur
    // quatre cellules, puis 0,75 sur huit, douze et seize.
    let mut heap = band(matter, cell, deep, 8.0);
    let before = heap.mass();
    heap.gravity = tilted(degrees);
    if started {
        for g in &mut heap.grains {
            g.velocity.x = exact(&matter, degrees, deep, g.at.y);
        }
    }
    heap.advance(lasting, &floor, &mut []);
    let top = |g: &&Grain| g.at.y > deep - 2.0 * cell;
    let expected = exact(&matter, degrees, deep, deep);
    vec![
        LawPoint {
            key: "speed",
            what: "vitesse en surface (m/s)",
            measured: mean(heap.grains.iter().filter(top).map(|g| g.velocity.x)),
            expected,
            tolerance: if matter == Matter::mud() { 0.05 } else { 0.1 } * expected,
        },
        kept(&heap, before),
    ]
}

/// Vitesse établie à la hauteur `y` d'une couche de pâte (m/s).
pub(crate) fn exact(matter: &Matter, degrees: f32, deep: f32, y: f32) -> f32 {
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

/// Argile remaniée, épaisse (Herschel-Bulkley, fiche 13).
#[must_use]
pub fn clay() -> Matter {
    Matter {
        nature: Nature::Paste {
            yield_stress: 200.0,
            consistency: 15.0,
            index: 0.35,
        },
        ..Matter::mud()
    }
}

/// Boue fluide sur une pente (Bingham), partie arrêtée.
#[must_use]
pub fn mud() -> Vec<LawPoint> {
    sheet(Matter::mud(), [10.0, 0.05, 0.005], 6.0, false)
}

/// Boue épaisse sur une pente (Herschel-Bulkley), déjà lancée.
#[must_use]
pub fn thick_mud() -> Vec<LawPoint> {
    sheet(clay(), [15.0, 0.07, 0.005], 3.0, true)
}

/// Boue épaisse partie arrêtée : elle met 20 s à prendre sa vitesse.
#[must_use]
pub fn long_mud() -> Vec<LawPoint> {
    sheet(clay(), [15.0, 0.07, 0.005], 20.0, false)
}

/// Cylindre de boue de 10 cm démoulé, après huit secondes, face à la loi de Pashias et al. (1996)
/// et au calcul par éléments finis de `tools/boue/affaissement.py`. La loi suppose un affaissement
/// lent : la pâte est donc rendue très visqueuse, ce qui ne change pas son seuil. Elle suppose
/// aussi que chaque tranche reste plate, ce que le calcul ne fait pas.
#[must_use]
pub fn slump() -> Vec<LawPoint> {
    let (measured, matter, kept) = unmoulded(8.0);
    let ratio = 200.0 / (matter.density * 9.81 * CYLINDER);
    let expected = 100.0 * (1.0 - 2.0 * ratio * (1.0 - (2.0 * ratio).ln()));
    vec![
        LawPoint {
            key: "drop",
            what: "affaissement, face à la loi (%)",
            measured,
            expected,
            tolerance: 0.1 * expected,
        },
        LawPoint {
            key: "computed",
            what: "affaissement, face au calcul (%)",
            measured,
            expected: 43.0,
            tolerance: 0.05 * 43.0,
        },
        kept,
    ]
}

/// Le même cylindre après vingt-quatre secondes, presque arrêté, face au même calcul.
#[must_use]
pub fn long_slump() -> Vec<LawPoint> {
    let (measured, _, kept) = unmoulded(24.0);
    vec![
        LawPoint {
            key: "drop",
            what: "affaissement après 24 s (%)",
            measured,
            expected: 47.1,
            tolerance: 0.07 * 47.1,
        },
        kept,
    ]
}

/// Hauteur et diamètre du cylindre de boue (m).
const CYLINDER: f32 = 0.1;

/// Affaissement (%) au milieu du cylindre de boue `lasting` secondes après le démoulage, sa matière
/// et sa masse.
fn unmoulded(lasting: f32) -> (f32, Matter, LawPoint) {
    let matter = Matter {
        nature: Nature::Paste {
            yield_stress: 200.0,
            consistency: 600.0,
            index: 1.0,
        },
        ..Matter::mud()
    };
    let mut heap = Heap::new(matter, 0.005);
    heap.ground_friction = None;
    heap.mirror = [[0.0, f32::INFINITY]; 2];
    let half = 0.5 * CYLINDER;
    heap.fill(Vec3::ZERO, Vec3::new(half, CYLINDER, half), |p| {
        p.x.hypot(p.z) < half
    });
    let before = heap.mass();
    heap.advance(lasting, &floor, &mut []);
    let around = 0.02;
    let count = heap
        .grains
        .iter()
        .filter(|g| g.at.x.hypot(g.at.z) < around)
        .count();
    let left = count as f32 * heap.grain_volume() / (0.25 * PI * around * around);
    (100.0 * (1.0 - left / CYLINDER), matter, kept(&heap, before))
}

/// Les trois temps d'un pas : appui du talon, milieu, poussée de la pointe.
fn step_points(record: &Record, expected: [f32; 3]) -> Vec<LawPoint> {
    let up = |m: &crate::trials::Moment| m.lift;
    let [heel, middle, toe] = expected;
    let near = |key, what, measured, expected: f32| LawPoint {
        key,
        what,
        measured,
        expected,
        tolerance: 0.15 * expected,
    };
    vec![
        near("heel", "premier pic (N)", record.most(0.2, 0.42, up), heel),
        near(
            "middle",
            "creux (N)",
            -record.most(0.4, 0.6, |m| -m.lift),
            middle,
        ),
        near("toe", "second pic (N)", record.most(0.58, 0.78, up), toe),
        whole(1.0 - record.lost()),
    ]
}

/// Pas d'une personne de 80 kg dans 10 cm de sable.
#[must_use]
pub fn step_sand() -> Vec<LawPoint> {
    let record = step(underfoot(Matter::sand()), Walker::default(), 0.0125);
    step_points(&record, [819.0, 580.0, 651.0])
}

/// Le même pas dans 10 cm de neige fraîche.
#[must_use]
pub fn step_snow() -> Vec<LawPoint> {
    let record = step(Matter::snow(), Walker::default(), 0.0125);
    step_points(&record, [770.0, 582.0, 675.0])
}

/// Roue chargée de 3 300 N dans 15 cm de sable : une fois lancée, le sable la porte.
#[must_use]
pub fn wheel() -> Vec<LawPoint> {
    let record = roll(Matter::sand(), WHEEL_LOAD, 0.02);
    let last = record.moments.last().map_or(0.0, |m| m.time);
    vec![
        LawPoint {
            key: "load",
            what: "charge portée (N)",
            measured: record.mean(last - 0.35, last - 0.1, |m| m.lift),
            expected: 3300.0,
            tolerance: 165.0,
        },
        whole(1.0 - record.lost()),
    ]
}
