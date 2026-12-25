//! Phase 159 : du ciel vivant (`se_ecs::LivingSky`) aux nuages que dessine `se_render`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::thread::JoinHandle;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};

use glam::{DVec2, DVec3, Vec2, Vec3};
use se_ecs::{Environment, LivingSky};
use se_render::{CloudFlash, CloudMap, CloudScene, GroundWater, Sky, StratusLayer};
use se_sky::{Budget, SkyNow, Soil};

/// Demi-côtés des cartes de nuages (m), proche et lointaine.
const HALVES: [f64; 2] = [10_000.0, 40_000.0];
/// Points par côté, et temps du ciel (s) au bout duquel chaque carte est refaite. Une page web
/// calcule tout sur le fil de l'image : cartes plus petites, refaites moins souvent.
const SIDES: [usize; 2] = if WEB { [256, 256] } else { [512, 512] };
const REFRESH: [f64; 2] = if WEB { [2.0, 6.0] } else { [0.4, 3.0] };
const WEB: bool = cfg!(target_arch = "wasm32");
/// Sol mouillé : demi-côté de la carte (m), points par côté et temps du ciel entre deux calculs.
const WET_HALF: f64 = 10_240.0;
const WET_SIDE: usize = 64;
const WET_REFRESH: f64 = 2.0;
/// Période commune à tous les bruits des nuages (m), voir `clouds/living.wgsl`.
const DRIFT_PERIOD: f64 = 40_960.0;

/// Côté (m) après lequel les défauts du sol se répètent, voir `se_sky::relief`.
const WATER_PERIOD: f64 = 4096.0;

/// Numéro de la prochaine carte, unique dans tout le programme : le GPU s'y fie.
static REVISION: AtomicU64 = AtomicU64::new(1);

/// Calcul fait à côté de l'image, qui montre l'ancien résultat en attendant : une carte prend une
/// trentaine de millisecondes, deux images.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Debug)]
struct Aside<T> {
    thread: Option<JoinHandle<(T, Duration)>>,
    /// Pas de nouveau calcul avant cet instant.
    rest: Option<Instant>,
}

/// Le navigateur n'a pas d'autre fil : le calcul se fait tout de suite, montré à l'image d'après.
#[cfg(target_arch = "wasm32")]
#[derive(Debug)]
struct Aside<T>(Option<T>);

#[cfg(target_arch = "wasm32")]
impl<T> Default for Aside<T> {
    fn default() -> Self {
        Self(None)
    }
}

#[cfg(target_arch = "wasm32")]
impl<T> Aside<T> {
    fn take(&mut self) -> Option<T> {
        self.0.take()
    }

