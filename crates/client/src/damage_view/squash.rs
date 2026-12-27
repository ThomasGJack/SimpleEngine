//! Pneu mesuré à l'écran (phase 207) : flanc qui s'écrase sous la charge, sculpture usée, méplat,
//! hernie, pneu à plat, jante nue.
//!
//! Le pneu est tenu par des os rangés en rayons autour de la jante, que la carte graphique déplace
//! comme ceux d'un personnage : la géométrie n'est envoyée qu'une fois.

use std::f32::consts::{PI, TAU};

use glam::{Mat3, Mat4, Quat, Vec3};
use se_anim::NodeData;
use se_render::{ModelData, Skeleton, SkinData, SkinVertex, Vertex3d};
use se_vehicle::real::WheelReading;
use se_vehicle::real::rubber::Rubber;
use se_vehicle::real::tyre::{flatness, hot_pressure, vertical_stiffness};
use se_vehicle::{RealCarParams, VehicleState};

use super::pieces::Wheel;

/// Rayons de gomme, et os en tout : la jante ne bouge pas.
const SPOKES: usize = 48;
pub(super) const BONES: usize = SPOKES + 1;
/// Rayon de la jante, en part de celui de la roue, quand le modèle ne le montre pas : 205/55 R16,
/// crochets compris.
pub(super) const RIM: f32 = 0.68;
/// Angle du méplat et de la hernie sur la roue (rad) : le calcul ne dit pas où ils sont.
const FLAT_AT: f32 = 2.2;
const BULGE_AT: f32 = 0.9;
/// Moitié de l'arc d'une hernie (rad), et ce qu'elle ajoute à la largeur du flanc.
const BULGE_ARC: f32 = 0.28;
const BULGE_WIDE: f32 = 0.35;
/// Hauteur (m) d'une hernie prête à éclater, comme dans [`Rubber::shake`].
const BULGE_HIGH: f32 = 0.012;

/// Forme d'un pneu à un instant donné (m).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(super) struct Shape {
    /// Descente du moyeu sous la charge.
    pub(super) squash: f32,
    /// Gomme perdue : côté caisse, puis côté extérieur ; creux du méplat.
    lost: [f32; 2],
    flat: f32,
    /// Hernie, de 0 à 1.
    bulge: f32,
    /// Plus rien que la jante.
    bare: bool,
}

impl Shape {
    /// Forme de la roue `i`. Sans mesure (voiture d'un autre joueur), elle porte son quart du poids.
    pub(super) fn of(
        p: &RealCarParams,
        state: Option<&VehicleState>,
        reading: Option<&WheelReading>,
        (i, rim): (usize, f32),
    ) -> Self {
        let load = reading.map_or(0.25 * p.mass * se_vehicle::GRAVITY, |r| r.load);
        let Some(s) = state else {
            let squash = load / vertical_stiffness(p.tyre_pressure);
            return Self {
                squash,
                ..Self::default()
            };
        };
        let (car, r): (_, &Rubber) = (&s.car, &s.car.rubber);
        if r.on_rim(i) {
            return Self {
                squash: (1.0 - rim) * p.wheel_radius,
                bare: true,
                ..Self::default()
            };
        }
        let empty = car.is_burst(i);
        let air = if empty { 0.0 } else { car.tyre_air[i] };
        let pressure = hot_pressure(p.tyre_pressure, air, r.air[i]);
        let flat = if empty {
            1.0
        } else {
            flatness(p, air, r.air[i], load)
        };
        let most = 0.8 * (1.0 - rim) * p.wheel_radius;
        let [inner, _, outer] = r.lost_mm(i).map(|mm| mm.min(9.0) * 1e-3);
        Self {
            squash: (load / vertical_stiffness(pressure))
                .min(most)
                .max(flat * most),
            lost: [inner, outer],
            flat: r.flat_mm(i).min(9.0) * 1e-3,
            bulge: f32::from(r.bulge[i]) / 255.0,
            bare: false,
        }
    }

    /// Va de `part` vers `to` : les charges changent à chaque pas du jeu, l'image plus souvent.
    pub(super) fn follow(&mut self, to: Self, part: f32) {
        let squash = self.squash + (to.squash - self.squash) * part;
        *self = Self { squash, ..to };
    }

