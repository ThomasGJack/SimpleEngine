//! Circulation d'une ville (phase 65) : voitures sur les rues avec feux tricolores et
//! files d'attente, avions en circuit au-dessus de la ville.
//!
//! Tout est déterministe et à pas fixe : la simulation vit dans la ressource
//! [`TrafficSim`] (serveur autoritaire), le système [`traffic_step`] avance d'un tick et
//! recopie les poses dans le `Transform3d` des entités marquées [`TrafficCar`] ou
//! [`Aircraft`]. Le client n'a qu'à afficher (positions interpolées).
//!
//! Modèle des voitures : la ville est une grille de rues pleine longueur
//! ([`City::roads`]) ; chaque rue a une ou deux voies par sens (conduite à droite). Aux
//! carrefours, un feu par carrefour (cycle décalé) alterne les axes ; une voiture garde
//! ses distances avec celle qui la précède (freinage borné), s'arrête au feu rouge, puis
//! tourne au hasard (à droite, à gauche ou tout droit) en franchissant le carrefour.

use bevy_ecs::prelude::*;
use glam::{Vec2, Vec3};
use se_core::{Engine, FixedStep};
use se_ecs::{EcsError, Transform3d};
use se_nav::{NavAgent, Rng};
use serde::{Deserialize, Serialize};

use crate::{City, PopulateError};

/// Longueur d'une voiture (m), pour les distances de sécurité.
pub const CAR_LENGTH: f32 = 4.4;
/// Hauteur (m) de l'origine d'une voiture au-dessus de la route : ses roues touchent le sol,
/// comme celles d'une voiture à conduire (`ride_height`).
pub const CAR_HEIGHT: f32 = 0.5;
/// Distance minimale à l'arrêt entre deux voitures (m).
const MIN_GAP: f32 = 2.0;
/// Accélération (m/s²).
const ACCEL: f32 = 2.5;
/// Freinage confortable (m/s²).
const BRAKE: f32 = 6.0;
/// Recul de la ligne d'arrêt au bord du carrefour (m) : le passage piéton (3 m) reste libre.
const STOP_LINE: f32 = 3.5;
/// Largeur des passages piétons, au bord de chaque carrefour (m).
pub const CROSSWALK: f32 = 3.0;
/// Une voiture attend au plus ce temps (s) un piéton immobile sur sa voie, puis repart : un
/// joueur absent ne bloque pas la ville.
const PEDESTRIAN_PATIENCE: f32 = 15.0;
/// Temps (s) pendant lequel elle l'ignore ensuite.
const PEDESTRIAN_IGNORED: f32 = 5.0;
/// Cycle d'un feu (s) : vert axe nord-sud, orange, rouge partout, vert axe est-ouest…
pub const LIGHT_CYCLE: f32 = 32.0;
/// Durée du vert pour un axe (s).
const GREEN: f32 = 12.5;
/// Durée de l'orange (s).
const AMBER: f32 = 2.5;

/// Axe d'une rue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Axis {
    /// Rue orientée selon Z (x constant).
    NorthSouth,
    /// Rue orientée selon X (z constant).
    EastWest,
}

impl Axis {
    fn other(self) -> Self {
        match self {
            Self::NorthSouth => Self::EastWest,
            Self::EastWest => Self::NorthSouth,
        }
    }
}

/// Une rue vue par la circulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Street {
    /// Coordonnée fixe : x pour une rue nord-sud, z pour une rue est-ouest.
    pub center: f32,
    /// Demi-largeur de la chaussée.
    pub half_width: f32,
    /// Voies par sens (1 ou 2).
    pub lanes: u8,
}

/// Réseau : rues des deux axes (triées par `center`). Chaque rue nord-sud croise chaque
/// rue est-ouest.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrafficNetwork {
    /// Rues nord-sud (x croissant).
    pub north_south: Vec<Street>,
    /// Rues est-ouest (z croissant).
    pub east_west: Vec<Street>,
}

impl TrafficNetwork {
    /// Réseau d'une ville générée.
    ///
    /// # Errors
    /// Ville sans au moins deux rues dans chaque axe.
    pub fn from_city(city: &City) -> Result<Self, PopulateError> {
        let mut north_south = Vec::new();
        let mut east_west = Vec::new();
        for road in &city.roads {
            let size = road.rect.size();
            let center = road.rect.center();
            if size.y >= size.x {
                let half_width = size.x * 0.5;
                north_south.push(Street {
                    center: center.x,
                    half_width,
                    lanes: if half_width >= 5.5 { 2 } else { 1 },
                });
            } else {
                let half_width = size.y * 0.5;
                east_west.push(Street {
                    center: center.y,
                    half_width,
                    lanes: if half_width >= 5.5 { 2 } else { 1 },
                });
            }
        }
        if north_south.len() < 2 || east_west.len() < 2 {
            return Err(PopulateError::InvalidParam(format!(
                "circulation : il faut au moins 2 rues par axe, la ville a {} rues nord-sud et {} est-ouest",
                north_south.len(),
                east_west.len()
            )));
        }
        north_south.sort_by(|a, b| a.center.total_cmp(&b.center));
        east_west.sort_by(|a, b| a.center.total_cmp(&b.center));
        Ok(Self {
            north_south,
            east_west,
        })
    }

    fn streets(&self, axis: Axis) -> &[Street] {
        match axis {
            Axis::NorthSouth => &self.north_south,
            Axis::EastWest => &self.east_west,
        }
    }

    /// Rues qui croisent une rue de l'axe `axis` (l'autre axe).
    fn crossings(&self, axis: Axis) -> &[Street] {
        self.streets(axis.other())
    }

