//! Phase 159 : du ciel vivant (`se_ecs::LivingSky`) aux nuages que dessine `se_render`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{DVec2, DVec3, Vec2, Vec3};
use se_ecs::{Environment, LivingSky};
use se_render::{CloudFlash, CloudMap, CloudScene, Sky, StratusLayer};
use se_sky::SkyNow;

/// Demi-côtés des cartes de nuages (m), proche et lointaine.
const HALVES: [f64; 2] = [10_000.0, 40_000.0];
/// Points par côté.
const SIDES: [usize; 2] = [512, 512];
/// Temps du ciel (s) au bout duquel chaque carte est refaite.
const REFRESH: [f64; 2] = [0.4, 3.0];
/// Sol mouillé : demi-côté de la carte (m), points par côté et temps du ciel entre deux calculs.
const WET_HALF: f64 = 10_240.0;
const WET_SIDE: usize = 64;
const WET_REFRESH: f64 = 2.0;
/// Période commune à tous les bruits des nuages (m), voir `clouds/living.wgsl`.
const DRIFT_PERIOD: f64 = 40_960.0;

/// Numéro de la prochaine carte, unique dans tout le programme : le GPU s'y fie.
static REVISION: AtomicU64 = AtomicU64::new(1);

/// Carte gardée d'une image à l'autre.
#[derive(Debug, Clone, Default)]
struct Kept {
    map: CloudMap,
    /// Centre dans l'air qui dérive, et horloge du ciel au calcul.
    anchor: DVec2,
    clock: f64,
}

/// Film d'eau au sol (mm) autour de la caméra, gardé d'une image à l'autre.
#[derive(Debug, Clone, Default)]
struct WetGround {
    films: Vec<f32>,
    center: DVec2,
    clock: f64,
    map: CloudMap,
}

impl WetGround {
    fn places(center: DVec2) -> Vec<DVec2> {
        let step = 2.0 * WET_HALF / WET_SIDE as f64;
        (0..WET_SIDE * WET_SIDE)
            .map(|i| {
                let cell = DVec2::new((i % WET_SIDE) as f64, (i / WET_SIDE) as f64);
                center - WET_HALF + (cell + 0.5) * step
            })
            .collect()
    }

    /// Met le sol à l'heure du ciel : un pas de plus, ou toute l'histoire si on ne la connaît
    /// pas (première image, caméra partie loin).
    fn follow(&mut self, now: &SkyNow<'_>, env: &Environment, around: DVec2) {
        let sky = now.sky;
        let step = 2.0 * WET_HALF / WET_SIDE as f64;
        let dt = sky.clock - self.clock;
        let far = self.center.distance(around) > 0.3 * WET_HALF;
        if self.films.is_empty() || far || !(0.0..60.0).contains(&dt) {
            self.center = (around / step).round() * step;
            self.films = se_sky::films(
                sky,
                env,
                &Self::places(self.center),
                (self.center, WET_HALF * std::f64::consts::SQRT_2),
            );
        } else if dt >= WET_REFRESH {
            let cells = now.cells(self.center, WET_HALF * std::f64::consts::SQRT_2);
            let raining: Vec<_> = cells.into_iter().filter(|c| c.rain > 0.0).collect();
            let everywhere = now.layer_rain();
            if raining.is_empty() && everywhere <= 0.0 && self.films.iter().all(|f| *f <= 0.0) {
                self.clock = sky.clock;
                return;
            }
            let dry = se_sky::evaporation(sky, env, now.cover.stratus);
            for (film, at) in self.films.iter_mut().zip(Self::places(self.center)) {
                let rain = everywhere + raining.iter().map(|c| c.rain_at(at)).sum::<f32>();
                let drying = if rain > 0.1 { 0.0 } else { dry };
                *film = se_sky::film_step(*film, rain, drying, dt as f32);
            }
        } else {
            return;
        }
        self.clock = sky.clock;
        self.map = CloudMap {
            center: self.center.as_vec2(),
            half: WET_HALF as f32,
            side: WET_SIDE as u32,
            texels: Arc::new(
                self.films
                    .iter()
                    .map(|f| [f / se_sky::FILM, 0.0, 0.0, 0.0])
                    .collect(),
            ),
            revision: REVISION.fetch_add(1, Ordering::Relaxed),
        };
    }
}

