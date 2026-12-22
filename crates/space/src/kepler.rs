//! Mouvement à deux corps, exact : une orbite se déplace d'un instant à l'autre par une formule,
//! sans pas de temps ni dérive.

use std::f64::consts::TAU;

use glam::DVec3;
use serde::{Deserialize, Serialize};

/// Constante de gravitation (m³/(kg·s²), CODATA 2018).
pub const G: f64 = 6.674_30e-11;

/// Position (m) et vitesse (m/s) autour d'un astre.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    /// Position depuis le centre de l'astre.
    pub position: DVec3,
    /// Vitesse, dans des axes qui ne tournent pas.
    pub velocity: DVec3,
}

/// Orbite décrite par ses éléments. Angles en degrés, plan de référence XZ, Y vers le haut.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Orbit {
    /// Demi-grand axe (m) ; négatif pour une trajectoire qui ne revient pas.
    pub semi_major_axis: f64,
    /// Excentricité : 0 = cercle, 1 et plus = ne revient pas.
    pub eccentricity: f64,
    /// Inclinaison sur le plan XZ.
    pub inclination: f64,
    /// Longitude du nœud ascendant.
    pub ascending_node: f64,
    /// Angle du nœud ascendant au point le plus bas.
    pub periapsis: f64,
    /// Anomalie moyenne à l'instant zéro.
    pub mean_anomaly: f64,
}

impl Default for Orbit {
    fn default() -> Self {
        Self {
            semi_major_axis: 1.0,
            eccentricity: 0.0,
            inclination: 0.0,
            ascending_node: 0.0,
            periapsis: 0.0,
            mean_anomaly: 0.0,
        }
    }
}

/// Durée (s) d'un tour : `T = 2π √(a³ / µ)`.
#[must_use]
pub fn period(mu: f64, semi_major_axis: f64) -> f64 {
    TAU * (semi_major_axis.powi(3) / mu).sqrt()
}

/// Fonctions de Stumpff `c2` et `c3`.
fn stumpff(psi: f64) -> (f64, f64) {
    if psi.abs() < 0.1 {
        // Série : les formules directes perdent leurs chiffres près de zéro.
        let (mut c2, mut c3) = (0.0, 0.0);
        let (mut t2, mut t3) = (0.5, 1.0 / 6.0);
        for k in 1..12 {
            c2 += t2;
            c3 += t3;
            let k = f64::from(k);
            t2 *= -psi / ((2.0 * k + 1.0) * (2.0 * k + 2.0));
            t3 *= -psi / ((2.0 * k + 2.0) * (2.0 * k + 3.0));
        }
        (c2, c3)
    } else if psi > 0.0 {
        let s = psi.sqrt();
        ((1.0 - s.cos()) / psi, (s - s.sin()) / (psi * s))
    } else {
        let s = (-psi).sqrt();
        ((s.cosh() - 1.0) / -psi, (s.sinh() - s) / (-psi * s))
    }
}

/// Avance un corps de `dt` secondes autour d'un astre de paramètre `mu` (m³/s²), par la formule
/// de Kepler en variables universelles : même calcul pour un cercle, une ellipse ou une fuite.
#[must_use]
pub fn propagate(mu: f64, from: Motion, dt: f64) -> Motion {
    let (r0, v0) = (from.position, from.velocity);
    let r = r0.length();
    if r <= 0.0 || dt == 0.0 || mu <= 0.0 {
        return Motion {
            position: r0 + v0 * dt,
            velocity: v0,
        };
    }
    let root = mu.sqrt();
    let radial = r0.dot(v0) / root;
    let alpha = 2.0 / r - v0.length_squared() / mu;
    // Une ellipse se referme : seul le reste du dernier tour compte.
    let dt = if alpha > 0.0 {
        dt % period(mu, 1.0 / alpha)
    } else {
        dt
    };
    let mut chi = if alpha > 0.0 {
        root * dt * alpha
    } else {
        root * dt / r
    };
    // Laguerre (n = 5) : converge depuis n'importe quel départ, y compris près de la parabole.
    for _ in 0..50 {
        let square = chi * chi;
        let (c2, c3) = stumpff(alpha * square);
        let f = radial * square * c2 + (1.0 - alpha * r) * square * chi * c3 + r * chi - root * dt;
        let slope = square * c2
            + radial * chi * (1.0 - alpha * square * c3)
            + r * (1.0 - alpha * square * c2);
        let bend = radial * (1.0 - alpha * square * c2)
            + (1.0 - alpha * r) * chi * (1.0 - alpha * square * c3);
        let under = (16.0 * slope * slope - 20.0 * f * bend).abs().sqrt();
        let step = 5.0 * f / (slope + under.copysign(slope));
        chi -= step;
        if step.abs() <= 1e-14 * chi.abs().max(1e-3) {
            break;
        }
    }
    let square = chi * chi;
    let (c2, c3) = stumpff(alpha * square);
    let f = 1.0 - square * c2 / r;
    let g = dt - square * chi * c3 / root;
    let position = r0 * f + v0 * g;
    let now = position.length();
    let df = root / (now * r) * chi * (alpha * square * c3 - 1.0);
    let dg = 1.0 - square * c2 / now;
    Motion {
        position,
        velocity: r0 * df + v0 * dg,
    }
}

