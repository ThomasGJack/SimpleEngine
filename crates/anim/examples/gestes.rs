//! Planche des gestes du corps (phase 202), dessinée sans carte graphique.
//!
//! `cargo run -p se_anim --example gestes -- echelle /tmp/echelle.png [début s] [pas s] [images]`
//! Scènes : `echelle`, `mur`, `corde`, `muret`, `saut`, `charge`, `surplace`, `crawl`, `brasse`,
//! `plongee`, `noye`.

#[path = "../tests/gestes_scenes/mod.rs"]
mod gestes_scenes;

use gestes_scenes::{DT, Stage};
use glam::{Affine3A, Mat3, Mat4, Vec3};

const TILE: (usize, usize) = (300, 420);

type Corner = (Vec3, [usize; 4], [f32; 4]);

struct Canvas {
    width: usize,
    color: Vec<[u8; 3]>,
    depth: Vec<f32>,
}

impl Canvas {
    fn draw(&mut self, (x0, y0): (usize, usize), view: &Affine3A, t: [Vec3; 3], tint: Vec3) {
        const SCALE: f32 = 165.0;
        let p = t.map(|p| view.transform_point3(p));
        let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
        let n = if n.z < 0.0 { -n } else { n };
        let shade = 0.3 + 0.7 * n.dot(Vec3::new(0.4, 0.7, 0.6).normalize()).max(0.0);
        let half = (TILE.0 as f32 / 2.0, TILE.1 as f32 / 2.0);
        let s = p.map(|p| (p.x * SCALE + half.0, half.1 - p.y * SCALE));
        let area = (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
        if area.abs() < 1e-6 {
            return;
        }
        let span = |f: fn(&(f32, f32)) -> f32, most: usize| {
            let low = s.iter().map(f).fold(f32::MAX, f32::min).max(0.0) as usize;
            let high = s.iter().map(f).fold(f32::MIN, f32::max).max(0.0) as usize;
            low..high.saturating_add(1).min(most)
        };
        for y in span(|p| p.1, TILE.1) {
            for x in span(|p| p.0, TILE.0) {
                let q = (x as f32 + 0.5, y as f32 + 0.5);
                let e = |a: (f32, f32), b: (f32, f32)| {
                    ((b.0 - a.0) * (q.1 - a.1) - (q.0 - a.0) * (b.1 - a.1)) / area
                };
                let (a, b, c) = (e(s[1], s[2]), e(s[2], s[0]), e(s[0], s[1]));
                if a < 0.0 || b < 0.0 || c < 0.0 {
                    continue;
                }
                let z = p[0].z * a + p[1].z * b + p[2].z * c;
                let i = (y0 + y) * self.width + x0 + x;
                if z > self.depth[i] {
                    self.depth[i] = z;
                    let c = tint * (shade * 255.0);
                    self.color[i] = [c.x as u8, c.y as u8, c.z as u8];
                }
            }
        }
    }
}

/// Sommets et triangles d'une peau.
type Skin = (Vec<Corner>, Vec<[usize; 3]>);

/// Peau du modèle : coins et triangles.
fn skin(path: &str) -> Result<Skin, Box<dyn std::error::Error>> {
    let bytes = std::fs::read(path)?;
    let gltf = gltf::Gltf::from_slice(&bytes)?;
    let blob = gltf.blob.as_deref().unwrap_or_default();
    let (mut corners, mut triangles) = (Vec::new(), Vec::new());
    for node in gltf.nodes().filter(|n| n.skin().is_some()) {
        for primitive in node.mesh().into_iter().flat_map(|m| m.primitives()) {
            let reader = primitive.reader(|b| (b.index() == 0).then_some(blob));
            let (Some(points), Some(bones), Some(weights), Some(order)) = (
                reader.read_positions(),
                reader.read_joints(0),
                reader.read_weights(0),
                reader.read_indices(),
            ) else {
                continue;
            };
            let base = corners.len();
            corners.extend(
                points
                    .zip(bones.into_u16())
                    .zip(weights.into_f32())
                    .map(|((p, b), w)| (Vec3::from(p), b.map(usize::from), w)),
            );
            let order: Vec<usize> = order.into_u32().map(|i| i as usize + base).collect();
            triangles.extend(order.as_chunks::<3>().0);
        }
    }
    Ok((corners, triangles))
}

fn cuboid(at: Vec3, size: Vec3) -> Vec<[Vec3; 3]> {
    let mut out = Vec::new();
    for axis in 0..3 {
        for sign in [-0.5f32, 0.5] {
            let corner = |a: f32, b: f32| {
                let mut v = Vec3::ZERO;
                v[axis] = sign;
                v[(axis + 1) % 3] = a;
                v[(axis + 2) % 3] = b;
                at + v * size
            };
            let q = [
                corner(-0.5, -0.5),
                corner(0.5, -0.5),
                corner(0.5, 0.5),
                corner(-0.5, 0.5),
            ];
            out.push([q[0], q[1], q[2]]);
            out.push([q[0], q[2], q[3]]);
        }
    }
    out
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let name = args.first().map_or("echelle", String::as_str);
    let out = args.get(1).map_or("/tmp/gestes.png", String::as_str);
    let number = |i: usize, or: f32| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let (from, every, count) = (number(2, 0.0), number(3, 0.3), number(4, 14.0) as usize);
    let mut stage = Stage::named(name).ok_or_else(|| format!("scène inconnue : {name}"))?;
    let body = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/corps_reference.glb"
    );
    let (corners, triangles) = skin(body)?;
    let across = 7;
    let (width, height) = (across * TILE.0, count.div_ceil(across) * TILE.1 * 2);
    let mut canvas = Canvas {
        width,
        color: vec![[34, 38, 46]; width * height],
        depth: vec![f32::MIN; width * height],
    };
    for shot in 0..count {
        while stage.time < from + every * shot as f32 - DT * 0.5 {
            stage.step();
        }
        let shown = se_anim::evaluate_entity(&stage.engine.world, stage.who, 0.0, None)
            .ok_or("pas de pose")?;
        let root = Mat4::from_translation(shown.origin.as_vec3()) * shown.root;
        let palette: Vec<Mat4> = shown.palette().into_iter().map(|m| root * m).collect();
        let points: Vec<Vec3> = corners
            .iter()
            .map(|(p, b, w)| {
                let part = |i: usize| palette[b[i]].transform_point3(*p) * w[i];
                part(0) + part(1) + part(2) + part(3)
            })
            .collect();
        // De côté, puis de trois quarts arrière.
        for (k, eye) in [Vec3::new(1.0, 0.12, 0.0), Vec3::new(0.45, 0.35, 1.0)]
            .into_iter()
            .enumerate()
        {
            let back = eye.normalize();
            let side = Vec3::Y.cross(back).normalize();
            let axes = Mat3::from_cols(side, back.cross(side), back);
            let aim = stage.feet() + Vec3::Y * 1.05;
            let view = Affine3A::from_mat3_translation(axes, aim + back * 6.0).inverse();
            let tile = (shot % across * TILE.0, (shot / across * 2 + k) * TILE.1);
            for t in &triangles {
                let t = t.map(|i| points[i]);
                canvas.draw(tile, &view, t, Vec3::new(0.93, 0.70, 0.58));
            }
            for (i, (at, size)) in stage.blocks.iter().enumerate() {
                let tint = if i == 0 {
                    Vec3::new(0.32, 0.4, 0.34)
                } else {
                    Vec3::new(0.45, 0.55, 0.7)
                };
                for t in cuboid(*at, *size) {
                    canvas.draw(tile, &view, t, tint);
                }
            }
            if let Some(y) = stage.surface {
                // Une ligne d'eau, pour ne rien cacher.
                let at = Vec3::new(stage.feet().x, y, stage.feet().z);
                for t in cuboid(at, Vec3::new(3.0, 0.008, 0.008)) {
                    canvas.draw(tile, &view, t, Vec3::new(0.3, 0.7, 1.0));
                }
                for t in cuboid(at, Vec3::new(0.008, 0.008, 3.0)) {
                    canvas.draw(tile, &view, t, Vec3::new(0.3, 0.7, 1.0));
                }
            }
        }
        println!(
            "{:.2} s pieds {:.2} {:?}",
            stage.time,
            stage.feet(),
            se_anim::gesture_report(&stage.engine.world, stage.who)
        );
    }
    let bytes: Vec<u8> = canvas.color.into_iter().flatten().collect();
    let kind = image::ColorType::Rgb8;
    image::save_buffer(out, &bytes, width as u32, height as u32, kind)?;
    Ok(())
}
