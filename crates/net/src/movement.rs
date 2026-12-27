//! Composants réseau et déplacement partagé serveur / client (prédiction).
//!
//! Le serveur applique une règle de déplacement (autorité) et le client la rejoue pour
//! prédire, avec les mêmes entrées et le même pas fixe, donc le même résultat : celle de
//! [`crate::walk`] quand elle est branchée, sinon [`apply_input`] (monde sans obstacle).

use crate::interpolation::NetPose;
use glam::{Vec2, Vec3};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_ecs::{EntityId, Transform, Transform3d};

/// Vitesse de déplacement d'un joueur, en mètres par seconde.
pub const DEFAULT_PLAYER_SPEED: f32 = 4.0;

/// Identifiant réseau d'une entité répliquée (attribué par le serveur, jamais réutilisé).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NetId(pub u32);

/// Marque une entité du serveur comme répliquée vers les clients.
///
/// Seuls les composants listés dans le [`crate::ReplicationRegistry`] sont envoyés.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Replicated;

/// Marque une entité [`Replicated`] que tous les joueurs de sa couche connaissent, même très
/// loin d'elle : une voie ferrée longue de plusieurs kilomètres, par exemple. Elle est envoyée
/// avant le décor à celui qui arrive. À garder rare.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Everywhere;

/// Sur un joueur : il voit aussi ce qui se trouve autour de ce point du monde, en plus de ce qui
/// l'entoure. Un passager marche à l'écart, dans la cabine immobile de son vaisseau, et regarde
/// par le hublot (phase 170).
#[derive(Component, Debug, Clone, Copy, Default, PartialEq)]
pub struct AlsoSees(pub glam::DVec3);

/// Entité contrôlée par un joueur connecté (côté serveur).
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Player {
    /// Identifiant `renet2` de la connexion.
    pub client_id: u64,
    /// Nom choisi par le joueur.
    pub name: String,
}

/// Branche les joueurs sur les parties rejouables (phase 111) : leur composant [`Player`]
/// (non sauvegardé dans les scènes) est enregistré, et une relecture est refusée tant que des
/// joueurs sont connectés.
pub fn add_session_hooks(world: &mut World) {
    let mut hooks = world
        .get_resource_or_insert_with(se_core::SessionHooks::default)
        .clone();
    hooks.channel(
        "players",
        |world| {
            let mut query = world.query::<(&EntityId, &Player)>();
            let mut players: Vec<(u64, u64, String)> = query
                .iter(world)
                .map(|(id, p)| (id.0, p.client_id, p.name.clone()))
                .collect();
            players.sort_unstable();
            (!players.is_empty()).then(|| serde_json::json!(players))
        },
        |world, value| {
            let players: Option<Vec<(u64, u64, String)>> =
                serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
            let mut query = world.query_filtered::<Entity, With<Player>>();
            let current: Vec<Entity> = query.iter(world).collect();
            for entity in current {
                world.entity_mut(entity).remove::<Player>();
            }
            for (id, client_id, name) in players.unwrap_or_default() {
                let entity = se_ecs::find_entity(world, EntityId(id))
                    .ok_or_else(|| format!("joueur « {name} » : entité {id} introuvable"))?;
                world
                    .entity_mut(entity)
                    .insert((Player { client_id, name }, se_ecs::KeepWhenParentRemoved));
            }
            Ok(())
        },
    );
    hooks.busy("joueurs", |world| {
        // `NetId` : un vrai joueur, pas celui d'une partie rejouée.
        let mut query = world.query_filtered::<(), (With<Player>, With<NetId>)>();
        let count = query.iter(world).count();
        (count > 0).then(|| format!("{count} joueur(s) connecté(s)"))
    });
    world.insert_resource(hooks);
}

/// Entrée de déplacement d'un tick : chaque axe vaut -1, 0 ou 1, plus 8 boutons.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MoveInput {
    /// Axe horizontal (droite = 1).
    pub x: i8,
    /// Axe vertical (haut = 1, Y vers le haut).
    pub y: i8,
    /// Boutons tenus (phase 30), un bit chacun. Le réseau ne les interprète pas : leur
    /// sens est donné par le gameplay (ex. `se_vehicle` : monter / descendre, frein à main,
    /// galop, gaz de l'avion…). 0 = aucun bouton.
    pub buttons: u8,
    /// Lacet du regard, en 1/256 de tour vers la gauche : à pied, `x` et `y` sont mesurés
    /// depuis lui. 0 = axes du monde. Un véhicule n'en tient pas compte.
    #[serde(default)]
    pub turn: i8,
    /// Avertisseur tenu : au volant, les huit boutons ont tous déjà un rôle.
    #[serde(default)]
    pub horn: bool,
}

