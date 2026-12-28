//! Phase 211 — astres du ciel : ce que l'image en montre, et la lumière qu'ils donnent la nuit.
//!
//! Les étoiles sont rangées une fois pour toutes dans les cases d'un cube : un pixel du ciel ne
//! lit que celles de sa case. Elles se dessinent ainsi avec le ciel, dans le même appel, derrière
//! les nuages et dans les reflets, sans rien ajouter le jour.

use std::sync::LazyLock;

use glam::{Mat3, Quat, Vec2, Vec3};
use se_astro::stars;

/// Cases par côté d'une face du cube, et étoiles gardées par case (les plus brillantes).
const CELLS: usize = 64;
const PER_CELL: usize = 9;
/// Marge d'une case : une étoile y est rangée aussi si sa tache peut y déborder.
const MARGIN: f32 = 0.006;
/// Côté d'une des six faces de la voie lactée, sur le même cube que les étoiles.
const MILKY_WAY: usize = 144;
const MOON_MAP: usize = 128;
/// Taille de la carte (pixels).
const MAP: (usize, usize) = (4 * MILKY_WAY, 6 * CELLS + 2 * MILKY_WAY);
const _: () = assert!(CELLS * PER_CELL == MAP.0);

/// Éclairement (lux) de la pleine lune haute dans le ciel.
const FULL_MOON: f32 = 0.25;
/// Ce qu'elle vaut dans l'échelle de la scène : l'œil s'habitue au noir, et l'image avec lui.
const FULL_MOON_LIGHT: f32 = 0.08;
/// Nuit sans lune, à la campagne : étoiles et lueur de la haute atmosphère (lux).
const DARK_NIGHT: f32 = 0.0012;
/// Ciel d'une métropole : ce qu'il ajoute au sol (lux).
const TOWN_NIGHT: f32 = 0.05;
/// Bleu nuit du ciel sous la pleine lune.
const MOONLIT_AIR: Vec3 = Vec3::new(0.004, 0.006, 0.014);

/// Planète, ou tout autre point brillant.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PlanetPoint {
    /// Direction (unitaire).
    pub direction: Vec3,
    /// Éclairement hors de l'air (lux).
    pub lux: f32,
    /// Indice de couleur B−V.
    pub color_index: f32,
}

/// Lune.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoonLook {
    /// Direction (unitaire).
    pub direction: Vec3,
    /// Rayon apparent (radians).
    pub radius: f32,
    /// Son pôle nord.
    pub north: Vec3,
    /// De la lune vers le soleil (unitaire).
    pub to_sun: Vec3,
    /// Couleur de son sol.
    pub color: Vec3,
    /// Éclairement face à elle, hors de l'air (lux).
    pub lux: f32,
    /// Ombre de la Terre : centre vu depuis la lune (radians, monde), rayon de l'ombre et de la
    /// pénombre. Rayon nul : pas d'éclipse.
    pub shadow: (Vec3, [f32; 2]),
}

/// Étoile filante en cours.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meteor {
    /// Où elle s'allume et où elle s'éteint (directions).
    pub path: [Vec3; 2],
    /// Avancement (0 à 1,6 : la traînée s'éteint après la tête).
    pub progress: f32,
    /// Magnitude.
    pub magnitude: f32,
}

/// Astres d'une image.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heavens {
    /// Équateur de l'an 2000 → monde.
    pub stars: Mat3,
    /// Éclat des étoiles (1 : le vrai).
    pub starlight: f32,
    /// Planètes.
    pub planets: [PlanetPoint; 5],
    /// Lunes.
    pub moons: [Option<MoonLook>; 2],
    /// Rayon apparent du soleil (radians).
    pub sun_radius: f32,
    /// Couleur et force du soleil : blanc pour le nôtre, assombri par une éclipse.
    pub sun_tint: Vec3,
    /// Lumière des villes (0 à 1).
    pub town: f32,
    /// `true` : la lumière de la nuit est celle de ces lunes. Sinon, un clair de lune constant.
    pub measured: bool,
    /// Étoile filante.
    pub meteor: Option<Meteor>,
}

