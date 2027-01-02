//! Lecture d'une matière glTF : tout ce que le moteur sait montrer, et la liste de ce qu'il
//! laisse de côté.

use serde_json::Value;

use super::maps::{AlphaMode, MaterialMaps, TextureMap, UvPlace};
use super::model::MaterialData;
use crate::images::Pack;
use crate::{ImageData, RenderError};

/// Extensions de matière dont l'effet n'est pas rendu, et ce qu'elles font.
const IGNORED: [(&str, &str); 8] = [
    ("KHR_materials_sheen", "le velouté (sheen)"),
    ("KHR_materials_anisotropy", "le reflet étiré (anisotropie)"),
    ("KHR_materials_iridescence", "l'irisation"),
    (
        "KHR_materials_specular",
        "la force et la teinte du reflet (specular)",
    ),
    ("KHR_materials_volume", "l'épaisseur du verre (volume)"),
    ("KHR_materials_dispersion", "la dispersion du verre"),
    (
        "KHR_materials_diffuse_transmission",
        "la lumière diffusée à travers",
    ),
    (
        "KHR_materials_pbrSpecularGlossiness",
        "l'ancien modèle « specular / glossiness »",
    ),
];

/// Pose écrite dans `KHR_texture_transform`, jeu `set` par défaut.
fn place(set: u32, extension: Option<&Value>) -> UvPlace {
    let Some(e) = extension else {
        return UvPlace {
            set,
            ..UvPlace::default()
        };
    };
    let number =
        |v: Option<&Value>, default: f32| v.and_then(Value::as_f64).map_or(default, |v| v as f32);
    let pair = |name: &str, default: f32| {
        let v = e.get(name);
        [0, 1].map(|k| number(v.and_then(|v| v.get(k)), default))
    };
    let set = e
        .get("texCoord")
        .and_then(Value::as_u64)
        .map_or(set, |s| s as u32);
    UvPlace::new(
        set,
        pair("offset", 0.0),
        number(e.get("rotation"), 0.0),
        pair("scale", 1.0),
    )
}

const TRANSFORM: &str = "KHR_texture_transform";

fn info(i: &gltf::texture::Info<'_>) -> TextureMap {
    let set = i.tex_coord();
    let place = i.texture_transform().map_or(
        UvPlace {
            set,
            ..UvPlace::default()
        },
        |t| {
            UvPlace::new(
                t.tex_coord().unwrap_or(set),
                t.offset(),
                t.rotation(),
                t.scale(),
            )
        },
    );
    TextureMap {
        image: i.texture().source().index(),
        place,
    }
}

/// Façon de compresser chaque image du fichier, d'après les matières qui s'en servent ; `None` :
/// plusieurs rôles, aucun, ou des pixels à relire pour ranger l'occlusion.
pub(crate) fn image_packs(gltf: &gltf::Document) -> Vec<Option<Pack>> {
    let mut roles: Vec<Vec<Option<Pack>>> = vec![Vec::new(); gltf.images().len()];
    for m in gltf.materials() {
        let pbr = m.pbr_metallic_roughness();
        let color = pbr.base_color_texture().map(|i| i.texture());
        let surface = (pbr.metallic_roughness_texture()).map(|i| i.texture().source().index());
        let hidden = (m.occlusion_texture()).map(|o| o.texture().source().index());
        let merged = surface.is_some() && hidden.is_some() && surface != hidden;
        let data = if merged { None } else { Some(Pack::Color) };
        let uses = [
            (color.map(|t| t.source().index()), Some(Pack::Color)),
            (
                m.emissive_texture().map(|i| i.texture().source().index()),
                Some(Pack::Color),
            ),
            (
                m.normal_texture().map(|n| n.texture().source().index()),
                Some(Pack::Normal),
            ),
            (surface, data),
            (hidden, data),
        ];
        for (image, pack) in uses {
            if let Some(roles) = image.and_then(|i| roles.get_mut(i)) {
                roles.push(pack);
            }
        }
    }
    let same = |roles: Vec<Option<Pack>>| match roles.as_slice() {
        [first, rest @ ..] if rest.iter().all(|r| r == first) => *first,
        _ => None,
    };
    roles.into_iter().map(same).collect()
}

