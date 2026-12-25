//! Liquides versés côte à côte, calculés pendant que l'image se dessine : coût d'une image et
//! du calcul au rythme d'une partie, et images d'une vidéo.
//!
//! ```text
//! cargo run --release -p client --example banc_ecoulement -- [--liquids honey,water]
//!     [--seconds 6] [--rate 15] [--quality ultra] [--size 1280x720] [--cells 40000]
//!     [--png dossier] [--scene cascade]
//! ```
//!
//! `--scene cascade` : au lieu des becs, un ruisseau de 8 l/s tombe d'une marche de 50 cm, de la
//! nappe au volume et du volume à la nappe.
//!
//! `--rate` : débit de chaque bec (ml/s). Sans `--png`, le banc tient le rythme de 60 images par
//! seconde et mesure ; avec, il enregistre chaque image à la place.

use anyhow::{Context, Result, bail};
use client::fidelity::pour::{PourTrial, run};
use se_render::OffscreenRenderer;

fn parse() -> Result<PourTrial> {
    let mut o = PourTrial::default();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--liquids" => o.liquids = value.split(',').map(str::to_owned).collect(),
            "--seconds" => o.seconds = value.parse()?,
            "--rate" => o.rate = value.parse()?,
            "--quality" => o.quality = value,
            "--size" => {
                let (w, h) = value
                    .split_once('x')
                    .context("--size : LARGEURxHAUTEUR attendu (ex. 1280x720)")?;
                o.size = (w.parse()?, h.parse()?);
            }
            "--cells" => o.cells = Some(value.parse()?),
            "--png" => o.png = Some(value.into()),
            "--scene" => match value.as_str() {
                "cascade" => o.cascade = true,
                "becs" => o.cascade = false,
                _ => bail!("scène « {value} » inconnue ; scènes : becs, cascade"),
            },
            other => bail!(
                "option « {other} » inconnue ; options : --liquids, --seconds, --rate, --quality, --size, --cells, --png, --scene"
            ),
        }
    }
    Ok(o)
}

fn main() -> Result<()> {
    let o = parse()?;
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, qualité {}, {} fils",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality,
        se_core::worker_threads()
    );
    run(&mut renderer, &o, |line| println!("  {line}"))?;
    Ok(())
}
