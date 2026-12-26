//! Compare le calcul en grains aux lois connues :
//! `cargo run --release -p se_grains --example essais_grains -- [essai…]`

use std::time::Instant;

use se_grains::laws::{LAWS, run};

fn main() {
    let asked: Vec<String> = std::env::args().skip(1).collect();
    let names = if asked.is_empty() {
        LAWS.map(String::from).to_vec()
    } else {
        asked
    };
    for name in names {
        let start = Instant::now();
        let Some(points) = run(&name) else {
            println!("{name} : inconnu, essais existants : {}", LAWS.join(", "));
            continue;
        };
        println!("{name} ({:.1} s)", start.elapsed().as_secs_f32());
        for p in points {
            let verdict = if p.holds() { "juste" } else { "à côté" };
            println!(
                "  {} : {:.3}, attendu {:.3} ± {:.3}, {verdict}",
                p.what, p.measured, p.expected, p.tolerance
            );
        }
    }
}
