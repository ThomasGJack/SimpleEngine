//! Son qui traverse une paroi : loi de masse.

/// Affaiblissement (dB) d'une paroi simple de masse surfacique `surface_mass` (kg/m²) à la
/// fréquence `frequency` (Hz), en champ diffus : `20 log10(f m) - 47`.
///
/// La loi de masse ignore la raideur et les fuites : elle donne l'ordre de grandeur d'un
/// mur plein, pas la mesure d'une cloison réelle.
#[must_use]
pub fn transmission_loss_db(surface_mass: f64, frequency: f64) -> f64 {
    (20.0 * (frequency * surface_mass).log10() - 47.0).max(0.0)
}

/// Absorption d'obstacle du moteur (0 = laisse tout passer, 1 = bloque tout) à 500 Hz pour
/// une paroi de `density` kg/m³ épaisse de `thickness` m.
#[must_use]
pub fn transmission_absorption(density: f64, thickness: f64) -> f64 {
    1.0 - 10f64.powf(-transmission_loss_db(density * thickness, 500.0) / 20.0)
}
