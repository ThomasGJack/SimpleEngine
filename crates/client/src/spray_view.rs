//! Phase 196 : embruns. Là où une vague se brise, l'eau est jetée en l'air ; au large, un vent
//! fort arrache la crête des vagues. Chaque joueur les calcule chez lui : ils ne décident de rien.

use std::collections::BTreeMap;

use glam::{DVec2, DVec3, IVec2, Mat4, Vec2, Vec3, Vec3Swizzles};
use se_ecs::resource::Resource;
use se_render::{EmitterKind, ParticleParams, ParticleSystem, WaterSurface};

/// Côté d'une case de recherche (m).
const CELL: f64 = 6.0;
/// Cases cherchées de chaque côté de la caméra.
const REACH: i32 = 9;
/// Foyers vivants au plus, tous devant la caméra : la carte graphique calcule les gouttes de l'un
/// après l'autre.
const MOST: usize = 10;
/// Distance (m) en deçà de laquelle un foyer compte même hors du cadre : ses gouttes y entrent.
const CLOSE: f64 = 9.0;
/// Écran le plus large prévu, en part de sa hauteur.
const WIDEST: f32 = 2.4;
/// Une image sur autant refait la recherche d'une case.
const TURNS: i32 = 4;
/// Durée de vie d'une goutte (s), au plus.
const LIFE: f32 = 1.6;
/// Vent (m/s) à partir duquel les crêtes du large s'arrachent (Monahan, 1983).
const TORN: f32 = 9.0;
const GRAVITY: f32 = 9.81;

/// Un endroit qui jette, ou vient de jeter, de l'eau.
struct Splash {
    at: DVec3,
    params: ParticleParams,
    /// Dernier instant où la vague s'y brisait (s).
    seen: f64,
}

/// Ce que montre l'image, pour ne chercher les embruns que là.
#[derive(Clone, Copy)]
pub(crate) struct Gaze {
    /// Sens du regard à plat, et cosinus du plus grand écart encore à l'image.
    ahead: DVec2,
    least: f64,
}

impl Gaze {
    /// Rien si la caméra regarde trop vers le haut ou le bas pour qu'un côté sorte de l'image.
    pub(crate) fn new(forward: Vec3, fov_y: f32) -> Option<Self> {
        let flat = Vec2::new(forward.x, forward.z);
        if flat.length() < 0.8 * forward.length() {
            return None;
        }
        let ahead = flat.as_dvec2().try_normalize()?;
        let half = (WIDEST * (0.5 * fov_y).tan()).atan() + 0.2;
        (half < std::f32::consts::PI).then(|| Self {
            ahead,
            least: f64::from(half.cos()),
        })
    }

    /// `away` : place du foyer vue de l'œil (m).
    fn shows(&self, away: DVec2) -> bool {
        let far = away.length();
        far < CLOSE || away.dot(self.ahead) > self.least * far
    }
}

/// Foyers d'embruns autour de la caméra, gardés d'une image à l'autre : les gouttes déjà en
/// l'air finissent de tomber.
#[derive(Resource, Default)]
pub(crate) struct Spray {
    splashes: BTreeMap<u64, Splash>,
    turn: i32,
    last: f64,
}

impl Spray {
    /// Ajoute les embruns des mers de l'image. `eye` et les surfaces sont dans le repère de
    /// l'image, posé en `origin`. `gaze` : rien quand plusieurs caméras regardent la mer.
    pub(crate) fn show(
        &mut self,
        waters: &[WaterSurface],
        (eye, origin, gaze): (Vec3, DVec3, Option<Gaze>),
        wind: impl Fn(Vec3) -> Vec3,
        seconds: f64,
        out: &mut Vec<ParticleSystem>,
    ) {
        // Reprise après une pause ou une image isolée : tout est cherché d'un coup.
        let fresh = !(0.0..0.3).contains(&(seconds - self.last));
        if fresh {
            self.splashes.clear();
        }
        self.turn = (self.turn + 1) % TURNS;
        for water in waters {
            self.search(water, (eye, origin, gaze), fresh, seconds);
        }
        self.last = seconds;
        let from = origin + eye.as_dvec3();
        (self.splashes).retain(|_, s| {
            seconds - s.seen < f64::from(LIFE) && gaze.is_none_or(|g| g.shows((s.at - from).xz()))
        });
        for (&key, splash) in &self.splashes {
            let place = (splash.at - origin).as_vec3();
            let mut params = splash.params;
            // Une case est relue toutes les `TURNS` images.
            params.enabled = seconds - splash.seen < 0.12;
            params.wind = wind(place + Vec3::Y * 0.5);
            params.wind_above = wind(place + Vec3::Y * 8.0);
            out.push(ParticleSystem {
                key,
                transform: Mat4::from_translation(place),
                params,
            });
        }
    }

