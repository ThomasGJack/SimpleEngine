//! Aile, gouverne ou dérive, découpée en bandes le long de l'envergure.
//!
//! Chaque bande sent sa propre vitesse d'air (roulis, lacet, souffle de l'hélice). C'est ce qui
//! donne, sans réglage à la main, l'amortissement du roulis, l'aile basse qui décroche la
//! première et la vrille.
//!
//! Repère du véhicule : X à droite, Y en haut, −Z devant, origine au centre de gravité.

use glam::Vec3;

use super::foil::{
    Foil, FoilCoefficients, FoilSetting, control_effect, ground_effect, section_slope,
};
use super::section::Section;

/// Traînée de profil d'une aile.
pub const WING_DRAG: f32 = 0.012;
/// Rendement d'envergure d'Oswald d'une aile ordinaire.
const OSWALD: f32 = 0.8;
/// Rapport entre la portance prolongée en ligne droite jusqu'au décrochage et la portance
/// maximale : la courbe s'arrondit.
const ROUNDING: f32 = 1.15;
/// Les deux points de Gauss d'une longueur unité : (1 ∓ 1/√3) / 2.
const GAUSS: [f32; 2] = [0.211_324_87, 0.788_675_13];
/// Début des ailerons sur un panneau qui porte aussi des volets, en part de sa longueur.
const AILERONS_FROM: f32 = 0.5;

/// Panneau d'aile : une demi-aile, un demi-empennage ou une dérive.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wing {
    /// Surface (m²).
    pub area: f32,
    /// Allongement de ce panneau.
    pub aspect: f32,
    /// 2 si un panneau symétrique prolonge celui-ci.
    pub pair: f32,
    /// Vers le bord d'attaque.
    pub along: Vec3,
    /// Vers l'extrados.
    pub normal: Vec3,
    /// Calage (rad).
    pub incidence: f32,
    /// Portance sans incidence.
    pub camber: f32,
    /// Part mobile de la corde : aileron, profondeur ou direction.
    pub control: f32,
    /// Part de la corde en volets, sur la moitié du panneau proche du fuselage.
    pub flap: f32,
    /// Décrochage (rad).
    pub stall: f32,
    /// Profil : mesuré, il fixe la portance maximale et l'angle de décrochage.
    pub section: Section,
    /// Braquage maximal de la part mobile (rad).
    pub travel: f32,
    /// Nombre de bandes.
    pub strips: u8,
}

/// Air et commandes d'un panneau à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WingAir {
    /// Vitesse du véhicule dans l'air, dans son repère (m/s).
    pub velocity: Vec3,
    /// Vitesse de rotation, dans son repère (rad/s).
    pub spin: Vec3,
    /// Densité (kg/m³).
    pub density: f32,
    /// Braquage de la gouverne (rad), positif quand il augmente la portance.
    pub control: f32,
    /// Braquage des volets (rad).
    pub flaps: f32,
    /// Givre, de 0 à 1.
    pub ice: f32,
    /// Hauteur du panneau au-dessus du sol (m).
    pub height: f32,
    /// Angle dont une aile placée devant rabat l'air (rad).
    pub downwash: f32,
    /// Véhicule lointain : deux bandes au plus, placées pour garder la portance et le roulis.
    pub far: bool,
}

impl Default for WingAir {
    fn default() -> Self {
        Self {
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
            density: 1.225,
            control: 0.0,
            flaps: 0.0,
            ice: 0.0,
            height: f32::INFINITY,
            downwash: 0.0,
            far: false,
        }
    }
}

/// Effort d'un panneau sur le véhicule.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WingLoad {
    /// Force (N).
    pub force: Vec3,
    /// Moment autour du centre de gravité (N·m).
    pub moment: Vec3,
    /// Coefficient de portance moyen.
    pub lift: f32,
    /// Part décrochée, de 0 à 1.
    pub stalled: f32,
}

impl Wing {
    /// Allongement de la voilure entière.
    #[must_use]
    pub fn whole_aspect(&self) -> f32 {
        (self.aspect * self.pair).max(0.1)
    }

