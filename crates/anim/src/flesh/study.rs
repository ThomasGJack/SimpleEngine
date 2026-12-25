//! Vues d'étude d'un corps : muscles colorés par leur tension, squelette, articulations colorées
//! par leur butée, carte de déformation de la chair.
//!
//! Tout est construit autour des membres relevés sur le modèle ([`BodySkin`]) : un personnage
//! importé montre des muscles et des os à sa taille. Les formes sont refaites à chaque image sur
//! le processeur ; une vue d'étude ne sert qu'à regarder de près un ou deux corps.
//!
//! La couleur d'un sommet est une place dans l'image [`palette_image`] : sa ligne donne la
//! matière ([`Ink`]), sa colonne la mesure.

use std::f32::consts::TAU;

use glam::{Mat3A, Mat4, Vec2, Vec3, Vec3A};

use super::field::FleshBody;
use super::muscles::{Anchor, MUSCLES, swelling};
use super::skin::{BodySkin, BoneSkin};
use crate::anatomy::BodyPart::{self, *};
use crate::joints::joint_limits;

/// Ce qu'une vue d'étude montre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shown {
    /// Muscles et tendons.
    pub muscles: bool,
    /// Squelette.
    pub bones: bool,
    /// Boules des articulations, du vert (libre) au rouge (en butée).
    pub joints: bool,
}

/// Sommet : place et normale dans le repère du personnage, place dans la palette.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StudyVertex {
    /// Place (m).
    pub position: Vec3,
    /// Normale.
    pub normal: Vec3,
    /// Couleur, voir [`palette_image`].
    pub ink: Vec2,
}

/// Maillage d'une vue. Les triangles ne changent pas d'une image à l'autre.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StudyMesh {
    /// Sommets.
    pub vertices: Vec<StudyVertex>,
    /// Trois indices par triangle.
    pub indices: Vec<u32>,
}

/// Matière d'un sommet : ligne de la palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ink {
    /// Du rouge sombre (relâché) à l'orange (tendu).
    Muscle,
    Tendon,
    Bone,
    /// Creux du crâne.
    Dark,
    /// Du vert (libre) au rouge (en butée).
    Joint,
    /// Du bleu (0) au rouge (35 mm).
    Strain,
}

/// Côtés de l'image de la palette (pixels).
pub const PALETTE: [u32; 2] = [64, 64];
/// Lignes de l'image données à chaque matière ; celles du muscle portent ses fibres.
const BANDS: [(Ink, u32, u32); 6] = [
    (Ink::Muscle, 0, 32),
    (Ink::Tendon, 32, 8),
    (Ink::Bone, 40, 6),
    (Ink::Dark, 46, 4),
    (Ink::Joint, 50, 7),
    (Ink::Strain, 57, 7),
];
/// Écrasement affiché en rouge plein (m), comme sur la vidéo de référence.
pub const STRAIN_MAX: f32 = 0.035;

/// Place de la matière `ink` dans la palette. `value` : mesure de 0 à 1 ; `fibre` : 0 à 1.
fn ink(ink: Ink, value: f32, fibre: f32) -> Vec2 {
    let (_, start, lines) = BANDS[ink as usize];
    let u = 0.5 + value.clamp(0.0, 1.0) * (PALETTE[0] - 1) as f32;
    let v = start as f32 + 0.5 + fibre.clamp(0.0, 1.0) * (lines - 1) as f32;
    Vec2::new(u / PALETTE[0] as f32, v / PALETTE[1] as f32)
}

/// Couleur d'une rampe de points (part, sRVB).
fn ramp(stops: &[(f32, [f32; 3])], t: f32) -> [f32; 3] {
    let k = stops
        .iter()
        .position(|s| s.0 >= t)
        .unwrap_or(stops.len() - 1);
    let (a, b) = (stops[k.saturating_sub(1)], stops[k]);
    let part = if b.0 > a.0 {
        (t - a.0) / (b.0 - a.0)
    } else {
        0.0
    };
    std::array::from_fn(|i| a.1[i] + (b.1[i] - a.1[i]) * part.clamp(0.0, 1.0))
}

