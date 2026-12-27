//! Lit à voix haute, en X-SAMPA, chaque ligne de l'entrée : `lire <langue>` (vérification des
//! règles de `src/speech/rules` contre un dictionnaire).

use std::io::BufRead;

use se_character::speech::{Language, read_aloud, write_phones};

fn main() -> Result<(), String> {
    let code = std::env::args().nth(1).unwrap_or_else(|| "fr".into());
    let language = Language::from_code(&code).ok_or_else(|| {
        format!(
            "langue « {code} » inconnue, connues : {}",
            Language::codes()
        )
    })?;
    for line in std::io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        println!("{}", write_phones(&read_aloud(&line, language, 1.0).said));
    }
    Ok(())
}
