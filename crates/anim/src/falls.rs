//! Les sept chutes de référence (phase 181) : décor, départ et valeurs relevées sur les vidéos
//! de `docs/reference-corps-voiture`.
//!
//! Une scène ne contient aucun mouvement enregistré : un décor de blocs, la pose de départ et
//! l'élan donné. Le reste, c'est la physique qui le fait.

use glam::{DVec3, Mat3, Quat, Vec3};
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Animator, Model3d, Name, SerializedComponents, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, CollisionLayer};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::AnimAssets;
use crate::active_ragdoll::{ActiveRagdoll, Launch};
use crate::flesh::{BodyStudy, StudyView};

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
    /// Élan donné à cet instant ; la vitesse compte celle de la marche.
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
                    block(Vec3::new(0.0, 0.09, -0.44), Vec3::new(0.7, 0.09, 0.18)),
                ],
                walk: 1.1,
                // Le pied qui avance arrive sur la poutre, sans être déjà dedans.
                stride: 0.7,
                launch: Launch {
                    velocity: [0.0, 0.0, -1.1],
                    tone: 0.5,
                    knees: 0.5,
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
                    velocity: [0.0, 0.0, -0.38],
                    tone: 0.05,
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
                        velocity: [0.0, 0.0, -1.45],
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
                    velocity: [0.0, 1.5, -1.6],
                    ..Launch::default()
                },
                pelvis_speed: 4.8,
                ground_force: 8_600.0,
                seconds: 6.0,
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
                    tone: 0.1,
                    ..Launch::default()
                },
                pelvis_speed: 2.9,
                ground_force: 2_700.0,
                seconds: 6.0,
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

/// Largeur d'un joint de dalle (m), et sa teinte.
const JOINT: f32 = 0.018;
const JOINT_GREY: [f32; 4] = [0.33, 0.35, 0.375, 1.0];
/// Gris des salles d'essai de la vidéo de référence (teintes RVBA linéaires).
const GREYS: [[f32; 4]; 2] = [[0.19, 0.2, 0.215, 1.0], [0.27, 0.27, 0.265, 1.0]];
/// Début du nom des blocs d'une scène montée par [`FallScene::staged`].
const SET_NAME: &str = "Chute de référence";
/// Nom du personnage créé par une chute lancée sans personnage.
pub const PERSON_NAME: &str = "Chute de référence : personnage";
/// Un corps créé pour sa chute reste au sol (s).
const STAY: f32 = 30.0;

