//! Phase 72 : modèle dessiné par Maille (géométrie virtualisée). Le `.glb` est découpé
//! automatiquement en clusters au chargement ; toutes les entités qui partagent le même modèle
//! et les mêmes réglages forment un seul lot GPU (une occurrence par `Transform3d`).

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Modèle à géométrie virtualisée : LOD continu sans saut, culling GPU par cluster,
/// rastérisation logicielle des petits triangles, streaming des niveaux fins. À mettre **à la
/// place** de `Model3d` (pas en plus) sur une entité qui a un `Transform3d`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Maille {
    /// Modèle : chemin d'un `.glb` (relatif au dossier d'assets) ou modèle intégré
    /// (`@sapin`, `@arbre`, `@cube`, `@plan`).
    pub model: String,
    /// Erreur tolérée à l'écran, en pixels (1 = pas de saut visible ; plus grand = plus
    /// rapide).
    #[serde(default = "Maille::default_threshold")]
    pub threshold: f32,
    /// Rastérisation logicielle des clusters minuscules à l'écran (plus rapide pour les
    /// triangles d'un pixel).
    #[serde(default = "Maille::default_software")]
    pub software: bool,
}

impl Maille {
    fn default_threshold() -> f32 {
        1.0
    }
    fn default_software() -> bool {
        true
    }

    /// Modèle `model` avec les réglages par défaut.
    #[must_use]
    pub fn new(model: impl Into<String>) -> Self {
        Self {
            model: model.into(),
            threshold: Self::default_threshold(),
            software: Self::default_software(),
        }
    }

    /// Vérifie les réglages.
    ///
    /// # Errors
    /// Message lisible si le modèle est vide ou le seuil hors de [0,05 ; 16].
    pub fn validate(&self) -> Result<(), String> {
        if self.model.trim().is_empty() {
            return Err("Maille : champ « model » vide (chemin d'un .glb ou @sapin…)".into());
        }
        if !(0.05..=16.0).contains(&self.threshold) {
            return Err(format!(
                "Maille : threshold = {} hors limites (0,05 à 16 pixels ; 1 conseillé)",
                self.threshold
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_validation() {
        let m: Maille = serde_json::from_str(r#"{"model":"rocher.glb"}"#).unwrap();
        assert_eq!(m, Maille::new("rocher.glb"));
        assert!(m.validate().is_ok());
        let bad = Maille {
            threshold: 40.0,
            ..m
        };
        assert!(bad.validate().unwrap_err().contains("threshold"));
        assert!(serde_json::from_str::<Maille>(r#"{"model":"a","lod":2}"#).is_err());
    }
}