    /// Longueur totale de voies (m), pour répartir les voitures.
    #[must_use]
    pub fn lane_length(&self) -> f32 {
        let span = |s: &[Street]| match (s.first(), s.last()) {
            (Some(a), Some(b)) => b.center - a.center,
            _ => 0.0,
        };
        let ns: f32 = self
            .north_south
            .iter()
            .map(|s| f32::from(s.lanes) * 2.0)
            .sum();
        let ew: f32 = self
            .east_west
            .iter()
            .map(|s| f32::from(s.lanes) * 2.0)
            .sum();
        ns * span(&self.east_west) + ew * span(&self.north_south)
    }

    /// Tronçons de chaussée entre deux carrefours, passages piétons de `crosswalk` m
    /// exclus : `(centre (x, z), demi-tailles (x, z))`. Posés en `NavObstacle`, ils gardent
    /// les piétons sur les trottoirs et les font traverser aux carrefours.
    #[must_use]
    pub fn road_segments(&self, crosswalk: f32) -> Vec<(Vec2, Vec2)> {
        let mut out = Vec::new();
        for (axis, streets) in [
            (Axis::NorthSouth, &self.north_south),
            (Axis::EastWest, &self.east_west),
        ] {
            let crossings = self.crossings(axis);
            for street in streets {
                for pair in crossings.windows(2) {
                    let a = pair[0].center + pair[0].half_width + crosswalk;
                    let b = pair[1].center - pair[1].half_width - crosswalk;
                    if b - a < 1.0 {
                        continue;
                    }
                    let (mid, half) = ((a + b) * 0.5, (b - a) * 0.5);
                    out.push(match axis {
                        Axis::NorthSouth => (
                            Vec2::new(street.center, mid),
                            Vec2::new(street.half_width, half),
                        ),
                        Axis::EastWest => (
                            Vec2::new(mid, street.center),
                            Vec2::new(half, street.half_width),
                        ),
                    });
                }
            }
        }
        out
    }

    /// Centre des carrefours, passages piétons exclus : `(centre (x, z), demi-tailles)`. Avec
    /// [`Self::road_segments`], les piétons ne traversent que sur les passages.
    #[must_use]
    pub fn crossroads(&self) -> Vec<(Vec2, Vec2)> {
        self.north_south
            .iter()
            .flat_map(|ns| {
                self.east_west.iter().map(|ew| {
                    (
                        Vec2::new(ns.center, ew.center),
                        Vec2::new(ns.half_width, ew.half_width),
                    )
                })
            })
            .collect()
    }

    /// Passage piéton en `p` (x, z) : carrefour (rue nord-sud, rue est-ouest), axe de la rue
    /// traversée et largeur de la chaussée. `None` ailleurs.
    #[must_use]
    pub fn crosswalk_at(&self, p: Vec2) -> Option<(usize, usize, Axis, f32)> {
        let on = |streets: &[Street], at: f32, margin: f32| {
            streets
                .iter()
                .position(|s| (at - s.center).abs() < s.half_width + margin)
        };
        match (
            on(&self.north_south, p.x, 0.0),
            on(&self.east_west, p.y, 0.0),
        ) {
            (Some(ns), None) => {
                let ew = on(&self.east_west, p.y, CROSSWALK)?;
                Some((
                    ns,
                    ew,
                    Axis::NorthSouth,
                    self.north_south[ns].half_width * 2.0,
                ))
            }
            (None, Some(ew)) => {
                let ns = on(&self.north_south, p.x, CROSSWALK)?;
                Some((ns, ew, Axis::EastWest, self.east_west[ew].half_width * 2.0))
            }
            _ => None,
        }
    }

    /// État du feu pour l'axe `axis` au carrefour (`ns`, `ew`) à l'instant `time` (s).
    #[must_use]
    pub fn light(&self, ns: usize, ew: usize, axis: Axis, time: f32) -> Light {
        // Décalage par carrefour (« onde verte » approximative le long des avenues).
        let offset = ((ns as f32) * 3.7 + (ew as f32) * 5.3) % LIGHT_CYCLE;
        let t = (time + offset).rem_euclid(LIGHT_CYCLE);
        let half = LIGHT_CYCLE * 0.5;
        let local = match axis {
            Axis::NorthSouth => t,
            Axis::EastWest => (t + half) % LIGHT_CYCLE,
        };
        if local < GREEN {
            Light::Green
        } else if local < GREEN + AMBER {
            Light::Amber
        } else {
            Light::Red
        }
    }
}

/// Couleur d'un feu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Light {
    /// Passer.
    Green,
    /// S'arrêter si possible.
    Amber,
    /// S'arrêter.
    Red,
}

/// Une voiture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Car {
    /// Axe de la rue suivie.
    pub axis: Axis,
    /// Indice de la rue dans son axe.
    pub street: usize,
    /// Sens : +1 (coordonnée croissante) ou -1.
    pub dir: i8,
    /// Voie (0 = près du centre).
    pub lane: u8,
    /// Coordonnée le long de la rue (z pour nord-sud, x pour est-ouest).
    pub s: f32,
    /// Vitesse (m/s).
    pub speed: f32,
    /// Vitesse de croisière (m/s).
    pub cruise: f32,
    /// Hasard propre à la voiture (choix aux carrefours).
    pub rng: Rng,
    /// Temps passé à l'arrêt devant un piéton (s).
    #[serde(default)]
    pub waited: f32,
}

/// Un avion en circuit elliptique.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flight {
    /// Centre du circuit `(x, z)`.
    pub center: Vec2,
    /// Demi-axes `(x, z)` (m).
    pub radii: Vec2,
    /// Altitude (m).
    pub altitude: f32,
    /// Vitesse (m/s).
    pub speed: f32,
    /// Angle courant sur l'ellipse (radians).
    pub angle: f32,
    /// Sens : +1 anti-horaire vu de dessus, -1 horaire.
    pub dir: f32,
}

