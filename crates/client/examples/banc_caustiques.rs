//! Coût de la lumière concentrée (phase 212) : une piscine et dix objets de verre au bord, en
//! « haute » 1080p, caustiques allumées puis coupées par tranches alternées dans la même partie. Même
//! mesure en leur tournant le dos, puis devant une vitre plate : la différence doit alors être nulle.
//! Un seul verre, à 4 m, doit coûter bien moins que dix de près.
//!
//! ```text
//! cargo run --release -p client --example banc_caustiques -- --size 1920x1080 --frames 60 --rounds 10
//! ```

use anyhow::{Context, Result, bail};
use client::fidelity::caustics::{CROWN, camera, glass, prism, sun, tumbler, water, white};
use glam::{Mat4, Vec2, Vec3};
use se_render::{
    Frame3d, ModelData, ModelInstance, OffscreenRenderer, PostSettings, Quality, RenderProfile,
};

struct Options {
    size: (u32, u32),
    frames: u32,
    rounds: u32,
}

fn options() -> Result<Options> {
    let mut o = Options {
        size: (1920, 1080),
        frames: 60,
        rounds: 10,
    };
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("valeur absente après {name}"))?;
        match name.as_str() {
            "--size" => {
                let (w, h) = value.split_once('x').context("taille : LARGEURxHAUTEUR")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--frames" => o.frames = value.parse()?,
            "--rounds" => o.rounds = value.parse()?,
            _ => bail!("option « {name} » inconnue ; options : --size, --frames, --rounds"),
        }
    }
    Ok(o)
}

fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

/// Temps des passes de caustiques seules (ms).
fn own_passes(p: &RenderProfile) -> f32 {
    let own = p.passes.iter().filter(|p| p.name.starts_with("caustiques"));
    own.map(|p| p.ms).sum()
}

fn main() -> Result<()> {
    let o = options()?;
    let mut r = OffscreenRenderer::new(o.size.0, o.size.1)?;
    let support = r.gpu().ray_tracing();
    if !support.ray_query {
        bail!("sans ray tracing : {}", support.reason);
    }
    println!("{}", r.gpu().adapter_summary());
    let block = r.load_model(&ModelData::cube(1.0, [1.0; 4]))?;
    let cup = r.load_model(&tumbler())?;
    let wedge = r.load_model(&prism(0.08, 0.2))?;
    let put = |model, at: Mat4, material| ModelInstance {
        material: Some(material),
        ..ModelInstance::new(model, at)
    };
    let mut all = Vec::new();
    // Bassin de 8 m, puis une margelle de 4 m devant.
    for (at, size) in [
        ([0.0, -2.6, 0.0], [8.4, 0.2, 8.4]),
        ([4.1, -1.2, 0.0], [0.2, 2.6, 8.4]),
        ([-4.1, -1.2, 0.0], [0.2, 2.6, 8.4]),
        ([0.0, -1.2, -4.1], [8.0, 2.6, 0.2]),
        ([0.0, -1.25, 6.0], [8.4, 2.7, 4.0]),
    ] {
        let place = Mat4::from_translation(Vec3::from(at)) * Mat4::from_scale(Vec3::from(size));
        all.push(put(block, place, white(0.6)));
    }
    for k in 0..10 {
        let at = Vec3::new(k as f32 * 0.16 - 0.72, 0.1005, 4.6 + 0.1 * (k % 3) as f32);
        let (model, lift) = if k % 2 == 0 {
            (cup, 0.0)
        } else {
            (wedge, 0.03)
        };
        let place = Mat4::from_translation(at + Vec3::Y * lift);
        all.push(put(model, place, glass(CROWN)));
    }
    let pools = [water(Vec3::ZERO, Vec2::splat(8.0), 2.5, 0.1, 0.05)];
    let eye = Vec3::new(0.0, 0.75, 5.6);
    let floor =
        Mat4::from_translation(Vec3::Y * -0.5) * Mat4::from_scale(Vec3::new(30.0, 1.0, 30.0));
    let pane = Mat4::from_translation(Vec3::Y * 0.8) * Mat4::from_scale(Vec3::new(1.2, 1.4, 0.006));
    let ground = put(block, floor, white(0.5));
    let one_pane = [ground, put(block, pane, glass(CROWN))];
    let one_cup = [
        ground,
        put(cup, Mat4::from_translation(Vec3::Y * 5e-4), glass(CROWN)),
    ];
    let far = camera(Vec3::new(0.0, 1.6, 3.7), Vec3::new(0.0, 0.3, 0.0));
    let views: [(_, _, &[_], &[_]); 4] = [
        (
            "piscine et dix verres",
            camera(eye, Vec3::new(0.0, -0.4, 3.0)),
            &all,
            &pools,
        ),
        (
            "dos tourné",
            camera(eye, Vec3::new(0.0, 0.4, 9.0)),
            &all,
            &pools,
        ),
        ("une vitre", far, &one_pane, &[]),
        ("un verre à 4 m", far, &one_cup, &[]),
    ];
    for (name, view, all, pools) in views {
        let mut f = Frame3d {
            light: sun(Vec3::new(0.3, -0.9, 0.1), 3.0),
            water: pools,
            continuous: true,
            ray_traced_shadows: true,
            post: PostSettings::preset(Quality::High),
            ..Frame3d::new(view, all)
        };
        f.light.ambient = Vec3::splat(0.2);
        f.light.shadows = true;
        let mut totals = [Vec::new(), Vec::new()];
        let mut processor = [Vec::new(), Vec::new()];
        let mut own = Vec::new();
        for round in 0..=o.rounds {
            for (side, on) in [true, false].into_iter().enumerate() {
                f.post.ray_tracing.caustics = on;
                for k in 0..o.frames {
                    f.time += 1.0 / 60.0;
                    r.draw_3d(&f)?;
                    r.gpu().wait_idle()?;
                    // Le premier tour compile, et chaque tranche commence par un changement.
                    if round == 0 || k < o.frames / 4 {
                        continue;
                    }
                    let p = r.renderer_3d()?.profile();
                    totals[side].push(p.gpu_ms);
                    processor[side].push(p.cpu_ms);
                    if on {
                        own.push(own_passes(p));
                    }
                }
            }
        }
        let [with, without] = totals.each_mut().map(|v| median(v));
        let [cpu_with, cpu_without] = processor.each_mut().map(|v| median(v));
        println!(
            "{name} : GPU {with:.3} ms, {without:.3} sans, soit {:+.3} ms (passes propres {:.3}) ; processeur {cpu_with:.3} ms, {cpu_without:.3} sans, soit {:+.3} ms",
            with - without,
            median(&mut own),
            cpu_with - cpu_without
        );
    }
    Ok(())
}
