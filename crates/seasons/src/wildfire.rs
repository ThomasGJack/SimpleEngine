//! Feu de végétation : vitesse, longueur des flammes, humidité et dégâts, d'après les lois
//! mesurées en laboratoire et sur le terrain.
//!
//! - propagation : Rothermel (1972) et Albini (1976), dans la forme d'Andrews (2018,
//!   RMRS-GTR-371) ;
//! - forme du front dans le vent : Rothermel (1991), ellipse d'Anderson (1983) ;
//! - puissance du front et longueur des flammes : Byram (1959) ;
//! - feu de cimes et feuillage roussi : Van Wagner (1973, 1977) ;
//! - mort des arbres selon leur écorce : Ryan et Reinhardt (1988).
//!
//! Ces lois ont été établies en unités américaines : elles y sont calculées, puis converties.

use se_ecs::{Climate, Environment, LivingSky, PlantZone, Planting, Wildfire};

use crate::place::Places;
use crate::plants::Ground;
use crate::roll;
use crate::species::Growth;

/// Pieds par mètre.
const FOOT: f32 = 3.280_84;
/// Livres par pied carré dans un kg/m².
const LOAD: f32 = 0.204_816;
/// Chaleur d'un kg de végétal sec (kJ).
pub const HEAT: f32 = 18_600.0;
/// Part d'eau à partir de laquelle une plante est verte.
const GREEN: f32 = 0.4;
/// Densité du bois et des tiges (lb/ft³).
const PARTICLE: f32 = 32.0;

/// Un combustible au sol : herbe, feuilles mortes, paille.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Litter {
    /// Masse sèche (kg/m²).
    pub load: f32,
    /// Surface par volume (1/m) : 11 500 pour l'herbe, 8 200 pour des feuilles.
    pub fineness: f32,
    /// Eau (part de la masse sèche).
    pub moisture: f32,
}

/// Ce qui brûle au sol en un endroit.
#[derive(Debug, Clone, PartialEq)]
pub struct Bed {
    /// Combustibles mélangés.
    pub fuels: Vec<Litter>,
    /// Épaisseur (m).
    pub depth: f32,
    /// Humidité au-delà de laquelle plus rien ne brûle (0,12 pour l'herbe, 0,25 à 0,3 pour des
    /// feuilles).
    pub limit: f32,
}

/// Un front de feu.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Front {
    /// Vitesse dans le sens du vent et de la pente (m/s).
    pub speed: f32,
    /// Sens où il avance le plus vite (X, Z), de longueur 1 ; nul sans vent ni pente.
    pub toward: [f32; 2],
    /// Aplatissement de l'ellipse (0 = cercle).
    pub eccentricity: f32,
    /// Chaleur dégagée par m² brûlé (kJ/m²).
    pub heat: f32,
    /// Durée des flammes en un point (s).
    pub flaming: f32,
}

impl Front {
    /// Vitesse (m/s) dans une direction (X, Z) de longueur 1.
    #[must_use]
    pub fn speed_toward(&self, x: f32, z: f32) -> f32 {
        let along = x * self.toward[0] + z * self.toward[1];
        let e = self.eccentricity;
        self.speed * (1.0 - e) / (1.0 - e * along)
    }

    /// Puissance par mètre de front (kW/m, Byram), le feu avançant à `speed` m/s.
    #[must_use]
    pub fn intensity(&self, speed: f32) -> f32 {
        self.heat * speed
    }
}

/// Longueur des flammes (m) d'un front de `intensity` kW/m (Byram, 1959).
#[must_use]
pub fn flame_length(intensity: f32) -> f32 {
    0.0775 * intensity.max(0.0).powf(0.46)
}

/// Puissance du front (kW/m) à partir de laquelle il gagne les cimes : bas du feuillage à `base`
/// m, eau du feuillage en part de sa masse sèche (Van Wagner, 1977).
#[must_use]
pub fn crown_threshold(base: f32, moisture: f32) -> f32 {
    (0.010 * base.max(0.1) * (460.0 + 2590.0 * moisture)).powf(1.5)
}

/// Hauteur (m) jusqu'où le feuillage roussit au-dessus d'un front de `intensity` kW/m, par
/// `air` °C et un vent de `wind` m/s (Van Wagner, 1973).
#[must_use]
pub fn scorch_height(intensity: f32, air: f32, wind: f32) -> f32 {
    let i = intensity.max(0.0);
    if i <= 0.0 {
        return 0.0;
    }
    3.94 * i.powf(7.0 / 6.0) / ((0.107 * i + wind.powi(3)).sqrt() * (60.0 - air).max(5.0))
}

