//! Animaux : naissances, faim, froid, vieillesse, chasse et migrations d'un groupe, par jours
//! entiers. Chaque animal a son propre tirage : un petit groupe reste un nombre entier
//! d'animaux.

use glam::Vec2;
use se_ecs::Herd;

use crate::climate::DayWeather;
use crate::{hash, unit};

/// Animaux d'un groupe au plus : au-delà, plus de naissances.
pub const MOST: u32 = 100_000;
/// Animaux d'un même âge au-delà desquels les morts se comptent en moyenne.
const EACH: u32 = 1_000;

/// Une espèce animale (masses, portées et durées de vie : ordres de grandeur publiés).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Animal {
    /// Nom dans les fichiers et les outils.
    pub name: &'static str,
    /// Nom français.
    pub label: &'static str,
    /// Modèle affiché.
    pub model: &'static str,
    /// Durée de vie (années).
    pub lifespan: u32,
    /// Âge des premiers petits (années).
    pub adult_at: u32,
    /// Petits par femelle et par an.
    pub litter: f32,
    /// Jour des naissances, vu du nord.
    pub birth_day: f32,
    /// Nourriture par jour (kg de matière sèche ou de viande).
    pub food: f32,
    /// Viande d'un adulte (kg).
    pub meat: f32,
    /// Froid supporté sans maigrir (°C).
    pub cold: f32,
    /// Chemin possible en un jour de migration (m).
    pub travel: f32,
    /// Vitesse de marche dans la scène (m/s).
    pub speed: f32,
    /// Mange les autres groupes.
    pub hunts: bool,
    /// Distance (m) à laquelle il fuit un joueur ; 0 : il reste.
    pub shy: f32,
    /// Vitesse de fuite ou de chasse (m/s).
    pub sprint: f32,
    /// Masse d'un adulte (kg).
    pub mass: f32,
    /// Hauteur au garrot, longueur et épaisseur du corps (m), comme son modèle.
    pub shoulder: f32,
    pub trunk: [f32; 2],
}

const DEER: Animal = Animal {
    name: "deer",
    label: "cerf",
    model: "@cerf",
    lifespan: 14,
    adult_at: 2,
    litter: 0.85,
    birth_day: 150.0,
    food: 2.2,
    meat: 60.0,
    cold: -14.0,
    travel: 9_000.0,
    speed: 1.4,
    hunts: false,
    shy: 14.0,
    sprint: 13.0,
    mass: 160.0,
    shoulder: 1.2,
    trunk: [1.35, 0.42],
};

/// Toutes les espèces.
pub const ANIMALS: [Animal; 7] = [
    DEER,
    Animal {
        name: "sheep",
        label: "mouton",
        model: "@mouton",
        lifespan: 11,
        litter: 1.2,
        birth_day: 95.0,
        food: 1.6,
        meat: 25.0,
        cold: -10.0,
        speed: 0.9,
        shy: 3.0,
        sprint: 8.0,
        mass: 65.0,
        shoulder: 0.72,
        trunk: [1.0, 0.56],
        ..DEER
    },
    Animal {
        name: "cow",
        label: "vache",
        model: "@vache",
        lifespan: 18,
        litter: 0.8,
        birth_day: 100.0,
        food: 11.0,
        meat: 250.0,
        cold: -15.0,
        speed: 0.8,
        shy: 0.0,
        sprint: 7.0,
        mass: 650.0,
        shoulder: 1.42,
        trunk: [2.0, 0.8],
        ..DEER
    },
    Animal {
        name: "horse",
        label: "cheval",
        model: "@cheval",
        lifespan: 25,
        adult_at: 3,
        litter: 0.8,
        birth_day: 130.0,
        food: 9.0,
        meat: 220.0,
        cold: -18.0,
        travel: 25_000.0,
        speed: 1.7,
        shy: 5.0,
        sprint: 15.0,
        mass: 500.0,
        shoulder: 1.55,
        trunk: [1.75, 0.6],
        ..DEER
    },
    Animal {
        name: "rabbit",
        label: "lapin",
        model: "@lapin",
        lifespan: 6,
        adult_at: 1,
        litter: 7.0,
        birth_day: 110.0,
        food: 0.12,
        meat: 1.2,
        cold: -10.0,
        travel: 400.0,
        speed: 1.1,
        shy: 8.0,
        sprint: 9.0,
        mass: 1.8,
        shoulder: 0.19,
        trunk: [0.3, 0.15],
        ..DEER
    },
    Animal {
        name: "wolf",
        label: "loup",
        model: "@loup",
        lifespan: 10,
        litter: 1.6,
        birth_day: 125.0,
        food: 2.8,
        meat: 25.0,
        cold: -30.0,
        travel: 25_000.0,
        speed: 1.6,
        hunts: true,
        shy: 25.0,
        sprint: 14.0,
        mass: 40.0,
        shoulder: 0.8,
        trunk: [1.05, 0.32],
        ..DEER
    },
    Animal {
        name: "goose",
        label: "oie sauvage",
        model: "@oie",
        lifespan: 15,
        litter: 1.4,
        birth_day: 140.0,
        food: 0.25,
        meat: 2.5,
        cold: -2.0,
        travel: 300_000.0,
        speed: 0.8,
        shy: 12.0,
        sprint: 3.0,
        mass: 3.5,
        shoulder: 0.35,
        trunk: [0.6, 0.26],
        ..DEER
    },
];

