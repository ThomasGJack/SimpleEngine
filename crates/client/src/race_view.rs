//! Jeu de voiture (phase 171) : écrans du jeu qui suivent la partie, avec ou sans fenêtre.
//!
//! Les règles et les écrans viennent de `se_race` ; ce module les relie à l'UI du client. En
//! headless et dans les captures de l'IA, les écrans sont chargés sans fenêtre : l'IA clique
//! sur « Jouer » et voit le compteur comme un joueur.

use std::path::Path;

use bevy_ecs::world::World;
use glam::Vec2;
use se_ecs::ComponentRegistry;
use se_ui::{FlowEvent, UiFlow, UiInput};

use crate::game_ui::{self, GameUi, UI_DIR};

/// `true` si la scène est un jeu de voiture dont les écrans existent.
fn has_race_screens(world: &mut World, assets: &Path) -> bool {
    se_race::systems::race_game(world).is_some() && assets.join(UI_DIR).is_dir()
}

/// Charge l'UI d'un jeu de voiture créé pendant que le client tourne.
pub fn ensure_ui(ui: &mut Option<GameUi>, world: &mut World, assets: &Path) -> Vec<String> {
    if ui.is_some() || !has_race_screens(world, assets) {
        return Vec::new();
    }
    let (loaded, messages) = GameUi::attach(world, assets);
    *ui = loaded;
    messages
}

/// Applique les événements des écrans à la partie, puis ouvre l'écran de son étape. Rend les
/// erreurs à afficher.
pub fn after_ui(world: &mut World, events: &[FlowEvent]) -> Vec<String> {
    let mut errors = se_race::ui::handle_events(world, events);
    errors.extend(se_race::ui::follow_phase(world).err());
    errors
}

/// Une étape des écrans sans fenêtre : à appeler dans la boucle headless et avant chaque
/// capture (`size` : taille virtuelle, voir [`game_ui::ui_size`]). Ne fait rien hors d'un jeu de voiture.
pub fn headless_ui(
    world: &mut World,
    registry: &ComponentRegistry,
    assets: &Path,
    size: Vec2,
) -> Vec<String> {
    if world.get_non_send::<UiFlow>().is_none() {
        if !has_race_screens(world, assets) {
            return Vec::new();
        }
        let (loaded, messages) = game_ui::load_flow(world, assets, None);
        if !loaded {
            return messages;
        }
    }
    if se_race::systems::race_game(world).is_none() {
        return after_ui(world, &[]);
    }
    se_race::systems::refresh_view(world);
    se_script_api::ui::report_pending(world);
    let events = world
        .get_non_send_mut::<UiFlow>()
        .map(|mut flow| flow.take_events())
        .unwrap_or_default();
    let mut errors = after_ui(world, &events);
    game_ui::apply_bindings(world, registry);
    // Les textes liés viennent de changer de largeur : remise en page avant la capture.
    if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
        match flow.frame(&UiInput::default(), size) {
            Ok(events) => flow.push_events(events),
            Err(e) => errors.push(e.to_string()),
        }
    }
    errors
}
