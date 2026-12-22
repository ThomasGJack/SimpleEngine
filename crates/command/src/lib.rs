//! `se_command` — système de commandes de SimpleEngine.
//!
//! Phase 3 : toute modification du monde passe par une [`Command`] (éditeur, MCP, scripts).
//! [`CommandHistory`] l'exécute, garde l'inverse pour l'annuler (undo/redo) et note chaque
//! exécution dans un [`Journal`] (source, commande, résultat).
//!
//! Les commandes désignent les entités par un [`EntityId`] stable : une entité supprimée
//! puis restaurée par undo garde le même identifiant, ce qui permet de rejouer l'historique.

mod command;
mod error;
mod file_bytes;
mod history;
mod id;
mod journal;
mod matter;
mod noise;
mod signals;

pub use command::{Command, CommandOutput, Placement, resolve_ids};
pub use error::CommandError;
pub use history::{AppliedCommand, CommandHistory, DEFAULT_HISTORY_LIMIT, HistoryStacks};
pub use id::{assign_ids, entity_by_id, existing_ids, id_of, world_snapshot};
pub use journal::{CommandSource, DEFAULT_JOURNAL_LIMIT, Journal, JournalAction, JournalEntry};
pub use matter::{MatterLibrary, MatterRequest, matter_command};
pub use noise::{NOISE_CAPACITY, Noise, Noises, SOUND_DB};
pub use se_ecs::{EntityId, EntityIndex, IdAllocator};
pub use signals::{SIGNAL_CAPACITY, SenseEvent, Signal, Signals};
