//! Résistance des parois : quand un volume éclate ou s'écrase.

use glam::Vec3;
use se_ecs::{GasShape, GasShell, GasVolume, Transform3d};
use se_heat::{Emitter, Exposure};
use se_matter::{Library, Property, STEFAN_BOLTZMANN, air_convection};

use crate::network::WALL_EXCHANGE;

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
        * 1e6
        * softened(shell, library);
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

/// Part de la résistance à froid qui reste à une paroi chauffée par un feu.
fn softened(shell: &GasShell, library: &Library) -> f64 {
    let Some(kelvin) = shell.temperature else {
        return 1.0;
    };
    // Presque fondue, elle ne tient plus rien, mais la division reste possible.
    library
        .thermal(&shell.material)
        .map_or(1.0, |t| t.strength(f64::from(kelvin)).max(1e-4))
}

/// Paroi chauffée par un feu.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct Warmed {
    /// Température (K) de la partie sèche ; `None` : celle de l'air, rien à suivre.
    pub kelvin: Option<f32>,
    /// Puissance (W) que la partie mouillée donne au gaz liquéfié.
    pub into_liquid: f64,
}

/// Paroi après `dt` secondes près des flammes, en contact avec un gaz à `gas` K et de l'air à
/// `air` K. `wet` : part mouillée par du gaz liquéfié. Le liquide y prend la chaleur et la garde
/// froide ; la partie sèche chauffe seule, et c'est elle qui cède (explosion d'une bouteille
/// dans un incendie).
///
/// # Errors
/// Matière sans grandeurs thermiques connues.
pub(crate) fn warm(
    volume: &GasVolume,
    t: &Transform3d,
    flames: &[Emitter],
    library: &Library,
    (gas, air, wet): (f64, f64, f64),
    dt: f64,
) -> Result<Warmed, String> {
    /// Écart (K) sous lequel la paroi est à la température de l'air.
    const SAME: f64 = 0.5;
    /// Flux (W/m²) sous lequel un feu lointain ne compte pas.
    const FAINT: f64 = 50.0;
    let Some(shell) = &volume.shell else {
        return Ok(Warmed::default());
    };
    let half = Vec3::from(volume.size) / 2.0;
    let faces = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ];
    let mut received = Vec::with_capacity(faces.len());
    for side in faces {
        let normal = t.quat() * side;
        let mut out = Exposure::default();
        for flame in flames {
            flame.heat(
                t.translation + t.quat() * (side * half),
                normal,
                air,
                true,
                &mut out,
            );
        }
        received.push(out);
    }
    let count = faces.len() as f64;
    let touched = received
        .iter()
        .any(|e| e.radiation > FAINT || e.gas.1 > 0.0);
    if !touched && shell.temperature.is_none() {
        return Ok(Warmed::default());
    }
    let thermal = library
        .thermal(&shell.material)
        .map_err(|e| e.to_string())?;
    let kelvin = shell.temperature.map_or(air, f64::from);
    let emissivity = thermal.emissivity.value;
    // Par mètre carré de paroi : ce qui entre, et de combien les pertes montent par kelvin.
    let gain = |kelvin: f64| {
        let mut flux = 0.0;
        let mut slope = 0.0;
        for e in &received {
            let (near, exchange) = if e.gas.1 > 0.0 {
                e.gas
            } else {
                (air, air_convection(kelvin - air, 0.0))
            };
            let lost = STEFAN_BOLTZMANN * (kelvin.powi(4) - air.powi(4));
            flux += (emissivity * (e.radiation - lost) + exchange * (near - kelvin)) / count;
            slope += (4.0 * emissivity * STEFAN_BOLTZMANN * kelvin.powi(3) + exchange) / count;
        }
        (flux, slope)
    };
    let (mut flux, mut slope) = gain(kelvin);
    flux += WALL_EXCHANGE * (gas - kelvin);
    slope += WALL_EXCHANGE;
    let capacity = thermal.density * thermal.specific_heat.value * f64::from(shell.thickness);
    let next = kelvin + flux * dt / (capacity + slope * dt).max(1.0);
    Ok(Warmed {
        kelvin: (touched || (next - air).abs() > SAME).then_some(next as f32),
        into_liquid: gain(gas).0 * wet * volume.area(),
    })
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
    let young = young * 1e9 * softened(shell, library);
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
