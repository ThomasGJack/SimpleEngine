//! Ce que coûte un effort à un corps humain (phase 202) : marcher chargé, courir, nager,
//! grimper. Une seule réserve se vide, quel que soit l'effort.
//!
//! - Marche chargée : équation de Pandolf, Givoni et Goldman (1977),
//!   `M = 1,5 W + 2,0 (W + L)(L / W)² + η (W + L)(1,5 V² + 0,35 V G)`, en watts, kilogrammes,
//!   mètres par seconde et pour cent de pente. Établie jusqu'à [`WALK_LIMIT`] m/s ; elle
//!   sous-estime d'environ 0,45 W/kg les fortes charges (Looney et coll., 2022).
//! - Nage : traînée `K V²` (J Sports Sci Med 23, 2024) et rendement tiré d'une mesure sur huit
//!   nageurs (PMC9234746, 2022) : 1,38 l d'oxygène par minute à 0,94 m/s de crawl.
//! - Échelle et paroi : 3,1 l d'oxygène par minute à 0,25 m/s (Barron et coll., 2017), soit un
//!   cinquième de l'énergie dans la montée.

/// Vitesse (m/s) au-delà de laquelle on court : l'équation de Pandolf ne vaut plus.
pub const WALK_LIMIT: f32 = 1.8;
/// Traînée d'un nageur, N par (m/s)² : 25 s'il se laisse glisser, 38 bras et jambes en action.
pub const SWIM_DRAG: f32 = 30.0;
/// Part de l'énergie d'un nageur qui le fait avancer.
const SWIM_YIELD: f32 = 0.065;
/// Part de l'énergie d'un grimpeur qui le fait monter.
const CLIMB_YIELD: f32 = 0.2;
/// Repos debout (W/kg), premier terme de Pandolf.
const STANDING: f32 = 1.5;
/// Se tenir à une paroi sans bouger (W/kg), en plus du repos.
const HANGING: f32 = 1.5;
/// Puissance (W/kg) d'une marche, celle qu'on tient sans s'essouffler, et celle d'une course
/// soutenue (une kilocalorie par kilogramme et par kilomètre, à 17 km/h).
const EASY: f32 = 4.2;
const STEADY: f32 = 10.0;
const HARD: f32 = 20.0;

/// Puissance (W) d'un marcheur de `mass` kg qui porte `load` kg à `speed` m/s sur une pente de
/// `grade` pour cent ; `terrain` : 1 sur une route, 1,2 dans les broussailles, 2,1 dans le sable.
#[must_use]
pub fn pandolf(mass: f32, load: f32, speed: f32, grade: f32, terrain: f32) -> f32 {
    let mass = mass.max(1.0);
    let load = load.max(0.0);
    let all = mass + load;
    STANDING * mass
        + 2.0 * all * (load / mass).powi(2)
        + terrain * all * (1.5 * speed * speed + 0.35 * speed * grade)
}

/// Part de sa vitesse que garde, au même effort, un marcheur de `mass` kg allant à `speed` m/s
/// quand il prend `load` kg. 0 : la charge est trop lourde pour avancer.
///
/// Un jeu fait marcher plus vite qu'une personne : au-delà du domaine de l'équation, la part est
/// celle de sa limite.
#[must_use]
pub fn loaded_pace(mass: f32, load: f32, speed: f32) -> f32 {
    if load <= 0.0 || speed <= 0.0 {
        return 1.0;
    }
    let mass = mass.max(1.0);
    let v = speed.min(WALK_LIMIT);
    let all = mass + load;
    // Pandolf(mass, 0, v) = Pandolf(mass, load, v'), résolu pour v'.
    let left = 1.5 * mass * v * v - 2.0 * all * (load / mass).powi(2);
    (left.max(0.0) / (1.5 * all)).sqrt() / v
}

/// Charge (kg) qui ralentit autant un marcheur de `mass` kg que tirer avec `force` newtons : la
/// puissance de traction s'ajoute à celle de la marche, et il y met un effort soutenu.
#[must_use]
pub fn towing(mass: f32, force: f32) -> f32 {
    let mass = mass.max(1.0);
    if force <= 0.0 {
        return 0.0;
    }
    // 1,5·m·v² + F·v/rendement = effort soutenu ; jamais plus vite que son pas de confort.
    let v = 1.34f32;
    let half = force / CLIMB_YIELD / (3.0 * mass);
    let most = (STEADY - STANDING) / 1.5;
    let pace = (((half * half + most).sqrt() - half) / v).min(1.0);
    let (mut low, mut high) = (0.0f32, 3.0 * mass);
    for _ in 0..20 {
        let load = 0.5 * (low + high);
        if loaded_pace(mass, load, v) > pace {
            low = load;
        } else {
            high = load;
        }
    }
    0.5 * (low + high)
}

