//! D'où vient l'erreur d'une zone : ce qui se voit à l'écran, ou ce qui change le résultat.

use glam::{DVec3, Vec3};

/// Part de l'erreur gardée hors de l'image : assez pour une ombre ou un reflet, et pour qu'un
/// demi-tour ne montre pas une zone grossière.
const BEHIND: f32 = 0.125;

/// Œil qui regarde la scène (client seulement).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Eye {
    at: DVec3,
    ahead: Vec3,
    /// Pixels d'un mètre placé à un mètre.
    scale: f32,
    /// Tangente du demi-angle du cône qui contient toute l'image, et sa sécante.
    cone: f32,
    slant: f32,
}

impl Eye {
    /// Caméra en `at` qui regarde vers `ahead`, champ vertical `view` (radians), image de
    /// `width` × `height` pixels.
    #[must_use]
    pub fn new(at: DVec3, ahead: Vec3, view: f32, width: f32, height: f32) -> Self {
        let half = (view * 0.5).tan().max(1e-3);
        let aspect = width / height.max(1.0);
        let cone = half * (1.0 + aspect * aspect).sqrt();
        Self {
            at,
            ahead: ahead.normalize_or_zero(),
            scale: height / (2.0 * half),
            cone,
            slant: (1.0 + cone * cone).sqrt(),
        }
    }

    /// Où est la caméra.
    #[must_use]
    pub fn place(&self) -> DVec3 {
        self.at
    }

    /// `true` si cet œil voit à peu près comme `other` : à moins de `reach` mètres, tourné de
    /// moins de deux degrés, même image. Les erreurs déjà mesurées peuvent resservir.
    #[must_use]
    pub fn alike(&self, other: &Self, reach: f64) -> bool {
        self.at.distance_squared(other.at) <= reach * reach
            && self.ahead.dot(other.ahead) > 0.9994
            && self.scale == other.scale
            && self.cone == other.cone
    }

    /// Taille à l'écran (pixels) d'un écart de `metres` dans une boule de rayon `radius` placée en
    /// `at` : c'est l'erreur à donner à une zone. Prise au point le plus proche de la zone.
    #[must_use]
    pub fn pixels(&self, at: DVec3, radius: f32, metres: f32) -> f32 {
        let to = (at - self.at).as_vec3();
        let away2 = to.length_squared();
        let away = away2.sqrt();
        // Dans la zone ou contre elle : à dix centimètres au plus près.
        let size = metres * self.scale / (away - radius).max(0.1);
        // Dans le cône de l'image, élargi de la zone.
        let ahead = to.dot(self.ahead);
        let aside = (away2 - ahead * ahead).max(0.0).sqrt();
        if away <= radius || aside - ahead * self.cone <= radius * self.slant {
            size
        } else {
            size * BEHIND
        }
    }
}

/// Erreur d'une zone qui touche quelque chose : écart prévu au plus grossier (force, volume,
/// vitesse…) sur l'écart toléré, dans la même unité. Vaut même hors de l'image ; c'est la seule
/// permise dans [`crate::Pool::Game`].
#[must_use]
pub fn touch_error(gap: f32, tolerated: f32) -> f32 {
    if tolerated > 0.0 {
        gap.abs() / tolerated
    } else if gap == 0.0 {
        0.0
    } else {
        f32::MAX
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_error_shrinks_with_distance_and_outside_the_picture() {
        let here = DVec3::new(1e5, 0.0, 0.0);
        let eye = Eye::new(here, Vec3::NEG_Z, 1.0, 1920.0, 1080.0);
        let at = |x: f64, z: f64| eye.pixels(here + DVec3::new(x, 0.0, z), 0.5, 0.01);
        let (near, far) = (at(0.0, -5.5), at(0.0, -50.5));
        // 1 cm à 5 m, champ de 1 radian sur 1080 pixels.
        assert!((near - 0.01 * 1080.0 / (2.0 * 0.5463 * 5.0)).abs() < 0.01);
        assert!((near / far - 10.0).abs() < 0.01);
        assert!(at(0.0, 5.5) < near * 0.2, "derrière");
        assert!((at(5.0, -5.5) / at(-5.0, -5.5) - 1.0).abs() < 1e-3);
        assert!(at(0.0, 0.0).is_finite());
    }
}
