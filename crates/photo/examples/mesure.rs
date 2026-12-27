//! Banc d'essai : mesure un objet à partir des photos d'un dossier produit par `studio` et
//! compare à la vérité : `mesure <dossier> [creux]`.

use anyhow::Context;
use glam::{DMat3, DVec2, DVec3, Vec2, Vec3};
use se_photo::Picture;
use se_photo::geom::{Bvh, Camera};
use se_photo::shape::fuse::build;
use se_photo::shape::ground::{Yardstick, from_above, measure, settle};
use se_photo::shape::hull::hull;
use se_photo::shape::layout::Layout;
use se_photo::shape::view::View;

fn main() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).context("dossier attendu")?);
    let truth: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("verite.json"))?)?;
    let views = truth["vues"].as_array().context("vues")?;
    let mut pictures = Vec::new();
    for i in 0..views.len() {
        pictures.push(Picture::decode(
            &std::fs::read(dir.join(format!("{i:02}.png")))?,
            "photo",
        )?);
    }
    let start = std::time::Instant::now();
    let mut last = 0.0;
    let mut layout = Layout::find(&pictures, &mut |v| {
        last = v;
        true
    })?;
    println!(
        "{} photos placées sur {}, {} points, écart {:.3} px, {:.1} s",
        layout.placed(),
        pictures.len(),
        layout.points.len(),
        layout.gap(),
        start.elapsed().as_secs_f32()
    );
    let nums = |v: &serde_json::Value| -> Vec<f64> {
        v.as_array()
            .map(|a| a.iter().filter_map(|x| x.as_f64()).collect())
            .unwrap_or_default()
    };
    // Distances entre appareils, comparées aux vraies.
    let mut both = Vec::new();
    for (c, v) in layout.cameras.iter().zip(views) {
        if let Some(c) = c {
            let r = DMat3::from_cols_slice(&nums(&v["rot"]));
            let t = DVec3::from_slice(&nums(&v["t"]));
            both.push((c.center(), -(r.transpose() * t)));
            if both.len() == 1 {
                println!("focale {:.1} (vraie {}), k {:?}", c.focal, v["focal"], c.k);
            }
        }
    }
    let mut ratio = Vec::new();
    for i in 0..both.len() {
        for j in 0..i {
            ratio.push(both[i].0.distance(both[j].0) / both[i].1.distance(both[j].1));
        }
    }
    ratio.sort_by(f64::total_cmp);
    let mid = ratio[ratio.len() / 2];
    if std::env::var_os("SE_PLACES").is_some() {
        let slots: Vec<usize> = (0..views.len())
            .filter(|i| layout.cameras[*i].is_some())
            .collect();
        for (i, slot) in slots.iter().enumerate() {
            let mut far: Vec<f64> = (0..both.len())
                .filter(|j| *j != i)
                .map(|j| {
                    (both[i].0.distance(both[j].0) / both[i].1.distance(both[j].1) / mid - 1.0)
                        .abs()
                })
                .collect();
            far.sort_by(f64::total_cmp);
            let seen = layout
                .points
                .iter()
                .filter(|p| p.seen.iter().any(|s| s.0 as usize == *slot));
            println!(
                "  photo {} : écart {:.4}, {} points",
                slot + 1,
                far[far.len() / 2],
                seen.count()
            );
        }
    }
    println!(
        "rapports de distance : {:.4} … 1 … {:.4}",
        ratio[0] / mid,
        ratio[ratio.len() - 1] / mid
    );
    let spread = settle(&mut layout)?;
    println!("table : écart {:.5} de la distance", spread);
    let top = from_above(&pictures, &layout, 1.3, 700);
    let data = top
        .iter()
        .flat_map(|c| c.to_array().map(|v| v.max(0.0) as u8))
        .collect();
    std::fs::write(
        dir.join("dessus.png"),
        Picture {
            size: [700, 700],
            data,
            focal: None,
        }
        .png()?,
    )?;
    let found = measure(&pictures, &layout, Yardstick::Sheet).context("feuille introuvable")?;
    let eyes: Vec<DVec3> = layout
        .cameras
        .iter()
        .flatten()
        .map(|c| c.center())
        .collect();
    let real: f64 = both[0].1.distance(both[1].1) / eyes[0].distance(eyes[1]);
    println!(
        "échelle : {:.4} de la vraie, feuille en {:?}, {:.1} s",
        found.scale / real,
        found.at,
        start.elapsed().as_secs_f32()
    );
    if std::env::var_os("SE_ECHELLE").is_some() {
        return Ok(());
    }
    let long = f64::from(pictures[0].size[0].max(pictures[0].size[1]));
    let scale = (0.5 * f64::from(se_photo::WORK_SIZE) / long).min(1.0);
    let views: Vec<View> = layout
        .cameras
        .iter()
        .zip(&pictures)
        .enumerate()
        .filter_map(|(i, (c, p))| {
            // Le détourage du réseau, sinon le vrai.
            let cut = std::fs::read(dir.join(format!("{i:02}.cut")))
                .ok()
                .or_else(|| {
                    let b = std::fs::read(dir.join(format!("{i:02}.mask"))).ok()?;
                    let m = Picture::decode(&b, "masque").ok()?;
                    Some(m.data.iter().step_by(3).copied().collect())
                })?;
            let mut v = View::new(p, &cut, c.as_ref()?, scale);
            // La feuille est détourée aussi : on ne sait pas ce qu'elle cache.
            v.forget(|v, i| {
                let d = v.lift(
                    Vec2::new((i % v.w) as f32 + 0.5, (i / v.w) as f32 + 0.5),
                    1.0,
                ) - v.eye;
                let p = v.eye - d * (v.eye.z / d.z);
                d.z < 0.0 && found.covers(p.truncate().as_dvec2())
            });
            Some(v)
        })
        .collect();
    println!("mètres par unité : {:.6}", found.scale);
    println!("photos redressées {:.1} s", start.elapsed().as_secs_f32());
    let shell = hull(&views, 4_000_000).context("enveloppe vide")?.surface();
    let shape = build(
        &views,
        4_000_000,
        std::env::args().nth(2).is_some(),
        &mut |v| {
            eprintln!(
                "  forme {:3.0} % {:.1} s",
                v * 100.0,
                start.elapsed().as_secs_f32()
            );
            true
        },
    )?;
    println!(
        "paroi : {:?} cm",
        shape.wall.map(|w| w as f64 * found.scale * 100.0)
    );
    let want = nums(&truth["taille"]);
    let volume = truth["volume"].as_f64().context("volume")?;
    for (name, s) in [("enveloppe", shell), ("forme", shape.surface)] {
        let mut s = s;
        for p in &mut s.points {
            *p *= found.scale as f32;
        }
        let z = s.size().context("vide")?;
        println!(
            "{name} : {:+.1} % {:+.1} % {:+.1} %, volume {:+.1} %, {} triangles",
            (z.length / want[0] - 1.0) * 100.0,
            (z.width / want[1] - 1.0) * 100.0,
            (z.height / want[2] - 1.0) * 100.0,
            (s.volume() / volume - 1.0) * 100.0,
            s.faces.len()
        );
        let mut text = String::new();
        // Quatrième valeur : poids des mesures en ce sommet (0 : deviné).
        for (i, p) in s.points.iter().enumerate() {
            let w = if name == "forme" { shape.seen[i] } else { 0.0 };
            text += &format!("v {} {} {} {w}\n", p.x, p.y, p.z);
        }
        for f in &s.faces {
            text += &format!("f {} {} {}\n", f[0] + 1, f[1] + 1, f[2] + 1);
        }
        std::fs::write(dir.join(format!("{name}.obj")), text)?;
        // Aperçu ombré, de deux côtés.
        let bvh = Bvh::new(&s);
        let n = s.normals();
        let r = z.largest();
        for (k, a) in [0.6f64, 3.7].into_iter().enumerate() {
            let eye = DVec3::new(a.cos(), a.sin(), 0.9) * r * 1.6;
            let c = Camera::look_at(eye, DVec3::Z * z.height * 0.5, 700.0, [500, 400]);
            let data = (0..200_000u32)
                .flat_map(|i| {
                    let d = c
                        .ray(DVec2::new(f64::from(i % 500), f64::from(i / 500)))
                        .as_vec3();
                    let v = bvh.cast(eye.as_vec3(), d, f32::INFINITY).map_or(30.0, |h| {
                        let f = s.faces[h.face as usize].map(|i| n[i as usize]);
                        let m = f[0] * (1.0 - h.uv[0] - h.uv[1]) + f[1] * h.uv[0] + f[2] * h.uv[1];
                        90.0 + 160.0 * m.normalize().dot(Vec3::new(0.4, -0.3, 0.85)).max(-0.5)
                    });
                    [v as u8; 3]
                })
                .collect();
            std::fs::write(
                dir.join(format!("{name}{k}.png")),
                Picture {
                    size: [500, 400],
                    data,
                    focal: None,
                }
                .png()?,
            )?;
        }
    }
    println!("total {:.1} s", start.elapsed().as_secs_f32());
    Ok(())
}
