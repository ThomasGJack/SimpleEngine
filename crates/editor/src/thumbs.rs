//! Vignettes des modèles et des images, calculées par le processeur sur un fil à part.
//!
//! Un petit dessinateur de triangles suffit pour reconnaître une chaise d'une table : il ne
//! demande rien au GPU, déjà occupé par la vue, et donne la même image sur toutes les machines.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use egui::{ColorImage, TextureHandle, TextureOptions};
use glam::{Vec3, vec3};
use se_render::ModelData;

/// Côté d'une vignette, en pixels.
pub const SIDE: usize = 128;
/// Au-delà, un modèle est dessiné en sautant des triangles.
const TRIANGLES: usize = 150_000;
/// Un fichier plus lourd n'a pas de vignette : le lire prendrait trop de mémoire.
const HEAVIEST: u64 = 200 * 1024 * 1024;

enum Slot {
    Waiting,
    Ready(TextureHandle),
    None,
}

type Job = (String, PathBuf);
type Done = (String, Option<ColorImage>);

/// Vignettes demandées par le panneau des fichiers.
#[derive(Default)]
pub struct Thumbs {
    slots: HashMap<String, (Option<SystemTime>, Slot)>,
    worker: Option<(Sender<Job>, Receiver<Done>)>,
}

impl Thumbs {
    /// Vignette de `asset` (modèle intégré `@…`, `.glb` ou `.png` sous `root`). `None` tant
    /// qu'elle n'est pas prête, ou si ce genre de fichier n'en a pas.
    pub fn get(&mut self, ctx: &egui::Context, root: &Path, asset: &str) -> Option<&TextureHandle> {
        self.collect(ctx);
        if !drawable(asset) {
            return None;
        }
        if !self.slots.contains_key(asset) {
            let path = root.join(asset);
            let stamp = modified(&path);
            let slot = if self.send((asset.to_owned(), path)) {
                Slot::Waiting
            } else {
                Slot::None
            };
            self.slots.insert(asset.to_owned(), (stamp, slot));
        }
        match self.slots.get(asset) {
            Some((_, Slot::Ready(texture))) => Some(texture),
            Some((_, Slot::Waiting)) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(60));
                None
            }
            _ => None,
        }
    }

    /// Oublie les vignettes des fichiers modifiés depuis.
    pub fn refresh(&mut self, root: &Path) {
        self.slots.retain(|asset, (stamp, slot)| {
            asset.starts_with('@')
                || matches!(slot, Slot::Waiting)
                || modified(&root.join(asset)) == *stamp
        });
    }

    fn send(&mut self, job: Job) -> bool {
        let (jobs, _) = self.worker.get_or_insert_with(|| {
            let (job_tx, job_rx) = channel::<Job>();
            let (done_tx, done_rx) = channel::<Done>();
            // Le fil s'arrête quand le panneau disparaît : le canal se ferme.
            std::thread::spawn(move || {
                for (asset, path) in job_rx {
                    let image = draw(&asset, &path);
                    if done_tx.send((asset, image)).is_err() {
                        break;
                    }
                }
            });
            (job_tx, done_rx)
        });
        jobs.send(job).is_ok()
    }

    fn collect(&mut self, ctx: &egui::Context) {
        let Some((_, done)) = &self.worker else {
            return;
        };
        for (asset, image) in done.try_iter() {
            if let Some((_, slot)) = self.slots.get_mut(&asset) {
                *slot = image.map_or(Slot::None, |image| {
                    Slot::Ready(ctx.load_texture(
                        format!("vignette {asset}"),
                        image,
                        TextureOptions::LINEAR,
                    ))
                });
            }
        }
    }
}

fn modified(path: &Path) -> Option<SystemTime> {
    path.metadata().and_then(|m| m.modified()).ok()
}

fn drawable(asset: &str) -> bool {
    let lower = asset.to_lowercase();
    asset.starts_with('@')
        || [".glb", ".png", ".setree"]
            .iter()
            .any(|e| lower.ends_with(e))
}

