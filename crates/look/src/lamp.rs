//! Composant `PointLight` → lampe du moteur de rendu, et surface lumineuse des panneaux et des
//! tubes (phase 121).

use glam::{Mat4, Quat, Vec3};
use se_ecs::{LampKind, Transform3d};
use se_render::{InstanceList, LampShape, MaterialOverride, ModelId, ModelInstance, PointLight};

/// Épaisseur du boîtier derrière un panneau (m).
const HOUSING_DEPTH: f32 = 0.03;
/// Écart entre le boîtier et la surface lumineuse (m) : elles ne se confondent pas de loin.
const HOUSING_GAP: f32 = 0.004;

/// Lampe du moteur de rendu pour le composant `light` placé en `transform`.
#[must_use]
pub fn lamp(light: &se_ecs::PointLight, transform: &Transform3d) -> PointLight {
    let [a, b] = light.size_or_default();
    let shape = match light.kind {
        LampKind::Point => LampShape {
            axis: Vec3::NEG_Z,
            ..LampShape::default()
        },
        // Un luminaire mesuré décrit déjà son cône.
        LampKind::Spot if !light.ies.is_empty() => LampShape {
            axis: Vec3::NEG_Z,
            ..LampShape::default()
        },
        LampKind::Spot => LampShape::spot(
            light.angle * (1.0 - light.blend.clamp(0.0, 1.0)),
            light.angle,
        ),
        LampKind::Panel => LampShape::panel(a, b),
        LampKind::Tube => LampShape::tube(a, b * 0.5),
    }
    .oriented(transform.quat());
    PointLight {
        position: transform.translation,
        color: Vec3::from(light.color),
        // Intensité à zéro : lampe éteinte, même quand son flux est donné en lumens.
        intensity: light
            .lumens
            .filter(|_| light.intensity > 0.0)
            .map_or(light.intensity, |l| {
                shape.intensity_from_lumens(l.max(0.0), None)
            }),
        range: light.range,
        shadows: light.shadows,
        shape,
        modelled: light.visible && shape.is_area() && light.range > 0.0,
    }
}

/// Ce qui rend à une lampe tout son flux, quelle que soit sa couleur : une ampoule jaune de
/// 800 lumens éclaire autant qu'une blanche. 1 pour une lampe sans lumens. Phase 186 : à la vraie
/// échelle seulement, les autres scènes gardent leur lumière.
#[must_use]
pub fn flux_kept(light: &se_ecs::PointLight) -> f32 {
    let clear = Vec3::from(light.color).dot(Vec3::new(0.2126, 0.7152, 0.0722));
    match light.lumens {
        Some(_) if clear > 1e-3 => 1.0 / clear,
        _ => 1.0,
    }
}

/// Ajoute aux instances la surface lumineuse d'un panneau (et son boîtier) ou d'un tube.
///
/// # Errors
/// Modèle intégré impossible à charger.
pub fn push_surface<E>(
    instances: &mut InstanceList,
    lamp: &PointLight,
    transform: &Transform3d,
    load: &mut impl FnMut(&str) -> Result<ModelId, E>,
) -> Result<(), E> {
    let place = Mat4::from_rotation_translation(transform.quat(), transform.translation);
    let radiance = lamp.color * lamp.shape.radiance(lamp.intensity.max(0.0));
    let glow = MaterialOverride {
        base_color: [0.0, 0.0, 0.0, 1.0],
        roughness: 1.0,
        emissive: radiance.to_array(),
        lamp: true,
        ..MaterialOverride::default()
    };
    let half_length = lamp.shape.side.length();
    if lamp.shape.half_height > 0.0 {
        let (width, height) = (half_length * 2.0, lamp.shape.half_height * 2.0);
        // `@plan` regarde vers +Y : tourné vers −Z.
        let face = place
            * Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
            * Mat4::from_scale(Vec3::new(width, 1.0, height));
        instances.push(ModelInstance {
            material: Some(glow),
            ..ModelInstance::new(load("@plan")?, face)
        });
        let housing = place
            * Mat4::from_translation(Vec3::Z * (HOUSING_GAP + HOUSING_DEPTH * 0.5))
            * Mat4::from_scale(Vec3::new(width + 0.02, height + 0.02, HOUSING_DEPTH));
        instances.push(ModelInstance::new(load("@cube")?, housing));
    } else {
        let diameter = lamp.shape.radius * 2.0;
        // `@cylindre` est vertical : couché le long de X.
        let tube = place
            * Mat4::from_quat(Quat::from_rotation_z(-std::f32::consts::FRAC_PI_2))
            * Mat4::from_scale(Vec3::new(diameter, half_length * 2.0, diameter));
        instances.push(ModelInstance {
            material: Some(glow),
            ..ModelInstance::new(load("@cylindre")?, tube)
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zero_intensity_turns_off_a_lamp_given_in_lumens() {
        let mut light = se_ecs::PointLight {
            lumens: Some(4500.0),
            ..se_ecs::PointLight::default()
        };
        let at = Transform3d::default();
        assert!(lamp(&light, &at).intensity > 1.0);
        light.intensity = 0.0;
        assert_eq!(lamp(&light, &at).intensity, 0.0);
    }
}
