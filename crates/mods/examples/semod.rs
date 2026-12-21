//! Outil en ligne de commande pour préparer des mods sans éditeur (tests sur un vrai serveur,
//! scripts de moddeurs).
//!
//! ```text
//! cargo run -p se_mods --example semod -- cle                      # nouvelle paire de clés
//! cargo run -p se_mods --example semod -- creer DOSSIER ID NOM JEU  # squelette mod.toml
//! cargo run -p se_mods --example semod -- signer DOSSIER SECRET SORTIE.semod
//! cargo run -p se_mods --example semod -- verifier ARCHIVE.semod
//! ```
//!
//! Le secret peut aussi venir de la variable `SE_MOD_SECRET` (ne pas le taper dans
//! l'historique du shell).

use std::path::PathBuf;
use std::process::ExitCode;

fn run(args: &[String]) -> Result<String, String> {
    let arg = |i: usize, what: &str| {
        args.get(i)
            .cloned()
            .ok_or_else(|| format!("argument manquant : {what}"))
    };
    match args.first().map(String::as_str) {
        Some("cle") => {
            let (secret, public) = se_mods::generate_key().map_err(|e| e.to_string())?;
            Ok(format!("secret = {secret}\npublique = {public}"))
        }
        Some("creer") => {
            let dir = PathBuf::from(arg(1, "DOSSIER")?);
            let m = se_mods::ModManifest::new(&arg(2, "ID")?, &arg(3, "NOM")?, &arg(4, "JEU")?);
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let path = dir.join(se_mods::MOD_MANIFEST);
            std::fs::write(&path, m.to_toml()).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(format!("créé : {}", path.display()))
        }
        Some("signer") => {
            let dir = PathBuf::from(arg(1, "DOSSIER")?);
            let secret = match std::env::var("SE_MOD_SECRET") {
                Ok(s) => s,
                Err(_) => arg(2, "SECRET (ou SE_MOD_SECRET)")?,
            };
            let out = PathBuf::from(
                args.last()
                    .filter(|_| args.len() >= 3)
                    .cloned()
                    .ok_or("argument manquant : SORTIE.semod")?,
            );
            let m = se_mods::sign_mod(&dir, &secret).map_err(|e| e.to_string())?;
            se_mods::write_semod(&dir, &out).map_err(|e| e.to_string())?;
            Ok(format!("{} {} signé → {}", m.id, m.mod_version, out.display()))
        }
        Some("verifier") => {
            let path = PathBuf::from(arg(1, "ARCHIVE")?);
            let cache = std::env::temp_dir().join(format!("semod_{}", std::process::id()));
            let pkg = se_mods::ModPackage::open(&path, &cache).map_err(|e| e.to_string())?;
            let _ = std::fs::remove_dir_all(&cache);
            Ok(format!(
                "{} {} : {:?}, empreinte {}",
                pkg.id(),
                pkg.manifest.mod_version,
                pkg.signature,
                pkg.files_hash
            ))
        }
        _ => Err("commandes : cle | creer DOSSIER ID NOM JEU | signer DOSSIER SECRET SORTIE.semod | verifier ARCHIVE.semod".to_owned()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(text) => {
            println!("{text}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("semod : {e}");
            ExitCode::FAILURE
        }
    }
}
