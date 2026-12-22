//! Les nuages qui montent : cumulus du ciel et cellules des averses, orages et fronts. Tous se
//! déduisent de l'état du ciel : même état, mêmes nuages, sur toutes les machines.

use std::sync::{Mutex, PoisonError};

use glam::{DVec2, Vec2};
use se_ecs::{CloudCover, Environment, LivingSky, WeatherSystem, WeatherSystemKind};

use crate::air::{Air, Updraft};

/// Écart entre deux lieux où naît un cumulus (m).
const SITE: f64 = 900.0;
/// Durée d'un cycle de naissance sur un lieu (s).
const CYCLE: f64 = 2400.0;
/// Rayons d'un cumulus (m) : le plus petit, et l'échelle de la loi exponentielle des tailles
/// (Plank, 1969).
const RADIUS: (f32, f32) = (180.0, 260.0);
/// Rayon le plus grand d'un cumulus (m) ; au-delà, c'est une averse ou un orage.
const WIDEST: f32 = 1300.0;
/// Hauteur d'un cumulus de beau temps rapportée à sa largeur, au plus. Choix d'image, pas une
/// mesure : au-delà, les petits nuages lointains ressemblent à des colonnes.
const TALLEST: f32 = 1.0;
/// Part de sa vie où un nuage compte pleinement dans la couverture du ciel.
const DUTY: f32 = 0.3;

/// Un nuage qui monte, à un instant donné.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    /// Centre (X, Z) en m.
    pub center: DVec2,
    /// Rayon (m).
    pub radius: f32,
    /// Sommet (m).
    pub top: f32,
    /// Matière présente (0 à 1) : naissance et dissipation.
    pub amount: f32,
    /// Pluie sous le nuage (mm/h).
    pub rain: f32,
    /// Enclume de glace au sommet (0 à 1).
    pub anvil: f32,
    /// Graine de son contour.
    pub seed: u32,
}

/// Nombre tiré au hasard dans [0, 1), toujours le même pour les mêmes entrées.
#[must_use]
pub(crate) fn hash(parts: [u64; 4]) -> f32 {
    let mut h = 0x9e37_79b9_7f4a_7c15u64;
    for p in parts {
        h = (h ^ p).wrapping_mul(0xff51_afd7_ed55_8ccd);
        h ^= h >> 32;
    }
    h = h.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 24) as f32
}

/// Graine entière tirée d'un nombre de [`hash`].
fn bits(x: f32) -> u32 {
    (x * 16_777_216.0) as u32
}

/// Transition douce de 0 à 1 entre `a` et `b`.
pub(crate) fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Air au sol de ce ciel.
#[must_use]
pub fn air_of(sky: &LivingSky) -> Air {
    Air {
        temperature: sky.temperature,
        humidity: sky.humidity,
        instability: sky.instability,
    }
}

/// Ascensions selon le rayon, calculées une fois pour tout le ciel.
#[derive(Debug, Clone)]
pub struct Updrafts {
    /// Base des nuages (m).
    pub base: f32,
    table: [Updraft; 12],
    fair: [Updraft; 12],
}

impl Updrafts {
    const FIRST: f32 = 150.0;
    const RATIO: f32 = 1.4;

    /// Table pour cet air.
    #[must_use]
    pub fn new(air: &Air) -> Self {
        // Un quart de milliseconde de calcul pour un air qui ne change presque jamais, demandé
        // par chaque habitant, voiture ou feu qui veut savoir s'il pleut : les derniers airs
        // sont gardés.
        static KNOWN: Mutex<Vec<(Air, Updrafts)>> = Mutex::new(Vec::new());
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, table)) = known.iter().find(|(a, _)| a == air) {
            return table.clone();
        }
        let table = Self {
            base: air.cloud_base(),
            table: std::array::from_fn(|i| air.updraft(Self::width(i))),
            fair: std::array::from_fn(|i| air.fair_updraft(Self::width(i))),
        };
        if known.len() >= 8 {
            known.remove(0);
        }
        known.push((*air, table.clone()));
        table
    }

    fn width(i: usize) -> f32 {
        Self::FIRST * Self::RATIO.powi(i as i32)
    }

    /// Ascension d'un nuage d'averse ou d'orage de rayon `radius` (m).
    #[must_use]
    pub fn of(&self, radius: f32) -> Updraft {
        Self::read(&self.table, radius)
    }

    /// Ascension d'un cumulus de beau temps.
    #[must_use]
    pub fn fair(&self, radius: f32) -> Updraft {
        Self::read(&self.fair, radius)
    }

    fn read(table: &[Updraft; 12], radius: f32) -> Updraft {
        let last = table.len() - 1;
        let x = ((radius / Self::FIRST).max(1.0).ln() / Self::RATIO.ln()).min(last as f32);
        let i = (x as usize).min(last - 1);
        let (a, b, f) = (table[i], table[i + 1], x - i as f32);
        Updraft {
            top: a.top + (b.top - a.top) * f,
            speed: a.speed + (b.speed - a.speed) * f,
            water: a.water + (b.water - a.water) * f,
        }
    }
}

