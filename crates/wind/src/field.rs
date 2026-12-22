//! Le champ de vent d'un instant.

use std::sync::Arc;

use bevy_ecs::resource::Resource;
use glam::{DVec2, Vec2, Vec3};
use se_ecs::Environment;
use se_sky::Outflow;

use crate::flow::FlowMap;
use crate::gust::Gusts;
use crate::profile::{aloft, gust_factor, height_factor, outflow_factor};
use crate::source::Placed;

/// Vent le plus fort par axe (m/s) : au-delà des rafales mesurées dans les tornades.
pub(crate) const MAX_WIND: f32 = 150.0;
/// Rafales les plus fortes (1 = celles du terrain).
pub(crate) const MAX_GUSTS: f32 = 3.0;

/// Vent libre d'un instant : moyenne, sol, rafales.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ambient {
    /// Vent moyen (X, Z) à 10 m (m/s).
    pub wind: Vec2,
    pub gusts: f32,
    pub roughness: f32,
    pub drift: [f32; 2],
}

impl Ambient {
    pub(crate) const CALM: Self = Self {
        wind: Vec2::ZERO,
        gusts: 0.0,
        roughness: 0.05,
        drift: [0.0; 2],
    };

    pub(crate) fn of(env: &Environment) -> Self {
        let wind = Vec2::from(env.wind);
        // Une scène mal réglée ne doit pas souffler tous les objets hors du monde.
        let wind = if wind.is_finite() { wind } else { Vec2::ZERO };
        Self {
            wind: wind.clamp(Vec2::splat(-MAX_WIND), Vec2::splat(MAX_WIND)),
            gusts: if env.gusts.is_finite() {
                env.gusts.clamp(0.0, MAX_GUSTS)
            } else {
                0.0
            },
            roughness: env.roughness,
            drift: env.wind_drift,
        }
    }
}

/// Part du vent qui ne bouge pas en un point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Still {
    p: Vec3,
    mean: Vec3,
    /// Rotation des rafales, dans le sens de l'écoulement.
    turn: Vec2,
    strength: f32,
    /// Part verticale des rafales.
    rise: f32,
    /// Part du souffle des averses qui arrive ici.
    open: f32,
}

impl Default for Still {
    fn default() -> Self {
        Self {
            p: Vec3::ZERO,
            mean: Vec3::ZERO,
            turn: Vec2::X,
            strength: 0.0,
            rise: 0.0,
            open: 0.0,
        }
    }
}

/// Vent libre, carte et sources dont dépendent des [`Still`].
#[derive(Clone)]
pub(crate) struct Steady {
    ambient: Ambient,
    ground: f32,
    map: Option<Arc<FlowMap>>,
    sources: Arc<Vec<Placed>>,
}

impl PartialEq for Steady {
    fn eq(&self, other: &Self) -> bool {
        let same_map = match (&self.map, &other.map) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        same_map
            && self.ambient == other.ambient
            && self.ground == other.ground
            && *self.sources == *other.sources
    }
}

impl std::fmt::Debug for Steady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Steady")
            .field("ambient", &self.ambient)
            .finish_non_exhaustive()
    }
}

/// Vent partout dans le monde, à l'instant du dernier tick. Présent dès qu'une scène a un
/// `Environment` ou une source de vent ; absent, l'air est immobile.
#[derive(Resource, Clone)]
pub struct WindField {
    ambient: Ambient,
    speed: f32,
    along: Vec3,
    turbulence: Gusts,
    /// Hauteur du sol hors de la carte.
    ground: f32,
    map: Option<Arc<FlowMap>>,
    /// Ancienne carte et part qu'elle garde pendant le passage à la nouvelle.
    fading: Option<(Arc<FlowMap>, f32)>,
    sources: Arc<Vec<Placed>>,
    /// Souffles au sol des averses et des orages.
    outflows: Arc<Vec<Outflow>>,
    /// Souffle des appareils en vol : change à chaque tick, compté avec les rafales.
    washes: Arc<Vec<Placed>>,
}

