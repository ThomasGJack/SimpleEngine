//! Phase 111 : conversion automatique des anciens fichiers vers la version courante.
//!
//! Chaque format a une liste d'étapes [`MigrationStep`], une par changement de version. Ouvrir
//! un fichier ancien applique les étapes en mémoire ; l'enregistrer l'écrit dans la version
//! courante. [`upgrade_text`] donne le texte converti sans passer par un monde (outil MCP
//! `upgrade_files`, qui convertit tout un projet).
//!
//! **Changer un format** : augmenter sa version, ajouter une étape dans [`FileKind::steps`],
//! et garder un exemple de l'ancienne version dans `crates/core/tests/fixtures/`.

use serde_json::Value;

use crate::{CoreError, PREFAB_VERSION, SCENE_VERSION};

/// Formats convertis automatiquement. Les autres formats du moteur n'ont eu qu'une version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    /// `.sescene` (et tuiles du monde).
    Scene,
    /// `.seprefab`.
    Prefab,
}

/// Transformation du contenu d'un fichier ; l'erreur dit ce qui ne se convertit pas.
pub type ApplyStep = fn(&mut Value) -> Result<(), String>;

/// Passage d'une version à la suivante.
#[derive(Debug, Clone, Copy)]
pub struct MigrationStep {
    /// Version de départ (l'étape mène à `from + 1`).
    pub from: u32,
    /// Ce qui change, en une phrase.
    pub what: &'static str,
    /// Transformation du contenu ; `None` si seul le numéro de version change.
    pub apply: Option<ApplyStep>,
}

const SCENE_STEPS: &[MigrationStep] = &[MigrationStep {
    from: 1,
    what: "objets attachés : une entité peut porter un « id » et citer un « Parent »",
    apply: None,
}];

const PREFAB_STEPS: &[MigrationStep] = &[
    MigrationStep {
        from: 1,
        what: "objets attachés : une entité peut citer son « parent » et sa place « local »",
        apply: None,
    },
    MigrationStep {
        from: 2,
        what: "objets prêts à poser : « description » et « settings » (réglages de chaque objet posé)",
        apply: None,
    },
];

impl FileKind {
    /// Tous les formats convertis.
    pub const ALL: [Self; 2] = [Self::Scene, Self::Prefab];

    /// Extension du format, sans le point.
    #[must_use]
    pub fn extension(self) -> &'static str {
        match self {
            Self::Scene => crate::SCENE_EXTENSION,
            Self::Prefab => crate::PREFAB_EXTENSION,
        }
    }

    /// Format d'une extension (sans le point).
    #[must_use]
    pub fn from_extension(extension: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.extension() == extension)
    }

    /// Version courante du format.
    #[must_use]
    pub fn version(self) -> u32 {
        match self {
            Self::Scene => SCENE_VERSION,
            Self::Prefab => PREFAB_VERSION,
        }
    }

    /// Étapes de conversion, dans l'ordre des versions.
    #[must_use]
    pub fn steps(self) -> &'static [MigrationStep] {
        match self {
            Self::Scene => SCENE_STEPS,
            Self::Prefab => PREFAB_STEPS,
        }
    }

    /// `true` si lire la version `from` demande de transformer le contenu (et pas seulement
    /// le numéro de version).
    #[must_use]
    pub fn rewrites_from(self, from: u32) -> bool {
        self.steps()
            .iter()
            .any(|s| s.from >= from && s.apply.is_some())
    }

    fn error(self, origin: &str, message: String) -> CoreError {
        match self {
            Self::Scene => CoreError::SceneFormat {
                origin: origin.to_owned(),
                message,
            },
            Self::Prefab => CoreError::Prefab {
                origin: origin.to_owned(),
                reason: message,
            },
        }
    }
}

/// Résultat d'une conversion.
#[derive(Debug, Clone, PartialEq)]
pub struct Upgrade {
    /// Version lue dans le fichier.
    pub from: u32,
    /// Version obtenue (la version courante).
    pub to: u32,
    /// Ce que chaque étape a changé (vide si le fichier était à jour).
    pub changes: Vec<&'static str>,
}

/// Convertit `value` vers la version courante de `kind`, étape par étape.
///
/// # Errors
/// Champ « version » absent ou invalide, version plus récente que ce moteur, ou contenu
/// qu'une étape ne sait pas convertir. `value` ne doit alors plus être utilisé.
pub fn upgrade(kind: FileKind, value: &mut Value, origin: &str) -> Result<Upgrade, CoreError> {
    run_steps(kind, kind.steps(), kind.version(), value, origin)
}