/// Un cycle de vie : le nuage gonfle, reste, puis se défait. `a` : âge, de 0 à 1.
fn life(a: f32) -> (f32, f32) {
    let growth = smooth(0.0, 0.4, a);
    let amount = smooth(0.0, 0.18, a) * (1.0 - smooth(0.62, 1.0, a));
    (growth, amount)
}

/// Nuages à moins de `reach` mètres de `around`, dans un ciel où il y a `cover`.
#[must_use]
pub fn cells(
    sky: &LivingSky,
    cover: &CloudCover,
    updrafts: &Updrafts,
    around: DVec2,
    reach: f64,
) -> Vec<Cell> {
    let mut out = Vec::new();
    cumulus(sky, cover.cumulus, updrafts, around, reach, &mut out);
    for system in &sky.systems {
        system_cells(sky, system, updrafts, &mut out);
    }
    out.retain(|c| {
        c.amount > 0.002 && c.center.distance(around) < reach + f64::from(c.radius) * 3.0
    });
    out
}

fn cumulus(
    sky: &LivingSky,
    cover: f32,
    updrafts: &Updrafts,
    around: DVec2,
    reach: f64,
    out: &mut Vec<Cell>,
) {
    if cover <= 0.001 {
        return;
    }
    // Nombre moyen de nuages par lieu pour couvrir cette part du ciel, nuages superposés au
    // hasard compris.
    let (low, scale) = RADIUS;
    let square = low * low + 2.0 * low * scale + 2.0 * scale * scale;
    let wanted = -(1.0 - cover.min(0.97)).ln() * (SITE * SITE) as f32
        / (std::f32::consts::PI * square * DUTY);
    // Un seul nuage par lieu : au-delà, ils s'élargissent.
    let widen = wanted.max(1.0).sqrt();
    let drift = DVec2::from(sky.drift[0]);
    let low_site = ((around - drift - reach) / SITE).floor();
    let high_site = ((around - drift + reach) / SITE).ceil();
    for i in low_site.x as i64..=high_site.x as i64 {
        for j in low_site.y as i64..=high_site.y as i64 {
            let site = [u64::from(sky.seed), i as u64, j as u64];
            let of = |k: u64| hash([site[0], site[1], site[2], k]);
            let clock = sky.clock / CYCLE + f64::from(of(0));
            let epoch = clock.floor();
            let key = (epoch as i64 as u64).wrapping_mul(16);
            // Le nuage grossit avec la couverture au lieu d'apparaître d'un coup.
            let chance = wanted.min(1.0);
            let present = smooth(-0.12, 0.12, chance * 1.12 - of(key.wrapping_add(1)));
            if present <= 0.0 {
                continue;
            }
            let radius = ((low - scale * (1.0 - of(key.wrapping_add(2))).max(1e-4).ln()) * widen)
                .min(WIDEST);
            let up = updrafts.fair(radius);
            // Il lui faut le temps de monter ; il se défait ensuite plus lentement.
            let climb = (up.top - updrafts.base) / (0.5 * up.speed);
            let span = (climb / 0.4).clamp(600.0, CYCLE as f32);
            let age = (clock - epoch) * CYCLE / f64::from(span);
            if age >= 1.0 {
                continue;
            }
            let (growth, amount) = life(age as f32);
            let tall = (up.top - updrafts.base).min(TALLEST * 2.0 * radius);
            let place = DVec2::new(
                i as f64 + f64::from(of(key.wrapping_add(3))),
                j as f64 + f64::from(of(key.wrapping_add(4))),
            );
            out.push(Cell {
                center: place * SITE + drift,
                radius: radius * (0.45 + 0.55 * growth),
                top: updrafts.base + tall * (0.25 + 0.75 * growth),
                amount: amount * present,
                rain: 0.0,
                anvil: 0.0,
                seed: bits(of(key.wrapping_add(5))),
            });
        }
    }
}

