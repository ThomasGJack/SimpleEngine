//! Système d'actions de SimpleEngine : le jeu lit des **actions** (`fire`, `ui_accept`…),
//! jamais des touches. Les liaisons vivent dans `input.toml` :
//!
//! ```toml
//! version = 2
//! start = "on_foot"
//! [settings]
//! mouse_sensitivity = 0.1        # degrés par unité de mouvement
//! players = 1                    # joueurs sur le même écran
//! [actions]                      # valables partout
//! pause = ["Key:Escape", "Pad:Start"]
//! [contexts.on_foot]
//! capture_mouse = true
//! [contexts.on_foot.actions]
//! fire       = ["Mouse:Left", "Pad:RightTrigger2"]
//! look_right = ["MouseAxis:X+", "PadAxis:RightStickX+"]
//! next       = ["Wheel:Up", "Pad:DPadRight", "Touch:SwipeLeft"]
//! [assist]                       # aides aux commandes ([`InputAssist`], phase 165)
//! toggle = ["fire"]              # un appui tient, un second relâche
//! ```
//!
//! Les touches sont **physiques** (position sur le clavier) : `KeyW` est la touche Z d'un clavier
//! AZERTY. Sources : clavier et souris `winit`, manettes `gilrs`, doigts et
//! gyroscope d'un téléphone. À plusieurs sur un écran, [`LocalPlayers`] donne une manette à
//! chacun.

mod assist;
mod binding;
mod cover;
mod error;
mod gamepad;
mod gesture;
mod gyro;
mod map;
mod names;
mod one_hand;
mod players;
mod state;
mod touch;

pub use assist::{Hand, InputAssist};
pub use binding::{
    Binding, MouseButton, PhysicalInput, key_names, mouse_button_names, pad_axis_names,
    pad_button_names,
};
pub use error::InputError;
pub use gamepad::{Gamepads, MAX_RUMBLE_SECS};
pub use gesture::{Gesture, gesture_names};
pub use gilrs;
pub use gilrs::Axis;
pub use gyro::{Motion, Turning, to_screen};
pub use map::{
    INPUT_MAP_VERSION, InputContext, InputMap, InputSettings, MAX_LOCAL_PLAYERS, Rebound,
};
pub use names::action_name;
pub use one_hand::OneHandLayout;
pub use players::{LocalPlayers, PadChange, PadId};
pub use state::{Capture, DEFAULT_DEADZONE, InputDevice, InputState};
pub use touch::{
    GyroMode, TOUCH_FILE, TOUCH_ONLINE_FILE, TOUCH_VERSION, TouchControl, TouchControls,
    TouchLayout, TouchOutput, TouchSettings, TouchShape,
};
