//! Ce que laisse une charge qui n'a pas suffi : à force de recommencer, l'objet casse.
//!
//! Chaque charge use la part `1/N` de l'objet (Miner, 1945), `N` étant le nombre de fois où il
//! la supporterait. La résistance baisse en proportion jusqu'à cette charge.

use super::fibre::Ductile;

/// En dessous de cette part de la résistance, rien ne s'use.
const LIMIT: f64 = 0.35;

/// Nombre de fois où une matière supporte `ratio` fois sa résistance.
///
/// - béton, brique, pierre : Tepfers et Kutti (1979), `S = 1 − 0,0685·log N` ;
/// - bois : environ 60 % de la résistance à deux millions de fois (ordre de grandeur du Wood
///   Handbook), d'où `S = 1 − 0,0635·log N` ;
/// - verre : fissure lente dans l'air humide, exposant 16, celui des règles de calcul des
///   vitrages (EN 16612) ;
/// - métal : exposant 8,19 mesuré sur un S235JR (Acta Mechanica Slovaca 25, 2021), ramené à la
///   résistance statique.
#[must_use]
pub fn cycles(family: &str, ratio: f64) -> f64 {
    if ratio >= 1.0 {
        return 1.0;
    }
    if ratio < LIMIT {
        return f64::INFINITY;
    }
    match family {
        "wood" => 10.0_f64.powf((1.0 - ratio) / 0.0635),
        "glass" => ratio.powf(-16.0),
        "metal" => ratio.powf(-8.19).max(1.0),
        _ => 10.0_f64.powf((1.0 - ratio) / 0.0685),
    }
}

/// Usure (0 : neuf, 1 : rompu) après une charge de plus, de `ratio` fois la résistance.
#[must_use]
pub fn wear(family: &str, ratio: f64, worn: f64) -> f64 {
    (worn + 1.0 / cycles(family, ratio)).min(1.0)
}

/// Aller-retours qu'un fil supporte avant de casser, plié d'une déformation `strain` à sa
/// surface dans chaque sens.
///
/// Pentes universelles de Manson et Hirschberg (1965) :
/// `Δε = 3,5·(Rm/E)·N^−0,12 + εf^0,6·N^−0,6`.
#[must_use]
pub fn bends(metal: &Ductile, strain: f64) -> f64 {
    let range = |n: f64| {
        3.5 * metal.breaks / metal.young * n.powf(-0.12) + metal.tears.powf(0.6) * n.powf(-0.6)
    };
    let (mut lo, mut hi) = (-1.0_f64, 9.0_f64);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if range(10.0_f64.powf(mid)) > 2.0 * strain {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    10.0_f64.powf(lo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paper_clip_breaks_sooner_when_bent_further() {
        // Trombones pliés à 45, 90 et 180° (ReliaWiki, six par angle) : moyennes 70,3, 19,5 et
        // 5,5 aller-retours. Le rayon du pli n'est pas donné : on compare les rapports.
        let clip = Ductile::new(200e9, 400e6, 600e6, 1.0);
        let strain = |angle: f64| 0.08 * angle / 90.0;
        let count = |angle: f64| bends(&clip, strain(angle));
        let (half, square, flat) = (count(45.0), count(90.0), count(180.0));
        assert!((half / square / 3.60 - 1.0).abs() < 0.25, "{half} {square}");
        assert!((square / flat / 3.55 - 1.0).abs() < 0.25, "{square} {flat}");
    }

    #[test]
    fn small_loads_never_wear_and_big_ones_do() {
        for family in ["wood", "glass", "metal", "concrete"] {
            assert!(cycles(family, 0.2).is_infinite());
            assert!(cycles(family, 0.9) < cycles(family, 0.6), "{family}");
            assert!(cycles(family, 0.9) > 1.0);
        }
        let mut worn = 0.0;
        let mut hits = 0;
        while worn < 1.0 {
            worn = wear("glass", 0.8, worn);
            hits += 1;
        }
        assert!((30..45).contains(&hits), "{hits}");
    }
}
