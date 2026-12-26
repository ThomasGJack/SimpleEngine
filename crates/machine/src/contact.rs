//! Où deux pièces se touchent : dents qui s'engrènent, écart à corriger, calage des dents.

use glam::DVec3;
use se_ecs::PartKind;

/// Pièce posée dans la scène.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Centre (monde, m).
    pub at: DVec3,
    /// Axe de rotation (Z de la pièce).
    pub axis: DVec3,
    /// Axe X de la pièce : sa première dent, ou le sens où elle coulisse.
    pub along: DVec3,
}

impl Place {
    /// Angle (rad) de `p` autour de l'axe, depuis X.
    #[must_use]
    pub fn bearing(&self, p: DVec3) -> f64 {
        let d = p - self.at;
        d.dot(self.axis.cross(self.along)).atan2(d.dot(self.along))
    }
}

/// Deux dentures en prise, ou presque.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Contact {
    /// Vitesse de la seconde pour une unité de vitesse de la première.
    pub ratio: f64,
    /// Écart à combler (m) : positif, elles sont trop loin ; négatif, elles s'enfoncent.
    pub gap: f64,
    /// Sens (monde) où déplacer la seconde pour réduire l'écart.
    pub way: DVec3,
    /// Modules différents : ces dents ne vont pas ensemble.
    pub mismatch: bool,
    /// Angle (rad) ou place (m) de la seconde quand la première est à zéro.
    pub start: f64,
}

/// Jeu toléré (m) entre deux dentures de module `module`.
#[must_use]
pub fn slack(module: f64) -> f64 {
    0.35 * module
}

fn module_of(part: &PartKind) -> Option<f64> {
    match part {
        PartKind::Gear { module, .. }
        | PartKind::Worm { module, .. }
        | PartKind::Rack { module, .. } => Some(f64::from(*module)),
        _ => None,
    }
}

/// `true` : cette pièce a des dents qui peuvent en rencontrer d'autres.
#[must_use]
pub fn is_toothed(part: &PartKind) -> bool {
    module_of(part).is_some()
}

/// Cherche si `a` et `b` s'engrènent. `None` : elles ne sont pas faites l'une pour l'autre là où
/// elles sont.
#[must_use]
pub fn touch(a: (&PartKind, &Place), b: (&PartKind, &Place)) -> Option<Contact> {
    let (ma, mb) = (module_of(a.0)?, module_of(b.0)?);
    let mismatch = (ma - mb).abs() > 0.02 * ma.max(mb);
    let found = match (a.0, b.0) {
        (PartKind::Gear { .. }, PartKind::Gear { .. }) => gears(a, b),
        (PartKind::Gear { .. }, PartKind::Rack { .. }) => rack(a, b),
        (PartKind::Worm { .. }, PartKind::Gear { .. }) => worm(a, b),
        (PartKind::Rack { .. } | PartKind::Gear { .. }, _) => {
            let c = touch(b, a)
                .filter(|_| matches!(b.0, PartKind::Gear { .. } | PartKind::Worm { .. }))?;
            let ratio = 1.0 / c.ratio;
            return Some(Contact {
                ratio,
                way: -c.way,
                start: -c.start * ratio,
                ..c
            });
        }
        _ => None,
    }?;
    Some(Contact { mismatch, ..found })
}

type Placed<'a> = (&'a PartKind, &'a Place);

