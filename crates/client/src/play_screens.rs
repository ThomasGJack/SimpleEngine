//! Écrans que le moteur ouvre lui-même pendant la partie, si le jeu les a (`ui/<nom>.seui`) :
//!
//! - `joueurs` : tant que Tab (Select à la manette) est tenu, en ligne ;
//! - `pause` : Échap (Start à la manette), en ligne hors d'une course ;
//! - l'affichage de jeu (`hud`, ou le seul écran marqué `"hud": true`) : en ligne, hors d'une
//!   course, dès que le joueur est dans la partie ;
//! - `aide_touches` : une seule fois par joueur, au début de sa première partie ; un clic
//!   n'importe où, Échap ou Entrée la ferme.
//!
//! L'option `options.game.names` (noms au-dessus des joueurs) et l'aide déjà vue sont gardées dans
//! le dossier du joueur, fichier [`USER_FILE`].

use std::path::{Path, PathBuf};

use bevy_ecs::world::World;
use se_input::{InputDevice, InputMap};
use se_ui::{FlowEvent, UiFlow, UiValue};
use serde::{Deserialize, Serialize};

use crate::game_io::{INPUT_FILE, USER_INPUT_FILE};

/// Liste des joueurs, ouverte tant que sa touche est tenue.
pub const PLAYERS_SCREEN: &str = "joueurs";
/// Menu de pause.
pub const PAUSE_SCREEN: &str = "pause";
/// Touches du jeu, montrées à la première partie.
pub const HELP_SCREEN: &str = "aide_touches";
/// Option du joueur : noms au-dessus des autres joueurs.
pub const NAMES_OPTION: &str = "options.game.names";
/// Choix du joueur, dans son dossier de données.
pub const USER_FILE: &str = "interface_user.toml";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Choices {
    version: u32,
    /// Noms au-dessus des joueurs (absent : réglage du jeu).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    names: Option<bool>,
    /// L'écran [`HELP_SCREEN`] a déjà été montré.
    #[serde(default)]
    help_seen: bool,
}

impl Default for Choices {
    fn default() -> Self {
        Self {
            version: 1,
            names: None,
            help_seen: false,
        }
    }
}

/// Écrans ouverts par le moteur, et choix du joueur qui vont avec.
#[derive(Debug, Default)]
pub struct PlayScreens {
    file: Option<PathBuf>,
    choices: Choices,
    names_by_default: bool,
    /// L'affichage de jeu a déjà été ouvert : un script peut ensuite le fermer.
    hud_shown: bool,
    /// Touches du jeu, hors d'une course.
    keys: Option<InputMap>,
    /// Lignes pour la console.
    pub messages: Vec<String>,
}

/// Le jeu a l'écran `name`.
fn has(world: &World, name: &str) -> bool {
    world
        .get_non_send::<UiFlow>()
        .is_some_and(|flow| flow.doc(name).is_ok())
}

/// Le jeu a au moins un des écrans que le moteur ouvre lui-même.
#[must_use]
pub fn present(world: &World) -> bool {
    [PLAYERS_SCREEN, PAUSE_SCREEN, HELP_SCREEN]
        .iter()
        .any(|name| has(world, name))
        || world
            .get_non_send::<UiFlow>()
            .is_some_and(|flow| flow.main_hud().is_some())
}

/// L'aide est à l'écran : Échap la ferme.
#[must_use]
pub fn help_open(world: &World) -> bool {
    world
        .get_non_send::<UiFlow>()
        .is_some_and(|flow| flow.current() == Some(HELP_SCREEN))
}

impl PlayScreens {
    /// Relit les choix du joueur dans `user_dir` (`None` : gardés pour cette partie seulement).
    /// `names` : réglage du jeu pour les noms au-dessus des joueurs.
    #[must_use]
    pub fn new(user_dir: Option<&Path>, names: bool) -> Self {
        let mut screens = Self {
            file: user_dir.map(|dir| dir.join(USER_FILE)),
            names_by_default: names,
            ..Self::default()
        };
        if let Some(path) = screens.file.as_ref().filter(|p| p.is_file()) {
            let read = std::fs::read_to_string(path)
                .map_err(|e| e.to_string())
                .and_then(|text| toml::from_str(&text).map_err(|e| e.to_string()));
            match read {
                Ok(choices) => screens.choices = choices,
                Err(e) => screens
                    .messages
                    .push(format!("« {} » ignoré : {e}", path.display())),
            }
        }
        screens
    }

