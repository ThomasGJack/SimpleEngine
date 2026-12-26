//! Phase 186 — la pièce de référence, face au calcul d'un autre logiciel.
//!
//! ```text
//! cargo run --release -p client --example banc_piece -- [--rooms piece_reference_jour]
//!     [--what points,reference,image] [--size 1920x1080] [--quality ultra,high] [--samples 1024]
//!     [--set '{"lueur":{"reflections":false}}'] [--settle 60] [--precision 0.003] [--most 1048576]
//!     [--points feuille_centre] [--png dossier] [--photos dossier]
//! ```
//!
//! - `points` : lux et cd/m² aux 37 points, après 0, 1, 2, 4, 8 et 32 rebonds ;
//! - `reference` : 576 zones de l'image de référence du moteur ;
//! - `image` : 576 zones et écart FLIP du rendu temps réel, dans chaque qualité.

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use client::fidelity::light::stand;
use client::fidelity::room::{
    self, BOUNCES, ROOMS, ZoneGap, compare_zones, measure_points, undo_display, with_room,
    with_room_set,
};
use se_ecs::{RenderQuality, RenderSettings};
use se_render::{CompareSettings, ImageData, OffscreenRenderer, PathTraceSettings, compare_images};

struct Args {
    rooms: Vec<String>,
    what: Vec<String>,
    size: (u32, u32),
    qualities: Vec<RenderQuality>,
    samples: u32,
    settle: u32,
    precision: f32,
    /// Tirages par point au plus.
    most: u32,
    points: Vec<String>,
    png: Option<PathBuf>,
    /// Photos calculées par Cycles (`11*_photo.png`), à la taille de l'image.
    photos: Option<PathBuf>,
    /// Réglages de rendu essayés par-dessus ceux de la scène (`RenderSettings`).
    set: serde_json::Value,
}

fn args() -> Result<Args> {
    let mut out = Args {
        rooms: ROOMS.map(str::to_owned).to_vec(),
        what: ["points", "reference", "image"].map(str::to_owned).to_vec(),
        size: (1920, 1080),
        qualities: vec![RenderQuality::Ultra, RenderQuality::High],
        samples: 1024,
        settle: 60,
        precision: 0.003,
        most: 1 << 20,
        points: Vec::new(),
        png: None,
        photos: None,
        set: serde_json::json!({}),
    };
    let list = |v: &str| v.split(',').map(str::to_owned).collect::<Vec<_>>();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let v = it
            .next()
            .with_context(|| format!("valeur manquante après {a}"))?;
        match a.as_str() {
            "--rooms" => out.rooms = list(&v),
            "--what" => out.what = list(&v),
            "--size" => {
                let (w, h) = v
                    .split_once('x')
                    .with_context(|| format!("--size attend LxH, reçu {v}"))?;
                out.size = (w.parse()?, h.parse()?);
            }
            "--quality" => {
                out.qualities = list(&v)
                    .iter()
                    .map(|q| RenderQuality::parse(q).with_context(|| format!("qualité « {q} »")))
                    .collect::<Result<_>>()?;
            }
            "--samples" => out.samples = v.parse()?,
            "--settle" => out.settle = v.parse()?,
            "--most" => out.most = v.parse()?,
            "--precision" => out.precision = v.parse()?,
            "--points" => out.points = list(&v),
            "--set" => out.set = serde_json::from_str(&v).context("--set")?,
            "--photos" => out.photos = Some(v.into()),
            "--png" => out.png = Some(v.into()),
            _ => bail!(
                "option inconnue « {a} » ; options : --rooms, --what, --size, --quality, --samples, --settle, --precision, --most, --points, --set, --png, --photos"
            ),
        }
    }
    Ok(out)
}

/// `settings` avec les champs de `over`, objet par objet.
fn with_set(settings: &RenderSettings, over: &serde_json::Value) -> Result<RenderSettings> {
    let mut all = serde_json::to_value(settings)?;
    for (key, value) in over.as_object().into_iter().flatten() {
        match (all.get_mut(key).and_then(|v| v.as_object_mut()), value) {
            (Some(known), serde_json::Value::Object(new)) => known.extend(new.clone()),
            _ => all[key] = value.clone(),
        }
    }
    Ok(serde_json::from_value(all)?)
}

fn percent(v: f32) -> String {
    format!("{:+.1} %", v * 100.0)
}

