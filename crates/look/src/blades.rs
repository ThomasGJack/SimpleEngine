//! Hélices et rotors dans le navigateur : séparés du modèle au chargement, tournés à l'image.

use glam::{Mat4, Quat, Vec3};
use se_core::blades::Blades;
use se_core::glb_objects::{glb_header, glb_objects};
use se_render::{MaterialOverride, ModelData, Skeleton};

/// Retire de `data`, lu dans `bytes`, ses hélices et ses rotors, et les renvoie à part. Un
/// modèle à squelette ou à formes reste entier : son propre clip fait tourner ses pales.
#[must_use]
pub fn take_blades(bytes: &[u8], data: &mut ModelData) -> Vec<(Blades, ModelData)> {
    if (data.meshes.iter()).any(|m| !m.skin.is_empty() || !m.morph_targets.is_empty()) {
        return Vec::new();
    }
    let Some(header) = glb_header(bytes) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for blades in Blades::among(&glb_objects(&header)) {
        let (own, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut data.meshes)
            .into_iter()
            .partition(|m| m.name == blades.name);
        // Un modèle sans forme ne se charge pas : les pales seules restent en place.
        if own.is_empty() || rest.is_empty() {
            data.meshes = if own.is_empty() { rest } else { own };
            continue;
        }
        data.meshes = rest;
        let part = ModelData {
            origin: data.origin.clone(),
            meshes: own,
            materials: data.materials.clone(),
            images: data.images.clone(),
            notes: Vec::new(),
            lods: Vec::new(),
            skeleton: Skeleton::default(),
        };
        out.push((blades, part));
    }
    out
}

/// Placement de pales tournées de `turn` radians sur un engin placé par `craft`.
#[must_use]
pub fn blade_pose(craft: Mat4, blades: &Blades, turn: f64) -> Mat4 {
    let turn = turn.rem_euclid(std::f64::consts::TAU) as f32;
    craft
        * Mat4::from_translation(blades.center)
        * Mat4::from_axis_angle(blades.axis, turn)
        * Mat4::from_translation(-blades.center)
}

/// Teinte de pales floues de `blur` (0 à 1) : elles s'effacent devant leur disque.
#[must_use]
pub fn blade_tint([r, g, b, a]: [f32; 4], blur: f32) -> [f32; 4] {
    [r, g, b, a * (1.0 - 0.75 * blur)]
}

/// Placement (d'un disque de 1 m de diamètre et de haut, à plat) et matière du flou.
#[must_use]
pub fn blade_haze(craft: Mat4, blades: &Blades, blur: f32) -> (Mat4, MaterialOverride) {
    let wide = blades.radius * 2.0;
    let place = craft
        * Mat4::from_translation(blades.center)
        * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, blades.axis))
        * Mat4::from_scale(Vec3::new(wide, 0.01, wide));
    // Matière transparente : elle ne jette pas l'ombre d'une plaque.
    let haze = MaterialOverride {
        base_color: [0.08, 0.08, 0.09, 0.3 * blur],
        roughness: 0.9,
        ..MaterialOverride::default()
    };
    (place, haze)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;

    /// Hélicoptère d'une cabine et d'un rotor de 3 m de rayon, 2 m au-dessus.
    fn craft() -> Vec<u8> {
        let points = |r: f32| [[-r, 0.0, -r], [r, 0.0, -r], [0.0, 0.0, r]];
        let bin: Vec<u8> = (points(1.0).iter().chain(&points(3.0)).flatten())
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let accessor = |view: u32, r: f32| {
            format!(
                r#"{{"bufferView":{view},"componentType":5126,"count":3,"type":"VEC3","min":[{0},0,{0}],"max":[{r},0,{r}]}}"#,
                -r
            )
        };
        let mut json = format!(
            r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],"nodes":[{{"name":"cabine","mesh":0}},{{"name":"rotor","mesh":1,"translation":[0,2,0]}}],"meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}},{{"primitives":[{{"attributes":{{"POSITION":1}}}}]}}],"accessors":[{},{}],"bufferViews":[{{"buffer":0,"byteLength":36}},{{"buffer":0,"byteOffset":36,"byteLength":36}}],"buffers":[{{"byteLength":72}}]}}"#,
            accessor(0, 1.0),
            accessor(1, 3.0)
        )
        .into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut out = b"glTF".to_vec();
        out.extend(2u32.to_le_bytes());
        out.extend((28 + json.len() as u32 + 72).to_le_bytes());
        for (kind, data) in [(b"JSON", &json), (b"BIN\0", &bin)] {
            out.extend((data.len() as u32).to_le_bytes());
            out.extend(kind);
            out.extend(data);
        }
        out
    }

    #[test]
    fn a_rotor_leaves_the_cabin_and_turns_around_its_hub() {
        let bytes = craft();
        let mut data = ModelData::from_glb_bytes(&bytes, "essai.glb").unwrap();
        let parts = take_blades(&bytes, &mut data);
        assert_eq!(parts.len(), 1);
        assert!(data.meshes.iter().all(|m| m.name == "cabine"));
        let (rotor, shape) = &parts[0];
        assert!((rotor.radius - 3.0).abs() < 1e-3 && rotor.axis == Vec3::Y);
        assert_eq!(shape.meshes.len(), 1);
        // Un demi-tour : la pointe passe de l'autre côté, à la même hauteur.
        let craft = Mat4::from_translation(Vec3::new(10.0, 5.0, 0.0));
        let pose = blade_pose(craft, rotor, std::f64::consts::PI);
        let tip = pose * Vec4::new(3.0, 2.0, 0.0, 1.0);
        assert!(tip.truncate().distance(Vec3::new(7.0, 7.0, 0.0)) < 1e-3);
        let (disc, _) = blade_haze(craft, rotor, 1.0);
        let edge = disc.transform_point3(Vec3::new(0.5, 0.0, 0.0));
        assert!((edge.distance(Vec3::new(10.0, 7.0, 0.0)) - 3.0).abs() < 1e-3);
    }

    #[test]
    fn a_model_without_blades_stays_whole() {
        let mut data = ModelData::builtin("@cube").unwrap();
        let before = data.clone();
        assert!(take_blades(b"rien", &mut data).is_empty());
        assert_eq!(data, before);
    }
}
