//! Phase 193 : portrait d'une tête, en temps réel et en image de référence.
//!
//! `cargo run --release -p se_render --example portrait -- [--tone 0..2] [--light soleil|ombre|lampe|contre-jour]
//! [--size L H] [--samples N] [--head ovale] [--distance m] [--hair court|long|boucle|afro|chignon|queue|herisse] [--length m]
//! [--curl 0..1] [--beard m] [--hat] [--out dossier]`
use anyhow::{Context, Result, bail};
use glam::{Mat4, Vec3};
use se_living::strands::{Cut, Style};
use se_render::*;

/// Trois teintes : mélanine et sang (`se_living::skin::tone`).
const TONES: [(f32, f32); 3] = [(0.03, 0.02), (0.11, 0.03), (0.36, 0.03)];
const HAIRS: [[f32; 3]; 3] = [
    [0.38, 0.24, 0.12],
    [0.06, 0.032, 0.018],
    [0.012, 0.009, 0.008],
];

fn cut_named(name: &str) -> Option<Cut> {
    Some(match name {
        "court" => Cut::Short,
        "long" => Cut::Long,
        "boucle" => Cut::Curly,
        "afro" => Cut::Afro,
        "chignon" => Cut::Bun,
        "queue" => Cut::Ponytail,
        "herisse" => Cut::Spiky,
        _ => return None,
    })
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (mut tones, mut lights) = (
        vec![0usize, 1, 2],
        vec!["soleil", "ombre", "lampe", "contre-jour"],
    );
    let (mut size, mut samples, mut out) = ((360, 440), 64u32, "/tmp/w/portrait".to_owned());
    let (mut head, mut distance, mut turn, mut aim) =
        ("ovale".to_owned(), 0.8f32, 25.0f32, 1.62f32);
    let mut quality = Quality::High;
    let (mut cut, mut length, mut curl, mut beard) = (None, 0.05f32, 0.0f32, 0.0f32);
    let (mut hat, mut plain, mut linear, mut full) = (false, false, false, false);
    let mut frames = 12;
    let mut side = 0.0f32;
    let mut weights: Vec<(String, f32)> = Vec::new();
    while let Some(a) = args.next() {
        let mut next = || args.next().with_context(|| format!("valeur après {a}"));
        match a.as_str() {
            "--tone" => tones = vec![next()?.parse()?],
            "--light" => {
                let v = next()?;
                lights.retain(|l| *l == v);
            }
            "--size" => size = (next()?.parse()?, next()?.parse()?),
            "--samples" => samples = next()?.parse()?,
            "--head" => head = next()?,
            "--distance" => distance = next()?.parse()?,
            "--turn" => turn = next()?.parse()?,
            "--quality" => {
                quality = match next()?.as_str() {
                    "medium" => Quality::Medium,
                    "ultra" => Quality::Ultra,
                    _ => Quality::High,
                }
            }
            "--hair" => cut = cut_named(&next()?),
            "--length" => length = next()?.parse()?,
            "--curl" => curl = next()?.parse()?,
            "--beard" => beard = next()?.parse()?,
            "--frames" => frames = next()?.parse()?,
            "--hat" => hat = true,
            // Peau sans pores ni rides : ne compare que la lumière.
            // Lumière telle quelle, sans courbe de film : pour mesurer un écart.
            "--linear" => linear = true,
            "--plain" => plain = true,
            "--full" => full = true,
            "--side" => side = next()?.parse()?,
            "--aim" => aim = next()?.parse()?,
            "--morph" => weights.push((next()?, next()?.parse()?)),
            "--out" => out = next()?,
            other => bail!("option inconnue : {other}"),
        }
    }
    std::fs::create_dir_all(&out)?;
    let assets = format!("{}/../../assets/characters", env!("CARGO_MANIFEST_DIR"));
    let mut r = OffscreenRenderer::new(size.0, size.1)?;
    let mut ids = Vec::new();
    for file in [
        format!("tete/tete_{head}.glb"),
        "yeux/yeux_ronds.glb".to_owned(),
    ] {
        let data = ModelData::from_glb_file(format!("{assets}/{file}"))?;
        let w: Vec<f32> = (data.morph_names().iter())
            .map(|n| {
                weights
                    .iter()
                    .find(|(m, _)| m == n)
                    .map_or(0.0, |(_, v)| *v)
            })
            .collect();
        let still = data.frozen(&[], &w);
        ids.push(r.load_model(&still)?);
        let beards = (beard > 0.0).then_some((Cut::Beard, beard));
        for (cut, length) in cut.map(|c| (c, length)).into_iter().chain(beards) {
            let style = Style {
                cut,
                length,
                curl: if cut == Cut::Beard { 0.15 } else { curl },
                density: 0.6,
                hat,
                seed: 4,
            };
            let start = std::time::Instant::now();
            if let Some(hair) = HairModel::new(&still, &style, 0, false) {
                println!(
                    "{cut:?} : {} triangles, {:.1} Mo, {:.0} ms",
                    hair.model.triangle_count(),
                    hair.bytes() as f32 / 1e6,
                    start.elapsed().as_secs_f32() * 1e3
                );
                ids.push(r.load_hair(&hair)?);
            }
        }
    }
    for tone in tones {
        let (melanin, blood) = TONES[tone.min(2)];
        let [red, green, blue] = se_living::skin::tone(melanin, blood);
        let looks = [LivingLook {
            fibers: cut.map_or(100.0, |cut| {
                Style {
                    cut,
                    length,
                    curl,
                    density: 0.6,
                    hat,
                    seed: 4,
                }
                .crossings()
            }),
            rooted: if cut.is_some() { 1.0 } else { 0.0 },
            pores: if plain { 0.0 } else { 0.5 },
            wrinkles: if plain { -0.25 } else { 0.1 },
            shaved: if beard > 0.0 { 1.0 } else { 0.0 },
            ..LivingLook::default()
                .with_skin([red, green, blue])
                .with_hair(HAIRS[tone.min(2)])
        }];
        let instances: Vec<ModelInstance> = ids
            .iter()
            .map(|id| {
                let mut i = ModelInstance::new(*id, Mat4::IDENTITY);
                i.tint = [red, green, blue, 1.0];
                i.living = Some(0);
                i
            })
            .collect();
        for light in &lights {
            let angle = turn.to_radians();
            let target = Vec3::new(side, aim, 0.0);
            let eye = target + Vec3::new(angle.sin(), 0.05, angle.cos()) * distance;
            let mut camera = Camera3d::look_at(eye, target);
            camera.fov_y = 26f32.to_radians();
            let mut frame = Frame3d::new(camera, &instances);
            frame.living = &looks;
            frame.post = PostSettings::preset(quality);
            frame.post.exposure.auto = false;
            if full {
                frame.post.culling.lod_error_px = 0.0;
            }
            if linear {
                frame.post.tonemap = Tonemap::None;
                frame.post.exposure.compensation = [-0.5, 0.5, 2.0][tone.min(2)];
            }
            frame.clear_color = [0.25, 0.27, 0.3, 1.0];
            frame.light.ambient = Vec3::ZERO;
            let lamp = [PointLight {
                position: Vec3::new(-0.7, 2.0, 0.9),
                color: Vec3::new(1.0, 0.86, 0.7),
                intensity: 2.6,
                range: 12.0,
                ..PointLight::default()
            }];
            match *light {
                "soleil" => frame.light.direction = Vec3::new(0.55, -0.6, -0.7).normalize(),
                "contre-jour" => {
                    frame.light.direction = Vec3::new(-0.25, -0.25, 0.95).normalize();
                    frame.clear_color = [0.1, 0.11, 0.12, 1.0];
                }
                "ombre" => frame.light.intensity = 0.0,
                _ => {
                    frame.light.intensity = 0.0;
                    frame.clear_color = [0.02, 0.02, 0.025, 1.0];
                    frame.point_lights = &lamp;
                }
            }
            let start = std::time::Instant::now();
            let name = format!("{out}/{light}-{tone}");
            if samples == 0 {
                // Le lissage dans le temps rassemble plusieurs images, comme en jeu.
                frame.continuous = true;
                for k in 1..frames {
                    frame.time = k as f32 / 60.0;
                    r.render_3d(&frame)?;
                }
                std::fs::write(format!("{name}-reel.png"), r.render_3d(&frame)?.to_png()?)?;
                println!("{light} {tone} ({:.1} s)", start.elapsed().as_secs_f32());
                continue;
            }
            let settings = PathTraceSettings {
                samples,
                ..PathTraceSettings::default()
            };
            let report = r.compare_with_reference(&frame, settings, CompareSettings::default())?;
            std::fs::write(format!("{name}-reel.png"), report.realtime.to_png()?)?;
            std::fs::write(
                format!("{name}-reference.png"),
                report.reference.image.to_png()?,
            )?;
            println!(
                "{light} {tone} : FLIP {:.3} ({:.1} s)",
                report.comparison.mean,
                start.elapsed().as_secs_f32()
            );
        }
    }
    Ok(())
}
