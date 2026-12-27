//! Blocs moteur (phase 219) : puissance de chacun et essai à écouter en WAV.
//! `cargo run --release -p se_vehicle --example blocs_moteur -- DOSSIER ["phrase"…]`.

use se_audio::demo_drive;
use se_vehicle::block::{BLOCKS, describe_engine};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().unwrap_or_else(|| "target/blocs".to_owned()));
    std::fs::create_dir_all(&dir)?;
    let phrases: Vec<String> = args.collect();
    let list: Vec<(String, String)> = if phrases.is_empty() {
        (BLOCKS.iter())
            .map(|b| (b.0.to_owned(), b.2.to_owned()))
            .collect()
    } else {
        (1..)
            .zip(phrases)
            .map(|(i, p)| (format!("moteur-{i}"), p))
            .collect()
    };
    for (name, phrase) in list {
        let block = describe_engine(&phrase, None)?;
        let out = block.output();
        println!(
            "{name} : {phrase} → {}, {:.0} ch à {:.0} tr/min, {:.0} N·m, {:.0} kg",
            block.title,
            out.horsepower(),
            out.power_rpm,
            out.torque_nm,
            out.mass
        );
        let samples = demo_drive(&block.engine, 65.0, false);
        se_audio::write_wav(
            &dir.join(format!("{name}.wav")),
            &[samples.clone(), samples],
        )?;
    }
    Ok(())
}
