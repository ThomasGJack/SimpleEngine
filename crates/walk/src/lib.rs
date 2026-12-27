//! Marche solide des joueurs (phase 115) : relie le contrôleur de personnage de
//! [`se_physics::character`] au réseau.
//!
//! - [`ServerCharacters`] : autorité. Fait marcher joueurs et bots dans le monde physique du
//!   serveur, pousse les objets, pose les arrivants au sol.
//! - [`ClientCharacters`] : prédiction. Rejoue les mêmes entrées avec la même règle dans le
//!   monde miroir du client (natif ou navigateur).
//!
//! Le personnage se règle dans la section `[character]` du `.seserver` ; le serveur envoie
//! ses réglages aux clients.

mod client;
mod server;

pub use client::{ClientCharacters, Colliders};
pub use server::ServerCharacters;

use glam::{Quat, Vec3};
use se_net::{
    BUTTON_WALK_CROUCH, BUTTON_WALK_JUMP, BUTTON_WALK_SPRINT, MoveInput, NetPose, WalkClimb,
    WalkState,
};
use se_physics::{
    CharacterConfig, CharacterInput, CharacterMotion, CharacterState, CharacterView, Climb,
    ClimbKind, turn_toward,
};
use se_wind::WindField;
use serde::{Deserialize, Serialize};

/// Réglages envoyés aux clients.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WalkConfig {
    /// Monde 3D (sinon 2D).
    pub three_d: bool,
    /// Personnage.
    pub character: CharacterConfig,
}

impl WalkConfig {
    /// Lit la section `[character]` : les champs absents gardent la valeur par défaut d'un
    /// personnage 3D (1,8 m) ou 2D (1 m).
    ///
    /// # Errors
    /// Champ inconnu (les champs connus sont listés) ou valeur impossible.
    pub fn from_section(
        section: Option<&serde_json::Value>,
        three_d: bool,
    ) -> Result<Self, String> {
        let base = if three_d {
            CharacterConfig::default()
        } else {
            CharacterConfig::flat(CharacterView::TopDown)
        };
        let mut value = serde_json::to_value(base).map_err(|e| e.to_string())?;
        match (section, value.as_object_mut()) {
            (Some(serde_json::Value::Object(given)), Some(fields)) => {
                fields.extend(given.iter().map(|(k, v)| (k.clone(), v.clone())));
            }
            (Some(other), _) => {
                return Err(format!(
                    "section [character] : table attendue, reçu {other}"
                ));
            }
            _ => {}
        }
        let character: CharacterConfig =
            serde_json::from_value(value).map_err(|e| format!("section [character] : {e}"))?;
        character.validate()?;
        Ok(Self { three_d, character })
    }
}

fn to_state(walk: &WalkState) -> CharacterState {
    CharacterState {
        vertical_speed: walk.vertical_speed,
        grounded: walk.grounded,
        crouched: walk.crouched,
        jump_held: walk.jump_held,
        settled: walk.settled,
        floor: walk.floor,
        ground_velocity: walk.ride.map_or(Vec3::ZERO, |(_, v)| v),
        blown: walk.blown,
        moving: walk.moving,
        effort: walk.effort,
        winded: walk.winded,
        load: walk.load[0],
        load_volume: walk.load[1],
        laden: walk.laden,
        push: walk.push,
        climb: walk.climb.map(|c| Climb {
            kind: KINDS.get(usize::from(c.kind)).copied().unwrap_or_default(),
            normal: Vec3::new(c.normal[0], 0.0, c.normal[1]),
            top: c.span[0],
            low: c.span[1],
            drift: c.drift,
            left: c.left,
        }),
        ground: None,
    }
}

fn from_state(state: &CharacterState, ride: Option<(u32, Vec3)>) -> WalkState {
    WalkState {
        vertical_speed: state.vertical_speed,
        grounded: state.grounded,
        crouched: state.crouched,
        jump_held: state.jump_held,
        settled: state.settled,
        floor: state.floor,
        ride,
        blown: state.blown,
        moving: state.moving,
        effort: state.effort,
        winded: state.winded,
        load: [state.load, state.load_volume],
        laden: state.laden,
        push: state.push,
        climb: state.climb.map(|c| WalkClimb {
            kind: KINDS.iter().position(|k| *k == c.kind).unwrap_or(0) as u8,
            normal: [c.normal.x, c.normal.z],
            span: [c.top, c.low],
            drift: c.drift,
            left: c.left,
        }),
    }
}

