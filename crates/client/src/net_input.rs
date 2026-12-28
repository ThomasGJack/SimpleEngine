//! Commandes d'un joueur en ligne : touches tenues → entrée envoyée au serveur, et doigts
//! (phase 132). Un doigt sur une commande de l'écran enfonce la touche que presserait un joueur
//! au clavier ; ailleurs, il sert de souris (viser, tirer, toucher un menu).

use std::collections::HashSet;
use std::path::Path;

use se_input::{
    Binding, PhysicalInput, TOUCH_ONLINE_FILE, TOUCH_VERSION, TouchControl, TouchLayout,
    TouchOutput,
};
use se_net::MoveInput;
use se_vehicle::controls::{
    BUTTON_AIDS, BUTTON_CONFIG, BUTTON_ENGINE, BUTTON_JUMP, BUTTON_RIGHTING, BUTTON_SLOW,
    BUTTON_SPRINT, BUTTON_USE, BUTTON_YAW_LEFT, BUTTON_YAW_RIGHT,
};
use se_vehicle::machine::Core;
use se_vehicle::righting::is_overturned;
use se_vehicle::{Seated, Vehicle, VehicleKind};
use winit::keyboard::KeyCode;

use crate::net_game::NetSession;
use crate::touch_view::TouchInput;

/// Boutons envoyés au serveur (phase 30) : F monte ou descend, Espace saute ou freine à main,
/// Maj galope ou met les gaz, Ctrl va au pas ou réduit les gaz, Q et E sont le palonnier. Sur une
/// voiture ou une moto, Q et E sont les clignotants, C les phares, et R tenu la remet sur ses
/// roues ; sur un aéronef, C sort
/// les volets, le train ou le parachute, X coupe ou relance le moteur (phase 169).
const BUTTONS: [(&[KeyCode], u8); 8] = [
    (&[KeyCode::KeyF], BUTTON_USE),
    (&[KeyCode::Space], BUTTON_JUMP),
    (&[KeyCode::ShiftLeft, KeyCode::ShiftRight], BUTTON_SPRINT),
    (&[KeyCode::ControlLeft, KeyCode::ControlRight], BUTTON_SLOW),
    (&[KeyCode::KeyQ], BUTTON_YAW_LEFT),
    (&[KeyCode::KeyE], BUTTON_YAW_RIGHT),
    (&[KeyCode::KeyC], BUTTON_CONFIG),
    (&[KeyCode::KeyX], BUTTON_ENGINE),
];

/// Touches de la partie en ligne qu'une commande tactile peut enfoncer.
const KEYS: [KeyCode; 26] = [
    KeyCode::KeyW,
    KeyCode::KeyA,
    KeyCode::KeyS,
    KeyCode::KeyD,
    KeyCode::ArrowUp,
    KeyCode::ArrowLeft,
    KeyCode::ArrowDown,
    KeyCode::ArrowRight,
    KeyCode::KeyF,
    KeyCode::Space,
    KeyCode::ShiftLeft,
    KeyCode::ShiftRight,
    KeyCode::ControlLeft,
    KeyCode::ControlRight,
    KeyCode::KeyQ,
    KeyCode::KeyE,
    KeyCode::KeyC,
    KeyCode::KeyX,
    KeyCode::KeyG,
    KeyCode::KeyH,
    KeyCode::KeyM,
    KeyCode::KeyO,
    KeyCode::KeyR,
    KeyCode::Digit1,
    KeyCode::Digit2,
    KeyCode::Digit3,
];

