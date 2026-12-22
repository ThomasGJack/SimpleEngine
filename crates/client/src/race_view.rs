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

#[cfg(test)]
mod tests {
    use super::*;
    use se_race::brief::Brief;
    use se_race::{RaceCar, RaceGame, project, start_race};
    use se_ui::UiValue;
    use se_vehicle::{Vehicle, VehicleState};

    fn player(world: &mut World) -> (String, String, VehicleState) {
        world
            .query::<(&RaceCar, &se_ecs::Model3d, &Vehicle, &VehicleState)>()
            .iter(world)
            .find(|(car, ..)| car.slot == 0)
            .map(|(_, m, v, s)| (m.model.clone(), v.type_name.clone(), *s))
            .unwrap()
    }

    #[test]
    fn the_menu_shows_the_chosen_car_turning() {
        let root = std::env::temp_dir().join(format!("se_garage_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let brief = Brief::from_text("course de 6 voitures en forêt, 1 tour");
        let built = project::build_project(&brief).unwrap();
        for (path, bytes) in built.files.iter().chain(&built.scene.files) {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, bytes).unwrap();
        }
        let mut engine = se_core::Engine::new(20.0).unwrap();
        se_race::install(&mut engine).unwrap();
        engine.load_scene(root.join(project::SCENE_FILE)).unwrap();
        assert!(game_ui::load_flow(&mut engine.world, &root, None).0);
        engine.run_ticks(1);
        assert!(after_ui(&mut engine.world, &[]).is_empty());

        // Sur place, elle montre tous ses côtés.
        let (model, style, first) = player(&mut engine.world);
        engine.run_ticks(20 * 6);
        let (_, _, later) = player(&mut engine.world);
        assert_eq!(first.position, later.position);
        let turned = (later.yaw - first.yaw).to_degrees().rem_euclid(360.0);
        assert!((80.0..110.0).contains(&turned), "{turned}");

        let game = se_race::systems::race_game(&mut engine.world).unwrap().1;
        let other = game
            .offered()
            .into_iter()
            .find(|c| c.style.name() != style)
            .unwrap();
        let text = |key: &str, value: &str| FlowEvent::Changed {
            key: key.to_owned(),
            value: UiValue::Text(value.to_owned()),
        };
        let click = |action: &str| FlowEvent::Action {
            action: action.to_owned(),
            screen: "course_menu".to_owned(),
            widget: None,
        };
        let events = [
            text("player.name", " Léa "),
            click(&format!("race.car:{}", other.name)),
            click("race.color:#1f5fd0"),
        ];
        assert!(after_ui(&mut engine.world, &events).is_empty());
        let (chosen, driven, _) = player(&mut engine.world);
        assert_ne!(chosen, model);
        assert_eq!(driven, other.style.name());
        assert!(root.join(&chosen).is_file(), "{chosen}");
        let first = |world: &mut World| {
            let game: RaceGame = se_race::systems::race_game(world).unwrap().1;
            game.cars[0].clone()
        };
        let car = first(&mut engine.world);
        assert_eq!((car.name.as_str(), car.color.as_str()), ("Léa", "#1f5fd0"));

        // Refus : la voiture reste, l'écran dit pourquoi.
        let shown = |world: &World| crate::menu_memory::text(world, se_race::garage::STATUS_KEY);
        assert_eq!(shown(&engine.world), "");
        after_ui(&mut engine.world, &[click("race.color:fluo")]);
        assert!(shown(&engine.world).contains("fluo"));
        assert_eq!(player(&mut engine.world).0, chosen);

        // Au départ, elle est droite sur la grille.
        start_race(&mut engine.world).unwrap();
        engine.run_ticks(2);
        let at = player(&mut engine.world).2;
        assert!((at.yaw - later.yaw).abs() > 0.1);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
