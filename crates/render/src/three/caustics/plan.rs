//! Choix des surfaces vers lesquelles des photons partent : celles qui dévient la lumière, assez
//! grandes à l'écran pour que leur effet se voie. Une scène qui n'en montre aucune ne coûte rien.

use std::collections::HashMap;

use glam::{Mat4, Vec2, Vec3};

use super::{
    CASTS_LAMPS, CASTS_SUN, CausticScene, JOB_WATER, Job, JobRaw, MOST_JOBS, MOST_WATERS, WaterRaw,
};
use crate::three::cull::{Frustum, Side, Sphere};
use crate::three::lighting::PointLight;
use crate::three::nature::{TankSurface, WaterSurface};

/// Lampes lancées en photons par l'image de référence et par « ultra » ; au-delà, leur lumière
/// traverse le verre tout droit.
pub(crate) const REFERENCE_LAMPS: usize = 8;
/// En « haute », seules les deux plus fortes lampes d'un point ont une ombre par rayons.
pub(crate) const REALTIME_LAMPS: usize = 2;
/// Angle (rad) sous lequel une surface est trop petite pour que sa tache de lumière se voie.
const SMALLEST: f32 = 0.004;
/// La tache d'un objet reste à moins de tant de ses rayons.
const THROW: f32 = 12.0;
/// Une lampe si proche est dans l'objet : une ampoule, un globe. Sa lumière en sort tout droit.
const LAMP_CASE: f32 = 0.3;
/// Lignes lues par `water_lets` : la fenêtre, deux par étendue, puis ce que chacune absorbe.
pub(crate) const WATER_ROWS: usize = 1 + 3 * MOST_WATERS;

/// Surface qui dévie la lumière.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Caster {
    pub sphere: Sphere,
    /// [`CASTS_SUN`] et [`CASTS_LAMPS`].
    pub flags: u32,
}

/// Objet à examiner : son rang et son maillage, la boule qui le contient, et la part de sa surface qui
/// dévie la lumière.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bender {
    pub key: (u32, usize),
    pub sphere: Sphere,
    pub share: f32,
}

/// Image à préparer.
pub(crate) struct PlanInput<'a> {
    pub surfaces: Vec<Bender>,
    pub water: &'a [WaterSurface],
    pub tanks: &'a [TankSurface],
    /// Éclairement du soleil (0 : couché, ou sans ombre par rayons).
    pub sun: f32,
    /// Sens de sa lumière.
    pub sun_dir: Vec3,
    pub lamps: Vec<&'a PointLight>,
    pub most_lamps: usize,
    pub eye: Vec3,
    pub forward: Vec3,
    /// `None` : garder aussi ce que la caméra ne voit pas (image de référence).
    pub view: Option<Mat4>,
    pub wind: Vec2,
    pub origin: Vec3,
    pub time: f32,
}

/// Surfaces retenues pour une image.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CausticPlan {
    pub casters: HashMap<(u32, usize), Caster>,
    waters: Vec<WaterRaw>,
    window: [f32; 4],
    sun: f32,
    /// Lampes : numéro parmi celles de la scène des rayons, place, intensité.
    lamps: Vec<(u32, Vec3, f32)>,
    eye: Vec3,
    wind: [f32; 2],
    origin: Vec3,
    time: f32,
}

fn water_raw(w: &WaterSurface) -> Option<WaterRaw> {
    // Les photons connaissent les rides d'une étendue, pas les vagues d'une mer réelle (phase 196) :
    // celle-ci garde la lumière dansante de son dessin.
    if w.flowing.is_some() || w.ice > 0.0 || w.living_sea().is_some() || !w.look.is_clear() {
        return None;
    }
    Some(WaterRaw {
        center: w.center.extend(w.look.ior()).to_array(),
        size: [w.size.x, w.depth.max(0.01), w.size.y, 0.0],
        flow: [
            w.flow.x,
            w.flow.y,
            w.wave_height.max(0.0),
            f32::from(u8::from(w.river)),
        ],
        sigma: sigma_row(w.look.absorption(w.depth)),
    })
}

/// Fond d'une cuve de verre (m) : il sépare le liquide de ce qui porte la cuve.
const GLASS_BOTTOM: f32 = 0.003;