impl Default for Heavens {
    /// Une belle nuit d'été sous nos latitudes, sans lune dessinée.
    fn default() -> Self {
        // Mi-juillet à minuit, 46° nord : le Triangle d'été au-dessus de la tête.
        let turn = se_astro::sky_turn(46.0, 293f64.to_radians());
        Self {
            stars: turn.as_mat3(),
            starlight: 1.0,
            planets: [PlanetPoint::default(); 5],
            moons: [None; 2],
            sun_radius: OLD_SUN_RADIUS,
            sun_tint: Vec3::ONE,
            town: 0.0,
            measured: false,
            meteor: None,
        }
    }
}

/// Disque du soleil des ciels sans lieu réel, plus grand que le vrai (0,51° de rayon).
pub const OLD_SUN_RADIUS: f32 = 0.008_944;

/// Lumière de la nuit, dans l'échelle de la scène.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Night {
    /// Lumière de la lune : direction vers elle, couleur, intensité face à elle.
    pub moon: Option<(Vec3, Vec3, f32)>,
    /// Lueur du ciel.
    pub air: Vec3,
    /// Lueur de la ville à l'horizon.
    pub town: Vec3,
    /// Luminance d'un astre d'un lux qui couvrirait un stéradian.
    pub gain: f32,
}

/// Part de la lumière d'un astre qui traverse l'air, selon le sinus de sa hauteur.
fn through_air(up: f32) -> f32 {
    let up = up.max(0.0);
    (-0.15 / (up + 0.025 * (-11.0 * up).exp())).exp()
}

impl Heavens {
    /// `scale` : voir [`super::Sky::scale`].
    pub(super) fn night(&self, scale: f32) -> Night {
        let unit = FULL_MOON_LIGHT / FULL_MOON * scale;
        if !self.measured {
            return Night {
                moon: Some((
                    Vec3::new(-0.3, 1.0, -0.2),
                    Vec3::new(0.6, 0.7, 1.0),
                    0.08 * scale,
                )),
                air: MOONLIT_AIR * scale,
                town: Vec3::ZERO,
                gain: unit * 3.0,
            };
        }
        let mut best: Option<(Vec3, Vec3, f32)> = None;
        let mut ground = 0.0;
        for moon in self.moons.iter().flatten() {
            let up = moon.direction.y;
            if up <= 0.0 {
                continue;
            }
            // Une lune qui se lève n'éclaire pas d'un coup.
            let lux = moon.lux * through_air(up) * (up * 20.0).min(1.0);
            ground += lux * up;
            if best.is_none_or(|b| b.2 < lux) {
                let color = Vec3::new(0.6, 0.7, 1.0) * moon.color;
                best = Some((moon.direction, color, lux));
            }
        }
        let town = TOWN_NIGHT * self.town.clamp(0.0, 1.0);
        let total = ground + town + DARK_NIGHT;
        // Plus il fait noir, plus l'œil s'ouvre, sans jamais tout rattraper. Sous une lune géante,
        // il se referme.
        let need = FULL_MOON / total;
        let open = need.powf(if need > 1.0 { 0.5 } else { 0.85 }).min(16.0);
        let dark = Vec3::new(0.88, 1.0, 1.35) * (2.2 * DARK_NIGHT / std::f32::consts::PI * unit);
        let lamps = Vec3::new(1.15, 0.97, 0.8) * (town / std::f32::consts::PI * unit);
        Night {
            moon: best.map(|(d, c, lux)| (d, c, lux * unit * open)),
            air: (MOONLIT_AIR * (ground / FULL_MOON * scale) + dark + lamps * 0.6) * open,
            town: lamps * 2.5 * open,
            gain: unit * open,
        }
    }
}

/// Force du soleil sous laquelle une éclipse compte comme totale : ciel sombre et couronne.
const ECLIPSE: f32 = 0.02;