/// Pixels RGBA (sRVB) de la palette, ligne par ligne.
#[must_use]
pub fn palette_image() -> Vec<u8> {
    let [w, h] = PALETTE;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        let (kind, start, lines) = (BANDS.iter().rev())
            .find(|b| b.1 <= y)
            .copied()
            .unwrap_or(BANDS[0]);
        for x in 0..w {
            let t = x as f32 / (w - 1) as f32;
            let fibre = (y - start) as f32 / lines as f32;
            // Faisceaux : quelques traits de largeur inégale.
            let line = (fibre * 41.0).sin() * 0.5 + (fibre * 97.0 + 1.3).sin() * 0.5;
            let (color, shade) = match kind {
                Ink::Muscle => (
                    ramp(
                        &[
                            (0.0, [0.47, 0.08, 0.07]),
                            (0.35, [0.70, 0.13, 0.09]),
                            (0.7, [0.92, 0.36, 0.10]),
                            (1.0, [1.0, 0.62, 0.16]),
                        ],
                        t,
                    ),
                    1.0 + 0.13 * line,
                ),
                Ink::Tendon => ([0.90, 0.87, 0.80], 1.0 + 0.05 * line),
                Ink::Bone => ([0.89, 0.86, 0.76], 1.0),
                Ink::Dark => ([0.16, 0.13, 0.11], 1.0),
                Ink::Joint => (
                    ramp(
                        &[
                            (0.0, [0.18, 0.80, 0.62]),
                            (0.6, [0.98, 0.85, 0.25]),
                            (1.0, [0.92, 0.22, 0.16]),
                        ],
                        t,
                    ),
                    1.0,
                ),
                Ink::Strain => (
                    ramp(
                        &[
                            (0.0, [0.36, 0.47, 0.78]),
                            (0.12, [0.36, 0.72, 0.86]),
                            (0.4, [0.55, 0.84, 0.80]),
                            (0.62, [0.99, 0.88, 0.45]),
                            (1.0, [0.93, 0.33, 0.20]),
                        ],
                        t,
                    ),
                    1.0,
                ),
            };
            let byte = |c: f32| (c * shade * 255.0).clamp(0.0, 255.0) as u8;
            out.extend(color.map(byte));
            out.push(255);
        }
    }
    out
}

/// Colonne d'un écrasement de `metres` dans la palette, pour la carte de déformation.
#[must_use]
pub fn strain_ink(metres: f32) -> Vec2 {
    ink(Ink::Strain, metres / STRAIN_MAX, 0.5)
}

/// Os long : attache et rayon (mm, pour un corps de 1,80 m), bout par bout.
type Shaft = &'static [(Anchor, f32)];

/// Plaque osseuse : milieu (membre, part, angle, profondeur), demi-longueur (part), demi-angle
/// (degrés) et épaisseur (mm).
type Plate = (Anchor, f32, f32, f32);

const NONE: f32 = 0.0;

