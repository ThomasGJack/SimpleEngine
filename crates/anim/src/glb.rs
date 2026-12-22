//! Ouverture sûre d'un `.glb` : le crate `gltf` suppose que tailles, décalages et types sont
//! justes et panique sinon. Un fichier abîmé (téléchargement coupé, export cassé, mod) est
//! contrôlé ici d'abord. Tous les lecteurs de modèles du moteur passent par [`open_glb`].

use gltf::Gltf;
use gltf::json::accessor::{ComponentType, Type};
use gltf::json::animation::Property;
use gltf::json::mesh::{Primitive, Semantic};
use gltf::json::validation::{Checked, USize64};
use gltf::json::{Index, Root, accessor::Accessor, buffer::View};

/// Éléments d'un accesseur sans données dans le fichier (rempli de zéros, puis corrigé) : sa
/// taille n'est limitée par rien d'autre.
const MAX_ZERO_ELEMENTS: usize = 1 << 24;

/// Lit la structure d'un `.glb` et vérifie que tout ce qu'elle décrit est dans le fichier :
/// après cet appel, lire ses accesseurs ne panique pas et parcourir ses nœuds se termine.
///
/// # Errors
/// Texte qui dit ce qui est invalide.
pub fn open_glb(bytes: &[u8]) -> Result<Gltf, String> {
    let read_json = |json: &[u8]| -> Result<Root, String> {
        gltf::json::deserialize::from_slice(json).map_err(|e| format!("JSON invalide : {e}"))
    };
    let (root, blob) = if bytes.starts_with(b"glTF") {
        // Le crate soustrait l'en-tête (12 octets) à la longueur annoncée sans la contrôler.
        let announced = bytes
            .get(8..12)
            .and_then(|b| b.try_into().ok())
            .map_or(0, u32::from_le_bytes);
        if announced < 12 || bytes.len() < 12 {
            return Err(format!(
                "longueur annoncée de {announced} octets : fichier abîmé"
            ));
        }
        let glb = gltf::Glb::from_slice(bytes).map_err(|e| e.to_string())?;
        (
            read_json(&glb.json)?,
            glb.bin.map(std::borrow::Cow::into_owned),
        )
    } else {
        (read_json(bytes)?, None)
    };
    check(&root, blob.as_deref())?;
    let document = gltf::Document::from_json(root).map_err(|e| e.to_string())?;
    Ok(Gltf { document, blob })
}

fn size(value: USize64) -> Result<usize, String> {
    usize::try_from(value.0).map_err(|_| format!("taille {} démesurée", value.0))
}

fn offset(value: Option<USize64>) -> Result<usize, String> {
    value.map_or(Ok(0), size)
}

/// Élément `index` de `items`.
fn get<'a, T, U>(items: &'a [T], index: Index<U>, what: &str) -> Result<&'a T, String> {
    items.get(index.value()).ok_or_else(|| {
        format!(
            "{what} n° {} introuvable ({} dans le fichier)",
            index.value(),
            items.len()
        )
    })
}

fn check(root: &Root, blob: Option<&[u8]>) -> Result<(), String> {
    for (i, view) in root.buffer_views.iter().enumerate() {
        let buffer = get(&root.buffers, view.buffer, "tampon")?;
        // Un tampon externe est refusé plus loin, avec son nom.
        let held = match (&buffer.uri, blob) {
            (None, Some(blob)) => blob.len(),
            _ => size(buffer.byte_length)?,
        };
        let end = offset(view.byte_offset)?.checked_add(size(view.byte_length)?);
        if end.is_none_or(|end| end > held) {
            return Err(format!(
                "bloc de données n° {i} hors du fichier ({held} octets présents) : fichier abîmé ou incomplet"
            ));
        }
    }
    for (i, accessor) in root.accessors.iter().enumerate() {
        check_accessor(root, accessor).map_err(|e| format!("accesseur n° {i} : {e}"))?;
    }
    for (i, mesh) in root.meshes.iter().enumerate() {
        for primitive in &mesh.primitives {
            check_primitive(root, primitive).map_err(|e| format!("maillage n° {i} : {e}"))?;
        }
    }
    for (i, skin) in root.skins.iter().enumerate() {
        if let Some(matrices) = skin.inverse_bind_matrices {
            expect(root, matrices, &[Type::Mat4], FLOAT)
                .map_err(|e| format!("peau n° {i} : {e}"))?;
        }
    }
    for (i, animation) in root.animations.iter().enumerate() {
        check_animation(root, animation).map_err(|e| format!("animation n° {i} : {e}"))?;
    }
    check_nodes(root)
}

