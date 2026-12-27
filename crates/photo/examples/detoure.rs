//! Détoure toutes les photos d'un dossier : `detoure <poids BiRefNet> <dossier>…`.
use anyhow::Context;
use se_photo::nets::Cutout;
use se_photo::nn::{Cpu, Weights};
use se_photo::{Picture, cut};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let w = Weights::open(args.next().context("poids")?.as_ref())?;
    let net = Cutout::new(&w)?;
    for dir in args {
        for i in 0.. {
            let Ok(b) = std::fs::read(format!("{dir}/{i:02}.png")) else {
                break;
            };
            let p = Picture::decode(&b, "photo")?;
            std::fs::write(format!("{dir}/{i:02}.cut"), cut::trim(&Cpu, &net, &p)?)?;
        }
    }
    Ok(())
}