    /// Lit les touches du jeu (`input.toml`) et celles du joueur, pour les écrire à l'écran quand
    /// rien d'autre ne les lit.
    #[must_use]
    pub fn with_keys(mut self, assets: &Path, user_dir: Option<&Path>) -> Self {
        let path = assets.join(INPUT_FILE);
        if !path.is_file() {
            return self;
        }
        match InputMap::load(&path) {
            Ok(mut map) => {
                let own = user_dir.map(|dir| dir.join(USER_INPUT_FILE));
                // Des touches illisibles sont signalées par le jeu qui s'en sert.
                if let Some(Ok(user)) = own.filter(|p| p.is_file()).map(InputMap::load) {
                    map.overlay(&user);
                }
                self.keys = Some(map);
            }
            Err(e) => self.messages.push(e.to_string()),
        }
        self
    }

    /// Montre les noms au-dessus des joueurs.
    #[must_use]
    pub fn names(&self) -> bool {
        self.names_by_default && self.choices.names.unwrap_or(true)
    }

    /// Écrit les touches pour le périphérique `device`.
    pub fn publish_keys(&self, world: &mut World, device: InputDevice) {
        crate::key_labels::publish(world, self.keys.as_ref(), device);
    }

    /// Donne l'option aux écrans et garde le nouveau choix du joueur.
    pub fn follow(&mut self, world: &mut World, events: &[FlowEvent]) {
        for event in events {
            if let FlowEvent::Changed {
                key,
                value: UiValue::Bool(on),
            } = event
                && key == NAMES_OPTION
                && self.choices.names != Some(*on)
            {
                self.choices.names = Some(*on);
                self.save();
            }
        }
        let shown = UiValue::Bool(self.choices.names.unwrap_or(true));
        if let Some(mut flow) = world.get_non_send_mut::<UiFlow>()
            && flow.stored(NAMES_OPTION) != Some(&shown)
        {
            flow.remember(NAMES_OPTION, shown);
        }
    }

