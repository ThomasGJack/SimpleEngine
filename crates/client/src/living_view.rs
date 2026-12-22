//! Phase 159 : du ciel vivant (`se_ecs::LivingSky`) aux nuages que dessine `se_render`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use glam::{DVec2, Vec2, Vec3};
use se_ecs::{Environment, LivingSky};
use se_render::{CloudFlash, CloudMap, CloudScene, Sky, StratusLayer};
use se_sky::SkyNow;

/// Demi-côtés des cartes de nuages (m), proche et lointaine.
const HALVES: [f64; 2] = [10_000.0, 40_000.0];
/// Points par côté.
const SIDES: [usize; 2] = [512, 512];
/// Temps du ciel (s) au bout duquel chaque carte est refaite.
const REFRESH: [f64; 2] = [0.4, 3.0];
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

/// Nuages montrés, gardés d'une image à l'autre.
#[derive(Debug, Clone, Default)]
pub struct LivingView {
    maps: [Option<Kept>; 2],
    /// Couvertures et réglages qui ont servi aux cartes.
    made_of: Option<(LivingSky, Environment)>,
    top: f32,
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
    /// Nuages vus depuis `eye`. `continuous` : l'image suit la précédente ; sinon tout est
    /// recalculé, pour qu'une capture ne dépende pas de ce qui a été montré avant.
    pub fn scene(
        &mut self,
        sky: &LivingSky,
        env: &Environment,
        eye: Vec3,
        continuous: bool,
    ) -> CloudScene {
        let now = SkyNow::new(sky, env);
        let drift = DVec2::from(sky.drift[0]);
        let around = DVec2::new(f64::from(eye.x), f64::from(eye.z));
        let known = continuous
            && self
                .made_of
                .as_ref()
                .is_some_and(|(s, e)| same_recipe(s, sky) && e.weather == env.weather);
        if !known {
            self.maps = [None, None];
            self.made_of = Some((sky.clone(), *env));
            self.top = 0.0;
        }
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
                out.center = (kept.anchor + drift).as_vec2();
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
                wrapped(sky.drift[0], DRIFT_PERIOD).as_vec2(),
                DVec2::from(sky.drift[2]).as_vec2(),
            ],
            raining: cover.rain > 0.01 || sky.systems.iter().any(|s| s.rain > 0.0),
            near,
            far,
            flashes: flashes(&now),
        }
    }
}

/// Éclairs encore visibles.
fn flashes(now: &SkyNow<'_>) -> Vec<CloudFlash> {
    let clock = now.sky.clock;
    now.strikes(clock - 0.7, clock + 1e-6)
        .iter()
        .map(|s| CloudFlash {
            position: Vec3::new(s.position.x as f32, s.height, s.position.y as f32),
            power: s.power * s.flash((clock - s.at) as f32),
            foot: s.ground.then(|| s.position.as_vec2()),
            seed: s.seed as f32 / 16_777_216.0,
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

/// Règle `sky` selon le temps qu'il fait en `eye` : lumière diffuse, pluie, rafale, éclairs.
pub fn weather_at(
    sky: &mut Sky,
    (living, env): (&LivingSky, &Environment),
    clouds: &CloudScene,
    eye: Vec3,
) {
    let here = SkyNow::new(living, env).sample(f64::from(eye.x), f64::from(eye.z));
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