/// Os d'un côté du corps. Formes simplifiées, placées d'après l'anatomie courante.
#[rustfmt::skip]
const SHAFTS: &[Shaft] = &[
    // Fémur, puis ses condyles.
    &[((Thigh, -0.01, -90.0, 0.10), 22.0), ((Thigh, 0.03, 90.0, 0.25), 15.0), ((Thigh, 0.07, 90.0, 0.50), 20.0),
      ((Thigh, 0.20, 95.0, 0.24), 14.0), ((Thigh, 0.55, 180.0, 0.06), 13.0), ((Thigh, 0.88, 180.0, 0.05), 17.0),
      ((Thigh, 0.97, 180.0, 0.05), 26.0)],
    &[((Thigh, 0.93, 90.0, 0.35), 17.0), ((Thigh, 0.99, 110.0, 0.42), 20.0)],
    &[((Thigh, 0.93, -90.0, 0.35), 17.0), ((Thigh, 0.99, -110.0, 0.42), 20.0)],
    &[((Thigh, 0.94, 0.0, 0.78), 13.0), ((Thigh, 0.99, 0.0, 0.80), 15.0)],
    // Tibia et fibula.
    &[((Shank, 0.02, 90.0, 0.40), 18.0), ((Shank, 0.035, 0.0, 0.05), 24.0), ((Shank, 0.02, -90.0, 0.40), 18.0)],
    &[((Shank, 0.04, 0.0, 0.15), 24.0), ((Shank, 0.14, 0.0, 0.45), 15.0), ((Shank, 0.50, -25.0, 0.48), 11.5),
      ((Shank, 0.85, -40.0, 0.45), 12.0), ((Shank, 0.97, -70.0, 0.45), 17.0)],
    &[((Shank, 0.06, 115.0, 0.72), 10.0), ((Shank, 0.15, 112.0, 0.62), 6.0), ((Shank, 0.80, 100.0, 0.55), 6.0),
      ((Shank, 1.0, 95.0, 0.62), 10.0)],
    // Pied : talon, cou-de-pied, cinq rayons.
    &[((Foot, 0.08, 180.0, 0.10), 20.0), ((Foot, 0.24, 0.0, 0.20), 21.0), ((Foot, 0.38, 0.0, 0.30), 17.0)],
    &[((Foot, 0.38, -90.0, 0.35), 10.0), ((Foot, 0.70, -90.0, 0.55), 8.0), ((Foot, 0.86, -90.0, 0.60), 8.5), ((Foot, 0.98, -90.0, 0.55), 6.0)],
    &[((Foot, 0.40, -60.0, 0.15), 8.0), ((Foot, 0.72, -90.0, 0.25), 6.0), ((Foot, 0.98, -90.0, 0.25), 4.5)],
    &[((Foot, 0.40, 90.0, 0.05), 8.0), ((Foot, 0.70, 90.0, 0.08), 6.0), ((Foot, 0.95, 90.0, 0.06), 4.5)],
    &[((Foot, 0.38, 90.0, 0.30), 8.0), ((Foot, 0.67, 90.0, 0.38), 6.0), ((Foot, 0.90, 90.0, 0.38), 4.5)],
    &[((Foot, 0.35, 90.0, 0.50), 8.0), ((Foot, 0.62, 90.0, 0.68), 6.5), ((Foot, 0.84, 90.0, 0.70), 4.5)],
    // Clavicule.
    &[((Torso, 0.115, 7.0, 0.78), 9.0), ((Torso, 0.09, 45.0, 0.72), 6.5), ((Torso, 0.075, 88.0, 0.80), 8.0)],
    // Humérus, radius et ulna.
    &[((UpperArm, 0.02, -90.0, 0.10), 22.0), ((UpperArm, 0.12, 90.0, 0.12), 14.0), ((UpperArm, 0.50, 0.0, 0.05), 10.5),
      ((UpperArm, 0.90, 0.0, 0.05), 13.0), ((UpperArm, 0.98, 0.0, 0.05), 17.0)],
    &[((Forearm, 0.05, 90.0, 0.35), 10.0), ((Forearm, 0.30, 70.0, 0.35), 6.5), ((Forearm, 0.75, 20.0, 0.40), 7.0), ((Forearm, 0.98, 0.0, 0.42), 12.0)],
    &[((Forearm, -0.02, 180.0, 0.45), 12.0), ((Forearm, 0.12, 180.0, 0.35), 10.0), ((Forearm, 0.60, 180.0, 0.40), 6.0), ((Forearm, 0.98, 180.0, 0.45), 7.5)],
    // Main : carpe et cinq doigts.
    &[((Hand, 0.02, 0.0, 0.30), 11.0), ((Hand, 0.14, 180.0, 0.10), 13.0)],
    &[((Hand, 0.14, 0.0, 0.40), 6.5), ((Hand, 0.36, 0.0, 0.80), 5.5), ((Hand, 0.56, 0.0, 0.95), 4.5)],
    &[((Hand, 0.18, 0.0, 0.35), 6.0), ((Hand, 0.52, 0.0, 0.42), 5.5), ((Hand, 0.94, 0.0, 0.42), 4.0)],
    &[((Hand, 0.18, 0.0, 0.10), 6.0), ((Hand, 0.54, 0.0, 0.12), 5.5), ((Hand, 1.0, 0.0, 0.10), 4.0)],
    &[((Hand, 0.18, 180.0, 0.15), 6.0), ((Hand, 0.53, 180.0, 0.20), 5.5), ((Hand, 0.96, 180.0, 0.18), 4.0)],
    &[((Hand, 0.18, 180.0, 0.38), 5.5), ((Hand, 0.50, 180.0, 0.50), 5.0), ((Hand, 0.84, 180.0, 0.46), 3.5)],
    // Bassin : crête iliaque, branches du pubis et de l'ischion.
    &[((Pelvis, 0.32, 48.0, 0.80), 9.0), ((Pelvis, 0.08, 78.0, 0.84), 9.0), ((Pelvis, 0.04, 120.0, 0.80), 10.0), ((Pelvis, 0.22, 160.0, 0.72), 11.0)],
    &[((Pelvis, 0.72, 78.0, 0.55), 22.0), ((Pelvis, 0.80, 40.0, 0.60), 10.0), ((Pelvis, 0.88, 4.0, 0.62), 11.0)],
    &[((Pelvis, 0.72, 90.0, 0.52), 20.0), ((Pelvis, 0.98, 140.0, 0.45), 13.0), ((Pelvis, 1.04, 60.0, 0.28), 8.0), ((Pelvis, 0.90, 4.0, 0.60), 9.0)],
];

