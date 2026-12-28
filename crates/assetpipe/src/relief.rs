//! Vrai creux d'une matière de `.glb` : une image de hauteur est rangée dans l'alpha de son image
//! de rugosité, et sa profondeur dans `extras.se_relief`.
//!
//! Sans image de hauteur, elle est retrouvée à partir de la normal map : la surface dont les pentes
//! sont les plus proches de celles de l'image (Frankot et Chellappa, 1988), qui se répète comme elle.

use std::f32::consts::TAU;

use image::imageops::{FilterType, resize};
use image::{GrayImage, Luma, RgbImage, RgbaImage};
use se_render::{MaterialMaps, ModelData, UvPlace};
use serde_json::{Value, json};

use crate::glb::{index, join, split};
use crate::{PipeError, encode_png};

/// Côté le plus grand d'une hauteur retrouvée.
const LARGEST: u32 = 1024;

/// Ce que [`carve_glb`] a fait.
#[derive(Debug, Clone, PartialEq)]
pub struct Carved {
    /// Le nouveau fichier.
    pub bytes: Vec<u8>,
    /// Matière creusée.
    pub material: String,
    /// Hauteur rangée dans le fichier : blanc au ras du maillage, noir au fond. `None` si elle
    /// n'a pas changé.
    pub height: Option<GrayImage>,
    /// Côté de l'image posée sur le modèle, en mètres.
    pub meters: f32,
}

fn invalid(what: &str, reason: impl Into<String>) -> PipeError {
    PipeError::Invalid {
        what: what.to_owned(),
        reason: reason.into(),
    }
}

/// Transformée de Fourier sur place ; la longueur est une puissance de deux.
fn fft(line: &mut [[f32; 2]], inverse: bool) {
    let n = line.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            line.swap(i, j);
        }
    }
    let mut size = 2;
    while size <= n {
        let step = TAU / size as f32 * if inverse { 1.0 } else { -1.0 };
        let turns: Vec<(f32, f32)> = (0..size / 2).map(|k| (step * k as f32).sin_cos()).collect();
        for block in line.chunks_exact_mut(size) {
            let (low, high) = block.split_at_mut(size / 2);
            for ((a, b), (s, c)) in low.iter_mut().zip(high).zip(&turns) {
                let t = [b[0] * c - b[1] * s, b[0] * s + b[1] * c];
                *b = [a[0] - t[0], a[1] - t[1]];
                *a = [a[0] + t[0], a[1] + t[1]];
            }
        }
        size *= 2;
    }
}

/// La même sur une image : ses lignes, puis ses colonnes.
fn fft_2d(data: &mut [[f32; 2]], width: usize, inverse: bool) {
    for line in data.chunks_exact_mut(width) {
        fft(line, inverse);
    }
    let height = data.len() / width;
    let mut column = vec![[0.0; 2]; height];
    for x in 0..width {
        for (y, c) in column.iter_mut().enumerate() {
            *c = data[y * width + x];
        }
        fft(&mut column, inverse);
        for (y, c) in column.iter().enumerate() {
            data[y * width + x] = *c;
        }
    }
}

/// Hauteurs étirées de 0 (le plus creux) à 255 (le plus haut), quelques pixels isolés exclus.
/// `None` : surface plate.
fn stretched(heights: &[f32], width: u32, height: u32) -> Option<GrayImage> {
    let mut sorted = heights.to_vec();
    sorted.sort_unstable_by(f32::total_cmp);
    let rare = sorted.len() / 200;
    let (low, high) = (*sorted.get(rare)?, *sorted.iter().rev().nth(rare)?);
    if high - low < 1e-4 {
        return None;
    }
    let grey = heights
        .iter()
        .map(|h| ((h - low) / (high - low) * 255.0).round() as u8)
        .collect();
    GrayImage::from_raw(width, height, grey)
}

