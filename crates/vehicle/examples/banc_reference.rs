//! Berline de référence face à la vidéo (phase 182) :
//! `cargo run --release -p se_vehicle --example banc_reference -- [modèle]`.

use se_vehicle::RealCarParams;
use se_vehicle::real::reference::compare;

fn main() -> Result<(), String> {
    let name = std::env::args().nth(1).unwrap_or("propulsion".to_owned());
    let p = RealCarParams::preset(&name)?;
    let (fast, full) = (compare(&p, false), compare(&p, true));
    for (l, f) in fast.lines.iter().zip(&full.lines) {
        println!(
            "{} {:<11}{:<42}{:>9.3} {:<7}attendu {:>8.3} ({:.2} à {:.2}) au plus fin {:>9.3} ({:+.2} %)",
            if l.ok { " " } else { "✗" },
            l.trial,
            l.what,
            l.measured,
            l.unit,
            l.expected,
            l.low,
            l.high.unwrap_or(f32::INFINITY),
            f.measured,
            100.0 * (l.measured - f.measured) / f.measured.abs().max(1e-3),
        );
    }
    Ok(())
}
