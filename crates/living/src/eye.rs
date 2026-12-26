//! Œil : ouverture de la pupille selon la lumière, dimensions de la cornée.

/// Rayon du globe (mm).
pub const GLOBE_RADIUS_MM: f32 = 12.0;
/// Rayon de courbure de la face avant de la cornée (mm).
pub const CORNEA_RADIUS_MM: f32 = 7.8;
/// Rayon du bord de la cornée (mm).
pub const LIMBUS_RADIUS_MM: f32 = 5.9;
/// Profondeur de l'iris sous le sommet de la cornée (mm).
pub const IRIS_DEPTH_MM: f32 = 3.1;
/// Indice de réfraction de l'humeur aqueuse et de la cornée.
pub const CORNEA_IOR: f32 = 1.336;

/// Âge moyen des mesures de la formule de Watson et Yellott (ans).
pub const REFERENCE_AGE: f32 = 28.58;
/// Surface du champ éclairé qui compte pour une scène entière (degrés carrés) : un disque de 60°.
pub const SCENE_FIELD_DEG2: f32 = 2827.0;

/// Diamètre de la pupille (mm) d'après Watson et Yellott, « A unified formula for light-adapted
/// pupil size » (2012). `luminance` en cd/m², `field` en degrés carrés, `eyes` : 1 ou 2 yeux
/// éclairés, `age` en années.
#[must_use]
pub fn pupil_diameter_mm(luminance: f32, field: f32, eyes: u8, age: f32) -> f32 {
    let both = if eyes >= 2 { 1.0 } else { 0.1 };
    let flux = (luminance.max(0.0) * field.max(0.0) * both / 846.0).powf(0.41);
    let base = 7.75 - 5.75 * (flux / (flux + 2.0));
    let age = age.clamp(1.0, 100.0);
    // La formule vaut de 20 à 83 ans : en dessous, elle est prolongée.
    (base + (age - REFERENCE_AGE) * (0.02132 - 0.009_562 * base)).clamp(1.5, 9.0)
}

/// Rapproche `current` de `target` (mm) pendant `dt` secondes : la pupille se ferme vite
/// (0,3 s) et s'ouvre lentement (1,5 s).
#[must_use]
pub fn pupil_follow(current: f32, target: f32, dt: f32) -> f32 {
    let time = if target < current { 0.3 } else { 1.5 };
    target + (current - target) * (-dt.max(0.0) / time).exp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_pupille_suit_les_mesures_publiees() {
        for (light, expected) in [(1.0, 6.8), (100.0, 4.4), (1000.0, 3.3)] {
            let got = pupil_diameter_mm(light, 100.0, 2, REFERENCE_AGE);
            assert!(
                (got - expected).abs() <= 0.3,
                "{light} cd/m² : {got} mm au lieu de {expected}"
            );
        }
        let (young, old) = (
            pupil_diameter_mm(1.0, 100.0, 2, 20.0),
            pupil_diameter_mm(1.0, 100.0, 2, 80.0),
        );
        assert!(old < young - 1.0, "à 80 ans : {old}, à 20 ans : {young}");
    }

    #[test]
    fn la_pupille_se_ferme_plus_vite_qu_elle_ne_s_ouvre() {
        let closing = 6.0 - pupil_follow(6.0, 3.0, 0.3);
        let opening = pupil_follow(3.0, 6.0, 0.3) - 3.0;
        assert!(closing > 2.0 * opening, "{closing} et {opening}");
        assert!((pupil_follow(6.0, 3.0, 30.0) - 3.0).abs() < 1e-3);
    }
}
