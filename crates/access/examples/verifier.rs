//! Vérifie l'accessibilité d'un projet :
//! `cargo run -p se_access --example verifier -- examples/arene/assets`

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage : verifier <dossier des assets>");
        std::process::exit(2);
    };
    let found = se_access::audit_project(std::path::Path::new(&path));
    for f in &found {
        println!(
            "{:?} [{}] {}\n    {}\n    → {}",
            f.severity, f.rule, f.place, f.problem, f.fix
        );
    }
    println!("{} défaut(s)", found.len());
}