/// Chance qu'un arbre meure, son écorce faisant `bark` cm et la part `scorched` de son feuillage
/// étant roussie (Ryan et Reinhardt, 1988).
#[must_use]
pub fn death_chance(bark: f32, scorched: f32) -> f32 {
    let shield = 6.316 * (1.0 - (-0.3937 * bark.max(0.0)).exp());
    1.0 / (1.0 + (-1.941 + shield - 5.35 * scorched.clamp(0.0, 1.0).powi(2)).exp())
}

/// Eau d'une herbe morte ou d'une feuille mince en équilibre avec l'air (part de la masse
/// sèche ; Simard, 1968). `humidity` en %, `air` en °C.
#[must_use]
pub fn dead_moisture(humidity: f32, air: f32) -> f32 {
    let h = humidity.clamp(0.0, 100.0);
    let t = air * 1.8 + 32.0;
    let percent = if h < 10.0 {
        0.032_29 + 0.281_073 * h - 0.000_578 * h * t
    } else if h < 50.0 {
        2.227_49 + 0.160_107 * h - 0.014_784 * t
    } else {
        21.0606 + 0.005_565 * h * h - 0.000_35 * h * t - 0.483_199 * h
    };
    (percent / 100.0).clamp(0.01, 0.35)
}

/// Humidité de l'air (%) quand la rosée se forme à la température la plus basse du jour
/// (FAO-56, équations 11 et 48).
#[must_use]
pub fn humidity(air: f32, low: f32) -> f32 {
    let steam = |t: f32| 0.6108 * (17.27 * t / (t + 237.3)).exp();
    (100.0 * steam(low) / steam(air)).clamp(5.0, 100.0)
}

/// Classe de taille (Albini, 1976) : les combustibles d'une même classe brûlent ensemble.
fn size_class(fineness: f32) -> usize {
    [1200.0, 192.0, 96.0, 48.0, 16.0]
        .iter()
        .position(|limit| fineness / FOOT >= *limit)
        .unwrap_or(5)
}

impl Bed {
    /// Masse (lb/ft²) qui nourrit la flamme parmi ce qui est vert, ou mort, une fois retirées
    /// les matières minérales et l'eau ; plus rien ne brûle au-delà de `limit`.
    fn burning(&self, green: bool, limit: f32) -> f32 {
        let kind = || (self.fuels.iter()).filter(move |f| (f.moisture >= GREEN) == green);
        let area: f32 = kind().map(|f| f.load * f.fineness).sum();
        if area <= 0.0 {
            return 0.0;
        }
        let mut classes = [(0.0f32, 0.0f32); 6];
        let mut moisture = 0.0;
        for f in kind() {
            let share = f.load * f.fineness / area;
            let class = &mut classes[size_class(f.fineness)];
            class.0 += share;
            class.1 += f.load;
            moisture += share * f.moisture;
        }
        let wet = moisture / limit;
        if wet >= 1.0 {
            return 0.0;
        }
        let damp = 1.0 - 2.59 * wet + 5.11 * wet * wet - 3.52 * wet * wet * wet;
        // 5,55 % de matières minérales, dont 1 % de silice.
        let net: f32 = classes.iter().map(|(share, load)| share * load).sum();
        net * LOAD * (1.0 - 0.0555) * damp.max(0.0)
    }

