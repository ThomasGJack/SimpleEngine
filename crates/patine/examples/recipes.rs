//! Écrit une matière par recette, ou par phrase donnée.
//!
//! `cargo run -p se_patine --example recipes -- <dossier de sortie> [phrases…]`

use se_patine::recipes;

fn main() {
    let mut args = std::env::args().skip(1);
    let out = args.next().unwrap_or_else(|| "/tmp".to_owned());
    let mut texts: Vec<(String, String)> = args.map(|t| (t.replace(' ', "_"), t.clone())).collect();
    if texts.is_empty() {
        texts = recipes::list()
            .iter()
            .map(|(name, _, _)| ((*name).to_owned(), (*name).to_owned()))
            .collect();
    }
    for (name, text) in texts {
        let written = recipes::from_text(&text)
            .and_then(|made| Ok((made.understood.join(", "), made.document.write()?)));
        match written {
            Ok((understood, file)) => {
                println!("{name} : {understood}");
                if let Err(e) = std::fs::write(format!("{out}/{name}.sepatine"), file) {
                    println!("{e}");
                }
            }
            Err(e) => println!("{name} : {e}"),
        }
    }
}