#[rustfmt::skip]
const PLATES: &[Plate] = &[
    // Aile iliaque, omoplate.
    ((Pelvis, 0.36, 100.0, 0.76), 0.34, 56.0, 9.0),
    ((Torso, 0.27, 138.0, 0.80), 0.15, 26.0, 8.0),
];

/// Côtes : départ au rachis, creux du flanc et arrivée devant (parts de la hauteur du tronc),
/// angle d'arrivée (degrés).
const RIBS: [[f32; 4]; 10] = [
    [0.08, 0.11, 0.14, 12.0],
    [0.12, 0.17, 0.19, 10.0],
    [0.16, 0.23, 0.245, 10.0],
    [0.205, 0.29, 0.30, 10.0],
    [0.25, 0.345, 0.35, 10.0],
    [0.295, 0.40, 0.39, 14.0],
    [0.34, 0.455, 0.435, 22.0],
    [0.385, 0.51, 0.485, 32.0],
    [0.43, 0.56, 0.55, 48.0],
    [0.475, 0.60, 0.61, 70.0],
];

/// Ce que les muscles du dessin gagnent en largeur et en épaisseur sur ceux du calcul, pour se
/// toucher comme dans un corps.
const FULL: [f32; 2] = [1.55, 1.6];
/// Points d'un tour de tube.
const AROUND: usize = 8;
/// Anneaux d'un muscle.
const RINGS: usize = 15;
/// Côtés d'une plaque, en cases.
const PLATE: usize = 8;

/// Un point du corps : place, direction qui s'éloigne de l'axe du membre.
#[derive(Clone, Copy)]
struct Spot {
    at: Vec3A,
    out: Vec3A,
    /// Rayon de la peau à cet endroit (m).
    skin: f32,
    /// Part de ce rayon où se trouve le point.
    depth: f32,
}

/// Membres d'un corps à un instant.
struct Body<'a> {
    flesh: &'a FleshBody,
    skin: &'a BodySkin,
    pose: &'a [Mat4],
    /// Taille par rapport à un corps de 1,80 m.
    scale: f32,
}

impl Body<'_> {
    fn limb(&self, part: BodyPart, side: f32) -> Option<(usize, &BoneSkin)> {
        let i = self.flesh.find(part, side)?;
        Some((i, self.flesh.bone(self.skin, i)))
    }

    fn spot(&self, (part, along, turn, depth): Anchor, side: f32) -> Option<Spot> {
        let (i, bone) = self.limb(part, side)?;
        let place = self.flesh.place(i, self.pose)?;
        let aim = self.flesh.aim(i, side, turn);
        let angle = aim.y.atan2(aim.x) / TAU;
        let skin = bone.radius_at(angle, along.clamp(0.0, 1.0));
        let at = Vec3A::new(
            aim.x * skin * depth,
            aim.y * skin * depth,
            along * bone.length,
        );
        Some(Spot {
            at: place.transform_point3a(at),
            out: (place.matrix3 * aim).normalize_or_zero(),
            skin,
            depth,
        })
    }
}

impl StudyMesh {
    /// Refait les formes du corps `flesh` dans la pose `pose` (palette d'os).
    pub fn rebuild(&mut self, flesh: &FleshBody, skin: &BodySkin, pose: &[Mat4], shown: Shown) {
        self.vertices.clear();
        self.indices.clear();
        let mut body = Body {
            flesh,
            skin,
            pose,
            scale: 1.0,
        };
        // Une cuisse mesure 42 cm chez un homme de 1,80 m.
        if let Some((_, thigh)) = body.limb(Thigh, 1.0) {
            body.scale = (thigh.length / 0.42).clamp(0.2, 5.0);
        }
        for side in [1.0, -1.0] {
            if shown.muscles {
                self.muscles(&body, side);
            }
            if shown.bones {
                self.bones(&body, side);
            }
        }
        if shown.bones {
            self.trunk(&body);
        }
        if shown.joints {
            self.joints(&body);
        }
    }