impl MoveInput {
    /// Entrée bornée à [-1, 1] sur chaque axe, sans bouton.
    #[must_use]
    pub fn new(x: i8, y: i8) -> Self {
        Self {
            x: x.clamp(-1, 1),
            y: y.clamp(-1, 1),
            buttons: 0,
            turn: 0,
            horn: false,
        }
    }

    /// La même entrée, mesurée depuis un regard tourné de `yaw` degrés vers la gauche.
    #[must_use]
    pub fn facing(self, yaw: f32) -> Self {
        let steps = if yaw.is_finite() {
            (yaw / 360.0).rem_euclid(1.0) * 256.0
        } else {
            0.0
        };
        // 0 à 256 ramené sur un octet signé : 192/256 à gauche, c'est 64/256 à droite.
        let turn = (steps.round() as u16 % 256) as u8;
        Self {
            turn: i8::from_le_bytes([turn]),
            ..self
        }
    }

    /// La même entrée avec les boutons `buttons` tenus.
    #[must_use]
    pub fn with_buttons(self, buttons: u8) -> Self {
        Self { buttons, ..self }
    }

    /// La même entrée, l'avertisseur tenu ou non.
    #[must_use]
    pub fn with_horn(self, horn: bool) -> Self {
        Self { horn, ..self }
    }

    /// `true` si tous les bits de `button` sont tenus.
    #[must_use]
    pub fn pressed(self, button: u8) -> bool {
        button != 0 && self.buttons & button == button
    }

    /// Direction normalisée dans le monde (diagonale à la même vitesse qu'un axe).
    #[must_use]
    pub fn direction(self) -> Vec2 {
        let own = Vec2::new(f32::from(self.x), f32::from(self.y)).normalize_or_zero();
        if self.turn == 0 {
            return own;
        }
        let angle = f32::from(self.turn) * std::f32::consts::TAU / 256.0;
        Vec2::from_angle(angle).rotate(own)
    }
}

/// Applique une entrée pendant `dt` secondes à `speed` m/s.
#[must_use]
pub fn apply_input(transform: Transform, input: MoveInput, dt: f32, speed: f32) -> Transform {
    let mut next = transform;
    next.translation += input.direction() * speed * dt;
    next
}

/// Comme [`apply_input`], et tourne l'entité vers sa direction de marche (lacet du plan,
/// voir [`yaw_towards`]) : utilisé en 3D, où les personnages regardent où ils vont.
#[must_use]
pub fn apply_input_facing(
    transform: Transform,
    input: MoveInput,
    dt: f32,
    speed: f32,
) -> Transform {
    let mut next = apply_input(transform, input, dt, speed);
    let direction = input.direction();
    if direction != Vec2::ZERO {
        next.rotation = yaw_towards(direction);
    }
    next
}

/// Déplacement 3D sans obstacle : un pas de `speed × dt` vers la direction de l'entrée, regard
/// compris ([`apply_input_facing`]), aussi précis à 100 km du centre que près de lui.
#[must_use]
pub fn walk_freely(mut pose: NetPose, input: MoveInput, dt: f32, speed: f32) -> NetPose {
    let still = Transform {
        translation: Vec2::ZERO,
        ..pose.transform
    };
    let step = apply_input_facing(still, input, dt, speed);
    pose.transform.rotation = step.rotation;
    pose.shift(step.translation.extend(0.0));
    pose
}

/// Lacet (rad) qui oriente l'avant d'un modèle 3D (−Z) vers `direction`, exprimée dans le
/// plan au sol (X, −Z) : (0, 1) = vers −Z → 0 ; (1, 0) = vers +X → −π/2.
#[must_use]
pub fn yaw_towards(direction: Vec2) -> f32 {
    (-direction.x).atan2(direction.y)
}

