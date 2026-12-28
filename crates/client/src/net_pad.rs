//! Manette d'une partie en ligne, à pied et dans les engins. Elle enfonce les mêmes touches que
//! le clavier et les doigts : la partie n'a qu'un seul chemin d'entrée. Un bouton agit selon ce
//! que le joueur peut faire là où il est. Les jeux de voiture lisent `input.toml`.

use std::collections::HashSet;
use std::path::Path;

use glam::Vec2;
use se_input::{Gamepads, InputMap, LocalPlayers};
use winit::keyboard::KeyCode;

use crate::net_game::NetSession;
use crate::net_input::{Useful, situation};

const PAD_INPUT: &str = r#"
version = 1
[actions]
left = ["PadAxis:LeftStickX-"]
right = ["PadAxis:LeftStickX+"]
up = ["PadAxis:LeftStickY+"]
down = ["PadAxis:LeftStickY-"]
aim_left = ["PadAxis:RightStickX-"]
aim_right = ["PadAxis:RightStickX+"]
aim_up = ["PadAxis:RightStickY+"]
aim_down = ["PadAxis:RightStickY-"]
south = ["Pad:South"]
east = ["Pad:East"]
west = ["Pad:West"]
north = ["Pad:North"]
l1 = ["Pad:LeftTrigger"]
r1 = ["Pad:RightTrigger"]
l2 = ["Pad:LeftTrigger2"]
r2 = ["Pad:RightTrigger2"]
cross_up = ["Pad:DPadUp"]
cross_down = ["Pad:DPadDown"]
cross_left = ["Pad:DPadLeft"]
cross_right = ["Pad:DPadRight"]
select = ["Pad:Select"]
start = ["Pad:Start"]
talk = ["Pad:LeftThumb"]
"#;

/// Bouton de la manette → geste possible (texte de [`situation`]). Un bouton sans geste utile
/// ne fait rien.
const BUTTONS: [(&str, &[&str]); 13] = [
    ("south", &["Sauter", "Frein", "Avancer"]),
    ("east", &["Accroupi", "Reculer", "Klaxon"]),
    ("west", &["Agir"]),
    (
        "north",
        &[
            "Monter",
            "Descendre",
            "Embarquer",
            "Débarquer",
            "Piloter",
            "Quitter",
        ],
    ),
    (
        "r2",
        &[
            "Courir", "Galop", "Gaz +", "Monter +", "Voiles +", "Avancer",
        ],
    ),
    (
        "l2",
        &["Pas", "Gaz -", "Descendre -", "Voiles -", "Reculer"],
    ),
    ("l1", &["Lacet <", "Vue <", "Clignotant <"]),
    ("r1", &["Lacet >", "Vue >", "Clignotant >"]),
    ("cross_up", &["Volets", "2", "Larguer", "Phares"]),
    ("cross_down", &["Moteur", "Aide", "Redresser", "Aides"]),
    ("cross_left", &["1", "Orbite"]),
    ("cross_right", &["3", "Se poser"]),
    ("select", &["Carte"]),
];

const STICK: [(&str, KeyCode); 4] = [
    ("left", KeyCode::KeyA),
    ("right", KeyCode::KeyD),
    ("up", KeyCode::KeyW),
    ("down", KeyCode::KeyS),
];

/// Distance du viseur au centre de l'écran, en part de sa hauteur.
const AIM_REACH: f32 = 0.35;

/// Manettes d'une partie en ligne : toutes commandent le joueur.
pub struct NetPad {
    gamepads: Option<Gamepads>,
    /// État des boutons et des sticks (publics pour les tests, qui n'ont pas de manette).
    pub players: LocalPlayers,
    held: HashSet<KeyCode>,
    /// Dernière direction visée au stick droit, Y vers le haut.
    aim: Vec2,
    fire: bool,
    view_held: bool,
}

impl NetPad {
    /// Sans ouvrir les manettes : [`NetPad::open`] le fait.
    ///
    /// # Errors
    /// Carte des boutons illisible.
    pub fn new() -> Result<Self, se_input::InputError> {
        let map = InputMap::from_toml_str(PAD_INPUT, Path::new("manette en ligne (défaut)"))?;
        Ok(Self {
            gamepads: None,
            players: LocalPlayers::new(map),
            held: HashSet::new(),
            aim: Vec2::Y,
            fire: false,
            view_held: false,
        })
    }

    /// Lit les vraies manettes à partir de maintenant.
    pub fn open(&mut self) {
        self.gamepads.get_or_insert_with(Gamepads::new);
    }

    /// Touches tenues par la manette.
    #[must_use]
    pub fn held(&self) -> &HashSet<KeyCode> {
        &self.held
    }

    /// Le bouton `action` de la carte des boutons (`select`, `start`) est tenu.
    #[must_use]
    pub fn holds(&self, action: &str) -> bool {
        self.players.player(1).is_some_and(|p| p.pressed(action))
    }

    /// Le bouton `action` vient de s'enfoncer.
    #[must_use]
    pub fn just_pressed(&self, action: &str) -> bool {
        self.players
            .player(1)
            .is_some_and(|p| p.just_pressed(action))
    }

