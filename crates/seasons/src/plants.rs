//! Un jour de la vie d'une zone de végétation.
//!
//! Le modèle est celui des générations (« cohort models », Moorcroft, Hurtt et Pacala, 2001) :
//! les plantes de même espèce et de même âge partagent leur santé, et chacune garde sa place,
//! sa taille et sa robustesse. L'eau du sol suit le bilan de la FAO-56, la croissance suit la
//! lumière captée (Monteith, 1977) et le calendrier suit la chaleur accumulée.

use se_ecs::{Cohort, PlantZone, Planting};

use crate::climate::DayWeather;
use crate::species::{Growth, Species, species};
use crate::water::snow_day;
use crate::{hash, smooth, unit};

/// Générations au plus dans une zone.
pub const MAX_COHORTS: usize = 24;
/// Jours de bonne croissance dans une année ordinaire d'un climat tempéré.
const GOOD_DAYS: f32 = 125.0;
/// Durée du jour (h) sous laquelle les feuilles jaunissent.
const SHORT_DAY: f32 = 11.5;
/// Feuilles mortes laissées par une couverture complète (g/m²).
const LEAF_MASS: f32 = 350.0;
/// Aiguilles tombées en un an d'une couverture complète de conifères (g/m² ; 200 à 400 mesurés
/// sous les pins sylvestres et maritimes).
const NEEDLES: f32 = 300.0;
/// Herbe au plus sous une pleine lumière (g/m²).
const GRASS: f32 = 260.0;
/// Part de l'eau du sol prise sans effort.
const EASY_WATER: f32 = 0.55;

/// Une plantation prête à être calculée.
#[derive(Debug, Clone)]
pub struct Ground {
    /// Espèces, dans l'ordre de la plantation.
    pub species: Vec<&'static Species>,
    /// Hauteur (m, axe Y).
    pub altitude: f32,
    /// Surface d'une zone (m²).
    pub zone_area: f32,
    /// Eau utile au plus (mm).
    pub capacity: f32,
    densities: Vec<f32>,
    irrigation: f32,
    regrows: bool,
    seed: u64,
}

impl Ground {
    /// Prépare `planting`, posée à la hauteur `altitude`.
    ///
    /// # Errors
    /// Valeur hors limites ou espèce inconnue (message lisible).
    pub fn new(planting: &Planting, altitude: f32) -> Result<Self, String> {
        planting.validate()?;
        let species = planting
            .plants
            .iter()
            .map(|p| species(&p.species))
            .collect::<Result<Vec<_>, _>>()?;
        let size = planting.zone_size();
        let roots = species.iter().map(|s| s.roots).fold(0.3, f32::max);
        Ok(Self {
            capacity: planting.soil.water_per_metre() * roots,
            species,
            altitude,
            zone_area: size[0] * size[1],
            densities: planting.plants.iter().map(|p| p.density).collect(),
            irrigation: planting.irrigation,
            regrows: planting.regrows,
            seed: planting.seed,
        })
    }

    /// Plantes de `density` par m² dans la zone, arrondies au hasard pour garder la moyenne.
    fn amount(&self, zone: usize, plant: usize, density: f32) -> u32 {
        let exact = density * self.zone_area;
        (exact + unit(self.seed ^ 0x5eed, zone as u64, plant as u64)) as u32
    }

