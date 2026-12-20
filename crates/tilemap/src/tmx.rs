//! Import des cartes Tiled (`.tmx`) et de leurs tilesets externes (`.tsx`).
//!
//! Pris en charge :
//! - orientations `orthogonal` → [`TileShape::Square`], `isometric` →
//!   [`TileShape::Isometric`], `hexagonal` avec `staggeraxis="y" staggerindex="odd"` →
//!   [`TileShape::HexPointy`] et `staggeraxis="x" staggerindex="odd"` →
//!   [`TileShape::HexFlat`] (les hexagones sont supposés réguliers : `hexsidelength` est
//!   ignoré) ;
//! - données `csv`, `base64` non compressé et XML (`<tile gid>`) ; la compression
//!   (zlib, gzip, zstd) est refusée avec une erreur qui dit de réenregistrer en CSV ;
//! - tileset intégré ou externe `.tsx` (lu relativement au `.tmx`), sans marge ni espacement,
//!   un seul tileset par calque ;
//! - calques dans des groupes (nom « groupe/calque ») ; les calques d'objets et d'images sont
//!   ignorés (avertissement).
//!
//! Les lignes Tiled (ligne 0 en haut) sont retournées (ligne 0 en bas). Pour les hexagones
//! pointe en haut, si la hauteur est paire, une ligne vide est ajoutée **en bas** (notre
//! ligne 0) pour que les lignes décalées restent les lignes impaires (avertissement).

use std::path::{Component, Path, PathBuf};

use base64::Engine as _;
use se_ecs::{TILE_FLIP_D, TILE_FLIP_H, TILE_FLIP_V, TileShape, Tilemap};

use crate::TilemapError;
use crate::xml::{self, Element};

/// Pixels Tiled par mètre utilisés par défaut (une tuile de 16 px = 1 m).
pub const DEFAULT_PIXELS_PER_METER: f32 = 16.0;

/// Options d'import.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TmxOptions {
    /// Pixels par mètre : `cell_size = tilewidth / pixels_per_meter`.
    pub pixels_per_meter: f32,
}

impl Default for TmxOptions {
    fn default() -> Self {
        Self {
            pixels_per_meter: DEFAULT_PIXELS_PER_METER,
        }
    }
}

/// Résultat d'un import Tiled.
#[derive(Debug, Clone, PartialEq)]
pub struct TmxImport {
    /// Un couple (nom du calque, tilemap) par calque de tuiles, dans l'ordre de Tiled (du
    /// fond vers l'avant). `Tilemap::tileset` est le chemin de l'image du tileset relatif au
    /// dossier du `.tmx`, avec des `/`.
    pub layers: Vec<(String, Tilemap)>,
    /// Ce qui a été ignoré ou adapté (calques d'objets, ligne ajoutée…).
    pub warnings: Vec<String>,
}

/// Importe un fichier `.tmx` (les `.tsx` externes sont lus relativement à lui).
///
/// # Errors
/// Lecture impossible, XML invalide ou fonctionnalité Tiled non prise en charge
/// ([`TilemapError::Tmx`] explique quoi changer dans Tiled).
pub fn import_tmx(path: &Path, options: &TmxOptions) -> Result<TmxImport, TilemapError> {
    let text = std::fs::read_to_string(path).map_err(|e| TilemapError::Io {
        path: path.display().to_string(),
        reason: e.to_string(),
    })?;
    let base = path.parent().unwrap_or_else(|| Path::new(""));
    import_impl(&text, base, &path.display().to_string(), options)
}

/// Importe le contenu d'un `.tmx` ; `base_dir` sert à trouver les `.tsx` externes.
///
/// # Errors
/// Comme [`import_tmx`].
pub fn import_tmx_str(
    xml: &str,
    base_dir: &Path,
    options: &TmxOptions,
) -> Result<TmxImport, TilemapError> {
    import_impl(xml, base_dir, "(texte .tmx)", options)
}

struct Tileset {
    first_gid: u32,
    name: String,
    tile_px: [u32; 2],
    columns: u32,
    image: String,
}