/// Fondu du crépuscule : 0 quand le soleil est à 1° au-dessus de l'horizon, 1 à 12° dessous.
/// L'œil gagne alors un facteur 10 000 : Vénus d'abord, les étoiles faibles en dernier.
pub(super) fn dusk(sky: &super::Sky) -> f32 {
    let down = ((0.017 - sky.to_sun().y) / 0.225).clamp(0.0, 1.0);
    // Éclipse totale : les planètes et les étoiles vives sortent en plein jour.
    let hidden = 0.5 * (1.0 - sky.sun_tint().max_element() / ECLIPSE).clamp(0.0, 1.0);
    down.max(hidden).max(sky.vacuum.clamp(0.0, 1.0))
}

/// Un écran n'a ni le noir ni la finesse de l'œil : les points et la voie lactée y sont renforcés
/// pour que les étoiles à la limite de l'œil nu restent à la limite de l'image.
const POINTS: f32 = 22.0;
const PER_LUX_BY_DAY: f32 = 3.4 / 100_000.0;

/// Bleu du crépuscule : la haute atmosphère, encore au soleil, éclaire tout le ciel. L'œil s'ouvre
/// en même temps que le jour baisse : elle reste claire jusque vers 6° sous l'horizon.
pub(super) fn blue_hour(sky: &super::Sky) -> Vec3 {
    let down = -sky.to_sun().y;
    let come = ((down + 0.02) / 0.09).clamp(0.0, 1.0);
    let gone = ((down - 0.07) / 0.17).clamp(0.0, 1.0);
    let low = come * come * (3.0 - 2.0 * come) * (1.0 - gone).powi(3);
    let hidden = (1.0 - sky.sun_tint().max_element() / ECLIPSE).clamp(0.0, 1.0);
    let power = low.max(if down < 0.0 { 0.5 * hidden } else { 0.0 });
    Vec3::new(0.019, 0.037, 0.085) * power * (1.0 - sky.vacuum.clamp(0.0, 1.0))
}

