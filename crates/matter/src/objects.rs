//! « Mets cette caisse en chêne » : tous les composants à changer, d'un coup.

use serde_json::{Map, Value, json};

use crate::{
    Appearance, Library, MatterError, Origin, PhysicsProfile, Property, transmission_absorption,
};

/// Nom du composant qui mémorise le matériau réel d'une entité.
pub const REAL_MATERIAL: &str = "RealMaterial";

/// Motif de bois ou de pierre : répétitions par mètre.
const PATTERN_SCALE: f32 = 4.0;

/// Changements à appliquer à un objet, et ce que le moteur a dû supposer.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectPlan {
    /// Matériau retenu.
    pub material: String,
    /// Finition retenue.
    pub finish: String,
    /// Mouillé.
    pub wet: bool,
    /// Composants à écrire : nom et valeur complète.
    pub components: Vec<(&'static str, Value)>,
    /// Poids, frottement et rebond.
    pub physics: PhysicsProfile,
    /// Aspect.
    pub appearance: Appearance,
    /// Valeurs jamais mesurées, avec ce que le moteur prend à la place.
    pub assumptions: Vec<String>,
}

/// Taille de l'objet (m) d'après sa forme de collision et l'échelle de son `Transform3d`.
fn shape_size(components: &Map<String, Value>) -> Option<[f64; 3]> {
    let shape = components.get("Collider3d")?.get("shape")?;
    let number = |path: &str| shape.pointer(path).and_then(Value::as_f64);
    let size = if let Some(half) = shape.pointer("/box/half_extents") {
        let axis = |i: usize| half.get(i).and_then(Value::as_f64).map(|v| v * 2.0);
        [axis(0)?, axis(1)?, axis(2)?]
    } else {
        let radius = number("/sphere/radius").or_else(|| number("/capsule/radius"))?;
        let half = number("/capsule/half_height").unwrap_or(0.0);
        [radius * 2.0, (half + radius) * 2.0, radius * 2.0]
    };
    let scale = components.get("Transform3d").and_then(|t| t.get("scale"));
    let axis = |i: usize| scale.and_then(|s| s.get(i)?.as_f64()).unwrap_or(1.0).abs();
    Some([size[0] * axis(0), size[1] * axis(1), size[2] * axis(2)])
}

/// Prépare le passage d'un objet à un matériau réel.
///
/// `present` contient les composants actuels de l'entité (nom et JSON). Le plan règle :
/// - `RealMaterial` (toujours) ;
/// - densité, frottement et rebond de `Collider3d` ou `Collider` s'ils existent ;
/// - `AudioOccluder` s'il existe, ou si l'objet a un `Collider3d` : le son traverse la paroi
///   selon sa masse ;
/// - `Material3d` si l'objet a un `Model3d` ou déjà un `Material3d` (shader, contour et
///   émission gardés).
///
/// # Errors
/// Matériau ou finition inconnus, ou finition impossible (rouille sur autre chose que du fer).
pub fn plan_object(
    library: &Library,
    present: &Map<String, Value>,
    material: &str,
    finish: Option<&str>,
    wet: bool,
) -> Result<ObjectPlan, MatterError> {
    let material = library.material(material)?;
    if material.is_liquid() || material.is_gas() {
        return Err(MatterError::NotSolid(material.name_fr.clone()));
    }
    let finish = library.finish(finish.unwrap_or(&material.finish))?;
    if finish.id == "rusted"
        && (material.is("stainless_steel") || !(material.is("steel") || material.is("iron")))
    {
        return Err(MatterError::FinishRefused {
            finish: finish.name_fr.clone(),
            material: material.name_fr.clone(),
        });
    }
    let physics = library.physics(material, wet);
    let appearance = library.appearance(material, finish, wet);
    let mut assumptions = Vec::new();
    for (what, sourced) in [
        ("densité", &physics.density),
        ("frottement", &physics.friction),
        ("rebond", &physics.restitution),
    ] {
        if matches!(sourced.origin, Origin::Estimated | Origin::EngineDefault) {
            assumptions.push(format!("{what} : {}", sourced.detail));
        }
    }
    if appearance.color_origin == Origin::Estimated
        || appearance.color_origin == Origin::EngineDefault
    {
        assumptions.push(format!("couleur : {}", appearance.color_detail));
    }

    let mut components = vec![(
        REAL_MATERIAL,
        json!({ "material": material.id, "finish": finish.id, "wet": wet }),
    )];
    // Une image 2D est une tranche de 1 m d'épaisseur : même densité, en kg/m².
    for name in ["Collider3d", "Collider"] {
        if let Some(Value::Object(collider)) = present.get(name) {
            let mut collider = collider.clone();
            collider.insert("density".into(), json!(physics.density.value as f32));
            collider.insert("friction".into(), json!(physics.friction.value as f32));
            collider.insert(
                "restitution".into(),
                json!(physics.restitution.value as f32),
            );
            components.push((name, Value::Object(collider)));
        }
    }
    let occluder_size = present
        .get("AudioOccluder")
        .and_then(|o| serde_json::from_value::<[f64; 3]>(o.get("size")?.clone()).ok())
        .or_else(|| shape_size(present));
    if let (Some(size), Some(density)) = (occluder_size, material.value(Property::Density)) {
        let thickness = size.into_iter().fold(f64::INFINITY, f64::min);
        let absorption = transmission_absorption(density, thickness);
        components.push((
            "AudioOccluder",
            json!({ "size": size, "absorption": (absorption * 1000.0).round() / 1000.0 }),
        ));
    }
    if present.contains_key("Model3d") || present.contains_key("Material3d") {
        let mut look = match present.get("Material3d") {
            Some(Value::Object(m)) => m.clone(),
            _ => Map::new(),
        };
        let [r, g, b] = appearance.base_color;
        look.insert("shading".into(), json!(appearance.shading));
        look.insert("base_color".into(), json!([r, g, b, 1.0]));
        look.insert("metallic".into(), json!(appearance.metallic));
        look.insert("roughness".into(), json!(appearance.roughness));
        look.insert("opacity".into(), json!(appearance.opacity));
        look.insert("ior".into(), json!(appearance.ior));
        look.insert("pattern".into(), json!(appearance.pattern));
        look.insert("pattern_color".into(), json!(appearance.pattern_color));
        look.insert("pattern_amount".into(), json!(appearance.pattern_amount));
        look.insert("pattern_scale".into(), json!(PATTERN_SCALE));
        look.insert("subsurface_color".into(), json!([r, g, b]));
        components.push(("Material3d", Value::Object(look)));
    }
    Ok(ObjectPlan {
        material: material.id.clone(),
        finish: finish.id.clone(),
        wet,
        components,
        physics,
        appearance,
        assumptions,
    })
}
