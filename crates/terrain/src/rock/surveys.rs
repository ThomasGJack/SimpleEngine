//! Trois paysages réels, relevés par la navette spatiale (NASA SRTM, domaine public, un point tous
//! les 30 m, distribués par le jeu ouvert « Terrain Tiles » d'AWS), et les mêmes mesures sur un
//! terrain du moteur. Chaque fourchette va du 5e au 95e centile de carrés de 4 km.

use glam::Vec2;

use crate::Heightmap;
use crate::river::drain::Drainage;

/// Ce que l'on mesure d'un relief, sur une grille de 30 m.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Shape {
    /// Pente du milieu (degrés).
    pub slope: f32,
    /// Pente dépassée par un point sur dix (degrés).
    pub steep: f32,
    /// Du plus bas au plus haut (m).
    pub relief: f32,
    /// Creux et bosses de 180 m de large (m).
    pub hollow: f32,
    /// Rugosité à 30 m (m).
    pub rough: f32,
}

/// Fourchettes d'un paysage réel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Survey {
    /// Nom.
    pub name: &'static str,
    /// Lieu et tuile du relevé.
    pub place: &'static str,
    /// Mesures basses.
    pub low: Shape,
    /// Mesures hautes.
    pub high: Shape,
}

/// Montagnes, canyon, dunes.
pub const SURVEYS: [Survey; 3] = [
    Survey {
        name: "montagne",
        place: "massif des Écrins, 44,78 à 45,00° N, 6,15 à 6,50° E (N44E006), 36 carrés",
        low: Shape {
            slope: 30.4,
            steep: 45.1,
            relief: 1417.0,
            hollow: 21.1,
            rough: 3.56,
        },
        high: Shape {
            slope: 37.0,
            steep: 55.5,
            relief: 2250.0,
            hollow: 30.9,
            rough: 5.65,
        },
    },
    Survey {
        name: "canyon",
        place: "Grand Canyon, 36,05 à 36,45° N, 112,95 à 112,05° O (N36W113), 220 carrés",
        low: Shape {
            slope: 1.8,
            steep: 4.7,
            relief: 98.0,
            hollow: 2.8,
            rough: 0.44,
        },
        high: Shape {
            slope: 33.4,
            steep: 60.4,
            relief: 1321.0,
            hollow: 53.2,
            rough: 9.9,
        },
    },
    Survey {
        name: "dunes",
        place: "désert du Namib, 24,40 à 24,90° S, 15,0 à 15,5° E (S25E015), 156 carrés",
        low: Shape {
            slope: 6.7,
            steep: 14.7,
            relief: 135.0,
            hollow: 9.95,
            rough: 1.97,
        },
        high: Shape {
            slope: 13.2,
            steep: 26.3,
            relief: 344.0,
            hollow: 16.6,
            rough: 3.04,
        },
    },
];

/// Exposant de Hack d'un carré de 4 km des Écrins, du 5e au 95e centile, avec la mesure de
/// [`basins`]. Une haute montagne raide s'éboule : ses bassins sont plus ramassés que la moyenne
/// des rivières (0,50 à 0,57).
pub const REAL_BASINS: (f32, f32) = (0.385, 0.464);

/// Exposant de Hack d'un relief vu au pas du relevé, sur les bassins de plus de 32 000 m².
/// `None` si la carte est trop petite.
#[must_use]
pub fn basins(map: &Heightmap) -> Option<f32> {
    let n = (map.size() / STEP).floor();
    let (cols, rows) = (n.x as usize, n.y as usize);
    let data = (0..cols * rows)
        .map(|k| {
            let p = map.origin() + Vec2::new((k % cols) as f32, (k / cols) as f32) * STEP;
            map.height_at(p.x, p.y)
        })
        .collect();
    let seen = Heightmap::from_data(cols, rows, STEP, map.origin(), data).ok()?;
    let edge = |at: usize| {
        let (i, j) = (at % cols, at / cols);
        i == 0 || j == 0 || i + 1 == cols || j + 1 == rows
    };
    Drainage::new(&seen, edge).hack_exponent(32_000.0)
}

/// Pas du relevé (m).
const STEP: f32 = 30.0;

fn spread(values: &[f32]) -> f32 {
    let n = values.len().max(1) as f32;
    let mean = values.iter().sum::<f32>() / n;
    (values.iter().map(|v| (v - mean) * (v - mean)).sum::<f32>() / n).sqrt()
}

/// Mesure un relief comme la navette l'aurait vu.
#[must_use]
pub fn measure(map: &Heightmap) -> Shape {
    let size = map.size();
    let (cols, rows) = ((size.x / STEP) as usize + 1, (size.y / STEP) as usize + 1);
    let from = map.origin();
    let mut z = Vec::with_capacity(cols * rows);
    for j in 0..rows {
        for i in 0..cols {
            z.push(map.height_at(from.x + i as f32 * STEP, from.y + j as f32 * STEP));
        }
    }
    let at = |i: usize, j: usize| z[j * cols + i];
    let (mut slopes, mut hollows, mut roughs) = (Vec::new(), Vec::new(), Vec::new());
    for j in 1..rows.saturating_sub(1) {
        for i in 1..cols.saturating_sub(1) {
            let dx = (at(i + 1, j) - at(i - 1, j)) / (2.0 * STEP);
            let dz = (at(i, j + 1) - at(i, j - 1)) / (2.0 * STEP);
            slopes.push(dx.hypot(dz).atan().to_degrees());
            let mean = (at(i + 1, j) + at(i - 1, j) + at(i, j + 1) + at(i, j - 1)) * 0.25;
            roughs.push(mean - at(i, j));
            if i >= 3 && j >= 3 && i + 3 < cols && j + 3 < rows {
                let sum = at(i + 3, j) + at(i - 3, j) + at(i, j + 3) + at(i, j - 3);
                hollows.push(sum * 0.5 - 2.0 * at(i, j));
            }
        }
    }
    slopes.sort_by(f32::total_cmp);
    let share = |part: f32| {
        let k = (slopes.len().saturating_sub(1) as f32 * part) as usize;
        slopes.get(k).copied().unwrap_or(0.0)
    };
    let (low, high) = (z.iter()).fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(*v), h.max(*v)));
    Shape {
        slope: share(0.5),
        steep: share(0.9),
        relief: high - low,
        hollow: spread(&hollows),
        rough: spread(&roughs),
    }
}

impl Survey {
    /// Mesures qui sortent de la fourchette : nom, valeur, bas, haut.
    #[must_use]
    pub fn misses(&self, seen: &Shape) -> Vec<(&'static str, f32, f32, f32)> {
        let rows = |s: &Shape| [s.slope, s.steep, s.relief, s.hollow, s.rough];
        let names = [
            "pente du milieu (°)",
            "pente d'un point sur dix (°)",
            "dénivelé (m)",
            "creux (m)",
            "rugosité (m)",
        ];
        let (value, low, high) = (rows(seen), rows(&self.low), rows(&self.high));
        (0..names.len())
            .filter(|k| !(low[*k]..=high[*k]).contains(&value[*k]))
            .map(|k| (names[k], value[k], low[k], high[k]))
            .collect()
    }
}