    /// État de départ, pareil dans toutes les zones : les feuilles, la neige et l'eau du sol
    /// sont celles de la saison, retrouvées en déroulant l'année passée.
    #[must_use]
    pub fn start(&self, maturity: f32, past: &[DayWeather]) -> PlantZone {
        let mut zone = PlantZone {
            water: self.capacity * 0.6,
            grass: GRASS * 0.5,
            ..PlantZone::default()
        };
        for (i, s) in self.species.iter().enumerate() {
            if s.growth != Growth::Annual || self.regrows {
                zone.cohorts.push(Cohort {
                    id: i as u16,
                    plant: i as u8,
                    count: 1_000_000,
                    alive: 1.0,
                    age: maturity.max(0.02),
                    leaves: if s.growth == Growth::Evergreen {
                        1.0
                    } else {
                        0.0
                    },
                    ..Cohort::default()
                });
            }
        }
        // Le tapis d'aiguilles d'une forêt adulte a des années.
        zone.litter = (self.species.iter().zip(&self.densities))
            .filter(|(s, _)| s.growth == Growth::Evergreen)
            .map(|(s, d)| NEEDLES * 1.5 * (d / s.density).min(1.0) * grown(maturity))
            .sum::<f32>()
            .min(NEEDLES * 1.5);
        for day in past {
            self.live(None, &mut zone, day);
            for c in &mut zone.cohorts {
                let s = self.species[usize::from(c.plant)];
                c.alive = 1.0;
                c.thirst = c.thirst.min(s.drought_days * 0.3);
                if s.growth != Growth::Annual {
                    c.age = maturity.max(0.02);
                    c.height = grown(c.age);
                }
            }
        }
        zone
    }

    /// Donne à la zone `index` son nombre de plantes, à partir de l'état commun de départ.
    #[must_use]
    pub fn settle(&self, index: usize, start: &PlantZone, day: i64) -> PlantZone {
        let mut zone = start.clone();
        zone.day = day;
        zone.next = self.species.len() as u16;
        zone.cohorts.clear();
        if !self.regrows {
            // Un champ se sème dans une terre préparée et humide.
            zone.water = zone.water.max(self.capacity * 0.6);
        }
        for (i, s) in self.species.iter().enumerate() {
            let count = self.amount(index, i, self.densities[i]);
            if count == 0 {
                continue;
            }
            let ready = start.cohorts.iter().find(|c| usize::from(c.plant) == i);
            zone.cohorts.push(match ready {
                Some(c) => Cohort { count, ..c.clone() },
                None if s.growth == Growth::Annual && self.regrows => continue,
                None => Cohort {
                    id: i as u16,
                    plant: i as u8,
                    count,
                    alive: 1.0,
                    ..Cohort::default()
                },
            });
        }
        zone
    }

    /// Retourne la terre et sème tout à la date de la zone.
    pub fn sow(&self, index: usize, zone: &mut PlantZone) {
        zone.cohorts.clear();
        zone.removed.clear();
        zone.charred.clear();
        for (i, s) in self.species.iter().enumerate() {
            let count = self.amount(index, i, self.densities[i]);
            if count > 0 {
                zone.cohorts.push(Cohort {
                    id: zone.next,
                    plant: i as u8,
                    count,
                    alive: 1.0,
                    leaves: if s.growth == Growth::Evergreen {
                        1.0
                    } else {
                        0.0
                    },
                    ..Cohort::default()
                });
                zone.next = zone.next.wrapping_add(1);
            }
        }
    }

    /// Calcule les jours que `weather` donne, jusqu'à `today` compris. Renvoie l'eau rendue
    /// le dernier jour (mm).
    pub fn advance(
        &self,
        index: usize,
        zone: &mut PlantZone,
        today: i64,
        mut weather: impl FnMut(i64) -> DayWeather,
    ) -> f32 {
        let mut runoff = 0.0;
        while zone.day <= today {
            runoff = self.live(Some(index), zone, &weather(zone.day));
            zone.day += 1;
        }
        runoff
    }