impl WindField {
    pub(crate) fn new(
        ambient: Ambient,
        ground: f32,
        map: Option<Arc<FlowMap>>,
        fading: Option<(Arc<FlowMap>, f32)>,
        sources: Arc<Vec<Placed>>,
        washes: Arc<Vec<Placed>>,
    ) -> Self {
        let speed = ambient.wind.length();
        let heading = ambient.wind.normalize_or(Vec2::X);
        let along = Vec3::new(heading.x, 0.0, heading.y);
        let sigma = speed * gust_factor(ambient.roughness) * ambient.gusts;
        Self {
            ambient,
            speed,
            along,
            turbulence: Gusts::new(sigma, along, ambient.drift),
            ground,
            map,
            fading,
            sources,
            washes,
            outflows: Arc::default(),
        }
    }

    /// Ajoute l'air froid que soufflent les averses et les orages.
    pub(crate) fn with_outflows(mut self, outflows: Vec<Outflow>) -> Self {
        self.outflows = Arc::new(outflows);
        self
    }

    /// Le même vent, sans les averses trop lointaines pour souffler à moins de `reach` mètres
    /// de `p` : un front en compte des dizaines.
    pub(crate) fn near(&self, p: Vec3, reach: f32) -> Self {
        let mut near = self.clone();
        if self.outflows.len() > 1 {
            let at = DVec2::new(f64::from(p.x), f64::from(p.z));
            let heard =
                |o: &&Outflow| o.center.distance(at) < f64::from(reach) + 4.0 * f64::from(o.radius);
            near.outflows = Arc::new(self.outflows.iter().filter(heard).copied().collect());
        }
        near
    }

    /// Souffle (X, Z) des averses à 10 m du sol en terrain dégagé (m/s).
    #[must_use]
    pub fn outflow_at(&self, p: Vec3) -> Vec2 {
        let at = DVec2::new(f64::from(p.x), f64::from(p.z));
        self.outflows.iter().map(|o| o.at(at)).sum()
    }

    /// Vent en `p` (m/s) à cet instant : rafales, abri, sources locales et souffle des
    /// appareils en vol compris.
    #[must_use]
    pub fn at(&self, p: Vec3) -> Vec3 {
        self.sample(p, true)
    }

    /// Vent en `p` (m/s) sans la turbulence ni le souffle des appareils en vol.
    #[must_use]
    pub fn mean_at(&self, p: Vec3) -> Vec3 {
        self.sample(p, false)
    }

    /// Souffle en `p` (m/s) des seules sources locales (ventilateurs, rotors…), murs compris.
    #[must_use]
    pub fn blown_at(&self, p: Vec3) -> Vec3 {
        self.blown(self.sources.iter(), p)
    }

    /// Vent moyen en `p` (m/s) si le décor n'existait pas : charge de calcul d'un bâtiment.
    #[must_use]
    pub fn open_at(&self, p: Vec3) -> Vec3 {
        let height = p.y - self.ground_at(p);
        let z0 = self.ambient.roughness;
        let free = self.aloft(height, self.along * height_factor(height, z0)) * self.speed;
        let storm = self.outflow_at(p) * outflow_factor(height, z0);
        free + Vec3::new(storm.x, 0.0, storm.y)
    }

    /// Part du vent libre qui reste en `p` : 0 à l'abri, plus de 1 dans un passage étroit.
    #[must_use]
    pub fn exposure(&self, p: Vec3) -> f32 {
        let free = height_factor(p.y - self.ground_at(p), self.ambient.roughness);
        if free <= 0.0 {
            return 0.0;
        }
        self.unit_flow(p, free).length() / free
    }

    /// Hauteur du sol sous `p`.
    #[must_use]
    pub fn ground_at(&self, p: Vec3) -> f32 {
        self.map
            .as_ref()
            .and_then(|m| m.ground(p))
            .unwrap_or(self.ground)
    }