/// Présence (0 à 1) d'un phénomène selon son âge : il naît et meurt en douceur.
#[must_use]
pub fn presence(sky: &LivingSky, system: &WeatherSystem) -> f32 {
    let age = (sky.clock - system.born) as f32;
    let grow = smooth(0.0, 600.0, age);
    if system.life <= 0.0 {
        return grow;
    }
    let settle = (system.life * 0.25).min(1200.0);
    grow * (1.0 - smooth(system.life - settle, system.life, age))
}

/// Marche (X, Z) d'un phénomène, en m/s.
#[must_use]
pub fn velocity_of(sky: &LivingSky, system: &WeatherSystem, env: &Environment) -> Vec2 {
    system.velocity.map_or_else(
        || Vec2::from(se_ecs::wind_aloft(env.wind, se_ecs::DRIFT_ALTITUDES[1])) * sky.speed,
        Vec2::from,
    )
}

/// Direction de la ligne d'un front : en travers de sa marche.
fn front_line(sky: &LivingSky, system: &WeatherSystem) -> DVec2 {
    let march = match system.velocity {
        Some(v) => DVec2::new(f64::from(v[0]), f64::from(v[1])),
        None => DVec2::from(sky.position_of(system)) - DVec2::from(system.position),
    };
    march.normalize_or(DVec2::X).perp()
}

/// Pluie la plus forte d'un système (mm/h), la même limite que les réglages : une scène abîmée
/// ne souffle pas plus fort qu'un vrai déluge.
const RAIN_MAX: f32 = 300.0;

/// Air refroidi par une averse, qui tombe et s'étale au sol autour d'elle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outflow {
    /// Centre de l'averse (X, Z).
    pub center: DVec2,
    /// Rayon de l'averse (m).
    pub radius: f32,
    /// Vitesse caractéristique (m/s).
    pub speed: f32,
}

impl Outflow {
    /// Souffle d'une averse de `rain` mm/h. 50 mm/h donnent des rafales d'environ 15 m/s.
    #[must_use]
    pub fn new(center: DVec2, radius: f32, rain: f32) -> Self {
        Self {
            center,
            radius,
            speed: 2.1 * rain.clamp(0.0, RAIN_MAX).sqrt(),
        }
    }

    /// Vent (X, Z) à 10 m du sol au point `at` (m/s) : nul au centre, fort au bord de l'averse.
    #[must_use]
    pub fn at(&self, at: DVec2) -> Vec2 {
        let away = (at - self.center).as_vec2() / self.radius;
        let square = away.length_squared();
        // Au-delà de quatre rayons, moins d'un cent-millième.
        if square < 16.0 {
            away * (self.speed * (1.0 - square).exp())
        } else {
            Vec2::ZERO
        }
    }
}

/// Souffles au sol des averses et des orages du ciel, partout dans le monde.
#[must_use]
pub fn outflows(sky: &LivingSky) -> Vec<Outflow> {
    let mut out = Vec::new();
    for system in &sky.systems {
        let present = presence(sky, system);
        if present <= 0.0 || system.rain <= 0.0 {
            continue;
        }
        for tower in towers(sky, system) {
            out.push(Outflow::new(
                tower.place,
                tower.width * (0.5 + 0.5 * present),
                system.rain * present,
            ));
        }
    }
    out
}

/// Cœur d'un orage, ou l'un des cœurs d'un front.
struct Tower {
    rank: u64,
    place: DVec2,
    width: f32,
    breath: f32,
}