fn run_steps(
    kind: FileKind,
    steps: &[MigrationStep],
    current: u32,
    value: &mut Value,
    origin: &str,
) -> Result<Upgrade, CoreError> {
    let found = value
        .get("version")
        .ok_or_else(|| kind.error(origin, "champ « version » manquant".to_owned()))?
        .as_u64()
        .ok_or_else(|| kind.error(origin, "« version » doit être un entier positif".to_owned()))?;
    let from = u32::try_from(found).unwrap_or(u32::MAX);
    if from == 0 || from > current {
        return Err(match kind {
            FileKind::Scene => CoreError::UnsupportedVersion {
                origin: origin.to_owned(),
                found: from,
                supported: current,
            },
            FileKind::Prefab => kind.error(
                origin,
                format!("version {found} non prise en charge ; versions lues : 1 à {current}"),
            ),
        });
    }
    let mut changes = Vec::new();
    for version in from..current {
        let step = steps.iter().find(|s| s.from == version).ok_or_else(|| {
            kind.error(
                origin,
                format!(
                    "aucune conversion connue de la version {version} à {}",
                    version + 1
                ),
            )
        })?;
        if let Some(apply) = step.apply {
            apply(value).map_err(|e| {
                kind.error(
                    origin,
                    format!("conversion de la version {version} à {} : {e}", version + 1),
                )
            })?;
        }
        changes.push(step.what);
    }
    if let Some(map) = value.as_object_mut()
        && from != current
    {
        map.insert("version".to_owned(), Value::from(current));
    }
    Ok(Upgrade {
        from,
        to: current,
        changes,
    })
}

/// Convertit un fichier texte. `None` s'il est déjà à jour.
///
/// # Errors
/// JSON invalide ou voir [`upgrade`].
pub fn upgrade_text(
    kind: FileKind,
    text: &str,
    origin: &str,
) -> Result<Option<(String, Upgrade)>, CoreError> {
    let text = text.trim_start_matches('\u{feff}');
    let mut value: Value =
        serde_json::from_str(text).map_err(|e| kind.error(origin, e.to_string()))?;
    let done = upgrade(kind, &mut value, origin)?;
    if done.from == done.to {
        return Ok(None);
    }
    Ok(Some((crate::scene::json_text(&value), done)))
}

/// Applique `f` à chaque composant `name` des entités d'une scène ou d'un prefab (aide pour
/// écrire une étape).
///
/// # Errors
/// Celle de `f`, précédée du numéro de l'entité.
pub fn for_each_component(
    file: &mut Value,
    name: &str,
    mut f: impl FnMut(&mut Value) -> Result<(), String>,
) -> Result<(), String> {
    let Some(entities) = file.get_mut("entities").and_then(Value::as_array_mut) else {
        return Ok(());
    };
    for (index, entity) in entities.iter_mut().enumerate() {
        if let Some(component) = entity.get_mut("components").and_then(|c| c.get_mut(name)) {
            f(component).map_err(|e| format!("entité n° {index}, « {name} » : {e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn every_version_has_a_step_to_the_next_one() {
        for kind in FileKind::ALL {
            let from: Vec<u32> = kind.steps().iter().map(|s| s.from).collect();
            let expected: Vec<u32> = (1..kind.version()).collect();
            assert_eq!(from, expected, "{kind:?}");
        }
    }

    #[test]
    fn steps_run_in_order_and_name_the_faulty_entity() {
        let steps = [
            MigrationStep {
                from: 1,
                what: "« Vie » devient un objet",
                apply: Some(|file| {
                    for_each_component(file, "Vie", |v| {
                        let hp = v.as_u64().ok_or("nombre attendu")?;
                        *v = json!({ "hp": hp });
                        Ok(())
                    })
                }),
            },
            MigrationStep {
                from: 2,
                what: "« hp » devient « points »",
                apply: Some(|file| {
                    for_each_component(file, "Vie", |v| {
                        let hp = v["hp"].take();
                        *v = json!({ "points": hp });
                        Ok(())
                    })
                }),
            },
        ];
        let mut old = json!({"version": 1, "entities": [
            {"components": {"Name": "a"}}, {"components": {"Vie": 12}}
        ]});
        let done = run_steps(FileKind::Scene, &steps, 3, &mut old, "« t »").unwrap();
        assert_eq!((done.from, done.to, done.changes.len()), (1, 3, 2));
        assert_eq!(old["version"], 3);
        assert_eq!(
            old["entities"][1]["components"]["Vie"],
            json!({"points": 12})
        );

        let mut bad = json!({"version": 1, "entities": [{"components": {"Vie": "x"}}]});
        let error = run_steps(FileKind::Scene, &steps, 3, &mut bad, "« t »")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("version 1 à 2") && error.contains("entité n° 0, « Vie »"),
            "{error}"
        );
    }

    #[test]
    fn text_is_converted_once() {
        let old = r#"{"version": 1, "entities": [{"components": {"Name": "a"}}]}"#;
        let (text, done) = upgrade_text(FileKind::Scene, old, "« a »")
            .unwrap()
            .unwrap();
        assert_eq!(done.from, 1);
        assert!(
            upgrade_text(FileKind::Scene, &text, "« a »")
                .unwrap()
                .is_none()
        );
        let newer = r#"{"version": 999, "entities": []}"#;
        let error = upgrade_text(FileKind::Prefab, newer, "« a »").unwrap_err();
        assert!(error.to_string().contains("999"), "{error}");
        assert!(upgrade_text(FileKind::Scene, "{}", "« a »").is_err());
    }
}