/// Hauteur d'une normal map glTF (vert vers le haut). `None` : elle est plate.
#[must_use]
pub fn height_from_normals(normals: &RgbImage) -> Option<GrayImage> {
    let side = |n: u32| (n.min(LARGEST) + 1).next_power_of_two() / 2;
    let (w, h) = (side(normals.width()), side(normals.height()));
    if w < 4 || h < 4 {
        return None;
    }
    let normals = resize(normals, w, h, FilterType::Triangle);
    // Pentes vers la droite et vers le bas de l'image : partie réelle et partie imaginaire, une
    // seule transformée pour les deux.
    let mut data: Vec<[f32; 2]> = (normals.pixels())
        .map(|p| {
            let [x, y, z] = p.0.map(|c| f32::from(c) / 127.5 - 1.0);
            let z = z.max(0.05);
            [-x / z, y / z]
        })
        .collect();
    let (w, h) = (w as usize, h as usize);
    fft_2d(&mut data, w, false);
    let wave = |k: usize, n: usize| {
        let k = if k > n / 2 {
            k as f32 - n as f32
        } else {
            k as f32
        };
        TAU * k / n as f32
    };
    let mut out = vec![[0.0; 2]; data.len()];
    for y in 0..h {
        for x in 0..w {
            let (wx, wy) = (wave(x, w), wave(y, h));
            let power = wx * wx + wy * wy;
            if power == 0.0 {
                continue;
            }
            // Sépare les deux transformées par symétrie.
            let a = data[y * w + x];
            let b = data[(h - y) % h * w + (w - x) % w];
            let p = [(a[0] + b[0]) / 2.0, (a[1] - b[1]) / 2.0];
            let q = [(a[1] + b[1]) / 2.0, (b[0] - a[0]) / 2.0];
            let sum = [wx * p[0] + wy * q[0], wx * p[1] + wy * q[1]];
            // Divise par i : la hauteur est l'intégrale de la pente.
            out[y * w + x] = [sum[1] / power, -sum[0] / power];
        }
    }
    fft_2d(&mut out, w, true);
    let scale = 1.0 / out.len() as f32;
    let heights: Vec<f32> = out.iter().map(|c| c[0] * scale).collect();
    stretched(&heights, w as u32, h as u32)
}

/// Côté réel de l'image qui portera la hauteur sur la matière `material`, en mètres.
fn image_side(model: &ModelData, material: usize) -> f32 {
    let (mut real, mut flat) = (0.0_f64, 0.0_f64);
    let maps = model.materials.get(material).map(|m| m.maps);
    let place = maps.map_or_else(UvPlace::default, |m| {
        (m.surface.or(m.normal)).map_or(m.color_place, |map| map.place)
    });
    for mesh in model.meshes.iter().filter(|m| m.material == material) {
        for corners in mesh.indices.as_chunks::<3>().0 {
            let corner = |i: u32| {
                let vertex = mesh.vertices.get(i as usize)?;
                let second = mesh.detail.get(i as usize).filter(|_| place.set == 1);
                let uv = place.apply(second.map_or(vertex.uv, |d| d.uv));
                Some((vertex.position.map(f64::from), uv.map(f64::from)))
            };
            let [Some(a), Some(b), Some(c)] = corners.map(corner) else {
                continue;
            };
            let edge = |p: &[f64; 3]| -> [f64; 3] { std::array::from_fn(|i| p[i] - a.0[i]) };
            let (u, v) = (edge(&b.0), edge(&c.0));
            let cross = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            real += cross.iter().map(|c| c * c).sum::<f64>().sqrt();
            flat += ((b.1[0] - a.1[0]) * (c.1[1] - a.1[1]) - (b.1[1] - a.1[1]) * (c.1[0] - a.1[0]))
                .abs();
        }
    }
    if flat > 1e-12 {
        (real / flat).sqrt() as f32
    } else {
        0.0
    }
}