/// Lit la matière `index`. `images` reçoit une image de plus quand l'occlusion n'est pas
/// rangée avec la rugosité ; `notes` ce qui ne sera pas rendu.
pub(crate) fn read_material(
    material: &gltf::Material<'_>,
    index: usize,
    images: &mut Vec<ImageData>,
    notes: &mut Vec<String>,
) -> Result<MaterialData, RenderError> {
    let name = material
        .name()
        .map_or_else(|| format!("matériau {index}"), str::to_owned);
    let pbr = material.pbr_metallic_roughness();
    let color = pbr.base_color_texture().map(|i| info(&i));
    let mut maps = MaterialMaps {
        color_place: color.map_or_else(UvPlace::default, |c| c.place),
        emissive: material.emissive_texture().map(|i| info(&i)),
        surface: pbr.metallic_roughness_texture().map(|i| info(&i)),
        unlit: material.unlit(),
        ..MaterialMaps::default()
    };
    maps.has_roughness = maps.surface.is_some();
    if let Some(n) = material.normal_texture() {
        maps.normal = Some(TextureMap {
            image: n.texture().source().index(),
            place: place(n.tex_coord(), n.extension_value(TRANSFORM)),
        });
        maps.normal_scale = n.scale();
    }
    if let Some(o) = material.occlusion_texture() {
        let map = TextureMap {
            image: o.texture().source().index(),
            place: place(o.tex_coord(), o.extension_value(TRANSFORM)),
        };
        match maps.surface {
            None => {
                maps.surface = Some(map);
                maps.occlusion = o.strength();
            }
            Some(s) if s == map => maps.occlusion = o.strength(),
            Some(s) if s.place == map.place => {
                if let Some(both) = merge(images, map.image, s.image)? {
                    images.push(both);
                    maps.surface = Some(TextureMap {
                        image: images.len() - 1,
                        place: s.place,
                    });
                    maps.occlusion = o.strength();
                }
            }
            Some(_) => notes.push(format!(
                "matière « {name} » : occlusion ignorée, elle n'est pas posée comme la \
                 rugosité (même jeu d'UV et même « Mapping » dans Blender)"
            )),
        }
    }
    match material.alpha_mode() {
        gltf::material::AlphaMode::Opaque => {}
        gltf::material::AlphaMode::Mask => {
            maps.alpha = AlphaMode::Cut(material.alpha_cutoff().unwrap_or(0.5));
        }
        gltf::material::AlphaMode::Blend => maps.alpha = AlphaMode::Blend,
    }
    if let Some(ior) = material.ior() {
        // Seul le verre s'en sert : ailleurs, le moteur prend 1,5 comme Blender.
        maps.ior = ior.clamp(1.0, 3.0);
    }
    if let Some(t) = material.transmission() {
        maps.transmission = t.transmission_factor().clamp(0.0, 1.0);
        if t.transmission_texture().is_some() {
            notes.push(format!(
                "matière « {name} » : l'image de transmission est ignorée, la valeur unique sert"
            ));
        }
    }
    if maps.transmission == 0.0 {
        maps.ior = MaterialMaps::default().ior;
    }
    if let Some(coat) = material.extension_value("KHR_materials_clearcoat") {
        let part = |key: &str| {
            coat.get(key)
                .and_then(Value::as_f64)
                .map_or(0.0, |v| (v as f32).clamp(0.0, 1.0))
        };
        maps.coat = part("clearcoatFactor");
        if maps.coat > 0.0 {
            maps.coat_roughness = part("clearcoatRoughnessFactor");
        }
        if [
            "clearcoatTexture",
            "clearcoatRoughnessTexture",
            "clearcoatNormalTexture",
        ]
        .iter()
        .any(|k| coat.get(*k).is_some())
        {
            notes.push(format!(
                "matière « {name} » : les images du vernis sont ignorées, ses valeurs uniques \
                 servent"
            ));
        }
    }
    for (key, what) in IGNORED {
        if material.extension_value(key).is_some()
            // Un verre sans épaisseur se rend pareil sans l'extension.
            && !(key == "KHR_materials_volume" && maps.transmission == 0.0)
        {
            notes.push(format!(
                "matière « {name} » : {what} n'est pas rendu ({key})"
            ));
        }
    }
    let used = [color, maps.normal, maps.surface, maps.emissive];
    if used.iter().flatten().any(|m| m.place.set > 1) {
        notes.push(format!(
            "matière « {name} » : une image utilise le jeu d'UV n° 3 ou plus ; le premier la \
             remplace"
        ));
        for p in [
            Some(&mut maps.color_place),
            maps.normal.as_mut().map(|m| &mut m.place),
            maps.surface.as_mut().map(|m| &mut m.place),
            maps.emissive.as_mut().map(|m| &mut m.place),
        ]
        .into_iter()
        .flatten()
        .filter(|p| p.set > 1)
        {
            p.set = 0;
        }
    }
    let strength = material.emissive_strength().unwrap_or(1.0).max(0.0);
    Ok(MaterialData {
        name,
        base_color: pbr.base_color_factor(),
        base_color_texture: color.map(|c| c.image),
        metallic: pbr.metallic_factor(),
        roughness: pbr.roughness_factor(),
        emissive: material.emissive_factor().map(|e| e * strength),
        maps,
    })
}