fn draw(asset: &str, path: &Path) -> Option<ColorImage> {
    if let Some(shape) = se_look::tree_shape(asset, || std::fs::read_to_string(path)) {
        // Les couleurs par sommet suffisent à une vignette.
        let model = se_look::tree_model(&shape.ok()?, se_tree::Detail::Mass, asset).ok()?;
        return draw_model(&model, SIDE);
    }
    if asset.starts_with('@') {
        return draw_model(&ModelData::builtin(asset)?, SIDE);
    }
    if path.metadata().ok()?.len() > HEAVIEST {
        return None;
    }
    if asset.to_lowercase().ends_with(".png") {
        return draw_picture(path);
    }
    draw_model(&ModelData::from_glb_file(path).ok()?, SIDE)
}

fn draw_picture(path: &Path) -> Option<ColorImage> {
    let image = image::open(path).ok()?;
    // Un petit dessin au pixel reste net.
    let filter = if image.width().max(image.height()) < SIDE as u32 {
        image::imageops::FilterType::Nearest
    } else {
        image::imageops::FilterType::Triangle
    };
    let small = image.resize(SIDE as u32, SIDE as u32, filter).into_rgba8();
    let size = [small.width() as usize, small.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, small.as_raw()))
}

fn srgb(linear: f32) -> f32 {
    let l = linear.clamp(0.0, 1.0);
    if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    }
}

/// Modèle vu de trois quarts, éclairé d'en haut à gauche, sur fond transparent. `side` : pixels par
/// côté.
#[must_use]
pub fn draw_model(model: &ModelData, side: usize) -> Option<ColorImage> {
    // Deux fois plus fin, puis réduit : des bords doux.
    let fine = side * 2;
    let (min, max) = model.bounds()?;
    let center = (min + max) * 0.5;
    let radius = ((max - min).length() * 0.5).max(1e-4);
    if !radius.is_finite() {
        return None;
    }
    // Repère de la vue : vers l'œil, vers la droite, vers le haut.
    let toward = vec3(0.72, 0.52, 1.0).normalize();
    let right = Vec3::Y.cross(toward).normalize();
    let up = toward.cross(right);
    let scale = fine as f32 * 0.5 / (radius * 0.95);
    let light = vec3(-0.4, 0.85, 0.55).normalize();

    let mut depth = vec![f32::INFINITY; fine * fine];
    let mut ink = vec![[0.0f32; 3]; fine * fine];
    // Couleur moyenne de chaque image de matière : une vignette n'a pas besoin de plus.
    let averages: Vec<[f32; 3]> = model.images.iter().map(|i| average(i.rgba())).collect();
    let total: usize = model.meshes.iter().map(|m| m.indices.len() / 3).sum();
    let step = total.div_ceil(TRIANGLES * (side / SIDE).max(1)).max(1);
    for mesh in &model.meshes {
        let material = model.materials.get(mesh.material);
        let mut base = material.map_or([0.8; 3], |m| {
            [m.base_color[0], m.base_color[1], m.base_color[2]]
        });
        if let Some(tint) = material
            .and_then(|m| m.base_color_texture)
            .and_then(|i| averages.get(i))
        {
            base = std::array::from_fn(|i| base[i] * tint[i]);
        }
        let glow = material.map_or([0.0; 3], |m| m.emissive);
        for triangle in mesh.indices.as_chunks::<3>().0.iter().step_by(step) {
            let corner = |i: usize| {
                let v = mesh.vertices.get(triangle[i] as usize)?;
                Some((Vec3::from(v.position), Vec3::from(v.normal)))
            };
            let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
                continue;
            };
            let flat = (b.0 - a.0).cross(c.0 - a.0).normalize_or_zero();
            let screen = [a, b, c].map(|(p, _)| {
                let q = p - center;
                let middle = fine as f32 * 0.5;
                vec3(
                    middle + q.dot(right) * scale,
                    middle - q.dot(up) * scale,
                    -q.dot(toward),
                )
            });
            let shades = [a, b, c].map(|(_, normal)| {
                let n = if normal.length_squared() > 0.01 {
                    normal.normalize()
                } else {
                    flat
                };
                // Une face vue de dos est éclairée comme si elle était devant.
                let n = if n.dot(toward) < 0.0 { -n } else { n };
                0.32 + 0.12 * n.y.max(0.0) + 0.75 * n.dot(light).max(0.0)
            });
            fill(&screen, &shades, base, glow, fine, &mut depth, &mut ink);
        }
    }
    let mut out = ColorImage::filled([side, side], egui::Color32::TRANSPARENT);
    let mut seen = false;
    for y in 0..side {
        for x in 0..side {
            let (mut sum, mut hits) = ([0.0f32; 3], 0u32);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let i = (y * 2 + dy) * fine + x * 2 + dx;
                if depth[i].is_finite() {
                    hits += 1;
                    for (s, c) in sum.iter_mut().zip(ink[i]) {
                        *s += c;
                    }
                }
            }
            if hits > 0 {
                seen = true;
                let [r, g, b] = sum.map(|s| (srgb(s / hits as f32) * 255.0) as u8);
                out[(x, y)] =
                    egui::Color32::from_rgba_unmultiplied(r, g, b, (hits * 255 / 4) as u8);
            }
        }
    }
    seen.then_some(out)
}

