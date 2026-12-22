//! Un corps debout dans le vent : traînée, adhérence des semelles, vitesse d'un pas.
//!
//! L'air pousse un personnage de `F = ½ ρ S |v| v`, `v` étant la vitesse de l'air par rapport
//! à lui et `S` sa surface de traînée. Ses semelles retiennent au plus `G = µ m g`. Tant que
//! `F < G`, il tient et se penche ; au-delà, il glisse avec l'accélération `(F − G) / m`.

use glam::Vec3;

/// Masse volumique de l'air à 20 °C (kg/m³).
const AIR_DENSITY: f32 = 1.204_58;
/// Vitesse (m/s) sous laquelle le frottement arrête un corps qui ne reçoit plus assez de vent.
const STILL: f32 = 1e-3;

/// Prise au vent d'un corps debout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindStance {
    /// Masse (kg).
    pub mass: f32,
    /// Coefficient de frottement des semelles.
    pub grip: f32,
    /// Surface de traînée `Cx × S` (m²).
    pub area: f32,
    /// Pesanteur (m/s²).
    pub gravity: f32,
}

impl Default for WindStance {
    /// Adulte habillé de 75 kg, semelles de caoutchouc sur un sol sec.
    fn default() -> Self {
        Self {
            mass: 75.0,
            grip: 0.7,
            area: 0.75,
            gravity: 9.81,
        }
    }
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

impl WindStance {
    /// Force horizontale (N) d'un air qui passe à la vitesse `flow` (m/s).
    #[must_use]
    pub fn force(&self, flow: Vec3) -> Vec3 {
        let flow = flat(flow);
        flow * (0.5 * AIR_DENSITY * self.area * flow.length())
    }

    /// Force (N) que les semelles retiennent.
    #[must_use]
    pub fn hold(&self) -> f32 {
        self.grip * self.mass * self.gravity
    }

    /// Vent (m/s) à partir duquel un corps immobile glisse.
    #[must_use]
    pub fn slip_speed(&self) -> f32 {
        (2.0 * self.hold() / (AIR_DENSITY * self.area).max(1e-6)).sqrt()
    }

    /// Part de la vitesse de marche gardée : ce que les semelles retiennent déjà contre le
    /// vent ne sert plus à avancer. Dans le dos, le vent ne fait pas marcher plus vite.
    #[must_use]
    pub fn walk_factor(&self, wish: Vec3, air: Vec3) -> f32 {
        let force = self.force(air - wish);
        let hold = self.hold().max(1e-6);
        if force.length() >= hold {
            return 0.0;
        }
        // Le frein de l'air calme est déjà compris dans la vitesse de marche : sans cela, le
        // moindre souffle ralentirait d'un coup un coureur.
        let wind = force - self.force(-wish);
        (1.0 + wind.dot(flat(wish).normalize_or_zero()) / hold).clamp(0.0, 1.0)
    }

    /// Nouvelle vitesse (m/s) donnée par le vent `air` à un corps déjà emporté à `blown`, après
    /// `dt` secondes. `walk` : vitesse propre de marche. En l'air, rien ne le retient.
    #[must_use]
    pub fn blow(&self, blown: Vec3, walk: Vec3, air: Vec3, grounded: bool, dt: f32) -> Vec3 {
        let blown = flat(blown);
        let mut force = self.force(air - walk - blown);
        let limit = if grounded { self.hold() } else { 0.0 };
        if !grounded {
            // En saut, seul l'écart avec l'air calme pousse : sans vent, un saut n'est pas freiné.
            force -= self.force(-walk);
        }
        let speed = blown.length();
        if speed < STILL {
            let over = force.length() - limit;
            return force.normalize_or_zero() * (over.max(0.0) / self.mass * dt);
        }
        let heading = blown / speed;
        let next = blown + (force - heading * limit) / self.mass * dt;
        // Le frottement arrête, il ne repart jamais dans l'autre sens.
        if grounded && next.dot(heading) <= 0.0 && force.length() <= limit {
            Vec3::ZERO
        } else {
            next
        }
    }

