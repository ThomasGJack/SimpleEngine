//! Banc d'essai en ligne de commande : `cargo run -p se_vehicle --example banc_vehicules --
//! moto train`. Sans nom, tous les exemples de l'atelier y passent.

use se_vehicle::workshop::{EXAMPLES, example};

fn main() {
    let mut names: Vec<String> = std::env::args().skip(1).collect();
    if names.is_empty() {
        names = EXAMPLES.iter().map(|e| e.name.to_owned()).collect();
    }
    let mut failed = false;
    for name in names {
        match example(&name).and_then(|d| d.assemble()) {
            Ok(built) => {
                let trial = se_vehicle::machine::bench::trial(&built, 0.0);
                println!("== {name} : {:.0} kg", trial.mass);
                for line in trial.lines().iter().chain(&trial.advice) {
                    println!("  {line}");
                }
                failed |= !trial.passed();
            }
            Err(e) => {
                println!("== {name} : {e}");
                failed = true;
            }
        }
    }
    std::process::exit(i32::from(failed));
}
