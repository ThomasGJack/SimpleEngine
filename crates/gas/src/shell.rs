//! Résistance des parois : quand un volume éclate ou s'écrase.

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

/// Pression extérieure en trop (Pa) qui écrase la paroi ; `None` : elle ne cède jamais.
///
/// Une paroi mince flambe bien avant que sa matière ne cède.
/// - Cylindre fermé : Windenburg et Trilling (1934), et tube long (Bresse).
/// - Sphère : Zoelly, dont les essais n'atteignent qu'un cinquième environ (défauts de forme).
/// - Boîte : plaque plate, comme [`burst_pressure`].
///
/// # Errors
/// Matériau inconnu ou sans résistance mesurée.
pub fn collapse_pressure(volume: &GasVolume, library: &Library) -> Result<Option<f64>, String> {
    let (Some(burst), Some(shell)) = (burst_pressure(volume, library)?, &volume.shell) else {
        return Ok(None);
    };
    let material = library
        .material(&shell.material)
        .map_err(|e| e.to_string())?;
    let Some(young) = material.value(Property::YoungModulus) else {
        return Ok(Some(burst));
    };
    let young = young * 1e9;
    let stiff = 1.0
        - material
            .value(Property::PoissonRatio)
            .unwrap_or(0.3)
            .powi(2);
    let thickness = f64::from(shell.thickness);
    let size = volume.size.map(f64::from);
    let buckling = match volume.shape {
        GasShape::Cylinder => {
            let diameter = f64::midpoint(size[0], size[2]);
            let thin = thickness / diameter;
            let long = 2.0 * young / stiff * thin.powi(3);
            let free = size[1] / diameter - 0.45 * thin.sqrt();
            if free > 0.0 {
                long.max(2.42 * young * thin.powf(2.5) / (stiff.powf(0.75) * free))
            } else {
                f64::MAX
            }
        }
        GasShape::Sphere => {
            let radius = size.iter().sum::<f64>() / 6.0;
            0.2 * 2.0 * young * (thickness / radius).powi(2) / (3.0 * stiff).sqrt()
        }
        GasShape::Box => f64::MAX,
    };
    Ok(Some(burst.min(buckling)))
}
