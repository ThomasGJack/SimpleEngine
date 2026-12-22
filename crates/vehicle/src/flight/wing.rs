//! Aile, empennage ou dérive, découpés en bandes le long de l'envergure.
//!
//! Chaque bande sent sa propre vitesse d'air (roulis, lacet, souffle de l'hélice, rafale). C'est
//! ce qui donne, sans réglage à la main, l'amortissement du roulis, l'aile basse qui décroche la
//! première et la vrille.
//!
//! Repère du véhicule : X à droite, Y en haut, −Z devant, origine au centre de gravité.

use glam::Vec3;

use super::foil::{Foil, FoilSetting, ground_effect};

/// Bandes par demi-aile.
const STRIPS: usize = 4;

/// Aile entière (deux demi-ailes si `mirrored`), en unités réelles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wing {
    /// Quart de corde au milieu de l'aile, ou au pied d'une dérive (m).
    pub root: Vec3,
    /// Envergure totale, ou hauteur d'une dérive (m).
    pub span: f32,
    /// Corde au milieu (m).
    pub root_chord: f32,
    /// Corde au bout (m).
    pub tip_chord: f32,
    /// Calage (rad), positif à cabrer.
    pub incidence: f32,
    /// Vrillage du bout par rapport au milieu (rad), souvent négatif : le bout décroche après.
    pub twist: f32,
    /// Dièdre (rad), positif vers le haut.
    pub dihedral: f32,
    /// Flèche du quart de corde (rad), positive vers l'arrière.
    pub sweep: f32,
    /// Dérive : dressée vers le haut au lieu de s'étendre de chaque côté.
    pub vertical: bool,
    /// Profil.
    pub foil: Foil,
    /// Part de la corde en gouverne (ailerons, profondeur, direction).
    pub control_chord: f32,
    /// Début de la gouverne, en part de la demi-envergure (0,6 pour des ailerons).
    pub control_from: f32,
    /// Part de la corde en volets, entre le milieu de l'aile et le début des ailerons.
    pub flap_chord: f32,
}

/// Bande d'aile.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    /// Quart de corde (m).
    pub at: Vec3,
    /// Direction de la corde, vers l'avant.
    pub chord: Vec3,
    /// Direction de la portance à angle nul.
    pub normal: Vec3,
    /// Direction de l'envergure.
    pub span: Vec3,
    /// Surface (m²).
    pub area: f32,
    /// Longueur de la corde (m).
    pub length: f32,
    /// −1 à gauche, +1 à droite ou sur une dérive.
    pub side: f32,
    /// La bande porte la gouverne ; sinon les volets.
    pub control: bool,
}

/// Air et commandes d'une aile à un instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StripAir {
    /// Vitesse du véhicule dans l'air, dans son repère (m/s).
    pub velocity: Vec3,
    /// Vitesse de rotation, dans son repère (rad/s).
    pub spin: Vec3,
    /// Densité de l'air (kg/m³).
    pub density: f32,
    /// Braquage de la gouverne (rad), positif vers le bas. Des ailerons s'opposent : la valeur
    /// est celle de l'aile gauche, l'inverse à droite.
    pub control: f32,
    /// La gouverne se braque en sens opposé de chaque côté.
    pub aileron: bool,
    /// Braquage des volets (rad).
    pub flaps: f32,
    /// Givre, de 0 à 1.
    pub ice: f32,
    /// Hauteur au-dessus du sol (m).
    pub height: f32,
    /// Déflexion vers le bas de l'air par une aile située devant (rad).
    pub downwash: f32,
    /// Vitesse d'air ajoutée vers l'arrière par une hélice (m/s).
    pub slipstream: f32,
}

impl Default for StripAir {
    fn default() -> Self {
        Self {
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
            density: 1.225,
            control: 0.0,
            aileron: false,
            flaps: 0.0,
            ice: 0.0,
            height: f32::INFINITY,
            downwash: 0.0,
            slipstream: 0.0,
        }
    }
}

/// Effort d'une aile sur le véhicule.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WingLoad {
    /// Force (N).
    pub force: Vec3,
    /// Couple autour du centre de gravité (N·m).
    pub torque: Vec3,
    /// Coefficient de portance moyen.
    pub lift: f32,
    /// Part décollée de la demi-aile gauche, de 0 à 1.
    pub stalled_left: f32,
    /// Part décollée de la demi-aile droite, de 0 à 1.
    pub stalled_right: f32,
}

impl WingLoad {
    /// Part décollée de l'aile entière.
    pub fn stalled(&self) -> f32 {
        0.5 * (self.stalled_left + self.stalled_right)
    }
}

impl Wing {
    /// Surface (m²).
    pub fn area(&self) -> f32 {
        0.5 * (self.root_chord + self.tip_chord) * self.span
    }

