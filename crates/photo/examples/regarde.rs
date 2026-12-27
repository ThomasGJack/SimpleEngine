//! Ce que SigLIP reconnaît sur des photos : `regarde <poids> <dossier>…` (dossiers de `studio`).
use anyhow::Context;
use se_photo::know::Knowledge;
use se_photo::nets::Looker;
use se_photo::nn::{Cpu, Weights};
use se_photo::{Picture, cut};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let w = Weights::open(args.next().context("poids")?.as_ref())?;
    let net = Looker::new(&w)?;
    for dir in args {
        let mut looks = Vec::new();
        for i in [0, 6, 13] {
            let p = Picture::decode(&std::fs::read(format!("{dir}/{i:02}.png"))?, "photo")?;
            let m = Picture::decode(&std::fs::read(format!("{dir}/{i:02}.mask"))?, "masque")?;
            let mask: Vec<u8> = m.data.iter().step_by(3).copied().collect();
            looks.push(cut::look_at(&Cpu, &net, &p, &mask)?);
        }
        let seen = Knowledge::builtin()?.read(&looks);
        println!(
            "{} : {} ; {} ; {:?}",
            dir.rsplit('/').next().unwrap_or_default(),
            seen.matters
                .iter()
                .take(3)
                .map(|(m, p)| format!("{} {:.0} %", m.name, p * 100.0))
                .collect::<Vec<_>>()
                .join(", "),
            seen.kinds
                .iter()
                .take(3)
                .map(|(m, p)| format!("{} {:.0} %", m.id, p * 100.0))
                .collect::<Vec<_>>()
                .join(", "),
            seen.warnings
                .iter()
                .map(|w| w.split(' ').take(4).collect::<Vec<_>>().join(" "))
                .collect::<Vec<_>>(),
        );
    }
    Ok(())
}