fn tower_hash(sky: &LivingSky, system: &WeatherSystem, tower: u64, k: u64) -> f32 {
    hash([
        u64::from(sky.seed) << 32 | u64::from(system.id),
        tower,
        k,
        7,
    ])
}

fn towers<'a>(sky: &'a LivingSky, system: &'a WeatherSystem) -> impl Iterator<Item = Tower> + 'a {
    let center = DVec2::from(sky.position_of(system));
    let radius = f64::from(system.radius);
    let (line, half) = match system.kind {
        WeatherSystemKind::Shower | WeatherSystemKind::Storm => (DVec2::X, 0.0),
        WeatherSystemKind::Front => (front_line(sky, system), f64::from(system.length) * 0.5),
    };
    let count = ((2.0 * half / (radius * 1.3)).ceil() as i64).clamp(1, 200);
    (0..count).map(move |tower| {
        let along = (tower as f64 + 0.5) / count as f64 * 2.0 - 1.0;
        let of = |k: u64| tower_hash(sky, system, tower as u64, k);
        let across = f64::from(of(0) - 0.5) * radius * if half > 0.0 { 0.8 } else { 0.0 };
        // Le cœur, toujours là, qui respire lentement.
        let breath = (sky.clock / 900.0 + f64::from(of(1)) * 6.0).sin() as f32;
        Tower {
            rank: tower as u64,
            place: center + line * (along * half) + line.perp() * across,
            width: system.radius * (0.9 + 0.1 * breath),
            breath,
        }
    })
}

fn system_cells(sky: &LivingSky, system: &WeatherSystem, updrafts: &Updrafts, out: &mut Vec<Cell>) {
    let present = presence(sky, system);
    if present <= 0.0 {
        return;
    }
    let radius = f64::from(system.radius);
    let tall = system.kind != WeatherSystemKind::Shower;
    for tower in towers(sky, system) {
        let of = |k: u64| tower_hash(sky, system, tower.rank, k);
        let (place, width, breath) = (tower.place, tower.width, tower.breath);
        let up = updrafts.of(width);
        out.push(Cell {
            center: place,
            radius: width * (0.5 + 0.5 * present),
            top: updrafts.base
                + (up.top - updrafts.base) * (0.2 + 0.8 * present) * (0.95 + 0.05 * breath),
            amount: present,
            rain: system.rain.clamp(0.0, RAIN_MAX) * present,
            anvil: if tall { smooth(0.5, 1.0, present) } else { 0.0 },
            seed: bits(of(2)),
        });
        // Bourgeons qui poussent et s'effacent autour du cœur.
        for bud in 0..6u64 {
            let period = 700.0 + 500.0 * f64::from(of(10 + bud));
            let clock = sky.clock / period + f64::from(of(20 + bud));
            let epoch = (clock.floor() as i64 as u64).wrapping_mul(16);
            let (growth, amount) = life((clock - clock.floor()) as f32);
            let angle = std::f64::consts::TAU * f64::from(of((100 + bud).wrapping_add(epoch)));
            let size = system.radius * (0.35 + 0.25 * of((108 + bud).wrapping_add(epoch)));
            let up = updrafts.of(size);
            out.push(Cell {
                center: place + DVec2::from_angle(angle) * radius * 0.85,
                radius: size * (0.5 + 0.5 * growth),
                top: updrafts.base + (up.top - updrafts.base) * (0.25 + 0.75 * growth),
                amount: amount * present,
                rain: 0.0,
                anvil: 0.0,
                seed: bits(of((107 + bud).wrapping_add(epoch))),
            });
        }
    }
}

impl Cell {
    /// Distance de `at` au centre, 1 au bord : le contour est bosselé, comme un vrai nuage.
    #[must_use]
    pub fn edge(&self, at: DVec2) -> f32 {
        let away = (at - self.center).as_vec2();
        let d = away.length() / self.radius;
        if !(0.05..1.6).contains(&d) {
            return d;
        }
        let angle = away.y.atan2(away.x);
        let phase = |k: u32| ((self.seed >> (k * 8)) & 0xff) as f32 / 256.0 * std::f32::consts::TAU;
        let lobes = 0.16 * (2.0 * angle + phase(0)).sin()
            + 0.10 * (3.0 * angle + phase(1)).sin()
            + 0.07 * (5.0 * angle + phase(2)).sin();
        // Les bosses s'effacent au centre et au loin, sans marche.
        d / (1.0 + lobes * (d * 2.0).min(1.0) * (1.0 - smooth(1.1, 1.6, d)))
    }

