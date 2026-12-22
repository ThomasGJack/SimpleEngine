//! Aides du joueur : ses réglages, ce que le jeu lui montre, et la visée corrigée.

use std::time::Duration;

use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;
use se_input::{Axis, Binding, InputAssist, InputMap};

use crate::aim_help;

/// Aides aux commandes du joueur (ressource du monde). L'écran `options.assist`, l'IA et le jeu
/// changent `settings` ; le client l'applique aux commandes et la garde dans le dossier du joueur.
#[derive(Resource, Debug, Clone, Default, PartialEq)]
pub struct PlayerAssist {
    /// Réglages.
    pub settings: InputAssist,
    /// Commandes à une main réparties en deux jeux : ce qu'il faut montrer.
    pub sets: Option<CommandSets>,
    /// Actions qui n'ont pas trouvé de place pour une seule main.
    pub left_out: Vec<String>,
}

/// Deux jeux de commandes pour une seule main.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSets {
    /// Touches qui passent de l'un à l'autre.
    pub switch: String,
    /// Le second est actif.
    pub second: bool,
}

/// Mots des actions qu'on tient d'habitude, et de celles qu'on martèle.
const HOLDS: &[&str] = &[
    "sprint",
    "run",
    "courir",
    "aim",
    "viser",
    "crouch",
    "accroupi",
    "block",
    "parer",
    "zoom",
    "throttle",
    "sneak",
    "guard",
];
const REPEATS: &[&str] = &[
    "fire", "shoot", "tirer", "tir", "attack", "attaque", "hit", "frapper", "mine", "miner",
    "chop", "couper", "gather", "cueillir",
];

fn matching(actions: &[String], words: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = actions
        .iter()
        .filter(|a| {
            a.to_lowercase()
                .split(['_', '-', ' ', '.'])
                .any(|part| words.contains(&part))
        })
        .cloned()
        .collect();
    out.sort();
    out.dedup();
    out
}

/// Actions d'un jeu qui gagnent à basculer d'un appui (courir, viser, s'accroupir…).
#[must_use]
pub fn hold_actions(actions: &[String]) -> Vec<String> {
    matching(actions, HOLDS)
}

/// Actions d'un jeu qui gagnent à se répéter toutes seules (tirer, frapper, couper…).
#[must_use]
pub fn repeat_actions(actions: &[String]) -> Vec<String> {
    matching(actions, REPEATS)
}

/// Durée de jeu pour `elapsed` secondes réelles, selon la vitesse choisie par le joueur.
/// Réservé au jeu en solo : en ligne, le temps est celui du serveur.
#[must_use]
pub fn game_time(world: &World, elapsed: Duration) -> Duration {
    let speed = world
        .get_resource::<PlayerAssist>()
        .map_or(1.0, |a| a.settings.game_speed);
    if speed >= 1.0 {
        elapsed
    } else {
        elapsed.mul_f32(speed.max(0.1))
    }
}

/// Sens de visée d'une action, d'après ses touches : souris ou stick droit.
/// (`true` : horizontal, `true` : droite ou haut)
fn look_axis(map: &InputMap, context: Option<&str>, action: &str) -> Option<(bool, bool)> {
    let local = map.bindings_in(context, action);
    let bindings = if local.is_empty() {
        map.bindings_in(None, action)
    } else {
        local
    };
    bindings.iter().find_map(|b| match b {
        Binding::MouseAxis {
            horizontal,
            positive,
        } => Some((*horizontal, *positive)),
        Binding::PadAxis { axis, positive } => match axis {
            Axis::RightStickX => Some((true, *positive)),
            Axis::RightStickY => Some((false, *positive)),
            _ => None,
        },
        _ => None,
    })
}