    fn muscles(&mut self, body: &Body<'_>, side: f32) {
        let tension = &body.flesh.tension()[usize::from(side < 0.0)];
        for (muscle, t) in MUSCLES.iter().zip(tension) {
            let spots: Option<Vec<Spot>> =
                muscle.path.iter().map(|a| body.spot(*a, side)).collect();
            let Some(spots) = spots else { continue };
            // Le ventre du muscle est au milieu du trajet.
            let wide = spots[spots.len() / 2].skin;
            let shape = swelling(*t);
            let [width, thick] = muscle.size;
            let half = Vec2::new(
                wide * width * FULL[0] * 0.5,
                wide * thick * FULL[1] * 0.5 * (1.0 + 0.35 * shape),
            );
            let rings = (0..RINGS).map(|k| {
                let s = k as f32 / (RINGS - 1) as f32;
                let mut spot = along(&spots, s);
                // Tendon aux deux bouts, corps charnu entre eux.
                let belly = ((s - 0.06) / 0.86).clamp(0.0, 1.0);
                let fat = (belly * std::f32::consts::PI).sin().max(0.0).powf(0.6);
                let size = half * fat + Vec2::new(4.5, 2.2) * 1e-3 * body.scale * (1.0 - fat);
                // Le ventre s'épaissit vers l'os, jamais à travers la peau.
                let over = spot.skin * (spot.depth - 0.95) + size.y;
                spot.at -= spot.out * over.max(0.0);
                let fleshy = fat > 0.30;
                (spot, size, (fleshy, shape))
            });
            let rings: Vec<_> = rings.collect();
            self.tube(&rings, 10, |(fleshy, shape), fibre| {
                if fleshy {
                    ink(Ink::Muscle, shape, fibre)
                } else {
                    ink(Ink::Tendon, 0.5, fibre)
                }
            });
        }
    }

    fn bones(&mut self, body: &Body<'_>, side: f32) {
        for shaft in SHAFTS {
            let spots: Option<Vec<Spot>> = shaft.iter().map(|(a, _)| body.spot(*a, side)).collect();
            let Some(spots) = spots else { continue };
            let radii: Vec<f32> = shaft.iter().map(|s| s.1 * 1e-3 * body.scale).collect();
            self.shaft(&spots, &radii, 4);
        }
        for plate in PLATES {
            self.plate(body, side, *plate);
        }
        for [spine, flank, front, end] in RIBS {
            let path = [
                (Torso, spine, 176.0, 0.62),
                (Torso, spine + 0.01, 150.0, 0.80),
                (Torso, (spine + flank) * 0.5, 115.0, 0.84),
                (Torso, flank, 80.0, 0.84),
                (Torso, (flank + front) * 0.5, 45.0, 0.84),
                (Torso, front, end, 0.84),
            ];
            let spots: Option<Vec<Spot>> = path.iter().map(|a| body.spot(*a, side)).collect();
            if let Some(spots) = spots {
                self.shaft(&spots, &[4.6e-3 * body.scale; 6], 3);
            }
        }
        // Orbite.
        self.ball(
            body,
            (Head, 0.50, 24.0, 0.90),
            side,
            [18.0, 16.0, 10.0],
            Ink::Dark,
            0.5,
        );
    }

    /// Crâne, rachis, sacrum et sternum.
    fn trunk(&mut self, body: &Body<'_>) {
        let vertebra = |mesh: &mut Self, anchor: Anchor, size: f32| {
            mesh.ball(
                body,
                anchor,
                1.0,
                [size, size * 0.85, size * 0.62],
                Ink::Bone,
                0.5,
            );
            let (part, along, turn, depth) = anchor;
            let spine = [
                (part, along, turn, depth),
                (part, along + 0.012, turn, depth + 0.22),
            ];
            let spots: Option<Vec<Spot>> = spine.iter().map(|a| body.spot(*a, 1.0)).collect();
            if let Some(spots) = spots {
                let r = 4.0e-3 * body.scale;
                mesh.shaft(&spots, &[r, r * 0.8], 2);
            }
        };
        for k in 0..5 {
            vertebra(self, (Head, 0.70 + 0.066 * k as f32, 180.0, 0.42), 13.0);
        }
        for k in 0..17 {
            let along = 0.03 + 0.058 * k as f32;
            vertebra(self, (Torso, along, 180.0, 0.60), 15.0 + 0.5 * k as f32);
        }
        for k in 0..4 {
            let along = 0.10 + 0.13 * k as f32;
            let size = 24.0 - 4.0 * k as f32;
            self.ball(
                body,
                (Pelvis, along, 180.0, 0.66),
                1.0,
                [size, size * 0.5, 13.0],
                Ink::Bone,
                0.5,
            );
        }
        for (along, size) in [
            (0.14, 20.0),
            (0.20, 15.0),
            (0.26, 16.0),
            (0.32, 17.0),
            (0.375, 11.0),
        ] {
            self.ball(
                body,
                (Torso, along, 0.0, 0.84),
                1.0,
                [size, 6.0, 20.0],
                Ink::Bone,
                0.5,
            );
        }
        self.skull(body);
    }

