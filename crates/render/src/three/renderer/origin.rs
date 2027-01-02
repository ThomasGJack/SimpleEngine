//! Phase 113 — très grands mondes : origine de l'image.
//!
//! À 100 km du centre, un nombre à 32 bits ne sait plus placer un point qu'à 8 mm près : tout
//! tremblerait. Les positions d'une image sont donc mesurées depuis une origine proche de la
//! caméra ([`Frame3d::origin`]). Elle ne se déplace que par grands pas entiers ; ce que le
//! moteur garde d'une image à l'autre est alors décalé d'autant, et l'image ne change pas.

use super::*;

/// Pas de l'origine sur X et Z, en mètres. Puissance de deux : représentée sans erreur, et
/// multiple des grilles du moteur (carrés fusionnés, sondes de Lueur).
pub const ORIGIN_STEP: f64 = 1024.0;

/// Distance (m, sur X ou Z) entre la caméra et l'origine au-delà de laquelle elle est
/// déplacée. À moins de cette distance du centre du monde, l'origine reste au centre.
pub const ORIGIN_REACH: f64 = 2048.0;

/// Hauteur (m) au-delà de laquelle l'origine monte aussi (phase 170) : à 400 km, des positions
/// comptées depuis le sol n'auraient plus que 3 cm de précision et la profondeur bien moins.
pub const ORIGIN_HEIGHT: f64 = 8192.0;

/// Origine à utiliser pour une caméra placée en `eye`, l'origine en cours étant `current`.
/// Elle ne change que si la caméra s'en est trop éloignée.
#[must_use]
pub fn render_origin(eye: DVec3, current: DVec3) -> DVec3 {
    let near = |o: DVec3| {
        let away = (eye - o).abs();
        away.x.max(away.z) <= ORIGIN_REACH && away.y <= ORIGIN_HEIGHT
    };
    if !eye.is_finite() || near(current) {
        return current;
    }
    if near(DVec3::ZERO) {
        return DVec3::ZERO;
    }
    let origin = (eye / ORIGIN_STEP).round() * ORIGIN_STEP;
    if eye.y.abs() <= ORIGIN_HEIGHT {
        origin.with_y(0.0)
    } else {
        origin
    }
}

impl Renderer3d {
    /// Décale ce qui est gardé d'une image à l'autre quand l'origine change.
    pub(super) fn follow_origin(&mut self, origin: DVec3) {
        if self.origin == origin {
            return;
        }
        let delta = origin - self.origin;
        let shift = delta.as_vec3();
        self.origin = origin;
        self.post.move_origin(delta);
        for view in &mut self.view_histories {
            view.move_origin(delta);
        }
        if let Some(rt) = self.rt.as_mut() {
            rt.hybrid.move_origin(delta);
            rt.memory.forget();
        }
        self.maille.move_origin(delta);
        self.lueur.set_origin(origin);
        self.hlod.move_origin(delta);
        self.effects.move_origin(shift);
        self.volumes.move_origin(shift);
        self.nature.origin = origin;
        // Les cartes d'ombre sont redessinées ; leur grille reste celle du monde.
        self.shadow_cache.clear();
        for (position, _) in self.point_slots.iter_mut().flatten() {
            *position -= shift;
        }
        if let Some(grid) = self.gi_grid.as_mut() {
            grid.origin -= shift;
        }
        if let Some(position) = self.env_position.as_mut() {
            *position -= shift;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_climbs_with_a_ship_and_comes_back_down() {
        let up = render_origin(DVec3::new(10.0, 400_000.0, 0.0), DVec3::ZERO);
        assert!((up.y - 400_000.0).abs() <= ORIGIN_STEP);
        assert_eq!(
            render_origin(DVec3::new(10.0, 8_000.0, 0.0), up),
            DVec3::ZERO
        );
        let far = DVec3::new(50_000.0, 5_000.0, 0.0);
        assert_eq!(render_origin(far, up).y, 0.0);
    }

    #[test]
    fn origin_stays_at_the_centre_then_follows_by_whole_steps() {
        let at = |x: f64, from: DVec3| render_origin(DVec3::new(x, 30.0, -5.0), from);
        assert_eq!(at(2000.0, DVec3::ZERO), DVec3::ZERO);
        let far = at(100_000.0, DVec3::ZERO);
        assert_eq!(far, DVec3::new(100_352.0, 0.0, 0.0));
        // Un aller-retour autour d'un pas ne la fait pas bouger sans cesse.
        assert_eq!(at(98_700.0, far), far);
        assert_eq!(at(98_300.0, far), DVec3::new(98_304.0, 0.0, 0.0));
        assert_eq!(at(1500.0, far), DVec3::ZERO);
        assert_eq!(render_origin(DVec3::NAN, far), far);
    }
}
