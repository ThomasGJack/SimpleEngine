//! Banc d'essai de la chaîne complète sur un dossier produit par `studio` : dimensions, volume et
//! image comparés à la vérité, une photo sur dix mise de côté : `objet <dossier> [creux]`.

use anyhow::Context;
use glam::{DMat3, DVec3, Vec3};
use se_photo::chain::{Order, Scale, measured};
use se_photo::geom::Camera;
use se_photo::shape::ground::Yardstick;
use se_photo::skin::paint::show;
use se_photo::{Picture, to_linear, to_srgb};

fn main() -> anyhow::Result<()> {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).context("dossier attendu")?);
    let hollow = std::env::args().nth(2).is_some();
    let truth: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("verite.json"))?)?;
    let views = truth["vues"].as_array().context("vues")?;
    let (mut pictures, mut masks) = (Vec::new(), Vec::new());
    for i in 0..views.len() {
        pictures.push(Picture::decode(&std::fs::read(dir.join(format!("{i:02}.png")))?, "photo")?);
        masks.push(match std::fs::read(dir.join(format!("{i:02}.cut"))) {
            Ok(m) => m,
            Err(_) => {
                let m = Picture::decode(&std::fs::read(dir.join(format!("{i:02}.mask")))?, "")?;
                m.data.iter().step_by(3).copied().collect()
            }
        });
    }
    let kept: Vec<bool> = (0..views.len()).map(|i| i % 10 != 5 || std::env::var_os("SE_TOUTES").is_some()).collect();
    let start = std::time::Instant::now();
    let order = Order {
        scale: Scale::Beside(Yardstick::Sheet),
        triangles: 8000,
        texture: 1024,
        lods: 2,
        hollow,
    };
    let mut last = String::new();
    let o = measured(&pictures, &masks, &kept, &order, &mut |what, _| {
        if what != last {
            eprintln!("  {:5.1} s {what}", start.elapsed().as_secs_f32());
            last = what.into();
        }
        true
    })?;
    let time = start.elapsed().as_secs_f32();
    let nums = |v: &serde_json::Value| -> Vec<f64> {
        v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()).unwrap_or_default()
    };
    let (want, volume) = (nums(&truth["taille"]), truth["volume"].as_f64().context("volume")?);
    // Photos mises de côté : l'objet rendu sous le même angle, remis dans la lumière moyenne.
    let mut gaps = Vec::new();
    for i in (0..views.len()).filter(|i| !kept[*i]) {
        let Some(c) = o.cameras[i] else { continue };
        let l = &o.levels[0];
        let (image, on) = show(&l.surface, &l.uv, &l.paint, &Camera { k: c.k, ..c });
        let photo: Vec<Vec3> = pictures[i]
            .data
            .chunks_exact(3)
            .map(|p| Vec3::new(p[0].into(), p[1].into(), p[2].into()) / 255.0)
            .map(|p| Vec3::from_array(p.to_array().map(to_linear)))
            .collect();
        let both = |k: &usize| on[*k] && masks[i][*k] > 127;
        let all: Vec<usize> = (0..on.len()).filter(both).collect();
        let any = (0..on.len()).filter(|k| on[*k] || masks[i][*k] > 127).count();
        let k = all.iter().map(|k| photo[*k]).sum::<Vec3>()
            / all.iter().map(|k| image[*k]).sum::<Vec3>().max(Vec3::splat(1e-6));
        let srgb = |c: Vec3| Vec3::from_array(c.to_array().map(|v| to_srgb(v.clamp(0.0, 1.0))));
        let gap = all
            .iter()
            .map(|p| (srgb(image[*p] * k) - srgb(photo[*p])).abs().element_sum() / 3.0)
            .sum::<f32>()
            / all.len().max(1) as f32;
        gaps.push(format!("{:.3} (recouvrement {:.3})", gap, all.len() as f32 / any as f32));
        let mut data = pictures[i].data.clone();
        for (p, d) in data.chunks_exact_mut(3).enumerate() {
            if on[p] {
                d.copy_from_slice(&srgb(image[p] * k).to_array().map(|v| (v * 255.0) as u8));
            }
        }
        std::fs::write(dir.join(format!("cote{i}.png")), Picture { size: pictures[i].size, data, focal: None }.png()?)?;
    }
    std::fs::write(dir.join("texture.png"), o.levels[0].paint.picture().png()?)?;
    // Couleurs propres vues de trois quarts, sans lumière.
    let l = &o.levels[0];
    let eye = DVec3::new(0.7, 0.6, 0.6) * o.size.largest() * 1.9;
    let c = Camera::look_at(eye, DVec3::Z * o.size.height * 0.45, 700.0, [500, 400]);
    for (n, l) in [(0, l), (2, &o.levels[2])] {
        let (image, on) = show(&l.surface, &l.uv, &l.paint, &c);
        let data = image
            .iter()
            .zip(&on)
            .flat_map(|(c, on)| {
                let c = if *on { *c } else { Vec3::splat(0.02) };
                c.to_array().map(|v| (to_srgb(v.clamp(0.0, 1.0)) * 255.0) as u8)
            })
            .collect();
        std::fs::write(dir.join(format!("nu{n}.png")), Picture { size: [500, 400], data, focal: None }.png()?)?;
    }
    if std::env::var_os("SE_COUPES").is_some() {
        let s = &o.levels[0].surface;
        let (lo, hi) = s.bounds().context("vide")?;
        let axis = o.size;
        println!("  taille {axis:?}");
        for k in 0..12 {
            let (a, b) = (lo.z + (hi.z - lo.z) * k as f32 / 12.0, lo.z + (hi.z - lo.z) * (k + 1) as f32 / 12.0);
            let q: Vec<Vec3> = s.points.iter().copied().filter(|p| p.z >= a && p.z <= b).collect();
            let part = se_photo::geom::Surface { points: q, faces: vec![] };
            println!("  {k:2} {} pts {:?}", part.points.len(), part.size().map(|s| (s.length, s.width)));
        }
    }
    let _ = DMat3::IDENTITY;
    println!(
        "{:+.1} % {:+.1} % {:+.1} %, volume {:+.1} % ({:+.1} % au modèle fin) ; inventé {:.0} % ; écart d'image {} ; paroi {:?} mm ; triangles {:?} ; {time:.1} s",
        (o.size.length / want[0] - 1.0) * 100.0,
        (o.size.width / want[1] - 1.0) * 100.0,
        (o.size.height / want[2] - 1.0) * 100.0,
        (o.volume / volume - 1.0) * 100.0,
        (l.surface.volume() / volume - 1.0) * 100.0,
        o.invented * 100.0,
        gaps.join(", "),
        o.wall.map(|w| (w * 1000.0).round()),
        o.levels.iter().map(|l| l.surface.faces.len()).collect::<Vec<_>>(),
    );
    for n in &o.notes {
        println!("  · {n}");
    }
    Ok(())
}