/// Mouvements de visée d'une image, corrigés par l'aide à la visée du joueur `player`.
/// `moves` : mouvement de chaque action (degrés). Renvoie ce qu'il faut ajouter à certaines
/// d'entre elles (`None` : pas d'aide, pas de cible, ou le jeu ne vise pas). `map` est la carte
/// du joueur, avant toute disposition à une main : elle dit quelles actions visent.
#[must_use]
pub fn aim_moves(
    world: &World,
    map: &InputMap,
    context: Option<&str>,
    player: u8,
    moves: &[(String, f32)],
    dt: f32,
) -> Option<Vec<(String, f32)>> {
    let strength = world
        .get_resource::<PlayerAssist>()
        .map_or(0.0, |a| a.settings.aim_assist);
    if strength <= 0.0 {
        return None;
    }
    // Pour chaque axe, l'action qui va vers le négatif et celle qui va vers le positif.
    let mut actions: [[Option<&str>; 2]; 2] = [[None; 2]; 2];
    let mut motion = [0.0f32; 2];
    for (name, amount) in moves {
        let Some((horizontal, positive)) = look_axis(map, context, name) else {
            continue;
        };
        let axis = usize::from(!horizontal);
        motion[axis] += if positive { *amount } else { -*amount };
        actions[axis][usize::from(positive)].get_or_insert(name.as_str());
    }
    if actions.iter().flatten().all(Option::is_none) {
        return None;
    }
    let wanted = aim_help(world, player, strength)?.apply(motion, strength, dt);
    let mut out = Vec::new();
    for axis in 0..2 {
        let change = wanted[axis] - motion[axis];
        // L'action opposée se soustrait : un mouvement négatif s'ajoute à l'autre sens.
        if change != 0.0
            && let Some(name) = actions[axis][usize::from(change > 0.0)]
        {
            out.push((name.to_owned(), change.abs()));
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use se_ecs::{AimTarget, Camera3d, Transform3d};

    use super::*;

    fn map() -> InputMap {
        InputMap::from_toml_str(
            r#"
version = 2
[actions]
look_left = ["MouseAxis:X-", "PadAxis:RightStickX-"]
look_right = ["MouseAxis:X+", "PadAxis:RightStickX+"]
look_up = ["MouseAxis:Y+", "PadAxis:RightStickY+"]
look_down = ["MouseAxis:Y-", "PadAxis:RightStickY-"]
sprint = ["Key:ShiftLeft"]
fire_gun = ["Mouse:Left"]
"#,
            Path::new("test"),
        )
        .unwrap()
    }

    #[test]
    fn actions_to_hold_and_to_repeat_are_found_by_name() {
        let actions: Vec<String> = map().actions().map(str::to_owned).collect();
        assert_eq!(hold_actions(&actions), ["sprint"]);
        assert_eq!(repeat_actions(&actions), ["fire_gun"]);
    }

    #[test]
    fn the_game_slows_down_only_when_asked() {
        let mut world = World::new();
        let second = Duration::from_secs(1);
        assert_eq!(game_time(&world, second), second);
        let mut assist = PlayerAssist::default();
        assist.settings.game_speed = 0.5;
        world.insert_resource(assist);
        assert_eq!(game_time(&world, second), Duration::from_millis(500));
    }

    #[test]
    fn aim_moves_go_to_the_target_through_the_look_actions() {
        let mut world = World::new();
        world.spawn((Camera3d::default(), Transform3d::default()));
        let mut at = Transform3d::default();
        // Un peu à droite et devant (-Z).
        at.translation = glam::Vec3::new(1.0, 0.0, -10.0);
        world.spawn((AimTarget::default(), at));
        let moves = [
            ("look_left".to_owned(), 0.0),
            ("look_right".to_owned(), 0.5),
            ("sprint".to_owned(), 0.0),
        ];
        assert_eq!(aim_moves(&world, &map(), None, 1, &moves, 0.02), None);
        let mut assist = PlayerAssist::default();
        assist.settings.aim_assist = 0.5;
        world.insert_resource(assist);
        let more = aim_moves(&world, &map(), None, 1, &moves, 0.02).unwrap();
        assert_eq!(more.len(), 1);
        assert_eq!(more[0].0, "look_right");
        assert!(more[0].1 > 0.1);
    }
}
