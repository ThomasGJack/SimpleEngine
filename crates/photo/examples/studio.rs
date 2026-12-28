//! Séance simulée d'un objet numérisé (Google Scanned Objects, CC BY 4.0, ou tout `.obj`
//! texturé en mètres), ou d'un objet d'essai (`@boite`, `@quille`) : `studio <objet.obj> <texture.png> <sortie> [photos] [largeur]`.

use anyhow::{Context, bail};
use glam::{Vec2, Vec3};
use se_photo::Picture;
use se_photo::geom::Surface;
use se_photo::studio::{Model, Set, Shoot, orbit, parcel, skittle};

fn load(obj: &str, texture: &str) -> anyhow::Result<Model> {
    let (mut v, mut vt, mut faces, mut uvs) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for line in std::fs::read_to_string(obj)?.lines() {
        let mut w = line.split_whitespace();
        let mut nums = |n: usize| -> anyhow::Result<Vec<f32>> {
            w.by_ref()
                .skip(1)
                .take(n)
                .map(|x| x.parse().context("nombre"))
                .collect()
        };
        if line.starts_with("v ") {
            v.push(Vec3::from_slice(&nums(3)?));
        } else if line.starts_with("vt ") {
            vt.push(Vec2::from_slice(&nums(2)?));
        } else if line.starts_with("f ") {
            let c: Vec<(u32, usize)> = line
                .split_whitespace()
                .skip(1)
                .map(|c| {
                    let mut p = c.split('/');
                    let a: u32 = p.next().context("sommet")?.parse()?;
                    let b: usize = p.next().context("texture")?.parse()?;
                    Ok((a - 1, b - 1))
                })
                .collect::<anyhow::Result<_>>()?;
            for i in 1..c.len() - 1 {
                faces.push([c[0].0, c[i].0, c[i + 1].0]);
                uvs.push([c[0].1, c[i].1, c[i + 1].1].map(|i| vt[i]));
            }
        }
    }
    let mut surface = Surface { points: v, faces };
    let (lo, hi) = surface.bounds().context("objet vide")?;
    let move_by = Vec3::new((lo.x + hi.x) / 2.0, (lo.y + hi.y) / 2.0, lo.z);
    for p in &mut surface.points {
        *p -= move_by;
    }
    let image = image::open(texture)?.to_rgb8();
    let texture = Picture {
        size: [image.width(), image.height()],
        data: image.into_raw(),
        focal: None,
    };
    Ok(Model {
        surface,
        uvs,
        texture,
    })
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [obj, texture, out, rest @ ..] = args.as_slice() else {
        bail!("usage : studio <objet.obj> <texture.png> <sortie> [photos] [largeur]");
    };
    let n: usize = rest.first().map_or(Ok(20), |s| s.parse())?;
    let wide: u32 = rest.get(1).map_or(Ok(1200), |s| s.parse())?;
    let model = match obj.as_str() {
        "@boite" => parcel(Vec3::new(0.24, 0.12, 0.15)),
        "@quille" => skittle(0.3),
        _ => load(obj, texture)?,
    };
    let size = model.surface.size().context("objet vide")?;
    let seed = obj
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)))
        % 1000;
    // Feuille à côté de l'objet.
    let aside = (size.length / 2.0 + 0.13) as f32;
    let yaw = size.yaw as f32 + 0.25;
    let place = Vec2::from_angle(size.yaw as f32 + std::f32::consts::FRAC_PI_2)
        * (size.width as f32 / 2.0 + 0.125).max(aside * 0.4);
    let set = Set {
        seed,
        scale: size.largest() as f32,
        sheet: Some((place, yaw)),
    };
    let shoot = Shoot::new(&model, set);
    std::fs::create_dir_all(out)?;
    let dims = [wide, wide * 3 / 4];
    let cams = orbit(&model.surface, n, dims, f64::from(wide) * 0.8, seed);
    let mut views = Vec::new();
    for (i, c) in cams.iter().enumerate() {
        std::fs::write(format!("{out}/{i:02}.png"), shoot.snap(c, 2.0).png()?)?;
        let mask = shoot.silhouette(c);
        let mask = Picture {
            size: dims,
            data: mask
                .iter()
                .flat_map(|&m| [if m { 255 } else { 0 }; 3])
                .collect(),
            focal: None,
        };
        std::fs::write(format!("{out}/{i:02}.mask"), mask.png()?)?;
        views.push(serde_json::json!({ "rot": c.rot.to_cols_array(), "t": c.t.to_array(), "focal": c.focal }));
    }
    let truth = serde_json::json!({
        "taille": [size.length, size.width, size.height],
        "volume": model.surface.volume(),
        "vues": views,
    });
    std::fs::write(format!("{out}/verite.json"), truth.to_string())?;
    println!(
        "{obj} : {:.1} × {:.1} × {:.1} cm, {:.1} cm³",
        size.length * 100.0,
        size.width * 100.0,
        size.height * 100.0,
        model.surface.volume() * 1e6
    );
    Ok(())
}
