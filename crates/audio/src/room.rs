//! Réverbération d'une pièce (phase 129), calculée depuis sa forme et l'absorption de ses
//! parois.
//!
//! Des rayons partent de l'auditeur et rebondissent en tous sens. Ils donnent le volume, le
//! libre parcours moyen (4 V / S dans une pièce fermée) et l'absorption moyenne rencontrée ; la
//! durée suit alors la formule d'Eyring, qui rejoint celle de Sabine quand les parois absorbent
//! peu. Un rayon qui sort par une ouverture ne revient pas : l'ouverture absorbe tout.

use std::f32::consts::{PI, TAU};

use glam::Vec3;
use serde::Serialize;

use crate::acoustics::{Acoustics, ReverbParams};
use crate::bands::{BANDS, Bands, SPEED_IN_AIR, air_loss};

/// Rayons lancés, et rebonds suivis par rayon.
const RAYS: u32 = 128;
const BOUNCES: u32 = 12;
/// Un rayon qui ne touche rien sur cette distance est dehors (m).
const RANGE: f32 = 80.0;
/// ln(10⁶) : 60 dB en énergie.
const LN_MILLION: f32 = 13.815_511;
/// Durées gardées (s).
const SHORTEST: f32 = 0.05;
const LONGEST: f32 = 20.0;
/// Retard moyen des filtres de l'ancienne réverbération (s) : convertit les préréglages.
const PRESET_LOOP: f32 = 0.03;

/// Réverbération d'une pièce, par bande d'octave.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct RoomSound {
    /// Durée pour perdre 60 dB (s), de 63 Hz à 8 kHz.
    pub t60: Bands,
    /// Niveau du son réverbéré par rapport au son direct à 1 m (amplitude, vers 1 kHz).
    pub level: f32,
    /// Volume (m³) ; nul si la réverbération vient d'un préréglage ou s'il n'y a pas de murs.
    pub volume: f32,
    /// Surface des parois (m²).
    pub surface: f32,
    /// Libre parcours moyen (m) : distance entre deux rebonds.
    pub mean_free_path: f32,
    /// Absorption moyenne des parois et des ouvertures, par bande.
    pub absorption: Bands,
    /// Part du son qui s'échappe au premier trajet (1 = plein air).
    pub openness: f32,
}

impl Default for RoomSound {
    fn default() -> Self {
        Self::outdoors()
    }
}

impl RoomSound {
    /// Plein air : aucun écho.
    #[must_use]
    pub fn outdoors() -> Self {
        Self {
            t60: [SHORTEST; BANDS],
            level: 0.0,
            volume: 0.0,
            surface: 0.0,
            mean_free_path: 0.0,
            absorption: [1.0; BANDS],
            openness: 1.0,
        }
    }

    /// Réverbération d'un préréglage : même durée et même brillance qu'avant la phase 129.
    #[must_use]
    pub fn from_params(p: &ReverbParams) -> Self {
        let feedback = p.feedback.clamp(0.0, 0.98);
        let mid = if feedback <= 0.0 {
            SHORTEST
        } else {
            -3.0 * PRESET_LOOP / feedback.log10()
        };
        // L'amortissement raccourcit les aigus.
        let cut = 0.7 * p.damping.clamp(0.0, 1.0);
        let share = [0.0, 0.0, 0.0, 0.1, 0.35, 0.65, 1.0, 1.15];
        Self {
            t60: share.map(|s| (mid * (1.0 - cut * s)).clamp(SHORTEST, LONGEST)),
            level: if p.mix > 0.0 { 1.0 } else { 0.0 },
            openness: 0.0,
            ..Self::outdoors()
        }
    }

    /// Résumé dans les termes des préréglages.
    #[must_use]
    pub fn to_params(&self) -> ReverbParams {
        let mid = self.t60[3].max(SHORTEST);
        ReverbParams {
            feedback: 10_f32.powf(-3.0 * PRESET_LOOP / mid),
            damping: ((1.0 - self.t60[6] / mid) / 0.7).clamp(0.0, 1.0),
            mix: self.level.clamp(0.0, 1.0),
        }
    }

    /// Durée de la formule de Sabine pour une pièce fermée : 0,161 V / A, air compris.
    #[must_use]
    pub fn sabine(volume: f32, surface: f32, absorption: &Bands) -> Bands {
        let air = air_loss();
        std::array::from_fn(|b| {
            let area = surface * absorption[b] + 4.0 * air[b] / DB_PER_NEPER * volume;
            4.0 * LN_MILLION / SPEED_IN_AIR * volume / area.max(1e-6)
        })
    }

