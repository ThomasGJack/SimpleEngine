//! Lois et mesures des pièces : rendements, résistances, puissance de l'eau et du vent.
//!
//! Ce qui vient d'une source publiée est cité ; le reste est une valeur usuelle, notée telle
//! quelle dans `docs/decisions.md`.

use std::f64::consts::PI;

/// Pesanteur (m/s²).
pub const G: f64 = 9.81;
/// Masse d'un mètre cube d'eau et d'air (kg).
pub const WATER: f64 = 1000.0;
/// Air au niveau de la mer (kg/m³).
pub const AIR: f64 = 1.225;
/// Frottement de deux dents d'acier graissées. La NASA calcule 0,029 dans l'huile d'un carter
/// (Anderson et Loewenthal, 1981) ; une machine ouverte, graissée au pinceau, fait moins bien.
pub const TEETH_FRICTION: f64 = 0.06;
/// Vis d'acier sur roue de bronze, graissée.
pub const WORM_FRICTION: f64 = 0.06;
/// Vis d'acier dans son écrou, graissée.
pub const SCREW_FRICTION: f64 = 0.12;
/// Rendement d'une chaîne propre.
pub const CHAIN: f64 = 0.98;
/// Rendement d'une courroie qui ne patine pas.
pub const BELT: f64 = 0.96;
/// Frottement d'une courroie de caoutchouc sur une poulie d'acier.
pub const BELT_FRICTION: f64 = 0.5;
/// Traction qu'une courroie supporte, par mètre de largeur (N/m) : courroie plate de 5 mm.
pub const BELT_PULL: f64 = 20_000.0;
/// Angle de pression des dents (rad).
pub const PRESSURE: f64 = 20.0 * PI / 180.0;
/// Rendement d'une roue à eau par-dessus (Müller et Kauppert, 2004 : 85 %).
pub const OVERSHOT: f64 = 0.85;
/// Puissance volumique perdue dans une pompe à engrenages : rendement mécanique.
pub const PUMP: f64 = 0.92;
/// Rendement d'un joint de vérin.
pub const SEAL: f64 = 0.985;
/// Viscosité à 40 °C de l'huile ISO VG 46 (mm²/s), et sa baisse par degré : 6,8 à 100 °C.
pub const OIL: (f64, f64) = (46.0, 0.0319);
/// Densité et chaleur massique de l'huile (kg/m³, J/kg/K).
pub const OIL_BODY: (f64, f64) = (870.0, 1900.0);

/// Part de l'effort transmise par une paire de dents droites (`inner` : l'une est une couronne).
///
/// Perte = frottement × π (1/z₁ ± 1/z₂) (1 − ε + ε₁² + ε₂²), où ε est le nombre de dents en prise
/// (Ohlendorf, 1958).
#[must_use]
pub fn mesh(a: u32, b: u32, inner: bool) -> f64 {
    let (a, b) = (f64::from(a.min(b).max(3)), f64::from(a.max(b).max(3)));
    let (sin, cos) = PRESSURE.sin_cos();
    // Part de la ligne de contact au-delà du point primitif, comptée en pas.
    let beyond = |z: f64, outward: f64| {
        let (r, tip) = (0.5 * z, 0.5 * z + outward);
        let base = r * cos;
        ((tip * tip - base * base).max(0.0).sqrt() - r * sin).abs() / (PI * cos)
    };
    let first = beyond(a, 1.0);
    let second = beyond(b, if inner { -1.0 } else { 1.0 }).min(1.2);
    let sum = first + second;
    let slide = PI
        * (1.0 / a + if inner { -1.0 } else { 1.0 } / b).max(0.0)
        * (1.0 - sum + first * first + second * second).max(0.25);
    (1.0 - TEETH_FRICTION * slide).clamp(0.5, 0.9999)
}

/// Vis sans fin ou vis à filet, d'angle d'hélice `lead` : part transmise quand la vis mène, puis
/// quand elle est menée (négative : elle se bloque d'elle-même).
#[must_use]
pub fn thread(lead: f64, friction: f64) -> [f64; 2] {
    let phi = friction.atan();
    let lead = lead.clamp(1e-3, 1.4);
    [
        lead.tan() / (lead + phi).tan(),
        (lead - phi).tan() / lead.tan(),
    ]
}