/// Nuages montrés, gardés d'une image à l'autre.
#[derive(Debug, Clone, Default)]
pub struct LivingView {
    maps: [Option<Kept>; 2],
    /// Couvertures et réglages qui ont servi aux cartes.
    made_of: Option<(LivingSky, Environment)>,
    top: f32,
    ground: WetGround,
}

/// Même ciel à l'écoulement du temps près ?
fn same_recipe(a: &LivingSky, b: &LivingSky) -> bool {
    a.seed == b.seed
        && a.systems == b.systems
        && a.temperature == b.temperature
        && a.humidity == b.humidity
        && a.instability == b.instability
        && a.cover == b.cover
}

impl LivingView {
    /// Nuages vus depuis `eye`, un point du monde ; les positions rendues sont mesurées depuis
    /// `origin`. `continuous` : l'image suit la précédente ; sinon tout est
    /// recalculé, pour qu'une capture ne dépende pas de ce qui a été montré avant.
    pub fn scene(
        &mut self,
        sky: &LivingSky,
        env: &Environment,
        (eye, origin): (DVec3, DVec3),
        continuous: bool,
    ) -> CloudScene {
        let now = SkyNow::new(sky, env);
        let drift = DVec2::from(sky.drift[0]);
        let around = DVec2::new(eye.x, eye.z);
        let origin = DVec2::new(origin.x, origin.z);
        let known = continuous
            && self
                .made_of
                .as_ref()
                .is_some_and(|(s, e)| same_recipe(s, sky) && e.weather == env.weather);
        if !known {
            self.maps = [None, None];
            self.made_of = Some((sky.clone(), *env));
            self.top = 0.0;
            self.ground = WetGround::default();
        }
        self.ground.follow(&now, env, around);
        let mut maps = [CloudMap::default(), CloudMap::default()];
        for (k, out) in maps.iter_mut().enumerate() {
            let (half, side) = (HALVES[k], SIDES[k]);
            let fresh = self.maps[k].as_ref().is_some_and(|kept| {
                let age = sky.clock - kept.clock;
                (0.0..REFRESH[k]).contains(&age)
                    && (kept.anchor + drift).distance(around) < half * 0.1
            });
            if !fresh {
                // Calé sur les points de la carte, dans l'air qui dérive : les nuages ne
                // tremblent pas quand la caméra avance.
                let step = 2.0 * half / side as f64;
                let anchor = ((around - drift) / step).round() * step;
                let cells = now.cells(anchor + drift, half * std::f64::consts::SQRT_2);
                if k == 1 || self.top == 0.0 {
                    self.top = cells
                        .iter()
                        .map(|c| c.top)
                        .fold(now.updrafts.base, f32::max);
                }
                let map = now.map_of(&cells, anchor + drift, half, side);
                self.maps[k] = Some(Kept {
                    map: CloudMap {
                        center: Vec2::ZERO,
                        half: half as f32,
                        side: side as u32,
                        texels: Arc::new(map.texels),
                        revision: REVISION.fetch_add(1, Ordering::Relaxed),
                    },
                    anchor,
                    clock: sky.clock,
                });
            }
            if let Some(kept) = &self.maps[k] {
                *out = kept.map.clone();
                out.center = (kept.anchor + drift - origin).as_vec2();
            }
        }
        let [near, far] = maps;
        let cover = now.cover;
        // Couche basse : plus elle pleut, plus elle est épaisse et proche du sol.
        let wet = (cover.rain / 4.0).clamp(0.0, 1.0);
        let base = (now.updrafts.base * (0.75 - 0.35 * wet)).max(150.0);
        let wrapped = |d: [f64; 2], period: f64| DVec2::from(d).rem_euclid(DVec2::splat(period));
        CloudScene {
            base: now.updrafts.base,
            freezing: se_sky::air_of(sky).freezing_level(),
            stratus: StratusLayer {
                cover: cover.stratus,
                base,
                top: base + 350.0 + 2500.0 * wet,
                rain: now.layer_rain(),
            },
            cirrus: cover.cirrus,
            cirrus_altitude: 9500.0,
            top: self.top,
            drift: [
                wrapped((drift - origin).to_array(), DRIFT_PERIOD).as_vec2(),
                (DVec2::from(sky.drift[2]) - origin).as_vec2(),
            ],
            raining: cover.rain > 0.01
                || sky
                    .systems
                    .iter()
                    .any(|s| s.rain > 0.0 && se_sky::presence(sky, s) > 0.0),
            near,
            far,
            wet: CloudMap {
                center: (self.ground.center - origin).as_vec2(),
                ..self.ground.map.clone()
            },
            flashes: flashes(&now, origin),
        }
    }
}