    /// Mesure la pièce autour de `ear`.
    #[must_use]
    pub fn measure(acoustics: &Acoustics, ear: Vec3) -> Self {
        if acoustics.obstacles().is_empty() {
            return Self::outdoors();
        }
        let mut cubes = 0.0_f64;
        let mut escaped = 0.0_f32;
        let (mut length, mut legs) = (0.0_f64, 0.0_f64);
        let mut absorbed = [0.0_f64; BANDS];
        let mut events = 0.0_f64;
        for ray in 0..RAYS {
            let mut from = ear;
            let mut dir = sphere(ray);
            for bounce in 0..=BOUNCES {
                let Some(hit) = first_hit(acoustics, from, dir, RANGE) else {
                    if bounce == 0 {
                        escaped += 1.0;
                    }
                    events += 1.0;
                    for sum in &mut absorbed {
                        *sum += 1.0;
                    }
                    break;
                };
                if bounce == 0 {
                    cubes += f64::from(hit.distance).powi(3);
                } else {
                    // Le premier trajet part de l'auditeur : il n'est pas un trajet type.
                    length += f64::from(hit.distance);
                    legs += 1.0;
                }
                events += 1.0;
                for (sum, a) in absorbed
                    .iter_mut()
                    .zip(acoustics.obstacles()[hit.index].surface.absorption)
                {
                    *sum += f64::from(a);
                }
                from = hit.point + hit.normal * 1e-3;
                dir = scatter(hit.normal, ray, bounce);
            }
        }
        #[allow(clippy::cast_precision_loss)]
        let openness = escaped / RAYS as f32;
        if legs < 1.0 {
            return Self::outdoors();
        }
        #[allow(clippy::cast_possible_truncation)]
        let mean_free_path = (length / legs) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let volume = (cubes / f64::from(RAYS) * 4.0 / 3.0 * f64::from(PI)) as f32
            / (1.0 - openness).max(0.05);
        let surface = 4.0 * volume / mean_free_path.max(0.01);
        #[allow(clippy::cast_possible_truncation)]
        let absorption: Bands = absorbed.map(|a| (a / events) as f32);
        let air = air_loss();
        let t60: Bands = std::array::from_fn(|b| {
            let per_bounce =
                -(1.0 - absorption[b].min(0.995)).ln() + air[b] / DB_PER_NEPER * mean_free_path;
            (LN_MILLION * mean_free_path / SPEED_IN_AIR / per_bounce).clamp(SHORTEST, LONGEST)
        });
        // Champ réverbéré : 4 W / (c A) contre W / (4 π c) à 1 m. Dehors, ce que les murs
        // proches renvoient ne remplit pas l'espace.
        let area = (surface * absorption[4]).max(0.1);
        let level = (1.0 - openness) * (16.0 * PI / area).sqrt();
        Self {
            t60,
            level: level.min(3.0),
            volume,
            surface,
            mean_free_path,
            absorption,
            openness,
        }
    }
}

/// Décibels par néper, en énergie.
const DB_PER_NEPER: f32 = 4.342_945;

/// Paroi rencontrée par un rayon.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hit {
    pub index: usize,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
}

/// Première paroi dans la direction `dir`. Une boîte qui contient le départ ne compte pas.
pub(crate) fn first_hit(acoustics: &Acoustics, from: Vec3, dir: Vec3, range: f32) -> Option<Hit> {
    let to = from + dir * range;
    let mut best: Option<(f32, usize, Vec3)> = None;
    acoustics.tree().along(from, to, |i| {
        if let Some(span) = acoustics.obstacles()[i].block.span(from, to)
            && span.normal != Vec3::ZERO
            && best.is_none_or(|(t, ..)| span.enter < t)
        {
            best = Some((span.enter, i, span.normal));
        }
        true
    });
    best.map(|(t, index, normal)| Hit {
        index,
        distance: t * range,
        point: from + dir * (t * range),
        normal,
    })
}

/// Directions régulières sur la sphère (spirale de Fibonacci).
#[allow(clippy::cast_precision_loss)]
fn sphere(i: u32) -> Vec3 {
    let y = 1.0 - (2.0 * i as f32 + 1.0) / RAYS as f32;
    let r = (1.0 - y * y).sqrt();
    let (sin, cos) = (i as f32 * 2.399_963_1).sin_cos();
    Vec3::new(r * cos, y, r * sin)
}

