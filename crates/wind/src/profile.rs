//! Vent selon la hauteur : loi logarithmique de la couche limite.

use glam::Vec2;

/// Hauteur de référence des mesures (m).
const REFERENCE: f32 = 10.0;
/// Au-dessus, le vent ne change plus (m).
const TOP: f32 = 300.0;
/// Constante de von Kármán.
const KARMAN: f32 = 0.41;

/// Rugosité utilisable.
pub(crate) fn clean_roughness(z0: f32) -> f32 {
    if z0.is_finite() {
        z0.clamp(1e-4, 3.0)
    } else {
        0.05
    }
}

/// Vent à `height` m du sol, rapporté au vent à 10 m.
#[must_use]
pub fn height_factor(height: f32, z0: f32) -> f32 {
    let z0 = clean_roughness(z0);
    let h = height.clamp(0.0, TOP);
    ((h + z0) / z0).ln() / ((REFERENCE + z0) / z0).ln()
}

/// Vent en altitude pour 1 m/s dans la direction `along` à 10 m du sol, et sa part à cette
/// hauteur : au-dessus de 1 000 m, c'est exactement le vent qui pousse les nuages.
pub(crate) fn aloft(height: f32, along: Vec2) -> Option<(Vec2, f32)> {
    if height <= TOP {
        return None;
    }
    let t = ((height - TOP) / (1000.0 - TOP)).min(1.0);
    Some((
        Vec2::from(se_ecs::wind_aloft(along.to_array(), height)),
        t * t * (3.0 - 2.0 * t),
    ))
}

/// Souffle d'une averse à `height` m du sol, rapporté à celui à 10 m : cet air froid et lourd
/// reste près du sol, le plus rapide vers 50 m, absent au-dessus de 1 500 m.
#[must_use]
pub(crate) fn outflow_factor(height: f32, z0: f32) -> f32 {
    height_factor(height.min(50.0), z0) * (1.0 - ((height - 500.0) / 1000.0).clamp(0.0, 1.0))
}

/// Écart type des rafales, rapporté au vent à 10 m (intensité de turbulence, Eurocode 1).
#[must_use]
pub fn gust_factor(z0: f32) -> f32 {
    1.0 / (REFERENCE / clean_roughness(z0)).ln()
}

/// Mélange de l'air par la turbulence, divisé par la vitesse (m) : `K / U` à cette hauteur.
pub(crate) fn mixing_length(height: f32, z0: f32) -> f32 {
    let h = height.max(0.1);
    KARMAN * KARMAN * h / ((h + z0) / z0).ln()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wind_grows_with_height() {
        assert_eq!(height_factor(10.0, 0.05), 1.0);
        assert_eq!(height_factor(0.0, 0.05), 0.0);
        assert!((height_factor(2.0, 0.05) - 0.70).abs() < 0.01);
        assert!(height_factor(100.0, 0.05) > 1.4);
        assert_eq!(height_factor(900.0, 0.05), height_factor(300.0, 0.05));
        // Prairie : 19 % ; ville : bien plus.
        assert!((gust_factor(0.05) - 0.19).abs() < 0.01);
        assert!(gust_factor(1.0) > 0.4);
    }
}