    /// Pente de portance (par radian) : aile droite, formule de Helmbold.
    #[must_use]
    pub fn slope(&self) -> f32 {
        self.shape().slope(self.whole_aspect())
    }

    /// C'est un gouvernail ou une dérive mobile.
    #[must_use]
    pub fn steers(&self) -> bool {
        self.control > 0.0 && self.normal.x.abs() > 0.7
    }

    /// Longueur du panneau (m).
    #[must_use]
    pub fn length(&self) -> f32 {
        (self.area * self.aspect).max(0.0).sqrt()
    }

    /// Profil.
    #[must_use]
    pub fn foil(&self) -> Foil {
        let shape = self.shape();
        if shape.section != Section::Thin {
            return shape;
        }
        Foil {
            max_lift: ((self.slope() * self.stall + self.camber) / ROUNDING).max(0.05),
            ..shape
        }
    }

    /// Profil, sans sa portance maximale.
    fn shape(&self) -> Foil {
        let base = Foil {
            camber_lift: self.camber,
            drag: WING_DRAG,
            oswald: OSWALD,
            ..Foil::default()
        };
        match self.section.data() {
            Some(data) => Foil {
                // Plafond de portance d'une aile finie : 90 % de celui de son profil (Raymer).
                max_lift: 0.9 * data.max_lift,
                // Même angle de portance nulle que le profil.
                camber_lift: data.camber * section_slope(self.whole_aspect(), data.slope)
                    / (std::f32::consts::TAU * data.slope),
                section: self.section,
                ..base
            },
            None => base,
        }
    }

    /// Coefficient de portance maximal, volets braqués de `flaps` (rad).
    #[must_use]
    pub fn lift_max(&self, flaps: f32) -> f32 {
        let foil = self.foil();
        let clean = FoilSetting {
            aspect: self.whole_aspect(),
            ..FoilSetting::default()
        };
        let flapped = FoilSetting {
            flap_chord: self.flap,
            flap_angle: flaps,
            ..clean
        };
        let part = if self.flap > 0.0 { AILERONS_FROM } else { 0.0 };
        foil.max_lift + (foil.max_lift_with(&flapped) - foil.max_lift) * part
    }

    /// Portance gagnée par radian de gouverne, rapportée à la pression dynamique (m²).
    #[must_use]
    pub fn control_lift(&self) -> f32 {
        let part = if self.flap > 0.0 {
            1.0 - AILERONS_FROM
        } else {
            1.0
        };
        self.area * part * self.slope() * control_effect(self.control)
    }

    /// Angle dont l'air est rabattu loin derrière l'aile : `2 Cz / (π A)`.
    #[must_use]
    pub fn downwash(&self, lift: f32) -> f32 {
        2.0 * lift / (std::f32::consts::PI * self.whole_aspect())
    }

    /// Effort de l'air sur le panneau dont le quart de corde est en `at`.
    #[must_use]
    pub fn load(&self, at: Vec3, air: &WingAir) -> WingLoad {
        let foil = self.foil();
        self.load_of(at, air, |angle, setting| foil.coefficients(angle, setting))
    }

