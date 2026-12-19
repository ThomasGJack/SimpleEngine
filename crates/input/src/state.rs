use std::collections::{HashMap, HashSet};

use gilrs::{Axis, Button};
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::PhysicalKey;

use crate::{Binding, InputMap, PhysicalInput};

/// Zone morte des sticks : en dessous, l'axe vaut 0.
pub const DEFAULT_DEADZONE: f32 = 0.25;
/// Au-delà de cette valeur, une action est « enfoncée ».
const PRESS_THRESHOLD: f32 = 0.5;

/// Dernier type de périphérique utilisé (pour afficher les bonnes icônes d'aide).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InputDevice {
    /// Clavier.
    #[default]
    Keyboard,
    /// Manette.
    Gamepad,
}

/// État des entrées physiques et des actions. Alimenter avec les événements, puis appeler
/// [`InputState::update`] une fois par image (ou par tick) avant de lire les actions.
#[derive(Debug, Clone)]
pub struct InputState {
    map: InputMap,
    held: HashSet<PhysicalInput>,
    axes: HashMap<Axis, f32>,
    values: HashMap<String, f32>,
    pressed: HashSet<String>,
    previous: HashSet<String>,
    deadzone: f32,
    last_device: InputDevice,
}

impl InputState {
    /// État vide pour une carte d'actions.
    #[must_use]
    pub fn new(map: InputMap) -> Self {
        Self {
            map,
            held: HashSet::new(),
            axes: HashMap::new(),
            values: HashMap::new(),
            pressed: HashSet::new(),
            previous: HashSet::new(),
            deadzone: DEFAULT_DEADZONE,
            last_device: InputDevice::Keyboard,
        }
    }

    /// Carte d'actions utilisée.
    #[must_use]
    pub fn map(&self) -> &InputMap {
        &self.map
    }

    /// Remplace la carte (rechargement d'`input.toml`) en gardant l'état physique.
    pub fn set_map(&mut self, map: InputMap) {
        self.map = map;
    }

    /// Change la zone morte des sticks (0 à 0,9).
    pub fn set_deadzone(&mut self, deadzone: f32) {
        self.deadzone = deadzone.clamp(0.0, 0.9);
    }

    /// Une entrée physique vient d'être enfoncée.
    pub fn press(&mut self, input: PhysicalInput) {
        self.last_device = device_of(&input);
        self.held.insert(input);
    }

    /// Une entrée physique vient d'être relâchée.
    pub fn release(&mut self, input: &PhysicalInput) {
        self.held.remove(input);
    }

    /// Valeur d'un axe de manette (-1 à 1).
    pub fn set_axis(&mut self, axis: Axis, value: f32) {
        let value = value.clamp(-1.0, 1.0);
        if value.abs() > self.deadzone {
            self.last_device = InputDevice::Gamepad;
        }
        self.axes.insert(axis, value);
    }

    /// Relâche tout (perte de focus de la fenêtre, déconnexion de manette).
    pub fn release_all(&mut self) {
        self.held.clear();
        self.axes.clear();
    }

    /// Traite un événement clavier `winit` (les répétitions automatiques sont ignorées).
    pub fn handle_key_event(&mut self, event: &KeyEvent) {
        if event.repeat {
            return;
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return;
        };
        let input = PhysicalInput::Key(format!("{code:?}"));
        match event.state {
            ElementState::Pressed => self.press(input),
            ElementState::Released => self.release(&input),
        }
    }

    /// Traite un bouton de manette.
    pub fn handle_pad_button(&mut self, button: Button, pressed: bool) {
        let input = PhysicalInput::PadButton(button);
        if pressed {
            self.press(input);
        } else {
            self.release(&input);
        }
    }

    /// Recalcule les actions à partir de l'état physique. À appeler une fois par image.
    pub fn update(&mut self) {
        self.previous = std::mem::take(&mut self.pressed);
        self.values.clear();
        for (action, bindings) in self.map.iter() {
            let value = bindings
                .iter()
                .map(|b| self.binding_value(b))
                .fold(0.0_f32, f32::max);
            if value > 0.0 {
                self.values.insert(action.clone(), value);
            }
            if value >= PRESS_THRESHOLD {
                self.pressed.insert(action.clone());
            }
        }
    }

