//! Lien entre les écrans du jeu (`course_*.seui`) et la partie : les boutons agissent sur la
//! partie, et l'écran affiché suit son étape. L'IA qui lance une course par MCP voit donc
//! les mêmes écrans que le joueur.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_ui::{FlowEvent, UiFlow, UiValue};

use crate::project::DIFFICULTY_LABELS;
use crate::settings::{Difficulty, RaceGame, RaceMode};
use crate::state::{Phase, RaceState};
use crate::systems::{race_game, return_to_menu, start_race};

/// Écrans du jeu : menu, affichage en course, pause, résultats.
pub const SCREENS: [&str; 4] = [
    "course_menu",
    "course_hud",
    "course_pause",
    "course_resultats",
];

/// Traite les boutons et réglages des écrans. Rend les erreurs à montrer dans la console.
pub fn handle_events(world: &mut World, events: &[FlowEvent]) -> Vec<String> {
    let mut errors = Vec::new();
    let Some((entity, _)) = race_game(world) else {
        return errors;
    };
    for event in events {
        let result = match event {
            FlowEvent::Changed { key, value } => {
                change(world, entity, key, value);
                Ok(())
            }
            FlowEvent::Action { action, .. } => match action.as_str() {
                "race.start" => start_race(world).and_then(|()| show(world, "course_hud")),
                "race.menu" => return_to_menu(world),
                _ => Ok(()),
            },
            _ => Ok(()),
        };
        errors.extend(result.err());
    }
    errors
}

/// Ouvre `screen` à la place des écrans ouverts, si l'UI est chargée.
fn show(world: &mut World, screen: &str) -> Result<(), String> {
    match world.get_non_send_mut::<UiFlow>() {
        Some(mut flow) if flow.screens().iter().any(|s| s == screen) => {
            flow.reset(screen).map_err(|e| e.to_string())
        }
        _ => Ok(()),
    }
}

/// Réglage du menu.
fn change(world: &mut World, entity: Entity, key: &str, value: &UiValue) {
    let UiValue::Text(label) = value else { return };
    let Some(mut game) = world.get_mut::<RaceGame>(entity) else {
        return;
    };
    match key {
        "race.laps" => {
            if let Some(laps) = label.split(' ').next().and_then(|n| n.parse().ok())
                && game.laps != laps
            {
                game.laps = laps;
            }
        }
        "race.difficulty" => {
            let found = DIFFICULTY_LABELS.iter().find(|d| d.1 == label);
            if let Some(difficulty) = found.and_then(|d| Difficulty::parse(d.0).ok())
                && game.difficulty != difficulty
            {
                game.difficulty = difficulty;
                // Le réglage exact de l'essai valait pour l'ancienne difficulté.
                game.skill = None;
            }
        }
        _ => {}
    }
}

/// Affiche l'écran de l'étape en cours, et suspend la partie sous le menu de pause.
/// À appeler à chaque image, avant l'UI.
///
/// # Errors
/// Écran impossible à ouvrir.
pub fn follow_phase(world: &mut World) -> Result<(), String> {
    let Some((entity, game)) = race_game(world) else {
        // Le jeu de voiture a quitté la scène : ses écrans aussi.
        if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
            for screen in SCREENS {
                while flow.close(screen) {}
            }
        }
        return Ok(());
    };
    let phase = match world.get::<RaceState>(entity) {
        Some(state) => state.phase,
        None if game.mode == RaceMode::FreeRoam => Phase::Racing,
        None => Phase::Menu,
    };
    let Some(mut flow) = world.remove_non_send::<UiFlow>() else {
        return Ok(());
    };
    let current = flow.current().unwrap_or_default().to_owned();
    let wanted = match phase {
        Phase::Menu => "course_menu",
        Phase::Countdown | Phase::Racing => "course_hud",
        Phase::Finished => "course_resultats",
    };
    // Un écran ouvert depuis la pause (vie privée, options…) ne relance pas la course.
    let paused = flow.stack().iter().any(|s| s == "course_pause");
    // Un écran ajouté par le créateur du jeu (options, garage…) reste ouvert.
    let ours = current.is_empty() || SCREENS.contains(&current.as_str());
    let keep = current == wanted || (paused && wanted == "course_hud") || !ours;
    let result = if keep || !flow.screens().iter().any(|s| s == wanted) {
        Ok(())
    } else {
        flow.reset(wanted).map_err(|e| e.to_string())
    };
    if wanted == "course_menu" {
        sync_menu(&mut flow, &game);
    }
    world.insert_non_send(flow);
    if let Some(mut state) = world.get_mut::<RaceState>(entity)
        && state.paused != paused
    {
        state.paused = paused;
    }
    result
}

/// Les choix du menu suivent les réglages du jeu, même changés par l'IA ou dans l'éditeur.
fn sync_menu(flow: &mut UiFlow, game: &RaceGame) {
    let difficulty = DIFFICULTY_LABELS
        .iter()
        .find(|d| d.0 == game.difficulty.name())
        .map_or("", |d| d.1);
    for (key, label) in [
        ("race.laps", crate::project::lap_label(game.laps)),
        ("race.difficulty", difficulty.to_owned()),
    ] {
        // Choix absent du menu (contre-la-montre, menu refait à la main) : rien à suivre.
        let wanted = UiValue::Text(label);
        if flow.value(key).is_ok_and(|v| v != wanted) {
            let _ = flow.set_value(key, wanted);
        }
    }
}
