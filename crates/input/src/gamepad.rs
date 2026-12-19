use gilrs::{EventType, Gilrs};

use crate::InputState;

/// Manettes via `gilrs`. Si aucun pilote n'est disponible, reste inactif sans erreur bloquante.
pub struct Gamepads {
    gilrs: Option<Gilrs>,
    connected: usize,
}

impl Gamepads {
    /// Ouvre le sous-système manettes (message sur `stderr` s'il est indisponible).
    #[must_use]
    pub fn new() -> Self {
        match Gilrs::new() {
            Ok(gilrs) => {
                let connected = gilrs.gamepads().filter(|(_, g)| g.is_connected()).count();
                Self {
                    gilrs: Some(gilrs),
                    connected,
                }
            }
            Err(err) => {
                eprintln!("[se_input] manettes indisponibles : {err}");
                Self {
                    gilrs: None,
                    connected: 0,
                }
            }
        }
    }

    /// Vrai si le sous-système manettes fonctionne.
    #[must_use]
    pub fn available(&self) -> bool {
        self.gilrs.is_some()
    }

    /// Nombre de manettes branchées.
    #[must_use]
    pub fn connected(&self) -> usize {
        self.connected
    }

    /// Vide la file d'événements des manettes dans `state`.
    pub fn poll(&mut self, state: &mut InputState) {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return;
        };
        while let Some(event) = gilrs.next_event() {
            match event.event {
                EventType::ButtonPressed(button, _) => state.handle_pad_button(button, true),
                EventType::ButtonReleased(button, _) => state.handle_pad_button(button, false),
                EventType::AxisChanged(axis, value, _) => state.set_axis(axis, value),
                EventType::Connected => self.connected += 1,
                EventType::Disconnected => {
                    self.connected = self.connected.saturating_sub(1);
                    state.release_all();
                }
                _ => {}
            }
        }
    }
}

impl Default for Gamepads {
    fn default() -> Self {
        Self::new()
    }
}
