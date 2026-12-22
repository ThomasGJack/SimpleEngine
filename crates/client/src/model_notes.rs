//! Ce qu'un modèle `.glb` contient et que le moteur ne montre pas (velouté, irisation…) : dit
//! une fois par modèle dans la console et dans `get_logs`, au lieu d'un rendu différent de
//! Blender sans explication.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use bevy_ecs::world::World;

#[derive(Default)]
struct Notes {
    /// Dernières remarques dites, par fichier : un modèle réexporté n'est redit que s'il a
    /// changé.
    said: HashMap<String, Vec<String>>,
    fresh: Vec<String>,
}

/// Les modèles se lisent dans plusieurs threads et pour plusieurs vues.
static NOTES: Mutex<Option<Notes>> = Mutex::new(None);

/// Retient les remarques du modèle `path`.
pub(crate) fn record(path: &Path, notes: &[String]) {
    let mut guard = NOTES.lock().unwrap_or_else(PoisonError::into_inner);
    let all = guard.get_or_insert_default();
    let key = path.display().to_string();
    if all.said.get(&key).map_or(notes.is_empty(), |s| s == notes) {
        return;
    }
    let file = path
        .file_name()
        .map_or_else(|| key.clone(), |n| n.to_string_lossy().into_owned());
    all.fresh
        .extend(notes.iter().map(|n| format!("modèle « {file} », {n}")));
    all.said.insert(key, notes.to_vec());
}

/// Écrit les nouvelles remarques dans les journaux du monde.
pub(crate) fn publish(world: &mut World) {
    let Some(mut host) = world.get_non_send_mut::<se_script::ScriptHost>() else {
        return;
    };
    let fresh = NOTES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_mut()
        .map(|n| std::mem::take(&mut n.fresh))
        .unwrap_or_default();
    for message in fresh {
        host.logs
            .push(se_script::LogLevel::Warn, "scène", None, message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_is_said_once_until_the_model_changes() {
        let path = Path::new("modeles/note_unique.glb");
        let fresh = || {
            let mut guard = NOTES.lock().unwrap();
            let all = guard.get_or_insert_default();
            let (mine, others) = std::mem::take(&mut all.fresh)
                .into_iter()
                .partition::<Vec<_>, _>(|m| m.contains("note_unique"));
            all.fresh = others;
            mine
        };
        record(path, &[]);
        assert!(fresh().is_empty());
        record(path, &["velouté ignoré".to_owned()]);
        record(path, &["velouté ignoré".to_owned()]);
        assert_eq!(fresh(), ["modèle « note_unique.glb », velouté ignoré"]);
        record(path, &["irisation ignorée".to_owned()]);
        assert_eq!(fresh().len(), 1);
    }
}