/// Image d'une texture du fichier, en mémoire.
fn picture(json: &Value, bin: &[u8], slot: Option<&Value>) -> Option<Result<RgbaImage, PipeError>> {
    let texture = json.get("textures")?.get(index(slot?.get("index"))?)?;
    let image = json.get("images")?.get(index(texture.get("source"))?)?;
    let view = json
        .get("bufferViews")?
        .get(index(image.get("bufferView"))?)?;
    let start = index(view.get("byteOffset")).unwrap_or(0);
    let end = start.checked_add(index(view.get("byteLength"))?)?;
    let bytes = bin.get(start..end)?;
    Some(
        image::load_from_memory(bytes)
            .map(|i| i.to_rgba8())
            .map_err(|e| invalid("texture du .glb", format!("image illisible : {e}"))),
    )
}

/// Ajoute `value` à la liste `name` du fichier et renvoie son numéro.
fn push(json: &mut Value, name: &str, value: Value) -> Result<usize, PipeError> {
    let list = json
        .as_object_mut()
        .map(|o| o.entry(name).or_insert_with(|| json!([])))
        .and_then(Value::as_array_mut)
        .ok_or_else(|| invalid(".glb", format!("liste « {name} » invalide")))?;
    list.push(value);
    Ok(list.len() - 1)
}

