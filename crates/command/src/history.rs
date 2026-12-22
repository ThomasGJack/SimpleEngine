//! Exécution des commandes avec historique undo/redo.

use std::collections::VecDeque;

use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;

use crate::{Command, CommandError, CommandOutput, CommandSource, Journal, JournalAction};

/// Nombre de pas d'annulation gardés par défaut.
pub const DEFAULT_HISTORY_LIMIT: usize = 1_000;

#[derive(Debug, Clone)]
struct Done {
    command: Command,
    inverse: Command,
    source: CommandSource,
}

/// Exécuteur de commandes : historique d'annulation, de rétablissement et journal.
#[derive(Debug, Clone)]
pub struct CommandHistory {
    undo: VecDeque<Done>,
    redo: Vec<Done>,
    limit: usize,
    /// Journal de toutes les exécutions (réussies ou non).
    pub journal: Journal,
    /// Phase 58 : garder les commandes réellement appliquées (IDs résolus), pour les
    /// diffuser aux autres éditeurs (édition à plusieurs).
    record_applied: bool,
    applied: Vec<Command>,
    /// Compteur de modifications du monde (exécution, annulation, rétablissement réussis,
    /// hors écriture de fichiers seule) :
    /// l'éditeur le compare à celui de la dernière sauvegarde pour savoir s'il reste des
    /// modifications non enregistrées.
    revision: u64,
}

/// Retire d'une annulation ce que la simulation a déjà fait elle-même : un composant à enlever
/// qui n'est plus là (source de chaleur épuisée), une entité à supprimer qui a disparu (jet
/// d'eau vide). Le reste de l'annulation s'applique normalement.
fn without_done(command: Command, world: &mut World, registry: &ComponentRegistry) -> Command {
    let keep = |command: &Command, world: &mut World| match command {
        Command::RemoveComponent { id, name } => crate::entity_by_id(world, *id)
            .map_or(true, |e| !matches!(registry.get(world, e, name), Ok(None))),
        Command::DeleteEntity { id } => crate::entity_by_id(world, *id).is_ok(),
        _ => true,
    };
    match command {
        Command::Batch { label, commands } => Command::Batch {
            label,
            commands: commands.into_iter().filter(|c| keep(c, world)).collect(),
        },
        single if !keep(&single, world) => Command::Batch {
            label: "déjà fait".to_owned(),
            commands: Vec::new(),
        },
        single => single,
    }
}

impl Default for CommandHistory {
    fn default() -> Self {
        Self::with_limit(DEFAULT_HISTORY_LIMIT)
    }
}

impl CommandHistory {
    /// Historique gardant au plus `limit` pas d'annulation.
    #[must_use]
    pub fn with_limit(limit: usize) -> Self {
        Self {
            undo: VecDeque::new(),
            redo: Vec::new(),
            limit: limit.max(1),
            journal: Journal::default(),
            record_applied: false,
            applied: Vec::new(),
            revision: 0,
        }
    }

    /// Exécute `command` pour `source`, l'ajoute à l'historique et au journal.
    /// Une nouvelle commande vide la pile de rétablissement.
    ///
    /// # Errors
    /// L'erreur de la commande ; le monde n'est pas modifié et l'historique non plus.
    pub fn execute(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        source: CommandSource,
        mut command: Command,
    ) -> Result<CommandOutput, CommandError> {
        if self.record_applied {
            crate::command::resolve_ids(&mut command, world);
        }
        let touches_world = touches_world(&command);
        match command.clone().apply(world, registry) {
            Ok((output, inverse)) => {
                if self.record_applied {
                    self.applied.push(command.clone());
                }
                self.journal.push(
                    source.clone(),
                    JournalAction::Execute,
                    command.clone(),
                    Ok(output.summary.clone()),
                );
                if self.undo.len() == self.limit {
                    self.undo.pop_front();
                }
                self.undo.push_back(Done {
                    command,
                    inverse,
                    source,
                });
                self.redo.clear();
                self.revision += u64::from(touches_world);
                Ok(output)
            }
            Err(e) => {
                self.journal
                    .push(source, JournalAction::Execute, command, Err(e.to_string()));
                Err(e)
            }
        }
    }

