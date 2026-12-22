//! Courant dans le corps humain et dans l'eau.
//!
//! Résistance du corps : valeurs médianes de la CEI (main à main, peau sèche). Effet : énergie
//! `I²·t` de Dalziel, reprise par la norme IEEE 80 ; 0,157 A pendant une seconde arrête le cœur
//! d'une personne de 70 kg.

/// Énergie du choc mortelle pour 70 kg (A²·s).
pub const FATAL: f64 = 0.157 * 0.157;
/// Courant (A) au-dessus duquel les muscles se contractent sans pouvoir lâcher.
pub const LET_GO: f64 = 0.010;
/// Courant (A) senti.
pub const FELT: f64 = 0.001;
/// Résistance (Ω) des chaussures et du sol secs.
const SHOES: f64 = 1000.0;
/// Résistance (Ω) d'un corps plongé dans l'eau : la peau ne protège plus.
pub const IMMERSED: f64 = 300.0;
/// Écart (m) entre deux points d'un corps plongé.
const REACH: f64 = 1.5;

/// Résistance médiane du corps (Ω) selon la tension (V).
const BODY: [(f64, f64); 4] = [
    (25.0, 3250.0),
    (100.0, 1875.0),
    (220.0, 1350.0),
    (1000.0, 1050.0),
];

/// Résistance (Ω) d'une personne debout qui touche un conducteur sous `volts`.
#[must_use]
pub fn body_ohms(volts: f64, wet: bool) -> f64 {
    let volts = volts.abs();
    let at = BODY.partition_point(|(v, _)| *v < volts);
    let body = if at == 0 {
        BODY[0].1
    } else if at == BODY.len() {
        BODY[at - 1].1
    } else {
        let ((v0, r0), (v1, r1)) = (BODY[at - 1], BODY[at]);
        r0 + (r1 - r0) * (volts.ln() - v0.ln()) / (v1.ln() - v0.ln())
    };
    if wet {
        // Peau mouillée : elle ne compte plus que pour moitié.
        (body / 2.0).max(IMMERSED)
    } else {
        body + SHOES
    }
}

/// Courant (A) dans un nageur à `distance` mètres d'une source de `amps` dans un liquide de
/// `resistivity` (Ω·m) : la tension y baisse comme l'inverse de la distance.
#[must_use]
pub fn swimmer_amps(resistivity: f64, amps: f64, distance: f64) -> f64 {
    let near = distance.max(0.3);
    let drop = resistivity * amps.abs() / (4.0 * std::f64::consts::PI)
        * (1.0 / near - 1.0 / (near + REACH));
    drop / IMMERSED
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mains_kill_in_seconds_and_a_car_battery_is_harmless() {
        let amps = |v: f64, wet| v / body_ohms(v, wet);
        let mains = amps(230.0, false);
        assert!((0.08..0.12).contains(&mains), "{mains}");
        let seconds = FATAL / (mains * mains);
        assert!((1.0..4.0).contains(&seconds), "{seconds}");
        assert!(amps(12.0, false) < LET_GO);
        assert!(amps(230.0, true) > 2.0 * mains);
    }

    #[test]
    fn water_kills_close_to_the_source_only() {
        let near = swimmer_amps(60.0, 1.0, 0.5);
        let far = swimmer_amps(60.0, 1.0, 10.0);
        assert!(near > LET_GO && far < FELT, "{near} {far}");
    }
}