/// Luminance donnée à un astre d'un lux par stéradian ; 0 en plein jour.
pub(super) fn star_light(sky: &super::Sky) -> f32 {
    let dusk = dusk(sky);
    if dusk <= 0.0 {
        return 0.0;
    }
    let by_day = PER_LUX_BY_DAY * sky.scale();
    by_day * (sky.night_light().gain / by_day).powf(dusk.powf(0.7))
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MoonUniform {
    at: [f32; 4],
    north: [f32; 4],
    lit: [f32; 4],
    color: [f32; 4],
    shadow: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct HeavensUniform {
    turn: [[f32; 4]; 3],
    town: [f32; 4],
    planets: [[f32; 4]; 5],
    planet_colors: [[f32; 4]; 2],
    planet_rows: [[f32; 4]; 3],
    moons: [MoonUniform; 2],
    meteor: [[f32; 4]; 2],
}

/// Aplatissement d'un disque à cette hauteur : la réfraction relève plus son bord bas.
pub(super) fn squash(up: f32) -> f32 {
    let h = f64::from(up.clamp(-1.0, 1.0)).asin().to_degrees();
    let true_height = se_astro::airless_from_apparent(h);
    let slope =
        (se_astro::refraction(true_height + 0.25) - se_astro::refraction(true_height - 0.25)) / 0.5;
    ((1.0 + slope) as f32).clamp(0.5, 1.0)
}

impl HeavensUniform {
    /// Une lune est à dessiner, de jour comme de nuit.
    pub(super) fn has_moon(&self) -> bool {
        self.moons.iter().any(|m| m.at[3] > 0.0)
    }

    /// `pixel` : angle d'un pixel (radians) ; `space` : 1 hors de l'air.
    pub(super) fn new(sky: &super::Sky, pixel: f32) -> Self {
        let look = sky.heavens.unwrap_or_default();
        let night = sky.night_light();
        let scale = sky.scale();
        let dusk = dusk(sky);
        let light = star_light(sky);
        // L'œil ouvert dans le noir profite surtout aux étoiles faibles.
        let gain = light * POINTS
            / (night.gain / (FULL_MOON_LIGHT / FULL_MOON * scale))
                .max(1.0)
                .sqrt();
        // Un ciel simple couvert cache ses étoiles : ses nuages ne sont pas tous dessinés.
        let clear = if sky.living {
            1.0
        } else {
            1.0 - sky.cloud_cover.clamp(0.0, 1.0)
        };
        let to_stars = look.stars.transpose();
        let row = |k: usize, w: f32| to_stars.row(k).extend(w).to_array();
        let moon = |m: &Option<MoonLook>| {
            let Some(m) = m else {
                return bytemuck::Zeroable::zeroed();
            };
            let north = (m.north - m.direction * m.north.dot(m.direction))
                .normalize_or(m.direction.any_orthonormal_vector());
            // De jour, la lune a sa vraie luminance (2500 cd/m²). De nuit, elle éblouirait : elle
            // garde juste assez d'éclat pour montrer ses mers.
            let shine = scale * 0.085 * (0.5_f32 / 0.085).powf(dusk);
            let lit = 0.5 * (1.0 - m.direction.dot(m.to_sun));
            MoonUniform {
                at: m.direction.extend(m.radius).to_array(),
                north: north.extend(squash(m.direction.y)).to_array(),
                lit: m.to_sun.extend(shine).to_array(),
                // La Terre, pleine quand la lune est nouvelle, éclaire son côté nuit.
                color: m.color.extend(0.004 * lit.max(0.0) * dusk).to_array(),
                shadow: m.shadow.0.extend(m.shadow.1[0]).to_array(),
            }
        };
        let eclipse = (look.moons.iter().flatten())
            .map(|m| m.shadow.1[1] - m.shadow.1[0])
            .fold(1e-4, f32::max);
        let meteor = look.meteor.map_or([[0.0; 4]; 2], |m| {
            let lux = se_astro::lux_of_magnitude(f64::from(m.magnitude)) as f32;
            // Étalée le long de son trait plutôt que sur un point.
            let bright = lux * gain * clear * 60.0;
            [
                m.path[0].extend(bright).to_array(),
                m.path[1].extend(m.progress).to_array(),
            ]
        });
        let colors = look.planets.map(|p| p.color_index);
        let glow = look.moons.map(|m| {
            m.map_or(0.0, |m| {
                let up = m.direction.y;
                m.lux * through_air(up) * (up * 20.0).clamp(0.0, 1.0) * light
            })
        });
        let level = sky.night() * dusk * (1.0 - sky.vacuum.clamp(0.0, 1.0));
        // En plein jour, sans lune ni éclipse, le shader ne regarde que le disque du soleil.
        let busy = if look.sun_tint.max_element() < ECLIPSE {
            2.0
        } else if light > 0.0 || level > 0.0 || look.moons.iter().flatten().any(|m| m.radius > 0.0)
        {
            1.0
        } else {
            0.0
        };
        let axis = |k: usize| [0, 1, 2, 3].map(|i: usize| look.planets[i].direction[k]);
        Self {
            turn: [
                row(
                    0,
                    gain * clear * look.starlight
                        / (STORED * (1.0 + 4.0 * look.town.clamp(0.0, 1.0))),
                ),
                row(1, pixel),
                row(2, sky.time.rem_euclid(3600.0)),
            ],
            town: (night.town * level).extend(eclipse).to_array(),
            planets: (look.planets).map(|p| p.direction.extend(p.lux * gain * clear).to_array()),
            planet_colors: [
                [colors[0], colors[1], colors[2], colors[3]],
                [colors[4], glow[0], glow[1], busy],
            ],
            planet_rows: [axis(0), axis(1), axis(2)],
            moons: [moon(&look.moons[0]), moon(&look.moons[1])],
            meteor,
        }
    }
}

/// WGSL des astres, derrière `common.wgsl`.
pub(crate) fn source() -> String {
    include_str!("heavens.wgsl")
        .replace("STAR_CELLS", &CELLS.to_string())
        .replace("STARS_PER_CELL", &PER_CELL.to_string())
        .replace("MILKY_SIDE", &MILKY_WAY.to_string())
}

// --- Carte des étoiles, de la voie lactée et de la lune -------------------------------------

/// Face du cube et place sur cette face (−1 à 1), comme dans le shader.
fn on_cube(d: Vec3) -> (usize, Vec2) {
    let a = d.abs();
    let (face, p) = if a.y >= a.x && a.y >= a.z {
        (2, Vec3::new(d.z, d.x, d.y))
    } else if a.z > a.x {
        (4, d)
    } else {
        (0, Vec3::new(d.y, d.z, d.x))
    };
    (face + usize::from(p.z < 0.0), p.truncate() / p.z.abs())
}

fn write_stars(map: &mut [[f32; 4]]) {
    let mut filled = vec![0u8; 6 * CELLS * CELLS];
    let side = 2.0 / CELLS as f32;
    for star in stars::catalogue() {
        let (face, uv) = on_cube(star.direction.as_vec3());
        let lux = se_astro::lux_of_magnitude(f64::from(star.magnitude)) as f32;
        let cell = |v: f32| (((v + 1.0) / side).floor().max(0.0) as usize).min(CELLS - 1);
        for y in cell(uv.y - MARGIN)..=cell(uv.y + MARGIN) {
            for x in cell(uv.x - MARGIN)..=cell(uv.x + MARGIN) {
                let count = &mut filled[(face * CELLS + y) * CELLS + x];
                // Le catalogue va de la plus brillante à la plus faible : seules celles-ci manquent.
                if usize::from(*count) < PER_CELL {
                    let center = (Vec2::new(x as f32, y as f32) + 0.5) * side - 1.0;
                    let at = (face * CELLS + y) * MAP.0 + x * PER_CELL + usize::from(*count);
                    let off = uv - center;
                    map[at] = [off.x, off.y, lux * STORED, star.color_index];
                    *count += 1;
                }
            }
        }
    }
}

/// Les lux des étoiles sont trop petits pour des nombres de 16 bits : ils sont multipliés.
const STORED: f32 = 1.0e6;

/// Hasard lisse en 3D (0 à 1).
fn noise(p: Vec3) -> f32 {
    let i = p.floor();
    let f = p - i;
    let f = f * f * (3.0 - 2.0 * f);
    let hash = |c: Vec3| {
        let c = (i + c).as_ivec3();
        let mut h = (c.x as u32).wrapping_mul(0x9E37_79B1)
            ^ (c.y as u32).wrapping_mul(0x85EB_CA77)
            ^ (c.z as u32).wrapping_mul(0xC2B2_AE3D);
        h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        (h ^ (h >> 13)) as f32 / u32::MAX as f32
    };
    let mut sum = 0.0;
    for k in 0..8 {
        let c = Vec3::new((k & 1) as f32, ((k >> 1) & 1) as f32, (k >> 2) as f32);
        let w = (Vec3::ONE - c) * (Vec3::ONE - f) + c * f;
        sum += w.x * w.y * w.z * hash(c);
    }
    sum
}

/// Luminance (cd/m², rouge vert bleu) de la voie lactée dans la direction galactique `d` :
/// étoiles d'un disque et d'un bulbe, éteintes par la poussière du plan.
fn milky_way(d: Vec3) -> Vec3 {
    // Kiloparsecs, le soleil à 8,2 du centre et 20 pc au-dessus du plan.
    let from = Vec3::new(-8.2, 0.0, 0.02);
    let (mut light, mut tau) = (Vec3::ZERO, 0.0f32);
    let mut s = 0.05;
    while s < 18.0 && tau < 6.0 {
        let step = s * 0.16;
        let p = from + d * (s + 0.5 * step);
        s += step;
        // Le plan ondule : les nuages sombres passent au-dessus, puis au-dessous.
        let wave = (noise(p * 0.9 + 17.0) - 0.5) * 0.16;
        let (r, z) = (p.truncate().length(), p.z.abs());
        if z > 2.5 {
            break;
        }
        let disc = (-(r - 8.2) / 2.6 - z / 0.3).exp();
        let bar = Quat::from_rotation_z(-0.47) * p;
        let bulge = 9.0 * (-(bar / Vec3::new(1.5, 0.7, 0.5)).length() * 1.6).exp();
        if z < 0.5 {
            // Nuages sombres : la poussière est en paquets, surtout près de nous.
            let clump = noise(p * 2.6 + 3.0) * 0.5 + noise(p * 8.0) * 0.3 + noise(p * 25.0) * 0.2;
            let clump = ((clump - 0.44) * 9.0).clamp(0.05, 3.2);
            let off = (p.z - wave).abs();
            tau += 1.2 * step * clump * (-(r.max(3.0) - 8.2) / 3.5 - off / 0.09).exp();
        }
        let seen = Vec3::new(-0.83 * tau, -tau, -1.24 * tau).exp();
        light +=
            (Vec3::new(1.0, 0.98, 1.0) * disc + Vec3::new(1.25, 0.97, 0.7) * bulge) * seen * step;
    }
    // Amas et nuages d'étoiles.
    light *= 0.55 + 0.5 * noise(d * 14.0) + 0.4 * noise(d * 41.0);
    // Les deux Nuages de Magellan, galaxies voisines.
    let cloud = |l: f32, b: f32, size: f32, power: f32| {
        let (l, b) = (l.to_radians(), b.to_radians());
        let c = Vec3::new(b.cos() * l.cos(), b.cos() * l.sin(), b.sin());
        power * (-(d - c).length() / size.to_radians()).exp()
    };
    let far = cloud(280.5, -32.9, 1.8, 5.0) + cloud(302.8, -44.3, 0.9, 3.0);
    (light + Vec3::splat(far)) * 1.15e-4
}

/// La voie lactée n'éblouit pas : elle garde tout ce que l'œil ouvert dans le noir lui donne.
const MILKY_BOOST: f32 = 2.4;

/// Équateur de l'an 2000 → coordonnées galactiques.
const GALAXY: Mat3 = Mat3::from_cols(
    Vec3::new(-0.054_875_6, 0.494_109_4, -0.867_666_1),
    Vec3::new(-0.873_437_1, -0.444_829_6, -0.198_076_4),
    Vec3::new(-0.483_835, 0.746_982_2, 0.455_983_8),
);

/// Direction d'une place de la face `face` : l'inverse de [`on_cube`].
fn from_cube(face: usize, uv: Vec2) -> Vec3 {
    let z = if face % 2 == 1 { -1.0 } else { 1.0 };
    match face / 2 {
        0 => Vec3::new(z, uv.x, uv.y),
        1 => Vec3::new(uv.y, z, uv.x),
        _ => uv.extend(z),
    }
    .normalize()
}

fn write_milky_way(map: &mut [[f32; 4]]) {
    for face in 0..6 {
        let corner = (face % 4 * MILKY_WAY, 6 * CELLS + face / 4 * MILKY_WAY);
        for y in 0..MILKY_WAY {
            for x in 0..MILKY_WAY {
                // Les bords de deux faces voisines sont les mêmes points : aucune couture.
                let uv = Vec2::new(x as f32, y as f32) * 2.0 / (MILKY_WAY - 1) as f32 - 1.0;
                // Un lux par stéradian vaut un candela par mètre carré.
                let c = milky_way(GALAXY * from_cube(face, uv)) * (STORED * MILKY_BOOST);
                map[(corner.1 + y) * MAP.0 + corner.0 + x] = c.extend(0.0).to_array();
            }
        }
    }
}

/// Mers de la lune : longitude, latitude et rayon (degrés), part de lumière perdue.
const SEAS: [[f32; 4]; 19] = [
    [-57.0, 18.0, 24.0, 0.42],
    [-52.0, -2.0, 18.0, 0.4],
    [-45.0, 42.0, 12.0, 0.3],
    [-15.6, 33.0, 17.0, 0.42],
    [17.5, 28.0, 10.5, 0.42],
    [31.0, 8.5, 13.0, 0.48],
    [25.0, 1.0, 9.0, 0.44],
    [51.0, -8.0, 12.0, 0.4],
    [55.0, 2.0, 7.0, 0.36],
    [34.0, -15.0, 6.5, 0.4],
    [59.0, 17.0, 7.5, 0.46],
    [-17.0, -21.0, 11.0, 0.36],
    [-39.0, -24.0, 7.5, 0.42],
    [-23.0, -10.0, 8.0, 0.32],
    [4.0, 13.0, 4.5, 0.32],
    [0.0, 57.0, 7.0, 0.26],
    [-30.0, 57.0, 7.0, 0.26],
    [28.0, 56.0, 6.0, 0.24],
    [-68.0, -5.0, 3.0, 0.4],
];
/// Cratères clairs et leurs rayons : longitude, latitude, portée (degrés), éclat.
const RAYS: [[f32; 4]; 5] = [
    [-11.4, -43.3, 26.0, 0.42],
    [-20.1, 9.6, 9.0, 0.34],
    [-38.0, 8.1, 6.0, 0.28],
    [-47.4, 23.7, 4.0, 0.5],
    [61.0, -8.9, 6.0, 0.25],
];

fn write_moon(map: &mut [[f32; 4]]) {
    let point = |l: f32, b: f32| {
        let (l, b) = (l.to_radians(), b.to_radians());
        Vec3::new(b.cos() * l.sin(), b.sin(), b.cos() * l.cos())
    };
    let seas = SEAS.map(|[l, b, r, k]| (point(l, b), r, k));
    let rays = RAYS.map(|[l, b, r, k]| (point(l, b), r, k));
    for y in 0..MOON_MAP {
        for x in 0..MOON_MAP {
            let half = MOON_MAP as f32 * 0.5;
            let mut p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) / half - 1.0;
            p.y = -p.y;
            p *= (1.0 / p.length().max(1e-4)).min(1.0);
            let n = p.extend((1.0 - p.length_squared()).max(0.0).sqrt());
            // Bords irréguliers des mers.
            let ragged = (noise(n * 6.0 + 9.0) - 0.5) * 9.0 + (noise(n * 17.0) - 0.5) * 5.0;
            let mut bright = 1.0f32;
            let mut sea = 1.0f32;
            for (c, r, k) in &seas {
                let off = n.dot(*c).clamp(-1.0, 1.0).acos().to_degrees() + ragged - r;
                sea = sea.min(1.0 - k * (0.5 - off / 5.0).clamp(0.0, 1.0));
            }
            bright *= sea * (0.88 + 0.24 * noise(n * 24.0 + 5.0));
            for (c, r, k) in &rays {
                let off = n.dot(*c).clamp(-1.0, 1.0).acos().to_degrees();
                let turn = (n - *c).normalize_or_zero() * 5.0;
                bright += k * (-off / (r * 0.35)).exp() * (0.55 + 0.9 * noise(turn + 40.0));
            }
            map[(6 * CELLS + MILKY_WAY + y) * MAP.0 + 2 * MILKY_WAY + x] = [bright, 0.0, 0.0, 0.0];
        }
    }
}

/// Carte complète, calculée une fois.
static SKY_MAP: LazyLock<Vec<[f32; 4]>> = LazyLock::new(|| {
    let mut map = vec![[0.0; 4]; MAP.0 * MAP.1];
    write_stars(&mut map);
    write_milky_way(&mut map);
    write_moon(&mut map);
    map
});

/// Prépare la carte à côté du jeu, pour ne pas ralentir la première nuit.
pub(super) fn prepare_map() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        // Sans fil disponible, elle sera calculée au premier besoin.
        let _ = std::thread::Builder::new()
            .name("étoiles".to_owned())
            .spawn(|| LazyLock::force(&SKY_MAP).len());
    }
}

