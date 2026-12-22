//! Replays `.sereplay` : état du monde enregistré tick par tick (deltas), relu à n'importe
//! quel tick.
//!
//! ```json
//! {"version": 1, "tick_rate": 20.0, "start_tick": 0, "end_tick": 2,
//!  "frames": [
//!    {"tick": 0, "set": {"1": {"Name": "balle", "Transform": {"translation": [0, 0]}}}},
//!    {"tick": 1, "set": {"1": {"Transform": {"translation": [0.1, 0]}}}},
//!    {"tick": 2, "despawned": [1]}
//!  ]}
//! ```
//!
//! Le premier enregistrement contient tout le monde ; les suivants seulement ce qui change.

use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use bevy_ecs::world::World;
use se_command::{Command, EntityId, world_snapshot};
use se_core::{Engine, Tick};
use se_ecs::{ComponentRegistry, SerializedComponents};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::CineError;

/// Version du format `.sereplay`.
pub const REPLAY_VERSION: u32 = 1;
/// Extension des replays.
pub const REPLAY_EXTENSION: &str = "sereplay";

/// État complet du monde : composants enregistrés par ID d'entité.
pub type WorldState = BTreeMap<EntityId, SerializedComponents>;

/// Changements d'un tick.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplayFrame {
    /// Tick enregistré.
    pub tick: u64,
    /// Composants ajoutés ou modifiés, par ID d'entité.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub set: BTreeMap<u64, SerializedComponents>,
    /// Composants retirés, par ID d'entité.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub removed: BTreeMap<u64, Vec<String>>,
    /// Entités disparues.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub despawned: Vec<u64>,
}

impl ReplayFrame {
    fn is_empty(&self) -> bool {
        self.set.is_empty() && self.removed.is_empty() && self.despawned.is_empty()
    }
}

/// Un replay (fichier `.sereplay`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Replay {
    /// Version du format ([`REPLAY_VERSION`]).
    pub version: u32,
    /// Fréquence de la logique pendant l'enregistrement (Hz).
    pub tick_rate: f64,
    /// Premier tick enregistré.
    pub start_tick: u64,
    /// Dernier tick enregistré.
    pub end_tick: u64,
    /// Deltas, par tick croissant (les ticks sans changement sont omis).
    pub frames: Vec<ReplayFrame>,
}

impl Replay {
    /// Replay vide.
    #[must_use]
    pub fn new(tick_rate: f64) -> Self {
        Self {
            version: REPLAY_VERSION,
            tick_rate,
            start_tick: 0,
            end_tick: 0,
            frames: Vec::new(),
        }
    }

    /// Lit un replay JSON (`file` sert aux messages d'erreur).
    ///
    /// # Errors
    /// JSON invalide, version inconnue, durée ou cadence impossible.
    pub fn from_json(text: &str, file: &str) -> Result<Self, CineError> {
        let value: Value = serde_json::from_str(text).map_err(|e| CineError::Parse {
            file: file.to_owned(),
            message: e.to_string(),
        })?;
        let found = value.get("version").and_then(Value::as_u64).unwrap_or(0);
        if found != u64::from(REPLAY_VERSION) {
            return Err(CineError::Version {
                file: file.to_owned(),
                found: u32::try_from(found).unwrap_or(u32::MAX),
                expected: REPLAY_VERSION,
            });
        }
        let replay: Self = serde_json::from_value(value).map_err(|e| CineError::Parse {
            file: file.to_owned(),
            message: e.to_string(),
        })?;
        let wrong = if replay.end_tick < replay.start_tick {
            format!(
                "fin au tick {} avant le début au tick {}",
                replay.end_tick, replay.start_tick
            )
        } else if !(replay.tick_rate > 0.0 && replay.tick_rate <= 1000.0) {
            format!("{} ticks par seconde : de 1 à 1000", replay.tick_rate)
        } else {
            return Ok(replay);
        };
        Err(CineError::Parse {
            file: file.to_owned(),
            message: wrong,
        })
    }

