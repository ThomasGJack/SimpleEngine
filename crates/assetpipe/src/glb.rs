//! Textures de couleur d'un `.glb` recompressées en KTX2 (phase 134).
//!
//! Le fichier garde son nom, ses maillages et ses animations : seules les images PNG lues
//! comme couleur de base par ses matériaux deviennent des KTX2 (`image/ktx2`), avec leurs
//! images de moitié en moitié pour le streaming. Un tel `.glb` est destiné au jeu
//! construit, pas à Blender.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::PipeError;
use crate::textures::{
    CompressedTexture, TextureMode, TextureTarget, TextureUsage, describe, encode_png_bytes,
    should_compress,
};

const MAGIC: &[u8; 4] = b"glTF";
const CHUNK_JSON: u32 = 0x4E4F_534A;
const CHUNK_BIN: u32 = 0x004E_4942;

/// JSON et données binaires d'un `.glb`, ou `None` s'il ne suit pas la forme habituelle.
fn split(bytes: &[u8]) -> Option<(Value, &[u8])> {
    let word = |at: usize| -> Option<u32> {
        let b: [u8; 4] = bytes.get(at..at.checked_add(4)?)?.try_into().ok()?;
        Some(u32::from_le_bytes(b))
    };
    if bytes.get(..4)? != MAGIC || word(4)? != 2 || word(16)? != CHUNK_JSON {
        return None;
    }
    let json_end = 20_usize.checked_add(word(12)? as usize)?;
    let json = serde_json::from_slice(bytes.get(20..json_end)?).ok()?;
    if word(json_end + 4)? != CHUNK_BIN {
        return None;
    }
    let start = json_end + 8;
    let end = start.checked_add(word(json_end)? as usize)?;
    Some((json, bytes.get(start..end)?))
}

fn join(json: &Value, bin: &[u8]) -> Result<Vec<u8>, PipeError> {
    let too_big = |_| PipeError::Invalid {
        what: ".glb".to_owned(),
        reason: "fichier de plus de 4 Go".to_owned(),
    };
    let mut text = serde_json::to_vec(json).map_err(|e| PipeError::Invalid {
        what: ".glb".to_owned(),
        reason: e.to_string(),
    })?;
    text.resize(text.len().next_multiple_of(4), b' ');
    let total = 12 + 8 + text.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(MAGIC);
    for v in [2, u32::try_from(total).map_err(too_big)?] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for (kind, chunk) in [(CHUNK_JSON, text.as_slice()), (CHUNK_BIN, bin)] {
        let len = u32::try_from(chunk.len()).map_err(too_big)?;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&kind.to_le_bytes());
        out.extend_from_slice(chunk);
    }
    Ok(out)
}

fn index(value: Option<&Value>) -> Option<usize> {
    usize::try_from(value?.as_u64()?).ok()
}