/// Pose calculée : position, lacet et roulis (degrés).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    /// Position.
    pub position: Vec3,
    /// Lacet (degrés, 0 = face à -Z comme la navigation).
    pub yaw_degrees: f32,
    /// Roulis (degrés).
    pub roll_degrees: f32,
}

/// Réglages de la circulation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrafficParams {
    /// Graine.
    pub seed: u64,
    /// Nombre de voitures.
    pub cars: u32,
    /// Vitesses de croisière `[min, max]` (m/s).
    pub speed: [f32; 2],
    /// Nombre d'avions.
    pub planes: u32,
    /// Altitudes `[min, max]` (m).
    pub altitude: [f32; 2],
    /// Probabilité de tourner à un carrefour (0-1).
    pub turn_chance: f32,
}

impl Default for TrafficParams {
    fn default() -> Self {
        Self {
            seed: 65,
            cars: 400,
            speed: [8.0, 14.0],
            planes: 6,
            altitude: [140.0, 420.0],
            turn_chance: 0.35,
        }
    }
}

/// Statistiques d'un tick.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TrafficStats {
    /// Voitures.
    pub cars: u32,
    /// Voitures à l'arrêt (< 0,5 m/s).
    pub stopped: u32,
    /// Vitesse moyenne (m/s).
    pub mean_speed: f32,
    /// Carrefours franchis depuis le début.
    pub crossings: u64,
    /// Virages pris depuis le début.
    pub turns: u64,
    /// Avions.
    pub planes: u32,
}

/// Simulation de la circulation (ressource ECS).
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrafficSim {
    /// Réseau.
    pub network: TrafficNetwork,
    /// Voitures (l'indice sert d'identifiant).
    pub cars: Vec<Car>,
    /// Avions.
    pub flights: Vec<Flight>,
    /// Instant dans le cycle des feux (s, 0 à [`LIGHT_CYCLE`]).
    pub time: f32,
    /// Réglages.
    pub params: TrafficParams,
    /// Statistiques.
    pub stats: TrafficStats,
}

/// Voiture `index` de [`TrafficSim`] (son `Transform3d` suit la simulation).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TrafficCar {
    /// Indice dans [`TrafficSim::cars`].
    pub index: u32,
}

/// Avion `index` de [`TrafficSim`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Aircraft {
    /// Indice dans [`TrafficSim::flights`].
    pub index: u32,
}

impl Flight {
    /// Rayon moyen du circuit (m).
    fn mean_radius(&self) -> f32 {
        ((self.radii.x + self.radii.y) * 0.5).max(1.0)
    }

    /// Le même vol `dt` secondes plus tard. La position ne dépend que du temps : un client
    /// peut l'afficher sans la recevoir du serveur (phase 65).
    #[must_use]
    pub fn after(&self, dt: f32) -> Self {
        Self {
            angle: (self.angle + self.dir * self.speed / self.mean_radius() * dt)
                .rem_euclid(std::f32::consts::TAU),
            ..self.clone()
        }
    }

    /// Pose de l'avion (penché dans le virage).
    #[must_use]
    pub fn pose(&self) -> Pose {
        let (sin, cos) = self.angle.sin_cos();
        let p = self.center + Vec2::new(cos * self.radii.x, sin * self.radii.y);
        let tangent = Vec2::new(-sin * self.radii.x, cos * self.radii.y) * self.dir;
        let t = tangent.normalize_or(Vec2::X);
        // Rayon de courbure local → roulis (v² / r g).
        let curvature = (self.radii.x * self.radii.y)
            / (self.radii.x.powi(2) * sin * sin + self.radii.y.powi(2) * cos * cos).powf(1.5);
        // Même signe que les véhicules (`se_vehicle`) : roulis = atan(v · vitesse de lacet / g) ;
        // un circuit anti-horaire (dir > 0) fait décroître le lacet.
        let roll = -(self.speed * self.speed * curvature / 9.81)
            .atan()
            .to_degrees()
            * self.dir;
        Pose {
            position: Vec3::new(p.x, self.altitude, p.y),
            yaw_degrees: (-t.x).atan2(-t.y).to_degrees(),
            roll_degrees: roll,
        }
    }
}