/// Scène prête à poser dans un jeu.
#[derive(Debug, Clone)]
pub struct Staging {
    /// Composants de chaque bloc du décor. Leur modèle est un cube d'un mètre.
    pub blocks: Vec<SerializedComponents>,
    /// Place du personnage au départ.
    pub transform: Transform3d,
    /// Élan, retardé : le personnage marche ou attend d'abord.
    pub launch: Launch,
    /// Clip de marche à jouer et son instant de départ (s).
    pub walk: Option<(&'static str, f32)>,
    /// Point de vue qui montre toute la chute : œil, point visé.
    pub camera: (DVec3, DVec3),
}

fn degrees(turn: Quat) -> Vec3 {
    let m = Mat3::from_quat(turn);
    let x = (-m.z_axis.y).clamp(-1.0, 1.0).asin();
    // Couché, les deux autres axes se confondent : tout va sur le premier.
    let (y, z) = if x.cos() < 1e-3 {
        ((-m.x_axis.z).atan2(m.x_axis.x), 0.0)
    } else {
        (m.z_axis.x.atan2(m.z_axis.z), m.x_axis.y.atan2(m.y_axis.y))
    };
    Vec3::new(x, y, z).map(f32::to_degrees)
}

impl FallScene {
    /// Monte la scène autour de `place`, sur un sol à cette hauteur, tournée de `yaw` degrés.
    /// `cube` : modèle d'un cube d'un mètre ; `stride` : durée (s) du clip de marche du
    /// personnage, s'il en a un.
    ///
    /// # Errors
    /// Composant non représentable en JSON.
    pub fn staged(
        &self,
        place: DVec3,
        yaw: f32,
        cube: &str,
        stride: Option<f32>,
    ) -> Result<Staging, serde_json::Error> {
        let turn = Quat::from_rotation_y(yaw.to_radians());
        let flat = self.blocks.iter().filter(|b| b.pitch == 0.0);
        let low = flat
            .clone()
            .map(|b| b.center.y + b.half.y)
            .fold(0.0, f32::min);
        // Le sol de la scène affleure celui du jeu sans se confondre avec lui.
        let lift = Vec3::Y * (0.01 - low);
        let world = |p: Vec3| place + (turn * (p + lift)).as_dvec3();
        let mut blocks = Vec::with_capacity(self.blocks.len());
        for (i, b) in self.blocks.iter().enumerate() {
            let mut at = Transform3d::at(world(b.center));
            at.rotation = degrees(turn * Quat::from_rotation_x(b.pitch.to_radians()));
            at.scale = b.half * 2.0;
            let tint = GREYS[usize::from(b.half.x < 1.5)];
            let shape = ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            };
            let collider = Collider3d::new(shape).in_layer(CollisionLayer::Terrain);
            let mut c = SerializedComponents::new();
            c.insert(
                "Name".into(),
                json!(format!("{SET_NAME} : décor {}", i + 1)),
            );
            c.insert("Transform3d".into(), serde_json::to_value(at)?);
            c.insert("Model3d".into(), json!({ "model": cube, "tint": tint }));
            c.insert("Collider3d".into(), serde_json::to_value(collider)?);
            blocks.push(c);
        }
        // Joints des dalles, un tous les mètres : ils donnent l'échelle et montrent le mouvement.
        for b in flat.filter(|b| b.half.x.min(b.half.z) >= 1.5) {
            let [x, z] = [b.half.x, b.half.z].map(|h| h.floor() as i32);
            let across =
                (-x..=x).map(|i| (Vec3::X * i as f32, Vec3::new(JOINT, JOINT, b.half.z * 2.0)));
            let along =
                (-z..=z).map(|i| (Vec3::Z * i as f32, Vec3::new(b.half.x * 2.0, JOINT, JOINT)));
            for (at, size) in across.chain(along) {
                // Le dessus dépasse de deux millimètres : assez pour se voir, sans rien accrocher.
                let top = Vec3::Y * (b.half.y + 0.002 - JOINT * 0.5);
                let mut place = Transform3d::at(world(b.center + at + top));
                place.rotation = degrees(turn);
                place.scale = size;
                let mut c = SerializedComponents::new();
                c.insert("Name".into(), json!(format!("{SET_NAME} : joint")));
                c.insert("Transform3d".into(), serde_json::to_value(place)?);
                c.insert(
                    "Model3d".into(),
                    json!({ "model": cube, "tint": JOINT_GREY }),
                );
                blocks.push(c);
            }
        }
        let mut launch = self.launch;
        launch.delay = self.at;
        let ahead = Vec3::NEG_Z * self.walk;
        // Le corps garde la vitesse de sa marche : l'élan n'est que ce qui s'y ajoute.
        launch.velocity = (turn * (Vec3::from(launch.velocity) - ahead)).to_array();
        launch.spin = (turn * Vec3::from(launch.spin)).to_array();
        launch.approach = (turn * ahead).to_array();
        let mut transform = Transform3d::at(world(self.start - ahead * self.at));
        transform.rotation = degrees(turn * self.rotation());
        let walk = stride.filter(|_| self.walk > 0.0).map(|length| {
            let start = self.stride * length - self.at;
            ("marche", start.rem_euclid(length.max(1e-3)))
        });
        let far = if self.seconds > 4.0 { 4.6 } else { 3.6 };
        let aim = Vec3::new(0.0, low * 0.5 + 0.7, -0.9 + low * 0.3);
        Ok(Staging {
            blocks,
            transform,
            launch,
            walk,
            camera: (world(aim + Vec3::new(far, 0.9, -far * 0.35)), world(aim)),
        })
    }
}

/// Chute à monter dans un jeu, voir [`Self::commands`].
#[derive(Debug, Clone, Copy)]
pub struct FallOrder<'a> {
    /// Personnage à faire tomber ; `None` : un nouveau.
    pub id: Option<EntityId>,
    /// Modèle du nouveau personnage.
    pub model: &'a str,
    /// Modèle d'un cube d'un mètre, pour le décor.
    pub cube: &'a str,
    /// Point du sol où monter la scène ; `None` : sous le personnage, ou l'origine.
    pub place: Option<DVec3>,
    /// Direction de la chute (degrés) ; `None` : celle du personnage.
    pub yaw: Option<f32>,
    /// Ce que montre le corps ; `None` : ce qu'il montrait.
    pub view: Option<StudyView>,
    /// Durée du clip de marche (s), voir [`stride_of`].
    pub stride: Option<f32>,
}