/// Images lues comme couleur de base, et seulement ainsi.
fn color_images(json: &Value) -> BTreeSet<usize> {
    let list = |name: &str| {
        json.get(name)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    let textures: Vec<Option<usize>> = list("textures").map(|t| index(t.get("source"))).collect();
    let image = |slot: Option<&Value>| {
        let texture = index(slot?.get("index"))?;
        textures.get(texture).copied().flatten()
    };
    let mut colors = BTreeSet::new();
    let mut others = BTreeSet::new();
    for m in list("materials") {
        let pbr = m.get("pbrMetallicRoughness");
        colors.extend(image(pbr.and_then(|p| p.get("baseColorTexture"))));
        others.extend(image(pbr.and_then(|p| p.get("metallicRoughnessTexture"))));
        for name in ["normalTexture", "occlusionTexture"] {
            others.extend(image(m.get(name)));
        }
    }
    &colors - &others
}

/// Recompresse les textures de couleur de `bytes` pour `target`. Renvoie le fichier, ou
/// `None` s'il n'y a rien à convertir.
///
/// # Errors
/// Image PNG illisible.
pub fn compress_glb(
    bytes: &[u8],
    mode: TextureMode,
    target: TextureTarget,
) -> Result<Option<Vec<u8>>, PipeError> {
    let Some((mut json, bin)) = split(bytes) else {
        return Ok(None);
    };
    let view_of = |json: &Value, image: usize| {
        let image = json.get("images")?.get(image)?;
        (image.get("mimeType")?.as_str()? == "image/png").then_some(())?;
        index(image.get("bufferView"))
    };
    let Some(views) = json.get("bufferViews").and_then(Value::as_array).cloned() else {
        return Ok(None);
    };
    // Données de chaque vue, dans l'unique tampon interne.
    let mut data: Vec<Vec<u8>> = Vec::with_capacity(views.len());
    for view in &views {
        let start = index(view.get("byteOffset")).unwrap_or(0);
        let slice = index(view.get("byteLength"))
            .and_then(|len| bin.get(start..start.checked_add(len)?))
            .filter(|_| index(view.get("buffer")) == Some(0));
        let Some(slice) = slice else {
            return Ok(None);
        };
        data.push(slice.to_vec());
    }
    let mut changed = false;
    for image in color_images(&json) {
        let Some(view) = view_of(&json, image) else {
            continue;
        };
        let Some(slot) = data.get_mut(view) else {
            continue;
        };
        let size = image::load_from_memory(slot)
            .map_err(|e| PipeError::Invalid {
                what: format!("texture n° {image} du .glb"),
                reason: format!("image illisible : {e}"),
            })
            .map(|i| (i.width(), i.height()))?;
        // Les textures d'un modèle 3D sont toujours lues en linéaire.
        if !should_compress(mode, size.0, size.1, true) {
            continue;
        }
        (*slot, _) = encode_png_bytes(slot, target, TextureUsage::Color, true)?;
        changed = true;
        if let Some(entry) = json.get_mut("images").and_then(|i| i.get_mut(image)) {
            entry["mimeType"] = json!(se_render::KTX2_MIME);
        }
    }
    if !changed {
        return Ok(None);
    }
    let mut out = Vec::with_capacity(bin.len());
    if let Some(list) = json.get_mut("bufferViews").and_then(Value::as_array_mut) {
        for (view, bytes) in list.iter_mut().zip(&data) {
            // Alignement large : il convient à tous les types d'accesseur.
            out.resize(out.len().next_multiple_of(16), 0);
            view["byteOffset"] = json!(out.len());
            view["byteLength"] = json!(bytes.len());
            out.extend_from_slice(bytes);
        }
    }
    out.resize(out.len().next_multiple_of(4), 0);
    if let Some(buffer) = json.get_mut("buffers").and_then(|b| b.get_mut(0)) {
        buffer["byteLength"] = json!(out.len());
    }
    join(&json, &out).map(Some)
}

/// Bilan des textures que [`compress_glb`] a converties entre `before` et `after`.
#[must_use]
pub fn describe_glb(rel: &str, before: &[u8], after: &[u8]) -> Vec<CompressedTexture> {
    let images = |bytes: &[u8]| -> Option<Vec<Vec<u8>>> {
        let (json, bin) = split(bytes)?;
        let views = json.get("bufferViews")?;
        json.get("images")?
            .as_array()?
            .iter()
            .map(|image| {
                let view = views.get(index(image.get("bufferView"))?)?;
                let start = index(view.get("byteOffset")).unwrap_or(0);
                let end = start.checked_add(index(view.get("byteLength"))?)?;
                bin.get(start..end).map(<[u8]>::to_vec)
            })
            .collect()
    };
    let (before, after) = (images(before), images(after));
    before
        .into_iter()
        .flatten()
        .zip(after.into_iter().flatten())
        .enumerate()
        .filter(|(_, (old, new))| old != new)
        .filter_map(|(i, (old, new))| {
            let done = describe(&format!("{rel}, texture n° {i}"), old.len() as u64, &new).ok()?;
            Some(CompressedTexture {
                output: rel.to_owned(),
                ..done
            })
        })
        .collect()
}
