//! Atlas de textures : plusieurs PNG regroupés dans une seule image (moins de fichiers, moins
//! de changements de texture au rendu, un seul appel de dessin pour tous ces sprites).
//!
//! Rangement par étagères (images triées par hauteur), marge de 2 pixels autour de chaque
//! image dont les bords sont recopiés (pas de fuite de couleur en filtrage linéaire). Les
//! scènes et prefabs sont réécrits : `Sprite.image` pointe vers l'atlas et `Sprite.region`
//! vers le rectangle de l'image (décalé si le sprite utilisait déjà une région).

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::PipeError;

/// Marge autour de chaque image dans l'atlas, en pixels.
pub const ATLAS_PADDING: u32 = 2;
/// Côté maximal d'un atlas.
pub const MAX_ATLAS_SIZE: u32 = 4096;
/// Côté maximal d'une image acceptée dans un atlas (les grandes images restent seules).
pub const MAX_ATLAS_ITEM: u32 = 512;

/// Atlas construit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Atlas {
    /// Largeur en pixels (puissance de deux).
    pub width: u32,
    /// Hauteur en pixels (puissance de deux).
    pub height: u32,
    /// Pixels RGBA.
    pub rgba: Vec<u8>,
    /// Rectangle `[x, y, largeur, hauteur]` de chaque image source.
    pub regions: BTreeMap<String, [u32; 4]>,
}

/// Table des régions écrite à côté de l'atlas (`<atlas>.json`), pour l'IA et les outils.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtlasTable {
    /// Version du format.
    pub version: u32,
    /// Image de l'atlas, relative au dossier des assets.
    pub image: String,
    /// Taille de l'atlas.
    pub size: [u32; 2],
    /// Régions par image source.
    pub regions: BTreeMap<String, [u32; 4]>,
}

/// Résultat de [`pack`] : largeur, hauteur de l'atlas et coin haut-gauche de chaque image.
pub type Packing = (u32, u32, Vec<(u32, u32)>);

/// Range des rectangles `(largeur, hauteur)` (marge comprise) dans le plus petit carré ou
/// rectangle en puissances de deux. Renvoie la taille et la position de chaque rectangle.
#[must_use]
pub fn pack(sizes: &[(u32, u32)], max_size: u32) -> Option<Packing> {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| {
        (
            std::cmp::Reverse(sizes[i].1),
            std::cmp::Reverse(sizes[i].0),
            i,
        )
    });
    let area: u64 = sizes
        .iter()
        .map(|&(w, h)| u64::from(w) * u64::from(h))
        .sum();
    let widest = sizes.iter().map(|s| s.0).max().unwrap_or(1);
    let mut side = 16_u32;
    while u64::from(side) * u64::from(side) < area || side < widest {
        side = side.checked_mul(2)?;
    }
    let mut candidates = Vec::new();
    let mut w = side;
    while w <= max_size {
        candidates.push((w, w / 2));
        candidates.push((w, w));
        w *= 2;
    }
    for (width, height) in candidates {
        if height == 0 || width < widest {
            continue;
        }
        let mut pos = vec![(0, 0); sizes.len()];
        let (mut x, mut y, mut shelf) = (0_u32, 0_u32, 0_u32);
        let mut ok = true;
        for &i in &order {
            let (rw, rh) = sizes[i];
            if x + rw > width {
                y += shelf;
                x = 0;
                shelf = 0;
            }
            if y + rh > height {
                ok = false;
                break;
            }
            pos[i] = (x, y);
            x += rw;
            shelf = shelf.max(rh);
        }
        if ok {
            return Some((width, height, pos));
        }
    }
    None
}

/// Construit un atlas à partir d'images RGBA `(nom, largeur, hauteur, pixels)`.
///
/// # Errors
/// Image trop grande ou atlas qui dépasserait [`MAX_ATLAS_SIZE`].
pub fn build_atlas(images: &[(String, u32, u32, Vec<u8>)]) -> Result<Atlas, PipeError> {
    let p = ATLAS_PADDING;
    let sizes: Vec<(u32, u32)> = images
        .iter()
        .map(|(_, w, h, _)| (w + 2 * p, h + 2 * p))
        .collect();
    let Some((width, height, positions)) = pack(&sizes, MAX_ATLAS_SIZE) else {
        return Err(PipeError::Invalid {
            what: "atlas".to_owned(),
            reason: format!(
                "{} images ne tiennent pas dans {MAX_ATLAS_SIZE}×{MAX_ATLAS_SIZE} ; répartir en plusieurs atlas",
                images.len()
            ),
        });
    };
    let mut rgba = vec![0_u8; width as usize * height as usize * 4];
    let mut regions = BTreeMap::new();
    for ((name, w, h, pixels), (px, py)) in images.iter().zip(positions) {
        let (w, h) = (*w, *h);
        // Copie avec bords recopiés dans la marge.
        for y in 0..h + 2 * p {
            for x in 0..w + 2 * p {
                let sx = x.saturating_sub(p).min(w - 1);
                let sy = y.saturating_sub(p).min(h - 1);
                let src = (sy as usize * w as usize + sx as usize) * 4;
                let dst = ((py + y) as usize * width as usize + (px + x) as usize) * 4;
                rgba[dst..dst + 4].copy_from_slice(&pixels[src..src + 4]);
            }
        }
        regions.insert(name.clone(), [px + p, py + p, w, h]);
    }
    Ok(Atlas {
        width,
        height,
        rgba,
        regions,
    })
}

