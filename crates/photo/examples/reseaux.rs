//! Fait tourner un réseau sur des nombres bruts, pour le comparer à l'original :
//! `reseaux <triposr|birefnet|siglip> <poids> <entrée.f32> <sortie.f32> [cpu|gpu]`.

use anyhow::{Context, bail};
use se_photo::PhotoError;
use se_photo::nets::{Cutout, Guesser, Looker};
use se_photo::nn::{Compute, Cpu, Gpu, Weights};

fn run<C: Compute>(c: &C, net: &str, w: &Weights, x: &[f32]) -> anyhow::Result<Vec<f32>> {
    Ok(match net {
        "triposr" => {
            let t = Guesser::new(w)?.read(c, x, &mut |_| Ok::<(), PhotoError>(()))?;
            let points: Vec<[f32; 3]> = (0..4096)
                .map(|i| [i % 16, i / 16 % 16, i / 256].map(|v| (v as f32 + 0.5) / 8.0 * 0.6 - 0.6))
                .collect();
            t.query(&points).concat()
        }
        "birefnet" => Cutout::new(w)?.mask(c, x)?,
        "siglip" => Looker::new(w)?.look(c, x)?,
        _ => bail!("réseau « {net} » inconnu : triposr, birefnet, siglip"),
    })
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [net, weights, input, output, rest @ ..] = args.as_slice() else {
        bail!("usage : reseaux <réseau> <poids> <entrée.f32> <sortie.f32> [cpu|gpu]");
    };
    let w = Weights::open(weights.as_ref())?;
    let x: Vec<f32> = std::fs::read(input)
        .context("entrée")?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect();
    let start;
    let out = if rest.first().is_some_and(|m| m == "gpu") {
        let gpu = Gpu::open_any()?;
        println!("carte : {}", gpu.name());
        start = std::time::Instant::now();
        run(&gpu, net, &w, &x)?
    } else {
        start = std::time::Instant::now();
        run(&Cpu, net, &w, &x)?
    };
    println!("{net} : {:.2} s", start.elapsed().as_secs_f32());
    let bytes: Vec<u8> = out.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(output, bytes)?;
    Ok(())
}