impl TrafficSim {
    /// Place `params.cars` voitures sur les voies (espacées, sans chevauchement) et
    /// `params.planes` avions autour de la ville.
    ///
    /// # Errors
    /// Ville trop petite, trop de voitures pour la longueur de voies, réglages invalides.
    pub fn new(city: &City, params: TrafficParams) -> Result<Self, PopulateError> {
        let network = TrafficNetwork::from_city(city)?;
        let bad = |m: String| Err(PopulateError::InvalidParam(m));
        if !(params.speed[0] > 0.0 && params.speed[1] >= params.speed[0]) {
            return bad(format!(
                "circulation : vitesses {:?} invalides ([min, max] > 0)",
                params.speed
            ));
        }
        if !(0.0..=1.0).contains(&params.turn_chance) {
            return bad(format!(
                "circulation : turn_chance {} hors de 0..1",
                params.turn_chance
            ));
        }
        let capacity = (network.lane_length() / (CAR_LENGTH + MIN_GAP * 4.0)) as u32;
        if params.cars > capacity {
            return bad(format!(
                "circulation : {} voitures demandées, au plus {capacity} pour {:.0} m de voies",
                params.cars,
                network.lane_length()
            ));
        }
        let mut rng = Rng::new(params.seed);
        let mut cars: Vec<Car> = Vec::with_capacity(params.cars as usize);
        let mut attempts = 0u32;
        while cars.len() < params.cars as usize && attempts < params.cars.saturating_mul(50) {
            attempts += 1;
            let axis = if rng.chance(0.5) {
                Axis::NorthSouth
            } else {
                Axis::EastWest
            };
            let streets = network.streets(axis);
            let crossings = network.crossings(axis);
            let street = rng.below(streets.len());
            let (Some(first), Some(last)) = (crossings.first(), crossings.last()) else {
                continue;
            };
            let dir: i8 = if rng.chance(0.5) { 1 } else { -1 };
            let lane = rng.below(usize::from(streets[street].lanes)) as u8;
            let s = rng.range(first.center + 8.0, last.center - 8.0);
            let clear = cars.iter().all(|c| {
                c.axis != axis
                    || c.street != street
                    || c.dir != dir
                    || c.lane != lane
                    || (c.s - s).abs() > CAR_LENGTH + MIN_GAP * 3.0
            });
            if !clear {
                continue;
            }
            let cruise = rng.range(params.speed[0], params.speed[1]);
            let car_rng = rng.fork(cars.len() as u64 + 1);
            cars.push(Car {
                axis,
                street,
                dir,
                lane,
                s,
                speed: cruise * 0.5,
                cruise,
                rng: car_rng,
                waited: 0.0,
            });
        }
        if cars.len() < params.cars as usize {
            return bad(format!(
                "circulation : seulement {} voitures placées sur {} (voies trop chargées)",
                cars.len(),
                params.cars
            ));
        }
        let b = city.bounds;
        let half = b.size() * 0.5;
        let flights = (0..params.planes)
            .map(|_| Flight {
                center: b.center() + Vec2::new(rng.range(-0.3, 0.3), rng.range(-0.3, 0.3)) * half,
                radii: Vec2::new(
                    half.x * rng.range(0.6, 1.4) + 150.0,
                    half.y * rng.range(0.6, 1.4) + 150.0,
                ),
                altitude: rng.range(params.altitude[0], params.altitude[1]),
                speed: rng.range(55.0, 85.0),
                angle: rng.range(0.0, std::f32::consts::TAU),
                dir: if rng.chance(0.5) { 1.0 } else { -1.0 },
            })
            .collect();
        let mut sim = Self {
            network,
            cars,
            flights,
            time: 0.0,
            params,
            stats: TrafficStats::default(),
        };
        sim.refresh_stats();
        Ok(sim)
    }

    /// `true` si un piéton qui s'engage maintenant en `p` à `speed` m/s a le temps de
    /// traverser : les voitures de la rue ont le feu rouge jusqu'à son arrivée.
    #[must_use]
    pub fn can_cross(&self, p: Vec2, speed: f32) -> bool {
        let Some((ns, ew, axis, width)) = self.network.crosswalk_at(p) else {
            return true;
        };
        // Le rouge dure 17 s : même le plus lent traverse la plus large avenue.
        let needed = (width / speed.max(0.5)).min(LIGHT_CYCLE - GREEN - AMBER - 3.0);
        let red = |time| self.network.light(ns, ew, axis, time) == Light::Red;
        red(self.time) && red(self.time + needed)
    }

    /// Pose de la voiture `index`.
    #[must_use]
    pub fn car_pose(&self, index: usize) -> Option<Pose> {
        let car = self.cars.get(index)?;
        let street = self.network.streets(car.axis).get(car.street)?;
        let lanes = f32::from(street.lanes.max(1));
        let offset = street.half_width * (f32::from(car.lane) + 0.5) / lanes;
        let dir = f32::from(car.dir);
        // Conduite à droite : la droite de l'avant (fx, fz) est (-fz, fx).
        let (position, forward) = match car.axis {
            Axis::NorthSouth => (
                Vec2::new(street.center - dir * offset, car.s),
                Vec2::new(0.0, dir),
            ),
            Axis::EastWest => (
                Vec2::new(car.s, street.center + dir * offset),
                Vec2::new(dir, 0.0),
            ),
        };
        Some(Pose {
            position: Vec3::new(position.x, CAR_HEIGHT, position.y),
            yaw_degrees: (-forward.x).atan2(-forward.y).to_degrees(),
            roll_degrees: 0.0,
        })
    }

    /// Pose de l'avion `index` (penché dans le virage).
    #[must_use]
    pub fn flight_pose(&self, index: usize) -> Option<Pose> {
        self.flights.get(index).map(Flight::pose)
    }

    /// Avance la simulation de `dt` secondes (ordre fixe : même résultat à chaque exécution).
    pub fn step(&mut self, dt: f32) {
        self.step_with_pedestrians(dt, &[]);
    }

