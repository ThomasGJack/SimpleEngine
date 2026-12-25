//! Le ciel vu d'un lieu : hauteur, azimut, taille, phase, éclipses.

use std::f64::consts::PI;

use glam::{DMat3, DVec3};

use crate::bodies::{Ephemeris, sun_at};
use crate::calendar::sidereal_angle;

const EARTH_RADIUS: f64 = 6378.137;
const EARTH_FLATTENING: f64 = 1.0 / 298.257_223_563;
const SUN_RADIUS: f64 = 696_000.0;
const MOON_RADIUS: f64 = 1737.4;

/// Lieu sur la Terre (degrés ; nord et est positifs).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Latitude.
    pub latitude: f64,
    /// Longitude.
    pub longitude: f64,
}

/// Astre vu d'un lieu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    /// Direction sans atmosphère (unitaire ; X à l'est, Y vers le haut, Z au sud).
    pub direction: DVec3,
    /// Distance (km).
    pub distance: f64,
    /// Rayon apparent (radians), 0 pour un point.
    pub radius: f64,
}

impl Seen {
    fn new(direction: DVec3, radius: f64) -> Self {
        let distance = direction.length();
        Self {
            direction: direction / distance,
            distance,
            radius: (radius / distance).asin(),
        }
    }

    /// Hauteur (degrés) sans la réfraction, comme dans les éphémérides.
    #[must_use]
    pub fn height(&self) -> f64 {
        self.direction.y.clamp(-1.0, 1.0).asin().to_degrees()
    }

    /// Azimut (degrés, 0 au nord, 90 à l'est).
    #[must_use]
    pub fn azimuth(&self) -> f64 {
        (self.direction.x.atan2(-self.direction.z))
            .to_degrees()
            .rem_euclid(360.0)
    }

    /// Direction où on le voit, relevée par la réfraction de l'air.
    #[must_use]
    pub fn apparent(&self) -> DVec3 {
        lifted(self.direction)
    }
}

/// Réfraction (degrés) d'un astre à cette hauteur vraie (degrés), au niveau de la mer
/// (Sæmundsson, 1986). Elle s'éteint sous l'horizon, où rien ne se voit.
#[must_use]
pub fn refraction(height: f64) -> f64 {
    let h = height.max(-1.0);
    let lift = 1.02 / (h + 10.3 / (h + 5.11)).to_radians().tan() / 60.0;
    lift.max(0.0) * (1.0 + (height + 1.0).min(0.0) / 4.0).max(0.0)
}

/// Hauteur vraie d'un astre vu à cette hauteur (degrés).
#[must_use]
pub fn airless_from_apparent(height: f64) -> f64 {
    let mut h = height;
    for _ in 0..8 {
        h = height - refraction(h);
    }
    h
}

fn lifted(direction: DVec3) -> DVec3 {
    let height = direction.y.clamp(-1.0, 1.0).asin();
    let (s, c) = (height + refraction(height.to_degrees()).to_radians()).sin_cos();
    let flat = DVec3::new(direction.x, 0.0, direction.z).normalize_or_zero();
    flat * c + DVec3::Y * s
}

/// Rotation de l'équateur du jour vers le ciel d'une latitude, quand la Terre a tourné de
/// `angle` (radians) sous les étoiles.
#[must_use]
pub fn sky_turn(latitude: f64, angle: f64) -> DMat3 {
    let (sf, cf) = latitude.to_radians().sin_cos();
    let (st, ct) = angle.sin_cos();
    let east = DVec3::new(-st, ct, 0.0);
    let up = DVec3::new(cf * ct, cf * st, sf);
    let south = DVec3::new(sf * ct, sf * st, -cf);
    DMat3::from_cols(east, up, south).transpose()
}

/// L'observateur, en km depuis le centre de la Terre (équateur du jour), quand elle a tourné de
/// `angle` sous les étoiles : la lune est assez proche pour bouger d'un degré d'un lieu à l'autre.
fn standing(latitude: f64, angle: f64) -> DVec3 {
    let (s, c) = latitude.to_radians().sin_cos();
    let squash = (1.0 - EARTH_FLATTENING).powi(2);
    let k = EARTH_RADIUS / (c * c + squash * s * s).sqrt();
    DVec3::new(k * c * angle.cos(), k * c * angle.sin(), k * squash * s)
}

/// Le soleil seul, dix fois moins de calcul que [`SkyView`].
#[must_use]
pub fn sun_seen(place: Place, ut: f64) -> Seen {
    let angle = sidereal_angle(ut) + place.longitude.to_radians();
    let from_here = sun_at(ut) - standing(place.latitude, angle);
    Seen::new(sky_turn(place.latitude, angle) * from_here, SUN_RADIUS)
}

