//! Le champ de vent d'un instant.

use std::sync::Arc;

use bevy_ecs::resource::Resource;
use glam::{Vec2, Vec3};
use se_ecs::Environment;

use crate::flow::FlowMap;
use crate::gust::Gusts;
use crate::profile::{gust_factor, height_factor};
use crate::source::Placed;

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
        Self {
            wind: if wind.is_finite() { wind } else { Vec2::ZERO },
            gusts: if env.gusts.is_finite() {
                env.gusts.max(0.0)
            } else {
                0.0
            },
            roughness: env.roughness,
            drift: env.wind_drift,
        }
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
}

impl WindField {
    pub(crate) fn new(
        ambient: Ambient,
        ground: f32,
        map: Option<Arc<FlowMap>>,
        fading: Option<(Arc<FlowMap>, f32)>,
        sources: Arc<Vec<Placed>>,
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
        }
    }

    /// Vent en `p` (m/s) à cet instant : rafales, abri et sources locales compris.
    #[must_use]
    pub fn at(&self, p: Vec3) -> Vec3 {
        self.sample(p, true)
    }

    /// Vent en `p` (m/s) sans les rafales.
    #[must_use]
    pub fn mean_at(&self, p: Vec3) -> Vec3 {
        self.sample(p, false)
    }

    /// Vent moyen en `p` (m/s) si le décor n'existait pas : charge de calcul d'un bâtiment.
    #[must_use]
    pub fn open_at(&self, p: Vec3) -> Vec3 {
        let height = p.y - self.ground_at(p);
        self.along * (self.speed * height_factor(height, self.ambient.roughness))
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
        self.speed <= 0.0 && self.sources.is_empty()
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

    /// Majorant du souffle des sources locales en `p`, murs ignorés.
    pub(crate) fn blast(&self, p: Vec3) -> f32 {
        self.sources.iter().map(|s| s.at(p).length()).sum()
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

    fn sample(&self, p: Vec3, gusts: bool) -> Vec3 {
        if !p.is_finite() {
            return Vec3::ZERO;
        }
        let mut wind = Vec3::ZERO;
        if self.speed > 0.0 {
            let height = p.y - self.ground_at(p);
            let free = height_factor(height, self.ambient.roughness);
            let flow = self.unit_flow(p, free);
            wind = flow * self.speed;
            if gusts && height > 0.0 {
                let strength = flow.length() / free.max(0.1);
                let mut gust = self.turbulence.at(p);
                // Au ras du sol, l'air ne monte ni ne descend.
                gust.y *= (height / 5.0).min(1.0);
                // La rafale suit l'écoulement : déviée, freinée ou accélérée comme lui.
                let flat = Vec2::new(flow.x, flow.z);
                if flat.length_squared() > 1e-6 {
                    let turn = Vec2::new(self.along.x, -self.along.z).rotate(flat.normalize());
                    let g = turn.rotate(Vec2::new(gust.x, gust.z));
                    gust = Vec3::new(g.x, gust.y, g.y);
                }
                wind += gust * strength.min(2.0);
            }
        }
        for source in self.sources.iter() {
            let blow = source.at(p);
            if blow == Vec3::ZERO {
                continue;
            }
            let through = match &self.map {
                Some(map) if source.is_blocked_by_walls() => map.clear_between(source.position, p),
                _ => 1.0,
            };
            wind += blow * through;
        }
        wind
    }
}