/// Puissance (W) d'un nageur à `speed` m/s dans l'eau, dont les membres poussent en plus de
/// `lift` newtons vers le haut.
#[must_use]
pub fn swimming(mass: f32, speed: f32, lift: f32) -> f32 {
    // Battre des jambes sur place : un newton de portance coûte environ trois watts.
    STANDING * mass + SWIM_DRAG * speed.powi(3) / SWIM_YIELD + 3.0 * lift.abs()
}

/// Puissance (W) d'un grimpeur qui monte à `rise` m/s ; descendre ne coûte que de se tenir.
#[must_use]
pub fn climbing(mass: f32, load: f32, rise: f32, gravity: f32) -> f32 {
    let all = mass + load;
    STANDING * mass + HANGING * all + all * gravity * rise.max(0.0) / CLIMB_YIELD
}

/// Vitesse à laquelle un effort de `power` watts vide la réserve d'un corps de `mass` kg : 1 pour
/// une course soutenue, sans charge. Négatif, elle se refait : −1 en marchant ou au repos.
#[must_use]
pub fn drain(power: f32, mass: f32) -> f32 {
    let each = power / mass.max(1.0);
    if each > STEADY {
        (each - STEADY) / (HARD - STEADY)
    } else {
        -((STEADY - each) / (STEADY - EASY)).min(1.0)
    }
}

/// [`drain`] d'un corps au sol qui porte `load` kg et court (`runs`) ou marche à `speed` m/s.
///
/// Un jeu fait marcher plus vite qu'une personne : sans charge, marcher repose toujours.
#[must_use]
pub fn drain_on_foot(mass: f32, load: f32, speed: f32, runs: bool) -> f32 {
    let mass = mass.max(1.0);
    if runs {
        drain(HARD * (mass + load.max(0.0)), mass)
    } else if load <= 0.0 {
        -1.0
    } else {
        drain(pandolf(mass, load, speed.min(WALK_LIMIT), 0.0, 1.0), mass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pandolf_matches_the_published_form() {
        // 75 kg, 20 kg, 1,34 m/s, à plat : 112,5 + 13,5 + 255,9 W.
        assert!((pandolf(75.0, 20.0, 1.34, 0.0, 1.0) - 381.9).abs() < 0.5);
        // Même effort : la vitesse trouvée rend la puissance de départ.
        for load in [0.0, 10.0, 20.0, 40.0] {
            let v = 1.34 * loaded_pace(75.0, load, 1.34);
            let gap = pandolf(75.0, load, v, 0.0, 1.0) / pandolf(75.0, 0.0, 1.34, 0.0, 1.0);
            assert!((gap - 1.0).abs() < 1e-3, "{load} kg : {v} m/s, {gap}");
        }
        assert_eq!(loaded_pace(75.0, 90.0, 1.34), 0.0);
        assert!(loaded_pace(75.0, 0.0, 5.0) == 1.0);
    }

    #[test]
    fn swimmers_and_climbers_spend_what_was_measured() {
        // 1,38 l/min × 20,9 kJ/l = 481 W pour 66,8 kg à 0,94 m/s.
        let swim = swimming(66.8, 0.94, 0.0);
        assert!((swim / 481.0 - 1.0).abs() < 0.1, "{swim}");
        // 3,1 l/min = 1 080 W à 0,25 m/s, 80 kg.
        let climb = climbing(80.0, 0.0, 0.25, 9.81);
        assert!((climb / 1080.0 - 1.0).abs() < 0.15, "{climb}");
    }

    #[test]
    fn a_walk_restores_and_a_run_empties() {
        assert_eq!(drain(pandolf(75.0, 0.0, 1.34, 0.0, 1.0), 75.0), -1.0);
        assert_eq!(drain_on_foot(75.0, 0.0, 5.0, false), -1.0);
        assert!((drain_on_foot(75.0, 0.0, 5.0, true) - 1.0).abs() < 1e-5);
        assert!(drain_on_foot(75.0, 40.0, 1.34, false) > drain_on_foot(75.0, 20.0, 1.34, false));
        let ladder = drain(climbing(75.0, 0.0, 0.25, 9.81), 75.0);
        assert!((0.1..0.8).contains(&ladder), "{ladder}");
        let heavy = drain(climbing(75.0, 20.0, 0.25, 9.81), 75.0);
        assert!(heavy > ladder);
    }
}