/// Remplit un triangle (coordonnées barycentriques, tampon de profondeur).
fn fill(
    p: &[Vec3; 3],
    shades: &[f32; 3],
    base: [f32; 3],
    glow: [f32; 3],
    side: usize,
    depth: &mut [f32],
    ink: &mut [[f32; 3]],
) {
    if p.iter().any(|v| !v.is_finite()) {
        return;
    }
    let edge = |a: Vec3, b: Vec3, x: f32, y: f32| (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
    let area = edge(p[0], p[1], p[2].x, p[2].y);
    if area.abs() < 1e-6 {
        return;
    }
    let last = side as f32 - 1.0;
    let low = |f: fn(&Vec3) -> f32| p.iter().map(f).fold(f32::MAX, f32::min).clamp(0.0, last);
    let high = |f: fn(&Vec3) -> f32| p.iter().map(f).fold(f32::MIN, f32::max).clamp(0.0, last);
    let (x0, x1) = (low(|v| v.x) as usize, high(|v| v.x) as usize);
    let (y0, y1) = (low(|v| v.y) as usize, high(|v| v.y) as usize);
    for y in y0..=y1 {
        for x in x0..=x1 {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let w = [
                edge(p[1], p[2], fx, fy) / area,
                edge(p[2], p[0], fx, fy) / area,
                edge(p[0], p[1], fx, fy) / area,
            ];
            if w.iter().any(|w| *w < 0.0) {
                continue;
            }
            let z = w[0] * p[0].z + w[1] * p[1].z + w[2] * p[2].z;
            let i = y * side + x;
            if z < depth[i] {
                depth[i] = z;
                let shade = w[0] * shades[0] + w[1] * shades[1] + w[2] * shades[2];
                ink[i] = std::array::from_fn(|c| base[c] * shade + glow[c]);
            }
        }
    }
}

/// Couleur linéaire moyenne d'une image RGBA sRGB.
fn average(pixels: &[u8]) -> [f32; 3] {
    let count = pixels.len() / 4;
    let step = (count / 4096).max(1);
    let (mut sum, mut n) = ([0.0f32; 3], 0.0f32);
    for px in pixels.as_chunks::<4>().0.iter().step_by(step) {
        for (s, c) in sum.iter_mut().zip(px) {
            *s += (f32::from(*c) / 255.0).powf(2.2);
        }
        n += 1.0;
    }
    sum.map(|s| if n > 0.0 { s / n } else { 1.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chaque modèle intégré se reconnaît : il remplit sa vignette sans la déborder.
    #[test]
    fn every_builtin_model_has_a_picture() {
        for (id, label, _) in crate::placing::library() {
            let model = ModelData::builtin(id);
            let image = model.as_ref().and_then(|m| draw_model(m, SIDE));
            let Some(image) = image else {
                panic!("{label} ({id}) sans vignette");
            };
            let full = image.pixels().iter().filter(|p| p.a() > 0).count();
            let part = full as f32 / image.pixels().len() as f32;
            assert!((0.01..0.95).contains(&part), "{label} : {part}");
        }
    }

    #[test]
    fn a_damaged_file_has_no_picture() {
        let file = std::env::temp_dir().join(format!("se_vignette_{}.glb", std::process::id()));
        assert!(std::fs::write(&file, b"glTF rien").is_ok());
        assert!(draw("x.glb", &file).is_none());
        let _ = std::fs::remove_file(&file);
    }
}