/// Durée (s) du clip « marche » d'un personnage du jeu, s'il en a un.
#[must_use]
pub fn stride_of(world: &World, entity: Entity) -> Option<f32> {
    let model = world.get::<Model3d>(entity)?;
    let clip = world
        .get_resource::<AnimAssets>()?
        .clip(&model.model, "marche");
    clip.ok().map(|c| c.duration)
}

impl FallOrder<'_> {
    /// Point de vue sur la chute, et commandes qui retirent le décor de la chute précédente,
    /// montent celui-ci et lancent le personnage.
    ///
    /// # Errors
    /// Personnage introuvable.
    pub fn commands(
        &self,
        scene: &FallScene,
        world: &mut World,
    ) -> Result<((DVec3, DVec3), Vec<Command>), String> {
        let fail = |e: serde_json::Error| e.to_string();
        let entity = (self.id.map(|id| se_command::entity_by_id(world, id)))
            .transpose()
            .map_err(|e| e.to_string())?;
        let mut query = world.query::<(&EntityId, &Name)>();
        let mut old: Vec<EntityId> = (query.iter(world))
            .filter(|(id, n)| n.0.starts_with(SET_NAME) && Some(**id) != self.id)
            .map(|(id, _)| *id)
            .collect();
        old.sort();
        let mut commands: Vec<Command> = (old.into_iter())
            .map(|id| Command::DeleteEntity { id })
            .collect();
        let current = entity.and_then(|e| world.get::<Transform3d>(e)).copied();
        let known = entity.and_then(|e| world.get::<ActiveRagdoll>(e));
        let place = (self.place).unwrap_or_else(|| current.map_or(DVec3::ZERO, |t| t.position()));
        let yaw = (self.yaw).unwrap_or_else(|| current.map_or(0.0, |t| t.rotation.y));
        let set = scene
            .staged(place, yaw, self.cube, self.stride)
            .map_err(fail)?;
        // Un corps neuf, avec les réglages du personnage.
        let base = known.map_or_else(
            || ActiveRagdoll {
                mass: REFERENCE_MASS,
                down_time: if entity.is_some() {
                    ActiveRagdoll::default().down_time
                } else {
                    STAY
                },
                ..ActiveRagdoll::default()
            },
            |r| ActiveRagdoll {
                falls: r.falls,
                strength: r.strength,
                mass: r.mass,
                down_time: r.down_time,
                protect: r.protect,
                roll: r.roll,
                fall_lean: r.fall_lean,
                ..ActiveRagdoll::default()
            },
        );
        let ragdoll = ActiveRagdoll {
            launch: Some(set.launch),
            ..base
        };
        let transform = Transform3d {
            scale: current.map_or(Vec3::ONE, |c| c.scale),
            ..set.transform
        };
        let seen = entity
            .and_then(|e| world.get::<BodyStudy>(e))
            .map(|s| s.view);
        let view = self.view.or(seen).unwrap_or_default();
        let mut person = vec![
            (
                "Transform3d",
                serde_json::to_value(transform).map_err(fail)?,
            ),
            (
                "ActiveRagdoll",
                serde_json::to_value(ragdoll).map_err(fail)?,
            ),
            (
                "BodyStudy",
                serde_json::to_value(BodyStudy { view }).map_err(fail)?,
            ),
        ];
        if let Some((clip, time)) = set.walk {
            let mut walk = Animator::new(clip);
            walk.time = time;
            person.push(("Animator", serde_json::to_value(walk).map_err(fail)?));
        }
        let create = |components| Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        };
        commands.extend(set.blocks.into_iter().map(create));
        if let Some(id) = self.id {
            commands.extend(
                person
                    .into_iter()
                    .map(|(name, value)| Command::SetComponent {
                        id,
                        name: name.to_owned(),
                        value,
                    }),
            );
        } else {
            let model = serde_json::to_value(Model3d::new(self.model)).map_err(fail)?;
            person.extend([("Name", json!(PERSON_NAME)), ("Model3d", model)]);
            let named = person.into_iter().map(|(n, v)| (n.to_owned(), v));
            commands.push(create(named.collect()));
        }
        Ok((set.camera, commands))
    }
}
