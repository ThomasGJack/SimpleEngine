//! Touches du jeu, écrites comme le joueur les voit : `bind: "Touches.race_throttle"` montre
//! « Haut ou Z » au clavier et « RT ou A » à la manette. Les actions viennent d'`input.toml` et
//! des choix du joueur ; quelques-unes sont fixées par le moteur ([`BUILT_IN`]).

use std::collections::BTreeMap;

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_input::{Binding, InputDevice, InputMap};
use winit::event::KeyEvent;
use winit::keyboard::{Key, PhysicalKey};

/// Nom de l'entité dans un chemin `bind`.
pub const KEYS: &str = "Touches";

/// Champ du dernier périphérique utilisé : `keyboard`, `gamepad` ou `touch`.
pub const DEVICE: &str = "device";

/// Gestes que le moteur gère lui-même en ligne : nom, clavier, manette.
pub const BUILT_IN: [(&str, &str, &str); 9] = [
    ("move", "KeyW KeyA KeyS KeyD", "Stick gauche"),
    ("jump", "Space", "A"),
    ("crouch", "ControlLeft", "B"),
    ("vehicle", "KeyF", "Y"),
    ("interact", "KeyE", "X"),
    ("chat", "Enter", ""),
    ("players", "Tab", "Select"),
    ("pause", "Escape", "Start"),
    ("map", "KeyM", "Select"),
];

/// Lettres d'un clavier français, tant que le joueur n'a pas appuyé dessus.
const AZERTY: [(&str, &str); 5] = [
    ("KeyQ", "A"),
    ("KeyW", "Z"),
    ("KeyA", "Q"),
    ("KeyZ", "W"),
    ("Semicolon", "M"),
];

/// Lettres apprises en jouant : touche physique → ce qui est écrit dessus.
#[derive(Resource, Debug, Clone, Default)]
struct Letters(BTreeMap<String, String>);

/// Textes affichés.
#[derive(Resource, Debug, Clone, Default, PartialEq, Eq)]
struct KeyLabels(BTreeMap<String, String>);

/// Texte de l'action `name` (`None` : action inconnue).
#[must_use]
pub fn value(world: &World, name: &str) -> Option<serde_json::Value> {
    let labels = world.get_resource::<KeyLabels>()?;
    Some(labels.0.get(name)?.clone().into())
}

/// Retient ce que le clavier du joueur écrit avec cette touche.
pub fn learn(world: &mut World, event: &KeyEvent) {
    let (PhysicalKey::Code(code), Key::Character(text)) = (event.physical_key, &event.logical_key)
    else {
        return;
    };
    let mut chars = text.chars();
    if let (Some(c), None) = (chars.next(), chars.next())
        && c.is_alphabetic()
    {
        let mut letters = world.get_resource_or_insert_with(Letters::default);
        let (key, text) = (format!("{code:?}"), c.to_uppercase().to_string());
        if letters.0.get(&key) != Some(&text) {
            letters.0.insert(key, text);
        }
    }
}

/// Met à jour les textes d'après les touches `map` et le dernier périphérique utilisé.
pub fn publish(world: &mut World, map: Option<&InputMap>, device: InputDevice) {
    let french = world
        .get_resource::<se_script::ScriptI18n>()
        .is_none_or(|i| i.0.language().starts_with("fr"));
    let letters = world.get_resource::<Letters>().cloned().unwrap_or_default();
    let key = |code: &str| key_text(code, &letters.0, french);
    let pad = device == InputDevice::Gamepad;
    let mut labels: BTreeMap<String, String> = BUILT_IN
        .iter()
        .map(|(name, keys, button)| {
            let text = if pad && !button.is_empty() {
                (*button).to_owned()
            } else {
                keys.split(' ').map(key).collect::<Vec<_>>().join(" ")
            };
            ((*name).to_owned(), text)
        })
        .collect();
    for action in map.into_iter().flat_map(InputMap::actions) {
        let bindings = map.map_or(&[][..], |m| m.bindings(action));
        let mine = |b: &&Binding| {
            matches!(b, Binding::PadButton(_) | Binding::PadAxis { .. }) == pad
                && (pad || !matches!(b, Binding::Touch(_)))
        };
        let mut texts: Vec<String> = Vec::new();
        for binding in bindings.iter().filter(mine) {
            let text = binding_text(binding, &key);
            if texts.len() < 2 && !texts.contains(&text) {
                texts.push(text);
            }
        }
        labels.insert(action.to_owned(), texts.join(" ou "));
    }
    let device = match device {
        InputDevice::Keyboard => "keyboard",
        InputDevice::Gamepad => "gamepad",
        InputDevice::Touch => "touch",
    };
    labels.insert(DEVICE.to_owned(), device.to_owned());
    let labels = KeyLabels(labels);
    if world.get_resource::<KeyLabels>() != Some(&labels) {
        world.insert_resource(labels);
    }
}

