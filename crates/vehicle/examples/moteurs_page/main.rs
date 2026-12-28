//! Compare les moteurs du jeu à ceux de la page « Forge à sons », qui résolvent l'écoulement des
//! gaz : écart avec de vrais moteurs enregistrés, et coût (phase 227).
//!
//! ```text
//! cargo run --release -p se_vehicle --example moteurs_page
//! cargo run --release -p se_vehicle --example moteurs_page -- ecart
//! cargo run --release -p se_vehicle --example moteurs_page -- ecouter DOSSIER
//! cargo run --release -p se_vehicle --example moteurs_page -- brut NOM TR/MIN PÉDALE FICHIER.f64
//! ```
//!
//! `brut` écrit une seconde du calcul de la page, à comparer à la page elle-même.

mod page;

use std::error::Error;
use std::path::Path;
use std::time::Instant;

use page::{PageEngine, Parts};
use se_audio::motor::{MotorState, Synth, compare_bands, compare_played, steady, third_octaves};
use se_audio::write_wav;
use se_vehicle::block::{BLOCKS, block, describe_engine};
use serde::Deserialize;

const RATE: usize = 48_000;
/// Échantillons d'une image à 60 images par seconde.
const IMAGE: usize = RATE / 60;
/// Moteurs proches entendus à la fois.
const CLOSE: usize = 10;

#[derive(Deserialize)]
struct References {
    engine: Vec<Reference>,
}

/// Un vrai moteur réduit à ses niveaux par tiers d'octave.
#[derive(Deserialize)]
struct Reference {
    id: String,
    describe: String,
    rpm: f32,
    bands: Vec<[f32; 2]>,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [] => {
            timbres()?;
            costs()
        }
        ["ecart"] => gaps(),
        ["ecouter", folder] => listen(Path::new(folder)),
        ["brut", name, rpm, gas, file] => raw(name, rpm.parse()?, gas.parse()?, Path::new(file)),
        _ => Err(
            "attendu : rien, « ecart », « ecouter DOSSIER » ou « brut NOM TR/MIN PÉDALE FICHIER »"
                .into(),
        ),
    }
}

/// Moteur de la page tenu à `rpm`, une fois stable.
fn page_steady(parts: &Parts, rpm: f32, load: f32) -> Vec<f32> {
    let mut engine = PageEngine::new(parts);
    engine.rpm = rpm.into();
    engine.target = rpm.into();
    engine.gas = load.into();
    for _ in 0..RATE {
        engine.step();
    }
    (0..65_536).map(|_| engine.step() as f32).collect()
}

fn timbres() -> Result<(), Box<dyn Error>> {
    let text = include_str!("../../../fidelity/references/timbres_reels.toml");
    let references: References = toml::from_str(text)?;
    println!("Écart avec de vrais moteurs, par tiers d'octave (dB, plus petit = plus ressemblant)");
    for r in references.engine {
        let design = describe_engine(&r.describe, None)?.engine;
        let game = compare_bands(&r.bands, &design, r.rpm)?;
        let parts = Parts::of(&design);
        let page = compare_played(&r.bands, r.rpm, |load| page_steady(&parts, r.rpm, load))?;
        println!(
            "  {:<8} à {:>4.0} tr/min : jeu {:>5.1}, page {:>5.1}",
            r.id, r.rpm, game.gap_db, page.gap_db
        );
    }
    Ok(())
}

/// Moteurs comparés à l'oreille.
const HEARD: [&str; 5] = ["quatre-cylindres", "quatre-diesel", "v6", "v8", "v10"];