    /// Vent moyen (X, Z) à 10 m du sol en terrain dégagé (m/s).
    #[must_use]
    pub fn reference(&self) -> Vec2 {
        self.ambient.wind
    }

    /// Aucun vent nulle part.
    #[must_use]
    pub fn is_calm(&self) -> bool {
        self.speed <= 0.0
            && self.sources.is_empty()
            && self.outflows.is_empty()
            && self.washes.is_empty()
    }

    /// Nombre de cases et taille d'une case (m) de la carte des abris.
    #[must_use]
    pub fn map_size(&self) -> Option<(usize, f32)> {
        self.map.as_ref().map(|m| m.size())
    }

    pub(crate) fn ambient(&self) -> Ambient {
        self.ambient
    }

    pub(crate) fn sources(&self) -> &[Placed] {
        &self.sources
    }

    /// Majorant du vent en `p` sans les sources locales : le vent moyen et une rafale de
    /// quatre écarts types.
    pub(crate) fn ceiling(&self, p: Vec3) -> f32 {
        if self.speed <= 0.0 {
            return 0.0;
        }
        let free = height_factor(p.y - self.ground_at(p), self.ambient.roughness);
        let flow = self.unit_flow(p, free).length();
        let gust = 4.0 * gust_factor(self.ambient.roughness) * self.ambient.gusts;
        self.speed * (flow + gust * (flow / free.max(0.1)).min(2.0))
    }

    /// Majorant du souffle des sources locales et des averses en `p`, murs ignorés.
    pub(crate) fn blast(&self, p: Vec3) -> f32 {
        let local: f32 = self
            .sources
            .iter()
            .chain(self.washes.iter().filter(|w| w.is_near(p)))
            .map(|s| s.at(p).length())
            .sum();
        if self.outflows.is_empty() {
            return local;
        }
        let height = p.y - self.ground_at(p);
        // Un passage étroit double le vent au plus.
        local
            + 2.0
                * self.outflow_at(p).length()
                * outflow_factor(height.max(10.0), self.ambient.roughness)
    }

    /// Le vent passe-t-il en ce moment d'une carte à la suivante ?
    pub(crate) fn is_fading(&self) -> bool {
        self.fading.is_some()
    }

    /// Vent moyen pour 1 m/s à 10 m.
    fn unit_flow(&self, p: Vec3, free: f32) -> Vec3 {
        let of = |map: &FlowMap| -> Vec3 {
            let Some(v) = map.at(p) else {
                return self.along * free;
            };
            // La direction a pu tourner un peu depuis le calcul de la carte.
            let turned =
                Vec2::new(self.along.x, self.along.z).rotate(map.heading * Vec2::new(1.0, -1.0));
            let flat = turned.rotate(Vec2::new(v.x, v.z));
            Vec3::new(flat.x, v.y, flat.y)
        };
        match (&self.map, &self.fading) {
            (Some(map), Some((old, part))) => of(map).lerp(of(old), *part),
            (Some(map), None) => of(map),
            (None, Some((old, part))) => (self.along * free).lerp(of(old), *part),
            (None, None) => self.along * free,
        }
    }

    /// `flow` (vent pour 1 m/s à 10 m) rejoint en altitude le vent qui pousse les nuages.
    fn aloft(&self, height: f32, flow: Vec3) -> Vec3 {
        aloft(height, Vec2::new(self.along.x, self.along.z)).map_or(flow, |(high, part)| {
            flow.lerp(Vec3::new(high.x, 0.0, high.y), part)
        })
    }

    fn sample(&self, p: Vec3, gusts: bool) -> Vec3 {
        let still = self.still(p);
        if gusts {
            self.gusty(&still)
        } else {
            still.mean + self.storm(&still)
        }
    }

