//! Système d'actions de SimpleEngine : le jeu lit des **actions** (`p1_up`, `ui_accept`…),
//! jamais des touches. Les liaisons vivent dans `input.toml` :
//!
//! ```toml
//! version = 1
//! [actions]
//! ui_up     = ["Key:ArrowUp", "Key:KeyW", "Pad:DPadUp", "PadAxis:LeftStickY+"]
//! ui_accept = ["Key:Enter", "Key:Space", "Pad:South"]
//! ```
//!
//! Les touches sont **physiques** (position sur le clavier) : `KeyW` est la touche Z d'un clavier
//! AZERTY. Sources : clavier `winit`, manettes `gilrs`.

mod binding;
mod error;
mod gamepad;
mod map;
mod state;

pub use binding::{Binding, PhysicalInput, key_names, pad_axis_names, pad_button_names};
pub use error::InputError;
pub use gamepad::Gamepads;
pub use gilrs;
pub use map::{INPUT_MAP_VERSION, InputMap};
pub use state::{DEFAULT_DEADZONE, InputDevice, InputState};