    /// Comme [`Self::step`], mais les voitures freinent devant les piétons `(x, z)` qui sont
    /// sur leur voie (traversées).
    pub fn step_with_pedestrians(&mut self, dt: f32, pedestrians: &[Vec2]) {
        if dt <= 0.0 {
            return;
        }
        // Ramené au premier cycle des feux : après des jours, `+ dt` ne changerait plus rien.
        self.time = (self.time + dt) % LIGHT_CYCLE;
        // Voitures regroupées par voie, triées dans le sens de la marche : chacune ne voit
        // que celle qui la précède.
        let mut order: Vec<usize> = (0..self.cars.len()).collect();
        order.sort_by(|&a, &b| {
            let (ca, cb) = (&self.cars[a], &self.cars[b]);
            (ca.axis as u8, ca.street, ca.dir, ca.lane)
                .cmp(&(cb.axis as u8, cb.street, cb.dir, cb.lane))
                .then_with(|| (f32::from(cb.dir) * cb.s).total_cmp(&(f32::from(ca.dir) * ca.s)))
                .then(a.cmp(&b))
        });
        let walkers = PedestrianGrid::new(pedestrians);
        let mut leader: Option<(Axis, usize, i8, u8, f32, f32)> = None;
        let mut targets = vec![0.0f32; self.cars.len()];
        let mut waited = vec![0.0f32; self.cars.len()];
        for &i in &order {
            let car = &self.cars[i];
            let key = (car.axis, car.street, car.dir, car.lane);
            let mut free = f32::INFINITY;
            if let Some((a, s, d, l, ls, speed)) = leader
                && (a, s, d, l) == key
            {
                free = (ls - car.s).abs() - CAR_LENGTH - MIN_GAP;
                if let Some(line) = self.blocked_exit(car, ls, speed) {
                    free = free.min(line);
                }
            }
            if let Some(stop) = self.stop_distance(car) {
                free = free.min(stop);
            }
            if let Some(gap) = self.pedestrian_gap(i, &walkers) {
                if car.waited < PEDESTRIAN_PATIENCE {
                    // Arrêtée par ce piéton, et par rien d'autre.
                    if car.speed < 0.1 && gap < 0.5 && gap < free {
                        waited[i] = car.waited + dt;
                    }
                    free = free.min(gap);
                } else if car.waited < PEDESTRIAN_PATIENCE + PEDESTRIAN_IGNORED {
                    waited[i] = car.waited + dt;
                }
            }
            leader = Some((key.0, key.1, key.2, key.3, car.s, car.speed));
            // Vitesse qui permet encore de s'arrêter dans l'espace libre.
            let safe = (2.0 * BRAKE * free.max(0.0)).sqrt();
            targets[i] = car.cruise.min(safe);
        }
        let mut crossings = 0u64;
        let mut turns = 0u64;
        let turn_chance = self.params.turn_chance;
        let mut lanes = LaneMap::new(&self.cars);
        for i in 0..self.cars.len() {
            let target = targets[i];
            let car = &mut self.cars[i];
            car.waited = waited[i];
            car.speed = if target > car.speed {
                (car.speed + ACCEL * dt).min(target)
            } else {
                (car.speed - BRAKE * 1.5 * dt).max(target).max(0.0)
            };
            let before = car.s;
            car.s += f32::from(car.dir) * car.speed * dt;
            let after = car.s;
            if let Some(turned) =
                Self::cross(&self.network, car, (before, after), turn_chance, &mut lanes)
            {
                crossings += 1;
                if turned {
                    turns += 1;
                }
            }
        }
        for f in &mut self.flights {
            *f = f.after(dt);
        }
        self.stats.crossings += crossings;
        self.stats.turns += turns;
        self.refresh_stats();
    }

    fn refresh_stats(&mut self) {
        let n = self.cars.len().max(1) as f32;
        self.stats.cars = self.cars.len() as u32;
        self.stats.stopped = self.cars.iter().filter(|c| c.speed < 0.5).count() as u32;
        self.stats.mean_speed = self.cars.iter().map(|c| c.speed).sum::<f32>() / n;
        self.stats.planes = self.flights.len() as u32;
    }

    /// Distance libre devant la voiture jusqu'au premier piéton sur sa voie (regard à
    /// 25 m).
    fn pedestrian_gap(&self, index: usize, walkers: &PedestrianGrid) -> Option<f32> {
        if walkers.is_empty() {
            return None;
        }
        let pose = self.car_pose(index)?;
        let yaw = pose.yaw_degrees.to_radians();
        let fwd = Vec2::new(-yaw.sin(), -yaw.cos());
        let p = Vec2::new(pose.position.x, pose.position.z);
        let car = &self.cars[index];
        let street = self.network.streets(car.axis).get(car.street)?;
        // Un piéton qui attend sur le trottoir n'arrête personne.
        let on_road = |w: Vec2| {
            let across = match car.axis {
                Axis::NorthSouth => w.x,
                Axis::EastWest => w.y,
            };
            (across - street.center).abs() < street.half_width
        };
        let mut best: Option<f32> = None;
        walkers.around(p + fwd * 13.0, 14.0, |w| {
            let d = w - p;
            let ahead = d.dot(fwd);
            let side = d.perp_dot(fwd).abs();
            if ahead > 0.0 && ahead < 25.0 && side < 1.6 && on_road(w) {
                let gap = ahead - CAR_LENGTH * 0.5 - 1.5;
                best = Some(best.map_or(gap, |b: f32| b.min(gap)));
            }
        });
        best
    }

    /// Prochain carrefour dans le sens de la marche : (indice, coordonnée).
    fn next_crossing(network: &TrafficNetwork, car: &Car) -> Option<(usize, f32)> {
        let crossings = network.crossings(car.axis);
        if car.dir > 0 {
            crossings
                .iter()
                .enumerate()
                .find(|(_, c)| c.center > car.s)
                .map(|(i, c)| (i, c.center))
        } else {
            crossings
                .iter()
                .enumerate()
                .rev()
                .find(|(_, c)| c.center < car.s)
                .map(|(i, c)| (i, c.center))
        }
    }

    /// Distance jusqu'à la ligne d'arrêt si la voiture qui précède (en `leader`, à `speed`)
    /// ne laisse pas la place de sortir du prochain carrefour : on n'y entre pas.
    fn blocked_exit(&self, car: &Car, leader: f32, speed: f32) -> Option<f32> {
        if speed > 2.0 {
            return None;
        }
        let (index, at) = Self::next_crossing(&self.network, car)?;
        let half = self.network.crossings(car.axis)[index].half_width;
        let line = (at - car.s).abs() - half - STOP_LINE - CAR_LENGTH * 0.5;
        let beyond = (leader - at) * f32::from(car.dir);
        let room = half + STOP_LINE + CAR_LENGTH * 1.5 + MIN_GAP;
        (line >= 0.0 && beyond > 0.0 && beyond < room).then_some(line)
    }