    /// JSON compact (un replay peut être long), sortie déterministe.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Durée en secondes.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn duration(&self) -> f64 {
        (self.end_tick - self.start_tick) as f64 / self.tick_rate.max(1.0)
    }

    /// Tick correspondant à `seconds` depuis le début (borné).
    #[must_use]
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    pub fn tick_at(&self, seconds: f64) -> u64 {
        let t = (seconds.max(0.0) * self.tick_rate).floor() as u64;
        self.start_tick.saturating_add(t).min(self.end_tick)
    }

    /// État du monde à la fin du tick `tick` (avant le premier : état initial).
    #[must_use]
    pub fn state_at(&self, tick: u64) -> WorldState {
        let mut state = WorldState::new();
        for (i, frame) in self.frames.iter().enumerate() {
            if i > 0 && frame.tick > tick {
                break;
            }
            for id in &frame.despawned {
                state.remove(&EntityId(*id));
            }
            for (id, names) in &frame.removed {
                if let Some(comps) = state.get_mut(&EntityId(*id)) {
                    for name in names {
                        comps.remove(name);
                    }
                }
            }
            for (id, comps) in &frame.set {
                let entry = state.entry(EntityId(*id)).or_default();
                for (name, value) in comps {
                    entry.insert(name.clone(), value.clone());
                }
            }
        }
        state
    }

    fn push(&mut self, tick: u64, previous: &WorldState, next: &WorldState) {
        let frame = diff(tick, previous, next);
        if self.frames.is_empty() {
            self.start_tick = tick;
            self.frames.push(frame);
        } else if !frame.is_empty() {
            self.frames.push(frame);
        }
        self.end_tick = tick;
    }
}

fn diff(tick: u64, previous: &WorldState, next: &WorldState) -> ReplayFrame {
    let mut frame = ReplayFrame {
        tick,
        ..ReplayFrame::default()
    };
    for id in previous.keys() {
        if !next.contains_key(id) {
            frame.despawned.push(id.0);
        }
    }
    for (id, comps) in next {
        let before = previous.get(id);
        let changed: SerializedComponents = comps
            .iter()
            .filter(|(name, value)| before.and_then(|b| b.get(*name)) != Some(*value))
            .map(|(n, v)| (n.clone(), v.clone()))
            .collect();
        if !changed.is_empty() {
            frame.set.insert(id.0, changed);
        }
        if let Some(before) = before {
            let gone: Vec<String> = before
                .keys()
                .filter(|n| !comps.contains_key(*n))
                .cloned()
                .collect();
            if !gone.is_empty() {
                frame.removed.insert(id.0, gone);
            }
        }
    }
    frame
}

/// Enregistreur de replay (ressource ECS). Actif tant qu'il est dans le monde et `active`.
#[derive(Resource, Clone)]
pub struct ReplayRecorder {
    registry: ComponentRegistry,
    last: WorldState,
    replay: Replay,
    /// `false` : en pause (les ticks ne sont pas enregistrés).
    pub active: bool,
    /// Fichier de destination choisi par l'appelant (MCP, éditeur).
    pub path: Option<String>,
    /// Dernière erreur d'enregistrement.
    pub last_error: Option<String>,
}

impl ReplayRecorder {
    /// Enregistreur pour les composants de `registry`, logique à `tick_rate` Hz.
    #[must_use]
    pub fn new(registry: ComponentRegistry, tick_rate: f64) -> Self {
        Self {
            registry,
            last: WorldState::new(),
            replay: Replay::new(tick_rate),
            active: true,
            path: None,
            last_error: None,
        }
    }

    /// Enregistre l'état actuel du monde pour le tick `tick`.
    ///
    /// # Errors
    /// Composant non sérialisable.
    pub fn capture_at(&mut self, world: &mut World, tick: u64) -> Result<(), CineError> {
        let state = world_snapshot(world, &self.registry)?;
        self.replay.push(tick, &self.last, &state);
        self.last = state;
        Ok(())
    }

    /// Enregistre l'état actuel du monde au tick de la ressource [`Tick`].
    ///
    /// # Errors
    /// Composant non sérialisable.
    pub fn capture(&mut self, world: &mut World) -> Result<(), CineError> {
        let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
        self.capture_at(world, tick)
    }

    /// Ticks enregistrés jusqu'ici.
    #[must_use]
    pub fn recorded_ticks(&self) -> u64 {
        if self.replay.frames.is_empty() {
            0
        } else {
            self.replay.end_tick - self.replay.start_tick + 1
        }
    }

    /// Replay enregistré.
    #[must_use]
    pub fn replay(&self) -> &Replay {
        &self.replay
    }

    /// Termine l'enregistrement.
    #[must_use]
    pub fn finish(self) -> Replay {
        self.replay
    }
}

