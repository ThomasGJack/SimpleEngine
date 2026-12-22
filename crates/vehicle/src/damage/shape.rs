//! Forme de la tôle froissée : une fonction de la seule place d'un point et de la liste des
//! enfoncements. Tous les joueurs calculent donc la même épave, et deux pièces voisines
//! restent jointives.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Un enfoncement, dans le repère du modèle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Dent {
    /// Milieu de la surface touchée, avant qu'elle ne plie (m).
    pub at: Vec3,
    /// Vers où elle a été poussée, unitaire.
    pub push: Vec3,
    /// Enfoncement (m).
    pub depth: f32,
    /// Demi-largeur touchée (m), à plat.
    pub width: f32,
    /// Demi-hauteur touchée (m).
    pub height: f32,
}

/// Arrondi des nombres d'un enfoncement (m) : un état compact, lisible, le même partout.
const GRAIN: f32 = 1000.0;

impl Dent {
    /// Nombres arrondis au millimètre.
    #[must_use]
    pub fn rounded(self) -> Self {
        let r = |v: f32| (v * GRAIN).round() / GRAIN;
        let v = |v: Vec3| Vec3::new(r(v.x), r(v.y), r(v.z));
        Self {
            at: v(self.at),
            push: v(self.push),
            depth: r(self.depth),
            width: r(self.width),
            height: r(self.height),
        }
    }

    /// Les nombres d'un enfoncement venu du réseau ou d'un fichier se dessinent sans danger.
    #[must_use]
    pub fn is_sound(&self) -> bool {
        let ok = |v: f32, most: f32| (0.0..=most).contains(&v);
        self.at.is_finite()
            && self.at.length() < 100.0
            && (self.push.length() - 1.0).abs() < 0.05
            && ok(self.depth, 5.0)
            && ok(self.width, 50.0)
            && ok(self.height, 50.0)
    }

    /// Axes de la surface touchée : à plat, puis vers le haut.
    fn axes(&self) -> (Vec3, Vec3) {
        let side = self.push.cross(Vec3::Y).normalize_or(Vec3::X);
        (side, side.cross(self.push))
    }

    /// Longueur de tôle qui se plisse derrière la surface touchée (m).
    #[must_use]
    pub fn zone(&self) -> f32 {
        2.2 * self.depth + 0.2
    }

    /// Largeur de tôle entraînée autour de la surface touchée (m).
    fn spread(&self) -> f32 {
        0.12 + 0.5 * self.depth
    }

    /// `false` si aucun point de la boîte de milieu `center` et de demi-taille `half` ne bouge.
    pub(super) fn reaches(&self, center: Vec3, half: Vec3) -> bool {
        let from = center - self.at;
        // Du plan de la surface touchée au point de la boîte le plus proche, le long d'un axe.
        let near = |axis: Vec3, d: f32| d - axis.abs().dot(half);
        let (side, up) = self.axes();
        let spread = self.spread();
        near(self.push, from.dot(self.push)) < self.zone()
            && near(side, from.dot(side).abs()) < self.width + spread
            && near(up, from.dot(up).abs()) < self.height + spread
    }

