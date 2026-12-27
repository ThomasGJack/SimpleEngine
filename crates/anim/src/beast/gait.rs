//! Lois des allures, sans unités : la même règle fait marcher un lapin et un cheval.
//!
//! - Nombre de Froude : v² / (g·h), h étant la hauteur de la hanche.
//! - Du pas au trot à 0,35 : Griffin et coll., J. Exp. Biol. 207, 4215 (2004), chevaux de 90 à
//!   720 kg, de 1,6 à 2,3 m/s.
//! - Du trot au galop entre 2 et 3 : Alexander et Jayes, J. Zool. 201, 135 (1983), cité et
//!   retrouvé (2,8) par J. Exp. Biol. 209, 4061 (2006).
//! - Longueur de foulée 2,3·h·Fr^0,3 : Alexander (1976, 1989).
//! - Part du cycle au sol : 0,47 à Fr 0,5 et 0,39 à Fr 1 au trot (Bullimore et Burn, J. Exp. Biol.
//!   209, 455, 2006), 0,66 au pas chez le chien (PMC5450805). Une seule loi, 0,39·Fr^−0,27, passe
//!   par ces points.

/// Pesanteur (m/s²).
const G: f32 = 9.81;
/// Froude du passage du pas au trot.
pub const WALK_TO_TROT: f32 = 0.35;
/// Froude du passage du trot au galop : milieu de la plage publiée.
pub const TROT_TO_GALLOP: f32 = 2.5;
/// En ralentissant, l'allure du dessus tient un peu plus longtemps : elle ne clignote pas.
const LINGER: f32 = 0.85;

/// Allure d'une bête.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    /// À l'arrêt.
    #[default]
    Stand,
    /// Pas : un pied après l'autre.
    Walk,
    /// Trot : par diagonales.
    Trot,
    /// Galop : les arrières, puis les avants.
    Gallop,
    /// Bond d'un lapin, ou saut d'un obstacle.
    Leap,
}

impl Pace {
    /// Nom français.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Stand => "arrêt",
            Self::Walk => "pas",
            Self::Trot => "trot",
            Self::Gallop => "galop",
            Self::Leap => "bond",
        }
    }
}

/// Nombre de Froude à `speed` m/s pour une hanche à `hip` m.
#[must_use]
pub fn froude(speed: f32, hip: f32) -> f32 {
    speed * speed / (G * hip.max(1e-3))
}

/// Vitesse (m/s) à ce nombre de Froude.
#[must_use]
pub fn speed_at(froude: f32, hip: f32) -> f32 {
    (froude.max(0.0) * G * hip.max(1e-3)).sqrt()
}

/// Longueur d'une foulée (m).
#[must_use]
pub fn stride_length(froude: f32, hip: f32) -> f32 {
    2.3 * hip * froude.max(1e-5).powf(0.3)
}

/// Part du cycle qu'un pied passe au sol.
#[must_use]
pub fn duty(froude: f32) -> f32 {
    (0.39 * froude.max(1e-5).powf(-0.27)).clamp(0.16, 0.72)
}

/// Allure à cette vitesse, sachant la précédente.
#[must_use]
pub fn pace(froude: f32, before: Pace, hops: bool) -> Pace {
    if froude < 4e-4 {
        return Pace::Stand;
    }
    if hops {
        return Pace::Leap;
    }
    let limit = |up: f32, already: bool| if already { up * LINGER } else { up };
    if froude > limit(TROT_TO_GALLOP, before == Pace::Gallop) {
        Pace::Gallop
    } else if froude > limit(WALK_TO_TROT, matches!(before, Pace::Trot | Pace::Gallop)) {
        Pace::Trot
    } else {
        Pace::Walk
    }
}

/// Moment de la foulée (0 à 1) où la patte se pose. `pair` compte depuis l'avant.
///
/// Pas : arrière gauche, avant gauche, arrière droit, avant droit, à un quart de cycle. Galop :
/// arrières décalés de 12 %, avants de 18 % (plages publiées : 10 à 25 % et 10 à 35 %,
/// PMC7805771). Au-delà de quatre pattes, l'onde part de l'arrière.
#[must_use]
pub fn touch_down(pace: Pace, pairs: usize, pair: usize, right: bool) -> f32 {
    let side = if right { 0.5 } else { 0.0 };
    let from_back = (pairs - 1 - pair.min(pairs - 1)) as f32;
    let front = pairs > 1 && pair == 0;
    let at = match pace {
        _ if pairs == 1 => side,
        Pace::Stand | Pace::Walk if pairs == 2 => side + 0.25 * from_back,
        Pace::Stand | Pace::Walk | Pace::Trot => side + 0.5 * from_back,
        Pace::Gallop if pairs == 2 => match (front, right) {
            (false, false) => 0.0,
            (false, true) => 0.12,
            (true, false) => 0.44,
            (true, true) => 0.62,
        },
        // Un corps à six pattes ou plus garde le trot : jamais tous les pieds en l'air.
        Pace::Gallop => side + 0.5 * from_back,
        Pace::Leap => match (front, right) {
            (false, false) => 0.0,
            (false, true) => 0.04,
            (true, false) => 0.42,
            (true, true) => 0.52,
        },
    };
    at.fract()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vitesse montée puis descendue : allure et Froude de chaque changement.
    #[test]
    fn changes_happen_at_the_published_froude_whatever_the_size() {
        for hip in [0.18f32, 0.5, 1.0, 1.4, 3.0] {
            let (mut now, mut walk, mut trot) = (Pace::Walk, 0.0, 0.0);
            for i in 1..4000 {
                let v = i as f32 * 0.005 * hip.sqrt();
                let fr = froude(v, hip);
                let next = pace(fr, now, false);
                match (now, next) {
                    (Pace::Walk, Pace::Trot) => walk = fr,
                    (Pace::Trot, Pace::Gallop) => trot = fr,
                    _ => {}
                }
                now = next;
            }
            assert!((walk / 0.35 - 1.0).abs() < 0.2, "pas-trot : {walk}");
            assert!((2.0..=3.0).contains(&trot), "trot-galop : {trot}");
        }
        // Chevaux de Griffin et coll. : 1,6 à 2,3 m/s selon la taille.
        for hip in [0.75f32, 1.5] {
            let v = speed_at(WALK_TO_TROT, hip);
            assert!((1.5..=2.4).contains(&v), "{v}");
        }
    }

    #[test]
    fn a_trot_goes_by_diagonals_and_a_walk_foot_by_foot() {
        let at = |p, pair, right| touch_down(p, 2, pair, right);
        assert_eq!(at(Pace::Trot, 0, false), at(Pace::Trot, 1, true));
        assert_eq!(at(Pace::Trot, 0, true), at(Pace::Trot, 1, false));
        let mut feet =
            [(0, false), (0, true), (1, false), (1, true)].map(|(p, r)| at(Pace::Walk, p, r));
        feet.sort_by(f32::total_cmp);
        assert_eq!(feet, [0.0, 0.25, 0.5, 0.75]);
        assert!((duty(0.5) - 0.47).abs() < 0.01 && (duty(1.0) - 0.39).abs() < 0.01);
    }
}