    /// Distance jusqu'à la ligne d'arrêt si le feu du prochain carrefour impose l'arrêt.
    fn stop_distance(&self, car: &Car) -> Option<f32> {
        let (index, at) = Self::next_crossing(&self.network, car)?;
        let cross = &self.network.crossings(car.axis)[index];
        let line = (at - car.s).abs() - cross.half_width - STOP_LINE - CAR_LENGTH * 0.5;
        if line < 0.0 {
            // Déjà engagée dans le carrefour : on dégage.
            return None;
        }
        let (ns, ew) = match car.axis {
            Axis::NorthSouth => (car.street, index),
            Axis::EastWest => (index, car.street),
        };
        match self.network.light(ns, ew, car.axis, self.time) {
            Light::Green => None,
            // À l'orange, on passe si on ne peut plus s'arrêter confortablement.
            Light::Amber if car.speed * car.speed / (2.0 * BRAKE) > line => None,
            Light::Amber | Light::Red => Some(line),
        }
    }

    /// Franchissement d'un carrefour entre `before` et `after` : choix de la suite.
    /// Renvoie `Some(tourné ?)` si un carrefour a été franchi.
    fn cross(
        network: &TrafficNetwork,
        car: &mut Car,
        (before, after): (f32, f32),
        turn_chance: f32,
        lanes: &mut LaneMap,
    ) -> Option<bool> {
        let crossings = network.crossings(car.axis);
        let (lo, hi) = if before <= after {
            (before, after)
        } else {
            (after, before)
        };
        let index = crossings
            .iter()
            .position(|c| c.center > lo && c.center <= hi)?;
        let last = crossings.len() - 1;
        let at_end = (car.dir > 0 && index == last) || (car.dir < 0 && index == 0);
        let here = network.streets(car.axis)[car.street].center;
        let other = network.streets(car.axis.other());
        // Sens possibles sur la rue croisée : il faut de la rue au-delà du carrefour.
        let can = |dir: i8| -> bool {
            match (dir > 0, other.first(), other.last()) {
                (true, _, Some(l)) => here < l.center - 1.0,
                (false, Some(f), _) => here > f.center + 1.0,
                _ => false,
            }
        };
        let wants_turn = at_end || car.rng.chance(turn_chance);
        if !wants_turn {
            return Some(false);
        }
        let new_axis = car.axis.other();
        let max_lane = network.streets(new_axis)[index].lanes.saturating_sub(1);
        // Sens et voie possibles, sans voiture à l'endroit où l'on s'insère.
        let mut options: Vec<(i8, u8)> = Vec::new();
        for dir in [1i8, -1] {
            if !can(dir) {
                continue;
            }
            let preferred = car.lane.min(max_lane);
            for lane in [preferred, max_lane - preferred] {
                if lanes.free(new_axis, index, dir, lane, here) {
                    options.push((dir, lane));
                    break;
                }
            }
        }
        let Some(&(dir, lane)) = options.get(car.rng.below(options.len().max(1))) else {
            if at_end {
                // Bout de rue et voies pleines : on attend au carrefour.
                car.s = crossings[index].center - f32::from(car.dir) * 0.05;
                car.speed = 0.0;
            }
            return Some(false);
        };
        let overshoot = (after - crossings[index].center).abs();
        lanes.remove(car);
        car.axis = new_axis;
        car.street = index;
        car.dir = dir;
        car.lane = lane;
        car.s = here + f32::from(dir) * overshoot;
        car.speed *= 0.6;
        lanes.insert(car);
        Some(true)
    }
}

/// Occupation des voies (position le long de la rue), pour s'insérer sans chevaucher.
struct LaneMap {
    lanes: std::collections::HashMap<(Axis, usize, i8, u8), Vec<f32>>,
}

impl LaneMap {
    fn new(cars: &[Car]) -> Self {
        let mut lanes: std::collections::HashMap<(Axis, usize, i8, u8), Vec<f32>> =
            std::collections::HashMap::new();
        for c in cars {
            lanes
                .entry((c.axis, c.street, c.dir, c.lane))
                .or_default()
                .push(c.s);
        }
        Self { lanes }
    }

    fn free(&self, axis: Axis, street: usize, dir: i8, lane: u8, at: f32) -> bool {
        self.lanes.get(&(axis, street, dir, lane)).is_none_or(|v| {
            v.iter()
                .all(|s| (s - at).abs() > CAR_LENGTH + MIN_GAP * 2.0)
        })
    }

    fn remove(&mut self, car: &Car) {
        if let Some(v) = self
            .lanes
            .get_mut(&(car.axis, car.street, car.dir, car.lane))
            && let Some(i) = v.iter().position(|s| (s - car.s).abs() < CAR_LENGTH)
        {
            v.swap_remove(i);
        }
    }

    fn insert(&mut self, car: &Car) {
        self.lanes
            .entry((car.axis, car.street, car.dir, car.lane))
            .or_default()
            .push(car.s);
    }
}

/// Piétons rangés par cases de 8 m (recherche des voisins en temps constant).
struct PedestrianGrid {
    cells: std::collections::HashMap<(i32, i32), Vec<Vec2>>,
}

const PEDESTRIAN_CELL: f32 = 8.0;

impl PedestrianGrid {
    fn new(points: &[Vec2]) -> Self {
        let mut cells: std::collections::HashMap<(i32, i32), Vec<Vec2>> =
            std::collections::HashMap::new();
        for p in points {
            cells.entry(Self::key(*p)).or_default().push(*p);
        }
        Self { cells }
    }

    fn key(p: Vec2) -> (i32, i32) {
        (
            (p.x / PEDESTRIAN_CELL).floor() as i32,
            (p.y / PEDESTRIAN_CELL).floor() as i32,
        )
    }

    fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    fn around(&self, center: Vec2, radius: f32, mut f: impl FnMut(Vec2)) {
        let (x0, z0) = Self::key(center - Vec2::splat(radius));
        let (x1, z1) = Self::key(center + Vec2::splat(radius));
        for x in x0..=x1 {
            for z in z0..=z1 {
                if let Some(points) = self.cells.get(&(x, z)) {
                    for p in points {
                        f(*p);
                    }
                }
            }
        }
    }
}

