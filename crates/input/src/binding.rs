use std::fmt;
use std::str::FromStr;
use std::sync::OnceLock;

use gilrs::{Axis, Button};

/// Une liaison d'`input.toml` : `Key:<nom>`, `Pad:<bouton>` ou `PadAxis:<axe>+` / `-`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Binding {
    /// Touche physique du clavier (noms `winit::keyboard::KeyCode` : `KeyW`, `ArrowUp`, `Enter`…).
    Key(String),
    /// Bouton de manette (n'importe quelle manette).
    PadButton(Button),
    /// Demi-axe de manette : `positive = true` pour `+` (droite / haut).
    PadAxis {
        /// Axe physique.
        axis: Axis,
        /// Sens retenu.
        positive: bool,
    },
}

/// Entrée physique reçue d'un périphérique.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PhysicalInput {
    /// Touche clavier (même nom que dans [`Binding::Key`]).
    Key(String),
    /// Bouton de manette.
    PadButton(Button),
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

impl FromStr for Binding {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (kind, name) = s.split_once(':').ok_or_else(|| {
            "forme attendue « Key:<touche> », « Pad:<bouton> » ou « PadAxis:<axe>+ »".to_owned()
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
            other => Err(format!(
                "type « {other} » inconnu ; types : Key, Pad, PadAxis"
            )),
        }
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Binding::Key(k) => write!(f, "Key:{k}"),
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
            "Pad:South",
            "PadAxis:LeftStickY-",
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
        assert!("Souris:Gauche".parse::<Binding>().is_err());
    }
}