/// Creuse une matière d'un `.glb` de `depth` mètres. `material` vide : la seule du fichier.
/// `height` : blanc en haut, noir au fond ; sans elle, la hauteur vient de la normal map.
/// Une matière déjà creusée garde sa hauteur si aucune n'est donnée. `depth` nul : retire le creux.
///
/// # Errors
/// Fichier ou matière introuvable, matière sans image, creux trop profond pour la taille de l'image.
pub fn carve_glb(
    bytes: &[u8],
    material: &str,
    height: Option<&GrayImage>,
    depth: f32,
) -> Result<Carved, PipeError> {
    let (mut json, bin) =
        split(bytes).ok_or_else(|| invalid(".glb", "forme inconnue, glTF binaire attendu"))?;
    let names: Vec<String> = (json.get("materials").and_then(Value::as_array).into_iter())
        .flatten()
        .enumerate()
        .map(|(i, m)| {
            let name = m.get("name").and_then(Value::as_str);
            name.map_or_else(|| format!("matière {i}"), str::to_owned)
        })
        .collect();
    let at = if material.is_empty() && names.len() == 1 {
        0
    } else {
        (names.iter().position(|n| n == material)).ok_or_else(|| PipeError::Missing {
            what: "matière du modèle".to_owned(),
            path: material.to_owned(),
            hint: format!("matières : {}", names.join(", ")),
        })?
    };
    let label = format!("matière « {} »", names[at]);
    let model =
        ModelData::from_glb_bytes(bytes, "modèle").map_err(|e| invalid(".glb", e.to_string()))?;
    let meters = image_side(&model, at);
    let done = |json: &Value, bin: &[u8], height| {
        Ok(Carved {
            bytes: join(json, bin)?,
            material: names[at].clone(),
            height,
            meters,
        })
    };
    if depth <= 0.0 {
        if let Some(extras) = json["materials"][at]
            .get_mut("extras")
            .and_then(Value::as_object_mut)
        {
            extras.remove("se_relief");
        }
        return done(&json, bin, None);
    }
    if meters <= 0.0 {
        return Err(invalid(
            &label,
            "aucune coordonnée de texture : déplier le modèle (UV) avant de le creuser",
        ));
    }
    let share = depth / meters;
    if !share.is_finite() || share > MaterialMaps::DEEPEST {
        return Err(invalid(
            &label,
            format!(
                "creux de {depth} m trop profond : l'image couvre {meters:.2} m, {:.3} m au plus",
                meters * MaterialMaps::DEEPEST
            ),
        ));
    }
    // Matière déjà creusée, sans nouvelle hauteur : seule la profondeur change.
    if let (None, Some(known)) = (
        height,
        json["materials"][at].pointer_mut("/extras/se_relief"),
    ) {
        *known = json!(share);
        return done(&json, bin, None);
    }
    let entry = json["materials"][at].clone();
    if entry.get("alphaMode").is_some_and(|m| m != "OPAQUE") {
        return Err(invalid(&label, "une matière transparente ne se creuse pas"));
    }
    let pbr = entry.get("pbrMetallicRoughness");
    let color = pbr.and_then(|p| p.get("baseColorTexture"));
    let rough = pbr.and_then(|p| p.get("metallicRoughnessTexture"));
    let normal = entry.get("normalTexture");
    let found;
    let height = if let Some(height) = height {
        let heights: Vec<f32> = height.pixels().map(|p| f32::from(p.0[0])).collect();
        found = stretched(&heights, height.width(), height.height())
            .ok_or_else(|| invalid("image de hauteur", "elle est unie : aucun creux à montrer"))?;
        &found
    } else {
        let normals = picture(&json, bin, normal).ok_or_else(|| {
            invalid(
                &label,
                "ni image de hauteur donnée, ni normal map dans le fichier pour la retrouver",
            )
        })??;
        let normals = image::DynamicImage::ImageRgba8(normals).to_rgb8();
        found = height_from_normals(&normals)
            .ok_or_else(|| invalid(&label, "normal map plate : donner une image de hauteur"))?;
        &found
    };
    // La hauteur suit la pose de l'image de rugosité ; sans elle, celle du relief ou de la couleur.
    let shade = entry.get("occlusionTexture");
    let slot = rough
        .or(shade)
        .or(normal)
        .or(color)
        .cloned()
        .unwrap_or(json!({}));
    let mut surface = match picture(&json, bin, rough) {
        Some(image) => image?,
        // Blanc : la rugosité et le métal de la matière restent les mêmes.
        None => RgbaImage::from_pixel(height.width(), height.height(), image::Rgba([255; 4])),
    };
    let (w, h) = (
        surface.width().max(height.width()),
        surface.height().max(height.height()),
    );
    if (w, h) != surface.dimensions() {
        // L'alpha est remplacé ensuite : sans lui, le redimensionnement ne mélange que les couleurs.
        surface.pixels_mut().for_each(|p| p.0[3] = 255);
        surface = resize(&surface, w, h, FilterType::Triangle);
    }
    let fitted = resize(height, w, h, FilterType::Triangle);
    for (p, Luma([v])) in surface.pixels_mut().zip(fitted.pixels()) {
        p.0[3] = *v;
    }

    let png = encode_png(w, h, surface.as_raw())?;
    let mut bin = bin.to_vec();
    bin.resize(bin.len().next_multiple_of(16), 0);
    let start = bin.len();
    bin.extend_from_slice(&png);
    bin.resize(bin.len().next_multiple_of(4), 0);
    json["buffers"][0]["byteLength"] = json!(bin.len());
    let view = push(
        &mut json,
        "bufferViews",
        json!({ "buffer": 0, "byteOffset": start, "byteLength": png.len() }),
    )?;
    let image = push(
        &mut json,
        "images",
        json!({ "bufferView": view, "mimeType": "image/png", "name": format!("{} (relief)", names[at]) }),
    )?;
    let mut texture = json!({ "source": image });
    if let Some(sampler) = index(slot.get("index"))
        .and_then(|t| json.get("textures")?.get(t)?.get("sampler"))
        .cloned()
    {
        texture["sampler"] = sampler;
    }
    let texture = push(&mut json, "textures", texture)?;
    let mut place = slot;
    if let Some(place) = place.as_object_mut() {
        place.remove("scale");
        place.insert("index".to_owned(), json!(texture));
    }
    let entry = &mut json["materials"][at];
    entry["pbrMetallicRoughness"]["metallicRoughnessTexture"] = place;
    entry["extras"]["se_relief"] = json!(share);
    let (json, bin) = forget_unused(json, &bin);
    done(&json, &bin, Some(found))
}

