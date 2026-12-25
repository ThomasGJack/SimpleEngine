//! Soleil, lune et planètes vus du centre de la Terre.

use glam::{DMat3, DVec3};

use crate::calendar::delta_t;
use crate::tables::{self, Term};

/// Unité astronomique (km).
pub(crate) const AU: f64 = 149_597_870.7;
/// Lumière : jours par unité astronomique.
const LIGHT: f64 = 0.005_775_518_3;

/// Planète visible à l'œil nu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Planet {
    /// Mercure.
    Mercury,
    /// Vénus.
    Venus,
    /// Mars.
    Mars,
    /// Jupiter.
    Jupiter,
    /// Saturne.
    Saturn,
}

/// Les planètes, dans l'ordre de [`Ephemeris::planets`].
pub const PLANETS: [Planet; 5] = [
    Planet::Mercury,
    Planet::Venus,
    Planet::Mars,
    Planet::Jupiter,
    Planet::Saturn,
];

impl Planet {
    /// Nom français.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Mercury => "Mercure",
            Self::Venus => "Vénus",
            Self::Mars => "Mars",
            Self::Jupiter => "Jupiter",
            Self::Saturn => "Saturne",
        }
    }

    /// Couleur (indice B−V) de sa lumière.
    #[must_use]
    pub fn color_index(self) -> f32 {
        match self {
            Self::Mercury => 0.97,
            Self::Venus => 0.81,
            Self::Mars => 1.43,
            Self::Jupiter => 0.87,
            Self::Saturn => 1.09,
        }
    }

    fn tables(self) -> (&'static [f64; 12], &'static [f64], &'static [f64]) {
        match self {
            Self::Mercury => (&tables::MERCURY, &[], &[]),
            Self::Venus => (&tables::VENUS, &[], &[]),
            Self::Mars => (&tables::MARS, &[], &[]),
            Self::Jupiter => (
                &tables::JUPITER,
                &tables::JUPITER_TURN,
                &tables::JUPITER_NEAR,
            ),
            Self::Saturn => (&tables::SATURN, &tables::SATURN_TURN, &tables::SATURN_NEAR),
        }
    }
}

/// Astres à un instant, vus du centre de la Terre : vecteurs (km) dans l'équateur du jour, X vers
/// le point vernal et Z vers le pôle nord céleste.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ephemeris {
    /// Jour julien (temps universel).
    pub ut: f64,
    /// Soleil.
    pub sun: DVec3,
    /// Lune.
    pub moon: DVec3,
    /// Planètes, dans l'ordre de [`PLANETS`].
    pub planets: [DVec3; 5],
    /// Les mêmes, vues du soleil.
    pub planets_from_sun: [DVec3; 5],
    /// Passe de l'équateur de l'an 2000, celui des catalogues, à l'équateur du jour.
    pub from_j2000: DMat3,
    /// Pôle nord de la lune (unitaire, équateur du jour).
    pub moon_pole: DVec3,
}

/// Inclinaison de l'écliptique (radians) après `t` siècles.
fn tilt(t: f64) -> f64 {
    (23.439_291_1 - 0.013_004_167 * t).to_radians()
}

/// Longitude et latitude écliptiques (radians) → équateur.
fn from_ecliptic(longitude: f64, latitude: f64, distance: f64, tilt: f64) -> DVec3 {
    let (sl, cl) = longitude.sin_cos();
    let (sb, cb) = latitude.sin_cos();
    DMat3::from_rotation_x(tilt) * (DVec3::new(cb * cl, cb * sl, sb) * distance)
}

/// Précession depuis l'an 2000 (UAI 1976).
fn precession(t: f64) -> DMat3 {
    let angle = |a: f64, b: f64, c: f64| ((a + (b + c * t) * t) * t / 3600.0).to_radians();
    let zeta = angle(2306.2181, 0.301_88, 0.017_998);
    let z = angle(2306.2181, 1.094_68, 0.018_203);
    let theta = angle(2004.3109, -0.426_65, -0.041_833);
    DMat3::from_rotation_z(z) * DMat3::from_rotation_y(-theta) * DMat3::from_rotation_z(zeta)
}