/// Texture de la carte, encore vide.
pub(super) fn map_texture(device: &wgpu::Device) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("se_render.heavens_map"),
        size: wgpu::Extent3d {
            width: MAP.0 as u32,
            height: MAP.1 as u32,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba16Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

/// Nombre de 16 bits ; ceux de la carte sont tous à sa portée, les plus petits deviennent 0.
fn to_half(v: f32) -> u16 {
    let bits = v.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    // Arrondi au plus proche, puis exposant décalé de 127 à 15.
    let body = (bits & 0x7FFF_FFFF) + 0x1000;
    match body {
        ..0x3880_0000 => sign,
        0x4780_0000.. => sign | 0x7BFF,
        _ => sign | ((body - 0x3800_0000) >> 13) as u16,
    }
}

/// Remplit la texture.
pub(super) fn upload(queue: &wgpu::Queue, texture: &wgpu::Texture) {
    let half: Vec<[u16; 4]> = (SKY_MAP.iter()).map(|t| t.map(to_half)).collect();
    queue.write_texture(
        texture.as_image_copy(),
        bytemuck::cast_slice(&half),
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(MAP.0 as u32 * 8),
            rows_per_image: None,
        },
        texture.size(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halves_are_right() {
        for (v, bits) in [
            (0.0, 0),
            (1.0, 0x3C00),
            (-2.0, 0xC000),
            (0.02, 0x251F),
            (100.0, 0x5640),
        ] {
            assert_eq!(to_half(v), bits, "{v}");
        }
    }

    /// Aucune case ne déborde d'étoiles visibles, et chacune est rangée où le shader la cherche.
    #[test]
    fn every_star_is_in_its_cell() {
        let mut map = vec![[0.0; 4]; MAP.0 * MAP.1];
        write_stars(&mut map);
        let side = 2.0 / CELLS as f32;
        let mut lost = 0;
        for star in stars::catalogue() {
            let (face, uv) = on_cube(star.direction.as_vec3());
            let cell = ((uv + 1.0) / side)
                .floor()
                .clamp(Vec2::ZERO, Vec2::splat(CELLS as f32 - 1.0));
            let off = uv - ((cell + 0.5) * side - 1.0);
            let at = (face * CELLS + cell.y as usize) * MAP.0 + cell.x as usize * PER_CELL;
            let found = map[at..at + PER_CELL]
                .iter()
                .any(|t| (Vec2::new(t[0], t[1]) - off).length() < 1e-4 && t[2] > 0.0);
            lost += usize::from(!found && star.magnitude < 6.0);
        }
        assert_eq!(lost, 0);
    }

    #[test]
    fn the_cube_goes_there_and_back() {
        for face in 0..6 {
            let uv = Vec2::new(0.3, -0.7);
            let (back, at) = on_cube(from_cube(face, uv));
            assert!(back == face && at.distance(uv) < 1e-5, "face {face}");
        }
    }

    #[test]
    fn the_milky_way_shines_toward_its_center() {
        // Moyenne d'une région : un point isolé peut tomber sur un nuage sombre.
        let around = |l: f32, b: f32| {
            let mut sum = 0.0;
            for x in -8..=8 {
                for y in -4..=4 {
                    let l = (l + x as f32 * 3.0).to_radians();
                    let b = (b + y as f32 * 2.5).to_radians();
                    sum += milky_way(Vec3::new(b.cos() * l.cos(), b.cos() * l.sin(), b.sin())).y;
                }
            }
            sum / (17 * 9) as f32
        };
        let (center, edge, pole) = (around(0.0, 0.0), around(180.0, 0.0), around(0.0, 80.0));
        println!("centre {center:.2e}, anticentre {edge:.2e}, pôle {pole:.2e}");
        let started = std::time::Instant::now();
        LazyLock::force(&SKY_MAP);
        println!("carte en {:?}", started.elapsed());
        assert!(center > 1.5 * edge);
        assert!(edge > 2.0 * pole);
    }
}