    /// Crâne : la forme de la tête, juste sous la peau, et la mâchoire.
    fn skull(&mut self, body: &Body<'_>) {
        const TURNS: usize = 24;
        const LINES: usize = 16;
        /// Où la tête est la plus large, en part de sa hauteur.
        const DOME: f32 = 0.30;
        let base = self.vertices.len() as u32;
        for line in 0..=LINES {
            let s = line as f32 / LINES as f32;
            for k in 0..TURNS {
                let turn = k as f32 / TURNS as f32 * 360.0;
                let ahead = turn.to_radians().cos();
                // Le bas du crâne remonte derrière, la mâchoire descend devant.
                let bottom = 0.62 + 0.16 * ahead.max(0.0) + 0.02 * ahead;
                let along = s * bottom;
                // Joues creusées sous les pommettes.
                let hollow = 0.10 * ((along - 0.62) / 0.06).clamp(0.0, 1.0) * (1.0 - ahead.abs());
                let close = match line {
                    LINES => 0.05,
                    _ if s > 0.88 => 0.74,
                    _ => 0.92 - hollow,
                };
                let spot = body.spot((Head, along.max(0.015), turn, close), 1.0);
                let widest = body.spot((Head, DOME, turn, close), 1.0);
                let (Some(mut spot), Some(widest)) = (spot, widest) else {
                    return;
                };
                // Le relevé de la peau est grossier au sommet : la voûte est un arc.
                if along < DOME {
                    let up = (DOME - along) / DOME;
                    let arc = widest.skin * close * (1.0 - up * up).max(0.0).sqrt();
                    spot.at -= spot.out * (spot.skin * close - arc);
                }
                self.vertices.push(StudyVertex {
                    position: spot.at.into(),
                    normal: spot.out.into(),
                    ink: ink(Ink::Bone, 0.5, 0.5),
                });
            }
        }
        let at = |line: usize, k: usize| base + (line * TURNS + k % TURNS) as u32;
        let first = self.indices.len();
        for line in 0..LINES {
            for k in 0..TURNS {
                let [a, b, c, d] = [
                    at(line, k),
                    at(line, k + 1),
                    at(line + 1, k),
                    at(line + 1, k + 1),
                ];
                self.indices.extend([a, b, c, b, d, c]);
            }
        }
        self.smooth(base as usize, first);
        self.ball(
            body,
            (Head, 0.60, 0.0, 0.92),
            1.0,
            [6.0, 6.0, 11.0],
            Ink::Dark,
            0.5,
        );
        self.ball(
            body,
            (Head, 0.735, 0.0, 0.90),
            1.0,
            [19.0, 7.0, 6.0],
            Ink::Tendon,
            0.5,
        );
    }

    fn joints(&mut self, body: &Body<'_>) {
        for (part, anchor, size) in [
            (Thigh, (Thigh, 0.0, 0.0, NONE), 30.0),
            (Shank, (Shank, 0.0, 0.0, NONE), 32.0),
            (Foot, (Shank, 1.0, 0.0, NONE), 26.0),
            (UpperArm, (UpperArm, 0.03, 0.0, NONE), 28.0),
            (Forearm, (Forearm, 0.0, 0.0, NONE), 23.0),
            (Hand, (Hand, 0.0, 0.0, NONE), 19.0),
        ] {
            for side in [1.0, -1.0] {
                let near = body.flesh.near_limit(part, side, body.pose);
                self.ball(body, anchor, side, [size; 3], Ink::Joint, near);
            }
        }
        for (part, anchor) in [
            (Torso, (Torso, 1.0, 180.0, 0.45)),
            (Head, (Head, 1.0, 180.0, 0.4)),
        ] {
            let near = body.flesh.near_limit(part, 1.0, body.pose);
            self.ball(body, anchor, 1.0, [26.0; 3], Ink::Joint, near);
        }
    }