    /// Pluie (mm/h) au point `at` : forte au cœur, nulle au bord.
    #[must_use]
    pub fn rain_at(&self, at: DVec2) -> f32 {
        let d = (at.distance(self.center) / f64::from(self.radius)) as f32;
        self.rain * (1.0 - smooth(0.35, 1.0, d))
    }

    /// Part du ciel que ce nuage cache au-dessus de `at` (0 à 1).
    #[must_use]
    pub fn cover_at(&self, at: DVec2) -> f32 {
        let d = self.edge(at);
        let spread = 2.6;
        self.amount
            * (1.0 - smooth(0.75, 1.0, d))
                .max(0.7 * self.anvil * (1.0 - smooth(0.7, 1.0, d / spread)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sky(cumulus: f32) -> (LivingSky, CloudCover) {
        let cover = CloudCover {
            cumulus,
            stratus: 0.0,
            cirrus: 0.0,
            rain: 0.0,
        };
        (LivingSky::default(), cover)
    }

    #[test]
    fn the_sky_is_covered_as_asked() {
        for wanted in [0.1, 0.3, 0.5, 0.7] {
            let (sky, cover) = sky(wanted);
            let updrafts = Updrafts::new(&air_of(&sky));
            let all = cells(&sky, &cover, &updrafts, DVec2::ZERO, 10_000.0);
            let mut sum = 0.0;
            let n = 60;
            for i in 0..n * n {
                let at = DVec2::new(f64::from(i % n), f64::from(i / n)) * 300.0 - 9000.0;
                let clear: f32 = all.iter().map(|c| 1.0 - c.cover_at(at)).product();
                sum += 1.0 - clear;
            }
            let got = sum / (n * n) as f32;
            println!("voulu {wanted} obtenu {got:.2}, {} nuages", all.len());
            assert!((got - wanted).abs() < 0.12, "{got} pour {wanted}");
        }
    }

    #[test]
    fn clouds_are_born_and_fade_without_a_jump() {
        let (mut sky, cover) = sky(0.4);
        let env = Environment::default();
        sky.add(WeatherSystem::of_kind(
            WeatherSystemKind::Storm,
            [2000.0, 0.0],
        ));
        let updrafts = Updrafts::new(&air_of(&sky));
        let look = |sky: &LivingSky| -> Vec<f32> {
            // Les nuages dérivent : on regarde toujours les mêmes, pas le même endroit.
            let around = DVec2::from(sky.drift[0]);
            let all = cells(sky, &cover, &updrafts, around, 9000.0);
            (0..100)
                .map(|i| {
                    let at = around + DVec2::new(f64::from(i % 10), f64::from(i / 10)) * 600.0;
                    all.iter()
                        .map(|c| c.cover_at(at) * (c.top - updrafts.base))
                        .fold(0.0, f32::max)
                })
                .collect()
        };
        let mut last = look(&sky);
        let mut most = 0.0f32;
        // Une heure, seconde par seconde.
        for _ in 0..3600 {
            sky.advance(1.0, &env);
            let now = look(&sky);
            for (a, b) in last.iter().zip(&now) {
                most = most.max((a - b).abs());
            }
            last = now;
        }
        println!("variation la plus forte en une seconde : {most:.0} m");
        assert!(most < 150.0, "saut de {most} m en une seconde");
    }

    #[test]
    fn the_same_sky_gives_the_same_clouds() {
        let (sky, cover) = sky(0.4);
        let updrafts = Updrafts::new(&air_of(&sky));
        let a = cells(&sky, &cover, &updrafts, DVec2::ZERO, 8000.0);
        // Vu d'ailleurs, un même nuage est au même endroit.
        let b = cells(&sky, &cover, &updrafts, DVec2::new(3000.0, 0.0), 8000.0);
        let shared = a.iter().filter(|c| b.contains(c)).count();
        assert!(shared > a.len() / 3, "{shared} sur {}", a.len());
    }
}
