//! Bras hydrauliques : pelle, chargeur, grue. Une tourelle, puis une chaîne de segments.
//!
//! Un vérin pousse avec `F = p × A` sur un bras de levier : il soulève tant que ce moment
//! dépasse celui des poids, sinon il cale. Sa vitesse vient du débit de la pompe : `v = Q / A`.
//! Le clapet anti-retour tient la charge quand le conducteur lâche la commande.
//! Le poids du bras et de sa charge appuie sur le véhicule là où il se trouve vraiment :
//! trop loin ou trop lourd, l'engin bascule.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use super::dig::{Digger, ToolShape};
use crate::physics::GRAVITY;

/// Segments d'un bras, au plus.
pub const MAX_LINKS: usize = 4;

/// Position du bras.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ArmState {
    /// Tourelle (rad, positif à gauche).
    pub slew: f32,
    /// Angle de chaque segment autour de son axe, par rapport au plan (rad, positif vers le
    /// haut).
    pub links: [f32; MAX_LINKS],
    /// Charge accrochée au bout (kg).
    pub payload: f32,
    /// Terre dans le godet ou poussée par la lame (kg).
    pub soil: f32,
}

/// Effort du sol sur l'outil (N).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Resistance {
    /// À plat, quand il tranche.
    pub cut: f32,
    /// Vers le bas, quand il s'enfonce.
    pub sink: f32,
}

/// Segment et son vérin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Link {
    /// Axe du segment, au repos (repère du plan).
    pub pivot: Vec3,
    /// Bout du segment, au repos.
    pub tip: Vec3,
    /// Centre de gravité, au repos.
    pub cg: Vec3,
    /// Masse (kg).
    pub mass: f32,
    /// Angles extrêmes (rad).
    pub range: [f32; 2],
    /// Section des pistons (m²).
    pub area: f32,
    /// Bras de levier du vérin (m).
    pub lever: f32,
    /// Pression maximale (Pa).
    pub pressure: f32,
    /// Débit de la pompe (m³/s).
    pub flow: f32,
}

impl Link {
    /// Moment maximal autour de l'axe (N·m).
    #[must_use]
    pub fn torque(&self) -> f32 {
        self.pressure * self.area * self.lever
    }

    /// Vitesse de rotation maximale (rad/s).
    #[must_use]
    pub fn rate(&self) -> f32 {
        self.flow / (self.area * self.lever).max(1e-6)
    }
}

/// Bras complet.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Arm {
    /// Axe vertical de la tourelle et vitesse (rad/s), s'il y en a une.
    pub turret: Option<(Vec3, f32)>,
    /// Masse et centre de gravité au repos de la tourelle.
    pub cab: (f32, Vec3),
    /// Segments, du véhicule vers le bout.
    pub links: Vec<Link>,
    /// Godet ou lame : le dernier segment.
    pub digger: Option<Digger>,
}

/// Déplacement d'une partie mobile par rapport au plan : un point `p` va en `q × p + at`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Translation.
    pub at: Vec3,
    /// Rotation.
    pub rotation: Quat,
}

impl Frame {
    /// Rien n'a bougé.
    pub const REST: Self = Self {
        at: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    };

    /// Où va le point `p` du plan.
    #[must_use]
    pub fn point(&self, p: Vec3) -> Vec3 {
        self.at + self.rotation * p
    }

    /// Ajoute une rotation autour du point `pivot` du plan.
    fn turned(&self, pivot: Vec3, q: Quat) -> Self {
        let rotation = self.rotation * q;
        Self {
            at: self.point(pivot) - rotation * pivot,
            rotation,
        }
    }
}

impl Arm {
    /// Place de la tourelle, puis de chaque segment.
    #[must_use]
    pub fn frames(&self, s: &ArmState) -> (Frame, Vec<Frame>) {
        let cab = self.turret.map_or(Frame::REST, |(axis, _)| {
            Frame::REST.turned(axis, Quat::from_rotation_y(s.slew))
        });
        let mut now = cab;
        let links = self
            .links
            .iter()
            .zip(s.links)
            .map(|(l, angle)| {
                now = now.turned(l.pivot, Quat::from_rotation_x(angle));
                now
            })
            .collect();
        (cab, links)
    }

