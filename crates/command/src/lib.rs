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
pub mod prefab;
mod signals;

pub use command::{Command, CommandOutput, Placement, resolve_ids};
pub use error::CommandError;
pub use history::{AppliedCommand, CommandHistory, DEFAULT_HISTORY_LIMIT, Guard, HistoryStacks};
pub use id::{entity_by_id, existing_ids, id_of, world_snapshot};
pub use journal::{CommandSource, DEFAULT_JOURNAL_LIMIT, Journal, JournalAction, JournalEntry};
pub use matter::{MatterLibrary, MatterRequest, matter_command};
pub use noise::{NOISE_CAPACITY, Noise, Noises, SOUND_DB};
pub use se_ecs::{EntityId, EntityIndex, IdAllocator, assign_ids};
pub use signals::{SIGNAL_CAPACITY, SenseEvent, Signal, Signals};

/// Nombre et nom accordé : « 1 entité », « 3 entités ».
#[must_use]
pub fn count(n: usize, name: &str) -> String {
    format!("{n} {name}{}", if n > 1 { "s" } else { "" })
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_count_agrees_with_its_name() {
        assert_eq!(super::count(0, "entité"), "0 entité");
        assert_eq!(super::count(1, "entité"), "1 entité");
        assert_eq!(super::count(2, "entité"), "2 entités");
    }
}