/// Pose commune à toutes les images d'une matière, si elle n'est pas neutre : elle s'applique
/// alors aux coordonnées du maillage, et tout le moteur la suit.
pub(crate) fn take_common_place(m: &mut MaterialData) -> Option<UvPlace> {
    let maps = &mut m.maps;
    let mut places = Vec::new();
    if m.base_color_texture.is_some() {
        places.push(maps.color_place);
    }
    places.extend(
        [maps.normal, maps.surface, maps.emissive]
            .iter()
            .flatten()
            .map(|t| t.place),
    );
    let first = *places.first()?;
    if first == UvPlace::default() || places.iter().any(|p| *p != first) {
        return None;
    }
    maps.color_place = UvPlace::default();
    for map in [&mut maps.normal, &mut maps.surface, &mut maps.emissive]
        .into_iter()
        .flatten()
    {
        map.place = UvPlace::default();
    }
    Some(first)
}

/// Range l'occlusion (rouge de `occlusion`) avec la rugosité et le métal de `surface`.
fn merge(
    images: &[ImageData],
    occlusion: usize,
    surface: usize,
) -> Result<Option<ImageData>, RenderError> {
    let (Some(o), Some(s)) = (images.get(occlusion), images.get(surface)) else {
        return Ok(None);
    };
    let (w, h) = (
        o.width().max(s.width()) as usize,
        o.height().max(s.height()) as usize,
    );
    let at = |i: &ImageData, x: usize, y: usize| {
        let (iw, ih) = (i.width() as usize, i.height() as usize);
        4 * ((y * ih / h) * iw + x * iw / w)
    };
    let mut rgba = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let k = at(s, x, y);
            rgba.push(o.rgba()[at(o, x, y)]);
            rgba.extend_from_slice(&s.rgba()[k + 1..k + 3]);
            // L'alpha de la rugosité porte la hauteur du relief.
            rgba.push(s.rgba()[k + 3]);
        }
    }
    ImageData::from_rgba(w as u32, h as u32, rgba).map(Some)
}

#[cfg(test)]
mod tests {
    use crate::three::model::ModelData;

    #[test]
    fn what_is_not_shown_is_said() {
        let json = r#"{
            "asset": { "version": "2.0" },
            "extensionsUsed": ["KHR_materials_sheen", "KHR_materials_clearcoat"],
            "materials": [
                { "name": "velours", "extensions": { "KHR_materials_sheen": {} } },
                { "name": "laque", "extensions": { "KHR_materials_clearcoat": { "clearcoatFactor": 0.5 } } }
            ],
            "meshes": [{ "primitives": [
                { "attributes": { "POSITION": 0 }, "material": 0 },
                { "attributes": { "POSITION": 0 }, "material": 1 }
            ] }],
            "nodes": [{ "mesh": 0 }],
            "scenes": [{ "nodes": [0] }], "scene": 0,
            "buffers": [{ "byteLength": 36 }],
            "bufferViews": [{ "buffer": 0, "byteLength": 36 }],
            "accessors": [{ "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
                            "min": [0, 0, 0], "max": [0, 0, 0] }]
        }"#;
        // Fichier .glb : en-tête, texte, puis un triangle de trois points nuls.
        let text = format!("{json:<width$}", width = json.len().next_multiple_of(4));
        let mut glb = b"glTF".to_vec();
        let total = 12 + 8 + text.len() + 8 + 36;
        for word in [2, total as u32, text.len() as u32] {
            glb.extend(word.to_le_bytes());
        }
        glb.extend(b"JSON");
        glb.extend(text.as_bytes());
        glb.extend(36_u32.to_le_bytes());
        glb.extend(b"BIN\0");
        glb.extend([0; 36]);
        let model = ModelData::from_glb_bytes(&glb, "essai").unwrap();
        assert_eq!(model.notes.len(), 1, "{:?}", model.notes);
        assert!(model.notes[0].contains("velours") && model.notes[0].contains("velouté"));
        assert_eq!(model.materials[1].maps.coat, 0.5);
    }
}