    /// Bout du bras (repère du véhicule).
    #[must_use]
    pub fn tip(&self, s: &ArmState) -> Option<Vec3> {
        let (_, frames) = self.frames(s);
        Some(frames.last()?.point(self.links.last()?.tip))
    }

    /// Direction du dernier segment, de son axe à son bout (repère du véhicule).
    #[must_use]
    pub fn reach(&self, s: &ArmState) -> Vec3 {
        let (_, frames) = self.frames(s);
        frames
            .last()
            .zip(self.links.last())
            .map_or(Vec3::NEG_Z, |(f, l)| {
                (f.rotation * (l.tip - l.pivot)).normalize_or(Vec3::NEG_Z)
            })
    }

    /// Terre que le bras soulève (kg) : celle d'une lame reste au sol.
    #[must_use]
    pub fn lifted(&self, s: &ArmState) -> f32 {
        match self.digger {
            Some(d) if d.shape != ToolShape::Blade => s.soil,
            _ => 0.0,
        }
    }

    /// Poids mobiles : (position au repos, position réelle, masse), la charge en dernier.
    #[must_use]
    pub fn weights(&self, s: &ArmState) -> Vec<(Vec3, Vec3, f32)> {
        let (cab, frames) = self.frames(s);
        let mut out = vec![(self.cab.1, cab.point(self.cab.1), self.cab.0)];
        for (l, f) in self.links.iter().zip(&frames) {
            out.push((l.cg, f.point(l.cg), l.mass));
        }
        out
    }

    /// Moment des poids (N·m) que le vérin du segment `i` doit vaincre. `down` : direction du
    /// poids dans le repère du véhicule.
    #[must_use]
    pub fn needed(&self, s: &ArmState, i: usize, down: Vec3) -> f32 {
        let (_, frames) = self.frames(s);
        let Some((link, frame)) = self.links.get(i).zip(frames.get(i)) else {
            return 0.0;
        };
        let pivot = frame.point(link.pivot);
        let axis = frame.rotation * Vec3::X;
        let tip = frames
            .last()
            .zip(self.links.last())
            .map(|(f, l)| (f.point(l.tip), s.payload));
        let outer = self.links[i..]
            .iter()
            .zip(&frames[i..])
            .map(|(l, f)| (f.point(l.cg), l.mass));
        let soil = frames
            .last()
            .zip(self.links.last())
            .map(|(f, l)| (f.point(l.cg), self.lifted(s)));
        -outer
            .chain(tip)
            .chain(soil)
            .map(|(p, m)| (p - pivot).cross(down * (m * GRAVITY)).dot(axis))
            .sum::<f32>()
    }

    /// Charge maximale (kg) que les vérins soulèvent dans cette position.
    #[must_use]
    pub fn lift_limit(&self, s: &ArmState) -> f32 {
        let bare = ArmState {
            payload: 0.0,
            soil: 0.0,
            ..*s
        };
        let unit = ArmState {
            payload: 1.0,
            ..bare
        };
        (0..self.links.len())
            .map(|i| {
                let own = self.needed(&bare, i, Vec3::NEG_Y);
                let each = self.needed(&unit, i, Vec3::NEG_Y) - own;
                if each <= 1e-3 {
                    f32::MAX
                } else {
                    (self.links[i].torque() - own) / each
                }
            })
            .fold(f32::MAX, f32::min)
            .max(0.0)
    }