    /// Souffle des averses, à l'abri ou non du décor.
    fn storm(&self, still: &Still) -> Vec3 {
        if self.outflows.is_empty() || still.open <= 0.0 {
            return Vec3::ZERO;
        }
        let blow = self.outflow_at(still.p) * still.open;
        Vec3::new(blow.x, 0.0, blow.y)
    }

    /// Tout ce qui ne change pas en `p` tant que [`Self::steady`] reste le même.
    pub(crate) fn still(&self, p: Vec3) -> Still {
        let mut still = Still {
            p,
            ..Still::default()
        };
        if !p.is_finite() {
            still.p = Vec3::ZERO;
            return still;
        }
        let height = p.y - self.ground_at(p);
        let free = height_factor(height, self.ambient.roughness);
        let flow = self.unit_flow(p, free);
        // Freiné ou accéléré par le décor.
        let share = (flow.length() / free.max(0.1)).min(2.0);
        if height > 0.0 {
            still.open = share * outflow_factor(height, self.ambient.roughness);
        }
        if self.speed > 0.0 {
            still.mean = self.aloft(height, flow) * self.speed;
            if height > 0.0 {
                // La rafale suit l'écoulement : déviée, freinée ou accélérée comme lui.
                still.strength = share;
                // Au ras du sol, l'air ne monte ni ne descend.
                still.rise = (height / 5.0).min(1.0);
                let flat = Vec2::new(flow.x, flow.z);
                if flat.length_squared() > 1e-6 {
                    still.turn = Vec2::new(self.along.x, -self.along.z).rotate(flat.normalize());
                }
            }
        }
        still.mean += self.blown_at(p);
        still
    }

    /// Souffle de `sources` en `p`, murs compris.
    fn blown<'a>(&self, sources: impl Iterator<Item = &'a Placed>, p: Vec3) -> Vec3 {
        let mut sum = Vec3::ZERO;
        for source in sources {
            let blow = source.at(p);
            if blow == Vec3::ZERO {
                continue;
            }
            let through = match &self.map {
                Some(map) if source.is_blocked_by_walls() => map.clear_between(source.position, p),
                _ => 1.0,
            };
            sum += blow * through;
        }
        sum
    }

    /// Vent de cet instant à partir de la part immobile.
    pub(crate) fn gusty(&self, still: &Still) -> Vec3 {
        let washes = self.washes.iter().filter(|w| w.is_near(still.p));
        let steady = still.mean + self.storm(still) + self.blown(washes, still.p);
        if still.strength <= 0.0 {
            return steady;
        }
        let gust = self.turbulence.at(still.p);
        let flat = still.turn.rotate(Vec2::new(gust.x, gust.z));
        steady + Vec3::new(flat.x, gust.y * still.rise, flat.y) * still.strength
    }

    /// Ce dont dépendent les [`Still`] ; `None` pendant le passage d'une carte à l'autre.
    pub(crate) fn steady(&self) -> Option<Steady> {
        (!self.is_fading()).then(|| Steady {
            ambient: Ambient {
                drift: [0.0; 2],
                ..self.ambient
            },
            ground: self.ground,
            map: self.map.clone(),
            sources: Arc::clone(&self.sources),
        })
    }

    /// Rugosité du sol (m).
    #[must_use]
    pub fn roughness(&self) -> f32 {
        self.ambient.roughness
    }

    /// Le même vent `seconds` secondes plus tard (ou plus tôt) : image entre deux ticks.
    #[must_use]
    pub fn later(&self, seconds: f32) -> Self {
        let mut later = self.clone();
        for (drift, wind) in later
            .ambient
            .drift
            .iter_mut()
            .zip(self.ambient.wind.to_array())
        {
            *drift += wind * seconds;
        }
        let sigma = self.speed * gust_factor(self.ambient.roughness) * self.ambient.gusts;
        later.turbulence = Gusts::new(sigma, self.along, later.ambient.drift);
        later
    }
}
