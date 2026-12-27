//! Phase 149 : modèle de matériau commun au rendu temps réel et à l'image de référence.
//!
//! Les formules sont dans `brdf.wgsl` (GGX, Smith corrélé en hauteur, Fresnel de Schlick,
//! rebonds multiples, diffus sous le reflet) et `falloff.wgsl` (lampe en 1/d²) ; les deux
//! rendus incluent ces mêmes fichiers. La table d'énergie (`brdf_table.rs`) donne la part de
//! lumière que renvoie le reflet simple, selon l'angle et la rugosité.

use super::brdf_table::BRDF_TABLE;
use super::lamp::{LAMP_AREA_WGSL, LAMP_WGSL};

/// Formules de matériau (WGSL).
pub(crate) const BRDF_WGSL: &str =
    concat!(include_str!("relief.wgsl"), "\n", include_str!("brdf.wgsl"));
/// Relief des surfaces mates, seul (WGSL).
pub(crate) const RELIEF_WGSL: &str = include_str!("relief.wgsl");
/// Éclairement d'une lampe ponctuelle (WGSL).
pub(crate) const FALLOFF_WGSL: &str = include_str!("falloff.wgsl");
/// Matériau d'instance `Override` (WGSL).
pub(crate) const OVERRIDE_WGSL: &str = include_str!("override.wgsl");
/// Motifs procéduraux (WGSL).
pub(crate) const PATTERN_WGSL: &str = include_str!("pattern.wgsl");
/// Peau déformée par la chair (WGSL), pour un shader qui déclare `joints`.
pub(crate) const FLESH_WGSL: &str = include_str!("flesh.wgsl");
/// Grain des sols vus de près (WGSL).
const GROUND_WGSL: &str = include_str!("ground.wgsl");
/// Feuilles minces traversées par la lumière (WGSL).
pub(crate) const LEAF_WGSL: &str = include_str!("leaf.wgsl");

/// Shader PBR avec les formules communes insérées à leurs marqueurs.
pub(crate) fn material_source() -> String {
    include_str!("pbr.wgsl")
        .replacen("//#override", OVERRIDE_WGSL, 1)
        .replacen(
            "//#brdf",
            &format!("{BRDF_WGSL}\n{FALLOFF_WGSL}\n{LAMP_WGSL}\n{LAMP_AREA_WGSL}"),
            1,
        )
        .replacen("//#flesh", FLESH_WGSL, 1)
        .replacen("//#pattern", PATTERN_WGSL, 1)
        .replacen("//#ground", GROUND_WGSL, 1)
        .replacen("//#wear", super::wear::WEAR_WGSL, 1)
        .replacen(
            "//#living",
            &format!(
                "{}\n{}",
                super::living::LIVING_WGSL,
                super::living::LIVING_PBR_WGSL
            ),
            1,
        )
        .replacen("//#leaf", LEAF_WGSL, 1)
}

/// Table d'énergie, 4 valeurs par ligne (tableau d'un uniforme WGSL).
pub(crate) fn table_rows() -> [[u32; 4]; 264] {
    let mut rows = [[0; 4]; 264];
    for (row, values) in rows.iter_mut().zip(BRDF_TABLE.as_chunks::<4>().0) {
        row.copy_from_slice(values);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: usize = 32;

    fn entry(index: usize) -> [f64; 2] {
        let v = BRDF_TABLE[index];
        [v & 0xffff, v >> 16].map(|x| f64::from(x) / 65535.0)
    }

    /// Part réfléchie par le reflet simple, calculée sans la table : tirage des normales
    /// visibles (Heitz 2018), sur une grille régulière.
    fn integrate(mu: f64, roughness: f64, grid: usize) -> [f64; 2] {
        let a = roughness * roughness;
        let sin = (1.0 - mu * mu).max(0.0).sqrt();
        let len = (a * a * sin * sin + mu * mu).sqrt();
        let (vx, vz) = (a * sin / len, mu / len);
        let lambda = |c: f64| ((1.0 + a * a * (1.0 / (c * c) - 1.0)).sqrt() - 1.0) * 0.5;
        let mut sum = [0.0; 2];
        for i in 0..grid * grid {
            let u = ((i % grid) as f64 + 0.5) / grid as f64;
            let w = ((i / grid) as f64 + 0.5) / grid as f64;
            let (r, phi) = (u.sqrt(), std::f64::consts::TAU * w);
            let t1 = r * phi.cos();
            let s = 0.5 * (1.0 + vz);
            let t2 = (1.0 - s) * (1.0 - t1 * t1).sqrt() + s * r * phi.sin();
            let t3 = (1.0 - t1 * t1 - t2 * t2).max(0.0).sqrt();
            // Base : T1 = Y, T2 = vh × T1, vh = (vx, 0, vz).
            let n = [-vz * t2 + vx * t3, t1, vx * t2 + vz * t3];
            let h = [a * n[0], a * n[1], n[2].max(0.0)];
            let hl = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
            let v_dot_h = ((sin * h[0] + mu * h[2]) / hl).clamp(0.0, 1.0);
            let lz = 2.0 * v_dot_h * h[2] / hl - mu;
            if lz > 0.0 {
                let weight = (1.0 + lambda(mu)) / (1.0 + lambda(mu) + lambda(lz));
                sum[0] += weight;
                sum[1] += weight * (1.0 - v_dot_h).powi(5);
            }
        }
        sum.map(|v| v / (grid * grid) as f64)
    }

    #[test]
    fn table_matches_a_fresh_integration() {
        for j in (0..SIZE).step_by(5) {
            for i in (0..SIZE).step_by(3) {
                let t = i as f64 / 31.0;
                let r = 0.04 + 0.96 * j as f64 / 31.0;
                let fresh = integrate((t * t).max(1e-4), r, 64);
                let stored = entry(j * SIZE + i);
                for k in 0..2 {
                    assert!(
                        (fresh[k] - stored[k]).abs() < 4e-3,
                        "angle {i}, rugosité {j} : {stored:?} au lieu de {fresh:?}"
                    );
                }
            }
        }
        // Valeur connue : GGX de rugosité 1 vu de face renvoie 1 − ln 2.
        assert!((entry(31 * SIZE + 31)[0] - (1.0 - 2f64.ln())).abs() < 2e-3);
    }

    #[test]
    fn markers_are_all_replaced() {
        let source = material_source();
        for marker in ["//#override", "//#brdf", "//#pattern"] {
            assert!(!source.contains(marker), "marqueur {marker} resté");
        }
    }
}