    /// Hauteur (m) dont ce pneu, tourné de `turn` radians, soulève ou laisse tomber son moyeu.
    pub(super) fn lift(&self, turn: f32) -> f32 {
        let near = |at: f32| {
            let gap = (at + turn + TAU).rem_euclid(TAU) - PI;
            (-(gap / BULGE_ARC).powi(2)).exp()
        };
        BULGE_HIGH * self.bulge * near(BULGE_AT) - self.flat * near(FLAT_AT)
    }

    /// Ajoute à `out` les os du pneu `wheel`, dont la jante fait `rim` du rayon, tourné de `turn`
    /// radians. `side` : côté extérieur (−1 à gauche, 1 à droite).
    pub(super) fn bones(
        &self,
        (wheel, rim): (&Wheel, f32),
        turn: f32,
        side: f32,
        out: &mut Vec<Mat4>,
    ) {
        out.push(Mat4::IDENTITY);
        let (full, rim) = (wheel.radius, rim * wheel.radius);
        let tall = full - rim;
        let road = full - self.squash;
        let worn = 0.5 * (self.lost[0] + self.lost[1]);
        // La gomme écrasée part sur les côtés.
        for k in 0..SPOKES {
            let at = k as f32 / SPOKES as f32 * TAU;
            let gap = |from: f32| (at - from + PI).rem_euclid(TAU) - PI;
            let mut radius = full - worn;
            let down = gap(PI - turn).cos();
            if down > 0.2 {
                // L'épaule s'arrondit de part et d'autre de l'empreinte.
                radius = smooth_min(radius, road / down, 0.8 * self.squash);
            }
            let pressed = (full - worn - radius).max(0.0);
            let spot = gap(FLAT_AT).cos();
            if self.flat > 0.0 && spot > 0.2 {
                radius = radius.min((full - worn - self.flat) / spot);
            }
            if self.bare {
                radius = rim + 0.05 * tall;
            }
            let hernia = self.bulge * (1.0 - (gap(BULGE_AT) / BULGE_ARC).powi(2)).max(0.0);
            radius += BULGE_HIGH * hernia * f32::from(pressed < 1e-4);
            let tall_part = ((radius - rim) / tall).max(0.03);
            let wide = 1.0 + 0.6 * pressed / tall + BULGE_WIDE * hernia;
            // Une bande plus usée que l'autre : la bande de roulement penche. Un pneu large de
            // 0,65 rayon.
            let tilt = side * (self.lost[0] - self.lost[1]) / (0.65 * full);
            let u = Vec3::new(0.0, at.cos(), at.sin());
            let squeeze = tall_part - 1.0;
            let mut turn3 = Mat3::IDENTITY;
            for (axis, column) in [Vec3::X, Vec3::Y, Vec3::Z].into_iter().enumerate() {
                let c = column + u * (squeeze * u.dot(column) + tilt * column.x);
                *turn3.col_mut(axis) =
                    Vec3::new(c.x * if axis == 0 { wide } else { 1.0 }, c.y, c.z);
            }
            let shift = -u * (squeeze * rim);
            out.push(
                Mat4::from_translation(wheel.center)
                    * (Mat4::from_translation(shift) * Mat4::from_mat3(turn3))
                    * Mat4::from_translation(-wheel.center),
            );
        }
    }
}

/// Le plus petit des deux, avec un raccord arrondi quand ils diffèrent de moins de `round`.
fn smooth_min(a: f32, b: f32, round: f32) -> f32 {
    let close = (1.0 - (a - b).abs() / round.max(1e-6)).max(0.0);
    a.min(b) - 0.25 * round * close * close
}