/// Entité devant laquelle les voitures freinent comme devant un piéton (phase 65 : joueurs à
/// pied, véhicules conduits par des joueurs). Les `NavAgent` le sont déjà.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pedestrian;

/// Piétons vus par la circulation (agents de navigation et [`Pedestrian`], ni voiture ni avion).
type WalkerFilter = (
    Or<(With<NavAgent>, With<Pedestrian>)>,
    Without<TrafficCar>,
    Without<Aircraft>,
);

/// Système à pas fixe : avance [`TrafficSim`] d'un tick et recopie les poses dans les
/// `Transform3d` des [`TrafficCar`] et [`Aircraft`]. Les voitures freinent devant les
/// agents de navigation (`NavAgent`, les piétons).
pub fn traffic_step(
    mut sim: Option<ResMut<TrafficSim>>,
    step: Option<Res<FixedStep>>,
    walkers: Query<&Transform3d, WalkerFilter>,
    mut cars: Query<(&TrafficCar, &mut Transform3d), Without<Aircraft>>,
    mut planes: Query<(&Aircraft, &mut Transform3d), Without<TrafficCar>>,
) {
    let Some(sim) = sim.as_deref_mut() else {
        return;
    };
    let dt = step.map_or(0.05, |s| s.0);
    let pedestrians: Vec<Vec2> = walkers
        .iter()
        .map(|t| Vec2::new(t.translation.x, t.translation.z))
        .collect();
    sim.step_with_pedestrians(dt, &pedestrians);
    for (car, mut transform) in &mut cars {
        if let Some(pose) = sim.car_pose(car.index as usize) {
            transform.translation = pose.position;
            transform.rotation = Vec3::new(0.0, pose.yaw_degrees, 0.0);
        }
    }
    for (plane, mut transform) in &mut planes {
        if let Some(pose) = sim.flight_pose(plane.index as usize) {
            transform.translation = pose.position;
            transform.rotation = Vec3::new(0.0, pose.yaw_degrees, pose.roll_degrees);
        }
    }
}

/// Installe la circulation : composants [`TrafficCar`] / [`Aircraft`] et système
/// [`traffic_step`] au pas fixe. La ressource [`TrafficSim`] est fournie à part (sans elle,
/// le système ne fait rien). Sans effet si c'est déjà fait.
///
/// # Errors
/// Erreur du registre.
pub fn install_traffic(engine: &mut Engine) -> Result<(), EcsError> {
    if !engine.registry.contains("TrafficCar") {
        engine.registry.register::<TrafficCar>("TrafficCar")?;
    }
    if !engine.registry.contains("Aircraft") {
        engine.registry.register::<Aircraft>("Aircraft")?;
    }
    if engine.world.get_resource::<TrafficInstalled>().is_none() {
        engine.world.insert_resource(TrafficInstalled);
        engine.add_fixed_systems(traffic_step);
    }
    Ok(())
}

