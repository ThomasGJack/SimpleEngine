use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use gilrs::{Axis, Button};

use crate::gesture::{Gesture, gesture_names};

/// Une liaison d'`input.toml` : `Key:<nom>`, `Mouse:<bouton>`, `MouseAxis:X+`, `Wheel:Up`,
/// `Pad:<bouton>`, `PadAxis:<axe>+` / `-` ou `Touch:<geste>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Binding {
    /// Touche physique du clavier (noms `winit::keyboard::KeyCode` : `KeyW`, `ArrowUp`, `Enter`…).
    Key(String),
    /// Bouton de souris.
    MouseButton(MouseButton),
    /// Mouvement de la souris : `X+` vers la droite, `Y+` vers le haut.
    MouseAxis {
        /// `true` : horizontal ; `false` : vertical.
        horizontal: bool,
        /// Sens retenu.
        positive: bool,
    },
    /// Cran de molette vers le haut (`true`) ou vers le bas.
    Wheel(bool),
    /// Bouton de manette (celle du joueur).
    PadButton(Button),
    /// Demi-axe de manette : `positive = true` pour `+` (droite / haut).
    PadAxis {
        /// Axe physique.
        axis: Axis,
        /// Sens retenu.
        positive: bool,
    },
    /// Geste au doigt.
    Touch(Gesture),
}

/// Entrée physique reçue d'un périphérique.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PhysicalInput {
    /// Touche clavier (même nom que dans [`Binding::Key`]).
    Key(String),
    /// Bouton de souris.
    MouseButton(MouseButton),
    /// Bouton de manette.
    PadButton(Button),
}

/// Bouton de souris.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Bouton gauche.
    Left,
    /// Bouton droit.
    Right,
    /// Clic de la molette.
    Middle,
    /// Bouton latéral « précédent ».
    Back,
    /// Bouton latéral « suivant ».
    Forward,
}

impl MouseButton {
    /// Bouton `winit` équivalent (`None` : bouton sans nom).
    #[must_use]
    pub fn from_winit(button: winit::event::MouseButton) -> Option<Self> {
        use winit::event::MouseButton as W;
        match button {
            W::Left => Some(Self::Left),
            W::Right => Some(Self::Right),
            W::Middle => Some(Self::Middle),
            W::Back => Some(Self::Back),
            W::Forward => Some(Self::Forward),
            W::Other(_) => None,
        }
    }
}

const MOUSE_BUTTONS: [(&str, MouseButton); 5] = [
    ("Left", MouseButton::Left),
    ("Right", MouseButton::Right),
    ("Middle", MouseButton::Middle),
    ("Back", MouseButton::Back),
    ("Forward", MouseButton::Forward),
];

const MOUSE_AXES: [(&str, (bool, bool)); 4] = [
    ("X+", (true, true)),
    ("X-", (true, false)),
    ("Y+", (false, true)),
    ("Y-", (false, false)),
];

/// Noms acceptés après `Mouse:`.
#[must_use]
pub fn mouse_button_names() -> Vec<&'static str> {
    MOUSE_BUTTONS.iter().map(|(n, _)| *n).collect()
}

const BUTTONS: [(&str, Button); 20] = [
    ("South", Button::South),
    ("East", Button::East),
    ("North", Button::North),
    ("West", Button::West),
    ("C", Button::C),
    ("Z", Button::Z),
    ("LeftTrigger", Button::LeftTrigger),
    ("LeftTrigger2", Button::LeftTrigger2),
    ("RightTrigger", Button::RightTrigger),
    ("RightTrigger2", Button::RightTrigger2),
    ("Select", Button::Select),
    ("Start", Button::Start),
    ("Mode", Button::Mode),
    ("LeftThumb", Button::LeftThumb),
    ("RightThumb", Button::RightThumb),
    ("DPadUp", Button::DPadUp),
    ("DPadDown", Button::DPadDown),
    ("DPadLeft", Button::DPadLeft),
    ("DPadRight", Button::DPadRight),
    ("Unknown", Button::Unknown),
];

const AXES: [(&str, Axis); 8] = [
    ("LeftStickX", Axis::LeftStickX),
    ("LeftStickY", Axis::LeftStickY),
    ("LeftZ", Axis::LeftZ),
    ("RightStickX", Axis::RightStickX),
    ("RightStickY", Axis::RightStickY),
    ("RightZ", Axis::RightZ),
    ("DPadX", Axis::DPadX),
    ("DPadY", Axis::DPadY),
];

/// Noms de boutons acceptés après `Pad:`.
#[must_use]
pub fn pad_button_names() -> Vec<&'static str> {
    BUTTONS
        .iter()
        .map(|(n, _)| *n)
        .filter(|n| *n != "Unknown")
        .collect()
}

/// Noms d'axes acceptés après `PadAxis:` (suivis de `+` ou `-`).
#[must_use]
pub fn pad_axis_names() -> Vec<&'static str> {
    AXES.iter().map(|(n, _)| *n).collect()
}