    fn search(
        &mut self,
        water: &WaterSurface,
        (eye, origin, gaze): (Vec3, DVec3, Option<Gaze>),
        fresh: bool,
        seconds: f64,
    ) {
        let Some(sea) = water.sea.as_ref().map(|s| &s.now) else {
            return;
        };
        let level = origin.y + f64::from(water.center.y);
        // De haut, une goutte ne se voit plus.
        if (f64::from(eye.y) + origin.y - level).abs() > REACH as f64 * CELL {
            return;
        }
        let half = water.size.as_dvec2() / 2.0;
        let middle = DVec2::new(
            origin.x + f64::from(water.center.x),
            origin.z + f64::from(water.center.z),
        );
        let eye = DVec2::new(origin.x + f64::from(eye.x), origin.z + f64::from(eye.z));
        let here = (eye / CELL).floor().as_ivec2();
        let storm = ((sea.wind.length() - TORN) / 11.0).clamp(0.0, 1.5);
        let mut found = Vec::new();
        for x in -REACH..=REACH {
            for z in -REACH..=REACH {
                let cell = here + IVec2::new(x, z);
                let mine = (cell.x + 2 * cell.y).rem_euclid(TURNS) == self.turn;
                if !(fresh || mine) || x * x + z * z > REACH * REACH {
                    continue;
                }
                let at = (cell.as_dvec2() + 0.5) * CELL;
                if (at - middle).abs().cmpgt(half).any() || gaze.is_some_and(|g| !g.shows(at - eye))
                {
                    continue;
                }
                let patch = sea.around(at);
                let (rise, breaking, depth) = patch.crest(Vec2::ZERO);
                // Seule la crête jette de l'eau, et il en faut assez.
                if rise < 0.12 || depth + rise < 0.2 {
                    continue;
                }
                let tall = rise > 1.5 * patch.deviation();
                let torn = if tall { storm } else { 0.0 };
                let strength = breaking.max(torn);
                if strength < 0.3 {
                    continue;
                }
                let forward = patch.point(Vec2::ZERO).velocity.with_y(0.0);
                let key = key(cell);
                let splash = Splash {
                    at: DVec3::new(at.x, level + f64::from(rise), at.y),
                    params: thrown(rise, strength, forward, key as u32),
                    seen: seconds,
                };
                let far = (at - eye).length() as f32;
                found.push((rise * strength / (5.0 + far), key, splash));
            }
        }
        // Les plus gros et les plus proches d'abord.
        found.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        for (_, key, splash) in found {
            if self.splashes.len() < MOST || self.splashes.contains_key(&key) {
                self.splashes.insert(key, splash);
            }
        }
    }
}

/// Identifiant stable du foyer d'une case, hors de ceux des entités.
fn key(cell: IVec2) -> u64 {
    0xE5B0_0000_0000_0000
        | (u64::from(cell.x as u32 & 0xFF_FFFF) << 24)
        | u64::from(cell.y as u32 & 0xFF_FFFF)
}

/// L'eau jetée par une crête haute de `rise` mètres qui avance à `forward` m/s.
fn thrown(rise: f32, strength: f32, forward: Vec3, seed: u32) -> ParticleParams {
    // Une gerbe monte d'environ la moitié de la vague qui la jette.
    let up = (GRAVITY * rise).sqrt();
    let launch = forward + Vec3::Y * up;
    let size = (0.05 + 0.07 * rise).min(0.35);
    ParticleParams {
        max_particles: 900,
        rate: (700.0 * rise * strength).min(550.0),
        lifetime: [0.5, LIFE],
        speed: [0.4 * launch.length(), launch.length()],
        direction: launch.normalize_or(Vec3::Y),
        spread: 24.0,
        gravity: Vec3::NEG_Y * GRAVITY,
        drag: 1.4,
        turbulence: 0.6,
        shape: EmitterKind::Disk,
        radius: CELL as f32 * 0.6,
        size: [0.4 * size, 1.8 * size],
        color_start: [0.95, 0.97, 1.0, 0.6],
        color_end: [0.95, 0.97, 1.0, 0.0],
        additive: false,
        lit: true,
        streak: 0.03,
        soft: 0.2,
        veil: true,
        seed,
        ..ParticleParams::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spray_is_only_sought_where_the_camera_looks() {
        let fov = 60f32.to_radians();
        let gaze = Gaze::new(Vec3::new(0.0, -0.2, -1.0), fov).unwrap();
        assert!(gaze.shows(DVec2::new(0.0, -40.0)));
        // Le bord d'un écran très large : 54 degrés.
        assert!(gaze.shows(DVec2::from_angle((-90f64 + 54.0).to_radians()) * 40.0));
        assert!(!gaze.shows(DVec2::new(0.0, 40.0)));
        // Tout près, les gouttes entrent dans l'image de n'importe où.
        assert!(gaze.shows(DVec2::new(0.0, 5.0)));
        assert!(Gaze::new(Vec3::NEG_Y, fov).is_none());
    }
}