/// Repère XZ avec Y vers le haut ↔ repère des formules, où l'orbite se lit en (x, y).
fn turned(x: f64, y: f64, orbit: &Orbit) -> DVec3 {
    let (sin_node, cos_node) = orbit.ascending_node.to_radians().sin_cos();
    let (sin_tilt, cos_tilt) = orbit.inclination.to_radians().sin_cos();
    let (sin_low, cos_low) = orbit.periapsis.to_radians().sin_cos();
    let (px, py) = (cos_low * x - sin_low * y, sin_low * x + cos_low * y);
    let (qy, up) = (cos_tilt * py, sin_tilt * py);
    let (ex, ey) = (cos_node * px - sin_node * qy, sin_node * px + cos_node * qy);
    // Le nord (Y) garde le sens de rotation direct : l'est va de X vers −Z.
    DVec3::new(ex, up, -ey)
}

impl Orbit {
    /// Cercle à `radius` mètres du centre.
    #[must_use]
    pub fn circular(radius: f64, inclination: f64) -> Self {
        Self {
            semi_major_axis: radius,
            inclination,
            ..Self::default()
        }
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Ce qui ne va pas et ce qui est attendu.
    pub fn validate(&self) -> Result<(), String> {
        let (a, e) = (self.semi_major_axis, self.eccentricity);
        let angles = [
            self.inclination,
            self.ascending_node,
            self.periapsis,
            self.mean_anomaly,
        ];
        if !(a.is_finite() && a != 0.0 && e.is_finite() && e >= 0.0)
            || angles.iter().any(|x| !x.is_finite())
        {
            return Err(format!(
                "orbite invalide : demi-grand axe {a} m, excentricité {e} (attendu : nombres finis, axe non nul, excentricité ≥ 0)"
            ));
        }
        if (e < 1.0) != (a > 0.0) || e == 1.0 {
            return Err(format!(
                "orbite impossible : une excentricité {e} demande un demi-grand axe {} (reçu {a})",
                if e < 1.0 {
                    "positif"
                } else {
                    "négatif (et pas exactement 1)"
                }
            ));
        }
        Ok(())
    }

    /// Mouvement à l'instant `time` (s) autour d'un astre de paramètre `mu`.
    #[must_use]
    pub fn at(&self, mu: f64, time: f64) -> Motion {
        let (a, e) = (self.semi_major_axis, self.eccentricity);
        let p = a * (1.0 - e * e);
        // Départ au point le plus bas, connu par formule ; Kepler fait le reste.
        let low = a * (1.0 - e);
        let speed = (mu * p).sqrt() / low;
        let start = Motion {
            position: turned(low, 0.0, self),
            velocity: turned(0.0, speed, self),
        };
        let rate = (mu / a.abs().powi(3)).sqrt();
        propagate(mu, start, time + self.mean_anomaly.to_radians() / rate)
    }

    /// Orbite que suit un corps, son anomalie moyenne comptée à l'instant `time` (s).
    #[must_use]
    pub fn of(mu: f64, motion: &Motion, time: f64) -> Self {
        // Repère des formules : x, est → −Z, nord → Y.
        let plane = |v: DVec3| DVec3::new(v.x, -v.z, v.y);
        let (r, v) = (plane(motion.position), plane(motion.velocity));
        let distance = r.length().max(f64::MIN_POSITIVE);
        let spin = r.cross(v);
        let lean = v.cross(spin) / mu - r / distance;
        let e = lean.length();
        let a = 1.0 / (2.0 / distance - v.length_squared() / mu);
        let node = DVec3::Z.cross(spin);
        let flat = node.length() <= 1e-11 * spin.length();
        let round = e < 1e-9;
        let node = if flat { DVec3::X } else { node.normalize() };
        let up = spin.normalize_or(DVec3::Z);
        let across = up.cross(node);
        let angle = |d: DVec3| d.dot(across).atan2(d.dot(node));
        let low = if round { 0.0 } else { angle(lean) };
        let truth = angle(r) - low;
        let mean = if e < 1.0 {
            let (sin, cos) = truth.sin_cos();
            let anomaly = ((1.0 - e * e).sqrt() * sin).atan2(e + cos);
            anomaly - e * anomaly.sin()
        } else {
            let half = ((e - 1.0) / (e + 1.0)).sqrt() * (truth / 2.0).tan();
            let anomaly = 2.0 * half.clamp(-1.0 + 1e-15, 1.0 - 1e-15).atanh();
            e * anomaly.sinh() - anomaly
        };
        let rate = (mu / a.abs().powi(3)).sqrt();
        let mean = mean - rate * time;
        let mean = if e < 1.0 { mean.rem_euclid(TAU) } else { mean };
        Self {
            semi_major_axis: a,
            eccentricity: e,
            inclination: up.z.clamp(-1.0, 1.0).acos().to_degrees(),
            ascending_node: node.y.atan2(node.x).to_degrees().rem_euclid(360.0),
            periapsis: low.to_degrees().rem_euclid(360.0),
            mean_anomaly: mean.to_degrees(),
        }
    }

    /// Distance au centre (m) au point le plus bas.
    #[must_use]
    pub fn lowest(&self) -> f64 {
        self.semi_major_axis * (1.0 - self.eccentricity)
    }

    /// Distance au centre (m) au point le plus haut ; `None` si le corps ne revient pas.
    #[must_use]
    pub fn highest(&self) -> Option<f64> {
        (self.eccentricity < 1.0).then_some(self.semi_major_axis * (1.0 + self.eccentricity))
    }

    /// Durée d'un tour (s) ; `None` si le corps ne revient pas.
    #[must_use]
    pub fn period(&self, mu: f64) -> Option<f64> {
        (self.eccentricity < 1.0).then(|| period(mu, self.semi_major_axis))
    }
}

/// Vitesse (m/s) sur un cercle à `radius` mètres du centre : `√(µ / r)`.
#[must_use]
pub fn circular_speed(mu: f64, radius: f64) -> f64 {
    (mu / radius).sqrt()
}

/// Vitesse (m/s) qu'il faut pour ne plus revenir, à `radius` mètres du centre : `√(2µ / r)`.
#[must_use]
pub fn escape_speed(mu: f64, radius: f64) -> f64 {
    (2.0 * mu / radius).sqrt()
}

/// Vitesse de départ (m/s) qui mène de `from` à `to` en `duration` secondes autour d'un astre
/// (problème de Lambert, moins d'un tour). `around` : axe de rotation voulu, qui choisit entre
/// le chemin court et le chemin long. `None` si aucune trajectoire n'est trouvée.
#[must_use]
pub fn lambert(mu: f64, from: DVec3, to: DVec3, duration: f64, around: DVec3) -> Option<DVec3> {
    let (r1, r2) = (from.length(), to.length());
    if duration <= 0.0 || r1 <= 0.0 || r2 <= 0.0 {
        return None;
    }
    let cos = (from.dot(to) / (r1 * r2)).clamp(-1.0, 1.0);
    let short = from.cross(to).dot(around) >= 0.0;
    let a = (r1 * r2 * (1.0 + cos)).sqrt() * if short { 1.0 } else { -1.0 };
    if a.abs() < 1e-6 * r1 {
        // Pile à l'opposé : le plan n'est pas défini.
        return None;
    }
    // Durée croissante avec ψ : recherche par moitiés, sans départ à deviner.
    let (mut low, mut high) = (-4.0 * TAU * TAU, TAU * TAU);
    let mut found = None;
    for _ in 0..200 {
        let psi = (low + high) / 2.0;
        let (c2, c3) = stumpff(psi);
        let y = r1 + r2 + a * (psi * c3 - 1.0) / c2.sqrt();
        if y < 0.0 {
            low = psi;
            continue;
        }
        let chi = (y / c2).sqrt();
        let time = (chi.powi(3) * c3 + a * y.sqrt()) / mu.sqrt();
        found = Some((y, time));
        if (time - duration).abs() < 1e-9 * duration {
            break;
        }
        if time < duration {
            low = psi;
        } else {
            high = psi;
        }
    }
    let (y, time) = found?;
    ((time / duration - 1.0).abs() < 1e-4)
        .then(|| (to - from * (1.0 - y / r1)) / (a * (y / mu).sqrt()))
}