/// Éclairs encore visibles, mesurés depuis `origin`.
fn flashes(now: &SkyNow<'_>, origin: DVec2) -> Vec<CloudFlash> {
    let clock = now.sky.clock;
    now.strikes(clock - 0.7, clock + 1e-6)
        .iter()
        .map(|s| {
            let at = (s.position - origin).as_vec2();
            CloudFlash {
                position: Vec3::new(at.x, s.height, at.y),
                power: s.power * s.flash((clock - s.at) as f32),
                foot: s.ground.then_some(at),
                seed: s.seed as f32 / 16_777_216.0,
            }
        })
        .filter(|f| f.power > 0.01)
        .collect()
}

/// Lumière (0 à 1) que les éclairs en cours envoient autour de `eye`.
#[must_use]
pub fn glow_at(flashes: &[CloudFlash], eye: Vec3) -> f32 {
    flashes
        .iter()
        .map(|f| f.power / (1.0 + (f.position.distance(eye) / 2000.0).powi(2)))
        .sum::<f32>()
        .min(1.5)
}

/// Règle `sky` selon le temps qu'il fait en `eye`, mesuré depuis `origin` comme les nuages : lumière diffuse, pluie, rafale, éclairs.
pub fn weather_at(
    sky: &mut Sky,
    (living, env): (&LivingSky, &Environment),
    clouds: &CloudScene,
    (eye, origin): (Vec3, DVec3),
) {
    let here =
        SkyNow::new(living, env).sample(f64::from(eye.x) + origin.x, f64::from(eye.z) + origin.z);
    sky.living = true;
    sky.lightning = false;
    sky.cloud_cover = here.cover;
    // 5 mm/h : une vraie pluie ; 50 mm/h : un rideau.
    sky.precipitation = if here.rain < 0.05 {
        0.0
    } else {
        1.0 - (-here.rain / 12.0).exp()
    };
    sky.snowing = here.snowing;
    sky.wind += here.gust;
    sky.glow = glow_at(&clouds.flashes, eye);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// À 100 km du centre, les nuages restent au-dessus de l'œil et leur grain ne glisse pas quand
    /// le point de mesure change.
    #[test]
    fn far_clouds_stay_above_the_eye() {
        let (sky, env) = (LivingSky::default(), Environment::default());
        let eye = DVec3::new(100_000.0, 2.0, -100_000.0);
        let seen = |origin| LivingView::default().scene(&sky, &env, (eye, origin), false);
        let (world, near) = (seen(DVec3::ZERO), seen(eye.with_y(0.0)));
        assert!(near.near.center.length() < 200.0, "{}", near.near.center);
        assert_eq!(near.near.texels, world.near.texels);
        let moved = |a: Vec2, b: Vec2| (a - b).as_dvec2() - DVec2::new(eye.x, eye.z);
        assert!(moved(world.near.center, near.near.center).length() < 0.1);
        assert!(moved(world.wet.center, near.wet.center).length() < 0.1);
        let turns = moved(world.drift[0], near.drift[0]) / DRIFT_PERIOD;
        assert!((turns - turns.round()).length() < 1e-4, "{turns}");
    }
}