/// Rebond diffus (loi de Lambert), par une suite à faible discrépance : même résultat partout.
#[allow(clippy::cast_precision_loss)]
fn scatter(normal: Vec3, ray: u32, bounce: u32) -> Vec3 {
    // Suite R2 de Roberts d'un rayon à l'autre, décalée au hasard (mais toujours pareil) à
    // chaque rebond : sinon les rebonds d'un même rayon se suivraient au lieu de se mélanger.
    let shift = (bounce + 1).wrapping_mul(0x9E37_79B9);
    let shift = (shift ^ (shift >> 15)).wrapping_mul(0x85EB_CA6B);
    let u = ray.wrapping_mul(3_242_174_889).wrapping_add(shift);
    let v = ray
        .wrapping_mul(2_447_445_414)
        .wrapping_add(shift.rotate_left(16) ^ 0x5BD1_E995);
    let (u, v) = (u as f32 / 4_294_967_296.0, v as f32 / 4_294_967_296.0);
    let r = u.sqrt();
    let (sin, cos) = (v * TAU).sin_cos();
    let (t, b) = normal.any_orthonormal_pair();
    t * (r * cos) + b * (r * sin) + normal * (1.0 - u).max(1e-4).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acoustics::Obstacle;
    use crate::geometry::Block;
    use crate::surface::Surface;
    use glam::Quat;

    /// Pièce fermée de `size` m, murs de 0,2 m.
    pub(crate) fn closed_room(size: Vec3, surface: Surface) -> Vec<Obstacle> {
        let mut walls = Vec::new();
        for axis in 0..3 {
            for sign in [-1.0, 1.0] {
                let mut center = Vec3::ZERO;
                center[axis] = sign * (size[axis] / 2.0 + 0.1);
                let mut full = size + Vec3::splat(0.4);
                full[axis] = 0.2;
                walls.push(Obstacle::new(
                    Block::new(center, full, Quat::IDENTITY),
                    surface,
                ));
            }
        }
        walls
    }

    #[test]
    fn a_simple_room_follows_sabine() {
        for (size, material) in [
            (Vec3::new(8.0, 3.0, 6.0), "brick"),
            (Vec3::new(5.0, 2.5, 4.0), "wood"),
            (Vec3::new(20.0, 8.0, 14.0), "concrete"),
        ] {
            let surface = Surface::named(material, 0.2).unwrap();
            let acoustics = Acoustics::new(Vec::new(), closed_room(size, surface), Vec::new());
            for ear in [Vec3::ZERO, size * 0.3, size * Vec3::new(-0.4, 0.1, 0.2)] {
                let room = RoomSound::measure(&acoustics, ear);
                let volume = size.x * size.y * size.z;
                let area = 2.0 * (size.x * size.y + size.y * size.z + size.x * size.z);
                assert!(
                    (room.volume / volume - 1.0).abs() < 0.1,
                    "{room:?} / {volume}"
                );
                assert!(
                    (room.surface / area - 1.0).abs() < 0.12,
                    "{room:?} / {area}"
                );
                let sabine = RoomSound::sabine(volume, area, &surface.absorption);
                for (b, want) in sabine.iter().enumerate() {
                    // Sabine surestime quand les parois absorbent beaucoup : comparé sous 0,12.
                    if surface.absorption[b] <= 0.12 {
                        let miss = room.t60[b] / want - 1.0;
                        assert!(miss.abs() < 0.1, "{material}, bande {b} : {miss}");
                    }
                }
            }
        }
    }

    #[test]
    fn open_space_barely_echoes_and_a_window_shortens_the_tail() {
        let surface = Surface::named("concrete", 0.2).unwrap();
        let mut walls = closed_room(Vec3::new(8.0, 3.0, 6.0), surface);
        let closed = RoomSound::measure(
            &Acoustics::new(Vec::new(), walls.clone(), Vec::new()),
            Vec3::ZERO,
        );
        walls.pop();
        let acoustics = Acoustics::new(Vec::new(), walls, Vec::new());
        let open = RoomSound::measure(&acoustics, Vec3::ZERO);
        assert!(open.t60[4] < closed.t60[4] * 0.4, "{open:?}");
        let far = RoomSound::measure(&acoustics, Vec3::new(0.0, 0.0, 12.0));
        assert!(far.level < 0.1, "{far:?}");
        assert_eq!(
            RoomSound::measure(&Acoustics::default(), Vec3::ZERO),
            RoomSound::outdoors()
        );
    }

    #[test]
    fn presets_keep_their_character() {
        for (name, p) in crate::REVERB_PRESETS {
            let back = RoomSound::from_params(&p).to_params();
            if p.mix > 0.05 {
                assert!((back.feedback - p.feedback).abs() < 0.05, "{name} {back:?}");
            }
        }
    }
}
