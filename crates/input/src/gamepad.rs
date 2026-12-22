use std::collections::{BTreeSet, HashMap};
use std::time::{Duration, Instant};

use gilrs::ff::{BaseEffect, BaseEffectType, Effect, EffectBuilder, Repeat, Replay, Ticks};
use gilrs::{EventType, GamepadId, Gilrs};

use crate::{InputState, LocalPlayers, PadChange, PadId};

/// Durée maximale d'une vibration, en secondes.
pub const MAX_RUMBLE_SECS: f32 = 10.0;

/// Manettes via `gilrs`. Si aucun pilote n'est disponible, reste inactif sans erreur bloquante.
pub struct Gamepads {
    gilrs: Option<Gilrs>,
    connected: BTreeSet<PadId>,
    /// Vibration en cours de chaque manette, et sa fin (l'effet s'arrête s'il est détruit).
    rumbles: HashMap<PadId, (Effect, Instant)>,
}

impl Gamepads {
    /// Ouvre le sous-système manettes (message sur `stderr` s'il est indisponible).
    #[must_use]
    pub fn new() -> Self {
        let gilrs = Gilrs::new()
            .map_err(|err| eprintln!("[se_input] manettes indisponibles : {err}"))
            .ok();
        let connected = gilrs.as_ref().map_or_else(BTreeSet::new, |g| {
            g.gamepads()
                .filter(|(_, pad)| pad.is_connected())
                .map(|(id, _)| id.into())
                .collect()
        });
        Self {
            gilrs,
            connected,
            rumbles: HashMap::new(),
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
        self.connected.len()
    }

    /// Nom d'une manette branchée.
    #[must_use]
    pub fn name(&self, pad: PadId) -> Option<String> {
        let gilrs = self.gilrs.as_ref()?;
        gilrs
            .gamepads()
            .find(|(id, _)| PadId::from(*id) == pad)
            .map(|(_, g)| g.name().to_owned())
    }

    /// Vide la file d'événements de toutes les manettes dans `state` (un seul joueur).
    pub fn poll(&mut self, state: &mut InputState) {
        self.events(|_, event| match event {
            EventType::ButtonPressed(button, _) => state.handle_pad_button(button, true),
            EventType::ButtonReleased(button, _) => state.handle_pad_button(button, false),
            EventType::AxisChanged(axis, value, _) => state.set_axis(axis, value),
            EventType::Disconnected => state.release_gamepad(),
            _ => {}
        });
    }

    /// Vide la file d'événements : chaque manette commande son joueur. Renvoie les manettes
    /// branchées et débranchées.
    pub fn poll_players(&mut self, players: &mut LocalPlayers) -> Vec<PadChange> {
        // Manettes déjà là au lancement (elles n'annoncent pas toujours leur branchement).
        let mut changes: Vec<PadChange> = self
            .connected
            .iter()
            .filter_map(|&pad| players.pad_connected(pad))
            .collect();
        self.events(|pad, event| match event {
            EventType::ButtonPressed(button, _) => players.pad_button(pad, button, true),
            EventType::ButtonReleased(button, _) => players.pad_button(pad, button, false),
            EventType::AxisChanged(axis, value, _) => players.pad_axis(pad, axis, value),
            EventType::Connected => changes.extend(players.pad_connected(pad)),
            EventType::Disconnected => changes.extend(players.pad_disconnected(pad)),
            _ => {}
        });
        changes
    }

    fn events(&mut self, mut handle: impl FnMut(PadId, EventType)) {
        let now = Instant::now();
        self.rumbles.retain(|_, (_, end)| *end > now);
        let Some(gilrs) = self.gilrs.as_mut() else {
            return;
        };
        while let Some(event) = gilrs.next_event() {
            let pad = PadId::from(event.id);
            match event.event {
                EventType::Connected => {
                    self.connected.insert(pad);
                }
                EventType::Disconnected => {
                    self.connected.remove(&pad);
                    self.rumbles.remove(&pad);
                }
                _ => {}
            }
            handle(pad, event.event);
        }
    }

    /// Fait vibrer une manette : moteur lourd `strong` et léger `weak` (0 à 1) pendant
    /// `seconds`. Remplace la vibration en cours ; tout à 0 l'arrête. Faux si la manette est
    /// absente ou ne sait pas vibrer.
    pub fn rumble(&mut self, pad: PadId, strong: f32, weak: f32, seconds: f32) -> bool {
        self.rumbles.remove(&pad);
        let level = |v: f32| (v.clamp(0.0, 1.0) * f32::from(u16::MAX)) as u16;
        let (strong, weak) = (level(strong), level(weak));
        let seconds = if seconds.is_finite() {
            seconds.clamp(0.0, MAX_RUMBLE_SECS)
        } else {
            0.0
        };
        let Some(gilrs) = self.gilrs.as_mut() else {
            return false;
        };
        let target: Option<GamepadId> = gilrs
            .gamepads()
            .find(|(id, g)| PadId::from(*id) == pad && g.is_connected() && g.is_ff_supported())
            .map(|(id, _)| id);
        let Some(target) = target else {
            return false;
        };
        let length = Duration::from_secs_f32(seconds);
        if (strong == 0 && weak == 0) || length.is_zero() {
            return true;
        }
        let play_for = Ticks::from_ms(length.as_millis() as u32);
        let motor = |kind| BaseEffect {
            kind,
            scheduling: Replay {
                play_for,
                ..Replay::default()
            },
            ..BaseEffect::default()
        };
        let effect = EffectBuilder::new()
            .add_effect(motor(BaseEffectType::Strong { magnitude: strong }))
            .add_effect(motor(BaseEffectType::Weak { magnitude: weak }))
            .repeat(Repeat::For(play_for))
            .gamepads(&[target])
            .finish(gilrs);
        match effect.and_then(|e| e.play().map(|()| e)) {
            Ok(effect) => {
                self.rumbles.insert(pad, (effect, Instant::now() + length));
                true
            }
            Err(err) => {
                eprintln!("[se_input] vibration refusée : {err}");
                false
            }
        }
    }
}

impl Default for Gamepads {
    fn default() -> Self {
        Self::new()
    }
}
