//! Composants réseau et déplacement partagé serveur / client (prédiction).
//!
//! [`apply_input`] est la **seule** règle de déplacement d'un joueur : le serveur l'applique
//! (autorité) et le client la rejoue pour prédire, avec les mêmes entrées et le même pas
//! fixe, donc le même résultat.

use bevy_ecs::component::Component;
use glam::Vec2;
use se_ecs::Transform;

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

/// Entité contrôlée par un joueur connecté (côté serveur).
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Player {
    /// Identifiant `renet2` de la connexion.
    pub client_id: u64,
    /// Nom choisi par le joueur.
    pub name: String,
}

/// Entrée de déplacement d'un tick : chaque axe vaut -1, 0 ou 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MoveInput {
    /// Axe horizontal (droite = 1).
    pub x: i8,
    /// Axe vertical (haut = 1, Y vers le haut).
    pub y: i8,
}

impl MoveInput {
    /// Entrée bornée à [-1, 1] sur chaque axe.
    #[must_use]
    pub fn new(x: i8, y: i8) -> Self {
        Self {
            x: x.clamp(-1, 1),
            y: y.clamp(-1, 1),
        }
    }

    /// Direction normalisée (diagonale à la même vitesse qu'un axe).
    #[must_use]
    pub fn direction(self) -> Vec2 {
        Vec2::new(f32::from(self.x), f32::from(self.y)).normalize_or_zero()
    }
}

/// Applique une entrée pendant `dt` secondes à `speed` m/s.
#[must_use]
pub fn apply_input(transform: Transform, input: MoveInput, dt: f32, speed: f32) -> Transform {
    let mut next = transform;
    next.translation += input.direction() * speed * dt;
    next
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
}
