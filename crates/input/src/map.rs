use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Binding, InputError};

/// Version actuelle du format `input.toml`.
pub const INPUT_MAP_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct RawMap {
    version: u32,
    #[serde(default)]
    actions: BTreeMap<String, Vec<String>>,
}

/// Actions → liaisons, lues depuis `input.toml`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputMap {
    actions: BTreeMap<String, Vec<Binding>>,
}

impl InputMap {
    /// Carte vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute (ou complète) une action.
    #[must_use]
    pub fn with(mut self, action: &str, bindings: impl IntoIterator<Item = Binding>) -> Self {
        self.actions
            .entry(action.to_owned())
            .or_default()
            .extend(bindings);
        self
    }

    /// Lit `input.toml`.
    ///
    /// # Errors
    /// [`InputError`] avec le fichier, l'action et la liaison fautives.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, InputError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|e| InputError::Io {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        Self::from_toml_str(&text, path)
    }

    /// Lit le contenu d'un `input.toml` (`origin` sert aux messages d'erreur).
    ///
    /// # Errors
    /// Voir [`InputMap::load`].
    pub fn from_toml_str(text: &str, origin: &Path) -> Result<Self, InputError> {
        let raw: RawMap = toml::from_str(text).map_err(|e| InputError::Parse {
            path: origin.to_path_buf(),
            reason: e.to_string(),
        })?;
        if raw.version != INPUT_MAP_VERSION {
            return Err(InputError::Version {
                path: origin.to_path_buf(),
                found: raw.version,
                expected: INPUT_MAP_VERSION,
            });
        }
        let mut actions = BTreeMap::new();
        for (action, list) in raw.actions {
            let bindings = list
                .iter()
                .map(|b| {
                    b.parse::<Binding>().map_err(|reason| InputError::Binding {
                        action: action.clone(),
                        binding: b.clone(),
                        reason,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            actions.insert(action, bindings);
        }
        Ok(Self { actions })
    }

    /// Réécrit la carte au format `input.toml` (ordre stable).
    ///
    /// # Errors
    /// Erreur de sérialisation TOML (ne devrait pas arriver).
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        let raw = RawMap {
            version: INPUT_MAP_VERSION,
            actions: self
                .actions
                .iter()
                .map(|(a, b)| (a.clone(), b.iter().map(ToString::to_string).collect()))
                .collect(),
        };
        toml::to_string_pretty(&raw)
    }

    /// Liaisons d'une action (vide si l'action n'existe pas).
    #[must_use]
    pub fn bindings(&self, action: &str) -> &[Binding] {
        self.actions.get(action).map_or(&[], Vec::as_slice)
    }

    /// Noms des actions, triés.
    pub fn actions(&self) -> impl Iterator<Item = &str> {
        self.actions.keys().map(String::as_str)
    }

    /// Vrai si l'action existe.
    #[must_use]
    pub fn contains(&self, action: &str) -> bool {
        self.actions.contains_key(action)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &Vec<Binding>)> {
        self.actions.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_and_roundtrip() {
        let text = r#"
version = 1
[actions]
up = ["Key:ArrowUp", "Pad:DPadUp", "PadAxis:LeftStickY+"]
accept = ["Key:Enter"]
"#;
        let map = InputMap::from_toml_str(text, Path::new("input.toml")).unwrap();
        assert_eq!(map.bindings("up").len(), 3);
        assert_eq!(map.actions().collect::<Vec<_>>(), ["accept", "up"]);
        let again =
            InputMap::from_toml_str(&map.to_toml_string().unwrap(), Path::new("x")).unwrap();
        assert_eq!(again, map);
    }

    #[test]
    fn bad_binding_names_action() {
        let text = "version = 1\n[actions]\njump = [\"Key:Espace\"]\n";
        let err = InputMap::from_toml_str(text, Path::new("input.toml"))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("« jump »") && err.contains("Key:Espace"),
            "{err}"
        );
        let err = InputMap::from_toml_str("version = 7", Path::new("input.toml"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("version 7"), "{err}");
    }
}