    /// Un jour. `index` absent : préparation du départ, sans naissances.
    fn live(&self, index: Option<usize>, zone: &mut PlantZone, w: &DayWeather) -> f32 {
        // Eau : pluie, fonte, averses de la scène et arrosage ; le trop-plein s'écoule.
        zone.water += snow_day(&mut zone.snow, w.mean, w.rain);
        zone.showers.retain(|(day, mm)| {
            if *day <= w.day {
                zone.water += mm;
            }
            *day > w.day
        });
        if w.mean > 3.0 {
            zone.water += self.irrigation;
        }
        let runoff = (zone.water - self.capacity).max(0.0);
        zone.water -= runoff;
        let filled = zone.water / self.capacity;
        let ease = (filled / (1.0 - EASY_WATER)).clamp(0.0, 1.0);

        let new_year = w.season_day < 1.0;
        let bare_sky = 1.0 - zone.snow.cover();
        let cold = smooth(14.0, 4.0, w.mean);

        // Les plus hautes prennent la lumière d'abord.
        let mut order = [0usize; MAX_COHORTS];
        let n = zone.cohorts.len().min(MAX_COHORTS);
        for (i, slot) in order.iter_mut().enumerate().take(n) {
            *slot = i;
        }
        let tall = |c: &Cohort| c.height * self.species[usize::from(c.plant)].height;
        order[..n].sort_unstable_by(|a, b| {
            tall(&zone.cohorts[*b])
                .total_cmp(&tall(&zone.cohorts[*a]))
                .then(a.cmp(b))
        });

        let mut light = 1.0f32;
        // Lumière qui arrive à l'herbe : l'herbe semée se broute aussi, elle ne la cache pas.
        let mut low_light = 1.0f32;
        let mut drink = 0.0;
        let mut needles = 0.0f32;
        for &i in &order[..n] {
            let c = &mut zone.cohorts[i];
            let s = self.species[usize::from(c.plant)];
            let density = if index.is_some() {
                c.count as f32 * c.alive / self.zone_area
            } else {
                self.densities[usize::from(c.plant)]
            };
            let crown = if s.growth == Growth::Annual {
                1.0
            } else {
                c.height
            };
            let leaf_area = s.leaf_area * (density / s.density).min(1.5) * crown * c.leaves;
            let caught = light * (1.0 - (-0.5 * leaf_area).exp());

            // Chaleur utile, et vitesse de croissance entre 0 et 1.
            let heat = (w.mean.min(30.0) - s.base).max(0.0);
            let pace = smooth(s.base, s.base + 11.0, w.mean) * smooth(42.0, 32.0, w.high);
            let dryness = (1.0 - ease / 0.35).max(0.0);
            if c.leaves > 0.05 || s.growth == Growth::Evergreen {
                c.thirst = if dryness > 0.0 {
                    c.thirst + dryness * smooth(2.0, 12.0, w.mean)
                } else {
                    (c.thirst - 1.0).max(0.0)
                };
            }
            let wilt = (c.thirst / s.drought_days).min(1.0);

            match s.growth {
                Growth::Annual => annual(c, s, w, (heat, ease, filled), wilt, light),
                Growth::Deciduous | Growth::Evergreen => {
                    if new_year {
                        c.warmth = 0.0;
                        c.mass = 0.0;
                        c.fruit = 0.0;
                    }
                    let before = c.leaves;
                    perennial(c, s, w, (heat, ease), wilt, cold);
                    let share = (density / s.density).min(1.0) * c.height;
                    zone.litter += (before - c.leaves).max(0.0) * LEAF_MASS * share;
                    if s.growth == Growth::Evergreen {
                        needles += share * c.alive * c.leaves;
                    }
                    c.age += light * ease * pace * c.leaves / (GOOD_DAYS * s.mature_years);
                    c.height = grown(c.age);
                    if light < s.shade {
                        c.alive *= 1.0 - 1.0 / 300.0;
                    }
                    if c.age > s.lifespan * 0.8 {
                        c.alive *= 1.0 - 1.0 / (365.0 * 0.12 * s.mature_years);
                    }
                }
            }
            c.mass += 0.9 * w.light * caught * s.efficiency * pace * ease * (1.0 - c.turn);
            if c.thirst > s.drought_days {
                c.alive *= 0.9;
            }
            if w.low < s.frost && (s.growth != Growth::Annual || c.leaves > 0.0) {
                c.alive *= if s.growth == Growth::Annual {
                    0.4
                } else {
                    0.95
                };
            }
            drink += s.thirst * caught * ease;
            light *= (-0.5 * leaf_area).exp();
            if s.height > 0.7 {
                low_light *= (-0.5 * leaf_area).exp();
            }
        }

        // Herbe du sol, à la lumière qui reste.
        let room = GRASS * (0.15 + 0.85 * low_light);
        let growing = 0.07 * smooth(3.0, 15.0, w.mean) * ease * bare_sky;
        zone.grass += (zone.grass + 4.0) * growing * (1.0 - zone.grass / room);
        zone.grass -= zone.grass * (0.004 + 0.008 * cold + 0.02 * (1.0 - ease) * (1.0 - cold));
        zone.grass = zone.grass.max(0.0);
        // Un conifère renouvelle ses aiguilles toute l'année.
        let needles = needles.min(1.0);
        zone.litter += needles * NEEDLES / 365.0;
        // Les feuilles mortes pourrissent, plus vite quand il fait doux et humide ; les aiguilles
        // cireuses, deux à trois fois plus lentement.
        zone.litter *= 1.0
            - 0.0035
                * (1.0 - 0.6 * needles)
                * (w.mean.clamp(-5.0, 30.0) / 10.0 * 0.69).exp()
                * ease.max(0.2);

        let bare = 0.6 * light * (filled * 2.0).min(1.0) + light * 0.3 * ease;
        zone.water = (zone.water - w.evaporation * bare_sky * (drink + bare.min(1.0))).max(0.0);

        if let Some(index) = index {
            zone.cohorts.retain(|c| c.alive * c.count as f32 >= 0.5);
            if self.regrows {
                self.renew(index, zone, w);
            }
            let kept: Vec<u16> = zone.cohorts.iter().map(|c| c.id).collect();
            zone.removed.retain(|(id, _)| kept.contains(id));
            zone.charred.retain(|(id, _)| kept.contains(id));
        }
        runoff
    }