    /// Front de feu dans ce combustible. `wind` : vent à mi-flamme (X, Z, m/s) ; `slope` :
    /// montée du terrain par mètre vers X et vers Z. `None` : trop humide, ou rien à brûler.
    #[must_use]
    pub fn front(&self, wind: [f32; 2], slope: [f32; 2]) -> Option<Front> {
        let load: f32 = self.fuels.iter().map(|f| f.load * LOAD).sum();
        let area: f32 = self
            .fuels
            .iter()
            .map(|f| f.load * f.fineness)
            .sum::<f32>()
            .max(0.0);
        // Une herbe trop rase ne porte pas le feu d'une touffe à l'autre.
        if load < 0.002 || area <= 0.0 || self.depth <= 0.0 {
            return None;
        }
        let share = |f: &Litter| f.load * f.fineness / area;
        let mean = |pick: &dyn Fn(&Litter) -> f32| -> f32 {
            self.fuels.iter().map(|f| share(f) * pick(f)).sum()
        };
        let sigma = mean(&|f| f.fineness / FOOT);
        // Ce qui est mort et ce qui est vert brûlent à part : le vert ne nourrit la flamme que
        // si assez de brindilles mortes chassent d'abord son eau.
        let fine = |f: &Litter, k: f32| f.load * (-k * FOOT / f.fineness).exp();
        let (mut kindling, mut damp, mut green) = (0.0f32, 0.0f32, 0.0f32);
        for f in &self.fuels {
            if f.moisture < GREEN {
                kindling += fine(f, 138.0);
                damp += fine(f, 138.0) * f.moisture;
            } else {
                green += fine(f, 500.0);
            }
        }
        if kindling <= 0.0 {
            return None;
        }
        let dryness = 1.0 - damp / kindling / self.limit;
        let green_limit = if green > 0.0 {
            (2.9 * kindling / green * dryness - 0.226).max(self.limit)
        } else {
            self.limit
        };
        let burning = self.burning(false, self.limit) + self.burning(true, green_limit);
        if burning <= 0.0 {
            return None;
        }
        let bulk = load / (self.depth * FOOT);
        let beta = bulk / PARTICLE;
        let best = 3.348 * sigma.powf(-0.8189);
        let ratio = beta / best;
        let a = 133.0 * sigma.powf(-0.7913);
        let top = sigma.powf(1.5) / (495.0 + 0.0594 * sigma.powf(1.5));
        let gamma = top * ratio.powf(a) * (a * (1.0 - ratio)).exp();
        let mineral = 0.174 * 0.01f32.powf(-0.19);
        let reaction = gamma * burning * 8000.0 * mineral;
        let flux = ((0.792 + 0.681 * sigma.sqrt()) * (beta + 0.1)).exp() / (192.0 + 0.2595 * sigma);
        let sink =
            bulk * mean(&|f| (-138.0 * FOOT / f.fineness).exp() * (250.0 + 1116.0 * f.moisture));
        let calm = reaction * flux / sink;

        let c = 7.47 * (-0.133 * sigma.powf(0.55)).exp();
        let b = 0.025_26 * sigma.powf(0.54);
        let e = 0.715 * (-3.59e-4 * sigma).exp();
        let blow = wind[0].hypot(wind[1]) * FOOT * 60.0;
        // Un vent trop fort arrache la flamme au lieu de la pousser.
        let blow = blow.min(0.9 * reaction);
        let by_wind = c * blow.powf(b) * ratio.powf(-e);
        let steep = slope[0].hypot(slope[1]);
        let by_slope = 5.275 * beta.powf(-0.3) * steep * steep;
        let unit = |v: [f32; 2]| {
            let l = v[0].hypot(v[1]);
            if l > 1e-6 {
                [v[0] / l, v[1] / l]
            } else {
                [0.0; 2]
            }
        };
        let (w, up) = (unit(wind), unit(slope));
        let push = [
            w[0] * by_wind + up[0] * by_slope,
            w[1] * by_wind + up[1] * by_slope,
        ];
        let phi = push[0].hypot(push[1]);
        let rate = calm * (1.0 + phi);
        // Vent qui, seul, pousserait autant : il donne la forme du front.
        let equal = (phi * ratio.powf(e) / c).powf(1.0 / b) / 88.0;
        let long = (1.0 + 0.25 * equal).min(8.0);
        let flaming = 384.0 / sigma;
        Some(Front {
            speed: rate / FOOT / 60.0,
            toward: unit(push),
            eccentricity: (long * long - 1.0).sqrt() / long,
            // 1 Btu/ft² = 11,357 kJ/m².
            heat: reaction * flaming * 11.357,
            flaming: flaming * 60.0,
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Cases d'une plantation

/// Côté visé d'une case (m).
const CELL: f32 = 3.0;
/// Cases au plus dans une plantation : au-delà, elles grandissent.
const MOST_CELLS: f32 = 250_000.0;
/// Arbres au plus d'une génération que le feu juge un par un.
const ONE_BY_ONE: u32 = 6000;
/// Une case en feu regarde ses voisines dans seize directions, pour un front presque rond.
pub const AROUND: [(i32, i32); 16] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
    (2, 1),
    (2, -1),
    (-2, 1),
    (-2, -1),
    (1, 2),
    (1, -2),
    (-1, 2),
    (-1, -2),
];

/// Découpage d'une plantation en cases ; chaque zone en contient un nombre entier.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cells {
    /// Cases (X, Z) d'une zone.
    pub per_zone: [u32; 2],
    /// Cases (X, Z) de la plantation.
    pub count: [u32; 2],
    /// Taille (X, Z) d'une case (m).
    pub size: [f32; 2],
    /// Taille de la plantation (m).
    pub area: [f32; 2],
}

impl Cells {
    /// Cases de `planting`.
    #[must_use]
    pub fn new(planting: &Planting) -> Self {
        let (grid, zone) = (planting.grid(), planting.zone_size());
        let aim = CELL.max((planting.area[0] * planting.area[1] / MOST_CELLS).sqrt());
        let per_zone = zone.map(|s| (s / aim).round().max(1.0) as u32);
        Self {
            per_zone,
            count: [grid[0] as u32 * per_zone[0], grid[1] as u32 * per_zone[1]],
            size: [zone[0] / per_zone[0] as f32, zone[1] / per_zone[1] as f32],
            area: planting.area,
        }
    }

    /// Case du point (`x`, `z`), relatif au centre de la plantation.
    #[must_use]
    pub fn at(&self, x: f32, z: f32) -> Option<u32> {
        let i = ((x + self.area[0] / 2.0) / self.size[0]).floor();
        let k = ((z + self.area[1] / 2.0) / self.size[1]).floor();
        let inside = i >= 0.0 && k >= 0.0 && i < self.count[0] as f32 && k < self.count[1] as f32;
        inside.then(|| k as u32 * self.count[0] + i as u32)
    }

    /// Centre d'une case, relatif à celui de la plantation.
    #[must_use]
    pub fn center(&self, cell: u32) -> [f32; 2] {
        let (i, k) = (cell % self.count[0], cell / self.count[0]);
        [
            (i as f32 + 0.5) * self.size[0] - self.area[0] / 2.0,
            (k as f32 + 0.5) * self.size[1] - self.area[1] / 2.0,
        ]
    }

    /// Zone de calcul d'une case.
    #[must_use]
    pub fn zone(&self, cell: u32) -> usize {
        let (i, k) = (cell % self.count[0], cell / self.count[0]);
        let zones = self.count[0] / self.per_zone[0];
        (k / self.per_zone[1] * zones + i / self.per_zone[0]) as usize
    }

    /// Case voisine.
    #[must_use]
    pub fn beside(&self, cell: u32, (dx, dz): (i32, i32)) -> Option<u32> {
        let i = i64::from(cell % self.count[0]) + i64::from(dx);
        let k = i64::from(cell / self.count[0]) + i64::from(dz);
        let inside =
            i >= 0 && k >= 0 && i < i64::from(self.count[0]) && k < i64::from(self.count[1]);
        inside.then(|| k as u32 * self.count[0] + i as u32)
    }

    /// Cases qui touchent le disque de centre (`x`, `z`) et de rayon `radius`.
    #[must_use]
    pub fn within(&self, x: f32, z: f32, radius: f32) -> Vec<u32> {
        let span = |p: f32, axis: usize| {
            let at = |v: f32| ((v + self.area[axis] / 2.0) / self.size[axis]).floor();
            let last = self.count[axis] as f32 - 1.0;
            (at(p - radius).max(0.0), at(p + radius).min(last))
        };
        let ((x0, x1), (z0, z1)) = (span(x, 0), span(z, 1));
        if x1 < x0 || z1 < z0 {
            return Vec::new();
        }
        (z0 as u32..=z1 as u32)
            .flat_map(|k| (x0 as u32..=x1 as u32).map(move |i| k * self.count[0] + i))
            .filter(|cell| {
                let c = self.center(*cell);
                let gap = |a: f32, b: f32, s: f32| ((a - b).abs() - s / 2.0).max(0.0);
                gap(c[0], x, self.size[0]).hypot(gap(c[1], z, self.size[1])) <= radius
            })
            .collect()
    }

    /// Cases d'une zone.
    fn in_zone(&self) -> f32 {
        (self.per_zone[0] * self.per_zone[1]) as f32
    }
}

/// Air au-dessus d'une plantation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FireWeather {
    /// Température (°C).
    pub air: f32,
    /// Humidité (%).
    pub humidity: f32,
    /// Il pleut : tout est mouillé en surface.
    pub raining: bool,
}

impl Default for FireWeather {
    fn default() -> Self {
        Self {
            air: 20.0,
            humidity: 45.0,
            raining: false,
        }
    }
}

impl FireWeather {
    /// Air du moment, hors pluie : celui du climat ou du ciel vivant, avec les heures du jour,
    /// sinon celui que donnent la saison et la météo.
    #[must_use]
    pub fn now(env: &Environment, climate: Option<&Climate>, sky: Option<&LivingSky>) -> Self {
        let today = match (climate, env.year) {
            (Some(c), Some(clock)) => Some(crate::climate::weather_of(
                c,
                clock.latitude,
                clock.day.floor() as i64,
                c.altitude,
            )),
            _ => None,
        };
        let mean = match (&today, sky) {
            (Some(day), _) => day.mean,
            (None, Some(sky)) => sky.temperature,
            (None, None) => env.air_temperature() - 273.15,
        };
        // Sans climat, le ciel ou la météo donne déjà la température du moment.
        let swing = if today.is_none() {
            0.0
        } else {
            climate.map_or(5.0, |c| c.daily_swing / 2.0) * (1.0 - 0.7 * env.weather.cloud_cover())
        };
        let hour = (env.time_of_day - 15.0) / 24.0 * std::f32::consts::TAU;
        let air = mean + swing * hour.cos();
        Self {
            air,
            humidity: match (&today, sky) {
                (_, Some(sky)) => sky.humidity * 100.0,
                // La rosée du matin dit combien d'eau l'air contient.
                (Some(day), None) => humidity(air, day.low),
                (None, None) => 45.0,
            },
            raining: false,
        }
    }
}

/// Ce qu'une zone offre au feu, là où il n'est pas encore passé.
#[derive(Debug, Clone, PartialEq)]
pub struct ZoneFuel {
    /// Combustible au sol.
    pub bed: Bed,
    /// Part du ciel cachée par les arbres : leur feuillage freine le vent au sol.
    pub cover: f32,
    /// Bas du feuillage des arbres verts (m) et leur couverture : le feu peut y monter.
    pub crowns: Option<(f32, f32)>,
}

/// Bas du feuillage, en part de la hauteur d'un arbre.
const CROWN_BASE: f32 = 0.35;
/// Feuilles et rameaux fins d'un couvert de buissons complet (kg/m² ; maquis et landes : 0,4 à 1).
const BUSH: f32 = 0.6;
/// Aiguilles et brindilles d'une couverture complète (kg/m²).
const CANOPY: f32 = 1.0;

fn blend(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// Combustible de la zone, dont le feu a déjà parcouru la part `burnt`.
#[must_use]
pub fn zone_fuel(
    ground: &Ground,
    zone: &PlantZone,
    burnt: f32,
    weather: &FireWeather,
) -> Option<ZoneFuel> {
    let left = 1.0 - burnt;
    if left <= 1e-3 || zone.snow.cover() > 0.3 {
        return None;
    }
    let filled = (zone.water / ground.capacity.max(1.0)).clamp(0.0, 1.0);
    let dead = if weather.raining {
        0.35
    } else {
        // Un sol gorgé d'eau humidifie les feuilles posées dessus.
        dead_moisture(weather.humidity, weather.air) + 0.12 * filled.powi(4)
    };
    let mut fuels: Vec<(Litter, f32, f32)> = Vec::new();
    // Une herbe manque d'eau et sèche sur pied quand le sol en a moins de la moitié.
    let cured = 1.0 - (filled / 0.45).min(1.0);
    let grass = zone.grass / 1000.0 / left;
    if grass > 0.01 {
        let depth = (0.3 * (grass / 0.17).sqrt()).clamp(0.03, 0.8);
        for (load, moisture) in [(grass * cured, dead), (grass * (1.0 - cured), 1.2)] {
            fuels.push((
                Litter {
                    load,
                    fineness: 11_500.0,
                    moisture,
                },
                depth,
                0.15,
            ));
        }
    }
    let litter = zone.litter / 1000.0 / left;
    if litter > 0.01 {
        fuels.push((
            Litter {
                load: litter,
                fineness: 8200.0,
                moisture: dead,
            },
            (0.08 * litter).max(0.01),
            0.25,
        ));
    }
    let (mut cover, mut crown, mut base) = (0.0f32, 0.0f32, 0.0f32);
    for c in &zone.cohorts {
        let s = ground.species[usize::from(c.plant)];
        let height = c.height * s.height;
        // Densité là où le feu n'est pas passé. Derrière lui, il ne reste rien d'un champ, une
        // part connue des buissons, et les arbres tués sont notés un par un.
        let spared = if s.growth == Growth::Annual {
            0.0
        } else if height > 2.0 {
            1.0
        } else {
            s.fire
        };
        let density =
            c.count as f32 * c.alive / (left + burnt * spared).max(1e-3) / ground.zone_area;
        if s.growth == Growth::Annual {
            // Paille sèche d'un champ mûr, tiges vertes et pleines d'eau avant.
            let load = c.mass / 1000.0 * c.alive / left;
            if load > 0.01 {
                fuels.push((
                    Litter {
                        load,
                        fineness: 5000.0,
                        moisture: blend(2.0, dead, c.turn),
                    },
                    (height * 0.8).max(0.05),
                    0.25,
                ));
            }
        } else if height > 2.0 {
            let shade = (density / s.density).min(1.0) * c.height * c.leaves;
            cover = (cover + shade).min(1.0);
            if s.growth == Growth::Evergreen {
                base += shade * CROWN_BASE * height;
                crown += shade;
            }
        } else {
            // Buissons et jeunes arbres : feuillage vert, plus sec après la sécheresse, et
            // brindilles mortes au milieu.
            let share = (density / s.density).min(1.5) * c.height;
            let thirst = (c.thirst / s.drought_days).min(1.0);
            let green = BUSH * share * (c.leaves / left).min(1.0);
            for (load, moisture, fineness) in [
                (green, 1.2 - 0.6 * thirst, 4900.0),
                (BUSH * 0.6 * share, dead, 6500.0),
            ] {
                if load > 0.01 {
                    fuels.push((
                        Litter {
                            load,
                            fineness,
                            moisture,
                        },
                        (height * 0.8).max(0.05),
                        0.2,
                    ));
                }
            }
        }
    }
    let load: f32 = fuels.iter().map(|f| f.0.load).sum();
    if load <= 0.0 {
        return None;
    }
    let dry = || fuels.iter().filter(|f| f.0.moisture < GREEN);
    let area: f32 = dry().map(|f| f.0.load * f.0.fineness).sum();
    if area <= 0.0 {
        return None;
    }
    Some(ZoneFuel {
        bed: Bed {
            depth: fuels.iter().map(|f| f.1 * f.0.load).sum::<f32>() / load,
            limit: dry().map(|f| f.2 * f.0.load * f.0.fineness).sum::<f32>() / area,
            fuels: fuels.into_iter().map(|f| f.0).collect(),
        },
        cover,
        crowns: (crown > 0.3).then(|| (base / crown, crown.min(1.0))),
    })
}

/// Feu d'une zone à un endroit donné.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Blaze {
    /// Front.
    pub front: Front,
    /// Il a gagné les cimes.
    pub crown: bool,
    /// Pied des flammes au-dessus du sol (m).
    pub lift: f32,
}

impl ZoneFuel {
    /// Feu par un vent de `wind` m/s (X, Z) à hauteur d'homme, sur une pente donnée.
    #[must_use]
    pub fn blaze(&self, wind: [f32; 2], slope: [f32; 2]) -> Option<Blaze> {
        // Le vent mesuré sous les arbres est déjà freiné ailleurs que dans une plantation :
        // ici, ce sont ses propres feuilles qui l'arrêtent.
        let shelter = 1.0 - 0.7 * self.cover;
        let mut front = self.bed.front(wind.map(|w| w * shelter), slope)?;
        let (mut crown, mut lift) = (false, 0.0);
        if let Some((base, cover)) = self.crowns
            && front.intensity(front.speed) > crown_threshold(base, 1.0)
        {
            (crown, lift) = (true, base);
            // Feu de cimes : 3,34 fois plus rapide que le feu au sol (Rothermel, 1991).
            front.speed *= 3.34;
            front.heat += CANOPY * cover * HEAT;
        }
        Some(Blaze { front, crown, lift })
    }
}

/// Le feu passe dans la case `cell`, dont la zone avait déjà brûlé pour la part `burnt`.
/// Renvoie le nombre de plantes tuées.
pub fn scorch(
    planting: &Planting,
    ground: &Ground,
    cells: &Cells,
    zone: &mut PlantZone,
    (cell, burnt): (u32, f32),
    blaze: &Blaze,
    (air, wind): (f32, f32),
) -> u64 {
    let index = cells.zone(cell);
    // Part de ce qui restait.
    let share = (1.0 / cells.in_zone() / (1.0 - burnt).max(1e-6)).min(1.0);
    zone.grass *= 1.0 - share;
    zone.litter *= 1.0 - share;
    let center = cells.center(cell);
    let intensity = blaze.front.intensity(blaze.front.speed);
    let singed = scorch_height(intensity, air, wind);
    let mut killed = 0.0;
    let mut fallen = Vec::new();
    for c in &mut zone.cohorts {
        let s = ground.species[usize::from(c.plant)];
        let mean = c.height * s.height;
        let burn = |height: f32| -> (f32, f32) {
            let base = CROWN_BASE * height;
            let scorched = if blaze.crown && s.growth == Growth::Evergreen {
                1.0
            } else {
                ((singed - base) / (height - base).max(0.05)).clamp(0.0, 1.0)
            };
            // Tronc de 1,6 cm par mètre de haut ; écorce du dixième au vingtième selon l'espèce.
            let bark = 1.6 * height * 0.09 * s.fire;
            let dies = if scorched >= 1.0 && s.growth == Growth::Evergreen {
                1.0
            } else {
                death_chance(bark, scorched)
            };
            (scorched, dies)
        };
        let (scorched, dies) = burn(mean);
        if s.growth == Growth::Annual || mean < 2.0 {
            // Un champ, une lande : tout ce que la flamme traverse disparaît.
            let dies = if s.growth == Growth::Annual {
                1.0
            } else {
                1.0 - s.fire
            };
            killed += c.count as f32 * c.alive * share * dies;
            c.alive *= 1.0 - share * dies;
        } else if c.count <= ONE_BY_ONE {
            let gone: std::collections::BTreeSet<u32> = (zone.removed.iter())
                .filter(|r| r.0 == c.id)
                .map(|r| r.1)
                .collect();
            for p in Places::of(planting, index, c).iter() {
                let inside = (p.at[0] - center[0]).abs() <= cells.size[0] / 2.0
                    && (p.at[1] - center[1]).abs() <= cells.size[1] / 2.0;
                if !inside || p.rank >= c.alive || gone.contains(&p.index) {
                    continue;
                }
                let chance = burn(mean * p.size).1;
                let luck = roll(
                    planting.seed ^ 0xf12e,
                    u64::from(c.id) << 32 | index as u64,
                    u64::from(p.index),
                );
                if luck < chance {
                    fallen.push((c.id, p.index));
                    killed += 1.0;
                }
            }
        } else {
            killed += c.count as f32 * c.alive * share * dies;
            c.alive *= 1.0 - share * dies;
        }
        let kept = 1.0 - share * scorched.max(if mean < 2.0 { 1.0 } else { 0.0 });
        c.leaves *= kept;
        c.fruit *= kept;
        c.bloom *= kept;
    }
    zone.charred.extend(&fallen);
    zone.removed.extend(fallen);
    zone.cohorts.retain(|c| c.alive * c.count as f32 >= 0.5);
    let kept: Vec<u16> = zone.cohorts.iter().map(|c| c.id).collect();
    zone.removed.retain(|(id, _)| kept.contains(id));
    zone.charred.retain(|(id, _)| kept.contains(id));
    killed as u64
}

/// Part de chaque zone déjà parcourue par le feu, en cases.
#[must_use]
pub fn burnt_cells(cells: &Cells, fire: &Wildfire) -> std::collections::BTreeMap<usize, u32> {
    let mut zones = std::collections::BTreeMap::new();
    for run in &fire.reached {
        for cell in run[0]..run[0] + run[1] {
            *zones.entry(cells.zone(cell)).or_insert(0) += 1;
        }
    }
    zones
}

/// Part (0 à 1) de la zone que représentent `count` cases.
#[must_use]
pub fn part(cells: &Cells, count: u32) -> f32 {
    count as f32 / cells.in_zone()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Tonnes américaines par acre en kg/m².
    const TONS: f32 = 0.224_17;
    /// Chaînes par heure en m/s.
    const CHAINS: f32 = 20.1168 / 3600.0;
    /// Miles par heure en m/s.
    const MPH: f32 = 0.447_04;

    fn bed(depth_ft: f32, limit: f32, fuels: &[(f32, f32)]) -> Bed {
        Bed {
            fuels: fuels
                .iter()
                .map(|(tons, sigma)| Litter {
                    load: tons * TONS,
                    fineness: sigma * FOOT,
                    moisture: 0.08,
                })
                .collect(),
            depth: depth_ft / FOOT,
            limit,
        }
    }

    /// Brindilles mortes de plus en plus grosses, et feuillage vert à 100 % d'eau.
    fn shrub(depth_ft: f32, limit: f32, dead: &[f32], green: f32) -> Bed {
        let sizes: Vec<(f32, f32)> = dead.iter().copied().zip([2000.0, 109.0, 30.0]).collect();
        let mut bed = bed(depth_ft, limit, &sizes);
        bed.fuels.push(Litter {
            load: green * TONS,
            fineness: 1500.0 * FOOT,
            moisture: 1.0,
        });
        bed
    }

    /// Anderson (1982, INT-122) donne la vitesse et les flammes de ses modèles pour un vent de
    /// 5 mi/h à mi-flamme et 8 % d'eau.
    #[test]
    fn spread_matches_the_published_fuel_models() {
        for (name, bed, chains, feet) in [
            ("herbe rase", bed(1.0, 0.12, &[(0.74, 3500.0)]), 78.0, 4.0),
            (
                "herbe haute",
                bed(2.5, 0.25, &[(3.01, 1500.0)]),
                104.0,
                12.0,
            ),
            (
                "aiguilles serrées",
                bed(0.2, 0.30, &[(1.5, 2000.0), (1.0, 109.0), (2.5, 30.0)]),
                1.6,
                1.0,
            ),
            (
                "feuilles de chêne",
                bed(0.2, 0.25, &[(2.92, 2500.0), (0.41, 109.0), (0.15, 30.0)]),
                7.5,
                2.6,
            ),
            (
                "maquis",
                shrub(6.0, 0.20, &[5.01, 4.01, 2.0], 5.01),
                75.0,
                19.0,
            ),
            ("landes", shrub(2.0, 0.20, &[1.0, 0.5], 2.0), 18.0, 4.0),
            (
                "sous-bois",
                shrub(1.0, 0.25, &[3.01, 2.0, 5.01], 2.0),
                7.9,
                4.8,
            ),
        ] {
            let f = bed.front([5.0 * MPH, 0.0], [0.0; 2]).unwrap();
            let speed = f.speed / CHAINS;
            let flame = flame_length(f.intensity(f.speed)) * FOOT;
            println!("{name} : {speed:.1} ch/h (publié {chains}), flammes {flame:.1} ft ({feet})");
            // Les landes à 100 % d'eau sont tout près de s'éteindre : un rien les ralentit.
            let gap = if name == "landes" { 0.25 } else { 0.12 };
            assert!((speed / chains - 1.0).abs() < gap, "{name} : {speed}");
            assert!((flame / feet - 1.0).abs() < 0.15, "{name} : {flame}");
        }
    }

    #[test]
    fn wind_slope_and_water_change_the_front() {
        let grass = bed(1.0, 0.12, &[(0.74, 3500.0)]);
        let calm = grass.front([0.0; 2], [0.0; 2]).unwrap();
        assert!(calm.eccentricity < 1e-3);
        let windy = grass.front([0.0, 4.0], [0.0; 2]).unwrap();
        assert!(windy.speed > 20.0 * calm.speed && windy.toward == [0.0, 1.0]);
        assert!((windy.speed_toward(0.0, 1.0) - windy.speed).abs() < 1e-4);
        assert!(windy.speed_toward(0.0, -1.0) < windy.speed / 15.0);
        // Le feu double à peu près tous les 10° de pente.
        let hill = grass.front([0.0; 2], [0.18, 0.0]).unwrap();
        println!("pente de 10° : × {:.2}", hill.speed / calm.speed);
        assert!((1.4..3.0).contains(&(hill.speed / calm.speed)));
        let mut wet = grass;
        wet.fuels[0].moisture = 0.13;
        assert!(wet.front([5.0, 0.0], [0.0; 2]).is_none());
    }

    #[test]
    fn trees_die_as_measured() {
        // Écorce mince et cime roussie : l'arbre meurt ; grosse écorce et cime verte : il vit.
        assert!(death_chance(0.3, 0.9) > 0.98);
        assert!(death_chance(4.0, 0.0) < 0.05);
        // 1 000 kW/m, 25 °C, sans vent : une dizaine de mètres.
        let h = scorch_height(1000.0, 25.0, 0.0);
        println!("roussi : {h:.1} m");
        assert!((8.0..40.0).contains(&h));
        assert!(crown_threshold(1.0, 1.0) < crown_threshold(6.0, 1.0));
        // 25 °C et 30 % d'humidité : 5 à 7 % d'eau ; 90 % : plus de 18 %.
        let (dry, damp) = (dead_moisture(30.0, 25.0), dead_moisture(90.0, 10.0));
        println!("eau de l'herbe : {dry:.3} et {damp:.3}");
        assert!((0.05..0.075).contains(&dry) && damp > 0.18);
        assert!((humidity(20.0, 10.0) - 52.5).abs() < 1.0);
    }
}