#[derive(Resource)]
struct TrafficInstalled;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CityParams, default_kit};

    fn city() -> City {
        let params = CityParams {
            seed: 4,
            size: [400.0, 400.0],
            ..CityParams::default()
        };
        City::generate(&params, &default_kit()).unwrap_or_else(|e| panic!("{e}"))
    }

    fn sim(cars: u32) -> TrafficSim {
        TrafficSim::new(
            &city(),
            TrafficParams {
                cars,
                ..TrafficParams::default()
            },
        )
        .unwrap_or_else(|e| panic!("{e}"))
    }

    #[test]
    fn deterministic_and_cars_move_and_turn() {
        let mut a = sim(200);
        let mut b = sim(200);
        let start: Vec<Vec3> = (0..200)
            .filter_map(|i| a.car_pose(i))
            .map(|p| p.position)
            .collect();
        for _ in 0..1200 {
            a.step(0.05);
            b.step(0.05);
        }
        assert_eq!(a, b);
        assert!(a.stats.turns > 50, "{:?}", a.stats);
        assert!(a.stats.mean_speed > 1.0, "{:?}", a.stats);
        let moved = (0..200)
            .filter_map(|i| a.car_pose(i))
            .zip(&start)
            .filter(|(p, s)| p.position.distance(**s) > 30.0)
            .count();
        assert!(moved > 150, "{moved}");
    }

    #[test]
    fn cars_keep_their_distance_in_a_lane() {
        let mut s = sim(300);
        for tick in 0..2000 {
            s.step(0.05);
            if tick % 50 != 0 {
                continue;
            }
            for (i, a) in s.cars.iter().enumerate() {
                for b in &s.cars[i + 1..] {
                    if (a.axis, a.street, a.dir, a.lane) == (b.axis, b.street, b.dir, b.lane) {
                        // Une voiture qui vient de tourner peut arriver un peu serrée.
                        assert!((a.s - b.s).abs() > CAR_LENGTH * 0.5, "{a:?} / {b:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn cars_brake_for_a_pedestrian_in_their_lane() {
        let mut s = sim(1);
        s.cars[0].speed = s.cars[0].cruise;
        let pose = s.car_pose(0).unwrap_or_else(|| panic!("voiture"));
        let yaw = pose.yaw_degrees.to_radians();
        let fwd = Vec2::new(-yaw.sin(), -yaw.cos());
        let walker = Vec2::new(pose.position.x, pose.position.z) + fwd * 20.0;
        let axis = s.cars[0].axis;
        for _ in 0..100 {
            s.step_with_pedestrians(0.05, &[walker]);
            let p = s.car_pose(0).unwrap_or_else(|| panic!("voiture"));
            assert!(
                Vec2::new(p.position.x, p.position.z).distance(walker) > 2.0,
                "la voiture a percuté le piéton : {:?}",
                s.cars[0]
            );
        }
        // Toujours sur la même rue (pas de carrefour franchi) : arrêtée devant le piéton.
        if s.cars[0].axis == axis {
            assert!(s.cars[0].speed < 0.5, "{:?}", s.cars[0]);
        }
    }

    #[test]
    fn cars_ignore_walkers_on_the_sidewalk_and_a_player_who_stays_there() {
        let mut s = sim(1);
        let pose = s.car_pose(0).unwrap();
        let axis = s.cars[0].axis;
        let street = s.network.streets(axis)[s.cars[0].street].clone();
        let yaw = pose.yaw_degrees.to_radians();
        let fwd = Vec2::new(-yaw.sin(), -yaw.cos());
        let right = Vec2::new(-fwd.y, fwd.x);
        let p = Vec2::new(pose.position.x, pose.position.z);
        let lateral = match axis {
            Axis::NorthSouth => (p.x - street.center).abs(),
            Axis::EastWest => (p.y - street.center).abs(),
        };
        let curb = p + fwd * 8.0 + right * (street.half_width - lateral + 0.1);
        let grid = PedestrianGrid::new(&[curb]);
        assert_eq!(s.pedestrian_gap(0, &grid), None, "sur le trottoir");
        // Un joueur immobile au milieu de la voie : la voiture attend, puis finit par passer.
        let blocker = [p + fwd * 12.0];
        let start = s.cars[0].s;
        for _ in 0..200 {
            s.step_with_pedestrians(0.05, &blocker);
        }
        assert!((s.cars[0].s - start).abs() < 12.0);
        for _ in 0..1200 {
            s.step_with_pedestrians(0.05, &blocker);
        }
        assert!(s.cars[0].axis != axis || (s.cars[0].s - start).abs() > 12.0);
    }

    #[test]
    fn walkers_cross_only_while_cars_have_a_red_light() {
        let mut s = sim(1);
        let (ns, ew) = (&s.network.north_south[1], &s.network.east_west[1]);
        let on_walk = Vec2::new(ns.center, ew.center + ew.half_width + 1.5);
        let (i, j, axis, width) = s.network.crosswalk_at(on_walk).unwrap();
        assert_eq!((i, j, axis), (1, 1, Axis::NorthSouth));
        assert_eq!(width, ns.half_width * 2.0);
        assert!(
            s.network
                .crosswalk_at(Vec2::new(ns.center, ew.center))
                .is_none()
        );
        let mut open = 0;
        for k in 0..640 {
            s.time = k as f32 * 0.1;
            if s.can_cross(on_walk, 1.2) {
                open += 1;
                for t in 0..=10 {
                    let at = s.time + width / 1.2 * t as f32 / 10.0;
                    assert_eq!(s.network.light(1, 1, axis, at), Light::Red);
                }
            }
        }
        assert!(open > 60, "{open} dixièmes sur deux cycles");
    }

    #[test]
    fn red_light_stops_traffic() {
        let s = sim(10);
        let red_ns = (0..64)
            .map(|k| k as f32 * 0.5)
            .find(|&t| s.network.light(0, 0, Axis::NorthSouth, t) == Light::Red);
        let t = red_ns.unwrap_or_else(|| panic!("jamais rouge"));
        // Rouge partout un instant (dégagement), puis vert pour l'autre axe.
        assert!((0..64).any(|k| {
            let t = t + k as f32 * 0.5;
            s.network.light(0, 0, Axis::NorthSouth, t) == Light::Red
                && s.network.light(0, 0, Axis::EastWest, t) == Light::Green
        }));
        // Jamais vert pour les deux axes à la fois.
        assert!((0..640).all(|k| {
            let t = k as f32 * 0.05;
            s.network.light(2, 3, Axis::NorthSouth, t) != Light::Green
                || s.network.light(2, 3, Axis::EastWest, t) != Light::Green
        }));
        assert!(s.stats.cars == 10);
    }

    #[test]
    fn planes_fly_and_bank() {
        let mut s = sim(0);
        assert_eq!(s.flights.len(), 6);
        let p0 = s.flight_pose(0).unwrap_or_else(|| panic!("avion"));
        s.step(1.0);
        let p1 = s.flight_pose(0).unwrap_or_else(|| panic!("avion"));
        assert!(p0.position.distance(p1.position) > 40.0);
        assert!(p1.position.y >= 140.0);
        assert!(p1.roll_degrees.abs() > 1.0);
    }

    #[test]
    fn road_segments_leave_crossings_free() {
        let s = sim(0);
        let segments = s.network.road_segments(3.0);
        let n = s.network.north_south.len();
        let m = s.network.east_west.len();
        assert!(segments.len() >= (n * (m - 1) + m * (n - 1)) * 9 / 10);
        let ns = &s.network.north_south[1];
        let ew = &s.network.east_west[1];
        let crossing = Vec2::new(ns.center, ew.center);
        assert!(
            segments
                .iter()
                .all(|(c, h)| { (crossing.x - c.x).abs() > h.x || (crossing.y - c.y).abs() > h.y })
        );
    }

    #[test]
    fn too_many_cars_is_a_readable_error() {
        let err = TrafficSim::new(
            &city(),
            TrafficParams {
                cars: 1_000_000,
                ..TrafficParams::default()
            },
        )
        .err()
        .map(|e| e.to_string())
        .unwrap_or_default();
        assert!(err.contains("au plus"), "{err}");
    }

    /// Un serveur allumé depuis deux semaines : les feux changent toujours.
    #[test]
    fn lights_still_change_after_two_weeks() {
        let mut s = sim(1);
        s.time = 14.0 * 86_400.0;
        let mut seen = std::collections::BTreeSet::new();
        for _ in 0..20 * 32 {
            s.step(0.05);
            seen.insert(s.network.light(0, 0, Axis::NorthSouth, s.time) as u8);
        }
        assert_eq!(seen.len(), 3, "{seen:?}");
    }
}