/// Une cuve est prise pour un seul liquide, celui du dessus : la lumière du soleil y entre.
fn tank_raw(t: &TankSurface) -> Option<WaterRaw> {
    let top = t.layers.last().filter(|l| l.look.is_clear())?;
    let height = top.top.min(t.size.y);
    let deep = height - if t.glass { GLASS_BOTTOM } else { 0.0 };
    if deep <= 1e-3 {
        return None;
    }
    Some(WaterRaw {
        center: (t.base + Vec3::Y * height)
            .extend(top.look.ior())
            .to_array(),
        size: [t.size.x, deep, t.size.z, 1.0],
        flow: [0.0; 4],
        sigma: sigma_row(top.look.absorption(height)),
    })
}

fn sigma_row([r, g, b]: [f32; 3]) -> [f32; 4] {
    [r, g, b, 0.0]
}

impl CausticPlan {
    pub(crate) fn new(input: &PlanInput<'_>) -> Self {
        let lamps_cast = !input.lamps.is_empty() && input.lamps.len() <= input.most_lamps;
        let sun = input.sun.max(0.0);
        // Dans l'image de référence, l'eau dévie aussi le regard et la lumière du ciel.
        if sun <= 0.0 && !lamps_cast && input.view.is_some() {
            return Self::default();
        }
        let frustum = input.view.map(Frustum::from_view_proj);
        let shown = |center: Vec3, radius: f32| {
            frustum
                .as_ref()
                .is_none_or(|f| f.sphere(center, radius) != Side::Outside)
        };
        // La tache d'un objet se forme devant lui, dans le sens de la lumière, en s'élargissant : trois
        // boules la contiennent. Tout ce qui renvoie la lumière ailleurs l'éparpille sans la concentrer.
        let lands = |s: &Sphere| {
            let throw = |dir: Vec3| {
                [(0.0, 4.0), (0.35, 6.0), (0.8, 9.0)]
                    .into_iter()
                    .any(|(t, wide)| {
                        shown(
                            s.center + dir.normalize_or_zero() * (t * THROW * s.radius),
                            wide * s.radius,
                        )
                    })
            };
            (sun > 0.0 && throw(input.sun_dir))
                || lamps_cast && (input.lamps.iter()).any(|l| throw(s.center - l.position))
        };
        let eye = input.eye;
        let far = |s: &Sphere| (eye.distance(s.center) - s.radius).max(0.1);
        let small = if input.view.is_some() { SMALLEST } else { 0.0 };

        let mut waters: Vec<WaterRaw> = (input.water.iter().filter_map(water_raw))
            .chain(input.tanks.iter().filter_map(tank_raw))
            .filter(|w| {
                let half = Vec3::new(w.size[0], w.size[1], w.size[2]) * 0.5;
                let center = Vec3::from_slice(&w.center[..3]) - Vec3::Y * half.y;
                let near = eye.clamp(center - half, center + half).distance(eye);
                let seen = if w.size[3] > 0.5 {
                    lands(&Sphere {
                        center,
                        radius: half.length(),
                    })
                } else {
                    let edge = Vec3::splat(0.5);
                    (frustum.as_ref()).is_none_or(|f| f.aabb(center, half + edge) != Side::Outside)
                };
                near < 60.0 && (frustum.is_none() || seen)
            })
            .collect();
        let gap = |w: &WaterRaw| {
            let half = Vec3::new(w.size[0], 0.0, w.size[2]) * 0.5;
            let center = Vec3::from_slice(&w.center[..3]);
            eye.clamp(center - half, center + half).distance(eye)
        };
        waters.sort_by(|a, b| gap(a).total_cmp(&gap(b)));
        waters.truncate(MOST_WATERS);
        // Un lac est trop grand pour des photons partout : ils partent d'un carré devant la caméra.
        let height = waters.first().map_or(0.0, |w| (eye.y - w.center[1]).abs());
        let half = (height * 3.0 + 10.0).clamp(10.0, 40.0);
        let ahead = Vec2::new(input.forward.x, input.forward.z).normalize_or_zero() * half * 0.5;
        let window = [eye.x + ahead.x, eye.z + ahead.y, half, 0.0];

        let lights = usize::from(sun > 0.0) + if lamps_cast { input.lamps.len() } else { 0 };
        let room = (MOST_JOBS / lights.max(1)).saturating_sub(waters.len());
        let mut surfaces: Vec<_> = (input.surfaces.iter())
            .filter(|b| {
                let s = &b.sphere;
                s.radius > 0.0
                    && s.radius * b.share / far(s) > small
                    && (frustum.is_none() || lands(s))
            })
            .collect();
        surfaces.sort_by(|a, b| {
            let size = |s: &Sphere| s.radius / far(s);
            (size(&b.sphere).total_cmp(&size(&a.sphere))).then(a.key.cmp(&b.key))
        });
        surfaces.truncate(room);
        let casters = surfaces
            .into_iter()
            .map(|Bender { key, sphere, .. }| {
                let holds_lamp = (input.lamps.iter())
                    .any(|l| l.position.distance(sphere.center) < sphere.radius + LAMP_CASE);
                let mut flags = 0;
                if sun > 0.0 {
                    flags |= CASTS_SUN;
                }
                if lamps_cast && !holds_lamp {
                    flags |= CASTS_LAMPS;
                }
                (
                    *key,
                    Caster {
                        sphere: *sphere,
                        flags,
                    },
                )
            })
            .filter(|(_, c)| c.flags != 0)
            .collect();
        Self {
            casters,
            waters,
            window,
            sun,
            lamps: if lamps_cast {
                (input.lamps.iter().enumerate())
                    .map(|(k, l)| {
                        let power = l.color.max_element() * l.intensity;
                        (k as u32, l.position, power)
                    })
                    .collect()
            } else {
                Vec::new()
            },
            eye,
            wind: input.wind.to_array(),
            origin: input.origin,
            time: input.time,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.casters.is_empty() && self.waters.is_empty()
    }

    /// La surface de l'eau bouge : l'image d'avant ne vaut plus.
    pub(crate) fn moves(&self) -> bool {
        self.waters
            .iter()
            .any(|w| w.flow[..3].iter().any(|v| *v != 0.0))
    }

    /// Les rayons connaissent cette étendue d'eau (voir [`Self::rows`]).
    pub(crate) fn follows(&self, water: &WaterSurface) -> bool {
        water_raw(water)
            .is_some_and(|w| (self.waters.iter()).any(|k| k.center == w.center && k.size == w.size))
    }

    /// Les rayons connaissent le liquide de cette cuve.
    pub(crate) fn follows_tank(&self, tank: &TankSurface) -> bool {
        tank_raw(tank)
            .is_some_and(|w| (self.waters.iter()).any(|k| k.center == w.center && k.size == w.size))
    }

    /// Drapeaux d'un maillage d'un objet.
    pub(crate) fn flags(&self, source: u32, mesh: usize) -> u32 {
        self.casters.get(&(source, mesh)).map_or(0, |c| c.flags)
    }

    /// Lignes de `water_lets` : la fenêtre, puis le centre et la taille de chaque étendue.
    pub(crate) fn rows(&self) -> [[f32; 4]; WATER_ROWS] {
        let mut rows = [[0.0; 4]; WATER_ROWS];
        rows[0] = self.window;
        rows[0][3] = self.waters.len() as f32;
        for (pair, w) in rows[1..].chunks_mut(2).zip(&self.waters) {
            pair[0] = [w.center[0], w.center[1], w.center[2], w.size[3]];
            pair[1] = w.size;
        }
        for (row, w) in rows[1 + 2 * MOST_WATERS..].iter_mut().zip(&self.waters) {
            *row = w.sigma;
        }
        rows
    }

    /// Travaux de l'image ; `placed` : rang de l'objet et maillage de chaque objet des rayons.
    pub(crate) fn scene(&self, placed: impl Iterator<Item = (u32, usize)>) -> CausticScene {
        let mut jobs = Vec::new();
        let mut brightest = self.sun;
        let mut add = |aim: u32, sphere: Sphere, flags: u32, weight: f32| {
            let raw = |light| JobRaw {
                center: sphere.center.to_array(),
                radius: sphere.radius,
                aim,
                light,
                first: 0,
                count: 0,
            };
            let near = (self.eye.distance(sphere.center) - sphere.radius).max(0.1);
            let share = (sphere.radius / near).clamp(0.02, 1.0) * weight;
            let mut push = |job: Job| {
                if jobs.len() < MOST_JOBS {
                    jobs.push(job);
                }
            };
            if self.sun > 0.0 && flags & CASTS_SUN != 0 {
                push(Job { raw: raw(0), share });
            }
            if flags & CASTS_LAMPS != 0 {
                for (k, place, power) in &self.lamps {
                    let near = (place.distance(sphere.center) - sphere.radius).max(0.05);
                    brightest = brightest.max(power / (near * near));
                    push(Job {
                        raw: raw(k + 1),
                        share,
                    });
                }
            }
        };
        for (k, w) in self.waters.iter().enumerate() {
            let half = Vec3::new(w.size[0], w.size[1], w.size[2]) * 0.5;
            let mut center = Vec3::from_slice(&w.center[..3]) - Vec3::Y * half.y;
            let mut radius = half.length();
            if w.size[3] < 0.5 {
                let window = Vec2::new(self.window[0], self.window[1]);
                let (middle, reach) = (Vec2::new(center.x, center.z), Vec2::new(half.x, half.z));
                let lo = (middle - reach).max(window - self.window[2]);
                let hi = (middle + reach).min(window + self.window[2]);
                if lo.cmpge(hi).any() {
                    continue;
                }
                let seen = (lo + hi) * 0.5;
                center = Vec3::new(seen.x, w.center[1], seen.y);
                radius = (hi - lo).length() * 0.5;
            }
            add(
                JOB_WATER + k as u32,
                Sphere { center, radius },
                CASTS_SUN | CASTS_LAMPS,
                4.0,
            );
        }
        for (index, key) in placed.enumerate() {
            if let Some(c) = self.casters.get(&key) {
                add(index as u32, c.sphere, c.flags, 1.0);
            }
        }
        CausticScene {
            jobs,
            waters: self.waters.clone(),
            window: self.window,
            wind: self.wind,
            origin: self.origin,
            time: self.time,
            brightest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(surfaces: Vec<((u32, usize), Sphere)>) -> PlanInput<'static> {
        let whole = |(key, sphere)| Bender {
            key,
            sphere,
            share: 1.0,
        };
        PlanInput {
            surfaces: surfaces.into_iter().map(whole).collect(),
            water: &[],
            tanks: &[],
            sun: 3.0,
            sun_dir: Vec3::new(0.3, -0.9, 0.1),
            lamps: Vec::new(),
            most_lamps: REALTIME_LAMPS,
            eye: Vec3::new(0.0, 1.0, 3.0),
            forward: Vec3::NEG_Z,
            view: Some(
                glam::camera::rh::proj::directx::perspective(1.0, 1.0, 0.1, 100.0)
                    * glam::camera::rh::view::look_at_mat4(
                        Vec3::new(0.0, 1.0, 3.0),
                        Vec3::Y,
                        Vec3::Y,
                    ),
            ),
            wind: Vec2::ZERO,
            origin: Vec3::ZERO,
            time: 0.0,
        }
    }

    #[test]
    fn only_what_is_seen_throws_photons() {
        let ball = |x: f32, z: f32, radius| Sphere {
            center: Vec3::new(x, 1.0, z),
            radius,
        };
        let plan = CausticPlan::new(&input(vec![
            ((0, 0), ball(0.0, 0.0, 0.2)),
            ((1, 0), ball(0.0, 40.0, 0.2)),
            ((2, 0), ball(0.0, -60.0, 0.05)),
            // Un verre posé juste derrière la caméra, dont la tache reste derrière elle.
            ((3, 0), ball(0.0, 4.0, 0.08)),
        ]));
        assert_eq!(plan.casters.len(), 1, "derrière la caméra ou trop petit");
        assert_eq!(plan.flags(0, 0), CASTS_SUN);
        let scene = plan.scene([(1, 0), (0, 0)].into_iter());
        assert_eq!(scene.jobs.len(), 1);
        assert_eq!(scene.jobs[0].raw.aim, 1);
        assert!(CausticPlan::new(&input(Vec::new())).is_empty());
    }

    #[test]
    fn a_far_splinter_of_pane_throws_nothing() {
        let mut one = input(vec![(
            (0, 0),
            Sphere {
                center: Vec3::new(0.0, 1.0, -5.0),
                radius: 0.049,
            },
        )]);
        assert_eq!(CausticPlan::new(&one).casters.len(), 1);
        one.surfaces[0].share = 0.3;
        assert!(CausticPlan::new(&one).is_empty());
    }

    #[test]
    fn a_lamp_keeps_the_light_of_its_own_bulb() {
        let lamp = PointLight {
            position: Vec3::Y,
            intensity: 5.0,
            ..PointLight::default()
        };
        let bulb = Sphere {
            center: Vec3::Y,
            radius: 0.05,
        };
        let glass = Sphere {
            center: Vec3::new(1.0, 1.0, 0.0),
            radius: 0.05,
        };
        let mut night = input(vec![((0, 0), bulb), ((1, 0), glass)]);
        night.sun = 0.0;
        night.lamps = vec![&lamp];
        let plan = CausticPlan::new(&night);
        assert_eq!((plan.flags(0, 0), plan.flags(1, 0)), (0, CASTS_LAMPS));
    }
}