/// Projection au sol d'un [`Transform3d`] : `translation` = (X, −Z), `rotation` = lacet (rad).
///
/// C'est dans ce plan que tournent l'AOI, la prédiction et les instantanés ; la hauteur (Y)
/// voyage à côté. « Haut » sur la manette fait avancer vers −Z, l'avant des modèles.
#[must_use]
pub fn plane_of(t: &Transform3d) -> (Transform, f32) {
    let plane = Transform {
        translation: Vec2::new(t.translation.x, -t.translation.z),
        rotation: t.rotation.y.to_radians(),
        ..Transform::IDENTITY
    };
    (plane, t.translation.y)
}

/// Inverse de [`plane_of`] : applique la position au sol, la hauteur et le lacet à `base`
/// (les rotations X / Z et l'échelle de `base` sont gardées).
#[must_use]
pub fn from_plane(base: &Transform3d, plane: &Transform, height: f32) -> Transform3d {
    let mut out = *base;
    out.fine = Vec3::ZERO;
    out.translation = Vec3::new(plane.translation.x, height, -plane.translation.y);
    out.rotation.y = plane.rotation.to_degrees();
    out
}

/// Teinte distincte pour le joueur n° `index` (sprites des joueurs).
#[must_use]
pub fn player_color(index: u64) -> [f32; 4] {
    const PALETTE: [[f32; 4]; 8] = [
        [1.0, 0.55, 0.2, 1.0],
        [0.35, 0.75, 1.0, 1.0],
        [0.5, 1.0, 0.45, 1.0],
        [1.0, 0.45, 0.75, 1.0],
        [1.0, 0.9, 0.3, 1.0],
        [0.7, 0.5, 1.0, 1.0],
        [0.3, 1.0, 0.9, 1.0],
        [1.0, 1.0, 1.0, 1.0],
    ];
    PALETTE[(index % PALETTE.len() as u64) as usize]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagonal_is_normalized_and_input_clamped() {
        let t = apply_input(Transform::IDENTITY, MoveInput::new(5, 5), 1.0, 4.0);
        assert!((t.translation.length() - 4.0).abs() < 1e-5);
        assert_eq!(MoveInput::new(-9, 0).x, -1);
        let still = apply_input(Transform::from_xy(1.0, 2.0), MoveInput::default(), 1.0, 4.0);
        assert_eq!(still.translation, Vec2::new(1.0, 2.0));
    }

    #[test]
    fn a_turned_look_turns_the_walk_not_the_speed() {
        let ahead = MoveInput::new(0, 1);
        assert_eq!(ahead.facing(0.0), ahead);
        // Un quart de tour à gauche : « avancer » va vers −X ; à droite, vers +X.
        let left = ahead.facing(90.0).direction();
        assert!((left - Vec2::NEG_X).length() < 1e-5, "{left}");
        let right = ahead.facing(-90.0).direction();
        assert!((right - Vec2::X).length() < 1e-5, "{right}");
        for yaw in [-720.0, -179.9, 33.0, 180.0, 1e9, f32::NAN] {
            let d = MoveInput::new(1, 1).facing(yaw).direction();
            assert!((d.length() - 1.0).abs() < 1e-5, "{yaw} : {d}");
        }
    }

    #[test]
    fn plane_round_trip_and_facing() {
        let t3 = Transform3d {
            translation: Vec3::new(3.0, 1.5, -7.0),
            rotation: Vec3::new(10.0, 90.0, 0.0),
            scale: Vec3::splat(2.0),
            ..Transform3d::IDENTITY
        };
        let (plane, height) = plane_of(&t3);
        assert_eq!(plane.translation, Vec2::new(3.0, 7.0));
        assert_eq!(height, 1.5);
        let back = from_plane(&t3, &plane, height);
        assert!((back.translation - t3.translation).length() < 1e-5);
        assert!((back.rotation - t3.rotation).length() < 1e-3);
        // Marcher vers +X : l'avant du modèle (−Z tourné du lacet) pointe vers +X.
        let moved = apply_input_facing(plane, MoveInput::new(1, 0), 1.0, 4.0);
        let facing = from_plane(&t3, &moved, height);
        let forward = Transform3d {
            rotation: Vec3::new(0.0, facing.rotation.y, 0.0),
            ..Transform3d::IDENTITY
        }
        .forward();
        assert!((forward - Vec3::X).length() < 1e-4, "{forward}");
        assert!((facing.translation.x - 7.0).abs() < 1e-5);
    }
}
