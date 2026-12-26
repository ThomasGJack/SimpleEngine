//! Planche des trente objets saisis, en vue filaire pleine : deux vues par objet.
//!
//! `cargo run --release -p se_hands --example planche -- /tmp/planche.png [nom]`

use glam::{Affine3A, Mat3, Vec3};
use se_hands::{HandSkin, Item, Mesh, Need, catalog::things, plans};

const TILE: usize = 300;

struct Canvas {
    width: usize,
    color: Vec<[u8; 3]>,
    depth: Vec<f32>,
}

impl Canvas {
    fn draw(
        &mut self,
        (x0, y0): (usize, usize),
        view: &Affine3A,
        scale: f32,
        triangles: &[[Vec3; 3]],
        tint: [f32; 3],
    ) {
        let light = Vec3::new(0.4, 0.7, 0.6).normalize();
        for t in triangles {
            let p = t.map(|p| view.transform_point3(p));
            let n = (p[1] - p[0]).cross(p[2] - p[0]).normalize_or_zero();
            let n = if n.z < 0.0 { -n } else { n };
            let shade = 0.35 + 0.65 * n.dot(light).max(0.0);
            let s = p.map(|p| {
                (
                    p.x * scale + TILE as f32 / 2.0,
                    TILE as f32 / 2.0 - p.y * scale,
                )
            });
            let area =
                (s[1].0 - s[0].0) * (s[2].1 - s[0].1) - (s[2].0 - s[0].0) * (s[1].1 - s[0].1);
            if area.abs() < 1e-6 {
                continue;
            }
            let min = |f: fn(&(f32, f32)) -> f32| {
                s.iter().map(f).fold(f32::MAX, f32::min).max(0.0) as usize
            };
            let max = |f: fn(&(f32, f32)) -> f32| {
                (s.iter().map(f).fold(f32::MIN, f32::max).max(0.0) as usize).min(TILE - 1)
            };
            for y in min(|p| p.1)..=max(|p| p.1) {
                for x in min(|p| p.0)..=max(|p| p.0) {
                    let q = (x as f32 + 0.5, y as f32 + 0.5);
                    let e = |a: (f32, f32), b: (f32, f32)| {
                        (b.0 - a.0) * (q.1 - a.1) - (q.0 - a.0) * (b.1 - a.1)
                    };
                    let (a, b, c) = (
                        e(s[1], s[2]) / area,
                        e(s[2], s[0]) / area,
                        e(s[0], s[1]) / area,
                    );
                    if a < 0.0 || b < 0.0 || c < 0.0 {
                        continue;
                    }
                    let z = p[0].z * a + p[1].z * b + p[2].z * c;
                    let i = (y0 + y) * self.width + x0 + x;
                    if z > self.depth[i] {
                        self.depth[i] = z;
                        self.color[i] = tint.map(|c| (c * shade * 255.0).min(255.0) as u8);
                    }
                }
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "/tmp/planche.png".into());
    let only = args.next();
    let root = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/models/corps_reference.glb"
    );
    let skin = HandSkin::load(root.as_ref(), true)?;
    let skeleton = se_anim::skeleton::load_skeleton_glb(root.as_ref())?;
    let shape = &skeleton.hands[0].as_ref().ok_or("main")?.shape;
    let list: Vec<_> = things()
        .into_iter()
        .filter(|t| only.as_ref().is_none_or(|o| t.name.contains(o.as_str())))
        .collect();
    let mut shown = Vec::new();
    for thing in &list {
        let start = std::time::Instant::now();
        let item = Item::new(
            Mesh::new(thing.triangles.iter().copied())?,
            Need::new(thing.name, thing.mass),
        );
        let studied = start.elapsed();
        let found = plans(&item, shape);
        let spent = start.elapsed() - studied;
        if only.is_some() {
            println!("trous {:?}", item.survey.holes);
            let mut seen = Vec::new();
            for p in &found {
                if !seen.contains(&p.grip) {
                    seen.push(p.grip);
                    println!("   {:?} {:.2} écart {:.1}", p.grip, p.cost, p.gap * 1e3);
                }
            }
        }
        let keep = if only.is_some() { 6 } else { 1 };
        for best in found.iter().take(keep) {
            let place = Affine3A::from_rotation_translation(best.turn, best.at);
            let check = skin.check(&best.closed, &item.mesh, place);
            println!(
                "{:20} {} {:?}/{:?} note {:.2} écart {:.1} billes {:.1} peau {:.1} mm en {:.3} doigts {:?} ; {:.0} + {:.0} ms",
                thing.name,
                if best.grip == thing.expected {
                    "ok "
                } else {
                    "NON"
                },
                best.grip,
                thing.expected,
                best.cost,
                best.gap * 1e3,
                best.depth * 1e3,
                check.depth * 1e3,
                check.deepest,
                check.gaps.map(|g| (g * 1e4).round() / 10.0),
                studied.as_secs_f64() * 1e3,
                spent.as_secs_f64() * 1e3,
            );
            shown.push((thing, best.clone(), place));
        }
        if found.is_empty() {
            println!("{:20} RIEN", thing.name);
        }
    }
    let across = 6;
    let (width, height) = (across * 2 * TILE, shown.len().div_ceil(across) * TILE);
    let mut canvas = Canvas {
        width,
        color: vec![[34, 38, 46]; width * height],
        depth: vec![f32::MIN; width * height],
    };
    for (i, (thing, plan, place)) in shown.iter().enumerate() {
        let hand = skin.posed(&plan.closed);
        let object: Vec<_> = thing
            .triangles
            .iter()
            .map(|t| t.map(|p| place.inverse().transform_point3(p)))
            .collect();
        for (k, (eye, up)) in [
            (Vec3::new(-1.0, 0.45, -0.75), Vec3::Y),
            (Vec3::new(-0.2, 1.0, -0.8), Vec3::Y),
        ]
        .into_iter()
        .enumerate()
        {
            let aim = Vec3::new(-0.03, 0.0, -0.05);
            let back = eye.normalize();
            let side = up.cross(back).normalize();
            let axes = Mat3::from_cols(side, back.cross(side), back);
            let view = Affine3A::from_mat3_translation(axes, aim + eye * 0.5).inverse();
            let tile = ((i % across * 2 + k) * TILE, i / across * TILE);
            canvas.draw(tile, &view, 1150.0, &hand, [0.93, 0.70, 0.58]);
            canvas.draw(tile, &view, 1150.0, &object, thing.color);
        }
    }
    let bytes: Vec<u8> = canvas.color.into_iter().flatten().collect();
    image::save_buffer(
        &out,
        &bytes,
        width as u32,
        height as u32,
        image::ColorType::Rgb8,
    )?;
    Ok(())
}
