//! Exécution des commandes avec historique undo/redo.

use std::collections::{HashSet, VecDeque};
use std::sync::Arc;

use se_ecs::ComponentRegistry;
use se_ecs::world::World;

use crate::{
    Command, CommandError, CommandOutput, CommandSource, EntityId, Journal, JournalAction,
};

/// Nombre de pas d'annulation gardés par défaut.
pub const DEFAULT_HISTORY_LIMIT: usize = 1_000;

#[derive(Debug, Clone)]
struct Done {
    /// Numéro unique, gardé quand la commande passe de l'annulation au rétablissement.
    serial: u64,
    command: Command,
    inverse: Command,
    source: CommandSource,
    /// État du monde ([`CommandHistory::state`]) avant et après la commande.
    before: u64,
    after: u64,
    /// L'annulation (ou le rétablissement) a déjà échoué une fois sur un fichier.
    failed: bool,
}

/// Commande réellement appliquée, avec celle qui la défait ([`CommandHistory::take_applied`]).
#[derive(Debug, Clone)]
pub struct AppliedCommand {
    /// Commande, IDs résolus.
    pub command: Command,
    /// Son inverse.
    pub inverse: Command,
    /// Qui l'a demandée.
    pub source: CommandSource,
    /// Numéro dans l'historique ([`CommandHistory::forget`]).
    pub serial: u64,
}

type GuardFn = dyn Fn(&mut World, &CommandSource, &Command) -> Result<(), String> + Send + Sync;

/// Décide si une commande peut passer ; `Err` : pourquoi elle est refusée.
#[derive(Clone)]
pub struct Guard(Arc<GuardFn>);

impl Guard {
    /// Garde qui appelle `check` avant chaque commande.
    pub fn new(
        check: impl Fn(&mut World, &CommandSource, &Command) -> Result<(), String>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self(Arc::new(check))
    }
}

impl std::fmt::Debug for Guard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Guard")
    }
}

/// Piles d'annulation et de rétablissement à un instant donné ([`CommandHistory::stacks`]).
#[derive(Debug, Clone)]
pub struct HistoryStacks {
    undo: VecDeque<Done>,
    redo: Vec<Done>,
    next_serial: u64,
    state: u64,
}

impl HistoryStacks {
    /// Voir [`CommandHistory::forget`].
    pub fn forget(&mut self, serial: u64) {
        self.undo.retain(|d| d.serial != serial);
        self.redo.retain(|d| d.serial != serial);
    }

    /// Plus rien à annuler ni à rétablir.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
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
    applied: Vec<AppliedCommand>,
    /// Phase 223 : refuse ce qu'un autre a réservé, avant de toucher au monde.
    guard: Option<Guard>,
    /// Compteur de modifications du monde (exécution, annulation, rétablissement réussis,
    /// hors écriture de fichiers seule) :
    /// l'éditeur le compare à celui de la dernière sauvegarde pour savoir s'il reste des
    /// modifications non enregistrées.
    revision: u64,
    /// Numéro de l'état du monde : une annulation revient au numéro d'avant la commande.
    state: u64,
    next_serial: u64,
}