/// Vide les images que plus aucune texture ne lit, pour que le fichier ne grossisse pas à chaque
/// réglage : l'ancienne image de rugosité, quand une autre l'a remplacée.
fn forget_unused(mut json: Value, bin: &[u8]) -> (Value, Vec<u8>) {
    let kept = json.clone();
    let list = |name: &str| {
        kept.get(name)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
    };
    // Une texture est lue si un objet du fichier, où que ce soit dans une matière, la cite.
    fn cited(value: &Value, out: &mut Vec<usize>) {
        match value {
            Value::Object(fields) => {
                out.extend(index(fields.get("index")));
                fields.values().for_each(|v| cited(v, out));
            }
            Value::Array(items) => items.iter().for_each(|v| cited(v, out)),
            _ => {}
        }
    }
    let mut textures = Vec::new();
    list("materials").for_each(|m| cited(m, &mut textures));
    // Extensions (WebP, KTX2) : elles citent d'autres images, tout est gardé.
    let odd = list("textures").any(|t| t.get("extensions").is_some());
    let images: Vec<usize> = (list("textures").enumerate())
        .filter(|(i, _)| textures.contains(i))
        .filter_map(|(_, t)| index(t.get("source")))
        .collect();
    let views: Vec<usize> = (list("images").enumerate())
        .filter(|(i, _)| images.contains(i))
        .filter_map(|(_, image)| index(image.get("bufferView")))
        .collect();
    let dropped: Vec<usize> = (list("images").enumerate())
        .filter(|(i, _)| !odd && !images.contains(i))
        .filter_map(|(_, image)| index(image.get("bufferView")))
        .filter(|v| !views.contains(v))
        .collect();
    if dropped.is_empty() {
        return (json, bin.to_vec());
    }
    let mut out = Vec::with_capacity(bin.len());
    if let Some(list) = json.get_mut("bufferViews").and_then(Value::as_array_mut) {
        for (i, view) in list.iter_mut().enumerate() {
            let start = index(view.get("byteOffset")).unwrap_or(0);
            let size = index(view.get("byteLength")).unwrap_or(0);
            let bytes = if dropped.contains(&i) {
                BLANK
            } else {
                match bin.get(start..start.saturating_add(size)) {
                    Some(bytes) => bytes,
                    None => return (kept, bin.to_vec()),
                }
            };
            out.resize(out.len().next_multiple_of(16), 0);
            view["byteOffset"] = json!(out.len());
            view["byteLength"] = json!(bytes.len());
            out.extend_from_slice(bytes);
        }
    }
    out.resize(out.len().next_multiple_of(4), 0);
    json["buffers"][0]["byteLength"] = json!(out.len());
    if let Some(list) = json.get_mut("images").and_then(Value::as_array_mut) {
        for image in list.iter_mut() {
            if index(image.get("bufferView")).is_some_and(|v| dropped.contains(&v)) {
                image["mimeType"] = json!("image/png");
            }
        }
    }
    (json, out)
}