/// Écart de timbre entre le jeu et la page, au même niveau d'ensemble : par tiers d'octave.
fn gaps() -> Result<(), Box<dyn Error>> {
    let mut all = Vec::new();
    for name in HEARD {
        let design = block(name)?.engine;
        let parts = Parts::of(&design);
        println!("{name} : jeu moins page (dB) de 50 Hz à 5 kHz");
        for (share, load) in [(0.0, 0.0), (0.3, 0.3), (0.4, 1.0), (0.85, 1.0), (0.6, 0.0)] {
            let rpm = design.idle_rpm + share * (design.redline_rpm - design.idle_rpm);
            let bands = |samples: &[f32]| third_octaves(samples, RATE as u32);
            let game = bands(&steady(&design, rpm, load));
            let page = bands(&page_steady(&parts, rpm, load));
            let total = |b: &[[f32; 2]]| {
                10.0 * b
                    .iter()
                    .map(|b| 10f32.powf(b[1] / 10.0))
                    .sum::<f32>()
                    .log10()
            };
            let (a, b) = (total(&game), total(&page));
            // Ce qui est 40 dB sous le reste ne s'entend pas.
            let each: Vec<f32> = (game.iter().zip(&page))
                .map(|(g, p)| (g[1] - a).max(-40.0) - (p[1] - b).max(-40.0))
                .collect();
            let gap = each.iter().map(|v| v.abs()).sum::<f32>() / each.len() as f32;
            let row: String = each.iter().map(|v| format!("{v:4.0}")).collect();
            println!("  {rpm:>5.0} tr/min, pédale {load:.1} : {gap:4.1} |{row}");
            all.push(gap);
        }
    }
    println!(
        "Écart moyen : {:.2} dB",
        all.iter().sum::<f32>() / all.len() as f32
    );
    Ok(())
}

/// Temps de calcul d'une image (ms) : la médiane de cinq essais d'une demi-seconde de son.
fn cost(mut image: impl FnMut() -> f32) -> f32 {
    let mut loudest = 0.0_f32;
    for _ in 0..30 {
        loudest = loudest.max(image());
    }
    let mut times: [f32; 5] = std::array::from_fn(|_| {
        let start = Instant::now();
        for _ in 0..30 {
            loudest = loudest.max(image());
        }
        start.elapsed().as_secs_f32() * 1000.0 / 30.0
    });
    assert!(loudest > 0.0, "ce moteur se tait");
    times.sort_by(f32::total_cmp);
    times[2]
}

fn peak(samples: impl IntoIterator<Item = f32>) -> f32 {
    samples.into_iter().fold(0.0, |p, v| p.max(v.abs()))
}

fn costs() -> Result<(), Box<dyn Error>> {
    println!("Coût d'un moteur aux sept dixièmes de son régime (ms par image, calcul seul)");
    let mut all = Vec::new();
    for (name, _, _) in BLOCKS {
        let design = block(name)?.engine;
        let rpm = 0.7 * design.redline_rpm;
        let mut synth = Synth::new(&design);
        synth.set(MotorState {
            rpm,
            load: 0.9,
            ..MotorState::default()
        });
        let mut out = [0.0; IMAGE];
        let game = cost(|| {
            synth.render(&mut out);
            peak(out)
        });
        let mut engine = PageEngine::new(&Parts::of(&design));
        engine.rpm = rpm.into();
        engine.target = rpm.into();
        engine.gas = 0.9;
        let page = cost(|| peak((0..IMAGE).map(|_| engine.step() as f32)));
        println!(
            "  {name:<20} jeu {game:.3}, page {page:.3}, {:.1} fois",
            page / game
        );
        all.push([game, page]);
    }
    for first in [0, 9] {
        let [game, page] = [0, 1].map(|k| {
            (0..CLOSE)
                .map(|i| all[(first + i) % all.len()][k])
                .sum::<f32>()
        });
        println!(
            "{CLOSE} moteurs proches dès « {} » : jeu {game:.3}, page {page:.3} ms par image",
            BLOCKS[first].0
        );
    }
    Ok(())
}

/// Régime (part du régime maximal, 0 : ralenti) et pédale de l'essai à écouter, à `t` secondes.
fn drive(t: f32) -> [f32; 2] {
    match t {
        t if t < 1.5 => [0.0, 0.0],
        t if t < 4.5 => [0.95 * (t - 1.5) / 3.0, 1.0],
        t if t < 5.5 => [0.95, 1.0],
        t => [(0.95 * (1.0 - (t - 5.5) / 2.0)).max(0.0), 0.0],
    }
}