/// Retire d'une annulation ce que la simulation a déjà fait elle-même : un composant à enlever
/// qui n'est plus là (source de chaleur épuisée), une entité à supprimer qui a disparu (jet
/// d'eau vide). Le reste de l'annulation s'applique normalement.
fn without_done(command: Command, world: &mut World, registry: &ComponentRegistry) -> Command {
    // Entités que le lot aura lui-même créées ou modifiées avant d'en arriver à la commande.
    fn touched(command: &Command, ids: &mut HashSet<EntityId>) {
        match command {
            Command::CreateEntity { id, .. } => ids.extend(*id),
            Command::SetComponent { id, .. } => {
                ids.insert(*id);
            }
            Command::Batch { commands, .. } => commands.iter().for_each(|c| touched(c, ids)),
            _ => {}
        }
    }
    let mut ids = HashSet::new();
    let mut keep = |command: &Command| {
        let keep = match command {
            Command::RemoveComponent { id, name } => {
                ids.contains(id)
                    || crate::entity_by_id(world, *id)
                        .map_or(true, |e| !matches!(registry.get(world, e, name), Ok(None)))
            }
            Command::DeleteEntity { id } => {
                ids.contains(id) || crate::entity_by_id(world, *id).is_ok()
            }
            _ => true,
        };
        touched(command, &mut ids);
        keep
    };
    match command {
        Command::Batch { label, commands } => Command::Batch {
            label,
            commands: commands.into_iter().filter(|c| keep(c)).collect(),
        },
        single if !keep(&single) => Command::Batch {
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
            guard: None,
            revision: 0,
            state: 0,
            next_serial: 0,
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
        let done = self
            .check(world, &source, &command)
            .and_then(|()| command.clone().apply(world, registry));
        match done {
            Ok((output, inverse)) => {
                if self.record_applied {
                    self.applied.push(AppliedCommand {
                        command: command.clone(),
                        inverse: inverse.clone(),
                        source: source.clone(),
                        serial: self.next_serial,
                    });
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
                let serial = self.next_serial;
                self.next_serial += 1;
                self.revision += u64::from(touches_world);
                let before = self.state;
                if touches_world {
                    self.state = self.revision;
                }
                self.undo.push_back(Done {
                    serial,
                    command,
                    inverse,
                    source,
                    before,
                    after: self.state,
                    failed: false,
                });
                self.redo.clear();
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
        if let Err(e) = self.check(world, &source, &done.inverse) {
            self.undo.push_back(done);
            return Err(e);
        }
        match without_done(done.inverse.clone(), world, registry).apply(world, registry) {
            Ok((output, inverse)) => {
                if self.record_applied {
                    self.applied.push(AppliedCommand {
                        command: done.inverse.clone(),
                        inverse: inverse.clone(),
                        source: source.clone(),
                        serial: done.serial,
                    });
                }
                self.journal.push(
                    source,
                    JournalAction::Undo,
                    done.command.clone(),
                    Ok(output.summary.clone()),
                );
                self.revision += u64::from(touches_world(&done.command));
                if touches_world(&done.command) {
                    self.state = done.before;
                }
                self.redo.push(Done {
                    inverse,
                    failed: false,
                    ..done
                });
                Ok(output)
            }
            Err(e) => {
                self.journal.push(
                    source,
                    JournalAction::Undo,
                    done.command.clone(),
                    Err(e.to_string()),
                );
                let (e, kept) = retry_later(e, done);
                if let Some(kept) = kept {
                    self.undo.push_back(kept);
                }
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
        if let Err(e) = self.check(world, &source, &done.inverse) {
            self.redo.push(done);
            return Err(e);
        }
        // `done.inverse` est ici la commande d'origine, avec les IDs déjà attribués.
        match without_done(done.inverse.clone(), world, registry).apply(world, registry) {
            Ok((output, inverse)) => {
                if self.record_applied {
                    self.applied.push(AppliedCommand {
                        command: done.inverse.clone(),
                        inverse: inverse.clone(),
                        source: source.clone(),
                        serial: done.serial,
                    });
                }
                self.journal.push(
                    source,
                    JournalAction::Redo,
                    done.command.clone(),
                    Ok(output.summary.clone()),
                );
                self.revision += u64::from(touches_world(&done.command));
                if touches_world(&done.command) {
                    self.state = done.after;
                }
                self.undo.push_back(Done {
                    inverse,
                    failed: false,
                    ..done
                });
                Ok(output)
            }
            Err(e) => {
                self.journal.push(
                    source,
                    JournalAction::Redo,
                    done.command.clone(),
                    Err(e.to_string()),
                );
                let (e, kept) = retry_later(e, done);
                if let Some(kept) = kept {
                    self.redo.push(kept);
                }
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
                    serial: first.serial,
                    command: batch(vec![first.command, added.command]),
                    inverse: batch(vec![added.inverse, first.inverse]),
                    source: first.source,
                    before: first.before,
                    after: added.after,
                    failed: false,
                }
            }
        });
        output
    }

    /// Pose (ou retire) la garde consultée avant chaque commande, annulation et rétablissement.
    pub fn set_guard(&mut self, guard: Option<Guard>) {
        self.guard = guard;
    }

    fn check(
        &self,
        world: &mut World,
        source: &CommandSource,
        command: &Command,
    ) -> Result<(), CommandError> {
        match &self.guard {
            Some(guard) => (guard.0)(world, source, command).map_err(CommandError::Refused),
            None => Ok(()),
        }
    }

    /// Oublie la commande `serial` ([`AppliedCommand::serial`]) : elle a été défaite ailleurs,
    /// l'annuler n'aurait plus de sens.
    pub fn forget(&mut self, serial: u64) {
        self.undo.retain(|d| d.serial != serial);
        self.redo.retain(|d| d.serial != serial);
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
    pub fn take_applied(&mut self) -> Vec<AppliedCommand> {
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

    /// Numéro de l'état du monde. Deux valeurs égales : le même contenu, même si des
    /// commandes ont été passées puis annulées entre les deux.
    #[must_use]
    pub fn state(&self) -> u64 {
        self.state
    }

    /// Numéro de la prochaine commande à annuler, unique pour toute la vie de l'historique.
    #[must_use]
    pub fn last_serial(&self) -> Option<u64> {
        self.undo.back().map(|d| d.serial)
    }

    /// Numéro que prendra la prochaine commande.
    #[must_use]
    pub fn next_serial(&self) -> u64 {
        self.next_serial
    }

    /// Commandes sur le monde passées depuis `serial` ([`Self::next_serial`]), dans l'ordre et
    /// sans celles qui ont été annulées. Les écritures de fichiers n'y sont pas.
    pub fn done_since(&self, serial: u64) -> impl Iterator<Item = AppliedCommand> + '_ {
        self.undo
            .iter()
            .filter(move |d| d.serial >= serial && touches_world(&d.command))
            .map(|d| AppliedCommand {
                command: d.command.clone(),
                inverse: d.inverse.clone(),
                source: d.source.clone(),
                serial: d.serial,
            })
    }

    /// `true` si la commande `serial` ([`Self::last_serial`]) est annulée et peut encore être
    /// rétablie.
    #[must_use]
    pub fn is_undone(&self, serial: u64) -> bool {
        self.redo.iter().any(|d| d.serial == serial)
    }

    /// Copie des piles, à rendre à [`Self::restore_stacks`] : l'éditeur la prend au lancement
    /// de la simulation.
    #[must_use]
    pub fn stacks(&self) -> HistoryStacks {
        HistoryStacks {
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            next_serial: self.next_serial,
            state: self.state,
        }
    }

    /// Remet les piles copiées par [`Self::stacks`], quand le monde est revenu à l'état de
    /// cet instant : les commandes passées depuis portaient sur un monde qui n'existe plus.
    /// Les écritures de fichiers faites depuis restent annulables, elles n'ont pas été
    /// défaites avec le monde.
    pub fn restore_stacks(&mut self, stacks: HistoryStacks) {
        let files: Vec<Done> = std::mem::take(&mut self.undo)
            .into_iter()
            .filter(|d| d.serial >= stacks.next_serial && !touches_world(&d.command))
            .collect();
        self.state = stacks.state;
        self.undo = stacks.undo;
        self.redo = stacks.redo;
        if !files.is_empty() {
            self.redo.clear();
        }
        for done in files {
            if self.undo.len() == self.limit {
                self.undo.pop_front();
            }
            self.undo.push_back(done);
        }
    }

    /// Oublie l'historique (ex. après un chargement de scène). Le journal est gardé.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// Commande dont l'annulation ou le rétablissement a échoué : un fichier occupé (antivirus,
/// autre logiciel) ou un disque plein peut se libérer, donc elle reste dans sa pile. Au second
/// échec, ou pour une autre erreur, elle en sort : les commandes d'avant restent accessibles.
fn retry_later(e: CommandError, done: Done) -> (CommandError, Option<Done>) {
    match e {
        CommandError::Io(reason) if !done.failed => (
            CommandError::Io(format!("{reason} ; rien n'est perdu, réessayer")),
            Some(Done {
                failed: true,
                ..done
            }),
        ),
        e => (e, None),
    }
}

/// `false` pour une commande qui n'écrit que des fichiers (script, sprite, donnée) : elle ne
/// rend pas la scène « non enregistrée ».
fn touches_world(command: &Command) -> bool {
    match command {
        Command::WriteFile { .. }
        | Command::MoveFile { .. }
        | Command::MakeFolder { .. }
        | Command::RemoveFolder { .. } => false,
        Command::Batch { commands, .. } => commands.iter().any(touches_world),
        _ => true,
    }
}
