//! Rotation complète et taille des objets 3D en ligne : une caisse qui bascule, une hélice, une
//! porte qui grandit. Les instantanés ne portent que la position et le lacet, assez pour un
//! joueur ; ce qui penche ou change de taille voyage ici, seulement pendant que cela change.
//!
//! À l'arrêt, la pose exacte part une fois par le canal fiable (composant `Transform3d`).

use std::collections::VecDeque;

use glam::{EulerRot, Quat, Vec3};
use se_ecs::Transform3d;

use crate::bitpack::{BitReader, BitWriter, read_quat, write_quat};
use crate::error::NetError;

/// Sorte de trame réservée à ce module (voir [`crate::NetServer::send_frame`]).
pub const TILT_FRAME: u8 = 1;
/// Bits par composante du quaternion : environ 0,1 degré.
const QUAT_BITS: u32 = 10;
/// Échantillons gardés par objet : plus d'une seconde.
const MAX_SAMPLES: usize = 32;
/// Après ce silence (ticks), la pose exacte reçue par le canal fiable reprend la main.
const HOLD_TICKS: f64 = 20.0;
/// Ticks pendant lesquels une rotation continue sur sa lancée quand la trame suivante tarde, comme
/// les positions (250 ms).
const EXTEND_TICKS: f64 = 5.0;
/// Objets d'une trame : elle tient dans un paquet.
pub const MAX_PER_FRAME: usize = 100;

/// Orientation et taille d'un objet à un tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tilt {
    /// Rotation complète.
    pub rotation: Quat,
    /// Taille.
    pub scale: Vec3,
}

impl Tilt {
    /// Celle d'un `Transform3d`.
    #[must_use]
    pub fn of(t: &Transform3d) -> Self {
        Self {
            rotation: t.quat(),
            scale: t.scale,
        }
    }

    /// Écrit la rotation et la taille dans `t`.
    pub fn apply(&self, t: &mut Transform3d) {
        let (y, x, z) = self.rotation.to_euler(EulerRot::YXZ);
        t.rotation = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
        t.scale = self.scale;
    }

    fn between(&self, next: &Self, t: f32) -> Self {
        Self {
            rotation: self.rotation.slerp(next.rotation, t),
            scale: self.scale.lerp(next.scale, t),
        }
    }
}

/// Écrit une trame : tick du serveur, puis chaque objet.
#[must_use]
pub fn encode(tick: u32, objects: &[(u32, Tilt)]) -> Vec<u8> {
    let mut w = BitWriter::new();
    w.bits(tick, 32);
    w.gamma(objects.len() as u32 + 1);
    for (id, tilt) in objects {
        w.gamma(id.saturating_add(1));
        write_quat(&mut w, tilt.rotation, QUAT_BITS);
        let resized = tilt.scale != Vec3::ONE;
        w.bool(resized);
        if resized {
            for v in tilt.scale.to_array() {
                w.f32(v);
            }
        }
    }
    w.finish()
}

/// Lit une trame.
///
/// # Errors
/// Trame tronquée.
pub fn decode(bytes: &[u8]) -> Result<(u32, Vec<(u32, Tilt)>), NetError> {
    let mut r = BitReader::new(bytes, 0, "orientations");
    let tick = r.bits(32)?;
    let count = r.gamma()?.saturating_sub(1) as usize;
    let mut out = Vec::with_capacity(count.min(MAX_PER_FRAME));
    for _ in 0..count.min(MAX_PER_FRAME) {
        let id = r.gamma()?.saturating_sub(1);
        let rotation = read_quat(&mut r, QUAT_BITS)?;
        let scale = if r.bool()? {
            Vec3::new(r.f32()?, r.f32()?, r.f32()?)
        } else {
            Vec3::ONE
        };
        if scale.is_finite() {
            out.push((id, Tilt { rotation, scale }));
        }
    }
    Ok((tick, out))
}

/// Orientations récentes d'un objet, chez le client.
#[derive(Debug, Clone, Default)]
pub struct TiltBuffer {
    samples: VecDeque<(f64, Tilt)>,
}

impl TiltBuffer {
    /// Range l'orientation du tick `tick`. `before` : pose affichée jusque-là, d'où part le
    /// mouvement.
    pub fn push(&mut self, tick: f64, tilt: Tilt, before: Option<Tilt>) {
        match self.samples.back() {
            Some((last, _)) if *last >= tick => return, // doublée par une trame plus récente
            Some(_) => {}
            None => {
                if let Some(before) = before {
                    self.samples.push_back((tick - 1.0, before));
                }
            }
        }
        self.samples.push_back((tick, tilt));
        while self.samples.len() > MAX_SAMPLES {
            self.samples.pop_front();
        }
    }

