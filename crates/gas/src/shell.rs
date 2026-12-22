//! Résistance des parois : quand un volume éclate.

use se_ecs::{GasShape, GasVolume};
use se_matter::{Library, Property};

/// Écart de pression (Pa) que la paroi supporte ; `None` : elle ne cède jamais.
///
/// - Cylindre et sphère : paroi mince, contrainte `P r / e` et `P r / 2e`.
/// - Boîte : plaque plate encastrée sur ses bords (Roark), sur sa plus grande face. Une vitre ou
///   une cloison plie, donc cède bien avant un tube de même épaisseur.
///
/// # Errors
/// Matériau inconnu ou sans résistance mesurée.
pub fn burst_pressure(volume: &GasVolume, library: &Library) -> Result<Option<f64>, String> {
    let Some(shell) = &volume.shell else {
        return Ok(None);
    };
    let material = library
        .material(&shell.material)
        .map_err(|e| e.to_string())?;
    let strength = [Property::TensileStrength, Property::YieldStrength]
        .into_iter()
        .find_map(|p| material.value(p))
        .ok_or_else(|| {
            format!(
                "« {} » n'a pas de résistance à la traction connue : choisir une autre matière de paroi",
                material.name_fr
            )
        })?
        * 1e6;
    let thickness = f64::from(shell.thickness);
    let mut size = volume.size.map(f64::from);
    Ok(Some(match volume.shape {
        GasShape::Cylinder => strength * thickness / (f64::midpoint(size[0], size[2]) / 2.0),
        GasShape::Sphere => 2.0 * strength * thickness / (size.iter().sum::<f64>() / 6.0),
        GasShape::Box => {
            size.sort_by(|a, b| b.total_cmp(a));
            let [long, short, _] = size;
            // Table de Roark : 0,308 pour un carré, 0,5 pour une bande.
            let bend = 0.5 - 0.192 * (short / long).powi(4);
            strength * (thickness / short).powi(2) / bend
        }
    }))
}