/// Espèce nommée `name` ; l'erreur liste les noms.
///
/// # Errors
/// Nom inconnu.
pub fn animal(name: &str) -> Result<&'static Animal, String> {
    ANIMALS.iter().find(|s| s.name == name).ok_or_else(|| {
        format!(
            "animal « {name} » inconnu ; animaux possibles : {}",
            ANIMALS.map(|s| s.name).join(", ")
        )
    })
}

/// Groupe de `count` animaux d'âges variés.
#[must_use]
pub fn ages(kind: &Animal, count: u32, seed: u64) -> Vec<u32> {
    let mut ages = vec![0u32; kind.lifespan as usize + 1];
    // Une population stable a plus de jeunes que de vieux.
    let weight = |year: u32| 1.0 - 0.85 * year as f32 / kind.lifespan as f32;
    let total: f32 = (0..=kind.lifespan).map(weight).sum();
    for i in 0..count {
        let mut roll = (i as f32 + unit(seed, u64::from(i), 7)) / count as f32 * total;
        let year = (0..=kind.lifespan)
            .find(|y| {
                roll -= weight(*y);
                roll <= 0.0
            })
            .unwrap_or(0);
        ages[year as usize] += 1;
    }
    ages
}

/// Un jour d'un groupe. `fed` : part de ses besoins qu'il a trouvée (0 à 1).
pub fn live(herd: &mut Herd, kind: &Animal, w: &DayWeather, fed: f32) {
    let classes = kind.lifespan as usize + 1;
    herd.ages.resize(classes, 0);
    let chill = ((kind.cold - w.low) / 20.0).clamp(0.0, 1.0);
    // Bien nourri, un animal refait ses réserves en deux mois ; à jeun, il les perd en un.
    herd.condition = (herd.condition + (fed - 0.55) / if fed > 0.55 { 27.0 } else { 17.0 }
        - chill * 0.03)
        .clamp(0.0, 1.0);

    let day = w.day as u64;
    let seed = hash(herd.seed, day, 11);
    let hunger = ((0.15 - herd.condition) / 0.15).clamp(0.0, 1.0);
    let mut number = 0u64;
    for (year, animals) in herd.ages.iter_mut().enumerate() {
        let old = (year as f32 / kind.lifespan as f32).powi(4);
        let frail = if year == 0 { 2.5 } else { 1.0 };
        let risk = frail * (0.05 / 365.0 + 0.05 * hunger + 0.01 * chill) + old * 1.2 / 365.0;
        let mut dead = 0;
        if *animals > EACH {
            // Dans la foule, le nombre de morts suit la moyenne : inutile de tirer pour chacun.
            number += 1;
            let expected = f64::from(*animals) * f64::from(risk);
            dead = (expected + f64::from(unit(seed, number, 1))) as u32;
            dead = dead.min(*animals);
        } else {
            for _ in 0..*animals {
                number += 1;
                if unit(seed, number, 1) < risk {
                    dead += 1;
                }
            }
        }
        *animals -= dead;
        herd.died = herd.died.saturating_add(dead);
    }

    // Naissances sur trois semaines autour du jour de l'espèce.
    const WINDOW: f32 = 20.0;
    let since = w.season_day.floor() - (kind.birth_day - WINDOW / 2.0);
    if (0.0..WINDOW).contains(&since) {
        let adults: u32 = herd.ages[(kind.adult_at as usize).min(classes - 1)..]
            .iter()
            .sum();
        if adults >= 2 {
            let ready = ((herd.condition - 0.25) / 0.5).clamp(0.0, 1.0);
            let expected = adults as f32 * 0.5 * kind.litter * ready / WINDOW;
            let room = MOST.saturating_sub(herd.count());
            let born = ((expected + unit(seed, 0, 2)) as u32).min(room);
            herd.ages[0] += born;
            herd.born = herd.born.saturating_add(born);
        }
    }
    // Tout le monde prend un an la veille des naissances.
    if w.season_day.floor() == (kind.birth_day - WINDOW / 2.0 - 1.0).floor() {
        let last = herd.ages[classes - 1];
        herd.died = herd.died.saturating_add(last);
        herd.ages.rotate_right(1);
        herd.ages[0] = 0;
    }
}

