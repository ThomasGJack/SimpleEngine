//! Surveillance du dossier des scripts (`notify`) pour le rechargement à chaud.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::ScriptError;

/// Observe un dossier et signale les fichiers `.luau` modifiés ou créés.
pub(crate) struct ScriptWatcher {
    _watcher: RecommendedWatcher,
    events: Receiver<notify::Result<Event>>,
}

impl ScriptWatcher {
    pub(crate) fn new(root: &Path) -> Result<Self, ScriptError> {
        let (tx, events) = channel();
        let err = |e: notify::Error| ScriptError::Watch {
            path: root.display().to_string(),
            message: e.to_string(),
        };
        let mut watcher = notify::recommended_watcher(tx).map_err(err)?;
        watcher.watch(root, RecursiveMode::Recursive).map_err(err)?;
        Ok(Self {
            _watcher: watcher,
            events,
        })
    }

    /// Fichiers `.luau` modifiés depuis le dernier appel (chemins absolus).
    pub(crate) fn changed(&self) -> BTreeSet<PathBuf> {
        let mut out = BTreeSet::new();
        while let Ok(event) = self.events.try_recv() {
            let Ok(event) = event else { continue };
            if matches!(event.kind, EventKind::Access(_) | EventKind::Remove(_)) {
                continue;
            }
            out.extend(
                event
                    .paths
                    .into_iter()
                    .filter(|p| p.extension().is_some_and(|e| e == "luau")),
            );
        }
        out
    }
}