fn series(terms: &[Term], arguments: [f64; 4], wave: fn(f64) -> f64) -> f64 {
    terms
        .iter()
        .map(|(k, a)| {
            let angle: f64 = (k.iter().zip(arguments))
                .map(|(k, x)| f64::from(*k) * x)
                .sum();
            a * wave(angle)
        })
        .sum()
}

/// Anomalie moyenne du soleil (radians).
fn sun_anomaly(t: f64) -> f64 {
    (357.529_109_2 + (35_999.050_290_9 - 0.000_153_6 * t) * t).to_radians()
}

/// Élongation moyenne de la lune (radians).
fn elongation(t: f64) -> f64 {
    (297.850_192_1 + (445_267.111_403_4 - 0.001_881_9 * t) * t).to_radians()
}

fn moon(t: f64) -> DVec3 {
    let arguments = [
        elongation(t),
        sun_anomaly(t),
        (134.963_396_4 + (477_198.867_505_5 + 0.008_741_4 * t) * t).to_radians(),
        (93.272_095 + (483_202.017_523_3 - 0.003_653_9 * t) * t).to_radians(),
    ];
    let mean = 218.316_447_7 + (481_267.881_234_21 - 0.001_578_6 * t) * t;
    let longitude = mean + series(&tables::MOON_LONGITUDE, arguments, f64::sin);
    let latitude = series(&tables::MOON_LATITUDE, arguments, f64::sin);
    let distance = tables::MOON_FAR + series(&tables::MOON_DISTANCE, arguments, f64::cos);
    from_ecliptic(
        longitude.to_radians(),
        latitude.to_radians(),
        distance,
        tilt(t),
    )
}

/// Soleil vu de la Terre (ua).
fn sun(t: f64) -> DVec3 {
    let (m, d) = (sun_anomaly(t), elongation(t));
    let earth = 100.466 + 35_999.373 * t;
    let venus = (50.416 + 58_517.803_9 * t - earth).to_radians();
    let jupiter = (earth - 34.351 - 3_034.905_7 * t).to_radians();
    let waves = [
        1.0,
        m.sin(),
        t * m.sin(),
        (2.0 * m).sin(),
        (3.0 * m).sin(),
        d.sin(),
        venus.cos(),
        venus.sin(),
        (2.0 * venus).cos(),
        jupiter.sin(),
        (2.0 * jupiter).sin(),
    ];
    let near = [1.0, m.cos(), t * m.cos(), (2.0 * m).cos()];
    let sum = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let longitude =
        280.466_46 + (36_000.769_83 + 0.000_303_2 * t) * t + sum(&tables::SUN_LONGITUDE, &waves);
    from_ecliptic(
        longitude.to_radians(),
        0.0,
        sum(&tables::SUN_DISTANCE, &near),
        tilt(t),
    )
}

/// Planète vue du soleil (ua), dans l'équateur de l'an 2000.
fn orbit(planet: Planet, t: f64) -> DVec3 {
    let (p, turn, near) = planet.tables();
    let at = |k: usize| p[2 * k] + p[2 * k + 1] * t;
    let (a, e, tilted, peri, node) = (at(0), at(1), at(2), at(4), at(5));
    let (mut longitude, mut scale) = (at(3), 1.0);
    let (ju, sa) = (
        (34.35 + 3034.906 * t).to_radians(),
        (50.08 + 1222.114 * t).to_radians(),
    );
    for ((k, turn), near) in (tables::PULLS.iter())
        .zip(turn.as_chunks::<2>().0)
        .zip(near.as_chunks::<2>().0)
    {
        let (s, c) = (f64::from(k[0]) * ju + f64::from(k[1]) * sa).sin_cos();
        longitude += turn[0] * s + turn[1] * c;
        scale += near[0] * s + near[1] * c;
    }
    let mean = (longitude - peri).to_radians();
    let mut x = mean + e * mean.sin();
    for _ in 0..6 {
        x -= (x - e * x.sin() - mean) / (1.0 - e * x.cos());
    }
    let flat = DVec3::new(a * (x.cos() - e), a * (1.0 - e * e).sqrt() * x.sin(), 0.0);
    DMat3::from_rotation_x(23.439_279_44_f64.to_radians())
        * DMat3::from_rotation_z(node.to_radians())
        * DMat3::from_rotation_x(tilted.to_radians())
        * DMat3::from_rotation_z((peri - node).to_radians())
        * flat
        * scale
}

