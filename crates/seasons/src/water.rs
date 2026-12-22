//! Neige au sol et glace des lacs.

use se_ecs::Snowpack;

/// Masse volumique de la neige qui tombe (kg/m³).
const FRESH: f32 = 100.0;
/// Fonte par degré au-dessus de 0 °C (mm par jour) : méthode des degrés-jours (Hock, 2003).
const MELT: f32 = 3.5;
/// Conductivité de la glace (W/m/K), sa chaleur de fusion (J/kg) et sa masse volumique (kg/m³).
const ICE_CONDUCTIVITY: f32 = 2.2;
const FUSION: f32 = 334_000.0;
const ICE_DENSITY: f32 = 917.0;

/// Part des précipitations qui tombe en neige à `mean` °C.
#[must_use]
pub fn frozen_share(mean: f32) -> f32 {
    ((2.0 - mean) / 3.0).clamp(0.0, 1.0)
}

/// Un jour de neige : ce qui tombe, se tasse et fond. Renvoie l'eau qui atteint le sol (mm).
pub fn snow_day(snow: &mut Snowpack, mean: f32, fallen: f32) -> f32 {
    // De la neige pure à −1 °C à la pluie pure à +2 °C.
    let frozen = frozen_share(mean);
    let (flakes, drops) = (fallen * frozen, fallen * (1.0 - frozen));
    if flakes > 0.0 {
        let total = snow.water + flakes;
        // Les épaisseurs s'ajoutent.
        let depth = snow.water / snow.density.max(1.0) + flakes / FRESH;
        snow.water = total;
        snow.density = total / depth;
    }
    if snow.water <= 0.0 {
        return drops;
    }
    // Elle se tasse sous son poids, plus vite quand il fait doux.
    let settle = if mean > 0.0 { 0.12 } else { 0.03 };
    snow.density += (380.0 - snow.density).max(0.0) * settle;
    // La pluie qui tombe dessus apporte aussi sa chaleur.
    let melt = (mean.max(0.0) * (MELT + 0.0126 * drops)).min(snow.water);
    snow.water -= melt;
    if snow.water < 0.05 {
        let last = snow.water;
        *snow = Snowpack::default();
        return drops + melt + last;
    }
    drops + melt
}

/// Un jour de gel ou de dégel d'une étendue d'eau profonde de `depth` mètres qui gèle à
/// `freezing` °C : loi de Stefan, l'épaisseur croît comme la racine du froid accumulé.
#[must_use]
pub fn ice_day(thickness: f32, mean: f32, freezing: f32, snow: &Snowpack, depth: f32) -> f32 {
    let cold = freezing - mean;
    if cold > 0.0 {
        // L'air et la neige isolent : la neige conduit six fois moins que la glace, et le vent
        // n'en laisse guère plus de 15 cm sur un lac.
        let cover = 0.08 + snow.depth().min(0.15) * 6.0;
        let equivalent = thickness + cover;
        let gain = 2.0 * ICE_CONDUCTIVITY * cold * 86_400.0 / (ICE_DENSITY * FUSION);
        let grown = (equivalent * equivalent + gain).sqrt() - cover;
        grown.min(depth.max(0.0))
    } else {
        // Fonte par degrés-jours, une fois la neige partie.
        let bare = 1.0 - snow.cover();
        (thickness + cold * bare * 0.0065).max(0.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snow_settles_then_melts_and_no_water_is_lost() {
        let mut snow = Snowpack::default();
        let mut ground = 0.0;
        for _ in 0..10 {
            ground += snow_day(&mut snow, -5.0, 6.0);
        }
        assert_eq!(ground, 0.0);
        let packed = snow.depth();
        assert!(
            (snow.water - 60.0).abs() < 1e-3 && packed < 0.55,
            "{snow:?}"
        );
        for _ in 0..20 {
            ground += snow_day(&mut snow, -5.0, 0.0);
        }
        assert!(snow.depth() < packed * 0.8, "{snow:?}");
        for _ in 0..10 {
            ground += snow_day(&mut snow, 4.0, 0.0);
        }
        assert_eq!(snow.water, 0.0);
        assert!((ground - 60.0).abs() < 1e-3, "{ground}");
    }

    #[test]
    fn ice_follows_the_square_root_of_the_cold() {
        let bare = Snowpack::default();
        let after = |days: usize| (0..days).fold(0.0, |t, _| ice_day(t, -10.0, 0.0, &bare, 20.0));
        // Environ 25 cm après 100 degrés-jours, 60 cm après 500 (courbes de Stefan pour un
        // lac sans neige : 0,035 × √degrés-jours au plus).
        let (short, long) = (after(10), after(50));
        assert!((0.2..0.36).contains(&short), "{short}");
        assert!((0.55..0.79).contains(&long), "{long}");
        let snowy = Snowpack {
            water: 40.0,
            density: 200.0,
        };
        let under = (0..50).fold(0.0, |t, _| ice_day(t, -10.0, 0.0, &snowy, 20.0));
        assert!(under < long * 0.65, "{under}");
        assert_eq!(ice_day(0.05, 12.0, 0.0, &bare, 20.0), 0.0);
    }
}
