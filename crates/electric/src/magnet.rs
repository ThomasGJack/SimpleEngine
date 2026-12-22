//! Force des aimants et des électroaimants sur le fer, et entre aimants.

use std::f64::consts::PI;

use glam::Vec3;
use se_ecs::Magnet;

/// Perméabilité du vide (H/m).
pub const MU0: f64 = 4.0e-7 * PI;
/// Champ (T) que le fer ne dépasse pas.
const SATURATION: f64 = 1.8;
/// Jeu (m) qui reste entre deux pièces de fer posées l'une sur l'autre : peinture, rugosité.
const PAINT: f64 = 1e-4;

/// Force (N) d'un champ `tesla` sur `area` m² de fer.
#[must_use]
pub fn pull(tesla: f64, area: f64) -> f64 {
    tesla * tesla * area / (2.0 * MU0)
}

/// Force (N) d'un aimant permanent sur une plaque de fer à `gap` mètres, dont `area` m² lui font
/// face. Champ d'un cylindre aimanté sur son axe, doublé par le fer qui lui répond.
#[must_use]
pub fn magnet_pull(magnet: &Magnet, gap: f64, area: f64) -> f64 {
    let radius = f64::from(magnet.size[0]) / 2.0;
    let thick = f64::from(magnet.size[1]);
    let g = gap.max(PAINT);
    let field =
        f64::from(magnet.tesla) * ((thick + g) / radius.hypot(thick + g) - g / radius.hypot(g));
    pull(field.min(SATURATION), area.min(PI * radius * radius))
}

/// Force (N) d'un électroaimant en U de `turns` tours parcourus par `amps`, à `gap` mètres d'une
/// pièce de fer ; `pole` : surface d'un pôle (m²).
#[must_use]
pub fn coil_pull(turns: f64, amps: f64, pole: f64, gap: f64, area: f64) -> f64 {
    let field = MU0 * turns * amps.abs() / (2.0 * gap.max(PAINT));
    // Le fer sature en douceur.
    let field = SATURATION * (field / SATURATION).tanh();
    pull(field, (2.0 * pole).min(area))
}

/// Force (N) du premier aimant sur le second, chacun vu comme un dipôle ; `between` va du
/// premier au second, `up` sont leurs axes nord.
#[must_use]
pub fn magnets_push(a: &Magnet, a_up: Vec3, b: &Magnet, b_up: Vec3, between: Vec3) -> Vec3 {
    let moment = |m: &Magnet| {
        let radius = f64::from(m.size[0]) / 2.0;
        f64::from(m.tesla) * PI * radius * radius * f64::from(m.size[1]) / MU0
    };
    let least = (a.size[1] + b.size[1]) / 2.0;
    let r = between.length().max(least).max(1e-3);
    let n = between.normalize_or(Vec3::Y);
    let (ma, mb) = (a_up.dot(n), b_up.dot(n));
    let shape = a_up * mb + b_up * ma + n * a_up.dot(b_up) - n * 5.0 * ma * mb;
    let scale = 3.0 * MU0 * moment(a) * moment(b) / (4.0 * PI * f64::from(r).powi(4));
    shape * scale as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_tesla_lifts_forty_kilos_per_ten_square_centimetres() {
        // B²A/2µ0 = 398 N pour 1 T sur 10 cm².
        assert!((pull(1.0, 1e-3) - 397.9).abs() < 0.1);
    }

    #[test]
    fn a_magnet_weakens_with_distance_and_opposite_poles_attract() {
        let m = Magnet::default();
        let force = |gap| magnet_pull(&m, gap, 1.0);
        assert!((200.0..1000.0).contains(&force(0.0)), "{}", force(0.0));
        assert!(force(0.05) < force(0.0) / 20.0);
        let up = Vec3::Y;
        let push = magnets_push(&m, up, &m, up, Vec3::Y * 0.1);
        assert!(push.y < 0.0, "nord contre sud : ils s'attirent, {push}");
        let push = magnets_push(&m, up, &m, -up, Vec3::Y * 0.1);
        assert!(push.y > 0.0, "nord contre nord : ils se repoussent, {push}");
    }

    #[test]
    fn iron_saturates() {
        let one = coil_pull(1000.0, 5.0, 1e-2, 0.0, 1.0);
        let two = coil_pull(1000.0, 50.0, 1e-2, 0.0, 1.0);
        assert!((two / one - 1.0).abs() < 0.01, "{one} {two}");
        assert!((two / pull(SATURATION, 2e-2) - 1.0).abs() < 0.01);
    }
}
