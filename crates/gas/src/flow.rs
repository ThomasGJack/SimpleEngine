//! Débit d'un gaz par un trou ou un tuyau.

use std::f64::consts::FRAC_PI_4;

/// Part du trou que le jet occupe vraiment (bord vif).
const HOLE: f64 = 0.61;
/// Pertes à l'entrée et à la sortie d'un tuyau.
const ENDS: f64 = 1.5;
/// Rugosité d'un tube courant (m).
const ROUGHNESS: f64 = 1.5e-5;

/// Gaz qui arrive à l'ouverture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Upstream {
    /// Pression (Pa).
    pub pressure: f64,
    /// Densité (kg/m³).
    pub density: f64,
    /// Rapport des chaleurs massiques.
    pub gamma: f64,
    /// Viscosité (Pa.s).
    pub viscosity: f64,
}

/// Écoulement dans une ouverture.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize)]
pub struct Jet {
    /// Débit (kg/s).
    pub mass_flow: f64,
    /// Vitesse à la sortie (m/s).
    pub speed: f64,
    /// Le gaz sort à la vitesse du son : baisser la pression en aval n'y change plus rien.
    pub sonic: bool,
    /// Poussée du jet (N).
    pub thrust: f64,
}

/// Débit entre l'amont et une pression `down` plus basse.
///
/// Trou ou tuyau court : loi de Barré de Saint-Venant, bloquée à la vitesse du son. Tuyau long :
/// écoulement isotherme avec frottement (Darcy, Haaland).
#[must_use]
pub fn gas_flow(up: &Upstream, down: f64, diameter: f64, length: f64) -> Jet {
    if !(up.pressure > down && up.density > 0.0 && diameter > 0.0) {
        return Jet::default();
    }
    let area = FRAC_PI_4 * diameter * diameter;
    let g = up.gamma.clamp(1.02, 1.67);
    let choke = (2.0 / (g + 1.0)).powf(g / (g - 1.0));
    let ratio = (down / up.pressure).max(0.0);
    let (mass_flow, sonic) = if length <= 2.0 * diameter {
        let r = ratio.max(choke);
        let flux = (2.0 * g / (g - 1.0)
            * up.pressure
            * up.density
            * (r.powf(2.0 / g) - r.powf((g + 1.0) / g)).max(0.0))
        .sqrt();
        (HOLE * area * flux, ratio <= choke)
    } else {
        pipe(up, ratio, diameter, length, area)
    };
    // À la sortie, le gaz s'est refroidi en accélérant.
    let r = ratio.max(choke);
    let exit = up.density * r.powf(1.0 / g);
    let sound = (g * up.pressure * r / exit).sqrt();
    let contraction = if length <= 2.0 * diameter { HOLE } else { 1.0 };
    let speed = (mass_flow / (exit * area * contraction)).min(sound);
    let excess = (up.pressure * r - down).max(0.0) * area * contraction;
    Jet {
        mass_flow,
        speed,
        sonic,
        thrust: mass_flow * speed + if sonic { excess } else { 0.0 },
    }
}

fn pipe(up: &Upstream, ratio: f64, diameter: f64, length: f64, area: f64) -> (f64, bool) {
    let mut friction = 0.02;
    let mut out = (0.0, false);
    for _ in 0..4 {
        let loss = ENDS + friction * length / diameter;
        // Rapport de pression où le tuyau est bloqué : le débit y est maximal.
        let mut choke = 1.0 / (1.0 + loss).sqrt();
        for _ in 0..12 {
            choke = 1.0 / (1.0 + loss - 2.0 * choke.ln()).sqrt();
        }
        let r = ratio.max(choke);
        let flux = (up.density * up.pressure * (1.0 - r * r) / (loss - 2.0 * r.ln())).sqrt();
        out = (area * flux, ratio <= choke);
        let reynolds = (flux * diameter / up.viscosity).max(1e-6);
        friction = if reynolds < 2300.0 {
            64.0 / reynolds
        } else {
            let rough = (ROUGHNESS / diameter / 3.7).powf(1.11);
            (-1.8 * (rough + 6.9 / reynolds).log10()).powi(-2)
        };
    }
    out
}

/// Débit (m³/s) échangé dans chaque sens par une ouverture entre deux gaz à la même pression :
/// le plus lourd passe en bas, le plus léger en haut (Brown et Solvason, 1962).
#[must_use]
pub fn exchange(diameter: f64, length: f64, densities: (f64, f64), gravity: f64) -> f64 {
    let (a, b) = densities;
    let mean = f64::midpoint(a, b);
    if mean <= 0.0 {
        return 0.0;
    }
    let area = FRAC_PI_4 * diameter * diameter;
    // Diffusion seule quand les densités sont égales, ou dans un tuyau long et mince.
    let diffusion = 2.0e-5 * area / (length + diameter);
    if length > 5.0 * diameter {
        return diffusion;
    }
    0.2 * area * (gravity * diameter * (a - b).abs() / mean).sqrt() + diffusion
}

/// Rayon (m) et vitesse (m/s) d'un ventilateur qui pousse l'air de dehors comme ce jet.
#[must_use]
pub(crate) fn as_fan(jet: &Jet, outside: f64) -> (f32, f32) {
    let speed = jet.speed.min(300.0);
    let radius = (jet.thrust / (std::f64::consts::PI * outside.max(1e-3) * speed * speed)).sqrt();
    (radius as f32, speed as f32)
}

#[cfg(test)]
mod tests {
    use std::f64::consts::SQRT_2;

    use super::*;

    const AIR: Upstream = Upstream {
        pressure: 7.0e5,
        density: 8.32,
        gamma: 1.4,
        viscosity: 1.8e-5,
    };

    #[test]
    fn a_hole_flows_like_the_handbook() {
        // 6 bars au manomètre, trou de 3 mm : 0,0101 kg/s à coefficient 1 (tables du froid).
        let jet = gas_flow(&AIR, 1.0e5, 0.003, 0.0);
        let ideal = 0.0404 * 7.0e5 * FRAC_PI_4 * 9e-6 / 293.0_f64.sqrt();
        assert!(
            (jet.mass_flow / (HOLE * ideal) - 1.0).abs() < 0.01,
            "{jet:?}"
        );
        assert!(jet.sonic && (jet.speed - 313.0).abs() < 5.0, "{jet:?}");
        // Bloqué : une pression aval plus basse n'augmente pas le débit.
        assert_eq!(gas_flow(&AIR, 0.0, 0.003, 0.0).mass_flow, jet.mass_flow);
        // Petit écart : formule de Bernoulli.
        let soft = gas_flow(&AIR, 6.99e5, 0.003, 0.0).mass_flow;
        let simple = HOLE * FRAC_PI_4 * 9e-6 * SQRT_2 * (8.32_f64 * 1000.0).sqrt();
        assert!((soft / simple - 1.0).abs() < 0.01);
    }

    #[test]
    fn a_long_pipe_brakes_the_gas() {
        let short = gas_flow(&AIR, 1.0e5, 0.01, 0.1).mass_flow;
        let long = gas_flow(&AIR, 1.0e5, 0.01, 50.0);
        assert!(long.mass_flow < short / 5.0 && !long.sonic);
        // Darcy, sur la densité moyenne.
        let f = 0.0245;
        let flux = (8.32 * 7.0e5 * (1.0 - (1.0_f64 / 7.0).powi(2)) / (f * 5000.0)).sqrt();
        let expected = flux * FRAC_PI_4 * 1e-4;
        assert!(
            (long.mass_flow / expected - 1.0).abs() < 0.06,
            "{long:?} {expected}"
        );
    }
}
