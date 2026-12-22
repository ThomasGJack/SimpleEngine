//! Commandes tactiles (phase 147) : manches, boutons et zones de glisse posés sur l'écran d'un
//! téléphone. Elles produisent les mêmes entrées qu'un clavier ou une manette ([`Binding`]) :
//! un jeu n'a rien à changer dans ses scripts.
//!
//! La disposition vient d'`assets/touch.toml` ([`TouchLayout::load`]) ou, sans ce fichier, des
//! liaisons de manette d'`input.toml` ([`TouchLayout::from_map`]).
//!
//! ```toml
//! version = 1
//!
//! [[control]]
//! kind = "stick"
//! zone = [0.0, 0.3, 0.45, 1.0]
//! left = "PadAxis:LeftStickX-"
//! right = "PadAxis:LeftStickX+"
//!
//! [[control]]
//! kind = "button"
//! at = [0.9, 0.78]
//! label = "Sauter"
//! binding = "Pad:South"
//! ```

use std::path::Path;

use gilrs::{Axis, Button};
use serde::{Deserialize, Serialize};

use crate::{Binding, InputError, InputMap, InputState, PhysicalInput};

/// Fichier des commandes tactiles, relatif aux assets.
pub const TOUCH_FILE: &str = "touch.toml";
/// Version du format.
pub const TOUCH_VERSION: u32 = 1;

/// Course du manche jusqu'à la valeur maximale, en part de la hauteur de l'écran.
const STICK_RADIUS: f32 = 0.13;
/// Au-delà de cette part de la course, une direction liée à une touche ou un bouton est enfoncée.
const PRESS_THRESHOLD: f32 = 0.35;
/// Taille d'un bouton sans `size`, en part de la hauteur de l'écran.
const BUTTON_SIZE: f32 = 0.16;
/// Un doigt un peu à côté d'un bouton l'enfonce quand même.
const BUTTON_MARGIN: f32 = 1.25;

/// Une commande sur l'écran. Positions en parts de la largeur et de la hauteur (0 à 1, depuis
/// le coin en haut à gauche), tailles en parts de la hauteur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum TouchControl {
    /// Manche qui se centre là où le doigt se pose.
    Stick {
        /// Zone où le doigt peut se poser : gauche, haut, droite, bas.
        zone: [f32; 4],
        /// Liaison de chaque direction (absente : direction ignorée).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        left: Option<String>,
        /// Vers la droite.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        right: Option<String>,
        /// Vers le haut.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        up: Option<String>,
        /// Vers le bas.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        down: Option<String>,
    },
    /// Bouton rond.
    Button {
        /// Centre.
        at: [f32; 2],
        /// Diamètre.
        #[serde(default = "default_button_size")]
        size: f32,
        /// Texte court.
        #[serde(default)]
        label: String,
        /// Ce que le bouton enfonce.
        binding: String,
    },
}

fn default_button_size() -> f32 {
    BUTTON_SIZE
}

/// Disposition des commandes tactiles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TouchLayout {
    /// Version du format ([`TOUCH_VERSION`]).
    pub version: u32,
    /// Commandes, dans l'ordre du dessin.
    #[serde(default, rename = "control")]
    pub controls: Vec<TouchControl>,
}

