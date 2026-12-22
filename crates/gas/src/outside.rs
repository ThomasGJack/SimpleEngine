//! Ce qui entoure un volume : l'air selon l'altitude.

use se_matter::GAS_CONSTANT;

/// Pression au niveau de la mer (Pa), à la hauteur 0 de la scène.
pub const SEA_LEVEL: f64 = 101_325.0;
/// Température de l'air (K) à la hauteur 0 de la scène.
pub const AIR_TEMPERATURE: f64 = 293.15;
/// Masse molaire de l'air (kg/mol).
pub const AIR_MOLAR_MASS: f64 = 0.028_965;
/// Altitude (m) où l'air cesse de refroidir.
const TROPOPAUSE: f64 = 11_000.0;

/// Pression de l'air (Pa) à cette altitude : atmosphère standard ISO 2533.
#[must_use]
pub fn air_pressure(altitude: f64) -> f64 {
    let low = altitude.clamp(-5_000.0, TROPOPAUSE);
    let pressure = SEA_LEVEL * (1.0 - 0.0065 * low / 288.15).powf(5.255_88);
    pressure * (-(altitude - TROPOPAUSE).max(0.0) / 6_341.62).exp()
}

/// Température de l'air (K) à cette altitude : 6,5 °C de moins par kilomètre.
#[must_use]
pub fn air_temperature(altitude: f64) -> f64 {
    AIR_TEMPERATURE - 0.0065 * altitude.clamp(-5_000.0, TROPOPAUSE)
}

/// Densité de l'air (kg/m³).
#[must_use]
pub fn air_density(altitude: f64) -> f64 {
    air_pressure(altitude) * AIR_MOLAR_MASS / (GAS_CONSTANT * air_temperature(altitude))
}
