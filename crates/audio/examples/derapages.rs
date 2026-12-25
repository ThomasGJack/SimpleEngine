//! Écrit un dérapage par sol en WAV et affiche ses mesures :
//! `cargo run --release -p se_audio --example derapages -- DOSSIER`.
//!
//! Les vrais dérapages auxquels ce son a été comparé viennent de FSD50K
//! (<https://zenodo.org/records/4060432>, clips 71736 à 71741, 76804 et 76805 d'« audible-edge »,
//! 332501 de « rambler52 », CC BY 3.0) ; aucun n'est livré avec le moteur.

use se_audio::{EngineSound, TyreGround, check_skid, demo_skid};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::path::PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "target/derapages".to_owned()),
    );
    std::fs::create_dir_all(&dir)?;
    let design = EngineSound::preset("berline")?;
    let wet = [("enrobe_mouille", TyreGround::Asphalt, 1.0)];
    let dry = TyreGround::ALL.map(|(name, ground)| (name, ground, 0.0));
    for (name, ground, water) in dry.into_iter().chain(wet) {
        for slide in [2.0, 6.0, 12.0] {
            let c = check_skid(ground, slide, water);
            println!(
                "{name:<15} {slide:>4.0} m/s : note {:>5.0} Hz, sort de {:>4.1} dB, niveau {:>5.1} dB, clarté {:>5.0} Hz",
                c.note.hz, c.tone_db, c.level_db, c.brightness_hz
            );
        }
        let s = demo_skid(&design, ground, water);
        se_audio::write_wav(&dir.join(format!("{name}.wav")), &[s.clone(), s])?;
    }
    Ok(())
}
