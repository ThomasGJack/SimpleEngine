//! Cale un texte sur une voix : `caler <langue> <voix en 16 bits mono> <Hz> <texte>`. Écrit une
//! ligne « début, fin (ms), son » par son, pour comparer à une mesure faite ailleurs.

use se_character::speech::{Language, align, read_aloud};

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [code, path, rate, text] = args.as_slice() else {
        return Err("caler <langue> <fichier .raw> <Hz> <texte>".into());
    };
    let language = Language::from_code(code).ok_or_else(|| {
        format!(
            "langue « {code} » inconnue, connues : {}",
            Language::codes()
        )
    })?;
    let rate: u32 = rate
        .parse()
        .map_err(|e| format!("fréquence « {rate} » : {e}"))?;
    let raw = std::fs::read(path).map_err(|e| format!("{path} : {e}"))?;
    let samples: Vec<f32> = raw
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
        .collect();
    let found = align(&read_aloud(text, language, 1.0).said, &samples, rate)?;
    println!("confiance {:.2}", found.confidence);
    for (s, a, b) in found.speech.timed() {
        println!("{:.0} {:.0} {}", a * 1000.0, b * 1000.0, s.phone.code());
    }
    Ok(())
}