    /// Os long : tube rond de rayons `radii`, arrondi aux deux bouts.
    fn shaft(&mut self, spots: &[Spot], radii: &[f32], cuts: usize) {
        let count = (spots.len() - 1) * cuts;
        let mut rings = Vec::with_capacity(count + 3);
        for k in 0..=count {
            let s = k as f32 / count as f32;
            let at = s * (radii.len() - 1) as f32;
            let i = (at as usize).min(radii.len() - 2);
            let t = at - i as f32;
            let t = t * t * (3.0 - 2.0 * t);
            let r = radii[i] + (radii[i + 1] - radii[i]) * t;
            rings.push((along(spots, s), Vec2::splat(r), ()));
        }
        // Bouts arrondis.
        for end in [0, rings.len() - 1] {
            let (spot, size, ()) = rings[end];
            let next = rings[if end == 0 { 1 } else { end - 1 }].0.at;
            let away = (spot.at - next).normalize_or_zero();
            let cap = Spot {
                at: spot.at + away * size.x * 0.7,
                ..spot
            };
            let small = (cap, size * 0.55, ());
            if end == 0 {
                rings.insert(0, small);
            } else {
                rings.push(small);
            }
        }
        self.tube(&rings, AROUND, |(), _| ink(Ink::Bone, 0.5, 0.5));
    }

    /// Tube fermé dont chaque anneau a sa largeur et son épaisseur.
    fn tube<T: Copy>(
        &mut self,
        rings: &[(Spot, Vec2, T)],
        around: usize,
        color: impl Fn(T, f32) -> Vec2,
    ) {
        let base = self.vertices.len() as u32;
        for (k, (spot, size, what)) in rings.iter().enumerate() {
            let before = rings[k.saturating_sub(1)].0.at;
            let after = rings[(k + 1).min(rings.len() - 1)].0.at;
            let ahead = (after - before).normalize_or(Vec3A::Y);
            let up = (spot.out - ahead * spot.out.dot(ahead))
                .normalize_or(ahead.any_orthonormal_vector());
            let aside = ahead.cross(up);
            for i in 0..around {
                let turn = i as f32 / around as f32;
                let (sin, cos) = (turn * TAU).sin_cos();
                let normal = aside * (cos * size.y) + up * (sin * size.x);
                self.vertices.push(StudyVertex {
                    position: (spot.at + aside * (cos * size.x) + up * (sin * size.y)).into(),
                    normal: normal.normalize_or(up).into(),
                    // La couture tombe entre deux fibres : aller et retour.
                    ink: color(*what, 1.0 - (2.0 * turn - 1.0).abs()),
                });
            }
        }
        let n = around as u32;
        for k in 0..rings.len() as u32 - 1 {
            for i in 0..n {
                let j = (i + 1) % n;
                let [a, b] = [base + k * n + i, base + k * n + j];
                self.indices.extend([a, a + n, b, b, a + n, b + n]);
            }
        }
        // Bouchons.
        let last = base + (rings.len() as u32 - 1) * n;
        for i in 1..n - 1 {
            self.indices.extend([base, base + i, base + i + 1]);
            self.indices.extend([last, last + i + 1, last + i]);
        }
    }

    /// Boule aplatie : demi-tailles (mm) sur le côté, vers la peau, le long du membre.
    fn ball(
        &mut self,
        body: &Body<'_>,
        anchor: Anchor,
        side: f32,
        size: [f32; 3],
        kind: Ink,
        value: f32,
    ) {
        const LINES: usize = 7;
        const TURNS: usize = 10;
        let Some(spot) = body.spot(anchor, side) else {
            return;
        };
        let further = (anchor.0, anchor.1 + 0.02, anchor.2, anchor.3);
        let ahead = body
            .spot(further, side)
            .map_or(Vec3A::Y, |s| s.at - spot.at);
        let out = spot.out;
        let ahead = (ahead - out * ahead.dot(out)).normalize_or(out.any_orthonormal_vector());
        let frame = Mat3A::from_cols(out.cross(ahead), out, ahead);
        let half = Vec3A::from(size) * (1e-3 * body.scale);
        let base = self.vertices.len() as u32;
        for line in 0..=LINES {
            let (s, c) = (line as f32 / LINES as f32 * TAU * 0.5).sin_cos();
            for k in 0..TURNS {
                let (y, x) = (k as f32 / TURNS as f32 * TAU).sin_cos();
                let p = Vec3A::new(s * x, s * y, c);
                self.vertices.push(StudyVertex {
                    position: (spot.at + frame * (p * half)).into(),
                    normal: (frame * (p / half)).normalize_or(out).into(),
                    ink: ink(kind, value, 0.5),
                });
            }
        }
        let n = TURNS as u32;
        for line in 0..LINES as u32 {
            for i in 0..n {
                let j = (i + 1) % n;
                let [a, b] = [base + line * n + i, base + line * n + j];
                self.indices.extend([a, a + n, b, b, a + n, b + n]);
            }
        }
    }