fn show(name: &str, gap: &ZoneGap) {
    println!(
        "  {name} : médiane {:.1} %, pire {:.1} % en {:?}, biais {}, {} zones lues",
        gap.median * 100.0,
        gap.worst.0 * 100.0,
        gap.worst.1,
        percent(gap.bias),
        gap.gaps.iter().flatten().count()
    );
    for line in gap.gaps.chunks(room::GRID.0 as usize) {
        let cells: Vec<String> = line
            .iter()
            .map(|g| g.map_or("  ·".to_owned(), |g| format!("{:+3.0}", g * 100.0)))
            .collect();
        println!("    {}", cells.join(" "));
    }
}

fn main() -> Result<()> {
    let args = args()?;
    let assets = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    if let Some(dir) = &args.png {
        std::fs::create_dir_all(dir)?;
    }
    let save = |name: String, image: &ImageData| -> Result<()> {
        if let Some(dir) = &args.png {
            std::fs::write(dir.join(format!("{name}.png")), image.to_png()?)?;
        }
        Ok(())
    };
    let wants = |what: &str| args.what.iter().any(|w| w == what);
    let mut renderer = OffscreenRenderer::new(args.size.0, args.size.1)?;
    println!("GPU : {}", renderer.gpu().adapter_summary());
    for name in &args.rooms {
        println!("{name}");
        if wants("points") {
            let start = std::time::Instant::now();
            for m in measure_points(
                &mut renderer,
                &assets,
                name,
                &args.points,
                (args.precision, args.most),
            )? {
                let gaps: Vec<String> = BOUNCES
                    .iter()
                    .enumerate()
                    .map(|(k, b)| {
                        let (got, want) = (m.lux[k], m.point.lux[k]);
                        format!("{b}: {got:.4} ({})", percent(got / want - 1.0))
                    })
                    .collect();
                let seen = m.luminance.map_or(String::new(), |l| {
                    format!(" | {l:.1} cd/m² ({})", percent(l / m.point.luminance - 1.0))
                });
                println!("  {:<28} {}{seen}", m.point.name, gaps.join("  "));
            }
            println!("  ({:.1} s)", start.elapsed().as_secs_f32());
        }
        let settings = PathTraceSettings {
            samples: args.samples,
            ..PathTraceSettings::default()
        };
        if !wants("reference") && !wants("image") {
            continue;
        }
        let look = (args.size, RenderQuality::High);
        let (truth, ev) = with_room(&mut renderer, &assets, name, look, |r, frame| {
            let out = r.render_reference(frame, settings)?;
            Ok((out.clone(), out.exposure_ev))
        })?;
        save(format!("{name}_reference"), &truth.image)?;
        let photo = match &args.photos {
            Some(dir) => {
                let file = match name.as_str() {
                    "piece_reference_jour" => "11a_jour_ciel_uniforme_photo.png",
                    "piece_reference_nuit" => "11b_nuit_lampe1_photo.png",
                    _ => "11b_nuit_deux_lampes_photo.png",
                };
                Some(ImageData::from_png_file(dir.join(file))?)
            }
            None => None,
        };
        // Zones blanches lues sur la photo : avec peu de tirages, le grain de notre référence en
        // ajoute partout.
        let seen = photo.as_ref().unwrap_or(&truth.image);
        let white: Vec<bool> = room::zone_luminance(&undo_display(seen, ev))
            .iter()
            .map(Option::is_none)
            .collect();
        show("référence", &compare_zones(name, &truth.hdr, &white)?);
        if !wants("image") {
            continue;
        }
        for quality in &args.qualities {
            let set = |s: &mut RenderSettings| {
                let own = with_set(s, &args.set);
                *s = own.unwrap_or_else(|e| {
                    eprintln!("--set ignoré : {e:#}");
                    s.clone()
                });
                s.quality = Some(*quality);
            };
            let start = std::time::Instant::now();
            let image = with_room_set(
                &mut renderer,
                &assets,
                name,
                (args.size, &set),
                |r, frame| {
                    let mut f = frame.clone();
                    f.dt = 1.0 / 60.0;
                    stand(r, &f, args.settle, true)
                },
            )?;
            save(format!("{name}_{quality:?}").to_lowercase(), &image)?;
            let flip = compare_images(&truth.image, &image, CompareSettings::default())?.mean;
            println!(
                "  {quality:?} : FLIP {flip:.3} face à la référence du moteur ({:.0} s)",
                start.elapsed().as_secs_f32()
            );
            if let Some(photo) = &photo {
                let flip = compare_images(photo, &image, CompareSettings::default())?.mean;
                println!("  {quality:?} : FLIP {flip:.3} face à la photo de Cycles");
            }
            let light = undo_display(&image, ev);
            show("temps réel", &compare_zones(name, &light, &white)?);
        }
    }
    Ok(())
}