/// Tout le ciel vu d'un lieu.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkyView {
    /// Équateur du jour → repère du moteur.
    pub turn: DMat3,
    /// Équateur de l'an 2000 (catalogues) → repère du moteur.
    pub stars: DMat3,
    /// Soleil.
    pub sun: Seen,
    /// Lune.
    pub moon: Seen,
    /// Planètes, dans l'ordre de [`crate::PLANETS`].
    pub planets: [Seen; 5],
    /// De la lune vers le soleil (unitaire) : côté éclairé.
    pub moon_light: DVec3,
    /// Pôle nord de la lune.
    pub moon_pole: DVec3,
    /// Part éclairée de la lune (0 à 1).
    pub moon_lit: f64,
    /// Angle de phase de la lune (degrés, 0 : pleine).
    pub moon_phase_angle: f64,
    /// Part du soleil que la lune laisse voir (1 : pas d'éclipse).
    pub sun_shown: f64,
    /// Centre de l'ombre de la Terre, à la distance de la lune.
    pub shadow: DVec3,
    /// Rayons apparents de l'ombre et de la pénombre (radians).
    pub shadow_radii: [f64; 2],
}

impl SkyView {
    /// Ciel vu de `place` à l'instant `ut` (jour julien). `sky` peut dater d'une seconde : seule
    /// la rotation de la Terre doit être exacte.
    #[must_use]
    pub fn new(sky: &Ephemeris, place: Place, ut: f64) -> Self {
        let angle = sidereal_angle(ut) + place.longitude.to_radians();
        let turn = sky_turn(place.latitude, angle);
        let here = standing(place.latitude, angle);
        let see = |v: DVec3, radius| Seen::new(turn * (v - here), radius);
        let (sun, moon) = (see(sky.sun, SUN_RADIUS), see(sky.moon, MOON_RADIUS));
        let far = sky.moon.length();
        let (moon_drop, sun_drop) = (EARTH_RADIUS / far, EARTH_RADIUS / sky.sun.length());
        let sun_radius = SUN_RADIUS / sky.sun.length();
        // L'air de la Terre élargit son ombre de 2 %.
        let shade = |r: f64| 1.02 * (moon_drop + sun_drop + r);
        Self {
            turn,
            stars: turn * sky.from_j2000,
            sun,
            moon,
            planets: sky.planets.map(|p| see(p, 0.0)),
            moon_light: (turn * (sky.sun - sky.moon)).normalize(),
            moon_pole: turn * sky.moon_pole,
            moon_lit: sky.moon_lit(here),
            moon_phase_angle: sky.moon_phase_angle(here).to_degrees(),
            sun_shown: 1.0
                - covered(
                    sun.radius,
                    moon.radius,
                    sun.direction.angle_between(moon.direction),
                ),
            shadow: (turn * (-sky.sun.normalize() * far - here)).normalize(),
            shadow_radii: [shade(-sun_radius), shade(sun_radius)],
        }
    }

    /// Part de la lune dans l'ombre de la Terre (0 à 1) : éclipse totale à 1.
    #[must_use]
    pub fn moon_shaded(&self) -> f64 {
        covered(
            self.moon.radius,
            self.shadow_radii[0],
            self.moon.direction.angle_between(self.shadow),
        )
    }
}

/// Part d'un disque de rayon `a` cachée par un disque de rayon `b`, à `d` de distance.
fn covered(a: f64, b: f64, d: f64) -> f64 {
    if d >= a + b {
        return 0.0;
    }
    if d <= (a - b).abs() {
        return if b >= a { 1.0 } else { (b / a).powi(2) };
    }
    let slice = |r: f64, other: f64| {
        let x = ((d * d + r * r - other * other) / (2.0 * d * r)).clamp(-1.0, 1.0);
        r * r * (x.acos() - x * (1.0 - x * x).sqrt())
    };
    (slice(a, b) + slice(b, a)) / (PI * a * a)
}

/// Nom français de la phase de la lune.
#[must_use]
pub fn moon_phase_name(lit: f64, waxes: bool) -> &'static str {
    match (lit, waxes) {
        (l, _) if l < 0.015 => "nouvelle lune",
        (l, _) if l > 0.985 => "pleine lune",
        (l, true) if l < 0.45 => "premier croissant",
        (l, true) if l < 0.55 => "premier quartier",
        (_, true) => "gibbeuse croissante",
        (l, false) if l > 0.55 => "gibbeuse décroissante",
        (l, false) if l > 0.45 => "dernier quartier",
        _ => "dernier croissant",
    }
}