/// Boutons de la disposition fournie : touche, texte, place. Plusieurs partagent une touche ou
/// une place : la situation du joueur choisit ([`situation`]).
const TOUCH_BUTTONS: [(KeyCode, &str, [f32; 2]); 41] = [
    (KeyCode::Space, "Sauter", [0.86, 0.84]),
    (KeyCode::Space, "Frein", [0.86, 0.84]),
    (KeyCode::KeyE, "Agir", [0.765, 0.72]),
    (KeyCode::KeyF, "Monter", [0.945, 0.68]),
    (KeyCode::KeyF, "Descendre", [0.945, 0.68]),
    (KeyCode::ControlLeft, "Accroupi", [0.85, 0.52]),
    (KeyCode::ControlLeft, "Pas", [0.765, 0.72]),
    (KeyCode::ShiftLeft, "Courir", [0.945, 0.40]),
    (KeyCode::ShiftLeft, "Galop", [0.85, 0.52]),
    (KeyCode::ShiftLeft, "Gaz +", [0.945, 0.40]),
    (KeyCode::ControlLeft, "Gaz -", [0.85, 0.52]),
    (KeyCode::ShiftLeft, "Monter +", [0.945, 0.40]),
    (KeyCode::ControlLeft, "Descendre -", [0.85, 0.52]),
    (KeyCode::ShiftLeft, "Voiles +", [0.945, 0.40]),
    (KeyCode::ControlLeft, "Voiles -", [0.85, 0.52]),
    (KeyCode::KeyQ, "Lacet <", [0.765, 0.84]),
    (KeyCode::KeyE, "Lacet >", [0.86, 0.84]),
    (KeyCode::KeyC, "Volets", [0.68, 0.12]),
    (KeyCode::KeyX, "Moteur", [0.77, 0.12]),
    (KeyCode::KeyC, "Phares", [0.59, 0.12]),
    (KeyCode::KeyG, "Aides", [0.50, 0.12]),
    (KeyCode::KeyH, "Klaxon", [0.41, 0.12]),
    (KeyCode::KeyR, "Redresser", [0.945, 0.40]),
    (KeyCode::KeyQ, "Clignotant <", [0.68, 0.12]),
    (KeyCode::KeyE, "Clignotant >", [0.77, 0.12]),
    (KeyCode::KeyQ, "Vue <", [0.68, 0.12]),
    (KeyCode::KeyE, "Vue >", [0.77, 0.12]),
    (KeyCode::Digit1, "1", [0.55, 0.32]),
    (KeyCode::Digit2, "2", [0.64, 0.32]),
    (KeyCode::Digit3, "3", [0.73, 0.32]),
    (KeyCode::KeyH, "Aide", [0.59, 0.12]),
    (KeyCode::KeyM, "Carte", [0.50, 0.12]),
    (KeyCode::KeyF, "Embarquer", [0.945, 0.68]),
    (KeyCode::KeyF, "Débarquer", [0.945, 0.68]),
    (KeyCode::KeyF, "Piloter", [0.945, 0.68]),
    (KeyCode::KeyF, "Quitter", [0.945, 0.68]),
    (KeyCode::Space, "Avancer", [0.945, 0.40]),
    (KeyCode::KeyX, "Reculer", [0.85, 0.52]),
    (KeyCode::KeyC, "Larguer", [0.59, 0.12]),
    (KeyCode::KeyO, "Orbite", [0.68, 0.12]),
    (KeyCode::KeyG, "Se poser", [0.77, 0.12]),
];