fn gears(a: Placed<'_>, b: Placed<'_>) -> Option<Contact> {
    let (
        PartKind::Gear {
            teeth: za,
            width: wa,
            bevel: ba,
            ring: ia,
            module,
        },
        PartKind::Gear {
            teeth: zb,
            width: wb,
            bevel: bb,
            ring: ib,
            ..
        },
    ) = (a.0, b.0)
    else {
        return None;
    };
    let (ra, rb) = (f64::from(a.0.pitch_radius()), f64::from(b.0.pitch_radius()));
    let size = f64::from(*za) / f64::from(*zb);
    let between = b.1.at - a.1.at;
    let dot = a.1.axis.dot(b.1.axis);
    if *ba == 0.0 && *bb == 0.0 {
        let aside = between.dot(a.1.axis);
        if dot.abs() < 0.9995 || aside.abs() > 0.5 * f64::from(wa + wb) || (*ia && *ib) {
            return None;
        }
        let flat = between - a.1.axis * aside;
        let far = flat.length();
        let inner = *ia || *ib;
        let want = if inner { (ra - rb).abs() } else { ra + rb };
        // Deux roues sur le même axe ne se touchent pas : l'une est devant l'autre.
        if inner && (if *ia { rb >= ra } else { ra >= rb }) {
            return None;
        }
        let gap = if inner { want - far } else { far - want };
        if gap.abs() > 3.0 * f64::from(*module) || (!inner && far < 0.5 * want) {
            return None;
        }
        let out = flat.normalize_or(a.1.along);
        // Point de contact : du côté de l'autre roue, ou au-delà d'elle dans une couronne.
        let toward = if *ib { -out } else { out };
        let point = a.1.at + toward * ra;
        let turn = if inner { 1.0 } else { -1.0 } * dot.signum();
        return Some(Contact {
            ratio: turn * size,
            gap,
            way: if inner { out } else { -out },
            mismatch: false,
            start: phase(
                (f64::from(*za), a.1.bearing(point)),
                (f64::from(*zb), b.1.bearing(point)),
                turn,
            ),
        });
    }
    if *ba == 0.0 || *bb == 0.0 {
        return None;
    }
    // Deux roues coniques roulent l'une sur l'autre si leurs cônes ont la même pointe.
    let apex =
        |p: &Place, r: f64, half: f32| p.at + p.axis * (r / f64::from(half).to_radians().tan());
    let (pa, pb) = (apex(a.1, ra, *ba), apex(b.1, rb, *bb));
    let gap = pa - pb;
    let open = f64::from(ba + bb).to_radians();
    if gap.length() > 3.0 * f64::from(*module) || (dot.clamp(-1.0, 1.0).acos() - open).abs() > 0.03
    {
        return None;
    }
    let side = (b.1.axis - a.1.axis * dot).normalize_or_zero();
    // Les deux cercles se touchent du côté où les cônes se rejoignent.
    let point = a.1.at - side * ra;
    let speed = |p: &Place| p.axis.cross(point - p.at);
    let turn = speed(a.1).dot(speed(b.1)).signum();
    Some(Contact {
        ratio: turn * size,
        gap: gap.length(),
        way: gap.normalize_or_zero(),
        mismatch: false,
        start: phase(
            (f64::from(*za), a.1.bearing(point)),
            (f64::from(*zb), b.1.bearing(point)),
            turn,
        ),
    })
}

/// Cale la seconde denture : une dent de l'une en face d'un creux de l'autre.
fn phase(a: (f64, f64), b: (f64, f64), turn: f64) -> f64 {
    b.1 + (std::f64::consts::PI - turn * a.0 * a.1) / b.0
}

fn rack(a: Placed<'_>, b: Placed<'_>) -> Option<Contact> {
    let PartKind::Rack { teeth, module } = b.0 else {
        return None;
    };
    let module = f64::from(*module);
    let (gear, bar) = (a.1, b.1);
    let r = f64::from(a.0.pitch_radius());
    // Les dents de la barre regardent son axe Y.
    let up = bar.axis.cross(bar.along);
    let from = gear.at - bar.at;
    let along = from.dot(bar.along);
    let half = 0.5 * std::f64::consts::PI * module * f64::from(*teeth);
    if gear.axis.dot(bar.axis).abs() < 0.9995 || along.abs() > half {
        return None;
    }
    let gap = from.dot(up) - r;
    if gap.abs() > 3.0 * module {
        return None;
    }
    let point = gear.at - up * r;
    let turn = gear.axis.cross(-up).dot(bar.along).signum();
    let z = 2.0 * r / module;
    Some(Contact {
        ratio: turn * r,
        gap,
        way: up,
        mismatch: false,
        start: phase((z, gear.bearing(point)), (2.0 / module, along), turn),
    })
}

