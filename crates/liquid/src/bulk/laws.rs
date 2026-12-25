//! Écoulement complet face à des lois et à des mesures connues.
//!
//! Lancé par les essais (`tests/bulk_laws.rs`) et par le tableau de fidélité (phase 192).

use glam::Vec3;

use super::{Bulk, Liquid, Thickness};

/// Essais de ce module, dans l'ordre de [`run`].
pub const LAWS: [&str; 4] = ["dam", "slope", "puddle", "drop"];

/// Un point mesuré face à sa loi.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LawPoint {
    /// Abscisse : temps ou hauteur, voir [`LawRun`].
    pub at: f32,
    /// Mesure.
    pub measured: f32,
    /// Loi ou mesure publiée.
    pub expected: f32,
}

impl LawPoint {
    /// Écart relatif à la loi (0,1 = 10 %).
    #[must_use]
    pub fn gap(&self) -> f32 {
        (self.measured / self.expected - 1.0).abs()
    }
}

/// Un essai complet.
#[derive(Debug, Clone, PartialEq)]
pub struct LawRun {
    /// Points comparés.
    pub points: Vec<LawPoint>,
    /// Durée simulée (s).
    pub simulated: f32,
}

impl LawRun {
    /// Point le plus loin de sa loi.
    #[must_use]
    pub fn worst(&self) -> Option<LawPoint> {
        self.points
            .iter()
            .copied()
            .max_by(|a, b| a.gap().total_cmp(&b.gap()))
    }
}

/// Lance l'essai `name` de [`LAWS`] ; `None` s'il n'existe pas.
#[must_use]
pub fn run(name: &str) -> Option<LawRun> {
    match name {
        "dam" => Some(dam()),
        "slope" => Some(slope()),
        "puddle" => Some(puddle()),
        "drop" => Some(drop_ring()),
        _ => None,
    }
}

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

/// Valeur de rang `part` (0 à 1) : le bord du liquide, sans les quelques gouttes parties devant.
fn rank(mut values: Vec<f32>, part: f32) -> f32 {
    values.sort_by(f32::total_cmp);
    let place = (values.len() as f32 * part) as usize;
    values.get(place).copied().unwrap_or(f32::NAN)
}

/// Rupture d'un barrage deux fois plus haut que large : avance du front mesurée par Martin et
/// Moyce (1952). Temps et front sans dimension ; le liquide mesuré part en retard, sa porte
/// mettant du temps à s'ouvrir.
#[must_use]
pub fn dam() -> LawRun {
    let a = 0.05715;
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), a / 14.0);
    bulk.fill(Vec3::ZERO, Vec3::new(a, 2.0 * a, 0.04), |_| true);
    let walls = |p: Vec3| {
        let gap = p.x.min(1.0 - p.x).min(p.y).min(p.z).min(0.04 - p.z);
        (gap, Vec3::ZERO)
    };
    let unit = (a / (2.0 * 9.81)).sqrt();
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
    let points = known
        .into_iter()
        .map(|(t, front)| {
            bulk.advance((t - now) * unit, &walls);
            now = t;
            LawPoint {
                at: t,
                measured: rank(bulk.parcels.iter().map(|p| p.at.x).collect(), 0.995) / a,
                expected: front,
            }
        })
        .collect();
    LawRun {
        points,
        simulated: now * unit,
    }
}

/// Nappe visqueuse sur une pente : vitesse de Nusselt à chaque hauteur (part de l'épaisseur),
/// au-dessus du premier sixième, que la grille ne sépare pas du fond.
#[must_use]
pub fn slope() -> LawRun {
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
    bulk.advance(0.1, &|p: Vec3| (p.dot(up), Vec3::ZERO));
    let mut layers = [(0.0_f32, 0_u32); 6];
    for p in &bulk.parcels {
        if p.at.dot(down).abs() < 0.015
            && (0.035..0.045).contains(&p.at.z)
            && let Some(layer) = layers.get_mut((p.at.dot(up) / h * 6.0) as usize)
        {
            layer.0 += p.velocity.dot(down);
            layer.1 += 1;
        }
    }
    let top = 1420.0 * 9.81 * angle.sin() * h * h / (2.0 * viscosity);
    let points = layers
        .iter()
        .enumerate()
        .skip(1)
        .map(|(n, (sum, count))| {
            let y = (n as f32 + 0.5) / 6.0;
            LawPoint {
                at: y,
                measured: sum / *count as f32,
                expected: top * (2.0 * y - y * y),
            }
        })
        .collect();
    LawRun {
        points,
        simulated: 0.1,
    }
}

/// Flaque visqueuse : son rayon (m) croît comme t^(1/8) (Huppert, 1982).
#[must_use]
pub fn puddle() -> LawRun {
    let viscosity = 10.0;
    let mut bulk = Bulk::new(liquid(1420.0, viscosity, 0.0), 0.0025);
    let (r, h) = (0.03, 0.03);
    bulk.fill(Vec3::new(-r, 0.0, -r), Vec3::new(r, h, r), |p| {
        p.x.hypot(p.z) < r
    });
    let volume = bulk.volume();
    let mut now = 0.0;
    let points = [0.5_f32, 1.0, 2.0]
        .into_iter()
        .map(|t| {
            bulk.advance(t - now, &|p: Vec3| (p.y, Vec3::ZERO));
            now = t;
            let far = bulk.parcels.iter().map(|p| p.at.x.hypot(p.at.z)).collect();
            LawPoint {
                at: t,
                measured: rank(far, 0.998),
                expected: 0.894
                    * (9.81 * volume.powi(3) / (3.0 * viscosity / 1420.0)).powf(0.125)
                    * t.powf(0.125),
            }
        })
        .collect();
    LawRun {
        points,
        simulated: now,
    }
}

/// Goutte étirée, sans pesanteur : sa demi-période (s) est celle de Rayleigh.
#[must_use]
pub fn drop_ring() -> LawRun {
    let r = 0.01_f32;
    let mut bulk = Bulk::new(liquid(998.0, 1e-3, 0.072), 0.00125);
    bulk.gravity = Vec3::ZERO;
    let stretch = Vec3::new(1.0 / 1.1_f32.sqrt(), 1.1, 1.0 / 1.1_f32.sqrt());
    bulk.fill(Vec3::splat(-1.3 * r), Vec3::splat(1.3 * r), |p| {
        (p / stretch).length() < r
    });
    let period = std::f32::consts::TAU / (8.0 * 0.072 / (998.0 * r.powi(3))).sqrt();
    // Quarante relevés par période ; le creux est à une demi-période.
    let mut lowest = (0, f32::MAX);
    for i in 0..40 {
        bulk.advance(period / 40.0, &|_: Vec3| (1.0, Vec3::ZERO));
        let (mut tall, mut wide) = (0.0, 0.0);
        for p in &bulk.parcels {
            tall += p.at.y * p.at.y;
            wide += (p.at.x * p.at.x + p.at.z * p.at.z) / 2.0;
        }
        let shape = (tall / wide).sqrt();
        if shape < lowest.1 {
            lowest = (i + 1, shape);
        }
    }
    LawRun {
        points: vec![LawPoint {
            at: 0.5,
            measured: lowest.0 as f32 * period / 40.0,
            expected: period / 2.0,
        }],
        simulated: period,
    }
}