fn tmx_err(file: &str, reason: impl Into<String>) -> TilemapError {
    TilemapError::Tmx {
        file: file.to_owned(),
        reason: reason.into(),
    }
}

fn attr_u32(el: &Element, name: &str, file: &str) -> Result<u32, TilemapError> {
    let raw = el.attr(name).ok_or_else(|| {
        tmx_err(
            file,
            format!(
                "attribut « {name} » manquant sur <{}> ; attributs présents : {}",
                el.name,
                crate::error::format_list(el.attrs.iter().map(|(k, _)| k.as_str()))
            ),
        )
    })?;
    raw.trim().parse().map_err(|_| {
        tmx_err(
            file,
            format!(
                "<{}> : « {name} » = « {raw} » n'est pas un entier ≥ 0",
                el.name
            ),
        )
    })
}

fn attr_u32_or(el: &Element, name: &str, default: u32, file: &str) -> Result<u32, TilemapError> {
    if el.attr(name).is_some() {
        attr_u32(el, name, file)
    } else {
        Ok(default)
    }
}

/// Normalise un chemin relatif sans toucher au disque (`a/../b` → `b`), séparateurs `/`.
fn normalize(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.last().is_some_and(|p| p != "..") {
                    parts.pop();
                } else {
                    parts.push("..".to_owned());
                }
            }
            other => parts.push(other.as_os_str().to_string_lossy().into_owned()),
        }
    }
    parts.join("/")
}

fn read_tileset(
    el: &Element,
    first_gid: u32,
    rel_dir: &Path,
    file: &str,
) -> Result<Tileset, TilemapError> {
    let name = el.attr("name").unwrap_or("").to_owned();
    let tw = attr_u32(el, "tilewidth", file)?;
    let th = attr_u32(el, "tileheight", file)?;
    if tw == 0 || th == 0 {
        return Err(tmx_err(
            file,
            format!("tileset « {name} » : tuiles de taille 0"),
        ));
    }
    let spacing = attr_u32_or(el, "spacing", 0, file)?;
    let margin = attr_u32_or(el, "margin", 0, file)?;
    if spacing != 0 || margin != 0 {
        return Err(tmx_err(
            file,
            format!(
                "tileset « {name} » : marge {margin} px et espacement {spacing} px non pris en \
                 charge ; réexporte l'image sans marge ni espacement (0 et 0)"
            ),
        ));
    }
    let image = el.child("image").ok_or_else(|| {
        tmx_err(
            file,
            format!(
                "tileset « {name} » sans <image> : les collections d'images ne sont pas prises \
                 en charge, utilise un tileset fait d'une seule image"
            ),
        )
    })?;
    let source = image.attr("source").ok_or_else(|| {
        tmx_err(
            file,
            format!("tileset « {name} » : <image> sans attribut « source »"),
        )
    })?;
    let columns = match el.attr("columns") {
        Some(_) => attr_u32(el, "columns", file)?,
        None => attr_u32_or(image, "width", 0, file)? / tw,
    };
    if columns == 0 {
        return Err(tmx_err(
            file,
            format!(
                "tileset « {name} » : nombre de colonnes inconnu ou nul (attribut « columns »)"
            ),
        ));
    }
    Ok(Tileset {
        first_gid,
        name,
        tile_px: [tw, th],
        columns,
        image: normalize(&rel_dir.join(source)),
    })
}

