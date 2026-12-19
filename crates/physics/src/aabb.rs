//! Collisions AABB maison : boîtes alignées sur les axes, sans `rapier2d`.
//!
//! Pour les cas simples et très nombreux (déplacement de personnages sur une carte en
//! tuiles, zones de déclenchement) où un moteur physique complet est superflu.

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// Boîte alignée sur les axes, en mètres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Aabb {
    /// Coin bas-gauche.
    pub min: Vec2,
    /// Coin haut-droit.
    pub max: Vec2,
}

/// Côtés touchés pendant un [`Aabb::move_and_slide`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AabbHits {
    /// Bloqué sur l'axe X (mur à gauche ou à droite).
    pub x: bool,
    /// Bloqué en descendant (posé sur un sol).
    pub below: bool,
    /// Bloqué en montant (plafond).
    pub above: bool,
}

/// Résultat d'un [`Aabb::move_and_slide`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlideResult {
    /// Boîte à sa position finale.
    pub aabb: Aabb,
    /// Déplacement réellement effectué.
    pub moved: Vec2,
    /// Côtés bloqués.
    pub hits: AabbHits,
}

impl Aabb {
    /// Boîte de coins `min` et `max` (réordonnés si besoin).
    #[must_use]
    pub fn new(a: Vec2, b: Vec2) -> Self {
        Self {
            min: a.min(b),
            max: a.max(b),
        }
    }

    /// Boîte centrée en `center`, de demi-taille `half`.
    #[must_use]
    pub fn from_center(center: Vec2, half: Vec2) -> Self {
        let half = half.abs();
        Self {
            min: center - half,
            max: center + half,
        }
    }

    /// Centre de la boîte.
    #[must_use]
    pub fn center(&self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    /// Demi-taille de la boîte.
    #[must_use]
    pub fn half_extents(&self) -> Vec2 {
        (self.max - self.min) * 0.5
    }

    /// Boîte déplacée de `delta`.
    #[must_use]
    pub fn translated(&self, delta: Vec2) -> Self {
        Self {
            min: self.min + delta,
            max: self.max + delta,
        }
    }

    /// Vrai si les boîtes se chevauchent (bords qui se touchent exclus).
    #[must_use]
    pub fn intersects(&self, other: &Self) -> bool {
        self.min.x < other.max.x
            && self.max.x > other.min.x
            && self.min.y < other.max.y
            && self.max.y > other.min.y
    }

    /// Vrai si le point est dans la boîte (bords inclus).
    #[must_use]
    pub fn contains_point(&self, point: Vec2) -> bool {
        point.cmpge(self.min).all() && point.cmple(self.max).all()
    }

    /// Plus petit déplacement qui sépare `self` de `other`, ou `None` s'ils ne se chevauchent pas.
    ///
    /// Le vecteur est à appliquer à `self` ; il suit l'axe de moindre pénétration.
    #[must_use]
    pub fn penetration(&self, other: &Self) -> Option<Vec2> {
        if !self.intersects(other) {
            return None;
        }
        let push_right = other.max.x - self.min.x;
        let push_left = self.max.x - other.min.x;
        let push_up = other.max.y - self.min.y;
        let push_down = self.max.y - other.min.y;
        let x = if push_right < push_left {
            push_right
        } else {
            -push_left
        };
        let y = if push_up < push_down {
            push_up
        } else {
            -push_down
        };
        Some(if x.abs() <= y.abs() {
            Vec2::new(x, 0.0)
        } else {
            Vec2::new(0.0, y)
        })
    }

    /// Déplace la boîte de `delta` en glissant contre les `obstacles` (axe X puis axe Y).
    ///
    /// La boîte s'arrête au contact sans jamais traverser un obstacle, même rapide.
    /// Les obstacles qui chevauchent déjà la boîte au départ sont ignorés (pas de blocage).
    #[must_use]
    pub fn move_and_slide(&self, delta: Vec2, obstacles: &[Aabb]) -> SlideResult {
        let mut hits = AabbHits::default();
        let mut current = *self;

        let dx = Self::clamp_axis(&current, delta.x, obstacles, Axis::X);
        if dx != delta.x {
            hits.x = true;
        }
        current = current.translated(Vec2::new(dx, 0.0));

        let dy = Self::clamp_axis(&current, delta.y, obstacles, Axis::Y);
        if dy != delta.y {
            if delta.y < 0.0 {
                hits.below = true;
            } else {
                hits.above = true;
            }
        }
        current = current.translated(Vec2::new(0.0, dy));

        SlideResult {
            aabb: current,
            moved: Vec2::new(dx, dy),
            hits,
        }
    }

    fn clamp_axis(aabb: &Aabb, delta: f32, obstacles: &[Aabb], axis: Axis) -> f32 {
        if delta == 0.0 {
            return 0.0;
        }
        let (lo, hi, olo, ohi) = match axis {
            Axis::X => (aabb.min.y, aabb.max.y, aabb.min.x, aabb.max.x),
            Axis::Y => (aabb.min.x, aabb.max.x, aabb.min.y, aabb.max.y),
        };
        let mut allowed = delta;
        for obstacle in obstacles {
            if aabb.intersects(obstacle) {
                continue;
            }
            let (o_lo, o_hi, o_min, o_max) = match axis {
                Axis::X => (
                    obstacle.min.y,
                    obstacle.max.y,
                    obstacle.min.x,
                    obstacle.max.x,
                ),
                Axis::Y => (
                    obstacle.min.x,
                    obstacle.max.x,
                    obstacle.min.y,
                    obstacle.max.y,
                ),
            };
            // Recouvrement sur l'autre axe requis pour bloquer.
            if !(lo < o_hi && hi > o_lo) {
                continue;
            }
            if allowed > 0.0 && o_min >= ohi {
                allowed = allowed.min(o_min - ohi);
            } else if allowed < 0.0 && o_max <= olo {
                allowed = allowed.max(o_max - olo);
            }
        }
        allowed
    }
}

#[derive(Clone, Copy)]
enum Axis {
    X,
    Y,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(x: f32, y: f32) -> Aabb {
        Aabb::from_center(Vec2::new(x, y), Vec2::splat(0.5))
    }

