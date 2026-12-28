//! Ce que la matière touche : le décor, et des solides qui la poussent et qu'elle freine.

use glam::{Quat, Vec3};

/// Forme d'un solide, centrée sur lui.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shape {
    /// Boule de ce rayon (m).
    Ball(f32),
    /// Boîte : demi-côtés (m) et arrondi des arêtes (m).
    Block(Vec3, f32),
    /// Roue ou rouleau d'axe X : rayon et demi-largeur (m).
    Wheel(f32, f32),
    /// Gélule d'axe Y : rayon et demi-longueur du segment (m).
    Capsule(f32, f32),
}

impl Shape {
    /// Distance signée au point `p`, dans le repère de la forme.
    #[must_use]
    pub fn gap(&self, p: Vec3) -> f32 {
        let corner = |q: Vec3| q.max(Vec3::ZERO).length() + q.max_element().min(0.0);
        match *self {
            Self::Ball(radius) => p.length() - radius,
            Self::Block(half, round) => corner(p.abs() - half + round) - round,
            Self::Wheel(radius, half) => {
                let q = Vec3::new(p.x.abs() - half, p.y.hypot(p.z) - radius, -1e9);
                corner(q)
            }
            Self::Capsule(radius, half) => (p - Vec3::Y * p.y.clamp(-half, half)).length() - radius,
        }
    }

    /// Rayon de la boule qui contient la forme (m).
    #[must_use]
    pub fn reach(&self) -> f32 {
        match *self {
            Self::Ball(radius) => radius,
            Self::Block(half, _) => half.length(),
            Self::Wheel(radius, half) => radius.hypot(half),
            Self::Capsule(radius, half) => radius + half,
        }
    }
}

/// Un solide dont l'appelant décide le mouvement.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Solid {
    /// Forme.
    pub shape: Shape,
    /// Centre (m) et orientation au début de l'avance.
    pub at: Vec3,
    /// Orientation.
    pub turn: Quat,
    /// Vitesse du centre (m/s).
    pub velocity: Vec3,
    /// Rotation (rad/s).
    pub spin: Vec3,
    /// Frottement de la matière contre lui.
    pub friction: f32,
}

impl Solid {
    /// Solide immobile.
    #[must_use]
    pub fn new(shape: Shape, at: Vec3) -> Self {
        Self {
            shape,
            at,
            turn: Quat::IDENTITY,
            velocity: Vec3::ZERO,
            spin: Vec3::ZERO,
            friction: 0.6,
        }
    }

    /// Distance signée et normale au point `p`.
    #[must_use]
    pub fn meet(&self, p: Vec3) -> (f32, Vec3) {
        let local = self.turn.inverse() * (p - self.at);
        let gap = self.shape.gap(local);
        let e = 1e-3;
        let slope = |step: Vec3| self.shape.gap(local + step) - self.shape.gap(local - step);
        let normal = Vec3::new(slope(Vec3::X * e), slope(Vec3::Y * e), slope(Vec3::Z * e));
        (gap, self.turn * normal.normalize_or(Vec3::Y))
    }

    /// Vitesse du solide au point `p` (m/s).
    #[must_use]
    pub fn velocity_at(&self, p: Vec3) -> Vec3 {
        self.velocity + self.spin.cross(p - self.at)
    }

    /// Avance de `dt` secondes.
    pub fn advance(&mut self, dt: f32) {
        self.at += self.velocity * dt;
        self.turn = (Quat::from_scaled_axis(self.spin * dt) * self.turn).normalize();
    }
}

/// Effort de la matière sur un solide.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Push {
    /// Force moyenne (N).
    pub force: Vec3,
    /// Moment autour du centre du solide (N·m).
    pub torque: Vec3,
}

/// Décor immobile : distance signée au point demandé.
pub type Ground<'a> = dyn Fn(Vec3) -> f32 + Sync + 'a;