/// Effort tangentiel (N) qui casse une dent, formule de Lewis : limite × largeur × module × forme.
#[must_use]
pub fn tooth(yields: f64, width: f64, module: f64, teeth: u32) -> f64 {
    // Facteur de forme des dents à 20° : 0,245 à douze dents, 0,32 à vingt, 0,48 pour une barre.
    let shape = 0.484 - 2.87 / f64::from(teeth.max(10));
    yields * width * module * shape
}

/// Couple (N·m) qui tord un arbre plein de rayon `r` pour de bon.
#[must_use]
pub fn shaft(yields: f64, r: f64) -> f64 {
    0.577 * yields * 0.5 * PI * r.powi(3)
}

/// Différence de tension (N) qu'une courroie passe avant de patiner : elle est posée à la moitié de
/// ce qu'elle supporte, et `wrap` est son plus petit enroulement (rad).
#[must_use]
pub fn belt(width: f64, wrap: f64, friction: f64) -> f64 {
    let e = (friction * wrap).exp();
    // La somme des deux brins reste celle de la pose.
    BELT_PULL * width * (e - 1.0) / (e + 1.0)
}

/// Traction (N) au treuil pour `load` newtons sur `lines` brins et `sheaves` réas : la règle du
/// guide de levage de Nouvelle-Galles du Sud. Rend la part portée et la part des pertes.
#[must_use]
pub fn tackle(load: f64, lines: u32, sheaves: u32, loss: f64) -> [f64; 2] {
    let line = load / f64::from(lines.max(1));
    [line, line * f64::from(sheaves) * loss]
}

/// La même, calculée réa par réa : chacun garde `loss` de la tension qui le traverse. Donnée pour
/// comparer : la règle du guide est plus prudente.
#[must_use]
pub fn tackle_exact(load: f64, lines: u32, sheaves: u32, loss: f64) -> f64 {
    let first = sheaves.saturating_sub(lines.saturating_sub(1));
    let sum: f64 = (0..lines.max(1))
        .map(|i| (1.0 + loss).powi(-((first + i) as i32)))
        .sum();
    load / sum
}

/// Force d'un vérin (N) : pression (Pa) × surface, à la sortie ou à la rentrée.
#[must_use]
pub fn piston(bore: f64, rod: f64, out: bool) -> f64 {
    let hole = if out { 0.0 } else { rod };
    0.25 * PI * (bore * bore - hole * hole).max(1e-9)
}

/// Viscosité de l'huile (mm²/s) à `celsius`.
#[must_use]
pub fn viscosity(celsius: f64) -> f64 {
    OIL.0 * (-OIL.1 * (celsius - 40.0)).exp()
}

/// Résistance limite, masse volumique et souplesse d'une matière.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stuff {
    /// Masse volumique (kg/m³).
    pub density: f64,
    /// Limite d'élasticité (Pa).
    pub yields: f64,
}

/// Acier de construction ordinaire (S355).
pub const STEEL: Stuff = Stuff {
    density: 7850.0,
    yields: 355e6,
};
/// Chêne, fil dans le sens de l'effort.
pub const OAK: Stuff = Stuff {
    density: 700.0,
    yields: 40e6,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn teeth_lose_what_was_measured() {
        // NASA : 48 et 80 dents, 99,3 % paliers et ventilation compris, frottement de 0,029.
        let ours = 1.0 - (1.0 - mesh(48, 80, false)) * 0.029 / TEETH_FRICTION;
        assert!((0.993..0.9995).contains(&ours), "{ours}");
        assert!(mesh(12, 36, false) < mesh(36, 60, false));
        assert!(mesh(20, 60, true) > mesh(20, 60, false));
    }

    #[test]
    fn a_shallow_worm_cannot_be_driven_back() {
        let [front, back] = thread(0.05, WORM_FRICTION);
        assert!(front > 0.4 && front < 0.5 && back < 0.0);
        let [front, back] = thread(0.4, WORM_FRICTION);
        assert!(front > 0.8 && back > 0.8);
    }

    #[test]
    fn the_guide_example_pulls_two_tons_seven() {
        let [line, loss] = tackle(10.0, 5, 7, 0.05);
        assert!((line + loss - 2.7).abs() < 1e-9);
        assert!((2.5..2.6).contains(&tackle_exact(10.0, 5, 7, 0.05)));
    }
}