pub(crate) fn button_name(button: Button) -> &'static str {
    BUTTONS
        .iter()
        .find(|(_, b)| *b == button)
        .map_or("Unknown", |(n, _)| n)
}

fn axis_name(axis: Axis) -> &'static str {
    AXES.iter()
        .find(|(_, a)| *a == axis)
        .map_or("Unknown", |(n, _)| n)
}

/// Noms de touches acceptés après `Key:` (sous-ensemble courant de `winit::keyboard::KeyCode`).
#[must_use]
pub fn key_names() -> &'static [String] {
    static NAMES: OnceLock<Vec<String>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut names: Vec<String> = ('A'..='Z').map(|c| format!("Key{c}")).collect();
        names.extend((0..=9).map(|d| format!("Digit{d}")));
        names.extend((0..=9).map(|d| format!("Numpad{d}")));
        names.extend((1..=12).map(|f| format!("F{f}")));
        names.extend(
            [
                "ArrowUp",
                "ArrowDown",
                "ArrowLeft",
                "ArrowRight",
                "Space",
                "Enter",
                "NumpadEnter",
                "Escape",
                "Tab",
                "Backspace",
                "Delete",
                "Insert",
                "Home",
                "End",
                "PageUp",
                "PageDown",
                "ShiftLeft",
                "ShiftRight",
                "ControlLeft",
                "ControlRight",
                "AltLeft",
                "AltRight",
                "Minus",
                "Equal",
                "Comma",
                "Period",
                "Slash",
                "Semicolon",
                "Quote",
                "BracketLeft",
                "BracketRight",
                "Backslash",
                "Backquote",
                "NumpadAdd",
                "NumpadSubtract",
            ]
            .map(str::to_owned),
        );
        names
    })
}

/// Famille d'une liaison : le joueur change celle du clavier sans toucher à celle de la manette
/// ni aux gestes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Family {
    Desk,
    Pad,
    Touch,
}

impl Binding {
    /// Nom à montrer au joueur : « W », « Espace », « Clic gauche » (`Key:KeyW`, `Key:Space`,
    /// `Mouse:Left` dans les fichiers). Une manette garde le nom des fichiers.
    #[must_use]
    pub fn label(&self) -> String {
        let text = self.to_string();
        let known = match text.as_str() {
            "Key:ArrowUp" => "↑",
            "Key:ArrowDown" => "↓",
            "Key:ArrowLeft" => "←",
            "Key:ArrowRight" => "→",
            "Key:Space" => "Espace",
            "Key:Enter" => "Entrée",
            "Key:Escape" => "Échap",
            "Key:ShiftLeft" | "Key:ShiftRight" => "Maj",
            "Key:ControlLeft" | "Key:ControlRight" => "Ctrl",
            "Mouse:Left" => "Clic gauche",
            "Mouse:Right" => "Clic droit",
            "Mouse:Middle" => "Clic molette",
            "Mouse:Back" => "Souris 4",
            "Mouse:Forward" => "Souris 5",
            "MouseAxis:X+" => "Souris →",
            "MouseAxis:X-" => "Souris ←",
            "MouseAxis:Y+" => "Souris ↑",
            "MouseAxis:Y-" => "Souris ↓",
            "Wheel:Up" => "Molette ↑",
            "Wheel:Down" => "Molette ↓",
            other => {
                let Some(key) = other.strip_prefix("Key:") else {
                    return text;
                };
                let letter = key.strip_prefix("Key").filter(|k| k.len() == 1);
                return letter
                    .or_else(|| key.strip_prefix("Digit"))
                    .unwrap_or(key)
                    .to_owned();
            }
        };
        known.to_owned()
    }

    pub(crate) fn family(&self) -> Family {
        match self {
            Self::Touch(_) => Family::Touch,
            b if b.is_gamepad() => Family::Pad,
            _ => Family::Desk,
        }
    }

    /// Liaison de manette (sinon : clavier ou souris).
    #[must_use]
    pub fn is_gamepad(&self) -> bool {
        matches!(self, Self::PadButton(_) | Self::PadAxis { .. })
    }
}

impl From<PhysicalInput> for Binding {
    fn from(input: PhysicalInput) -> Self {
        match input {
            PhysicalInput::Key(k) => Self::Key(k),
            PhysicalInput::MouseButton(b) => Self::MouseButton(b),
            PhysicalInput::PadButton(b) => Self::PadButton(b),
        }
    }
}