/// `count` éléments de `item` octets à partir de `start` tiennent dans la vue.
fn check_range(view: &View, start: usize, count: usize, item: usize) -> Result<(), String> {
    let stride = view.byte_stride.map_or(item, |s| s.0);
    if stride < item {
        return Err(format!(
            "pas de {stride} octets pour des éléments de {item} octets"
        ));
    }
    let end = (count - 1)
        .checked_mul(stride)
        .and_then(|n| n.checked_add(start)?.checked_add(item));
    if end.is_none_or(|end| end as u64 > view.byte_length.0) {
        return Err(format!(
            "{count} éléments annoncés, le bloc de données de {} octets est trop court",
            view.byte_length.0
        ));
    }
    Ok(())
}

fn layout(accessor: &Accessor) -> Result<(Type, ComponentType), String> {
    match (accessor.type_, accessor.component_type) {
        (Checked::Valid(t), Checked::Valid(c)) => Ok((t, c.0)),
        _ => Err("type inconnu".to_owned()),
    }
}

fn check_accessor(root: &Root, accessor: &Accessor) -> Result<(), String> {
    let (ty, component) = layout(accessor)?;
    let item = ty.multiplicity() * component.size();
    let count = size(accessor.count)?;
    if count == 0 {
        return Err("aucun élément".to_owned());
    }
    if let Some(view) = accessor.buffer_view {
        let view = get(&root.buffer_views, view, "bloc de données")?;
        check_range(view, offset(accessor.byte_offset)?, count, item)?;
    } else if count > MAX_ZERO_ELEMENTS {
        return Err(format!(
            "{count} éléments sans données ({MAX_ZERO_ELEMENTS} au plus)"
        ));
    }
    if let Some(sparse) = &accessor.sparse {
        let corrected = size(sparse.count)?;
        if corrected == 0 || corrected > count {
            return Err(format!("{corrected} corrections pour {count} éléments"));
        }
        let Checked::Valid(index) = sparse.indices.component_type else {
            return Err("type des corrections inconnu".to_owned());
        };
        for (view, start, item) in [
            (
                sparse.indices.buffer_view,
                sparse.indices.byte_offset,
                index.0.size(),
            ),
            (sparse.values.buffer_view, sparse.values.byte_offset, item),
        ] {
            let view = get(&root.buffer_views, view, "bloc de données")?;
            check_range(view, size(start)?, corrected, item)?;
        }
    }
    Ok(())
}

const FLOAT: &[ComponentType] = &[ComponentType::F32];
const UNSIGNED: &[ComponentType] = &[ComponentType::U8, ComponentType::U16, ComponentType::F32];
const ANY_SIZE: &[ComponentType] = &[
    ComponentType::I8,
    ComponentType::U8,
    ComponentType::I16,
    ComponentType::U16,
    ComponentType::F32,
];

/// L'accesseur `index` a un des types attendus.
fn expect(
    root: &Root,
    index: Index<Accessor>,
    types: &[Type],
    components: &[ComponentType],
) -> Result<(), String> {
    let (ty, component) = layout(get(&root.accessors, index, "accesseur")?)?;
    if types.contains(&ty) && components.contains(&component) {
        Ok(())
    } else {
        Err(format!(
            "accesseur n° {} de type {ty:?} {component:?}, attendu {types:?} {components:?}",
            index.value()
        ))
    }
}

fn check_primitive(root: &Root, primitive: &Primitive) -> Result<(), String> {
    if let Some(indices) = primitive.indices {
        let integers = [ComponentType::U8, ComponentType::U16, ComponentType::U32];
        expect(root, indices, &[Type::Scalar], &integers)?;
    }
    for (semantic, index) in &primitive.attributes {
        let (types, components): (&[Type], &[ComponentType]) = match semantic {
            Checked::Valid(Semantic::Positions | Semantic::Normals) => (&[Type::Vec3], FLOAT),
            Checked::Valid(Semantic::Tangents) => (&[Type::Vec4], FLOAT),
            Checked::Valid(Semantic::Colors(_)) => (&[Type::Vec3, Type::Vec4], UNSIGNED),
            Checked::Valid(Semantic::TexCoords(_)) => (&[Type::Vec2], UNSIGNED),
            Checked::Valid(Semantic::Joints(_)) => {
                (&[Type::Vec4], &[ComponentType::U8, ComponentType::U16])
            }
            Checked::Valid(Semantic::Weights(_)) => (&[Type::Vec4], UNSIGNED),
            _ => {
                get(&root.accessors, *index, "accesseur")?;
                continue;
            }
        };
        expect(root, *index, types, components)?;
    }
    for target in primitive.targets.iter().flatten() {
        for index in [target.positions, target.normals, target.tangents]
            .into_iter()
            .flatten()
        {
            expect(root, index, &[Type::Vec3], FLOAT)?;
        }
    }
    Ok(())
}