    /// Plaque ovale qui suit la courbe du corps.
    fn plate(&mut self, body: &Body<'_>, side: f32, (middle, half, wide, thick): Plate) {
        let (part, along, turn, depth) = middle;
        let thick = thick * 1e-3 * body.scale;
        for face in [1.0, -1.0] {
            let base = self.vertices.len() as u32;
            let first = self.indices.len();
            for i in 0..=PLATE {
                for j in 0..=PLATE {
                    // Carré ramené à un disque.
                    let p = Vec2::new(i as f32, j as f32) / PLATE as f32 * 2.0 - 1.0;
                    let p = Vec2::new(
                        p.x * (1.0 - p.y * p.y * 0.5).sqrt(),
                        p.y * (1.0 - p.x * p.x * 0.5).sqrt(),
                    );
                    let edge = (1.0 - p.length_squared()).max(0.0).sqrt();
                    let anchor = (part, along + p.x * half, turn + p.y * wide, depth);
                    let Some(spot) = body.spot(anchor, side) else {
                        return;
                    };
                    self.vertices.push(StudyVertex {
                        position: (spot.at + spot.out * (face * thick * 0.5 * edge)).into(),
                        normal: (spot.out * face).into(),
                        ink: ink(Ink::Bone, 0.5, 0.5),
                    });
                }
            }
            let n = PLATE as u32 + 1;
            for i in 0..PLATE as u32 {
                for j in 0..PLATE as u32 {
                    let a = base + i * n + j;
                    let quad = [a, a + n, a + 1, a + 1, a + n, a + n + 1];
                    if face * side > 0.0 {
                        self.indices.extend(quad.iter().rev());
                    } else {
                        self.indices.extend(quad);
                    }
                }
            }
            self.smooth(base as usize, first);
        }
    }

    /// Normales des sommets à partir de `base`, moyennes des triangles à partir de `first`,
    /// gardées du côté où elles étaient.
    fn smooth(&mut self, base: usize, first: usize) {
        let mut sums = vec![Vec3::ZERO; self.vertices.len() - base];
        for t in self.indices[first..].as_chunks::<3>().0 {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| self.vertices[i as usize].position);
            let n = (b - a).cross(c - a);
            for i in t {
                sums[*i as usize - base] += n;
            }
        }
        for (v, n) in self.vertices[base..].iter_mut().zip(sums) {
            let n = n.normalize_or(v.normal);
            v.normal = if n.dot(v.normal) < 0.0 { -n } else { n };
        }
    }
}

/// Point du trajet `spots` à la part `s` de sa longueur, par une courbe lisse.
fn along(spots: &[Spot], s: f32) -> Spot {
    let last = spots.len() - 1;
    let at = s.clamp(0.0, 1.0) * last as f32;
    let i = (at as usize).min(last - 1);
    let t = at - i as f32;
    let p = |k: isize| spots[(i as isize + k).clamp(0, last as isize) as usize];
    let [a, b, c, d] = [p(-1), p(0), p(1), p(2)];
    let curve = |a: Vec3A, b: Vec3A, c: Vec3A, d: Vec3A| {
        // Catmull-Rom.
        b + ((c - a) + ((a * 2.0 - b * 5.0 + c * 4.0 - d) + (b * 3.0 - a - c * 3.0 + d) * t) * t)
            * (0.5 * t)
    };
    Spot {
        at: curve(a.at, b.at, c.at, d.at),
        out: b.out.lerp(c.out, t).normalize_or(b.out),
        skin: b.skin + (c.skin - b.skin) * t,
        depth: b.depth + (c.depth - b.depth) * t,
    }
}

impl FleshBody {
    /// Part de la course utilisée par l'articulation la plus proche d'une butée (0 libre, 1 en
    /// butée) du membre `part`.
    #[must_use]
    pub fn near_limit(&self, part: BodyPart, side: f32, pose: &[Mat4]) -> f32 {
        let (Some(i), Some(limits)) = (self.find(part, side), joint_limits(part, side)) else {
            return 0.0;
        };
        let angles = self.joint_angles(i, pose).to_array();
        (limits.iter().zip(angles))
            .map(|([low, high], a)| {
                let limit = if a < 0.0 { -low } else { *high };
                // Un genou tendu est au repos, pas en butée.
                if limit < 1.0 { 0.0 } else { a.abs() / limit }
            })
            .fold(0.0, f32::max)
            .min(1.0)
    }
}