impl FromStr for Binding {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (kind, name) = s.split_once(':').ok_or_else(|| {
            "forme attendue « Key:<touche> », « Mouse:<bouton> », « MouseAxis:X+ », « Wheel:Up », « Pad:<bouton> », « PadAxis:<axe>+ » ou « Touch:<geste> »".to_owned()
        })?;
        match kind {
            "Key" => {
                if key_names().iter().any(|k| k == name) {
                    Ok(Binding::Key(name.to_owned()))
                } else {
                    Err(format!(
                        "touche « {name} » inconnue ; exemples : KeyW, ArrowUp, Space, Enter, Escape, Digit1, F1 (positions QWERTY : KeyW = touche Z en AZERTY)"
                    ))
                }
            }
            "Mouse" => MOUSE_BUTTONS
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, b)| Binding::MouseButton(*b))
                .ok_or_else(|| {
                    format!(
                        "bouton de souris « {name} » inconnu ; boutons : {}",
                        mouse_button_names().join(", ")
                    )
                }),
            "MouseAxis" => MOUSE_AXES
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, (horizontal, positive))| Binding::MouseAxis {
                    horizontal: *horizontal,
                    positive: *positive,
                })
                .ok_or_else(|| {
                    format!(
                        "mouvement de souris « {name} » inconnu ; mouvements : X+ (droite), X- (gauche), Y+ (haut), Y- (bas)"
                    )
                }),
            "Wheel" => match name {
                "Up" => Ok(Binding::Wheel(true)),
                "Down" => Ok(Binding::Wheel(false)),
                _ => Err(format!("cran de molette « {name} » inconnu ; crans : Up, Down")),
            },
            "Pad" => BUTTONS
                .iter()
                .find(|(n, _)| *n == name && *n != "Unknown")
                .map(|(_, b)| Binding::PadButton(*b))
                .ok_or_else(|| {
                    format!(
                        "bouton « {name} » inconnu ; boutons : {}",
                        pad_button_names().join(", ")
                    )
                }),
            "PadAxis" => {
                let (axis, positive) = if let Some(a) = name.strip_suffix('+') {
                    (a, true)
                } else if let Some(a) = name.strip_suffix('-') {
                    (a, false)
                } else {
                    return Err(format!(
                        "« {name} » : terminer par + ou - (ex. LeftStickY+)"
                    ));
                };
                AXES.iter()
                    .find(|(n, _)| *n == axis)
                    .map(|(_, a)| Binding::PadAxis { axis: *a, positive })
                    .ok_or_else(|| {
                        format!(
                            "axe « {axis} » inconnu ; axes : {}",
                            pad_axis_names().join(", ")
                        )
                    })
            }
            "Touch" => Gesture::from_name(name).map(Binding::Touch).ok_or_else(|| {
                format!(
                    "geste « {name} » inconnu ; gestes : {}",
                    gesture_names().join(", ")
                )
            }),
            other => Err(format!(
                "type « {other} » inconnu ; types : Key, Mouse, MouseAxis, Wheel, Pad, PadAxis, Touch"
            )),
        }
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Binding::Key(k) => write!(f, "Key:{k}"),
            Binding::MouseButton(b) => write!(f, "Mouse:{b:?}"),
            Binding::MouseAxis {
                horizontal,
                positive,
            } => write!(
                f,
                "MouseAxis:{}{}",
                if *horizontal { 'X' } else { 'Y' },
                if *positive { '+' } else { '-' }
            ),
            Binding::Wheel(up) => write!(f, "Wheel:{}", if *up { "Up" } else { "Down" }),
            Binding::Touch(g) => write!(f, "Touch:{}", g.name()),
            Binding::PadButton(b) => write!(f, "Pad:{}", button_name(*b)),
            Binding::PadAxis { axis, positive } => write!(
                f,
                "PadAxis:{}{}",
                axis_name(*axis),
                if *positive { '+' } else { '-' }
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_display_roundtrip() {
        for text in [
            "Key:KeyW",
            "Key:ArrowUp",
            "Mouse:Left",
            "Mouse:Forward",
            "MouseAxis:X+",
            "MouseAxis:Y-",
            "Wheel:Down",
            "Pad:South",
            "PadAxis:LeftStickY-",
            "Touch:SwipeLeft",
        ] {
            let b: Binding = text.parse().unwrap();
            assert_eq!(b.to_string(), text);
        }
    }

    #[test]
    fn errors_list_valid_names() {
        let e = "Pad:Triangle".parse::<Binding>().unwrap_err();
        assert!(e.contains("South") && e.contains("DPadUp"), "{e}");
        let e = "PadAxis:LeftStickY".parse::<Binding>().unwrap_err();
        assert!(e.contains("+ ou -"), "{e}");
        let e = "Key:Zz".parse::<Binding>().unwrap_err();
        assert!(e.contains("KeyW"), "{e}");
        let e = "Mouse:Gauche".parse::<Binding>().unwrap_err();
        assert!(e.contains("Left") && e.contains("Middle"), "{e}");
        assert!("MouseAxis:Z+".parse::<Binding>().is_err());
        assert!("Wheel:Left".parse::<Binding>().is_err());
        assert!("Souris:Gauche".parse::<Binding>().is_err());
    }
}
