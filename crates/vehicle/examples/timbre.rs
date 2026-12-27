//! Compare un vrai moteur enregistré à celui qu'une phrase décrit, par tiers d'octave (phase 219).
//!
//! ```text
//! ffmpeg -i moteur.mp3 -ac 1 -ar 48000 -f f32le moteur.f32
//! cargo run --release -p se_vehicle --example timbre -- moteur.f32 "V8 5,7 L sans silencieux" DEBUT FIN [tr/min]
//! ```
//!
//! L'enregistrement reste dehors : seuls les niveaux affichés vont dans le tableau de fidélité.

use se_audio::motor::compare_timbre;
use se_vehicle::block::describe_engine;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [file, phrase, from, to, rest @ ..] = args.as_slice() else {
        return Err("attendu : FICHIER.f32 \"phrase\" DEBUT FIN [tr/min]".into());
    };
    let bytes = std::fs::read(file)?;
    let samples: Vec<f32> = (bytes.as_chunks::<4>().0.iter())
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let at = |s: &str| -> Result<usize, std::num::ParseFloatError> {
        Ok((s.parse::<f32>()? * 48_000.0) as usize)
    };
    let part = (samples.get(at(from)?..at(to)?.min(samples.len())))
        .ok_or("extrait hors de l'enregistrement")?;
    let rpm = rest.first().map(|r| r.parse::<f32>()).transpose()?;
    let block = describe_engine(phrase, None)?;
    let check = compare_timbre(part, 48_000, &block.engine, rpm)?;
    println!(
        "{} à {:.0} tr/min : écart {:.1} dB",
        block.title, check.rpm, check.gap_db
    );
    for [hz, real, made] in &check.bands {
        println!("{hz:>7.0} Hz  réel {real:>6.1}  calculé {made:>6.1}");
    }
    Ok(())
}