/// Où le groupe veut être ce jour-là : au chaud l'hiver s'il a un quartier d'hiver, sinon
/// quelque part dans son domaine, en changeant de coin tous les quelques jours.
#[must_use]
pub fn goal(herd: &Herd, w: &DayWeather, best_grass: Option<Vec2>) -> Vec2 {
    let away = w.season_day > 285.0 || w.season_day < 75.0;
    let center = match herd.winter_home {
        Some(winter) if away => Vec2::from(winter),
        _ => {
            if let Some(grass) = best_grass {
                return grass;
            }
            Vec2::from(herd.home)
        }
    };
    let slot = (w.day / 4) as u64;
    let angle = unit(herd.seed, slot, 21) * std::f32::consts::TAU;
    let far = unit(herd.seed, slot, 22).sqrt() * herd.range * 0.6;
    center + Vec2::from_angle(angle) * far
}

/// Retire `n` animaux tués, les plus faibles d'abord (jeunes et vieux). Renvoie combien
/// étaient là.
pub fn take(herd: &mut Herd, n: u32) -> u32 {
    let mut left = n;
    let last = herd.ages.len();
    let order = (0..last).rev().step_by(2).chain((0..last).step_by(2));
    let order: Vec<usize> = order.chain(0..last).collect();
    for year in order {
        let gone = herd.ages[year].min(left);
        herd.ages[year] -= gone;
        left -= gone;
        if left == 0 {
            break;
        }
    }
    let taken = n - left;
    herd.died = herd.died.saturating_add(taken);
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::climate::weather_of;
    use se_ecs::Climate;

    fn herd(kind: &Animal, count: u32) -> Herd {
        Herd {
            species: kind.name.to_owned(),
            ages: ages(kind, count, 3),
            condition: 1.0,
            home: [0.0, 0.0],
            range: 400.0,
            winter_home: None,
            day: 0,
            born: 0,
            died: 0,
            seed: 3,
            shyness: 1.0,
            breed: None,
        }
    }

    #[test]
    fn a_fed_herd_grows_and_a_starving_one_dies_out() {
        let climate = Climate::default();
        for kind in &ANIMALS {
            let (mut fed, mut starving) = (herd(kind, 40), herd(kind, 40));
            assert_eq!(fed.count(), 40);
            for day in 0..365 * 3 {
                let w = weather_of(&climate, 46.0, day, 0.0);
                live(&mut fed, kind, &w, 1.0);
                live(&mut starving, kind, &w, 0.0);
            }
            assert!(fed.count() > 42, "{} : {}", kind.name, fed.count());
            assert_eq!(starving.count(), 0, "{}", kind.name);
            assert_eq!(40 + fed.born - fed.died, fed.count());
        }
    }

    #[test]
    fn migrants_leave_in_autumn_and_come_back_in_spring() {
        let kind = animal("goose").unwrap();
        let mut flock = herd(kind, 30);
        flock.winter_home = Some([20_000.0, 0.0]);
        let climate = Climate::default();
        let at = |day| goal(&flock, &weather_of(&climate, 46.0, day, 0.0), None);
        assert!(at(180).length() < 400.0);
        assert!((at(330) - Vec2::new(20_000.0, 0.0)).length() < 400.0);
        assert!(at(365 + 100).length() < 400.0);
    }
}