    fn binding_value(&self, binding: &Binding) -> f32 {
        match binding {
            Binding::Key(k) => {
                if self.held.contains(&PhysicalInput::Key(k.clone())) {
                    1.0
                } else {
                    0.0
                }
            }
            Binding::PadButton(b) => {
                if self.held.contains(&PhysicalInput::PadButton(*b)) {
                    1.0
                } else {
                    0.0
                }
            }
            Binding::PadAxis { axis, positive } => {
                let raw = self.axes.get(axis).copied().unwrap_or(0.0);
                let signed = if *positive { raw } else { -raw };
                if signed <= self.deadzone {
                    0.0
                } else {
                    // Remise à l'échelle : la zone morte vaut 0, la butée vaut 1.
                    ((signed - self.deadzone) / (1.0 - self.deadzone)).min(1.0)
                }
            }
        }
    }

    /// L'action est enfoncée.
    #[must_use]
    pub fn pressed(&self, action: &str) -> bool {
        self.pressed.contains(action)
    }

    /// L'action vient d'être enfoncée (à cette mise à jour).
    #[must_use]
    pub fn just_pressed(&self, action: &str) -> bool {
        self.pressed.contains(action) && !self.previous.contains(action)
    }

    /// L'action vient d'être relâchée.
    #[must_use]
    pub fn just_released(&self, action: &str) -> bool {
        !self.pressed.contains(action) && self.previous.contains(action)
    }

    /// Valeur analogique de l'action (0 à 1).
    #[must_use]
    pub fn value(&self, action: &str) -> f32 {
        self.values.get(action).copied().unwrap_or(0.0)
    }

    /// Axe composé de deux actions : `positive - negative` (-1 à 1).
    #[must_use]
    pub fn axis(&self, negative: &str, positive: &str) -> f32 {
        self.value(positive) - self.value(negative)
    }

    /// Dernier périphérique utilisé.
    #[must_use]
    pub fn last_device(&self) -> InputDevice {
        self.last_device
    }
}

fn device_of(input: &PhysicalInput) -> InputDevice {
    match input {
        PhysicalInput::Key(_) => InputDevice::Keyboard,
        PhysicalInput::PadButton(_) => InputDevice::Gamepad,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> InputState {
        let map = InputMap::new()
            .with(
                "up",
                [
                    Binding::Key("ArrowUp".into()),
                    Binding::PadButton(Button::DPadUp),
                    Binding::PadAxis {
                        axis: Axis::LeftStickY,
                        positive: true,
                    },
                ],
            )
            .with(
                "down",
                [Binding::PadAxis {
                    axis: Axis::LeftStickY,
                    positive: false,
                }],
            );
        InputState::new(map)
    }

    #[test]
    fn edges_follow_updates() {
        let mut s = state();
        s.press(PhysicalInput::Key("ArrowUp".into()));
        s.update();
        assert!(s.pressed("up") && s.just_pressed("up"));
        s.update();
        assert!(s.pressed("up") && !s.just_pressed("up"));
        s.release(&PhysicalInput::Key("ArrowUp".into()));
        s.update();
        assert!(!s.pressed("up") && s.just_released("up"));
        assert_eq!(s.last_device(), InputDevice::Keyboard);
    }

    #[test]
    fn stick_deadzone_and_axis() {
        let mut s = state();
        s.set_axis(Axis::LeftStickY, 0.2);
        s.update();
        assert_eq!(s.value("up"), 0.0, "zone morte");
        s.set_axis(Axis::LeftStickY, -1.0);
        s.update();
        assert!(s.pressed("down"));
        assert_eq!(s.axis("down", "up"), -1.0);
        assert_eq!(s.last_device(), InputDevice::Gamepad);
        s.release_all();
        s.update();
        assert!(s.just_released("down"));
    }

    #[test]
    fn keyboard_and_pad_share_action() {
        let mut s = state();
        s.handle_pad_button(Button::DPadUp, true);
        s.update();
        assert!(s.just_pressed("up"));
        assert!(!s.pressed("absent"));
    }
}