fn decode_data(
    data: &Element,
    expected: usize,
    layer: &str,
    file: &str,
) -> Result<Vec<u32>, TilemapError> {
    if data.child("chunk").is_some() {
        return Err(tmx_err(
            file,
            format!(
                "calque « {layer} » : carte infinie (chunks) non prise en charge ; décoche \
                 « Infinie » dans les propriétés de la carte"
            ),
        ));
    }
    let gids: Vec<u32> = match data.attr("encoding") {
        Some("csv") => data
            .text
            .split(|c: char| c == ',' || c.is_whitespace())
            .filter(|s| !s.is_empty())
            .map(|s| {
                s.parse::<u32>().map_err(|_| {
                    tmx_err(
                        file,
                        format!("calque « {layer} » : valeur CSV « {s} » invalide"),
                    )
                })
            })
            .collect::<Result<_, _>>()?,
        Some("base64") => {
            match data.attr("compression") {
                None | Some("") => {}
                Some(c) => {
                    return Err(tmx_err(
                        file,
                        format!(
                            "calque « {layer} » : compression {c} non prise en charge ; \
                             réenregistre la carte en CSV (Carte > Propriétés > Format de \
                             calque de tuiles : CSV) ou en Base64 non compressé"
                        ),
                    ));
                }
            }
            let clean: String = data.text.chars().filter(|c| !c.is_whitespace()).collect();
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(clean.as_bytes())
                .map_err(|e| {
                    tmx_err(file, format!("calque « {layer} » : base64 invalide ({e})"))
                })?;
            if bytes.len() % 4 != 0 {
                return Err(tmx_err(
                    file,
                    format!(
                        "calque « {layer} » : {} octets décodés, pas un multiple de 4",
                        bytes.len()
                    ),
                ));
            }
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect()
        }
        None => data
            .children
            .iter()
            .filter(|c| c.name == "tile")
            .map(|t| attr_u32_or(t, "gid", 0, file))
            .collect::<Result<_, _>>()?,
        Some(other) => {
            return Err(tmx_err(
                file,
                format!(
                    "calque « {layer} » : encodage « {other} » inconnu ; valeurs prises en \
                     charge : csv, base64"
                ),
            ));
        }
    };
    if gids.len() != expected {
        return Err(tmx_err(
            file,
            format!(
                "calque « {layer} » : {} tuiles lues, attendu {expected}",
                gids.len()
            ),
        ));
    }
    Ok(gids)
}

struct Ctx<'a> {
    file: &'a str,
    shape: TileShape,
    map_w: u32,
    map_h: u32,
    cell_size: [f32; 2],
    tilesets: Vec<Tileset>,
    out: TmxImport,
}

const GID_FLAGS: u32 = 0xE000_0000;
const GID_HEX_ROT: u32 = 0x1000_0000;
const GID_MASK: u32 = 0x0FFF_FFFF;

