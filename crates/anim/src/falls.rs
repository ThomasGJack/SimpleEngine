//! Les sept chutes de référence (phase 181) : décor, départ et valeurs relevées sur les vidéos
//! de `docs/reference-corps-voiture`.
//!
//! Une scène ne contient aucun mouvement enregistré : un décor de blocs, la pose de départ et
//! l'élan donné. Le reste, c'est la physique qui le fait.

use glam::{Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::active_ragdoll::Launch;

/// Une des sept chutes de la vidéo de référence, dans son ordre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReferenceFall {
    /// Marche et bute sur une poutre.
    Trip,
    /// Poussé fort dans le dos.
    Push,
    /// Perd connaissance : le tonus tombe d'un coup.
    Faint,
    /// Bascule du haut d'un escalier.
    Stairs,
    /// Tombe à plat sur le dos, de 1,9 m.
    Flat,
    /// Saute d'un bloc et amortit par une roulade.
    JumpRoll,
    /// Roule en travers d'une pente.
    Slope,
}

/// Bloc du décor d'une scène.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    /// Centre (m), le personnage partant de l'origine vers −Z.
    pub center: Vec3,
    /// Demi-tailles (m).
    pub half: Vec3,
    /// Inclinaison autour de X (degrés).
    pub pitch: f32,
}

/// Une chute prête à lancer.
#[derive(Debug, Clone, PartialEq)]
pub struct FallScene {
    /// Décor.
    pub blocks: Vec<Block>,
    /// Place des pieds au départ (m).
    pub start: Vec3,
    /// Rotation de départ (degrés : autour de X, Y puis Z).
    pub turn: Vec3,
    /// Marche avant la chute : vitesse vers l'avant (m/s) ; 0 = immobile.
    pub walk: f32,
    /// Moment du pas où la chute commence (part du cycle de marche).
    pub stride: f32,
    /// Instant de la chute (s).
    pub at: f32,
    /// Élan donné à cet instant.
    pub launch: Launch,
    /// Durée utile (s).
    pub seconds: f32,
    /// Plus grande vitesse du bassin lue sur la vidéo (m/s).
    pub pelvis_speed: f32,
    /// Plus grande force au sol lue sur la vidéo (N).
    pub ground_force: f32,
}

/// Masse du personnage des sept chutes (kg).
pub const REFERENCE_MASS: f32 = 80.0;

impl ReferenceFall {
    /// Les sept, dans l'ordre de la vidéo.
    pub const ALL: [Self; 7] = [
        Self::Trip,
        Self::Push,
        Self::Faint,
        Self::Stairs,
        Self::Flat,
        Self::JumpRoll,
        Self::Slope,
    ];

