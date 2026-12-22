//! Surveillance du dossier des scripts (`notify`) pour le rechargement à chaud.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::ScriptError;

/// Observe des dossiers et signale les fichiers `.luau` modifiés ou créés.
pub(crate) struct ScriptWatcher {
    _watcher: RecommendedWatcher,
    events: Receiver<notify::Result<Event>>,
}

impl ScriptWatcher {
    pub(crate) fn new<'a>(roots: impl Iterator<Item = &'a Path>) -> Result<Self, ScriptError> {
        let (tx, events) = channel();
        let err = |path: &Path, e: &notify::Error| ScriptError::Watch {
            path: path.display().to_string(),
            message: e.to_string(),
        };
        let mut watcher =
            notify::recommended_watcher(tx).map_err(|e| err(Path::new("scripts"), &e))?;
        for root in roots {
            watcher
                .watch(root, RecursiveMode::Recursive)
                .map_err(|e| err(root, &e))?;
        }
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