impl Ctx<'_> {
    fn tileset_for(&self, gid: u32) -> Option<usize> {
        self.tilesets
            .iter()
            .enumerate()
            .filter(|(_, t)| t.first_gid <= gid)
            .max_by_key(|(_, t)| t.first_gid)
            .map(|(i, _)| i)
    }

    fn layer(&mut self, el: &Element, name: String) -> Result<(), TilemapError> {
        let file = self.file;
        let w = attr_u32_or(el, "width", self.map_w, file)?;
        let h = attr_u32_or(el, "height", self.map_h, file)?;
        let data = el
            .child("data")
            .ok_or_else(|| tmx_err(file, format!("calque « {name} » sans <data>")))?;
        let gids = decode_data(data, w as usize * h as usize, &name, file)?;
        // Tileset unique du calque.
        let mut used: Option<usize> = None;
        let mut hex_rot = false;
        for &gid in &gids {
            let id = gid & GID_MASK;
            hex_rot |= gid & GID_HEX_ROT != 0;
            if id == 0 {
                continue;
            }
            let Some(ts) = self.tileset_for(id) else {
                return Err(tmx_err(
                    file,
                    format!(
                        "calque « {name} » : tuile gid {id} sans tileset (premiers gid : {})",
                        crate::error::format_list(self.tilesets.iter().map(|t| t.first_gid))
                    ),
                ));
            };
            match used {
                Some(u) if u != ts => {
                    return Err(tmx_err(
                        file,
                        format!(
                            "calque « {name} » utilise deux tilesets (« {} » et « {} ») ; un \
                             seul tileset par calque est pris en charge : déplace les tuiles \
                             de « {} » sur un autre calque",
                            self.tilesets[u].name, self.tilesets[ts].name, self.tilesets[ts].name
                        ),
                    ));
                }
                _ => used = Some(ts),
            }
        }
        if hex_rot {
            self.out.warnings.push(format!(
                "calque « {name} » : rotations hexagonales de 120° ignorées"
            ));
        }
        let ts = match used.or(if self.tilesets.is_empty() {
            None
        } else {
            Some(0)
        }) {
            Some(i) => &self.tilesets[i],
            None => return Err(tmx_err(file, "la carte ne déclare aucun <tileset>")),
        };
        // Hexagones pointus de hauteur paire : une ligne vide en bas (ligne 0) garde la parité.
        let pad = self.shape == TileShape::HexPointy && h % 2 == 0;
        let out_h = if pad { h + 1 } else { h };
        if pad {
            self.out.warnings.push(format!(
                "calque « {name} » : hauteur paire ({h}) en hexagonal, une ligne vide ajoutée \
                 en bas (hauteur {out_h}) pour garder les lignes impaires décalées"
            ));
        }
        let mut tiles = vec![0u32; w as usize * out_h as usize];
        for ty in 0..h {
            let y = out_h - 1 - ty;
            for x in 0..w {
                let gid = gids[ty as usize * w as usize + x as usize];
                let id = gid & GID_MASK;
                if id == 0 {
                    continue;
                }
                let flags = gid & GID_FLAGS;
                let value = (id - ts.first_gid + 1) | flags;
                tiles[y as usize * w as usize + x as usize] = value;
            }
        }
        debug_assert_eq!(GID_FLAGS, TILE_FLIP_H | TILE_FLIP_V | TILE_FLIP_D);
        let map = Tilemap {
            shape: self.shape,
            width: w,
            height: out_h,
            cell_size: self.cell_size,
            tileset: ts.image.clone(),
            tile_px: ts.tile_px,
            columns: ts.columns,
            tiles,
            ..Tilemap::default()
        };
        self.out.layers.push((name, map));
        Ok(())
    }

    fn children(&mut self, el: &Element, prefix: &str, depth: usize) -> Result<(), TilemapError> {
        if depth > 16 {
            return Err(tmx_err(
                self.file,
                "groupes de calques trop imbriqués (plus de 16)",
            ));
        }
        for (i, child) in el.children.iter().enumerate() {
            let name = format!(
                "{prefix}{}",
                child
                    .attr("name")
                    .map_or_else(|| format!("{}{i}", child.name), str::to_owned)
            );
            match child.name.as_str() {
                "layer" => self.layer(child, name)?,
                "group" => self.children(child, &format!("{name}/"), depth + 1)?,
                "objectgroup" | "imagelayer" => self.out.warnings.push(format!(
                    "calque « {name} » ({}) ignoré : seuls les calques de tuiles sont importés",
                    child.name
                )),
                _ => {}
            }
        }
        Ok(())
    }
}

