//! Liquides versés côte à côte, calculés pendant que l'image se dessine : coût d'une image et
//! du calcul au rythme d'une partie, et images d'une vidéo.
//!
//! ```text
//! cargo run --release -p client --example banc_ecoulement -- [--liquids honey,water]
//!     [--seconds 6] [--rate 15] [--quality ultra] [--size 1280x720] [--cells 40000]
//!     [--png dossier] [--scene cascade|poses] [--dry yes] [--exact yes] [--beside 4]
//!     [--afresh yes] [--turn 20]
//!     [--check 3 [--only vingt]]
//! ```
//!
//! `--scene cascade` : au lieu des becs, un ruisseau de 8 l/s tombe d'une marche de 50 cm, de la
//! nappe au volume et du volume à la nappe. `--scene poses` : vingt fonds de liquide endormis.
//!
//! `--beside` : fils réservés aux liquides (d'office : [`se_core::par_beside`]).
//! `--dry yes` : le même décor sans liquide. `--exact yes` : calcul complet, tout au plus fin.
//! `--afresh yes` : les liquides arrêtés recalculés à chaque image, au lieu de garder leur couleur.
//! `--turn 20` : la caméra tourne autour du décor, en degrés par seconde.
//!
//! `--check 3` : le bilan de la phase 185, en trois passages : chaque scène sans puis avec ses
//! liquides, et ce qu'ils ajoutent à l'image face à la limite visée. Seul `--seconds` y change encore
//! quelque chose : la durée de chaque scène. `--only vingt` : seulement les scènes dont le nom contient
//! ce mot.
//!
//! `--rate` : débit de chaque bec (ml/s). Sans `--png`, le banc tient le rythme de 60 images par
//! seconde et mesure ; avec, il enregistre chaque image à la place.

use std::collections::BTreeSet;

use anyhow::{Context, Result, bail};
use client::fidelity::pour::{PourScene, PourTrial, Second, run};
use se_render::OffscreenRenderer;

/// Une scène du bilan, et sa limite (ms).
struct Case {
    name: &'static str,
    trial: PourTrial,
    limit: f64,
    /// La limite porte sur l'image entière, pas sur ce que les liquides ajoutent.
    whole: bool,
}

fn cases() -> Vec<Case> {
    let taps = |liquids: &[&str]| PourTrial {
        liquids: liquids.iter().map(|l| (*l).to_owned()).collect(),
        quality: "high".to_owned(),
        ..PourTrial::default()
    };
    let two = ["honey", "water"];
    vec![
        Case {
            name: "miel et eau",
            trial: taps(&two),
            limit: 3.0,
            whole: false,
        },
        Case {
            name: "cinq liquides",
            trial: taps(&["honey", "water", "olive_oil", "mud", "lava_basalt"]),
            limit: 4.5,
            whole: false,
        },
        Case {
            name: "vingt posés",
            trial: PourTrial {
                scene: PourScene::Settled,
                seconds: 4.0,
                ..taps(&two)
            },
            limit: 0.3,
            whole: false,
        },
        Case {
            name: "cascade 1080p",
            trial: PourTrial {
                scene: PourScene::Cascade,
                size: (1920, 1080),
                seconds: 10.0,
                ..taps(&two)
            },
            limit: 1000.0 / 60.0,
            whole: true,
        },
    ]
}

/// Valeur du milieu.
fn median(mut all: Vec<f64>) -> f64 {
    all.sort_by(f64::total_cmp);
    all.get(all.len() / 2).copied().unwrap_or(0.0)
}