/// Resserre l'écart de niveau entre le ralenti et la pleine charge, qui dépasse 30 dB dans le calcul
/// de la page : au casque, le ralenti ne s'entendrait plus.
fn tighten(sound: &mut [f32]) {
    let slow = 1.0 / (0.15 * RATE as f32);
    let first = &sound[RATE / 4..RATE];
    let mut power = first.iter().map(|v| v * v).sum::<f32>() / first.len() as f32;
    for v in sound {
        power += (*v * *v - power) * slow;
        *v *= power.max(1e-12).powf(-0.35);
    }
}

/// Le même essai par les deux calculs, au même niveau : ralenti, montée, lever de pied.
fn listen(folder: &Path) -> Result<(), Box<dyn Error>> {
    const SECONDS: f32 = 9.0;
    std::fs::create_dir_all(folder)?;
    for name in HEARD {
        let design = block(name)?.engine;
        let mut synth = Synth::new(&design);
        let mut engine = PageEngine::new(&Parts::of(&design));
        let (mut game, mut page) = (Vec::new(), Vec::new());
        for i in 0..(SECONDS * 60.0) as u32 {
            let [share, load] = drive(i as f32 / 60.0);
            let rpm = design.idle_rpm + share * (design.redline_rpm - design.idle_rpm);
            synth.set(MotorState {
                rpm,
                load,
                ..MotorState::default()
            });
            let mut out = [0.0; IMAGE];
            synth.render(&mut out);
            game.extend(out);
            engine.target = rpm.into();
            engine.gas = load.into();
            page.extend((0..IMAGE).map(|_| engine.step() as f32));
        }
        for (model, mut sound) in [("jeu", game), ("page", page)] {
            tighten(&mut sound);
            // Même niveau moyen ; les pétarades, bien plus fortes, sont arrondies.
            let mean = sound.iter().map(|v| v * v).sum::<f32>() / sound.len() as f32;
            let gain = 0.12 / mean.sqrt().max(1e-6);
            sound.iter_mut().for_each(|v| *v = (*v * gain).tanh());
            let file = folder.join(format!("{name}-{model}.wav"));
            write_wav(&file, &[sound.clone(), sound])?;
            println!("{}", file.display());
        }
    }
    Ok(())
}

/// Réglages de la page, sous leur nom là-bas.
fn preset(name: &str) -> Result<Parts, String> {
    let base = Parts::default();
    Ok(match name {
        "berline" => base,
        "muscle" => Parts {
            cylinders: 8,
            vee: true,
            cross: true,
            litres: 6.2,
            idle: 700.0,
            muffler: 0.3,
            uneven: 0.4,
            exhaust: 3.0,
            rough: 0.5,
            ..base
        },
        "v10" => Parts {
            cylinders: 10,
            vee: true,
            litres: 5.2,
            idle: 1200.0,
            redline: 9000.0,
            exhaust: 1.9,
            muffler: 0.15,
            uneven: 0.0,
            gap: 0.1,
            ..base
        },
        "diesel" => Parts {
            litres: 2.0,
            diesel: true,
            turbo: 0.4,
            redline: 4500.0,
            muffler: 0.75,
            listen: 0.25,
            ..base
        },
        _ => return Err("connus : berline, muscle, v10, diesel".to_owned()),
    })
}

fn raw(name: &str, rpm: f64, gas: f64, file: &Path) -> Result<(), Box<dyn Error>> {
    let mut engine = PageEngine::new(&preset(name)?);
    engine.rpm = rpm;
    engine.target = rpm;
    engine.gas = gas;
    let bytes: Vec<u8> = (0..RATE)
        .flat_map(|_| engine.step().to_le_bytes())
        .collect();
    std::fs::write(file, bytes)?;
    Ok(())
}