impl TouchLayout {
    /// Lit `touch.toml`.
    ///
    /// # Errors
    /// Fichier illisible, version inconnue ou liaison invalide.
    pub fn load(path: &Path) -> Result<Self, InputError> {
        let text = std::fs::read_to_string(path).map_err(|e| InputError::Io {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        Self::from_toml_str(&text, path)
    }

    /// Lit une disposition ; `origin` sert aux messages d'erreur.
    ///
    /// # Errors
    /// TOML invalide, version inconnue ou liaison invalide.
    pub fn from_toml_str(text: &str, origin: &Path) -> Result<Self, InputError> {
        let invalid = |reason: String| InputError::Parse {
            path: origin.to_path_buf(),
            reason,
        };
        let layout: Self = toml::from_str(text).map_err(|e| invalid(e.to_string()))?;
        if layout.version != TOUCH_VERSION {
            return Err(invalid(format!(
                "version {} inconnue ; version lue : {TOUCH_VERSION}",
                layout.version
            )));
        }
        for (index, control) in layout.controls.iter().enumerate() {
            if !control.on_screen() {
                return Err(invalid(format!(
                    "commande {} hors de l'écran : positions entre 0 et 1, zone dans l'ordre gauche, haut, droite, bas, taille positive",
                    index + 1
                )));
            }
            for text in control.binding_texts() {
                text.parse::<Binding>()
                    .map_err(|e| invalid(e.to_string()))?;
            }
        }
        Ok(layout)
    }

    /// Disposition déduite des liaisons de manette d'un jeu : un manche pour se déplacer, un
    /// pour regarder, un bouton par action. `None` si le jeu ne se joue pas à la manette.
    #[must_use]
    pub fn from_map(map: &InputMap) -> Option<Self> {
        let actions: Vec<(&str, Vec<Binding>)> = map
            .actions()
            .map(|action| {
                let found = map
                    .contexts()
                    .map(|(name, _)| Some(name))
                    .chain([None])
                    .flat_map(|context| map.bindings_in(context, action).to_vec())
                    .collect();
                (action, found)
            })
            .collect();
        let bound = |wanted: &Binding| actions.iter().any(|(_, b)| b.contains(wanted));
        let direction = |axis: Axis, positive: bool, pad: Option<Button>| {
            [
                Some(Binding::PadAxis { axis, positive }),
                pad.map(Binding::PadButton),
            ]
            .into_iter()
            .flatten()
            .find(|b| bound(b))
            .map(|b| b.to_string())
        };
        let stick = |zone, sides: [Option<String>; 4]| {
            let [left, right, up, down] = sides;
            [&left, &right, &up, &down]
                .iter()
                .any(|s| s.is_some())
                .then_some(TouchControl::Stick {
                    zone,
                    left,
                    right,
                    up,
                    down,
                })
        };
        // Les boutons sont essayés avant les manches : la zone de droite peut les entourer.
        let mut controls: Vec<TouchControl> = [
            stick(
                [0.0, 0.25, 0.45, 1.0],
                [
                    direction(Axis::LeftStickX, false, Some(Button::DPadLeft)),
                    direction(Axis::LeftStickX, true, Some(Button::DPadRight)),
                    direction(Axis::LeftStickY, true, Some(Button::DPadUp)),
                    direction(Axis::LeftStickY, false, Some(Button::DPadDown)),
                ],
            ),
            stick(
                [0.45, 0.15, 1.0, 1.0],
                [
                    direction(Axis::RightStickX, false, None),
                    direction(Axis::RightStickX, true, None),
                    direction(Axis::RightStickY, true, None),
                    direction(Axis::RightStickY, false, None),
                ],
            ),
        ]
        .into_iter()
        .flatten()
        .collect();
        for (button, at) in BUTTON_PLACES {
            let binding = Binding::PadButton(button);
            if let Some((action, _)) = actions.iter().find(|(_, b)| b.contains(&binding)) {
                controls.push(TouchControl::Button {
                    at,
                    size: BUTTON_SIZE,
                    label: (*action).to_owned(),
                    binding: binding.to_string(),
                });
            }
        }
        (!controls.is_empty()).then_some(Self {
            version: TOUCH_VERSION,
            controls,
        })
    }
}

/// Place des boutons d'une manette sur l'écran, sous le pouce droit.
const BUTTON_PLACES: [(Button, [f32; 2]); 10] = [
    (Button::South, [0.86, 0.84]),
    (Button::East, [0.945, 0.68]),
    (Button::West, [0.765, 0.72]),
    (Button::North, [0.85, 0.52]),
    (Button::RightTrigger2, [0.945, 0.40]),
    (Button::RightTrigger, [0.945, 0.40]),
    (Button::LeftTrigger2, [0.055, 0.22]),
    (Button::LeftTrigger, [0.055, 0.22]),
    (Button::Start, [0.94, 0.12]),
    (Button::Select, [0.83, 0.12]),
];

impl TouchControl {
    fn binding_texts(&self) -> impl Iterator<Item = &str> {
        let (sides, button) = match self {
            Self::Stick {
                left,
                right,
                up,
                down,
                ..
            } => ([left, right, up, down].map(Option::as_deref), None),
            Self::Button { binding, .. } => ([None; 4], Some(binding.as_str())),
        };
        sides.into_iter().flatten().chain(button)
    }

    /// `true` si la commande tient dans l'écran.
    fn on_screen(&self) -> bool {
        let inside = |v: &f32| (0.0..=1.0).contains(v);
        match self {
            Self::Stick { zone, .. } => {
                zone.iter().all(inside) && zone[0] < zone[2] && zone[1] < zone[3]
            }
            Self::Button { at, size, .. } => at.iter().all(inside) && *size > 0.0 && *size <= 1.0,
        }
    }

    /// Distance du doigt au bouton (0 au centre, 1 au bord), ou présence dans la zone.
    fn grabs(&self, at: [f32; 2], aspect: f32) -> bool {
        match self {
            Self::Stick { zone, .. } => {
                (zone[0]..=zone[2]).contains(&at[0]) && (zone[1]..=zone[3]).contains(&at[1])
            }
            Self::Button {
                at: center, size, ..
            } => {
                let (dx, dy) = ((at[0] - center[0]) * aspect, at[1] - center[1]);
                dx.hypot(dy) <= size * 0.5 * BUTTON_MARGIN
            }
        }
    }
}

/// Entrée produite par les commandes tactiles.
#[derive(Debug, Clone, PartialEq)]
pub enum TouchOutput {
    /// Touche ou bouton enfoncé (`true`) ou relâché.
    Press(PhysicalInput, bool),
    /// Axe de manette (-1 à 1).
    Axis(Axis, f32),
}

impl TouchOutput {
    /// Transmet l'entrée aux actions d'un joueur.
    pub fn apply(&self, state: &mut InputState) {
        match self {
            Self::Press(input, true) => state.press(input.clone()),
            Self::Press(input, false) => state.release(input),
            Self::Axis(axis, value) => state.set_axis(*axis, *value),
        }
    }

    /// Nom de la touche pour `input.key_down` des scripts (`KeyW` → `w`, `ArrowUp` → `arrowup`).
    #[must_use]
    pub fn key(&self) -> Option<(String, bool)> {
        let Self::Press(PhysicalInput::Key(code), pressed) = self else {
            return None;
        };
        let name = code
            .strip_prefix("Key")
            .or_else(|| code.strip_prefix("Digit"))
            .unwrap_or(code);
        Some((name.to_lowercase(), *pressed))
    }
}

#[derive(Debug, Clone, Copy)]
struct Finger {
    id: u64,
    control: usize,
    origin: [f32; 2],
    at: [f32; 2],
}

/// État d'une commande, pour la dessiner.
#[derive(Debug, Clone, PartialEq)]
pub enum TouchShape {
    /// Manche tenu : centre et position du pouce.
    Stick {
        /// Centre.
        center: [f32; 2],
        /// Pouce, limité à la course du manche.
        thumb: [f32; 2],
        /// Rayon, en part de la hauteur.
        radius: f32,
    },
    /// Bouton.
    Button {
        /// Centre.
        at: [f32; 2],
        /// Diamètre, en part de la hauteur.
        size: f32,
        /// Texte.
        label: String,
        /// Tenu.
        held: bool,
    },
}

/// Commandes tactiles en cours d'utilisation : suit chaque doigt.
#[derive(Debug, Clone)]
pub struct TouchControls {
    layout: TouchLayout,
    fingers: Vec<Finger>,
    /// Entrées tenues, pour n'envoyer que les changements.
    held: Vec<PhysicalInput>,
    axes: Vec<(Axis, f32)>,
}

impl TouchControls {
    /// Commandes d'une disposition.
    #[must_use]
    pub fn new(layout: TouchLayout) -> Self {
        Self {
            layout,
            fingers: Vec::new(),
            held: Vec::new(),
            axes: Vec::new(),
        }
    }

    /// Un doigt se pose en `at` (parts de l'écran). `false` : aucune commande à cet endroit,
    /// le doigt sert de souris.
    pub fn start(&mut self, id: u64, at: [f32; 2], aspect: f32) -> bool {
        let free = |i: usize| !self.fingers.iter().any(|f| f.control == i);
        let is_button = |c: &TouchControl| matches!(c, TouchControl::Button { .. });
        let hit = |buttons: bool| {
            self.layout
                .controls
                .iter()
                .enumerate()
                .find(|(i, c)| is_button(c) == buttons && free(*i) && c.grabs(at, aspect))
                .map(|(i, _)| i)
        };
        let Some(control) = hit(true).or_else(|| hit(false)) else {
            return false;
        };
        self.fingers.push(Finger {
            id,
            control,
            origin: at,
            at,
        });
        true
    }

    /// Un doigt bouge. `true` s'il tient une commande.
    pub fn moved(&mut self, id: u64, at: [f32; 2]) -> bool {
        let finger = self.fingers.iter_mut().find(|f| f.id == id);
        if let Some(finger) = finger {
            finger.at = at;
            return true;
        }
        false
    }

    /// Un doigt se lève. `true` s'il tenait une commande.
    pub fn end(&mut self, id: u64) -> bool {
        let before = self.fingers.len();
        self.fingers.retain(|f| f.id != id);
        self.fingers.len() != before
    }

    /// Relâche tout (jeu mis en arrière-plan).
    pub fn release_all(&mut self) {
        self.fingers.clear();
    }

    /// Changements depuis le dernier appel, à appliquer aux actions.
    pub fn outputs(&mut self, aspect: f32) -> Vec<TouchOutput> {
        let mut held: Vec<PhysicalInput> = Vec::new();
        let mut axes: Vec<(Axis, f32)> = Vec::new();
        for finger in &self.fingers {
            match &self.layout.controls[finger.control] {
                TouchControl::Button { binding, .. } => {
                    push(binding, 1.0, &mut held, &mut axes);
                }
                TouchControl::Stick {
                    left,
                    right,
                    up,
                    down,
                    ..
                } => {
                    let [x, y] = stick_value(finger, aspect);
                    for (side, value) in [(left, -x), (right, x), (up, -y), (down, y)] {
                        if let Some(binding) = side
                            && value > 0.0
                        {
                            push(binding, value, &mut held, &mut axes);
                        }
                    }
                }
            }
        }
        let mut out = Vec::new();
        for input in &self.held {
            if !held.contains(input) {
                out.push(TouchOutput::Press(input.clone(), false));
            }
        }
        for input in &held {
            if !self.held.contains(input) {
                out.push(TouchOutput::Press(input.clone(), true));
            }
        }
        for (axis, _) in &self.axes {
            if !axes.iter().any(|(a, _)| a == axis) {
                out.push(TouchOutput::Axis(*axis, 0.0));
            }
        }
        for change in &axes {
            if !self.axes.contains(change) {
                out.push(TouchOutput::Axis(change.0, change.1));
            }
        }
        self.held = held;
        self.axes = axes;
        out
    }

    /// Ce qu'il faut dessiner : les boutons, et les manches tenus.
    #[must_use]
    pub fn shapes(&self, aspect: f32) -> Vec<TouchShape> {
        let finger = |i: usize| self.fingers.iter().find(|f| f.control == i);
        self.layout
            .controls
            .iter()
            .enumerate()
            .filter_map(|(i, control)| match control {
                TouchControl::Button {
                    at, size, label, ..
                } => Some(TouchShape::Button {
                    at: *at,
                    size: *size,
                    label: label.clone(),
                    held: finger(i).is_some(),
                }),
                TouchControl::Stick { .. } => finger(i).map(|f| {
                    let [x, y] = stick_value(f, aspect);
                    TouchShape::Stick {
                        center: f.origin,
                        thumb: [
                            f.origin[0] + x * STICK_RADIUS / aspect,
                            f.origin[1] + y * STICK_RADIUS,
                        ],
                        radius: STICK_RADIUS,
                    }
                }),
            })
            .collect()
    }
}

/// Position du manche, de -1 à 1 (y vers le bas), dans un cercle.
fn stick_value(finger: &Finger, aspect: f32) -> [f32; 2] {
    let x = (finger.at[0] - finger.origin[0]) * aspect / STICK_RADIUS;
    let y = (finger.at[1] - finger.origin[1]) / STICK_RADIUS;
    let length = x.hypot(y).max(1.0);
    [x / length, y / length]
}

fn push(binding: &str, value: f32, held: &mut Vec<PhysicalInput>, axes: &mut Vec<(Axis, f32)>) {
    let input = match binding.parse::<Binding>() {
        Ok(Binding::PadAxis { axis, positive }) => {
            axes.push((axis, if positive { value } else { -value }));
            return;
        }
        Ok(Binding::Key(name)) => PhysicalInput::Key(name),
        Ok(Binding::PadButton(button)) => PhysicalInput::PadButton(button),
        Ok(Binding::MouseButton(button)) => PhysicalInput::MouseButton(button),
        // Souris et molette : sans sens pour une commande tenue.
        _ => return,
    };
    if value >= PRESS_THRESHOLD && !held.contains(&input) {
        held.push(input);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    const ASPECT: f32 = 2.0;

    fn game() -> InputMap {
        InputMap::from_toml_str(
            r#"version = 1
[actions]
left = ["Key:KeyA", "PadAxis:LeftStickX-"]
right = ["Key:KeyD", "PadAxis:LeftStickX+"]
up = ["Pad:DPadUp"]
jump = ["Key:Space", "Pad:South"]
"#,
            Path::new("input.toml"),
        )
        .unwrap()
    }

    #[test]
    fn a_pad_game_is_playable_without_a_touch_file() {
        let layout = TouchLayout::from_map(&game()).unwrap();
        assert_eq!(layout.controls.len(), 2, "{layout:#?}");
        let mut touch = TouchControls::new(layout);
        let mut state = InputState::new(game());
        let mut step = |touch: &mut TouchControls| {
            for o in touch.outputs(ASPECT) {
                o.apply(&mut state);
            }
            state.update();
            (
                (state.value("right") * 100.0).round() / 100.0,
                state.pressed("up"),
                state.pressed("jump"),
            )
        };
        // Deux pouces à la fois : courir à droite et sauter.
        assert!(touch.start(1, [0.2, 0.7], ASPECT));
        assert!(touch.start(2, [0.86, 0.84], ASPECT));
        assert!(touch.moved(1, [0.2 + STICK_RADIUS / ASPECT, 0.7]));
        assert_eq!(step(&mut touch), (1.0, false, true));
        assert!(touch.moved(1, [0.2, 0.7 - STICK_RADIUS]));
        assert!(touch.end(2));
        assert_eq!(step(&mut touch), (0.0, true, false));
        assert!(touch.end(1));
        assert_eq!(step(&mut touch), (0.0, false, false));
        // Au milieu de l'écran : pas de commande, le doigt reste une souris.
        assert!(!touch.start(3, [0.5, 0.1], ASPECT));
    }

    #[test]
    fn a_file_can_drive_plain_keys() {
        let layout = TouchLayout::from_toml_str(
            "version = 1\n[[control]]\nkind = \"stick\"\nzone = [0.0, 0.0, 0.5, 1.0]\n\
             up = \"Key:KeyW\"\ndown = \"Key:KeyS\"\n",
            Path::new(TOUCH_FILE),
        )
        .unwrap();
        let mut touch = TouchControls::new(layout);
        touch.start(7, [0.2, 0.5], ASPECT);
        touch.moved(7, [0.2, 0.4]);
        let keys = |o: Vec<TouchOutput>| o.iter().filter_map(TouchOutput::key).collect::<Vec<_>>();
        assert_eq!(keys(touch.outputs(ASPECT)), [("w".to_owned(), true)]);
        assert!(touch.outputs(ASPECT).is_empty(), "seuls les changements");
        touch.release_all();
        assert_eq!(keys(touch.outputs(ASPECT)), [("w".to_owned(), false)]);
    }

    #[test]
    fn errors_name_the_file_and_the_problem() {
        for text in [
            "version = 9\n",
            "version = 1\n[[control]]\nkind = \"button\"\nat = [0.5, 0.5]\nbinding = \"Pad:Zut\"\n",
        ] {
            let e = TouchLayout::from_toml_str(text, Path::new(TOUCH_FILE)).unwrap_err();
            assert!(e.to_string().contains(TOUCH_FILE), "{e}");
        }
    }
}