fn import_impl(
    text: &str,
    base_dir: &Path,
    file: &str,
    options: &TmxOptions,
) -> Result<TmxImport, TilemapError> {
    let ppm = options.pixels_per_meter;
    if !(ppm.is_finite() && ppm > 0.0) {
        return Err(tmx_err(
            file,
            format!("pixels_per_meter = {ppm} : doit être > 0"),
        ));
    }
    let root = xml::parse(text, file)?;
    if root.name != "map" {
        return Err(tmx_err(
            file,
            format!(
                "élément racine <{}> : un .tmx commence par <map>",
                root.name
            ),
        ));
    }
    if root.attr("infinite") == Some("1") {
        return Err(tmx_err(
            file,
            "carte infinie non prise en charge ; décoche « Infinie » dans les propriétés de la \
             carte",
        ));
    }
    let orientation = root.attr("orientation").unwrap_or("orthogonal");
    let shape = match orientation {
        "orthogonal" => TileShape::Square,
        "isometric" => TileShape::Isometric,
        "hexagonal" => {
            let axis = root.attr("staggeraxis").unwrap_or("y");
            let index = root.attr("staggerindex").unwrap_or("odd");
            match (axis, index) {
                ("y", "odd") => TileShape::HexPointy,
                ("x", "odd") => TileShape::HexFlat,
                _ => {
                    return Err(tmx_err(
                        file,
                        format!(
                            "hexagonal staggeraxis=« {axis} » staggerindex=« {index} » non pris \
                             en charge ; combinaisons acceptées : staggeraxis y + staggerindex \
                             odd (pointe en haut), staggeraxis x + staggerindex odd (à plat)"
                        ),
                    ));
                }
            }
        }
        other => {
            return Err(tmx_err(
                file,
                format!(
                    "orientation « {other} » non prise en charge ; valeurs acceptées : \
                     orthogonal, isometric, hexagonal"
                ),
            ));
        }
    };
    let map_w = attr_u32(&root, "width", file)?;
    let map_h = attr_u32(&root, "height", file)?;
    let tw = attr_u32(&root, "tilewidth", file)?;
    let th = attr_u32(&root, "tileheight", file)?;
    #[allow(clippy::cast_precision_loss)]
    let cell_size = [tw as f32 / ppm, th as f32 / ppm];

    let mut tilesets = Vec::new();
    for ts in root.children.iter().filter(|c| c.name == "tileset") {
        let first_gid = attr_u32(ts, "firstgid", file)?;
        if let Some(source) = ts.attr("source") {
            let path: PathBuf = base_dir.join(source);
            let tsx_file = path.display().to_string();
            let text = std::fs::read_to_string(&path).map_err(|e| TilemapError::Io {
                path: tsx_file.clone(),
                reason: format!("{e} (tileset externe référencé par le .tmx)"),
            })?;
            let tsx = xml::parse(&text, &tsx_file)?;
            if tsx.name != "tileset" {
                return Err(tmx_err(
                    &tsx_file,
                    format!(
                        "élément racine <{}> : un .tsx commence par <tileset>",
                        tsx.name
                    ),
                ));
            }
            let rel_dir = Path::new(source).parent().unwrap_or_else(|| Path::new(""));
            tilesets.push(read_tileset(&tsx, first_gid, rel_dir, &tsx_file)?);
        } else {
            tilesets.push(read_tileset(ts, first_gid, Path::new(""), file)?);
        }
    }

    let mut ctx = Ctx {
        file,
        shape,
        map_w,
        map_h,
        cell_size,
        tilesets,
        out: TmxImport {
            layers: Vec::new(),
            warnings: Vec::new(),
        },
    };
    ctx.children(&root, "", 0)?;
    if ctx.out.layers.is_empty() {
        return Err(tmx_err(
            file,
            "aucun calque de tuiles (<layer>) dans la carte",
        ));
    }
    Ok(ctx.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cell_center, tile_quads, validate};

    fn data_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data")
    }

    #[test]
    fn orthogonal_with_external_tsx() {
        let imp = import_tmx(&data_dir().join("village.tmx"), &TmxOptions::default()).unwrap();
        assert_eq!(imp.layers.len(), 2);
        let (name, map) = &imp.layers[0];
        assert_eq!(name, "sol");
        assert_eq!(map.shape, TileShape::Square);
        assert_eq!((map.width, map.height), (4, 3));
        assert_eq!(map.cell_size, [1.0, 1.0]);
        assert_eq!(map.tileset, "tiles/village.png");
        assert_eq!(map.columns, 4);
        validate(map).unwrap();
        // Ligne du haut dans Tiled (1,2,3,4) → notre ligne 2.
        assert_eq!(&map.tiles[8..12], &[1, 2, 3, 4]);
        // Ligne du bas dans Tiled (9,10,11,12) → notre ligne 0.
        assert_eq!(&map.tiles[0..4], &[9, 10, 11, 12]);
        // Calque « deco » dans un groupe, avec retournement horizontal.
        let (name, deco) = &imp.layers[1];
        assert_eq!(name, "decor/arbres");
        assert_eq!(deco.tiles[0], 5 | TILE_FLIP_H);
        assert!(imp.warnings.iter().any(|w| w.contains("spawns")));
        assert_eq!(tile_quads(deco, (64, 32)).len(), 1);
    }

    const ISO: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" orientation="isometric" width="2" height="2" tilewidth="32" tileheight="16" infinite="0">
 <tileset firstgid="10" name="iso" tilewidth="32" tileheight="32" tilecount="4" columns="2">
  <image source="iso.png" width="64" height="64"/>
 </tileset>
 <layer id="1" name="sol" width="2" height="2">
  <data encoding="base64">CgAAAAsAAAAMAAAAAAAAAA==</data>
 </layer>
