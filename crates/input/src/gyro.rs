//! Visée au gyroscope (phase 132) : tourner le téléphone tourne la vue, du même angle.
//!
//! Le téléphone n'est jamais tenu tout à fait droit. L'axe gauche-droite de la visée suit donc
//! la verticale réelle, donnée par la pesanteur : pivoter le téléphone à plat ou debout donne
//! le même résultat. Méthode « player space » décrite par Jibb Smart (GyroWiki).

use serde::{Deserialize, Serialize};

/// Ce que l'appareil a mesuré depuis la dernière lecture, dans le repère de l'écran tel que le
/// joueur le voit : x vers la droite, y vers le haut, z vers ses yeux.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Motion {
    /// Rotation autour de chaque axe (radians, sens direct).
    pub turned: [f32; 3],
    /// Direction du haut ; nulle si l'appareil ne la donne pas.
    pub up: [f32; 3],
}

/// Un trou plus long entre deux mesures (s) n'est pas un mouvement connu : le téléphone dormait.
const LONGEST_GAP: f32 = 0.5;

/// Additionne les vitesses de rotation mesurées par un gyroscope. Entre deux mesures, la vitesse
/// passe de l'une à l'autre en ligne droite : une mesure perdue par un téléphone occupé ne fait
/// pas perdre l'angle parcouru.
#[derive(Debug, Clone, Default)]
pub struct Turning {
    last: Option<(i64, [f32; 3])>,
}

impl Turning {
    /// Rotation (radians) depuis la mesure précédente. `time` : instant de la mesure (ns) ;
    /// `rate` : vitesse autour de chaque axe (rad/s).
    pub fn add(&mut self, time: i64, rate: [f32; 3]) -> [f32; 3] {
        let Some((before, old)) = self.last.replace((time, rate)) else {
            return [0.0; 3];
        };
        let dt = (time - before) as f32 * 1e-9;
        if !(0.0..=LONGEST_GAP).contains(&dt) {
            return [0.0; 3];
        }
        std::array::from_fn(|i| (old[i] + rate[i]) * 0.5 * dt)
    }
}

/// Rotation (°/s) sous laquelle la main tremble plus qu'elle ne vise : le mouvement y est
/// réduit sans être coupé.
const TREMBLE: f32 = 1.5;
/// Le téléphone penché de 45° perd une part du mouvement : jusqu'où la rattraper.
const RELAX: f32 = 1.41;

impl Motion {
    /// Rotation de la vue en degrés, vers la droite et vers le haut, pour un mouvement de `dt`
    /// secondes.
    #[must_use]
    pub fn aim(&self, dt: f32) -> [f32; 2] {
        let [x, y, z] = self.turned.map(f32::to_degrees);
        if ![x, y, z].iter().all(|v| v.is_finite()) || dt <= 0.0 {
            return [0.0; 2];
        }
        let length = self.up.iter().map(|v| v * v).sum::<f32>().sqrt();
        let [_, up_y, up_z] = if length.is_finite() && length > 1e-3 {
            self.up.map(|v| v / length)
        } else {
            [0.0, 1.0, 0.0]
        };
        let around = y * up_y + z * up_z;
        let right = -around.signum() * (around.abs() * RELAX).min(y.hypot(z));
        let speed = right.hypot(x) / dt;
        let steady = (speed / TREMBLE).min(1.0);
        [right * steady, x * steady]
    }
}