    /// Orientation au tick affiché `tick`.
    #[must_use]
    pub fn sample(&self, tick: f64) -> Option<Tilt> {
        let after = self.samples.partition_point(|(t, _)| *t <= tick);
        let next = self.samples.get(after);
        let previous = after.checked_sub(1).and_then(|i| self.samples.get(i));
        match (previous, next) {
            (Some((a, from)), Some((b, to))) => {
                Some(from.between(to, ((tick - a) / (b - a)) as f32))
            }
            (Some((b, to)), None) => {
                // Le serveur répète l'orientation d'un objet qui s'arrête : deux échantillons
                // différents veulent dire qu'il tournait encore.
                let before = after.checked_sub(2).and_then(|i| self.samples.get(i));
                let Some((a, from)) = before.filter(|(_, from)| from != to) else {
                    return Some(*to);
                };
                let late = (tick - b).min(EXTEND_TICKS);
                Some(Tilt {
                    rotation: from
                        .rotation
                        .slerp(to.rotation, (1.0 + late / (b - a)) as f32),
                    scale: to.scale,
                })
            }
            (None, Some((_, only))) => Some(*only),
            (None, None) => None,
        }
    }

    /// `true` quand l'objet n'a plus rien reçu depuis assez longtemps pour être au repos.
    #[must_use]
    pub fn is_over(&self, tick: f64) -> bool {
        self.samples
            .back()
            .is_none_or(|(last, _)| tick > last + HOLD_TICKS)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_frame_is_read_back() {
        let tilted = Tilt {
            rotation: Quat::from_euler(EulerRot::YXZ, 1.0, 1.5, -2.0),
            scale: Vec3::new(1.0, 2.5, 1.0),
        };
        let plain = Tilt {
            rotation: Quat::from_rotation_z(0.4),
            scale: Vec3::ONE,
        };
        let bytes = encode(77, &[(3, tilted), (4000, plain)]);
        assert!(bytes.len() < 40, "{}", bytes.len());
        let (tick, read) = decode(&bytes).unwrap();
        assert_eq!((tick, read.len(), read[1].0), (77, 2, 4000));
        assert!(read[0].1.rotation.angle_between(tilted.rotation) < 0.005);
        assert_eq!(read[0].1.scale, tilted.scale);
        for end in 0..bytes.len() {
            let _ = decode(&bytes[..end]); // jamais de panique
        }
    }

    /// Une trame en retard ne fige pas l'objet, et un objet arrêté ne continue pas.
    #[test]
    fn a_late_frame_does_not_freeze_the_turn() {
        let at = |degrees: f32| Tilt {
            rotation: Quat::from_rotation_x(degrees.to_radians()),
            scale: Vec3::ONE,
        };
        let shown = |buffer: &TiltBuffer, tick: f64| {
            let turned = buffer.sample(tick).unwrap().rotation;
            at(0.0).rotation.angle_between(turned).to_degrees()
        };
        let mut buffer = TiltBuffer::default();
        buffer.push(10.0, at(9.0), Some(at(0.0)));
        buffer.push(11.0, at(18.0), None);
        assert!((shown(&buffer, 11.5) - 22.5).abs() < 0.05);
        assert!((shown(&buffer, 60.0) - 63.0).abs() < 0.1, "bornée");
        buffer.push(12.0, at(18.0), None);
        assert!((shown(&buffer, 14.0) - 18.0).abs() < 0.05);
    }

    #[test]
    fn a_turn_through_the_vertical_is_smooth() {
        let mut buffer = TiltBuffer::default();
        let at = |degrees: f32| Tilt {
            rotation: Quat::from_rotation_x(degrees.to_radians()),
            scale: Vec3::ONE,
        };
        buffer.push(10.0, at(80.0), Some(at(70.0)));
        buffer.push(11.0, at(100.0), None);
        buffer.push(10.5, at(0.0), None); // en retard : ignorée
        let mut t = Transform3d::IDENTITY;
        buffer.sample(10.5).unwrap().apply(&mut t);
        assert!(t.quat().angle_between(at(90.0).rotation) < 0.01, "{t:?}");
        assert!(
            buffer
                .sample(9.0)
                .unwrap()
                .rotation
                .angle_between(at(70.0).rotation)
                < 0.01
        );
        assert!(!buffer.is_over(12.0) && buffer.is_over(40.0));
    }
}