    /// Inclinaison (vecteur de rotation, rad) d'un corps debout qui s'équilibre : la résultante
    /// du poids et du vent passe par ses pieds, `tan θ = F / (m g)`. Au plus l'angle où les
    /// semelles lâchent, `tan θ = µ`.
    #[must_use]
    pub fn lean(&self, air: Vec3) -> Vec3 {
        let force = self.force(air);
        let slope = (force.length() / (self.mass * self.gravity).max(1e-6)).min(self.grip);
        // Le haut du corps va contre le vent.
        let against = -force.normalize_or_zero();
        Vec3::Y.cross(against) * slope.atan()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_and_grip_follow_their_formulas() {
        let s = WindStance::default();
        // ½ × 1,20458 × 0,75 × 20² = 180,7 N.
        assert!((s.force(Vec3::X * 20.0).x - 180.687).abs() < 0.01);
        let slip = s.slip_speed();
        assert!((s.force(Vec3::X * slip).length() - 0.7 * 75.0 * 9.81).abs() < 0.05);
        assert!((33.0..35.0).contains(&slip), "{slip}");
        let below = s.blow(Vec3::ZERO, Vec3::ZERO, Vec3::X * (slip - 0.1), true, 0.05);
        assert_eq!(below, Vec3::ZERO);
        assert!(
            s.blow(Vec3::ZERO, Vec3::ZERO, Vec3::X * (slip + 0.5), true, 0.05)
                .x
                > 0.0
        );
    }

    /// Emporté sans fin, il glisse à la vitesse du vent moins celle où il tient.
    #[test]
    fn sliding_settles_at_wind_minus_slip_speed() {
        let s = WindStance::default();
        let mut v = Vec3::ZERO;
        for _ in 0..4000 {
            v = s.blow(v, Vec3::ZERO, Vec3::X * 45.0, true, 0.05);
        }
        let expected = 45.0 - s.slip_speed();
        assert!((v.x - expected).abs() < 0.05, "{} {expected}", v.x);
        // Le vent tombe : arrêt en v² / (2 µ g), sans repartir en arrière.
        let (start, mut x) = (v.x, 0.0);
        for _ in 0..20_000 {
            v = s.blow(v, Vec3::ZERO, Vec3::ZERO, true, 0.001);
            x += v.x * 0.001;
        }
        assert_eq!(v, Vec3::ZERO);
        let exact = start * start / (2.0 * 0.7 * 9.81);
        assert!((x - exact).abs() / exact < 0.08, "{x} {exact}");
    }

    #[test]
    fn one_leans_into_the_wind_and_walks_slower_against_it() {
        let s = WindStance::default();
        let lean = s.lean(Vec3::X * 20.0);
        let up = glam::Quat::from_scaled_axis(lean) * Vec3::Y;
        let tan = -up.x / up.y;
        assert!((tan - 180.687 / 735.75).abs() < 1e-3, "{tan}");
        assert_eq!(s.lean(Vec3::ZERO), Vec3::ZERO);
        let against = s.walk_factor(Vec3::NEG_X * 1.5, Vec3::X * 20.0);
        assert!((0.55..0.65).contains(&against), "{against}");
        assert_eq!(s.walk_factor(Vec3::X * 1.5, Vec3::X * 20.0), 1.0);
        // Un souffle ne change presque rien à une course de 6 m/s, même contre lui.
        assert_eq!(s.walk_factor(Vec3::X * 6.0, Vec3::ZERO), 1.0);
        assert!(s.walk_factor(Vec3::X * 6.0, Vec3::X * -0.05) > 0.999);
        let jump = |air| s.blow(Vec3::ZERO, Vec3::X * 6.0, air, false, 0.05).length();
        assert_eq!(jump(Vec3::ZERO), 0.0);
        assert!(jump(Vec3::X * -0.05) < 1e-3, "{}", jump(Vec3::X * -0.05));
        assert_eq!(s.walk_factor(Vec3::NEG_X * 1.5, Vec3::X * 40.0), 0.0);
    }
}