/// Commandes utiles au joueur en ce moment : touche et texte du bouton.
pub(crate) type Useful = Vec<(KeyCode, &'static str)>;

/// Entrée de déplacement des touches tenues.
#[must_use]
pub fn move_input(pressed: &HashSet<KeyCode>) -> MoveInput {
    let held = |codes: &[KeyCode]| codes.iter().any(|c| pressed.contains(c));
    let x = i8::from(held(&[KeyCode::KeyD, KeyCode::ArrowRight]))
        - i8::from(held(&[KeyCode::KeyA, KeyCode::ArrowLeft]));
    let y = i8::from(held(&[KeyCode::KeyW, KeyCode::ArrowUp]))
        - i8::from(held(&[KeyCode::KeyS, KeyCode::ArrowDown]));
    let buttons = BUTTONS
        .iter()
        .filter(|(codes, _)| held(codes))
        .fold(0, |all, (_, bit)| all | bit);
    MoveInput::new(x, y).with_buttons(buttons)
}

/// Véhicule que ce joueur conduit.
fn driven(session: &NetSession) -> Option<&Vehicle> {
    let id = session.vehicles.vehicle()?;
    let entity = session.net.mirror_entity(id)?;
    session.engine.world.get::<Vehicle>(entity)
}

/// Entrée d'un joueur : ses touches là où il est. Aux commandes d'un vaisseau, O et G parlent à
/// l'ordinateur de bord comme en solo ; Maj et Ctrl n'y font rien.
#[must_use]
pub fn player_input(session: &NetSession, pressed: &HashSet<KeyCode>) -> MoveInput {
    let mut input = move_input(pressed);
    let own_view = session.city.decor().is_some();
    if driven(session).is_some_and(|v| se_vehicle::lights::has_lights(&v.params)) {
        if own_view {
            // En ville, Q et E tournent la vue : pas de clignotant à chaque regard.
            input.buttons &= !(BUTTON_YAW_LEFT | BUTTON_YAW_RIGHT);
        }
        if pressed.contains(&KeyCode::KeyR) {
            input.buttons |= BUTTON_RIGHTING;
        }
        // Au volant, Ctrl ne fait rien : G coupe ou remet les aides.
        input.buttons &= !BUTTON_AIDS;
        if pressed.contains(&KeyCode::KeyG) {
            input.buttons |= BUTTON_AIDS;
        }
    }
    input.horn = pressed.contains(&KeyCode::KeyH)
        && driven(session).is_some_and(|v| se_vehicle::horn_name(v).is_some());
    if session.piloted_ship().is_some() {
        input.buttons &= !(BUTTON_SPRINT | BUTTON_SLOW);
        for (code, bit) in [(KeyCode::KeyO, BUTTON_SPRINT), (KeyCode::KeyG, BUTTON_SLOW)] {
            if pressed.contains(&code) {
                input.buttons |= bit;
            }
        }
    }
    input
}

/// Commandes utiles : ce que le joueur peut faire là où il est.
#[must_use]
pub(crate) fn situation(session: &mut NetSession) -> Useful {
    use KeyCode::{
        ControlLeft, Digit1, Digit2, Digit3, KeyC, KeyE, KeyF, KeyG, KeyH, KeyM, KeyO, KeyQ, KeyR,
        KeyX, ShiftLeft, Space,
    };
    let at = session.player_position_3d();
    // Bouton de course : seulement si le jeu l'a réglée.
    let runs = session
        .net
        .character()
        .and_then(|c| c["character"]["sprint_speed"].as_f64())
        .is_some_and(|factor| factor > 1.0);
    let ship = session.ship_key();
    if session.piloted_ship().is_some() {
        let mut useful = vec![
            (Space, "Avancer"),
            (KeyX, "Reculer"),
            (KeyQ, "Lacet <"),
            (KeyE, "Lacet >"),
            (KeyC, "Larguer"),
            (KeyO, "Orbite"),
            (KeyG, "Se poser"),
        ];
        useful.extend(ship.map(|text| (KeyF, text)));
        return useful;
    }
    let driven = driven(session).map(|v| {
        // Sans moteur, avancer et reculer hissent déjà les voiles.
        let sails = v
            .params
            .built()
            .is_some_and(|b| matches!(&b.core, Core::Machine(m) if m.power > 0.0 && m.has_sails()));
        let horn = se_vehicle::horn_name(v).is_some();
        (v.params.kind(), sails, v.params.real_car().is_some(), horn)
    });
    let state = session.vehicles.predicted_state();
    let overturned = state
        .zip(self::driven(session))
        .is_some_and(|(s, v)| is_overturned(&v.params, &s));
    let world = &mut session.engine.world;
    if let Some((kind, sails, realistic, horn)) = driven {
        let mut useful = vec![(KeyF, "Descendre")];
        if overturned {
            useful.push((KeyR, "Redresser"));
        } else if realistic {
            useful.push((KeyG, "Aides"));
        }
        if horn {
            useful.push((KeyH, "Klaxon"));
        }
        useful.extend_from_slice(match kind {
            VehicleKind::Car | VehicleKind::Moto if session.city.decor().is_some() => {
                &[(Space, "Frein"), (KeyC, "Phares")][..]
            }
            VehicleKind::Car | VehicleKind::Moto => &[
                (Space, "Frein"),
                (KeyC, "Phares"),
                (KeyQ, "Clignotant <"),
                (KeyE, "Clignotant >"),
            ],
            VehicleKind::Train => &[(Space, "Frein")],
            VehicleKind::Boat if sails => &[(ShiftLeft, "Voiles +"), (ControlLeft, "Voiles -")],
            VehicleKind::Boat => &[],
            VehicleKind::Plane => &[
                (ShiftLeft, "Gaz +"),
                (ControlLeft, "Gaz -"),
                (KeyQ, "Lacet <"),
                (KeyE, "Lacet >"),
                (KeyC, "Volets"),
                (KeyX, "Moteur"),
            ],
            VehicleKind::Helicopter | VehicleKind::Aerostat | VehicleKind::Spaceship => &[
                (ShiftLeft, "Monter +"),
                (ControlLeft, "Descendre -"),
                (KeyQ, "Lacet <"),
                (KeyE, "Lacet >"),
                (KeyC, "Volets"),
                (KeyX, "Moteur"),
            ],
            VehicleKind::Submarine => &[(ShiftLeft, "Monter +"), (ControlLeft, "Descendre -")],
            VehicleKind::Horse => &[
                (Space, "Sauter"),
                (ShiftLeft, "Galop"),
                (ControlLeft, "Pas"),
            ],
        });
        return useful;
    }
    let own = session
        .net
        .player()
        .and_then(|id| session.net.mirror_entity(id));
    if own.is_some_and(|e| world.get::<Seated>(e).is_some()) {
        return vec![(KeyF, "Descendre")];
    }
    let mut useful = Vec::new();
    if let Some(at) = at {
        useful.extend([(Space, "Sauter"), (ControlLeft, "Accroupi")]);
        if runs {
            useful.push((ShiftLeft, "Courir"));
        }
        if se_vehicle::nearest_free_vehicle(world, at).is_some() {
            useful.push((KeyF, "Monter"));
        } else if let Some(text) = ship {
            useful.push((KeyF, text));
        }
    }
    if session.city.decor().is_some() {
        useful.extend([
            (KeyQ, "Vue <"),
            (KeyE, "Vue >"),
            (KeyH, "Aide"),
            (KeyM, "Carte"),
        ]);
        if session.city.shop(at).is_some() {
            useful.extend([(Digit1, "1"), (Digit2, "2"), (Digit3, "3")]);
        }
    } else if session.actions.next_action(&session.net, world).is_some() {
        useful.push((KeyE, "Agir"));
    }
    useful
}

fn key_binding(code: KeyCode) -> String {
    format!("Key:{code:?}")
}

/// Disposition fournie : un manche pour se déplacer, et un bouton par geste possible.
#[must_use]
pub fn default_layout() -> TouchLayout {
    let key = |code| Some(key_binding(code));
    let mut controls = vec![TouchControl::Stick {
        zone: [0.0, 0.25, 0.45, 1.0],
        left: key(KeyCode::KeyA),
        right: key(KeyCode::KeyD),
        up: key(KeyCode::KeyW),
        down: key(KeyCode::KeyS),
    }];
    controls.extend(
        TOUCH_BUTTONS
            .iter()
            .map(|(code, label, at)| TouchControl::Button {
                at: *at,
                size: if code_is_digit(*code) { 0.12 } else { 0.15 },
                label: (*label).to_owned(),
                binding: key_binding(*code),
            }),
    );
    TouchLayout {
        version: TOUCH_VERSION,
        controls,
        settings: se_input::TouchSettings::default(),
    }
}

fn code_is_digit(code: KeyCode) -> bool {
    matches!(code, KeyCode::Digit1 | KeyCode::Digit2 | KeyCode::Digit3)
}

/// Doigts d'une partie en ligne.
pub struct NetTouch {
    /// Doigts et commandes.
    pub input: TouchInput,
    /// Disposition écrite par le jeu : ses textes sont libres.
    custom: bool,
    useful: Useful,
}

impl NetTouch {
    /// Commandes du jeu (`touch_online.toml`), sinon celles fournies, avec les réglages de
    /// `touch.toml`. Renvoie aussi les problèmes à écrire.
    #[must_use]
    pub fn load(assets: &Path) -> (Self, Vec<String>) {
        let mut problems = Vec::new();
        let mut read = |name: &str| {
            let path = assets.join(name);
            path.is_file()
                .then(|| TouchLayout::load(&path))?
                .map_err(|e| problems.push(e.to_string()))
                .ok()
        };
        let own = read(TOUCH_ONLINE_FILE);
        let custom = own.is_some();
        let layout = own.unwrap_or_else(|| {
            let mut layout = default_layout();
            if let Some(solo) = read(se_input::TOUCH_FILE) {
                layout.settings = solo.settings;
            }
            layout
        });
        let mut input = TouchInput::default();
        input.use_layout(layout);
        let touch = Self {
            input,
            custom,
            useful: Vec::new(),
        };
        (touch, problems)
    }

    /// Applique les doigts à la partie : `pressed` reçoit les touches qu'ils tiennent, et une
    /// touche qui s'enfonce agit tout de suite.
    pub fn play(&mut self, session: &mut NetSession, pressed: &mut HashSet<KeyCode>, dt: f32) {
        let useful = situation(session);
        for (code, down) in self.update(useful, dt) {
            if !down {
                pressed.remove(&code);
            } else if pressed.insert(code) {
                session.key_pressed(code);
            }
        }
    }

    /// N'affiche que les commandes utiles, et renvoie les touches enfoncées (`true`) ou
    /// relâchées par les doigts depuis le dernier appel.
    fn update(&mut self, useful: Useful, dt: f32) -> Vec<(KeyCode, bool)> {
        if self.useful != useful || !self.input.is_filtered() {
            let custom = self.custom;
            self.input.show_where(|control| match control {
                TouchControl::Button { label, binding, .. } => {
                    let Some(code) = key_of(binding) else {
                        return false;
                    };
                    useful
                        .iter()
                        .any(|(c, text)| *c == code && (custom || text == label))
                }
                _ => true,
            });
            self.useful = useful;
        }
        self.input
            .outputs(dt, None)
            .into_iter()
            .filter_map(|output| match output {
                TouchOutput::Press(PhysicalInput::Key(name), pressed) => {
                    Some((code_named(&name)?, pressed))
                }
                _ => None,
            })
            .collect()
    }
}

fn code_named(name: &str) -> Option<KeyCode> {
    KEYS.into_iter().find(|c| format!("{c:?}") == name)
}

fn key_of(binding: &str) -> Option<KeyCode> {
    match binding.parse() {
        Ok(Binding::Key(name)) => code_named(&name),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_button_presses_a_known_key() {
        let layout = default_layout();
        for control in &layout.controls {
            if let TouchControl::Button { label, binding, .. } = control {
                assert!(key_of(binding).is_some(), "{label} : {binding}");
            }
        }
    }

    #[test]
    fn keys_become_a_move() {
        let held = HashSet::from([KeyCode::KeyW, KeyCode::ArrowRight, KeyCode::Space]);
        assert_eq!(
            move_input(&held),
            MoveInput::new(1, 1).with_buttons(BUTTON_JUMP)
        );
    }
}