    /// Comme [`Self::load`], avec les coefficients d'un profil mesuré : `polar` les donne pour
    /// un angle d'attaque (rad, de −π à π).
    #[must_use]
    pub fn load_of(
        &self,
        at: Vec3,
        air: &WingAir,
        polar: impl Fn(f32, &FoilSetting) -> FoilCoefficients,
    ) -> WingLoad {
        let mut load = WingLoad::default();
        let out = self.along.cross(self.normal);
        let length = self.length();
        let chord = self.area / length.max(1e-4);
        // Deux points de Gauss valent exactement quatre bandes pour un effort qui varie comme le
        // carré de la place le long de l'aile, et tombent un dans les volets, un dans les ailerons.
        let gauss = air.far && self.strips > 2;
        let strips = if gauss { 2 } else { self.strips.max(1) };
        let n = f32::from(strips);
        let area = self.area / n;
        // Le côté de l'aile qui s'éloigne du fuselage.
        let outward = if at.dot(out) < 0.0 { -out } else { out };
        let lies_flat = self.normal.y.abs() > 0.5;
        let induced = if lies_flat {
            ground_effect(air.height, length * self.pair)
        } else {
            1.0
        };
        for i in 0..strips {
            let along = if gauss {
                GAUSS[usize::from(i)]
            } else {
                (f32::from(i) + 0.5) / n
            };
            let place = at + outward * ((along - 0.5) * length);
            let v = air.velocity + air.spin.cross(place);
            let (ahead, above) = (v.dot(self.along), v.dot(self.normal));
            let speed2 = ahead * ahead + above * above;
            if speed2 < 1e-4 || !speed2.is_finite() {
                continue;
            }
            let (flap_chord, flap_angle) = if self.flap > 0.0 && along < AILERONS_FROM {
                (self.flap, air.flaps)
            } else {
                (self.control, air.control)
            };
            let setting = FoilSetting {
                aspect: self.whole_aspect(),
                flap_chord,
                flap_angle,
                ice: air.ice,
                induced,
            };
            let angle = (-above).atan2(ahead) + self.incidence - air.downwash;
            let c = polar(crate::physics::wrap_angle(angle), &setting);
            let press = 0.5 * air.density * speed2 * area;
            let speed = speed2.sqrt();
            let back = -(self.along * ahead + self.normal * above) / speed;
            let up = (self.normal * ahead - self.along * above) / speed;
            // La portance est perpendiculaire à l'air reçu, que l'aile de devant a rabattu.
            let up = up + back * air.downwash;
            let force = (up * c.lift + back * c.drag) * press;
            load.force += force;
            load.moment += place.cross(force) + out * (c.moment * press * chord);
            load.lift += c.lift / n;
            load.stalled += c.stalled / n;
        }
        load
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RIGHT: Vec3 = Vec3::new(2.75, 0.0, 0.0);

    /// Demi-aile droite d'un Cessna 172 : 11 m d'envergure, 16,2 m² en tout.
    fn half() -> Wing {
        Wing {
            area: 8.1,
            aspect: 5.5 * 5.5 / 8.1,
            pair: 2.0,
            along: Vec3::NEG_Z,
            normal: Vec3::Y,
            incidence: 0.0,
            camber: 0.25,
            control: 0.25,
            flap: 0.0,
            stall: 0.28,
            section: Section::Thin,
            travel: 0.42,
            strips: 4,
        }
    }

    fn both(air: &WingAir) -> WingLoad {
        let (r, l) = (half().load(RIGHT, air), half().load(-RIGHT, air));
        WingLoad {
            force: r.force + l.force,
            moment: r.moment + l.moment,
            lift: 0.5 * (r.lift + l.lift),
            stalled: 0.5 * (r.stalled + l.stalled),
        }
    }

    /// Air reçu à 50 m/s sous un angle d'attaque (rad).
    fn flying(angle: f32) -> WingAir {
        WingAir {
            velocity: Vec3::new(0.0, -50.0 * angle.sin(), -50.0 * angle.cos()),
            ..WingAir::default()
        }
    }

    /// Vue de loin, l'aile garde les mêmes efforts en vol courant : virage, roulis, volets.
    #[test]
    fn a_far_wing_keeps_the_same_forces() {
        let wing = Wing {
            flap: 0.3,
            ..half()
        };
        for (spin, control, flaps) in [
            (Vec3::ZERO, 0.0, 0.0),
            (Vec3::new(0.1, 0.2, 0.6), 0.0, 0.0),
            (Vec3::new(0.05, 0.1, -0.3), 0.15, 0.3),
        ] {
            let near = WingAir {
                spin,
                control,
                flaps,
                ..flying(0.06)
            };
            let far = WingAir { far: true, ..near };
            let (a, b) = (wing.load(RIGHT, &near), wing.load(RIGHT, &far));
            assert!(
                a.force.distance(b.force) < 0.005 * a.force.length(),
                "{a:?} {b:?}"
            );
            assert!(
                a.moment.distance(b.moment) < 0.01 * a.moment.length(),
                "{a:?} {b:?}"
            );
        }
    }

    #[test]
    fn level_flight_gives_the_lift_and_drag_of_the_formula() {
        let a = 0.05_f32;
        let load = both(&flying(a));
        let cl = 0.25 + half().slope() * a;
        let q = 0.5 * 1.225 * 2500.0 * 16.2;
        let cd = WING_DRAG + cl * cl / (std::f32::consts::PI * OSWALD * half().whole_aspect());
        let up = load.force.y * a.cos() - load.force.z * a.sin();
        let back = load.force.z * a.cos() + load.force.y * a.sin();
        assert!((up / (q * cl) - 1.0).abs() < 0.001, "{up} {}", q * cl);
        assert!((back / (q * cd) - 1.0).abs() < 0.001, "{back} {}", q * cd);
        assert!(load.force.x.abs() < 0.01 && load.moment.y.abs() < 0.01);
    }

    #[test]
    fn roll_is_damped_as_the_formula_says_until_the_wing_stalls() {
        // Autour de −Z : positif à droite.
        let p = 0.2;
        let roll = |angle: f32| {
            let air = WingAir {
                spin: Vec3::NEG_Z * p,
                ..flying(angle)
            };
            both(&air).moment.dot(Vec3::NEG_Z)
        };
        // Aile rectangulaire : Clp = −(a + Cx) / 6 pour p b / 2V, en théorie des bandes.
        let expected = -(half().slope() + WING_DRAG) / 6.0
            * (p * 11.0 / 100.0)
            * (0.5 * 1.225 * 2500.0 * 16.2 * 11.0);
        let got = roll(0.0);
        assert!((got / expected - 1.0).abs() < 0.03, "{got} {expected}");
        // Décrochée, l'aile qui descend porte moins : le roulis s'entretient, c'est la vrille.
        assert!(roll(0.34) > 0.0, "{}", roll(0.34));
    }

    #[test]
    fn controls_flaps_and_downwash_push_the_expected_way() {
        let plain = half().load(RIGHT, &flying(0.03));
        let down = half().load(
            RIGHT,
            &WingAir {
                control: 0.2,
                ..flying(0.03)
            },
        );
        assert!(down.force.y > plain.force.y + 1000.0);
        // La mesure suit l'efficacité annoncée (petits angles).
        let small = half().load(
            RIGHT,
            &WingAir {
                control: 0.02,
                ..flying(0.0)
            },
        );
        let rate = (small.force.y - half().load(RIGHT, &flying(0.0)).force.y) / 0.02;
        let told = half().control_lift() * 0.5 * 1.225 * 2500.0;
        assert!((rate / told - 1.0).abs() < 0.02, "{rate} {told}");
        let flapped = Wing {
            flap: 0.25,
            ..half()
        };
        assert!(flapped.lift_max(0.6) > flapped.lift_max(0.0) + 0.1);
        let behind = half().load(
            RIGHT,
            &WingAir {
                downwash: 0.05,
                ..flying(0.05)
            },
        );
        assert!(behind.lift < half().load(RIGHT, &flying(0.05)).lift - 0.1);
    }

    #[test]
    fn a_fin_turns_the_nose_into_the_wind() {
        // Dérive : l'extrados regarde à gauche.
        let fin = Wing {
            area: 1.5,
            aspect: 1.3,
            pair: 1.0,
            normal: Vec3::NEG_X,
            camber: 0.0,
            ..half()
        };
        let slip = fin.load(
            Vec3::new(0.0, 0.8, 4.5),
            &WingAir {
                velocity: Vec3::new(5.0, 0.0, -50.0),
                ..WingAir::default()
            },
        );
        assert!(slip.moment.y < -50.0, "{slip:?}");
    }
}
