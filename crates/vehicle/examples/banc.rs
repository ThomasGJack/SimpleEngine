//! Banc d'essai des voitures réalistes (phase 118) : `cargo run -p se_vehicle --example banc`.

use se_vehicle::Surface;
use se_vehicle::real::bench::{Bench, Road};
use se_vehicle::real::{PRESETS, RealCarParams};

fn main() -> Result<(), String> {
    println!(
        "{:<13}{:>10}{:>10}{:>10}{:>10}{:>10}{:>9}{:>9}{:>22}",
        "voiture",
        "0-100 s",
        "max km/h",
        "100-0 m",
        "mouillé",
        "neige",
        "g à 80",
        "g à 120",
        "10 arrêts (m, °C)"
    );
    for (name, _) in PRESETS {
        let p = RealCarParams::preset(name)?;
        let on = |surface, wet| {
            Bench::new(
                p,
                Road {
                    surface,
                    wet,
                    snow: 0.0,
                },
            )
        };
        let dry = on(Surface::Asphalt, 0.0);
        let kmh = if name == "camion" { 80.0 } else { 100.0 };
        let zero = dry.accelerate(kmh).seconds;
        let stops = dry.repeated_stops(kmh, 10);
        let (first, last) = (stops[0], stops[stops.len() - 1]);
        println!(
            "{name:<13}{:>10}{:>10.0}{:>10.1}{:>10.1}{:>10.1}{:>9.2}{:>9.2}{:>8.1} -> {:.1}, {:.0}",
            zero.map_or("-".to_owned(), |s| format!("{s:.1}")),
            p.top_speed() * 3.6,
            dry.brake(kmh).metres,
            on(Surface::Asphalt, 0.6).brake(kmh).metres,
            on(Surface::Snow, 0.0).brake(kmh).metres,
            dry.corner(80.0).lateral_g,
            dry.corner(120.0).lateral_g,
            first.metres,
            last.metres,
            last.disc,
        );
    }
    Ok(())
}
