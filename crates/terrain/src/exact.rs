//! Fonctions mathématiques qui donnent le même nombre sous Windows, Linux et Android.
//!
//! `f32::sin`, `powf` ou `exp` appellent la bibliothèque du système, dont le dernier bit change
//! d'une machine à l'autre ; après des milliers de pas d'érosion, deux ordinateurs n'auraient
//! plus la même rivière. `libm` est du Rust pur : le résultat est partout le même.

/// Sinus (radians).
#[must_use]
pub fn sin(x: f32) -> f32 {
    libm::sin(f64::from(x)) as f32
}

/// Cosinus (radians).
#[must_use]
pub fn cos(x: f32) -> f32 {
    libm::cos(f64::from(x)) as f32
}

/// Tangente (radians).
#[must_use]
pub fn tan(x: f32) -> f32 {
    libm::tan(f64::from(x)) as f32
}

/// Arc tangente de `y / x` (radians).
#[must_use]
pub fn atan2(y: f32, x: f32) -> f32 {
    libm::atan2(f64::from(y), f64::from(x)) as f32
}

/// `x` à la puissance `y`.
#[must_use]
pub fn pow(x: f32, y: f32) -> f32 {
    libm::pow(f64::from(x), f64::from(y)) as f32
}

/// Exponentielle.
#[must_use]
pub fn exp(x: f32) -> f32 {
    libm::exp(f64::from(x)) as f32
}

/// Logarithme naturel.
#[must_use]
pub fn ln(x: f32) -> f32 {
    libm::log(f64::from(x)) as f32
}

/// Arc cosinus.
#[must_use]
pub fn acos(x: f32) -> f32 {
    libm::acos(f64::from(x)) as f32
}