    /// Déplacement (m) d'un point `p` ; `center` : milieu de la caisse, d'où la tôle ressort.
    #[must_use]
    pub fn shift(&self, p: Vec3, center: Vec3) -> Vec3 {
        let from = p - self.at;
        let along = from.dot(self.push);
        let zone = self.zone();
        if along >= zone {
            return Vec3::ZERO;
        }
        let (side, up) = self.axes();
        let (across, rise) = (from.dot(side), from.dot(up));
        // La tôle voisine est entraînée, de moins en moins.
        let spread = self.spread();
        let fade = |over: f32| {
            let t = (1.0 - over / spread).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        let share =
            fade((across.abs() - self.width).max(0.0)) * fade((rise.abs() - self.height).max(0.0));
        if share <= 0.0 {
            return Vec3::ZERO;
        }
        let q = (along / zone).max(0.0);
        let depth = self.depth * share;
        // Tout ce qui était entre la surface et la fin de la zone se tasse, sans se croiser.
        let press = self.push * (depth * (1.0 - q));
        // Le métal en trop ressort : un grand pli au milieu, de petits plis partout.
        let out = p - center;
        let out = (out - self.push * out.dot(self.push)).normalize_or_zero();
        let arch = (std::f32::consts::PI * q).sin();
        let fold = 0.24 * depth * arch * out.y.max(0.35);
        let wave = (along * 31.0 + across * 7.0).sin() * (across * 19.0 + rise * 13.0).cos();
        let crease = 0.075 * depth.min(0.5) * wave * (1.0 - q) * (along.max(0.0) * 8.0).min(1.0);
        press + out * (fold + crease)
    }
}

/// Place d'un point `p` de la carrosserie après tous les enfoncements, dans l'ordre des chocs.
#[must_use]
pub fn bent(p: Vec3, dents: &[Dent], center: Vec3) -> Vec3 {
    dents.iter().fold(p, |p, d| p + d.shift(p, center))
}

/// Enfoncements qui déplacent au moins un point de la boîte `low`–`high`, dans le même ordre :
/// [`bent`] y donne exactement la même forme qu'avec tous.
#[must_use]
pub fn dents_on(dents: &[Dent], low: Vec3, high: Vec3) -> Vec<Dent> {
    // Un peu plus grand que la boîte : les normales se mesurent à 1 cm de la surface.
    let (mut low, mut high) = (low - 0.02, high + 0.02);
    let mut kept = Vec::new();
    for d in dents {
        if !d.reaches((low + high) * 0.5, (high - low) * 0.5) {
            continue;
        }
        kept.push(*d);
        // Le suivant s'applique à la pièce déjà pliée : poussée de `depth` au plus, avec les
        // plis (`shift` : 0,24 + 0,075) de tous les côtés.
        let (moved, folds) = (d.push * d.depth * 1.01, Vec3::splat(0.32 * d.depth));
        low += moved.min(Vec3::ZERO) - folds;
        high += moved.max(Vec3::ZERO) + folds;
    }
    kept
}

/// Normale `n` de la surface en `p` une fois pliée, `at` étant déjà la place de `p`.
#[must_use]
pub fn bent_normal(p: Vec3, at: Vec3, n: Vec3, dents: &[Dent], center: Vec3) -> Vec3 {
    const STEP: f32 = 0.01;
    let n = n.normalize_or(Vec3::Y);
    let (a, b) = n.any_orthonormal_pair();
    let u = bent(p + a * STEP, dents, center) - at;
    let v = bent(p + b * STEP, dents, center) - at;
    let turned = u.cross(v);
    // `any_orthonormal_pair` est direct : a × b = n.
    turned.normalize_or(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn front(depth: f32) -> Dent {
        Dent {
            at: Vec3::new(0.0, 0.2, -2.2),
            push: Vec3::Z,
            depth,
            width: 0.9,
            height: 0.7,
        }
    }

    #[test]
    fn the_front_is_pressed_flat_and_the_cabin_stays() {
        let d = [front(0.6)];
        let c = Vec3::ZERO;
        let nose = bent(Vec3::new(0.0, 0.2, -2.2), &d, c);
        assert!((nose.z + 1.6).abs() < 0.03, "{nose}");
        // Le capot plie vers le haut.
        let hood = bent(Vec3::new(0.0, 0.45, -1.4), &d, c);
        assert!(hood.y > 0.53 && hood.z > -1.4, "{hood}");
        let seat = Vec3::new(0.4, 0.3, 0.3);
        assert_eq!(bent(seat, &d, c), seat);
    }

    #[test]
    fn sheet_never_crosses_itself() {
        let d = [front(0.8)];
        for x in [-0.8f32, 0.0, 0.5, 1.2] {
            let mut last = f32::MIN;
            for i in 0..200 {
                let z = -2.2 + i as f32 * 0.02;
                let p = bent(Vec3::new(x, 0.4, z), &d, Vec3::ZERO);
                assert!(p.z >= last - 1e-4, "{x} {z} : {} après {last}", p.z);
                last = p.z;
            }
        }
    }

    #[test]
    fn normals_stay_unit_and_unbent_metal_keeps_its_own() {
        let d = [front(0.5)];
        for (p, n) in [
            (Vec3::new(0.3, 0.5, -1.7), Vec3::Y),
            (Vec3::new(0.0, 0.2, -2.2), Vec3::NEG_Z),
            (Vec3::new(0.9, 0.1, 1.0), Vec3::X),
        ] {
            let at = bent(p, &d, Vec3::ZERO);
            let m = bent_normal(p, at, n, &d, Vec3::ZERO);
            assert!((m.length() - 1.0).abs() < 1e-3);
            assert!(m.dot(n) > 0.2, "{p} {n} {m}");
        }
    }

    #[test]
    fn rounding_is_stable() {
        let d = Dent {
            at: Vec3::new(0.123_456, 1.0 / 3.0, -2.0),
            push: Vec3::new(0.3, 0.1, 0.9).normalize(),
            depth: 0.777_77,
            width: 0.2,
            height: 0.1,
        }
        .rounded();
        assert_eq!(d, d.rounded());
        let text = serde_json::to_string(&d).unwrap();
        assert_eq!(serde_json::from_str::<Dent>(&text).unwrap(), d);
        assert!(d.is_sound());
    }

    #[test]
    fn numbers_travel_short_and_come_back_the_same() {
        // Le réseau passe par une valeur JSON : ni chiffre en trop, ni arrondi.
        for i in 0..4000u32 {
            let v = (i as f32 * 0.7).sin() * 3.0;
            for v in [v, (v * 1000.0).round() / 1000.0] {
                let d = Dent {
                    at: Vec3::splat(v),
                    depth: v,
                    ..front(0.3)
                };
                let wire = serde_json::to_value(d).unwrap().to_string();
                assert_eq!(serde_json::from_str::<Dent>(&wire).unwrap(), d, "{wire}");
            }
        }
        let wire = serde_json::to_value(front(0.778)).unwrap().to_string();
        assert!(wire.contains("0.778,"), "{wire}");
    }

    #[test]
    fn a_piece_keeps_only_the_dents_that_move_it() {
        // Suite de nombres quelconques entre 0 et 1, toujours la même.
        let mut seed = 7u32;
        let mut next = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 8) as f32 / (1u32 << 24) as f32
        };
        let (mut kept, mut all) = (0, 0);
        for _ in 0..300 {
            let dents: Vec<Dent> = (0..12)
                .map(|_| {
                    let a = next() * std::f32::consts::TAU;
                    Dent {
                        at: Vec3::new(a.cos() * 0.9, next() * 0.8 - 0.2, a.sin() * 2.2),
                        push: Vec3::new(-a.cos(), next() * 0.4 - 0.2, -a.sin()).normalize(),
                        depth: next() * 0.7,
                        width: next() * 0.8,
                        height: next() * 0.6,
                    }
                    .rounded()
                })
                .collect();
            let low = Vec3::new(next() * 1.6 - 0.9, next() * 0.8 - 0.3, next() * 4.0 - 2.2);
            let size = Vec3::new(next() * 0.6, next() * 0.5, next());
            let few = dents_on(&dents, low, low + size);
            kept += few.len();
            all += dents.len();
            for _ in 0..200 {
                let p = low + size * Vec3::new(next(), next(), next());
                let at = bent(p, &dents, Vec3::ZERO);
                assert_eq!(bent(p, &few, Vec3::ZERO), at);
                assert_eq!(
                    bent_normal(p, at, Vec3::X, &few, Vec3::ZERO),
                    bent_normal(p, at, Vec3::X, &dents, Vec3::ZERO)
                );
            }
        }
        assert!(kept * 4 < all * 3, "{kept} gardés sur {all}");
    }
}