    /// Nouvelles pousses, une fois par printemps, là où il manque des plantes.
    fn renew(&self, index: usize, zone: &mut PlantZone, w: &DayWeather) {
        if w.season_day.floor() as i32 != 100 {
            return;
        }
        for (i, s) in self.species.iter().enumerate() {
            let living: f32 = zone
                .cohorts
                .iter()
                .filter(|c| usize::from(c.plant) == i)
                .map(|c| {
                    let gone = zone.removed.iter().filter(|r| r.0 == c.id).count() as f32;
                    (c.count as f32 * c.alive - gone).max(0.0)
                })
                .sum();
            let wanted = self.densities[i] * self.zone_area;
            let missing = wanted - living;
            // Un arbre laisse tomber plus de graines que la forêt n'a de places : les trous se
            // comblent en deux ou trois printemps.
            let share = if s.growth == Growth::Annual { 1.0 } else { 0.6 };
            let roll = unit(
                self.seed ^ 0xb1e7,
                hash(0, index as u64, i as u64),
                w.day as u64,
            );
            let count = (missing.max(0.0) * share + roll) as u32;
            if count == 0 || missing < wanted * 0.02 || zone.cohorts.len() >= MAX_COHORTS {
                continue;
            }
            zone.cohorts.push(Cohort {
                id: zone.next,
                plant: i as u8,
                count,
                alive: 1.0,
                age: 0.0,
                leaves: if s.growth == Growth::Evergreen {
                    1.0
                } else {
                    0.0
                },
                ..Cohort::default()
            });
            zone.next = zone.next.wrapping_add(1);
        }
    }
}

/// Part de la hauteur adulte à l'âge `age` : la croissance ralentit avec les années.
#[must_use]
pub fn grown(age: f32) -> f32 {
    ((1.0 - (-3.0 * age).exp()) / (1.0 - (-3.0f32).exp())).clamp(0.0, 1.05)
}