    #[test]
    fn intersects_and_contains() {
        assert!(unit(0.0, 0.0).intersects(&unit(0.9, 0.0)));
        assert!(
            !unit(0.0, 0.0).intersects(&unit(1.0, 0.0)),
            "bords qui se touchent"
        );
        assert!(unit(0.0, 0.0).contains_point(Vec2::new(0.5, -0.5)));
        assert!(!unit(0.0, 0.0).contains_point(Vec2::new(0.6, 0.0)));
        let b = Aabb::new(Vec2::new(2.0, 3.0), Vec2::new(-1.0, 1.0));
        assert_eq!(b.min, Vec2::new(-1.0, 1.0));
        assert_eq!(b.center(), Vec2::new(0.5, 2.0));
        assert_eq!(b.half_extents(), Vec2::new(1.5, 1.0));
    }

    #[test]
    fn penetration_uses_smallest_axis() {
        let push = unit(0.0, 0.0).penetration(&unit(0.8, 0.1)).unwrap();
        assert!((push - Vec2::new(-0.2, 0.0)).length() < 1e-6, "{push}");
        let push = unit(0.0, 0.9).penetration(&unit(0.0, 0.0)).unwrap();
        assert!((push - Vec2::new(0.0, 0.1)).length() < 1e-6, "{push}");
        assert!(unit(0.0, 0.0).penetration(&unit(3.0, 0.0)).is_none());
    }

    #[test]
    fn slide_stops_on_floor_and_wall() {
        let floor = Aabb::new(Vec2::new(-10.0, -1.0), Vec2::new(10.0, 0.0));
        let wall = Aabb::new(Vec2::new(2.0, 0.0), Vec2::new(3.0, 5.0));
        let player = unit(0.0, 2.0);
        // Chute très rapide : ne traverse pas le sol.
        let r = player.move_and_slide(Vec2::new(0.0, -100.0), &[floor, wall]);
        assert!((r.aabb.min.y - 0.0).abs() < 1e-6, "{:?}", r.aabb);
        assert!(r.hits.below && !r.hits.x);
        // Vers la droite : s'arrête contre le mur, glisse en Y.
        let r = player.move_and_slide(Vec2::new(5.0, 0.5), &[floor, wall]);
        assert!((r.aabb.max.x - 2.0).abs() < 1e-6, "{:?}", r.aabb);
        assert!(r.hits.x);
        assert!((r.moved.y - 0.5).abs() < 1e-6);
        // Libre : déplacement complet.
        let r = player.move_and_slide(Vec2::new(-1.0, 1.0), &[floor, wall]);
        assert_eq!(r.moved, Vec2::new(-1.0, 1.0));
        assert_eq!(r.hits, AabbHits::default());
    }
}