/// Lit les PNG `paths` (relatifs à `assets`) et construit l'atlas.
///
/// # Errors
/// Image illisible, trop grande, ou atlas trop grand.
pub fn build_atlas_from_files(assets: &Path, paths: &[String]) -> Result<Atlas, PipeError> {
    let mut images = Vec::new();
    for rel in paths {
        let path = assets.join(rel);
        let img = image::open(&path)
            .map_err(|e| PipeError::Invalid {
                what: rel.clone(),
                reason: format!("image illisible : {e}"),
            })?
            .into_rgba8();
        let (w, h) = img.dimensions();
        if w > MAX_ATLAS_ITEM || h > MAX_ATLAS_ITEM {
            return Err(PipeError::Invalid {
                what: rel.clone(),
                reason: format!(
                    "image {w}×{h} trop grande pour un atlas (côté max {MAX_ATLAS_ITEM})"
                ),
            });
        }
        images.push((rel.clone(), w, h, img.into_raw()));
    }
    build_atlas(&images)
}

/// Encode l'atlas en PNG.
///
/// # Errors
/// Échec de l'encodeur.
pub fn atlas_png(atlas: &Atlas) -> Result<Vec<u8>, PipeError> {
    crate::encode_png(atlas.width, atlas.height, &atlas.rgba)
}

/// Réécrit les `Sprite` d'un JSON de scène ou de prefab pour utiliser l'atlas. Renvoie le
/// nombre de sprites modifiés.
pub fn rewrite_sprites(
    value: &mut Value,
    atlas_image: &str,
    regions: &BTreeMap<String, [u32; 4]>,
) -> usize {
    let mut count = 0;
    match value {
        Value::Object(map) => {
            if let Some(Value::Object(sprite)) = map.get_mut("Sprite")
                && let Some(Value::String(image)) = sprite.get("image")
                && let Some(&[ax, ay, aw, ah]) = regions.get(image.as_str())
            {
                let old = sprite
                    .get("region")
                    .and_then(|r| serde_json::from_value::<[u32; 4]>(r.clone()).ok());
                let region = match old {
                    Some([x, y, w, h]) => [ax + x, ay + y, w.min(aw), h.min(ah)],
                    None => [ax, ay, aw, ah],
                };
                sprite.insert("image".to_owned(), Value::String(atlas_image.to_owned()));
                sprite.insert("region".to_owned(), serde_json::json!(region));
                count += 1;
            }
            for v in map.values_mut() {
                count += rewrite_sprites(v, atlas_image, regions);
            }
        }
        Value::Array(items) => {
            for v in items {
                count += rewrite_sprites(v, atlas_image, regions);
            }
        }
        _ => {}
    }
    count
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use serde_json::json;

    #[test]
    fn packs_without_overlap() {
        let sizes = [(20, 20), (36, 12), (8, 8), (20, 40), (4, 4)];
        let (w, h, pos) = pack(&sizes, 4096).unwrap();
        assert!(w.is_power_of_two() && h.is_power_of_two());
        for i in 0..sizes.len() {
            assert!(pos[i].0 + sizes[i].0 <= w && pos[i].1 + sizes[i].1 <= h);
            for j in 0..i {
                let (a, b) = (pos[i], pos[j]);
                let overlap = a.0 < b.0 + sizes[j].0
                    && b.0 < a.0 + sizes[i].0
                    && a.1 < b.1 + sizes[j].1
                    && b.1 < a.1 + sizes[i].1;
                assert!(!overlap, "{i} et {j} se chevauchent");
            }
        }
    }

    #[test]
    fn atlas_keeps_pixels_and_rewrites_scene() {
        let red = [255, 0, 0, 255].repeat(4 * 4);
        let blue = [0, 0, 255, 255].repeat(8 * 2);
        let atlas =
            build_atlas(&[("a.png".into(), 4, 4, red), ("b.png".into(), 8, 2, blue)]).unwrap();
        let [x, y, w, h] = atlas.regions["b.png"];
        assert_eq!((w, h), (8, 2));
        let px = |x: u32, y: u32| &atlas.rgba[((y * atlas.width + x) * 4) as usize..][..4];
        assert_eq!(px(x, y), [0, 0, 255, 255]);
        assert_eq!(px(x - 1, y), [0, 0, 255, 255], "bord recopié");
        let mut scene = json!({"entities": [
            {"components": {"Sprite": {"image": "b.png", "region": [2, 0, 4, 2]}}},
            {"components": {"Sprite": {"image": "a.png"}}},
            {"components": {"Sprite": {"image": "autre.png"}}}
        ]});
        assert_eq!(rewrite_sprites(&mut scene, "atlas.png", &atlas.regions), 2);
        assert_eq!(
            scene["entities"][0]["components"]["Sprite"]["region"],
            json!([x + 2, y, 4, 2])
        );
        assert_eq!(
            scene["entities"][1]["components"]["Sprite"]["image"],
            json!("atlas.png")
        );
        assert_eq!(
            scene["entities"][2]["components"]["Sprite"]["image"],
            json!("autre.png")
        );
    }
}
