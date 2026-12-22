//! Phase 111 : un système qui panique est isolé, signalé et désactivé ; la partie continue.
//!
//! `bevy_ecs` attrape la panique d'un système et la confie à un gestionnaire d'erreurs :
//! [`capture_error`] la note au lieu de la relancer. À la fin du tick, [`crate::Engine`] range
//! la faute dans la ressource [`SystemFaults`] et ne lance plus ce système. Les autres
//! systèmes du tick, le réseau et les sauvegardes ne sont pas touchés.
//!
//! Un système désactivé se relance avec [`crate::Engine::enable_system`] (outil MCP
//! `enable_system`), par exemple après avoir retiré l'entité qui posait problème.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};

use bevy_ecs::error::{BevyError, ErrorContext, Severity};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::Serialize;

/// Fautes gardées en mémoire (les plus anciennes partent d'abord).
const MAX_FAULTS: usize = 100;

/// Une panique (ou une erreur grave) attrapée pendant un tick.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SystemFault {
    /// Numéro croissant, à partir de 1.
    pub seq: u64,
    /// Nom court du système (`run_scripts`, `physics3d_step`…).
    pub system: String,
    /// Tick pendant lequel elle a eu lieu.
    pub tick: u64,
    /// Message de la panique.
    pub message: String,
    /// `true` si le système a été désactivé.
    pub disabled: bool,
}

impl std::fmt::Display for SystemFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "système « {} » en panique au tick {} : {}",
            self.system, self.tick, self.message
        )?;
        if self.disabled {
            f.write_str(" ; système désactivé, le jeu continue (system_enable pour le relancer)")?;
        }
        Ok(())
    }
}

/// Fautes attrapées depuis le lancement (ressource ECS).
#[derive(Resource, Debug, Default, Clone)]
pub struct SystemFaults {
    faults: VecDeque<SystemFault>,
    total: u64,
    /// Numéro de la dernière faute déjà rendue par [`Self::take_new`].
    reported: u64,
}

impl SystemFaults {
    /// Fautes gardées, de la plus ancienne à la plus récente.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &SystemFault> {
        self.faults.iter()
    }

    /// Fautes dont le numéro dépasse `seq`.
    pub fn since(&self, seq: u64) -> impl Iterator<Item = &SystemFault> {
        self.faults.iter().filter(move |f| f.seq > seq)
    }

    /// Nombre de fautes depuis le lancement (= numéro de la dernière).
    #[must_use]
    pub fn total(&self) -> u64 {
        self.total
    }

    /// Dernière faute du système `system` (nom court).
    #[must_use]
    pub fn last_of(&self, system: &str) -> Option<&SystemFault> {
        self.faults.iter().rev().find(|f| f.system == system)
    }

    pub(crate) fn take_new(&mut self) -> Vec<SystemFault> {
        if self.total == self.reported {
            return Vec::new();
        }
        let new = self.since(self.reported).cloned().collect();
        self.reported = self.total;
        new
    }

    pub(crate) fn push(&mut self, system: String, tick: u64, message: String, disabled: bool) {
        self.total += 1;
        if self.faults.len() == MAX_FAULTS {
            self.faults.pop_front();
        }
        self.faults.push_back(SystemFault {
            seq: self.total,
            system,
            tick,
            message,
            disabled,
        });
    }
}

/// Erreur attrapée pendant l'exécution des systèmes, avant d'être rangée.
#[derive(Debug)]
pub(crate) struct Caught {
    /// Nom complet du système, ou `None` si l'erreur vient d'une commande ou d'un
    /// observateur (rien à désactiver).
    pub system: Option<String>,
    /// Nom de ce qui a échoué.
    pub name: String,
    pub message: String,
}

thread_local! {
    /// Sur le fil du moteur, le gestionnaire (une simple `fn`, sans accès au monde) dépose ici
    /// ce qu'il attrape.
    static CAUGHT: RefCell<Vec<Caught>> = const { RefCell::new(Vec::new()) };
    /// Ce fil fait avancer un moteur : [`take_caught`] y sera appelé à la fin du tick.
    static TICKING: Cell<bool> = const { Cell::new(false) };
}

/// Lance l'ordonnancement d'un moteur sur ce fil. Un système en panique sur un autre fil
/// (phase 112) n'a pas accès à ce moteur : sa faute voyage dans une panique, que l'exécuteur de
/// `bevy_ecs` rend ici une fois tous les systèmes finis.
///
/// Renvoie `false` si c'est arrivé : l'exécuteur doit être remplacé (son état n'a pas été remis
/// à zéro). Avec deux paniques au même tick, la seconde est vue au tick suivant.
pub(crate) fn run_ticking(f: impl FnOnce()) -> bool {
    let before = TICKING.replace(true);
    let result = catch_unwind(AssertUnwindSafe(f));
    TICKING.set(before);
    match result.map_err(|payload| payload.downcast::<Caught>()) {
        Ok(()) => true,
        Err(Ok(caught)) => {
            CAUGHT.with_borrow_mut(|all| all.push(*caught));
            false
        }
        Err(Err(payload)) => resume_unwind(payload),
    }
}

/// Texte d'une charge de panique.
pub(crate) fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panique sans message".to_owned())
}

/// Gestionnaire d'erreurs du moteur : note la faute, ne relance jamais la panique.
pub(crate) fn capture_error(mut error: BevyError, context: ErrorContext) {
    let fatal = matches!(error.severity(), Severity::Error | Severity::Panic);
    if !fatal {
        return;
    }
    let message = match error.take_payload() {
        Some(payload) => panic_text(&*payload),
        None => error.to_string().trim().to_owned(),
    };
    let system = match &context {
        ErrorContext::System { name, .. } => Some(name.to_string()),
        ErrorContext::RunCondition { system, .. } => Some(system.to_string()),
        ErrorContext::Command { .. } | ErrorContext::Observer { .. } => None,
    };
    let caught = Caught {
        system,
        name: context.name().to_string(),
        message,
    };
    if TICKING.get() {
        CAUGHT.with_borrow_mut(|all| all.push(caught));
    } else {
        resume_unwind(Box::new(caught));
    }
}

/// Sort une ressource non-`Send` du monde le temps de `f`, et la remet même si `f` panique :
/// le système peut alors être relancé. Renvoie `false` si la ressource est absente.
pub fn non_send_scope<T: 'static>(world: &mut World, f: impl FnOnce(&mut World, &mut T)) -> bool {
    let Some(mut value) = world.remove_non_send::<T>() else {
        return false;
    };
    let result = catch_unwind(AssertUnwindSafe(|| f(world, &mut value)));
    world.insert_non_send(value);
    if let Err(payload) = result {
        resume_unwind(payload);
    }
    true
}

/// Vide les erreurs notées sur ce fil.
pub(crate) fn take_caught() -> Vec<Caught> {
    CAUGHT.with_borrow_mut(std::mem::take)
}