/// Le bilan : `passes` fois chaque scène, sans puis avec ses liquides.
fn check(passes: u32, seconds: Option<f64>, only: Option<&str>) -> Result<()> {
    let mut cases = cases();
    if let Some(only) = only {
        cases.retain(|c| c.name.contains(only));
        if cases.is_empty() {
            bail!(
                "--only : aucune scène « {only} » ; scènes : miel et eau, cinq liquides, vingt posés, cascade 1080p"
            );
        }
    }
    for case in &mut cases {
        case.trial.seconds = seconds.unwrap_or(case.trial.seconds);
    }
    // Par scène : secondes sans liquide, secondes avec.
    let mut found: Vec<[Vec<Second>; 2]> = cases.iter().map(|_| Default::default()).collect();
    for pass in 1..=passes {
        for (case, found) in cases.iter().zip(&mut found) {
            for (dry, found) in [true, false].into_iter().zip(found) {
                let trial = PourTrial {
                    dry,
                    ..case.trial.clone()
                };
                let mut renderer =
                    OffscreenRenderer::new(trial.size.0, trial.size.1).context("pas de GPU")?;
                let kind = if dry { "sans liquide" } else { "avec" };
                println!("passage {pass}, {}, {kind}", case.name);
                let seconds = run(&mut renderer, &trial, |line| println!("  {line}"))?;
                // La première seconde règle encore l'image et la finesse.
                let settling = usize::from(seconds.len() > 1);
                found.extend(seconds.into_iter().skip(settling));
            }
        }
    }
    println!(
        "\n| Scène | Image sans | Image avec | Ajouté | Tick | GPU | Calcul à part | Eau ralentie | Retards | Limite |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|");
    for (case, [dry, wet]) in cases.iter().zip(&found) {
        let of = |all: &[Second], f: fn(&Second) -> f64| median(all.iter().map(f).collect());
        let (without, with) = (of(dry, |s| s.image.mean()), of(wet, |s| s.image.mean()));
        let added = with - without;
        let judged = if case.whole { with } else { added };
        let late = wet.iter().map(|s| s.late_now).sum::<u32>();
        println!(
            "| {} | {without:.2} | {with:.2} | {added:.2} | {:+.2} | {:+.2} | {:.2} | {:.0} % | {} | {} {:.1} ms : {} |",
            case.name,
            of(wet, |s| s.tick.mean()) - of(dry, |s| s.tick.mean()),
            of(wet, |s| s.gpu.mean()) - of(dry, |s| s.gpu.mean()),
            of(wet, |s| s.flow.mean()),
            100.0 * wet.iter().map(|s| s.slowed).sum::<f64>() / wet.len().max(1) as f64,
            late,
            if case.whole { "image" } else { "ajouté" },
            case.limit,
            // La médiane cache les à-coups.
            match (judged < case.limit, late) {
                (false, _) => "DÉPASSÉE",
                (true, 0) => "tenue",
                (true, _) => "tenue en moyenne, À-COUPS",
            }
        );
    }
    println!("\nCe que les liquides ajoutent aux étapes du dessin (ms), les plus fortes :");
    for (case, [dry, wet]) in cases.iter().zip(&found) {
        let of = |all: &[Second], name: &str| {
            median(
                (all.iter())
                    .map(|s| s.stages.get(name).copied().unwrap_or(0.0))
                    .collect(),
            )
        };
        let names: BTreeSet<&String> = wet.iter().flat_map(|s| s.stages.keys()).collect();
        let mut added: Vec<(f64, &String)> = (names.into_iter())
            .map(|name| (of(wet, name) - of(dry, name), name))
            .collect();
        added.sort_by(|a, b| b.0.abs().total_cmp(&a.0.abs()));
        println!("{} :", case.name);
        for (ms, name) in added.iter().take(14) {
            println!("  {ms:+.2} {name}");
        }
    }
    Ok(())
}

type Options = (PourTrial, Option<u32>, Option<f64>, Option<String>);

fn parse() -> Result<Options> {
    let mut o = PourTrial::default();
    let (mut passes, mut seconds, mut only) = (None, None, None);
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{arg} attend une valeur"))?;
        match arg.as_str() {
            "--liquids" => o.liquids = value.split(',').map(str::to_owned).collect(),
            "--seconds" => {
                o.seconds = value.parse()?;
                seconds = Some(o.seconds);
            }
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
                "cascade" => o.scene = PourScene::Cascade,
                "becs" => o.scene = PourScene::Taps,
                "poses" => o.scene = PourScene::Settled,
                _ => bail!("scène « {value} » inconnue ; scènes : becs, cascade, poses"),
            },
            "--dry" => o.dry = value == "yes",
            "--exact" => o.exact = value == "yes",
            "--afresh" => o.afresh = value == "yes",
            "--turn" => o.turn = value.parse()?,
            "--beside" => se_core::set_beside_threads(value.parse()?),
            "--only" => only = Some(value),
            "--check" => passes = Some(value.parse()?),
            other => bail!(
                "option « {other} » inconnue ; options : --liquids, --seconds, --rate, --quality, --size, --cells, --png, --scene, --dry, --exact, --afresh, --turn, --beside, --check, --only"
            ),
        }
    }
    Ok((o, passes, seconds, only))
}

fn main() -> Result<()> {
    let (o, passes, seconds, only) = parse()?;
    let mut renderer = OffscreenRenderer::new(o.size.0, o.size.1).context("pas de GPU")?;
    println!(
        "{}, {}x{}, qualité {}, {} fils",
        renderer.gpu().adapter_summary(),
        o.size.0,
        o.size.1,
        o.quality,
        se_core::worker_threads()
    );
    if let Some(passes) = passes {
        drop(renderer);
        return check(passes, seconds, only.as_deref());
    }
    let seconds = run(&mut renderer, &o, |line| println!("  {line}"))?;
    // Chaque étape de la dernière seconde, la plus chère d'abord.
    let last = seconds.last().into_iter().flat_map(|s| &s.stages);
    let mut stages: Vec<_> = last.filter(|s| *s.1 >= 0.005).collect();
    stages.sort_by(|a, b| b.1.total_cmp(a.1));
    for (name, ms) in stages {
        println!("  {ms:.3} ms {name}");
    }
    Ok(())
}