    fn start(&mut self, compute: impl FnOnce() -> T) {
        self.0 = Some(compute());
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<T> Default for Aside<T> {
    fn default() -> Self {
        Self {
            thread: None,
            rest: None,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl<T: Send + 'static> Aside<T> {
    /// Résultat, s'il vient d'arriver.
    fn take(&mut self) -> Option<T> {
        let thread = self.thread.take_if(|t| t.is_finished())?;
        // Un calcul interrompu laisse l'ancien résultat à l'écran.
        let (result, spent) = thread.join().ok()?;
        // Un cinquième d'un cœur au plus, même quand le ciel passe en accéléré.
        self.rest = Some(Instant::now() + spent * 4);
        Some(result)
    }

    /// Lance `compute`, sauf si un calcul est en cours ou vient de finir.
    fn start(&mut self, compute: impl FnOnce() -> T + Send + 'static) {
        if self.thread.is_some() || self.rest.is_some_and(|t| Instant::now() < t) {
            return;
        }
        // Plus de fil disponible : nouvel essai à l'image suivante.
        self.thread = std::thread::Builder::new()
            .name("nuages".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let result = compute();
                (result, started.elapsed())
            })
            .ok();
    }
}

/// Carte gardée d'une image à l'autre.
#[derive(Debug, Clone, Default)]
struct Kept {
    map: CloudMap,
    /// Centre dans l'air qui dérive, et horloge du ciel au calcul.
    anchor: DVec2,
    clock: f64,
    /// Plus haut sommet des nuages de la carte.
    top: f32,
    /// Réglages du ciel qui ont servi, voir [`LivingView::recipe`].
    recipe: u64,
}

impl Kept {
    /// Carte `k` autour de `around`, calée sur ses points dans l'air qui dérive : les nuages ne
    /// tremblent pas quand la caméra avance.
    fn new(k: usize, now: &SkyNow<'_>, around: DVec2, recipe: u64) -> Self {
        let (half, side) = (HALVES[k], SIDES[k]);
        let drift = DVec2::from(now.sky.drift[0]);
        let step = 2.0 * half / side as f64;
        let anchor = ((around - drift) / step).round() * step;
        let cells = now.cells(anchor + drift, half * std::f64::consts::SQRT_2);
        let map = now.map_of(&cells, anchor + drift, half, side);
        Self {
            map: CloudMap {
                center: Vec2::ZERO,
                half: half as f32,
                side: side as u32,
                texels: Arc::new(map.texels),
                revision: REVISION.fetch_add(1, Ordering::Relaxed),
            },
            anchor,
            clock: now.sky.clock,
            top: cells
                .iter()
                .map(|c| c.top)
                .fold(now.updrafts.base, f32::max),
            recipe,
        }
    }
}

/// Film d'eau au sol (mm) autour de la caméra, gardé d'une image à l'autre.
#[derive(Debug, Default)]
struct WetGround {
    films: Vec<f32>,
    center: DVec2,
    clock: f64,
    recipe: u64,
    map: CloudMap,
    history: Aside<Soaked>,
    /// Route plate autour de la caméra : ses flaques valent pour celles que personne ne calcule.
    road: Soil,
}

/// Sol retrouvé en rejouant les dernières pluies.
#[derive(Debug)]
struct Soaked {
    films: Vec<f32>,
    road: Soil,
    center: DVec2,
    clock: f64,
    recipe: u64,
}

impl Soaked {
    fn new(sky: &LivingSky, env: &Environment, around: DVec2, recipe: u64) -> Self {
        let step = 2.0 * WET_HALF / WET_SIDE as f64;
        let center = (around / step).round() * step;
        let mut road = Soil::default();
        for spell in se_sky::spells(sky, env, &[around], (around, 100.0), f64::NEG_INFINITY) {
            let rain = spell.rain.first().copied().unwrap_or_default();
            road.step(rain, spell.drying, spell.seconds, &mut Budget::default());
        }
        Self {
            road,
            films: se_sky::films(
                sky,
                env,
                &WetGround::places(center),
                (center, WET_HALF * std::f64::consts::SQRT_2),
            ),
            center,
            clock: sky.clock,
            recipe,
        }
    }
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

    fn adopt(&mut self, soaked: Soaked) {
        self.films = soaked.films;
        self.road = soaked.road;
        self.center = soaked.center;
        self.clock = soaked.clock;
        self.recipe = soaked.recipe;
        self.show();
    }

    fn show(&mut self) {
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

    /// Ce que la pluie fait au sol et aux murs en `eye`, vu depuis `origin` ; les flaques calculées
    /// et les roues s'y ajoutent.
    fn water(
        &self,
        now: &SkyNow<'_>,
        env: &Environment,
        (eye, origin): (DVec3, DVec3),
    ) -> GroundWater {
        let here = now.sample(eye.x, eye.z);
        let rain = if here.snowing { 0.0 } else { here.rain };
        let place = |v: f64| v.rem_euclid(WATER_PERIOD) as f32;
        let wind = Vec2::from(env.wind) + here.gust;
        GroundWater {
            origin: Vec3::new(place(origin.x), origin.y as f32, place(origin.z)),
            pond: if self.road.pond > 0.0 {
                self.road.level() as f32
            } else {
                -100.0
            },
            walls: wind * se_sky::wall_rain(rain.max(1.0), 1.0) / rain.max(1.0),
            // Sous un millimètre et demi, le rond ne se voit pas.
            rings: if rain > 0.05 {
                se_sky::DropField::new(rain).count(1.5, 6.0) * se_sky::fall_speed(2.0)
            } else {
                0.0
            },
            rain,
            mist: se_sky::window_mist(now.sky.temperature, now.sky.humidity, rain),
            ..GroundWater::default()
        }
    }

    /// Met le sol à l'heure du ciel : un pas de plus, ou toute l'histoire si on ne la connaît
    /// pas (première image, caméra partie loin, ciel changé).
    fn follow(&mut self, now: &SkyNow<'_>, env: &Environment, around: DVec2, recipe: u64) {
        let sky = now.sky;
        if self.films.is_empty() {
            self.adopt(Soaked::new(sky, env, around, recipe));
            return;
        }
        if let Some(soaked) = self.history.take() {
            self.adopt(soaked);
        }
        let dt = sky.clock - self.clock;
        let far = self.center.distance(around) > 0.3 * WET_HALF;
        if far || self.recipe != recipe || !(0.0..60.0).contains(&dt) {
            let (sky, env) = (sky.clone(), *env);
            self.history
                .start(move || Soaked::new(&sky, &env, around, recipe));
        }
        if (WET_REFRESH..60.0).contains(&dt) {
            let cells = now.cells(self.center, WET_HALF * std::f64::consts::SQRT_2);
            let raining: Vec<_> = cells.into_iter().filter(|c| c.rain > 0.0).collect();
            let everywhere = now.layer_rain();
            if raining.is_empty()
                && everywhere <= 0.0
                && self.films.iter().all(|f| *f <= 0.0)
                && self.road.pond <= 0.0
            {
                self.clock = sky.clock;
                return;
            }
            let dry = se_sky::evaporation(sky, env, now.cover.stratus);
            let here = everywhere + raining.iter().map(|c| c.rain_at(around)).sum::<f32>();
            (self.road).step(here, dry, dt as f32, &mut Budget::default());
            for (film, at) in self.films.iter_mut().zip(Self::places(self.center)) {
                let rain = everywhere + raining.iter().map(|c| c.rain_at(at)).sum::<f32>();
                let drying = if rain > 0.1 { 0.0 } else { dry };
                *film = se_sky::film_step(*film, rain, drying, dt as f32);
            }
            self.clock = sky.clock;
            self.show();
        }
    }
}

/// Nuages montrés, gardés d'une image à l'autre.
#[derive(Debug, Default)]
pub struct LivingView {
    maps: [Option<Kept>; 2],
    asides: [Aside<Kept>; 2],
    /// Réglages montrés, et leur numéro : il change avec eux.
    made_of: Option<(LivingSky, Environment)>,
    recipe: u64,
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
        let start = origin;
        let origin = DVec2::new(origin.x, origin.z);
        let last = self.made_of.as_ref();
        if !last.is_some_and(|(s, e)| same_recipe(s, sky) && e.weather == env.weather) {
            // Un ciel réglé en jeu garde ses anciens nuages quelques images ; un autre ciel, non.
            if last.is_none_or(|(s, _)| s.seed != sky.seed) {
                *self = Self {
                    recipe: self.recipe,
                    ..Self::default()
                };
            }
            self.made_of = Some((sky.clone(), *env));
            self.recipe += 1;
        }
        let recipe = self.recipe;
        if !continuous {
            self.maps = [None, None];
            self.asides = Default::default();
            self.ground = WetGround::default();
        }
        self.ground.follow(&now, env, around, recipe);
        let mut maps = [CloudMap::default(), CloudMap::default()];
        for (k, out) in maps.iter_mut().enumerate() {
            let aside = &mut self.asides[k];
            if let Some(kept) = aside.take() {
                self.maps[k] = Some(kept);
            }
            let half = HALVES[k];
            let away = |kept: &Kept| (kept.anchor + drift).distance(around);
            // La carte montrée ne couvre plus la caméra, ou le ciel est revenu en arrière (bien
            // plus que l'horloge d'un client qui se recale).
            let lost = |kept: &Kept| away(kept) > half * 0.5 || kept.clock > sky.clock + 5.0;
            let kept = match self.maps[k].take().filter(|kept| !lost(kept)) {
                Some(kept) => {
                    if kept.recipe != recipe
                        || sky.clock - kept.clock >= REFRESH[k]
                        || away(&kept) >= half * 0.1
                    {
                        let (sky, env) = (sky.clone(), *env);
                        aside.start(move || Kept::new(k, &SkyNow::new(&sky, &env), around, recipe));
                    }
                    kept
                }
                None => Kept::new(k, &now, around, recipe),
            };
            *out = kept.map.clone();
            out.center = (kept.anchor + drift - origin).as_vec2();
            self.maps[k] = Some(kept);
        }
        let top = self
            .maps
            .iter()
            .flatten()
            .map(|kept| kept.top)
            .fold(now.updrafts.base, f32::max);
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
            top,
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
            water: self.ground.water(&now, env, (eye, start)),
        }
    }
}

/// Éclairs encore visibles, mesurés depuis `origin`.
fn flashes(now: &SkyNow<'_>, origin: DVec2) -> Vec<CloudFlash> {
    let clock = now.sky.clock;
    now.strikes(clock - f64::from(se_sky::LONGEST_FLASH), clock + 1e-6)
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
    sky.rain_rate = if here.snowing || here.rain < 0.05 {
        0.0
    } else {
        here.rain
    };
    sky.snowing = here.snowing;
    sky.wind += here.gust;
    sky.glow = glow_at(&clouds.flashes, eye);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sky() -> LivingSky {
        LivingSky {
            clock: 1200.0,
            ..LivingSky::default()
        }
    }

    #[test]
    fn a_moving_sky_never_makes_the_image_wait() {
        let env = Environment::default();
        let mut sky = sky();
        let mut view = LivingView::default();
        let first = view.scene(&sky, &env, (DVec3::ZERO, DVec3::ZERO), true);
        // Le ciel avance : l'image reçoit d'abord l'ancienne carte, puis la nouvelle.
        sky.clock += 10.0;
        let next = view.scene(&sky, &env, (DVec3::ZERO, DVec3::ZERO), true);
        assert_eq!(next.near.revision, first.near.revision);
        assert_eq!(next.far.revision, first.far.revision);
        let started = Instant::now();
        loop {
            let later = view.scene(&sky, &env, (DVec3::ZERO, DVec3::ZERO), true);
            if later.near.revision != first.near.revision
                && later.far.revision != first.far.revision
            {
                // La même que celle d'une image isolée.
                let alone =
                    LivingView::default().scene(&sky, &env, (DVec3::ZERO, DVec3::ZERO), false);
                assert_eq!(later.near.texels, alone.near.texels);
                assert_eq!(later.far.texels, alone.far.texels);
                break;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "carte jamais refaite"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn another_sky_or_place_is_shown_at_once() {
        let env = Environment::default();
        let mut view = LivingView::default();
        let first = view.scene(&sky(), &env, (DVec3::ZERO, DVec3::ZERO), true);
        let far = view.scene(
            &sky(),
            &env,
            (DVec3::new(60_000.0, 0.0, 0.0), DVec3::ZERO),
            true,
        );
        assert!((far.near.center.x - 60_000.0).abs() < 100.0);
        assert!((far.far.center.x - 60_000.0).abs() < 200.0);
        let other = LivingSky { seed: 77, ..sky() };
        let shown = view.scene(
            &other,
            &env,
            (DVec3::new(60_000.0, 0.0, 0.0), DVec3::ZERO),
            true,
        );
        assert_ne!(shown.near.revision, first.near.revision);
        assert_ne!(shown.near.revision, far.near.revision);
    }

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
