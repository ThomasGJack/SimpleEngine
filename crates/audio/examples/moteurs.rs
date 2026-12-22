//! Écrit l'essai de chaque moteur en WAV et affiche ses mesures :
//! `cargo run --release -p se_audio --example moteurs -- DOSSIER [nom…]`.

use se_audio::motor::{ENGINE_SOUND_PRESETS, EngineSound, check_engine_sound, demo_drive};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let dir = std::path::PathBuf::from(args.next().unwrap_or_else(|| "target/moteurs".to_owned()));
    let wanted: Vec<String> = args.collect();
    std::fs::create_dir_all(&dir)?;
    for (name, what) in ENGINE_SOUND_PRESETS {
        if !wanted.is_empty() && !wanted.iter().any(|w| w == name) {
            continue;
        }
        let design = EngineSound::preset(name)?;
        println!("{name} : {what}");
        for (share, load) in [(0.0, 0.0), (0.4, 0.0), (0.4, 1.0), (0.7, 1.0), (0.95, 1.0)] {
            let c = check_engine_sound(&design, design.redline_rpm * share, load);
            println!(
                "  {:>5.0} tr/min, charge {load:.0} : explosions {:>5.1} Hz, raie {:>5.1} Hz, {:>5.1} dB, demi-ordres {:>5.1} dB, clarté {:>5.0} Hz, {:.2} % d'un cœur",
                c.rpm,
                c.firing_hz,
                c.found.hz,
                c.level_db,
                c.unevenness_db,
                c.brightness_hz,
                c.core_share * 100.0
            );
        }
        for inside in [false, true] {
            let samples = demo_drive(&design, 65.0, inside);
            let end = if inside { "dedans" } else { "dehors" };
            se_audio::write_wav(
                &dir.join(format!("{name}_{end}.wav")),
                &[samples.clone(), samples],
            )?;
        }
    }
    Ok(())
}