</map>"#;

    #[test]
    fn isometric_base64_embedded_tileset() {
        let imp = import_tmx_str(ISO, Path::new("maps"), &TmxOptions::default()).unwrap();
        let map = &imp.layers[0].1;
        assert_eq!(map.shape, TileShape::Isometric);
        assert_eq!(map.cell_size, [2.0, 1.0]);
        assert_eq!(map.tile_px, [32, 32]);
        assert_eq!(map.tileset, "iso.png");
        // Tiled : ligne haute (10, 11), ligne basse (12, 0). firstgid 10 → tuiles 1, 2, 3.
        assert_eq!(map.tiles, vec![3, 0, 1, 2]);
        // Tile Tiled (0,0) = coin haut du losange = notre (0, 1).
        let top = cell_center(map, 0, 1);
        let (_, max) = crate::map_bounds(map);
        assert!((top.y - (max.y - 0.5)).abs() < 1e-6 && (top.x - max.x * 0.5).abs() < 1e-6);
    }

    const HEX: &str = r#"<map orientation="hexagonal" width="2" height="2" tilewidth="16" tileheight="16" hexsidelength="8" staggeraxis="y" staggerindex="odd">
 <tileset firstgid="1" name="hex" tilewidth="16" tileheight="16" columns="4"><image source="hex.png" width="64" height="16"/></tileset>
 <layer name="l" width="2" height="2"><data encoding="csv">1,2,
3,4</data></layer>
</map>"#;

    #[test]
    fn hexagonal_pointy_and_flat() {
        let imp = import_tmx_str(HEX, Path::new(""), &TmxOptions::default()).unwrap();
        let map = &imp.layers[0].1;
        assert_eq!(map.shape, TileShape::HexPointy);
        // Hauteur paire : une ligne vide ajoutée en bas.
        assert_eq!(map.height, 3);
        assert!(imp.warnings.iter().any(|w| w.contains("ligne vide")));
        // Tiled ligne 1 (impaire, décalée) = (3,4) → notre ligne 1 (impaire, décalée).
        assert_eq!(map.tiles, vec![0, 0, 3, 4, 1, 2]);

        let flat = HEX.replace("staggeraxis=\"y\"", "staggeraxis=\"x\"");
        let imp = import_tmx_str(&flat, Path::new(""), &TmxOptions::default()).unwrap();
        let map = &imp.layers[0].1;
        assert_eq!(map.shape, TileShape::HexFlat);
        assert_eq!(map.tiles, vec![3, 4, 1, 2]);

        let even = HEX.replace("staggerindex=\"odd\"", "staggerindex=\"even\"");
        let err = import_tmx_str(&even, Path::new(""), &TmxOptions::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("staggerindex odd"), "{err}");
    }

    #[test]
    fn readable_errors() {
        let zlib = ISO.replace(
            "encoding=\"base64\"",
            "encoding=\"base64\" compression=\"zlib\"",
        );
        let err = import_tmx_str(&zlib, Path::new(""), &TmxOptions::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("zlib") && err.contains("CSV"), "{err}");

        let two = HEX.replace(
            "<layer",
            r#"<tileset firstgid="3" name="autre" tilewidth="16" tileheight="16" columns="2"><image source="b.png"/></tileset><layer"#,
        );
        let err = import_tmx_str(&two, Path::new(""), &TmxOptions::default())
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("deux tilesets") && err.contains("autre"),
            "{err}"
        );

        let err = import_tmx_str(
            &ISO.replace("isometric", "staggered"),
            Path::new(""),
            &TmxOptions::default(),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("orthogonal, isometric, hexagonal"), "{err}");

        let err = import_tmx(Path::new("/nope/x.tmx"), &TmxOptions::default()).unwrap_err();
        assert!(matches!(err, TilemapError::Io { .. }));
    }

    #[test]
    fn normalize_paths() {
        assert_eq!(normalize(Path::new("a/../b/./c.png")), "b/c.png");
        assert_eq!(normalize(Path::new("../x.png")), "../x.png");
    }
}