/// Sans fenêtre (capture, IA), personne n'a encore écrit les textes : ceux du clavier.
pub(crate) fn ensure(world: &mut World) {
    if !world.contains_resource::<KeyLabels>() {
        publish(world, None, InputDevice::Keyboard);
    }
}

fn key_text(code: &str, letters: &BTreeMap<String, String>, french: bool) -> String {
    if let Some(letter) = letters.get(code) {
        return letter.clone();
    }
    if french && let Some((_, letter)) = AZERTY.iter().find(|(k, _)| *k == code) {
        return (*letter).to_owned();
    }
    let named = match code {
        "ArrowUp" => "Haut",
        "ArrowDown" => "Bas",
        "ArrowLeft" => "Gauche",
        "ArrowRight" => "Droite",
        "Space" => "Espace",
        "Enter" => "Entrée",
        "NumpadEnter" => "Entrée (pavé)",
        "Escape" => "Échap",
        "ShiftLeft" | "ShiftRight" => "Maj",
        "ControlLeft" | "ControlRight" => "Ctrl",
        "AltLeft" => "Alt",
        "AltRight" => "Alt Gr",
        "Backspace" => "Retour arrière",
        "Delete" => "Suppr",
        other => other
            .strip_prefix("Key")
            .or_else(|| other.strip_prefix("Digit"))
            .unwrap_or(other),
    };
    named.to_owned()
}

fn binding_text(binding: &Binding, key: &dyn Fn(&str) -> String) -> String {
    let raw = binding.to_string();
    let name = raw.split_once(':').map_or(raw.as_str(), |(_, n)| n);
    let text = match binding {
        Binding::Key(code) => return key(code),
        Binding::PadButton(_) => match name {
            "South" => "A",
            "East" => "B",
            "West" => "X",
            "North" => "Y",
            "LeftTrigger" => "LB",
            "RightTrigger" => "RB",
            "LeftTrigger2" => "LT",
            "RightTrigger2" => "RT",
            "DPadUp" => "Croix haut",
            "DPadDown" => "Croix bas",
            "DPadLeft" => "Croix gauche",
            "DPadRight" => "Croix droite",
            "LeftThumb" => "Stick gauche enfoncé",
            "RightThumb" => "Stick droit enfoncé",
            other => other,
        },
        Binding::PadAxis { .. } if name.starts_with("LeftStick") => "Stick gauche",
        Binding::PadAxis { .. } if name.starts_with("RightStick") => "Stick droit",
        Binding::MouseButton(_) => match name {
            "Left" => "Clic gauche",
            "Right" => "Clic droit",
            "Middle" => "Clic molette",
            other => other,
        },
        Binding::MouseAxis { .. } => "Souris",
        Binding::Wheel(_) => "Molette",
        _ => name,
    };
    text.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn labels_follow_the_device_and_the_keyboard() {
        let map = InputMap::from_toml_str(
            "version = 1\n[actions]\n\
             gaz = [\"Key:ArrowUp\", \"Key:KeyW\", \"Pad:RightTrigger2\", \"Pad:South\"]\n\
             klaxon = [\"Key:KeyL\", \"PadAxis:LeftStickX-\", \"PadAxis:LeftStickX+\"]",
            Path::new("test"),
        )
        .unwrap();
        let mut world = World::new();
        let mut read = |device, letters: Option<Letters>, name: &str| {
            if let Some(letters) = letters {
                world.insert_resource(letters);
            }
            publish(&mut world, Some(&map), device);
            value(&world, name).unwrap().as_str().unwrap().to_owned()
        };
        assert_eq!(read(InputDevice::Keyboard, None, "gaz"), "Haut ou Z");
        assert_eq!(read(InputDevice::Keyboard, None, "move"), "Z Q S D");
        assert_eq!(read(InputDevice::Gamepad, None, "gaz"), "RT ou A");
        assert_eq!(read(InputDevice::Gamepad, None, "klaxon"), "Stick gauche");
        assert_eq!(read(InputDevice::Gamepad, None, "players"), "Select");
        assert_eq!(read(InputDevice::Gamepad, None, "chat"), "Entrée");
        assert_eq!(read(InputDevice::Gamepad, None, DEVICE), "gamepad");
        // Clavier QWERTY : la touche appuyée écrit « W ».
        let qwerty = Letters([("KeyW".to_owned(), "W".to_owned())].into());
        assert_eq!(
            read(InputDevice::Keyboard, Some(qwerty), "gaz"),
            "Haut ou W"
        );
    }
}
