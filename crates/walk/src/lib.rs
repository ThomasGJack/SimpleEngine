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

use glam::Vec3;
use se_net::{BUTTON_WALK_CROUCH, BUTTON_WALK_JUMP, MoveInput, NetPose, WalkState};
use se_physics::{CharacterConfig, CharacterInput, CharacterState, CharacterView};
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
    }
}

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
    }
}

/// Le même personnage, avec la pesanteur du lieu (intérieur d'un vaisseau, phase 170).
fn weighed(
    config: &CharacterConfig,
    zones: &se_physics::GravityZones,
    feet: glam::DVec3,
) -> CharacterConfig {
    CharacterConfig {
        gravity: zones.at(feet).unwrap_or(config.gravity).max(0.1),
        ..*config
    }
}

/// Position 3D (pieds) d'une pose réseau, au `f32` près : visée, arrivée, sondage du sol. La
/// marche elle-même part de [`NetPose::feet`].
fn feet_of(pose: &NetPose) -> Vec3 {
    let p = pose.transform.translation;
    Vec3::new(p.x, pose.height, -p.y)
}

/// En 3D, le personnage regarde où il va.
fn face(pose: &mut NetPose, input: MoveInput) {
    let direction = input.direction();
    if direction != glam::Vec2::ZERO {
        pose.transform.rotation = se_net::yaw_towards(direction);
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