/// Un jour d'une plante d'un an.
fn annual(
    c: &mut Cohort,
    s: &Species,
    w: &DayWeather,
    (heat, ease, filled): (f32, f32, f32),
    wilt: f32,
    light: f32,
) {
    // Une graine attend la chaleur et un sol humide.
    if c.warmth < s.leaf_at && (filled < 0.12 || w.low < s.frost) {
        // Dans un sol sec et chaud, elle finit par mourir.
        if filled < 0.12 && w.mean > s.base {
            c.thirst += 0.3;
        }
        return;
    }
    let before = c.warmth;
    c.warmth += heat;
    c.age = c.warmth / s.ripe_at;
    if c.warmth < s.leaf_at {
        return;
    }
    let canopy = smooth(s.leaf_at * 0.6, s.flower_at * 0.8, c.warmth).max(0.03);
    if c.warmth < s.ripe_at {
        c.leaves += (canopy - c.leaves).max(0.0) * (0.1 + 0.9 * ease);
        let stem = (s.flower_at * 1.05 - s.leaf_at).max(1.0);
        c.height = (c.height + heat / stem * (0.15 + 0.85 * ease) * light.max(0.3)).min(1.0);
    }
    c.bloom = flowers(c.warmth, s);
    if before >= s.flower_at && before < s.ripe_at {
        let filling = heat / (s.ripe_at - s.flower_at);
        c.fruit = (c.fruit + filling * (0.3 + 0.7 * ease)).min(1.0);
    }
    let old = smooth(s.ripe_at * 0.82, s.ripe_at, c.warmth);
    c.turn = c.turn.max(old).max(smooth(0.35, 1.0, wilt));
    // Laissée au champ après maturité, la récolte se perd.
    if c.warmth > s.ripe_at * 1.3 || (c.warmth > s.ripe_at && w.season_day > 320.0) {
        c.alive *= 0.96;
        c.fruit *= 0.97;
    }
}

/// Un jour d'une plante qui vit des années.
fn perennial(
    c: &mut Cohort,
    s: &Species,
    w: &DayWeather,
    (heat, ease): (f32, f32),
    wilt: f32,
    cold: f32,
) {
    let before = c.warmth;
    c.warmth += heat;
    let dry = smooth(0.4, 1.0, wilt);
    if s.growth == Growth::Evergreen {
        c.leaves = (c.leaves + 0.02 * (1.0 - dry)).min(1.0 - 0.6 * dry);
        // L'herbe jaunit l'hiver, les conifères non.
        let winter = if s.mature_years < 1.0 {
            0.55 * cold
        } else {
            0.0
        };
        c.turn += (dry.max(winter) - c.turn) * 0.08;
    } else {
        let autumn = w.season_day > 200.0 && (w.daylight < SHORT_DAY || w.low < -1.0);
        if !autumn && w.season_day < 200.0 {
            if c.leaves <= 0.0 {
                c.turn = 0.0;
            }
            if c.warmth > s.leaf_at {
                c.turn = (c.turn - 0.1).max(dry);
                c.leaves = (c.leaves + heat / 130.0 * ease.max(0.2)).min(1.0);
            }
        } else {
            if autumn {
                c.turn = (c.turn + 0.018 + 0.03 * cold).min(1.0);
            }
            c.turn = c.turn.max(dry);
        }
        if c.turn > 0.55 {
            let gust = if w.rain > 5.0 { 0.03 } else { 0.0 };
            let frost = if w.low < -2.0 { 0.05 } else { 0.0 };
            c.leaves = (c.leaves - (c.turn - 0.55) * 0.07 - 0.008 - gust - frost).max(0.0);
        }
    }
    let adult = smooth(0.35, 0.8, c.age);
    c.bloom = flowers(c.warmth, s) * adult;
    if !s.product.is_empty() && before >= s.flower_at && c.warmth <= s.ripe_at {
        let filling = heat / (s.ripe_at - s.flower_at);
        c.fruit = (c.fruit + filling * adult * (0.3 + 0.7 * ease)).min(1.0);
    }
    // Les fruits mûrs non cueillis tombent.
    if c.warmth > s.ripe_at * 1.12 || c.leaves < 0.3 {
        c.fruit = (c.fruit - 0.03).max(0.0);
    }
}

/// Part des plantes en fleurs.
fn flowers(warmth: f32, s: &Species) -> f32 {
    let long = 160.0 + 0.16 * s.flower_at;
    smooth(s.flower_at, s.flower_at + long * 0.5, warmth)
        * smooth(s.flower_at + long * 1.2, s.flower_at + long * 0.6, warmth)
}