    /// Identifiant (outils MCP, Luau).
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Trip => "trip",
            Self::Push => "push",
            Self::Faint => "faint",
            Self::Stairs => "stairs",
            Self::Flat => "flat",
            Self::JumpRoll => "jump_roll",
            Self::Slope => "slope",
        }
    }

    /// Nom affiché.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Trip => "Marche puis trébuchement",
            Self::Push => "Poussée dans le dos",
            Self::Faint => "Perte de tonus",
            Self::Stairs => "Chute dans l'escalier",
            Self::Flat => "Chute à plat, 1,9 m",
            Self::JumpRoll => "Saut et réception roulée",
            Self::Slope => "Roulade en pente",
        }
    }

    /// Scène d'identifiant `id`.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.id() == id)
    }

    /// Décor, départ et valeurs à retrouver.
    #[must_use]
    pub fn scene(self) -> FallScene {
        let block = |center: Vec3, half: Vec3| Block {
            center,
            half,
            pitch: 0.0,
        };
        let floor = block(Vec3::new(0.0, -0.5, -2.0), Vec3::new(6.0, 0.5, 8.0));
        let base = FallScene {
            blocks: vec![floor],
            start: Vec3::ZERO,
            turn: Vec3::ZERO,
            walk: 0.0,
            stride: 0.0,
            at: 0.5,
            launch: Launch::default(),
            seconds: 4.0,
            pelvis_speed: 0.0,
            ground_force: 0.0,
        };
        match self {
            Self::Trip => FallScene {
                blocks: vec![
                    floor,
                    block(Vec3::new(0.0, 0.09, -0.3), Vec3::new(0.7, 0.09, 0.18)),
                ],
                walk: 1.1,
                stride: 2.0 / 3.0,
                launch: Launch {
                    velocity: [0.0, 0.0, -1.1],
                    tone: 0.8,
                    knees: 0.6,
                    ..Launch::default()
                },
                pelvis_speed: 2.1,
                ground_force: 3_400.0,
                ..base
            },
            Self::Push => FallScene {
                launch: Launch {
                    velocity: [0.0, 0.0, -2.2],
                    ..Launch::default()
                },
                pelvis_speed: 4.1,
                ground_force: 7_400.0,
                ..base
            },
            Self::Faint => FallScene {
                launch: Launch {
                    velocity: [0.0, 0.0, -0.3],
                    tone: 0.1,
                    ..Launch::default()
                },
                pelvis_speed: 2.3,
                ground_force: 4_800.0,
                ..base
            },
            Self::Stairs => {
                let (rise, run) = (0.17, 0.28);
                let mut blocks = vec![block(Vec3::new(0.0, -0.5, 0.75), Vec3::new(0.7, 0.5, 1.0))];
                for i in 1..=6 {
                    let i = i as f32;
                    blocks.push(block(
                        Vec3::new(0.0, -0.5 - rise * i, -0.25 - run * (i - 0.5)),
                        Vec3::new(0.7, 0.5, run * 0.5),
                    ));
                }
                blocks.push(block(
                    Vec3::new(0.0, -0.5 - rise * 7.0, -0.25 - run * 6.0 - 3.0),
                    Vec3::new(3.0, 0.5, 3.0),
                ));
                FallScene {
                    blocks,
                    launch: Launch {
                        velocity: [0.0, 0.0, -1.4],
                        tone: 0.6,
                        knees: 0.4,
                        ..Launch::default()
                    },
                    seconds: 5.0,
                    pelvis_speed: 5.0,
                    ground_force: 8_600.0,
                    ..base
                }
            }
            Self::Flat => FallScene {
                // Couché sur le dos : les pieds, origine du personnage, à hauteur du bassin.
                start: Vec3::new(0.0, 1.72, 0.9),
                turn: Vec3::new(90.0, 0.0, 0.0),
                launch: Launch {
                    tone: 0.6,
                    ..Launch::default()
                },
                pelvis_speed: 5.4,
                ground_force: 12_900.0,
                ..base
            },
            Self::JumpRoll => FallScene {
                blocks: vec![
                    floor,
                    block(Vec3::new(0.0, 0.5, 0.5), Vec3::new(0.6, 0.5, 0.6)),
                ],
                start: Vec3::new(0.0, 1.0, 0.0),
                launch: Launch {
                    velocity: [0.0, 1.0, -2.6],
                    ..Launch::default()
                },
                pelvis_speed: 4.8,
                ground_force: 8_600.0,
                seconds: 5.0,
                ..base
            },
            Self::Slope => FallScene {
                blocks: vec![
                    Block {
                        pitch: -29.0,
                        ..block(Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.6, 0.1, 2.4))
                    },
                    block(Vec3::new(0.0, -1.57, -4.9), Vec3::new(3.0, 0.5, 3.0)),
                ],
                start: Vec3::new(0.9, 1.33, 1.7),
                turn: Vec3::new(-90.0, 90.0, 0.0),
                launch: Launch {
                    velocity: [0.0, 0.0, -1.6],
                    spin: [-5.0, 0.0, 0.0],
                    tone: 0.2,
                    ..Launch::default()
                },
                pelvis_speed: 2.9,
                ground_force: 2_700.0,
                seconds: 5.0,
                ..base
            },
        }
    }
}

impl FallScene {
    /// Rotation de départ.
    #[must_use]
    pub fn rotation(&self) -> Quat {
        let [x, y, z] = self.turn.to_array().map(f32::to_radians);
        Quat::from_rotation_z(z) * Quat::from_rotation_y(y) * Quat::from_rotation_x(x)
    }
}
