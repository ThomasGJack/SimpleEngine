//! Priorité par **importance** (phase 35) : quand le budget d'un client ne permet pas
//! d'envoyer toutes les entités qui ont changé, on envoie d'abord celles qui comptent.
//!
//! Chaque entité connue d'un client accumule de la priorité à chaque tick où elle a
//! changé sans être envoyée :
//!
//! ```text
//! gain = importance × proximité(distance) × (1 + erreur)
//! ```
//!
//! - **importance** : joueurs > PNJ > décor ([`IMPORTANCE_PLAYER`], [`IMPORTANCE_NPC`],
//!   [`IMPORTANCE_DECOR`]), ou valeur imposée par le composant [`NetImportance`] (réglable
//!   par l'IA avec `set_component`) ;
//! - **proximité** : `1 / (1 + (d / NEAR_DISTANCE)²)`, les proches d'abord ;
//! - **erreur** : écart (m) entre la dernière position envoyée et la position actuelle :
//!   un **changement récent** important passe devant ;
//! - l'accumulation donne le **temps depuis le dernier envoi** : une entité lointaine finit
//!   toujours par passer. La priorité retombe à 0 quand l'entité est envoyée.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Importance par défaut d'un joueur (ou d'un bot).
pub const IMPORTANCE_PLAYER: f32 = 4.0;
/// Importance par défaut d'une entité qui bouge (PNJ, véhicule…).
pub const IMPORTANCE_NPC: f32 = 2.0;
/// Importance par défaut d'une entité immobile depuis longtemps (décor).
pub const IMPORTANCE_DECOR: f32 = 1.0;
/// Distance (m) à laquelle la proximité vaut 1/2.
pub const NEAR_DISTANCE: f32 = 15.0;
/// Ticks sans mouvement après lesquels une entité (non joueur) devient du décor.
pub const DECOR_AFTER_TICKS: u32 = 100;

/// Importance réseau imposée à une entité (remplace le choix automatique joueur / PNJ /
/// décor). `{"NetImportance": 8.0}` dans une scène ou via `set_component`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NetImportance(pub f32);

/// Importance automatique : joueur, sinon PNJ s'il a bougé récemment, sinon décor.
#[must_use]
pub fn default_importance(is_player: bool, ticks_since_move: u32) -> f32 {
    if is_player {
        IMPORTANCE_PLAYER
    } else if ticks_since_move < DECOR_AFTER_TICKS {
        IMPORTANCE_NPC
    } else {
        IMPORTANCE_DECOR
    }
}

/// Priorité gagnée en un tick par une entité changée et non envoyée.
#[must_use]
pub fn priority_gain(importance: f32, distance: f32, error: f32) -> f32 {
    let near = distance / NEAR_DISTANCE;
    importance.max(0.0) / (1.0 + near * near) * (1.0 + error.clamp(0.0, 50.0))
}

/// Comme [`priority_gain`], avec le carré de la distance (sans racine carrée, phase 100).
#[must_use]
pub fn priority_gain_sq(importance: f32, distance_sq: f32, error: f32) -> f32 {
    importance.max(0.0) / (1.0 + distance_sq / (NEAR_DISTANCE * NEAR_DISTANCE))
        * (1.0 + error.clamp(0.0, 50.0))
}

/// Garde les `keep` candidats `(priorité, id)` les plus prioritaires (ordre décroissant,
/// égalités départagées par l'id), en O(n).
pub fn keep_most_important(candidates: &mut Vec<(f32, u32)>, keep: usize) {
    let order = |a: &(f32, u32), b: &(f32, u32)| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1));
    if candidates.len() > keep {
        candidates.select_nth_unstable_by(keep, order);
        candidates.truncate(keep);
    }
    candidates.sort_by(order);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn players_then_near_then_changed() {
        assert!(
            priority_gain(IMPORTANCE_PLAYER, 10.0, 0.2) > priority_gain(IMPORTANCE_NPC, 10.0, 0.2)
        );
        assert!(priority_gain(IMPORTANCE_NPC, 5.0, 0.2) > priority_gain(IMPORTANCE_NPC, 40.0, 0.2));
        assert!(
            priority_gain(IMPORTANCE_DECOR, 30.0, 3.0) > priority_gain(IMPORTANCE_DECOR, 30.0, 0.0)
        );
        assert_eq!(default_importance(true, 1000), IMPORTANCE_PLAYER);
        assert_eq!(default_importance(false, 3), IMPORTANCE_NPC);
        assert_eq!(default_importance(false, 1000), IMPORTANCE_DECOR);
        let mut c = vec![(1.0, 5), (9.0, 2), (3.0, 7), (9.0, 1), (0.5, 3)];
        keep_most_important(&mut c, 3);
        assert_eq!(c, vec![(9.0, 1), (9.0, 2), (3.0, 7)]);
        let (a, b) = (
            priority_gain(2.0, 12.0, 0.5),
            priority_gain_sq(2.0, 144.0, 0.5),
        );
        assert!((a - b).abs() < 1e-5, "{a} {b}");
    }

    #[test]
    fn far_entity_is_eventually_sent() {
        // Une entité lointaine accumule : elle dépasse une proche fraîchement envoyée.
        let near_gain = priority_gain(IMPORTANCE_PLAYER, 2.0, 0.2);
        let far_gain = priority_gain(IMPORTANCE_PLAYER, 60.0, 0.2);
        let ticks = (near_gain / far_gain).ceil() as u32 + 1;
        assert!(far_gain * ticks as f32 > near_gain);
        assert!(ticks < 40, "{ticks} ticks");
    }
}