/// Siècles depuis l'an 2000, dans le temps des éphémérides.
fn centuries(ut: f64) -> f64 {
    (ut + delta_t(ut) / 86_400.0 - 2_451_545.0) / 36_525.0
}

/// Soleil vu du centre de la Terre (km, équateur du jour) au jour julien `ut`.
pub(crate) fn sun_at(ut: f64) -> DVec3 {
    // La lumière du soleil met 499 s à venir.
    sun(centuries(ut) - LIGHT / 36_525.0) * AU
}

impl Ephemeris {
    /// Astres au jour julien `ut` (temps universel). Quelques microsecondes de calcul.
    #[must_use]
    pub fn at(ut: f64) -> Self {
        let t = centuries(ut);
        let from_j2000 = precession(t);
        // La Terre et la planète sont prises à l'instant où la lumière est partie : le retard de
        // la lumière et le mouvement de la Terre (aberration) sont ainsi comptés ensemble.
        let late = |au: f64| t - au * LIGHT / 36_525.0;
        let mut planets_from_sun = [DVec3::ZERO; 5];
        let planets = std::array::from_fn(|i| {
            let mut then = t;
            let mut seen = DVec3::ZERO;
            for _ in 0..2 {
                planets_from_sun[i] = from_j2000 * orbit(PLANETS[i], then);
                seen = planets_from_sun[i] + sun(then);
                then = late(seen.length());
            }
            seen * AU
        });
        let node = (125.044_52 - 1_934.136_261 * t).to_radians();
        let tilt = tilt(t);
        // L'équateur de la lune penche de 1,54° sur l'écliptique, à l'opposé de son orbite.
        let lean = 1.543_f64.to_radians();
        let pole = DVec3::new(
            -lean.sin() * node.sin(),
            lean.sin() * node.cos(),
            lean.cos(),
        );
        Self {
            ut,
            sun: sun_at(ut),
            moon: moon(t),
            planets,
            planets_from_sun: planets_from_sun.map(|p| p * AU),
            from_j2000,
            moon_pole: DMat3::from_rotation_x(tilt) * pole,
        }
    }

    /// Longitude du soleil dans l'écliptique de l'an 2000 (degrés) : elle date les essaims.
    #[must_use]
    pub fn sun_longitude(&self) -> f64 {
        let v = DMat3::from_rotation_x(-23.439_279_44_f64.to_radians())
            * self.from_j2000.transpose()
            * self.sun;
        v.y.atan2(v.x).to_degrees().rem_euclid(360.0)
    }

    /// Part éclairée du disque de la lune (0 : nouvelle, 1 : pleine), vue de `from` (km depuis le
    /// centre de la Terre, équateur du jour).
    #[must_use]
    pub fn moon_lit(&self, from: DVec3) -> f64 {
        0.5 * (1.0 + self.moon_phase_angle(from).cos())
    }

    /// Angle soleil-lune-observateur (radians) : 0 à la pleine lune.
    #[must_use]
    pub fn moon_phase_angle(&self, from: DVec3) -> f64 {
        (from - self.moon).angle_between(self.sun - self.moon)
    }

    /// La lune croît-elle ?
    #[must_use]
    pub fn moon_waxes(&self) -> bool {
        self.sun.cross(self.moon).z > 0.0
    }
}