/// Attache la gomme de la roue `wheel` à ses os, et rend le rayon de sa jante, en part de celui de
/// la roue. `None` s'il n'y a pas de gomme.
pub(super) fn soften(data: &mut ModelData, wheel: &Wheel) -> Option<f32> {
    let reach = |v: &Vertex3d| {
        let p = Vec3::from(v.position) - wheel.center;
        p.y.hypot(p.z) / wheel.radius
    };
    // La gomme est la matière qui touche le sol ; sa partie la plus basse est assise sur la jante.
    let (rubber, _) = (data.meshes.iter())
        .flat_map(|m| m.vertices.iter().map(move |v| (m.material, reach(v))))
        .max_by(|a, b| a.1.total_cmp(&b.1))?;
    let seat = (data.meshes.iter())
        .filter(|m| m.material == rubber)
        .flat_map(|m| m.vertices.iter().map(reach))
        .fold(1.0, f32::min);
    // Roue d'une seule matière, ou jante cachée dans le pneu : la jante ordinaire.
    let rim = if (0.55..0.92).contains(&seat) {
        seat
    } else {
        RIM
    };
    let mut any = false;
    for mesh in &mut data.meshes {
        let soft = mesh.material == rubber;
        mesh.skin = mesh
            .vertices
            .iter()
            .map(|v| {
                if !soft || reach(v) < rim {
                    return SkinVertex {
                        joints: [0; 4],
                        weights: [1.0, 0.0, 0.0, 0.0],
                    };
                }
                any = true;
                let p = Vec3::from(v.position) - wheel.center;
                let at = p.z.atan2(p.y).rem_euclid(TAU) / TAU * SPOKES as f32;
                let (first, part) = (at.floor() as usize % SPOKES, at.fract());
                // Le talon, serré par la jante, ne bouge pas ; le flanc se libère au-dessus.
                let free = (3.0 * (reach(v) - rim) / (1.0 - rim)).min(1.0);
                let bone = |k: usize| (k % SPOKES) as u32 + 1;
                SkinVertex {
                    joints: [bone(first), bone(first + 1), 0, 0],
                    weights: [free * (1.0 - part), free * part, 1.0 - free, 0.0],
                }
            })
            .collect();
    }
    let hub = NodeData {
        name: "moyeu".to_owned(),
        parent: None,
        translation: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    data.skeleton = Skeleton {
        nodes: vec![hub],
        skins: vec![SkinData {
            joints: vec![0; BONES],
            inverse_bind: vec![Mat4::IDENTITY; BONES],
        }],
        ..Skeleton::default()
    };
    any.then_some(rim)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHEEL: Wheel = Wheel {
        center: Vec3::new(0.8, 0.3, -1.3),
        radius: 0.32,
    };

    fn moved(shape: &Shape, turn: f32, at: f32, radius: f32, x: f32) -> Vec3 {
        let mut bones = Vec::new();
        shape.bones((&WHEEL, RIM), turn, 1.0, &mut bones);
        assert_eq!(bones.len(), BONES);
        let k = (at.rem_euclid(TAU) / TAU * SPOKES as f32).round() as usize % SPOKES;
        let p = WHEEL.center + Vec3::new(x, radius * at.cos(), radius * at.sin());
        bones[k + 1].transform_point3(p) - WHEEL.center
    }

    #[test]
    fn the_loaded_tyre_is_flat_on_the_road_and_round_elsewhere() {
        let shape = Shape {
            squash: 0.02,
            ..Shape::default()
        };
        for k in 0..12 {
            // Quel que soit le tour de la roue, c'est le bas qui s'écrase.
            let turn = k as f32 / 12.0 * TAU;
            let low = moved(&shape, turn, PI - turn, 0.32, 0.1);
            assert!((low.length() - Vec3::new(0.106, 0.3, 0.0).length()).abs() < 0.004);
            assert!(low.x > 0.1, "le flanc sort");
            let top = moved(&shape, turn, -turn, 0.32, 0.1);
            assert!((top.y.hypot(top.z) - 0.32).abs() < 1e-5 && (top.x - 0.1).abs() < 1e-6);
            let bead = moved(&shape, turn, PI - turn, RIM * 0.32, 0.0);
            assert!((bead.y.hypot(bead.z) - RIM * 0.32).abs() < 1e-5);
        }
    }

    #[test]
    fn wear_flat_spot_and_bare_rim_show() {
        let worn = Shape {
            lost: [0.006, 0.002],
            ..Shape::default()
        };
        let edge = |x: f32| {
            let p = moved(&worn, 0.0, 0.0, 0.32, x);
            0.32 - p.y.hypot(p.z)
        };
        assert!(
            edge(-0.1) > edge(0.1) + 0.002,
            "la bande côté caisse est plus creuse"
        );
        assert!((edge(0.0) - 0.004).abs() < 1e-5);
        let spot = Shape {
            flat: 0.003,
            ..Shape::default()
        };
        assert!(moved(&spot, 0.0, FLAT_AT, 0.32, 0.0).length() < 0.3185);
        let bare = Shape {
            bare: true,
            ..Shape::default()
        };
        assert!(moved(&bare, 0.0, 1.0, 0.32, 0.0).length() < 0.225);
    }
}