    /// Annule la dernière commande.
    ///
    /// # Errors
    /// [`CommandError::NothingTo`] si l'historique est vide, ou l'erreur de l'inverse si le
    /// monde a été modifié hors du système de commandes.
    pub fn undo(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        source: CommandSource,
    ) -> Result<CommandOutput, CommandError> {
        let done = self
            .undo
            .pop_back()
            .ok_or(CommandError::NothingTo("rien à annuler"))?;
        match without_done(done.inverse.clone(), world, registry).apply(world, registry) {
            Ok((output, inverse)) => {
                if self.record_applied {
                    self.applied.push(done.inverse.clone());
                }
                self.journal.push(
                    source,
                    JournalAction::Undo,
                    done.command.clone(),
                    Ok(output.summary.clone()),
                );
                self.revision += u64::from(touches_world(&done.command));
                self.redo.push(Done { inverse, ..done });
                Ok(output)
            }
            Err(e) => {
                self.journal.push(
                    source,
                    JournalAction::Undo,
                    done.command,
                    Err(e.to_string()),
                );
                Err(e)
            }
        }
    }

    /// Rétablit la dernière commande annulée.
    ///
    /// # Errors
    /// [`CommandError::NothingTo`] si rien n'a été annulé, ou l'erreur de la commande.
    pub fn redo(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        source: CommandSource,
    ) -> Result<CommandOutput, CommandError> {
        let done = self
            .redo
            .pop()
            .ok_or(CommandError::NothingTo("rien à rétablir"))?;
        // `done.inverse` est ici la commande d'origine, avec les IDs déjà attribués.
        match without_done(done.inverse.clone(), world, registry).apply(world, registry) {
            Ok((output, inverse)) => {
                if self.record_applied {
                    self.applied.push(done.inverse.clone());
                }
                self.journal.push(
                    source,
                    JournalAction::Redo,
                    done.command.clone(),
                    Ok(output.summary.clone()),
                );
                self.revision += u64::from(touches_world(&done.command));
                self.undo.push_back(Done { inverse, ..done });
                Ok(output)
            }
            Err(e) => {
                self.journal.push(
                    source,
                    JournalAction::Redo,
                    done.command,
                    Err(e.to_string()),
                );
                Err(e)
            }
        }
    }

    /// Exécute `command` et la joint à la dernière commande : les deux s'annulent d'un coup.
    /// Sert aux conséquences calculées d'une modification (route refaite quand un point de
    /// circuit bouge). Sans commande à annuler, c'est une exécution ordinaire.
    ///
    /// # Errors
    /// Voir [`Self::execute`].
    pub fn extend_last(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        source: CommandSource,
        command: Command,
    ) -> Result<CommandOutput, CommandError> {
        let first = self.undo.pop_back();
        let output = self.execute(world, registry, source, command);
        let Some(first) = first else {
            return output;
        };
        let added = output.is_ok().then(|| self.undo.pop_back()).flatten();
        self.undo.push_back(match added {
            None => first,
            Some(added) => {
                let label = match &first.command {
                    Command::Batch { label, .. } => label.clone(),
                    _ => "modification et ses conséquences".to_owned(),
                };
                let batch = |commands| Command::Batch {
                    label: label.clone(),
                    commands,
                };
                Done {
                    command: batch(vec![first.command, added.command]),
                    inverse: batch(vec![added.inverse, first.inverse]),
                    source: first.source,
                }
            }
        });
        output
    }

    /// Active (ou coupe) l'enregistrement des commandes appliquées ([`Self::take_applied`]).
    /// Les créations reçoivent alors leur ID avant exécution, pour être rejouables ailleurs.
    pub fn set_record_applied(&mut self, on: bool) {
        self.record_applied = on;
        if !on {
            self.applied.clear();
        }
    }

    /// Commandes appliquées (exécutions, annulations, rétablissements) depuis le dernier
    /// appel, dans l'ordre, IDs compris. Vide si l'enregistrement est coupé.
    pub fn take_applied(&mut self) -> Vec<Command> {
        std::mem::take(&mut self.applied)
    }

    /// Nombre de commandes annulables.
    #[must_use]
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    /// Nombre de commandes rétablissables.
    #[must_use]
    pub fn redo_len(&self) -> usize {
        self.redo.len()
    }

    /// Source de la prochaine commande à annuler (éditeur : « Annuler (MCP …) »).
    #[must_use]
    pub fn next_undo_source(&self) -> Option<&CommandSource> {
        self.undo.back().map(|d| &d.source)
    }

    /// Nombre de modifications réussies depuis la création (jamais remis à zéro, même par
    /// [`Self::clear`]) : deux valeurs différentes = le monde a changé entre les deux.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Oublie l'historique (ex. après un chargement de scène). Le journal est gardé.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// `false` pour une commande qui n'écrit qu'un fichier (script, donnée) : elle ne rend pas
/// la scène « non enregistrée ».
fn touches_world(command: &Command) -> bool {
    !matches!(
        command,
        Command::WriteFile { .. } | Command::MoveFile { .. }
    )
}
