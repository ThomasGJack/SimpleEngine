//! Banc d'essai d'une seule photo : `devine <poids TripoSR> <hauteur m> <photo.png> <masque|->
//! <sortie.png> [vérité.json]`.
use anyhow::Context;
use glam::{DVec3, Vec3};
use se_photo::chain::{Order, Scale};
use se_photo::geom::Camera;
use se_photo::guess::guessed;
use se_photo::nets::Guesser;
use se_photo::nn::{Cpu, Weights};
use se_photo::skin::paint::show;
use se_photo::{Picture, to_srgb};

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let w = Weights::open(a[0].as_ref())?;
    let net = Guesser::new(&w)?;
    let p = Picture::decode(&std::fs::read(&a[2])?, "photo")?;
    let mask: Vec<u8> = if a[3].ends_with(".mask") {
        Picture::decode(&std::fs::read(&a[3])?, "")?
            .data
            .iter()
            .step_by(3)
            .copied()
            .collect()
    } else {
        std::fs::read(&a[3])?
    };
    let order = Order {
        scale: Scale::Height(a[1].parse()?),
        triangles: 8000,
        texture: 1024,
        lods: 1,
        hollow: false,
    };
    let start = std::time::Instant::now();
    let o = guessed(&Cpu, &net, &p, &mask, &order, &mut |_, _| true)?;
    println!(
        "{:.1} s, {:.3} × {:.3} × {:.3} m, {:?}",
        start.elapsed().as_secs_f32(),
        o.size.length,
        o.size.width,
        o.size.height,
        o.notes
    );
    if let Some(t) = a.get(5) {
        let t: serde_json::Value = serde_json::from_slice(&std::fs::read(t)?)?;
        println!(
            "vrai : {} volume {} contre {:.6}",
            t["taille"], t["volume"], o.volume
        );
    }
    let c = o.cameras[0].context("appareil")?;
    println!(
        "site de l'appareil : {:.0} degrés",
        (-c.rot.row(2).z).asin().to_degrees()
    );
    let l = &o.levels[0];
    let shots = [
        Camera {
            focal: c.focal * 600.0 / f64::from(c.size[0]),
            size: [600, c.size[1] * 600 / c.size[0]],
            ..c
        },
        Camera::look_at(
            DVec3::new(1.4, 1.0, 0.8) * o.size.largest() * 1.3,
            DVec3::Z * o.size.height * 0.5,
            600.0,
            [600, 450],
        ),
        Camera::look_at(
            DVec3::new(-1.4, 1.0, 0.8) * o.size.largest() * 1.3,
            DVec3::Z * o.size.height * 0.5,
            600.0,
            [600, 450],
        ),
    ];
    let mut data = vec![20u8; 1800 * 450 * 3];
    for (k, c) in shots.iter().enumerate() {
        let (image, on) = show(&l.surface, &l.uv, &l.paint, c);
        for (i, v) in image
            .iter()
            .enumerate()
            .filter(|(i, _)| on[*i] && i / 600 < 450)
        {
            let at = (i / 600 * 1800 + k * 600 + i % 600) * 3;
            let v: Vec3 = *v;
            data[at..at + 3].copy_from_slice(
                &v.to_array()
                    .map(|v| (to_srgb(v.clamp(0.0, 1.0)) * 255.0) as u8),
            );
        }
    }
    std::fs::write(
        &a[4],
        Picture {
            size: [1800, 450],
            data,
            focal: None,
        }
        .png()?,
    )?;
    Ok(())
}