/// Rang réseau de ce qu'un corps tient.
const KINDS: [ClimbKind; 4] = [
    ClimbKind::Wall,
    ClimbKind::Ladder,
    ClimbKind::Pole,
    ClimbKind::Ledge,
];

/// Entrée du réseau → intention. Plan réseau (X, −Z) en 3D, (X, Y) en 2D.
fn intent(input: MoveInput, speed: f32, three_d: bool) -> CharacterInput {
    let d = input.direction() * speed;
    CharacterInput {
        wish: if three_d {
            Vec3::new(d.x, 0.0, -d.y)
        } else {
            Vec3::new(d.x, d.y, 0.0)
        },
        jump: input.pressed(BUTTON_WALK_JUMP),
        crouch: input.pressed(BUTTON_WALK_CROUCH),
        sprint: input.pressed(BUTTON_WALK_SPRINT),
        ..CharacterInput::default()
    }
}

/// Le même personnage, avec la pesanteur du lieu, à l'abri du vent (intérieur d'un vaisseau,
/// phase 170).
fn weighed(
    config: &CharacterConfig,
    zones: &se_physics::GravityZones,
    feet: glam::DVec3,
) -> CharacterConfig {
    match zones.at(feet) {
        Some(gravity) => CharacterConfig {
            gravity: gravity.max(0.1),
            wind_area: 0.0,
            ..*config
        },
        None => CharacterConfig {
            gravity: config.gravity.max(0.1),
            ..*config
        },
    }
}

/// Air autour d'un marcheur. Le vent moyen, sans rafales, comme pour les véhicules conduits :
/// le client prédit alors le même pas que le serveur.
fn air_at(wind: Option<&WindField>, config: &CharacterConfig, feet: Vec3, crouched: bool) -> Vec3 {
    wind.filter(|w| !w.is_calm() && config.wind_area > 0.0)
        .map_or(Vec3::ZERO, |w| {
            w.mean_at(feet + Vec3::Y * config.wind_height(crouched))
        })
}

/// Position 3D (pieds) d'une pose réseau, au `f32` près : visée, arrivée, sondage du sol, vent.
/// La marche elle-même part de [`NetPose::feet`].
fn feet_of(pose: &NetPose) -> Vec3 {
    let p = pose.transform.translation;
    Vec3::new(p.x, pose.height, -p.y)
}

/// En 3D, le personnage regarde où il va. Réaliste, il tourne à la vitesse d'une personne et
/// avance dans la direction de son corps.
fn face(
    pose: &mut NetPose,
    wanted: &mut CharacterInput,
    config: Option<&CharacterConfig>,
    state: &CharacterState,
    dt: f32,
) {
    let yaw = |way: Vec3| (-way.x).atan2(-way.z);
    // Accroché, il fait face à la paroi.
    if let Some(climb) = state.climb {
        pose.transform.rotation = yaw(-climb.normal);
        return;
    }
    if wanted.wish == Vec3::ZERO {
        return;
    }
    if config.is_some_and(|c| c.motion == CharacterMotion::Realistic) {
        let from = Quat::from_rotation_y(pose.transform.rotation) * Vec3::NEG_Z;
        let speed = state.moving.length();
        let way = turn_toward(from, wanted.wish, Vec3::Y, speed, dt);
        wanted.facing = Some(way);
        pose.transform.rotation = yaw(way);
    } else {
        pose.transform.rotation = yaw(wanted.wish);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_overrides_defaults_and_explains_mistakes() {
        let c = WalkConfig::from_section(None, true).unwrap();
        assert_eq!(c.character, CharacterConfig::default());
        let side = serde_json::json!({ "view": "side", "jump_height": 3.0 });
        let c = WalkConfig::from_section(Some(&side), false).unwrap();
        assert_eq!(c.character.view, CharacterView::Side);
        assert_eq!((c.character.jump_height, c.character.height), (3.0, 1.0));
        let e =
            WalkConfig::from_section(Some(&serde_json::json!({ "size": 3 })), true).unwrap_err();
        assert!(e.contains("step_height"), "{e}");
        let e = WalkConfig::from_section(Some(&serde_json::json!({ "height": 0.2 })), true)
            .unwrap_err();
        assert!(e.contains("height"), "{e}");
    }
}