    /// La manette sert en ce moment.
    #[must_use]
    pub fn used(&self) -> bool {
        self.players
            .player(1)
            .is_some_and(|p| p.map().actions().any(|a| p.pressed(a)))
    }

    /// Le joueur tient le stick gauche enfoncé pour parler.
    #[must_use]
    pub fn talks(&self) -> bool {
        self.holds("talk")
    }

    /// Relâche tout.
    pub fn release_all(&mut self) {
        self.players.release_all();
        self.held.clear();
        self.fire = false;
    }

    /// Applique la manette à la partie. Un bouton qui s'enfonce agit tout de suite. `active` :
    /// faux sous un écran, pendant la saisie du chat ou dans un jeu de voiture, qui lisent la
    /// manette eux-mêmes ; les boutons sont alors relâchés pour la partie.
    pub fn play(&mut self, session: &mut NetSession, active: bool, dt: f32) {
        if let Some(gamepads) = &mut self.gamepads {
            gamepads.poll_players(&mut self.players);
        }
        self.players.advance(dt);
        if !active {
            self.held.clear();
            self.fire = false;
            return;
        }
        let useful = situation(session);
        let now = self.keys(&useful);
        let before = std::mem::replace(&mut self.held, now);
        for &code in self.held.difference(&before) {
            session.key_pressed(code);
        }
        let Some(pad) = self.players.player(1) else {
            return;
        };
        let aim = Vec2::new(
            pad.value("aim_right") - pad.value("aim_left"),
            pad.value("aim_up") - pad.value("aim_down"),
        );
        session.view.move_stick(aim.x, aim.y, dt);
        // RB change de vue, là où il ne sert à rien d'autre.
        let busy = |labels: &[&str]| useful.iter().any(|(_, t)| labels.contains(t));
        let (view, before) = (pad.pressed("r1"), self.view_held);
        self.view_held = view;
        if view && !before && !busy(&["Lacet >", "Vue >"]) {
            session.view.next_view();
        }
        if aim.length() > 0.3 {
            self.aim = aim.normalize();
        }
        self.fire = pad.pressed("r2") && !useful.iter().any(|(_, t)| *t == "Descendre");
    }

    /// Point visé sur une image de `size` pixels, si la manette tire.
    #[must_use]
    pub fn fires_at(&self, size: Vec2) -> Option<Vec2> {
        let reach = size.y * AIM_REACH;
        self.fire
            .then(|| size / 2.0 + Vec2::new(self.aim.x, -self.aim.y) * reach)
    }

    fn keys(&self, useful: &Useful) -> HashSet<KeyCode> {
        let Some(pad) = self.players.player(1) else {
            return HashSet::new();
        };
        let mut keys: HashSet<KeyCode> = STICK
            .iter()
            .filter(|(action, _)| pad.pressed(action))
            .map(|(_, code)| *code)
            .collect();
        for (action, labels) in BUTTONS {
            if pad.pressed(action) {
                keys.extend(
                    useful
                        .iter()
                        .filter(|(_, text)| labels.contains(text))
                        .map(|(code, _)| *code),
                );
            }
        }
        // Voiture, moto, bateau : les gâchettes accélèrent et freinent.
        let has = |code| useful.iter().any(|(c, _)| *c == code);
        if useful.iter().any(|(_, t)| *t == "Descendre") && !has(KeyCode::ShiftLeft) {
            for (action, code) in [("r2", KeyCode::KeyW), ("l2", KeyCode::KeyS)] {
                if pad.pressed(action) {
                    keys.insert(code);
                }
            }
        }
        keys
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net_input::default_layout;
    use gilrs::{Axis, Button};
    use se_input::TouchControl;
    use se_input::gilrs;

    fn held(pad: &mut NetPad, useful: &Useful) -> HashSet<KeyCode> {
        pad.players.advance(0.016);
        pad.keys(useful)
    }

    #[test]
    fn a_button_does_what_the_place_allows() {
        let mut pad = NetPad::new().unwrap();
        pad.players.pad_button(0, Button::RightTrigger2, true);
        pad.players.pad_axis(0, Axis::LeftStickX, 1.0);
        let on_foot = vec![(KeyCode::Space, "Sauter")];
        assert_eq!(held(&mut pad, &on_foot), HashSet::from([KeyCode::KeyD]));
        let car = vec![(KeyCode::KeyF, "Descendre"), (KeyCode::Space, "Frein")];
        assert_eq!(
            held(&mut pad, &car),
            HashSet::from([KeyCode::KeyD, KeyCode::KeyW])
        );
        let plane = vec![
            (KeyCode::KeyF, "Descendre"),
            (KeyCode::ShiftLeft, "Gaz +"),
            (KeyCode::ControlLeft, "Gaz -"),
        ];
        assert_eq!(
            held(&mut pad, &plane),
            HashSet::from([KeyCode::KeyD, KeyCode::ShiftLeft])
        );
    }

    /// Un geste ajouté au doigt doit aussi exister à la manette.
    #[test]
    fn every_touch_button_has_a_pad_button() {
        for control in default_layout().controls {
            if let TouchControl::Button { label, .. } = control {
                assert!(
                    BUTTONS.iter().any(|(_, l)| l.contains(&label.as_str())),
                    "« {label} » n'a pas de bouton de manette"
                );
            }
        }
    }
}