    fn save(&mut self) {
        let Some(path) = &self.file else {
            return;
        };
        let saved = toml::to_string(&self.choices)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
                }
                se_core::write_atomic(path, text).map_err(|e| e.to_string())
            });
        if let Err(e) = saved {
            self.messages
                .push(format!("choix du joueur non gardés : {e}"));
        }
    }

    fn open(&mut self, world: &mut World, name: &str) -> bool {
        let Some(mut flow) = world.get_non_send_mut::<UiFlow>() else {
            return false;
        };
        match flow.open(name) {
            Ok(()) => true,
            Err(e) => {
                self.messages.push(e.to_string());
                false
            }
        }
    }

    /// Ouvre ou ferme la liste des joueurs selon que sa touche est tenue.
    pub fn hold_players(&mut self, world: &mut World, held: bool) {
        let Some(mut flow) = world.get_non_send_mut::<UiFlow>() else {
            return;
        };
        let open = flow.stack().iter().any(|s| s == PLAYERS_SCREEN);
        if open && !held {
            flow.close(PLAYERS_SCREEN);
        } else if held && !open && !flow.takes_input() && flow.doc(PLAYERS_SCREEN).is_ok() {
            self.open(world, PLAYERS_SCREEN);
        }
    }

    /// Ouvre le menu de pause du jeu. `false` : le jeu n'en a pas, ou un menu est déjà ouvert.
    pub fn open_pause(&mut self, world: &mut World) -> bool {
        if crate::game_ui::GameUi::takes_input(world) {
            return false;
        }
        let Some(mut flow) = world.get_non_send_mut::<UiFlow>() else {
            return false;
        };
        let Some(menu) = flow.main_menu().map(str::to_owned) else {
            return false;
        };
        flow.close(PLAYERS_SCREEN);
        self.open(world, &menu)
    }

    /// Ouvre l'affichage de jeu, une seule fois, sous les autres écrans.
    pub fn show_hud(&mut self, world: &mut World) {
        if std::mem::replace(&mut self.hud_shown, true) {
            return;
        }
        let Some(hud) = world
            .get_non_send::<UiFlow>()
            .filter(|flow| flow.stack().is_empty())
            .and_then(|flow| flow.main_hud().map(str::to_owned))
        else {
            return;
        };
        self.open(world, &hud);
    }

    /// Une course a ses propres compteurs : l'affichage de jeu ouvert à l'arrivée, avant que la
    /// course soit connue, leur laisse la place.
    pub fn hide_hud(&mut self, world: &mut World) {
        if !std::mem::replace(&mut self.hud_shown, false) {
            return;
        }
        if let Some(mut flow) = world.get_non_send_mut::<UiFlow>()
            && let Some(hud) = flow.main_hud().map(str::to_owned)
        {
            flow.close(&hud);
        }
    }

    /// Montre les touches à la première partie du joueur, dès qu'aucun menu n'est ouvert.
    pub fn first_help(&mut self, world: &mut World) {
        if self.choices.help_seen
            || !has(world, HELP_SCREEN)
            || crate::game_ui::GameUi::takes_input(world)
        {
            return;
        }
        // Même si l'écran ne s'ouvre pas : l'erreur n'est dite qu'une fois.
        self.choices.help_seen = true;
        if self.open(world, HELP_SCREEN) {
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(name: &str, screens: &[(&str, &str)]) -> (World, PathBuf) {
        let root = std::env::temp_dir().join(format!("se_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("ui")).unwrap();
        for (name, content) in screens {
            let text = format!(
                r#"{{"version":1,"name":"{name}","overlay":true,"root":{{"type":"panel","children":[{content}]}}}}"#
            );
            std::fs::write(root.join(format!("ui/{name}.seui")), text).unwrap();
        }
        let mut world = World::new();
        let (loaded, messages) = crate::game_ui::load_flow(&mut world, &root, None);
        assert!(loaded, "{messages:?}");
        (world, root)
    }

    fn stack(world: &World) -> Vec<String> {
        world.get_non_send::<UiFlow>().unwrap().stack()
    }

    const TEXT: &str = r#"{"type":"text","text":"Liste"}"#;
    const BUTTON: &str = r#"{"type":"button","id":"reprendre","text":"Reprendre","action":"back"}"#;

    #[test]
    fn the_help_opens_once_per_player() {
        let (mut world, root) = world("aide_une_fois", &[(HELP_SCREEN, BUTTON)]);
        let dir = root.join("joueur");
        let mut screens = PlayScreens::new(Some(&dir), true);
        screens.first_help(&mut world);
        assert_eq!(stack(&world), [HELP_SCREEN]);
        assert!(help_open(&world));
        // Un clic à côté du bouton suffit ; l'image d'ouverture, elle, n'écoute pas encore.
        let registry = se_ecs::ComponentRegistry::with_base_components();
        let (mut ui, _) = crate::game_ui::GameUi::new(&root);
        let corner = Some(glam::Vec2::new(5.0, 700.0));
        ui.frame(&mut world, &registry, (1280, 720), corner, true);
        assert!(help_open(&world));
        ui.frame(&mut world, &registry, (1280, 720), corner, true);
        assert!(!help_open(&world));
        screens.first_help(&mut world);
        assert!(stack(&world).is_empty());
        let mut again = PlayScreens::new(Some(&dir), true);
        again.first_help(&mut world);
        assert!(stack(&world).is_empty() && again.messages.is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_game_display_opens_once() {
        let (mut world, root) = world("affichage", &[("hud", TEXT)]);
        let mut screens = PlayScreens::new(None, true);
        assert!(present(&world));
        screens.show_hud(&mut world);
        assert_eq!(stack(&world), ["hud"]);
        world.get_non_send_mut::<UiFlow>().unwrap().close("hud");
        screens.show_hud(&mut world);
        assert!(stack(&world).is_empty() && screens.messages.is_empty());
        let mut late = PlayScreens::new(None, true);
        late.show_hud(&mut world);
        late.hide_hud(&mut world);
        assert!(stack(&world).is_empty());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_list_stays_while_the_key_is_held() {
        let (mut world, root) = world(
            "liste_tenue",
            &[(PLAYERS_SCREEN, TEXT), (PAUSE_SCREEN, BUTTON)],
        );
        let mut screens = PlayScreens::new(None, true);
        assert!(present(&world));
        for _ in 0..3 {
            screens.hold_players(&mut world, true);
        }
        assert_eq!(stack(&world), [PLAYERS_SCREEN]);
        screens.hold_players(&mut world, false);
        assert!(stack(&world).is_empty());
        assert!(screens.open_pause(&mut world));
        assert!(!screens.open_pause(&mut world));
        screens.hold_players(&mut world, true);
        assert_eq!(stack(&world), [PAUSE_SCREEN]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_player_hides_the_names_and_the_choice_is_kept() {
        let (mut world, root) = world(
            "noms_option",
            &[(
                "options.game",
                r#"{"type":"toggle","id":"options.game.names","text":"Noms","value":false}"#,
            )],
        );
        let dir = root.join("joueur");
        let mut screens = PlayScreens::new(Some(&dir), true);
        assert!(screens.names());
        screens.follow(&mut world, &[]);
        let event = {
            let mut flow = world.get_non_send_mut::<UiFlow>().unwrap();
            flow.open("options.game").unwrap();
            assert_eq!(flow.value(NAMES_OPTION).unwrap(), UiValue::Bool(true));
            flow.set_value(NAMES_OPTION, UiValue::Bool(false)).unwrap()
        };
        screens.follow(&mut world, &[event]);
        assert!(!screens.names());
        assert!(!PlayScreens::new(Some(&dir), true).names());
        // Le jeu a le dernier mot pour les retirer.
        assert!(!PlayScreens::new(None, false).names());
        let _ = std::fs::remove_dir_all(root);
    }
}