fn worm(a: Placed<'_>, b: Placed<'_>) -> Option<Contact> {
    let PartKind::Worm { starts, module, .. } = a.0 else {
        return None;
    };
    let PartKind::Gear { teeth, .. } = b.0 else {
        return None;
    };
    let (screw, gear) = (a.1, b.1);
    let module = f64::from(*module);
    let r = f64::from(b.0.pitch_radius());
    if screw.axis.dot(gear.axis).abs() > 0.03 {
        return None;
    }
    let from = screw.at - gear.at;
    let along = from.dot(screw.axis);
    let aside = from.dot(gear.axis);
    if along.abs() > 0.5 * r + 3.0 * module || aside.abs() > 3.0 * module {
        return None;
    }
    let out = from - screw.axis * along - gear.axis * aside;
    let gap = out.length() - (f64::from(a.0.pitch_radius()) + r);
    if gap.abs() > 3.0 * module {
        return None;
    }
    // Filet à droite : en tournant dans le sens positif, la vis tire la denture vers son axe.
    let out = out.normalize_or_zero();
    let turn = gear.axis.cross(out).dot(screw.axis).signum();
    let z = f64::from(*teeth);
    // Le filet passe en face du creux : son avance par radian vaut celle de la denture.
    let thread = -turn * f64::from(*starts) * screw.bearing(gear.at);
    let point = gear.bearing(gear.at + out * r);
    Some(Contact {
        ratio: turn * f64::from(*starts) / z,
        gap,
        way: out,
        mismatch: false,
        start: point + (std::f64::consts::PI + thread - turn * 2.0 * along / module) / z,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn gear(teeth: u32, ring: bool) -> PartKind {
        PartKind::Gear {
            teeth,
            module: 0.01,
            width: 0.04,
            bevel: 0.0,
            ring,
        }
    }

    fn at(x: f64) -> Place {
        Place {
            at: DVec3::X * x,
            axis: DVec3::Z,
            along: DVec3::X,
        }
    }

    #[test]
    fn wheels_turn_against_each_other_and_with_their_ring() {
        let c = touch((&gear(12, false), &at(0.0)), (&gear(36, false), &at(0.24))).unwrap();
        assert!((c.ratio + 1.0 / 3.0).abs() < 1e-12 && c.gap.abs() < 1e-7);
        let c = touch((&gear(12, false), &at(0.12)), (&gear(36, true), &at(0.0))).unwrap();
        assert!((c.ratio - 1.0 / 3.0).abs() < 1e-12 && c.gap.abs() < 1e-7);
        let c = touch((&gear(36, true), &at(0.0)), (&gear(12, false), &at(0.12))).unwrap();
        assert!((c.ratio - 3.0).abs() < 1e-12 && c.gap.abs() < 1e-7);
        // Un peu loin : l'écart se lit, et le sens pour le combler.
        let c = touch((&gear(12, false), &at(0.0)), (&gear(36, false), &at(0.25))).unwrap();
        assert!((c.gap - 0.01).abs() < 1e-7 && c.way.x < -0.99);
        assert!(touch((&gear(12, false), &at(0.0)), (&gear(36, false), &at(0.4))).is_none());
    }

    /// Au point de contact, une dent de l'une fait face à un creux de l'autre, à tout moment.
    #[test]
    fn teeth_fall_into_gaps() {
        let (a, b) = ((gear(12, false), at(0.0)), (gear(31, false), at(0.215)));
        let c = touch((&a.0, &a.1), (&b.0, &b.1)).unwrap();
        for i in 0..50 {
            let turn = f64::from(i) * 0.137;
            // Le point de contact est à l'angle 0 de la première, à π de la seconde.
            let own = (12.0 * (0.0 - turn)).cos();
            let other = (31.0 * (std::f64::consts::PI - c.start - c.ratio * turn)).cos();
            assert!((own + other).abs() < 1e-6, "{own} {other}");
        }
    }

    #[test]
    fn bevels_and_racks_transmit() {
        let cone = |teeth| PartKind::Gear {
            teeth,
            module: 0.01,
            width: 0.03,
            bevel: 45.0,
            ring: false,
        };
        // Pointes communes à l'origine.
        let a = Place {
            at: DVec3::Z * -0.1,
            axis: DVec3::Z,
            along: DVec3::X,
        };
        let b = Place {
            at: DVec3::X * -0.1,
            axis: DVec3::X,
            along: DVec3::Y,
        };
        let c = touch((&cone(20), &a), (&cone(20), &b)).unwrap();
        assert!((c.ratio.abs() - 1.0).abs() < 1e-9 && c.gap < 1e-6);
        let bar = PartKind::Rack {
            teeth: 40,
            module: 0.01,
        };
        let low = Place {
            at: DVec3::Y * -0.06,
            ..at(0.0)
        };
        let c = touch((&gear(12, false), &at(0.0)), (&bar, &low)).unwrap();
        // Dessous, une roue qui tourne dans le sens direct pousse vers +X.
        assert!((c.ratio - 0.06).abs() < 1e-7, "{c:?}");
    }
}