    /// Allongement. Une dérive posée sur le fuselage se comporte comme si elle était 1,5 fois
    /// plus haute.
    pub fn aspect(&self) -> f32 {
        let geometric = self.span * self.span / self.area().max(1e-4);
        if self.vertical {
            1.5 * geometric
        } else {
            geometric
        }
    }

    /// Angle dont l'air est dévié derrière l'aile : `2 Cz / (π A)`.
    pub fn downwash(&self, lift: f32) -> f32 {
        2.0 * lift / (std::f32::consts::PI * self.aspect())
    }

    /// Bandes de l'aile, de la gauche vers la droite ou du pied vers le haut.
    pub fn strips(&self) -> impl Iterator<Item = Strip> + '_ {
        let sides: &[f32] = if self.vertical { &[1.0] } else { &[-1.0, 1.0] };
        let half = if self.vertical {
            self.span
        } else {
            0.5 * self.span
        };
        sides.iter().flat_map(move |&side| {
            (0..STRIPS).map(move |i| {
                let along = (i as f32 + 0.5) / STRIPS as f32;
                let length = self.root_chord + (self.tip_chord - self.root_chord) * along;
                let (sin_d, cos_d) = self.dihedral.sin_cos();
                // Vers la droite pour les deux côtés, afin que la normale reste vers le haut.
                let span = if self.vertical {
                    // Une dérive braquée positivement pousse l'arrière vers la droite.
                    Vec3::NEG_Y
                } else {
                    Vec3::new(cos_d, side * sin_d, 0.0)
                };
                let pitch = self.incidence + self.twist * along;
                let flat = Vec3::NEG_Z;
                let up = span.cross(flat);
                let chord = flat * pitch.cos() + up * pitch.sin();
                let out = if self.vertical { Vec3::Y } else { span * side };
                let reach = half * along;
                Strip {
                    at: self.root + out * reach + Vec3::Z * reach * self.sweep.tan(),
                    chord,
                    normal: span.cross(chord),
                    span,
                    area: length * half / STRIPS as f32,
                    length,
                    side,
                    control: along >= self.control_from,
                }
            })
        })
    }

    /// Effort de l'air sur l'aile.
    pub fn load(&self, air: &StripAir) -> WingLoad {
        let mut load = WingLoad::default();
        let (mut lift, mut area) = (0.0, 0.0);
        let aspect = self.aspect();
        for strip in self.strips() {
            let velocity = air.velocity + air.spin.cross(strip.at) + Vec3::NEG_Z * air.slipstream;
            let ahead = velocity.dot(strip.chord);
            let above = velocity.dot(strip.normal);
            let speed2 = ahead * ahead + above * above;
            area += strip.area;
            if speed2 < 1e-4 || !speed2.is_finite() {
                continue;
            }
            let (chord_part, turn) = if strip.control {
                let turn = if air.aileron {
                    -strip.side * air.control
                } else {
                    air.control
                };
                (self.control_chord, turn)
            } else {
                (self.flap_chord, air.flaps)
            };
            let setting = FoilSetting {
                aspect,
                flap_chord: chord_part,
                flap_angle: turn,
                ice: air.ice,
                induced: if self.vertical {
                    1.0
                } else {
                    ground_effect(air.height + strip.at.y, self.span)
                },
            };
            // L'air défléchi arrive sous un angle plus faible.
            let angle = (-above).atan2(ahead) - air.downwash;
            let c = self.foil.coefficients(angle, &setting);
            let press = 0.5 * air.density * speed2 * strip.area;
            let along = (strip.chord * ahead + strip.normal * above) / speed2.sqrt();
            let across = strip.span.cross(along);
            // La portance est perpendiculaire à l'air que la bande reçoit, donc penchée en
            // arrière par la déflexion.
            let (sin, cos) = air.downwash.sin_cos();
            let across = across * cos - along * sin;
            let force = (across * c.lift - along * c.drag) * press;
            load.force += force;
            load.torque += strip.at.cross(force) + strip.span * (c.moment * press * strip.length);
            lift += c.lift * strip.area;
            let half = if self.vertical { 1.0 } else { 0.5 };
            let part = c.stalled * strip.area / (half * self.area());
            if strip.side < 0.0 {
                load.stalled_left += part;
            } else {
                load.stalled_right += part;
            }
        }
        if self.vertical {
            load.stalled_left = load.stalled_right;
        }
        load.lift = lift / area.max(1e-6);
        load
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flight::foil::lift_slope;

    /// Aile rectangulaire d'un Cessna 172 : 11 m, 16,2 m².
    fn wing() -> Wing {
        Wing {
            root: Vec3::ZERO,
            span: 11.0,
            root_chord: 1.47,
            tip_chord: 1.47,
            incidence: 0.0,
            twist: 0.0,
            dihedral: 0.0,
            sweep: 0.0,
            vertical: false,
            foil: Foil::default(),
            control_chord: 0.25,
            control_from: 0.6,
            flap_chord: 0.25,
        }
    }

    /// Air reçu à 50 m/s sous un angle d'attaque (rad).
    fn flying(angle: f32) -> StripAir {
        StripAir {
            velocity: Vec3::new(0.0, -50.0 * angle.sin(), -50.0 * angle.cos()),
            ..StripAir::default()
        }
    }

    #[test]
    fn level_flight_gives_the_lift_and_drag_of_the_formula() {
        let (w, a) = (wing(), 0.05_f32);
        let load = w.load(&flying(a));
        let cl = 0.25 + lift_slope(w.aspect()) * a;
        let q = 0.5 * 1.225 * 2500.0 * w.area();
        let cd = 0.009 + cl * cl / (std::f32::consts::PI * 0.8 * w.aspect());
        // Portance vers le haut, traînée vers l'arrière, perpendiculaires à l'air reçu.
        let up = load.force.y * a.cos() - load.force.z * a.sin();
        let back = load.force.z * a.cos() + load.force.y * a.sin();
        // `up` est mesuré le long de la portance (0, cos α, −sin α).
        assert!((up / (q * cl) - 1.0).abs() < 0.001, "{up} {}", q * cl);
        assert!((back / (q * cd) - 1.0).abs() < 0.001, "{back} {}", q * cd);
        assert!(load.force.x.abs() < 0.01 && load.torque.y.abs() < 0.01);
    }

    #[test]
    fn roll_is_damped_as_the_formula_says_until_the_wing_stalls() {
        let w = wing();
        let roll = |angle: f32, p: f32| {
            // Autour de −Z : positif à droite.
            let air = StripAir {
                spin: Vec3::NEG_Z * p,
                ..flying(angle)
            };
            w.load(&air).torque.dot(Vec3::NEG_Z)
        };
        // Aile rectangulaire : Clp = −(a + Cx) / 6 pour p b / 2V, en théorie des bandes.
        let p = 0.2;
        let expected = -(lift_slope(w.aspect()) + 0.013) / 6.0
            * (p * 11.0 / 100.0)
            * 0.5
            * 1.225
            * 2500.0
            * w.area()
            * 11.0;
        let got = roll(0.0, p);
        assert!((got / expected - 1.0).abs() < 0.03, "{got} {expected}");
        // Décrochée, l'aile qui descend porte moins : le roulis s'entretient, c'est la vrille.
        let stall = w.foil.stall_angle(&FoilSetting {
            aspect: w.aspect(),
            ..FoilSetting::default()
        });
        assert!(roll(stall + 0.05, p) > 0.0, "{}", roll(stall + 0.05, p));
    }

    #[test]
    fn controls_turn_the_expected_way() {
        let w = wing();
        let right = w.load(&StripAir {
            control: 0.2,
            aileron: true,
            ..flying(0.03)
        });
        assert!(right.torque.dot(Vec3::NEG_Z) > 1000.0, "roulis à droite");
        let tail = Wing {
            root: Vec3::new(0.0, 0.0, 4.5),
            span: 3.4,
            root_chord: 1.0,
            tip_chord: 1.0,
            control_from: 0.0,
            foil: Foil {
                camber_lift: 0.0,
                ..Foil::default()
            },
            ..w
        };
        let up = tail.load(&StripAir {
            control: -0.2,
            ..flying(0.0)
        });
        assert!(up.torque.x > 100.0, "gouverne levée : le nez monte");
        let fin = Wing {
            vertical: true,
            span: 1.5,
            ..tail
        };
        let push = fin.load(&StripAir {
            control: 0.2,
            ..flying(0.0)
        });
        assert!(push.force.x > 50.0 && push.torque.y > 50.0, "{push:?}");
        // Dérapage à droite : la dérive ramène le nez dans le vent.
        let slip = fin.load(&StripAir {
            velocity: Vec3::new(5.0, 0.0, -50.0),
            ..StripAir::default()
        });
        assert!(slip.torque.y < -50.0, "{slip:?}");
    }

    #[test]
    fn dihedral_raises_the_wing_you_slip_towards() {
        let w = Wing {
            dihedral: 0.1,
            ..wing()
        };
        let slip = w.load(&StripAir {
            velocity: Vec3::new(5.0, 0.0, -50.0),
            ..StripAir::default()
        });
        assert!(slip.torque.dot(Vec3::NEG_Z) < -100.0, "{slip:?}");
    }
}
