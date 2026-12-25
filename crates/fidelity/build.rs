//! Embarque chaque `references/*.seref` : ajouter une référence ne demande aucun code.

use std::path::Path;

fn main() -> std::io::Result<()> {
    let root = std::env::var("CARGO_MANIFEST_DIR").map_err(std::io::Error::other)?;
    let out = std::env::var("OUT_DIR").map_err(std::io::Error::other)?;
    let folder = Path::new(&root).join("references");
    println!("cargo::rerun-if-changed={}", folder.display());
    let mut files: Vec<_> = std::fs::read_dir(&folder)?
        .filter_map(|e| Some(e.ok()?.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "seref"))
        .collect();
    files.sort();
    let mut code =
        String::from("/// Fichiers livrés avec le moteur.\nconst EMBEDDED: &[(&str, &str)] = &[");
    for file in files {
        println!("cargo::rerun-if-changed={}", file.display());
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        code.push_str(&format!("({name:?}, include_str!({file:?})),"));
    }
    code.push_str("];\n");
    std::fs::write(Path::new(&out).join("embedded.rs"), code)
}
