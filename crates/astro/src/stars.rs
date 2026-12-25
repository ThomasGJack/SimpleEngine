//! Étoiles visibles à l'œil nu et constellations.
//!
//! `etoiles.csv` vient de Wikidata (domaine public, CC0) par `tools/ciel/etoiles.py`.

use std::sync::LazyLock;

use glam::DVec3;

/// Étoile du catalogue.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Star {
    /// Direction (unitaire), équateur et équinoxe de l'an 2000.
    pub direction: DVec3,
    /// Magnitude visuelle : plus petite, plus brillante.
    pub magnitude: f32,
    /// Indice de couleur B−V : −0,3 bleue, 0,65 comme le soleil, 1,8 orange.
    pub color_index: f32,
    /// Nom français, pour les plus connues ; vide sinon.
    pub name: &'static str,
}

/// Direction (unitaire) d'une ascension droite et d'une déclinaison (degrés).
#[must_use]
pub fn direction(ra: f64, dec: f64) -> DVec3 {
    let (sr, cr) = ra.to_radians().sin_cos();
    let (sd, cd) = dec.to_radians().sin_cos();
    DVec3::new(cd * cr, cd * sr, sd)
}

fn read(line: &'static str) -> Option<Star> {
    let mut cells = line.split(',');
    let mut number = || cells.next()?.parse::<f64>().ok();
    // Millièmes de degré et centièmes de magnitude : moins de texte.
    let (ra, dec) = (number()? / 1000.0, number()? / 1000.0);
    let (magnitude, color_index) = (number()? / 100.0, number()? / 100.0);
    Some(Star {
        direction: direction(ra, dec),
        magnitude: magnitude as f32,
        color_index: color_index as f32,
        name: cells.next().unwrap_or(""),
    })
}

/// Étoiles jusqu'à la magnitude 6,5, de la plus brillante à la plus faible.
#[must_use]
pub fn catalogue() -> &'static [Star] {
    static STARS: LazyLock<Vec<Star>> = LazyLock::new(|| {
        include_str!("etoiles.csv")
            .lines()
            .filter_map(read)
            .collect()
    });
    &STARS
}

/// Couleur (RGB linéaire, luminance 1) d'un indice B−V : température de Ballesteros (2012), puis
/// corps noir.
#[must_use]
pub fn color(color_index: f32) -> [f32; 3] {
    let bv = f64::from(color_index.clamp(-0.4, 2.0));
    let kelvin = 4600.0 * (1.0 / (0.92 * bv + 1.7) + 1.0 / (0.92 * bv + 0.62));
    // Loi de Planck aux longueurs d'onde moyennes des trois couleurs, blanc à 6600 K.
    let planck = |nm: f64, k: f64| 1.0 / ((14_387_769.0 / (nm * k)).exp() - 1.0);
    let rgb = [610.0, 549.0, 468.0].map(|nm| planck(nm, kelvin) / planck(nm, 6600.0));
    let light = 0.2126 * rgb[0] + 0.7152 * rgb[1] + 0.0722 * rgb[2];
    rgb.map(|v| (v / light) as f32)
}

/// Constellation facile à reconnaître.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Constellation {
    /// Nom français.
    pub name: &'static str,
    /// Milieu : ascension droite et déclinaison (degrés, 2000).
    pub center: [f64; 2],
}

const fn figure(name: &'static str, ra: f64, dec: f64) -> Constellation {
    Constellation {
        name,
        center: [ra, dec],
    }
}

/// Constellations citées par les outils.
pub const CONSTELLATIONS: [Constellation; 28] = [
    figure("Orion", 83.8, 0.0),
    figure("Grande Ourse", 184.0, 56.0),
    figure("Petite Ourse", 225.0, 77.0),
    figure("Cassiopée", 14.0, 60.5),
    figure("Croix du Sud", 187.0, -60.0),
    figure("Cygne", 307.0, 41.0),
    figure("Lyre", 283.0, 35.5),
    figure("Aigle", 297.0, 5.0),
    figure("Taureau", 67.0, 17.0),
    figure("Gémeaux", 107.0, 24.0),
    figure("Lion", 163.0, 17.0),
    figure("Vierge", 199.0, -3.0),
    figure("Scorpion", 253.0, -31.0),
    figure("Sagittaire", 281.0, -28.0),
    figure("Bouvier", 218.0, 30.0),
    figure("Pégase", 354.0, 21.0),
    figure("Andromède", 14.0, 36.0),
    figure("Persée", 52.0, 45.0),
    figure("Cocher", 85.0, 42.0),
    figure("Grand Chien", 104.0, -22.0),
    figure("Petit Chien", 113.0, 6.0),
    figure("Hercule", 259.0, 30.0),
    figure("Couronne boréale", 236.0, 28.0),
    figure("Bélier", 40.0, 21.0),
    figure("Capricorne", 316.0, -18.0),
    figure("Verseau", 335.0, -8.0),
    figure("Centaure", 205.0, -50.0),
    figure("Dragon", 260.0, 62.0),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_follow_the_heat() {
        let (blue, sun, red) = (color(-0.2), color(0.65), color(1.8));
        assert!(blue[2] > 1.2 && blue[0] < 1.0, "{blue:?}");
        assert!(sun.iter().all(|v| (0.75..1.3).contains(v)), "{sun:?}");
        assert!(red[0] > 1.3 && red[2] < 0.5, "{red:?}");
    }
}