fn check_animation(root: &Root, animation: &gltf::json::Animation) -> Result<(), String> {
    for sampler in &animation.samplers {
        expect(root, sampler.input, &[Type::Scalar], FLOAT)?;
        get(&root.accessors, sampler.output, "accesseur")?;
    }
    for channel in &animation.channels {
        get(&root.nodes, channel.target.node, "nœud")?;
        let sampler = get(&animation.samplers, channel.sampler, "courbe")?;
        let (types, components): (&[Type], &[ComponentType]) = match channel.target.path {
            Checked::Valid(Property::Translation | Property::Scale) => (&[Type::Vec3], FLOAT),
            Checked::Valid(Property::Rotation) => (&[Type::Vec4], ANY_SIZE),
            Checked::Valid(Property::MorphTargetWeights) => (&[Type::Scalar], ANY_SIZE),
            Checked::Invalid => return Err("propriété animée inconnue".to_owned()),
        };
        expect(root, sampler.output, types, components)?;
    }
    Ok(())
}

/// Chaque nœud a un parent au plus et aucun n'est son propre ancêtre.
fn check_nodes(root: &Root) -> Result<(), String> {
    let mut parents: Vec<Option<usize>> = vec![None; root.nodes.len()];
    for (i, node) in root.nodes.iter().enumerate() {
        for child in node.children.iter().flatten() {
            let slot = parents
                .get_mut(child.value())
                .ok_or_else(|| format!("nœud n° {} introuvable", child.value()))?;
            if slot.replace(i).is_some() {
                return Err(format!("nœud n° {} placé sous deux parents", child.value()));
            }
        }
    }
    // Un parent au plus par nœud : une chaîne plus longue que le nombre de nœuds tourne en rond.
    let mut state = vec![0_u8; parents.len()];
    for start in 0..parents.len() {
        let mut path = Vec::new();
        let mut at = Some(start);
        while let Some(i) = at.filter(|i| state[*i] != 2) {
            if state[i] == 1 {
                return Err(format!("nœud n° {i} placé sous lui-même"));
            }
            state[i] = 1;
            path.push(i);
            at = parents[i];
        }
        for i in path {
            state[i] = 2;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::open_glb;

    /// Un triangle : 36 octets de positions, un accesseur, un maillage, deux nœuds.
    fn glb(edit: impl Fn(&str) -> String) -> Vec<u8> {
        let json = edit(
            r#"{"asset":{"version":"2.0"},"buffers":[{"byteLength":36}],
"bufferViews":[{"buffer":0,"byteLength":36}],
"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[0,0,0]}],
"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
"nodes":[{"children":[1]},{"mesh":0}],"scenes":[{"nodes":[0]}]}"#,
        );
        let mut json = json.into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut out = b"glTF\x02\0\0\0".to_vec();
        out.extend((12 + 8 + json.len() as u32 + 8 + 36).to_le_bytes());
        out.extend((json.len() as u32).to_le_bytes());
        out.extend(b"JSON");
        out.extend(json);
        out.extend(36_u32.to_le_bytes());
        out.extend(b"BIN\0");
        out.extend([0; 36]);
        out
    }

    #[test]
    fn a_damaged_model_is_refused_with_a_clear_message() {
        let intact = glb(str::to_owned);
        assert_eq!(open_glb(&intact).expect("modèle intact").nodes().len(), 2);
        for (from, to, expected) in [
            ("\"count\":3", "\"count\":4", "trop court"),
            ("\"count\":3", "\"count\":0", "aucun élément"),
            (
                "\"count\":3",
                "\"byteOffset\":18446744073709551615,\"count\":3",
                "trop court",
            ),
            ("\"POSITION\":0", "\"POSITION\":7", "introuvable"),
            ("\"VEC3\"", "\"SCALAR\"", "attendu"),
            ("36}],\n\"acc", "99}],\n\"acc", "hors du fichier"),
            ("{\"mesh\":0}", "{\"children\":[0]}", "sous lui-même"),
            ("\"children\":[1]", "\"children\":[1,1]", "deux parents"),
        ] {
            let err = open_glb(&glb(|json| {
                assert!(json.contains(from), "{from}");
                json.replacen(from, to, 1)
            }))
            .expect_err(to);
            assert!(err.contains(expected), "{to} : {err}");
        }
        let mut short = intact.clone();
        short[8..12].copy_from_slice(&5_u32.to_le_bytes());
        assert!(
            open_glb(&short).is_err(),
            "longueur plus courte que l'en-tête"
        );
        for len in 0..intact.len() {
            assert!(open_glb(&intact[..len]).is_err(), "coupé à {len} octets");
        }
    }
}