    /// Avance le bras. `orders` : tourelle puis segments (−1 à 1). `soil` : ce que le sol
    /// oppose à l'outil.
    #[must_use]
    pub fn step(
        &self,
        s: &ArmState,
        orders: &[f32; MAX_LINKS + 1],
        down: Vec3,
        soil: Resistance,
        dt: f32,
    ) -> ArmState {
        let mut n = *s;
        if let Some((_, rate)) = self.turret {
            n.slew = crate::physics::wrap_angle(s.slew + orders[0].clamp(-1.0, 1.0) * rate * dt);
        }
        for (i, link) in self.links.iter().enumerate().take(MAX_LINKS) {
            let order = orders[i + 1].clamp(-1.0, 1.0);
            if order == 0.0 {
                continue;
            }
            let mut needed = self.needed(&n, i, down) * order.signum();
            if soil != Resistance::default() {
                let (_, frames) = self.frames(&n);
                let (frame, tip) = (frames[i], self.tip(&n).unwrap_or_default());
                // Chemin du bout pour un radian de vérin.
                let sweep = (frame.rotation * Vec3::X * order.signum())
                    .cross(tip - frame.point(link.pivot));
                let sinks = sweep.dot(down);
                let flat = sweep - down * sinks;
                let bites = flat.dot(self.bite(&n)) > 0.0;
                let cut = if bites { soil.cut } else { 0.3 * soil.cut };
                needed += soil.sink * sinks.max(0.0) + cut * flat.length();
            }
            // Il ralentit à l'approche de sa limite, puis cale.
            let spare = (1.0 - needed / link.torque().max(1.0)).clamp(0.0, 1.0);
            let rate = link.rate() * order * (spare * 5.0).min(1.0);
            n.links[i] = (n.links[i] + rate * dt).clamp(link.range[0], link.range[1]);
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm() -> Arm {
        let link = |z0: f32, z1: f32, mass: f32| Link {
            pivot: Vec3::new(0.0, 1.0, z0),
            tip: Vec3::new(0.0, 1.0, z1),
            cg: Vec3::new(0.0, 1.0, 0.5 * (z0 + z1)),
            mass,
            range: [-1.2, 1.2],
            area: 0.012,
            lever: 0.7,
            pressure: 3.0e7,
            flow: 0.004,
        };
        Arm {
            turret: Some((Vec3::ZERO, 1.0)),
            cab: (3000.0, Vec3::new(0.0, 1.0, 1.0)),
            links: vec![link(-0.5, -5.5, 1500.0), link(-5.5, -8.0, 700.0)],
            digger: None,
        }
    }

    #[test]
    fn a_cylinder_lifts_what_its_force_allows() {
        let arm = arm();
        let s = ArmState::default();
        // Bras tendu : p·A·levier = Σ m·g·distance.
        let torque = 3.0e7 * 0.012 * 0.7;
        let own = GRAVITY * (1500.0 * 2.5 + 700.0 * 6.25);
        let law = (torque - own) / (GRAVITY * 7.5);
        let limit = arm.lift_limit(&s);
        assert!((limit / law - 1.0).abs() < 0.01, "{limit} contre {law}");
        let up = [0.0, 1.0, 0.0, 0.0, 0.0];
        let raise = |payload: f32| {
            let mut s = ArmState { payload, ..s };
            for _ in 0..20 {
                s = arm.step(&s, &up, Vec3::NEG_Y, Resistance::default(), 0.05);
            }
            s.links[0]
        };
        assert!(raise(0.8 * law) > 0.1, "{}", raise(0.8 * law));
        assert!(raise(1.05 * law).abs() < 1e-6);
        // À vide, la vitesse vient du débit : Q / (A × levier).
        let free = 0.004 / (0.012 * 0.7);
        assert!((raise(0.0) / free - 1.0).abs() < 0.02, "{}", raise(0.0));
    }

    #[test]
    fn the_turret_carries_the_arm_around() {
        let arm = arm();
        let s = ArmState {
            slew: std::f32::consts::FRAC_PI_2,
            ..ArmState::default()
        };
        // Un quart de tour à gauche : le bout pointe vers −X.
        let tip = arm.tip(&s).unwrap_or_default();
        assert!(tip.distance(Vec3::new(-8.0, 1.0, 0.0)) < 1e-4, "{tip}");
        let bent = ArmState {
            links: [0.5, 0.0, 0.0, 0.0],
            ..ArmState::default()
        };
        assert!(arm.tip(&bent).unwrap_or_default().y > 1.0 + 7.4 * 0.5f32.sin());
    }
}