/// Système exclusif : enregistre le tick en cours si un [`ReplayRecorder`] actif est présent.
pub fn record_replay_system(world: &mut World) {
    let Some(mut recorder) = world.remove_resource::<ReplayRecorder>() else {
        return;
    };
    if recorder.active
        && let Err(e) = recorder.capture(world)
    {
        recorder.last_error = Some(e.to_string());
    }
    world.insert_resource(recorder);
}

#[derive(Resource)]
struct ReplaySystemInstalled;

/// Ajoute [`record_replay_system`] à la logique du moteur (une seule fois).
pub fn install_replay_system(engine: &mut Engine) {
    if engine.world.contains_resource::<ReplaySystemInstalled>() {
        return;
    }
    engine.world.insert_resource(ReplaySystemInstalled);
    engine.add_fixed_systems(record_replay_system);
}

/// Commandes qui amènent le monde à l'état `target` (entités créées avec leur ID,
/// supprimées, composants posés ou retirés). À exécuter en un `Command::Batch` annulable.
///
/// # Errors
/// Composant non sérialisable.
pub fn state_commands(
    world: &mut World,
    registry: &ComponentRegistry,
    target: &WorldState,
) -> Result<Vec<Command>, CineError> {
    let current = world_snapshot(world, registry)?;
    let mut commands = Vec::new();
    for id in current.keys() {
        if !target.contains_key(id) {
            commands.push(Command::DeleteEntity { id: *id });
        }
    }
    for (id, comps) in target {
        let Some(now) = current.get(id) else {
            commands.push(Command::CreateEntity {
                id: Some(*id),
                components: comps.clone(),
                scene_order: None,
            });
            continue;
        };
        for (name, value) in comps {
            if now.get(name) != Some(value) {
                commands.push(Command::SetComponent {
                    id: *id,
                    name: name.clone(),
                    value: value.clone(),
                });
            }
        }
        for name in now.keys() {
            if !comps.contains_key(name) {
                commands.push(Command::RemoveComponent {
                    id: *id,
                    name: name.clone(),
                });
            }
        }
    }
    Ok(commands)
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_command::{CommandHistory, CommandSource};
    use serde_json::json;

    fn set(engine: &mut Engine, history: &mut CommandHistory, command: Command) {
        history
            .execute(
                &mut engine.world,
                &engine.registry,
                CommandSource::Engine,
                command,
            )
            .unwrap();
    }

    #[test]
    fn records_ticks_then_seeks_any_tick() {
        let mut engine = Engine::new(20.0).unwrap();
        let mut history = CommandHistory::default();
        install_replay_system(&mut engine);
        install_replay_system(&mut engine); // idempotent
        set(
            &mut engine,
            &mut history,
            Command::CreateEntity {
                id: None,
                components: [("Name".to_owned(), json!("balle"))].into(),
                scene_order: None,
            },
        );
        engine
            .world
            .insert_resource(ReplayRecorder::new(engine.registry.clone(), 20.0));
        let mut positions = Vec::new();
        for i in 0..10u32 {
            let x = f64::from(i) * 0.5;
            set(
                &mut engine,
                &mut history,
                Command::SetComponent {
                    id: EntityId(1),
                    name: "Transform".into(),
                    value: json!({"translation": [x, 0.0]}),
                },
            );
            positions.push(x);
            engine.tick();
        }
        let recorder = engine.world.remove_resource::<ReplayRecorder>().unwrap();
        assert_eq!(recorder.recorded_ticks(), 10);
        let replay = Replay::from_json(&recorder.finish().to_json(), "r.sereplay").unwrap();
        assert_eq!((replay.start_tick, replay.end_tick), (0, 9));
        assert!((replay.duration() - 0.45).abs() < 1e-9);

        // Seek au tick 4, puis retour en arrière au tick 1 : le monde suit exactement.
        for tick in [4u64, 1, 9] {
            let state = replay.state_at(tick);
            let commands = state_commands(&mut engine.world, &engine.registry, &state).unwrap();
            set(
                &mut engine,
                &mut history,
                Command::Batch {
                    label: format!("replay tick {tick}"),
                    commands,
                },
            );
            let snap = world_snapshot(&mut engine.world, &engine.registry).unwrap();
            assert_eq!(snap, state);
            let x = snap[&EntityId(1)]["Transform"]["translation"][0]
                .as_f64()
                .unwrap();
            #[allow(clippy::cast_possible_truncation)]
            let expected = positions[tick as usize];
            assert!((x - expected).abs() < 1e-6, "tick {tick} : {x}");
        }
    }
}