/// PNG gris d'un pixel : garde sa place à une image retirée, sans décaler les numéros des autres.
const BLANK: &[u8] = include_bytes!("blank.png");

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const SIDE: u32 = 128;

    /// Bosses qui se répètent, de 0 à 1.
    fn bumps(x: f32, y: f32) -> f32 {
        let (x, y) = (x * TAU / SIDE as f32, y * TAU / SIDE as f32);
        0.5 + 0.3 * (2.0 * x).sin() * (3.0 * y).cos() + 0.2 * (x + y).cos()
    }

    #[test]
    fn heights_come_back_from_the_slopes() {
        let tall = 6.0;
        let normals = RgbImage::from_fn(SIDE, SIDE, |x, y| {
            let (x, y) = (x as f32, y as f32);
            let dx = (bumps(x + 0.5, y) - bumps(x - 0.5, y)) * tall;
            let dy = (bumps(x, y + 0.5) - bumps(x, y - 0.5)) * tall;
            let n = [-dx, dy, 1.0];
            let l = n.iter().map(|c| c * c).sum::<f32>().sqrt();
            image::Rgb(n.map(|c| ((c / l * 0.5 + 0.5) * 255.0).round() as u8))
        });
        let found = height_from_normals(&normals).unwrap();
        let truth: Vec<f32> = (0..SIDE * SIDE)
            .map(|i| bumps((i % SIDE) as f32, (i / SIDE) as f32))
            .collect();
        let truth = stretched(&truth, SIDE, SIDE).unwrap();
        let worst = (truth.pixels().zip(found.pixels()))
            .map(|(a, b)| a.0[0].abs_diff(b.0[0]))
            .max();
        assert!(worst.unwrap() < 8, "écart {worst:?} sur 255");
        let flat = RgbImage::from_pixel(64, 64, image::Rgb([128, 128, 255]));
        assert!(height_from_normals(&flat).is_none());
    }

    #[test]
    fn a_model_is_carved_in_metres_adjusted_and_flattened() {
        let car = include_bytes!("../../render/tests/matieres/voiture.glb");
        let read = |bytes: &[u8]| ModelData::from_glb_bytes(bytes, "essai").unwrap();
        let of = |model: &ModelData, name: &str| {
            let m = model.materials.iter().find(|m| m.name == name).unwrap();
            m.maps
        };
        // Le pneu a une normal map : sa hauteur en vient.
        let first = carve_glb(car, "Pneu", None, 0.002).unwrap();
        assert!(first.height.is_some());
        let model = read(&first.bytes);
        assert_eq!(model.notes, Vec::<String>::new());
        let tyre = of(&model, "Pneu");
        assert!(
            (tyre.relief * first.meters - 0.002).abs() < 1e-5,
            "{tyre:?}"
        );
        let alphas = |model: &ModelData| -> Vec<u8> {
            let image = &model.images[of(model, "Pneu").surface.unwrap().image];
            image.rgba().iter().skip(3).step_by(4).copied().collect()
        };
        assert!(alphas(&model).contains(&0) && alphas(&model).contains(&255));
        // Les autres matières ne changent pas.
        let before = read(car);
        assert_eq!(of(&before, "Jante").relief, of(&model, "Jante").relief);
        assert_eq!(before.meshes.len(), model.meshes.len());
        assert_eq!(before.meshes[0].vertices, model.meshes[0].vertices);

        // Plus profond : même hauteur, fichier de même taille ou presque.
        let deeper = carve_glb(&first.bytes, "Pneu", None, 0.004).unwrap();
        assert!(deeper.height.is_none());
        assert_eq!(alphas(&read(&deeper.bytes)), alphas(&model));
        assert!(deeper.bytes.len().abs_diff(first.bytes.len()) < 64);
        // Une autre hauteur remplace la première, sans laisser l'ancienne dans le fichier.
        let own = GrayImage::from_fn(64, 64, |x, _| Luma([if x < 32 { 200 } else { 50 }]));
        let again = carve_glb(&deeper.bytes, "Pneu", Some(&own), 0.004).unwrap();
        assert!(again.bytes.len() < first.bytes.len() + 4096);
        read(&again.bytes);
        let flat = carve_glb(&again.bytes, "Pneu", None, 0.0).unwrap();
        assert_eq!(of(&read(&flat.bytes), "Pneu").relief, 0.0);

        let error =
            |name: &str, depth: f32| carve_glb(car, name, None, depth).unwrap_err().to_string();
        assert!(error("Pneux", 0.01).contains("Jante"));
        assert!(error("Pneu", 5.0).contains("trop profond"));
        assert!(error("Jante", 0.001).contains("normal map"));
    }
}
