//! Horloges en `f32` qui restent justes sur un serveur allumé des jours : au-delà de quelques
//! heures, un pas de 50 ms s'arrondit, puis (vers douze jours) ne change plus rien.

/// Durée de lecture (s) au-delà de laquelle un clip en boucle revient à ses premiers tours.
pub const LONG_PLAY: f32 = 21_600.0;

/// Ajoute `add` à `value` sans rien perdre : `rest` garde ce que l'arrondi a laissé de côté.
pub fn add_exact(value: &mut f32, rest: &mut f32, add: f64) {
    let exact = f64::from(*value) + f64::from(*rest) + add;
    *value = exact as f32;
    *rest = (exact - f64::from(*value)) as f32;
}

/// Pour `serde` : un reste nul ne s'écrit pas dans la scène.
#[must_use]
pub fn is_zero(rest: &f32) -> bool {
    *rest == 0.0
}

/// Instant de lecture d'un clip en boucle de `duration` secondes, ramené dans son premier tour
/// après [`LONG_PLAY`] : la pose est la même, et le temps continue d'avancer. `None` : rien à
/// changer.
#[must_use]
pub fn fold_loop(time: f32, duration: f64) -> Option<f32> {
    (time.abs() > LONG_PLAY && time.is_finite() && duration > 0.0)
        .then(|| (f64::from(time) % duration) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_steps_are_never_lost() {
        let (mut value, mut rest) = (1_048_576.0_f32, 0.0_f32);
        for _ in 0..20 * 60 {
            add_exact(&mut value, &mut rest, 0.05);
        }
        assert!((value - 1_048_636.0).abs() < 0.13, "{value}");
    }

    #[test]
    fn a_long_loop_comes_back_to_the_same_pose() {
        assert_eq!(fold_loop(100.0, 1.5), None);
        assert_eq!(fold_loop(30_000.5, 1.5), Some(0.5));
        assert_eq!(fold_loop(f32::INFINITY, 1.5), None);
        assert_eq!(fold_loop(30_000.0, 0.0), None);
    }
}