/// Tourne une mesure du repère du téléphone (tenu debout) à celui de l'écran. `quarter_turns` :
/// rotation de l'affichage donnée par le système, en quarts de tour.
#[must_use]
pub fn to_screen([x, y, z]: [f32; 3], quarter_turns: u8) -> [f32; 3] {
    match quarter_turns % 4 {
        1 => [-y, x, z],
        2 => [-x, -y, z],
        3 => [y, -x, z],
        _ => [x, y, z],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) {
        assert!(
            (a[0] - b[0]).abs() < 0.05 && (a[1] - b[1]).abs() < 0.05,
            "{a:?} au lieu de {b:?}"
        );
    }

    fn turn(degrees: [f32; 3], up: [f32; 3]) -> [f32; 2] {
        Motion {
            turned: degrees.map(f32::to_radians),
            up,
        }
        .aim(0.1)
    }

    #[test]
    fn the_view_turns_like_the_phone_however_it_is_held() {
        // Debout : pivoter vers la gauche (sens direct autour du haut) tourne à gauche.
        close(turn([0.0, 10.0, 0.0], [0.0, 9.8, 0.0]), [-10.0, 0.0]);
        // Le haut du téléphone vers soi : la caméra regarde vers le haut.
        close(turn([10.0, 0.0, 0.0], [0.0, 9.8, 0.0]), [0.0, 10.0]);
        // À plat sur la table, écran vers le haut : pivoter autour de la verticale.
        close(turn([0.0, 0.0, 10.0], [0.0, 0.0, 9.8]), [-10.0, 0.0]);
        // Penché de 45° : la même rotation autour de la verticale tourne autant la vue.
        let s = std::f32::consts::FRAC_1_SQRT_2;
        close(
            turn([0.0, 10.0 * s, 10.0 * s], [0.0, 9.8 * s, 9.8 * s]),
            [-10.0, 0.0],
        );
        // Sans pesanteur connue, le téléphone est supposé debout.
        close(turn([0.0, 10.0, 0.0], [0.0; 3]), [-10.0, 0.0]);
    }

    #[test]
    fn a_trembling_hand_barely_moves_the_view() {
        let rest = turn([0.0, 0.015, 0.0], [0.0, 9.8, 0.0]);
        assert!(rest[0].abs() < 0.002, "{rest:?}");
        assert_eq!(turn([f32::NAN, 1.0, 0.0], [0.0; 3]), [0.0; 2]);
    }

    #[test]
    fn a_phone_on_its_side_keeps_up_as_up() {
        // Couché vers la gauche (affichage tourné d'un quart) : la pesanteur, lue selon le
        // grand côté droit du téléphone, revient vers le haut de l'écran.
        assert_eq!(to_screen([9.8, 0.0, 0.0], 1), [0.0, 9.8, 0.0]);
        assert_eq!(to_screen([-9.8, 0.0, 0.0], 3), [0.0, 9.8, 0.0]);
        assert_eq!(to_screen([0.0, -9.8, 0.0], 2), [0.0, 9.8, 0.0]);
    }

    #[test]
    fn a_busy_phone_loses_measures_but_not_the_angle() {
        // Deux secondes qui accélèrent puis freinent, 200 mesures par seconde.
        let rate = |t: f32| (t * std::f32::consts::FRAC_PI_2).sin();
        let turned = |kept: &dyn Fn(i64) -> bool| -> f32 {
            let mut turning = Turning::default();
            (0..=400)
                .filter(|&i| kept(i))
                .map(|i| turning.add(i * 5_000_000, [0.0, rate(i as f32 * 0.005), 0.0])[1])
                .sum::<f32>()
                .to_degrees()
        };
        let whole = turned(&|_| true);
        assert!((whole - 72.95).abs() < 0.1, "{whole}°");
        // Une mesure tous les 150 ms seulement, puis un trou de 0,4 s.
        for lost in [
            turned(&|i| i % 30 == 0 || i == 400),
            turned(&|i| !(120..200).contains(&i)),
        ] {
            assert!(
                (lost - whole).abs() < whole * 0.02,
                "{lost}° au lieu de {whole}"
            );
        }
        // Le téléphone s'est endormi : rien n'est inventé.
        let mut turning = Turning::default();
        turning.add(0, [0.0, 1.0, 0.0]);
        assert_eq!(turning.add(3_000_000_000, [0.0, 1.0, 0.0]), [0.0; 3]);
    }
}
