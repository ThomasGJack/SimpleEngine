//! Champ d'occurrences massif (phase 21) : des milliers à des millions de copies d'un modèle
//! (forêt, rochers…) décrites par **un seul** composant. Le placement est procédural et
//! déterministe (graine) : la scène reste un petit fichier texte et chaque machine voit la même
//! forêt. Le centre de la zone est le `Transform3d` de l'entité.

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Champ d'occurrences d'un modèle, dessiné par la géométrie massive du moteur
/// (culling GPU, LOD automatiques, imposteurs, streaming par cellules).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScatterField {
    /// Modèle : chemin d'un `.glb` ou d'un `.setree` (relatif au dossier d'assets), arbre décrit
    /// par une phrase (`@pousse:un vieux chêne`) ou modèle intégré
    /// (`@sapin`, `@arbre`, `@cube`, `@plan`).
    pub model: String,
    /// Nombre d'occurrences (jusqu'à plusieurs millions).
    pub count: u32,
    /// Taille de la zone (X, Z) en mètres, centrée sur le `Transform3d` de l'entité.
    pub area: [f32; 2],
    /// Graine du placement : même graine = même champ partout.
    #[serde(default)]
    pub seed: u64,
    /// Échelle minimale et maximale des occurrences.
    #[serde(default = "ScatterField::default_scale")]
    pub scale: [f32; 2],
    /// Distance d'affichage maximale en mètres.
    #[serde(default = "ScatterField::default_draw_distance")]
    pub draw_distance: f32,
    /// Côté des cellules de streaming en mètres.
    #[serde(default = "ScatterField::default_cell_size")]
    pub cell_size: f32,
    /// Distance de passage au maillage simplifié (absent : automatique).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lod1_distance: Option<f32>,
    /// Distance de passage aux imposteurs (absent : automatique).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impostor_distance: Option<f32>,
    /// Phase 73 (Maille Sylve) : occurrences en vraie géométrie par Maille (LOD continu,
    /// volume au loin, vent, ombres) au lieu des LOD et imposteurs de la phase 21, quand le
    /// GPU le permet (sinon repli automatique sur la phase 21).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub maille: bool,
    /// Phase 178 : arbres différents d'une même famille, si le modèle est un arbre (`.setree` ou
    /// `@pousse:un vieux chêne`) ; 0 : 8.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub variants: u32,
}

// `serde` donne une référence.
#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl ScatterField {
    /// Arbres différents dans un champ, au plus.
    pub const MAX_VARIANTS: u32 = 16;
    /// Nombre maximal d'occurrences accepté par champ.
    pub const MAX_COUNT: u32 = 16_000_000;

    fn default_scale() -> [f32; 2] {
        [0.8, 1.2]
    }
    fn default_draw_distance() -> f32 {
        1500.0
    }
    fn default_cell_size() -> f32 {
        64.0
    }

    /// Champ de `count` occurrences de `model` sur une zone carrée de `size` mètres.
    #[must_use]
    pub fn new(model: impl Into<String>, count: u32, size: f32) -> Self {
        Self {
            model: model.into(),
            count,
            area: [size, size],
            seed: 0,
            scale: Self::default_scale(),
            draw_distance: Self::default_draw_distance(),
            cell_size: Self::default_cell_size(),
            lod1_distance: None,
            impostor_distance: None,
            maille: false,
            variants: 0,
        }
    }

    /// Vérifie les valeurs ; le message dit ce qui ne va pas et ce qui est attendu.
    ///
    /// # Errors
    /// Message lisible si une valeur est hors limites.
    pub fn validate(&self) -> Result<(), String> {
        if self.count > Self::MAX_COUNT {
            return Err(format!(
                "ScatterField.count = {} dépasse le maximum de {} occurrences par champ \
                 (découper en plusieurs champs)",
                self.count,
                Self::MAX_COUNT
            ));
        }
        if self.variants > Self::MAX_VARIANTS {
            return Err(format!(
                "ScatterField.variants = {} : de 1 à {} arbres différents, ou 0 pour le choix du moteur",
                self.variants,
                Self::MAX_VARIANTS
            ));
        }
        if !(self.area[0] > 0.0 && self.area[1] > 0.0) {
            return Err(format!(
                "ScatterField.area = {:?} : les deux côtés doivent être > 0 mètre",
                self.area
            ));
        }
        if !(self.scale[0] > 0.0 && self.scale[1] > 0.0 && self.scale[0].max(self.scale[1]) < 16.0)
        {
            return Err(format!(
                "ScatterField.scale = {:?} : échelles attendues entre 0 et 16",
                self.scale
            ));
        }
        if !(self.draw_distance > 0.0 && self.cell_size >= 1.0) {
            return Err(format!(
                "ScatterField : draw_distance ({}) doit être > 0 et cell_size ({}) ≥ 1 mètre",
                self.draw_distance, self.cell_size
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_json_gets_defaults() {
        let f: ScatterField =
            serde_json::from_str(r#"{"model":"@sapin","count":1000000,"area":[2000,2000]}"#)
                .unwrap();
        assert_eq!(f, ScatterField::new("@sapin", 1_000_000, 2000.0));
        assert!(f.validate().is_ok());
    }

    #[test]
    fn validation_explains_the_problem() {
        let mut f = ScatterField::new("@sapin", 10, 0.0);
        assert!(f.validate().unwrap_err().contains("area"));
        f.area = [10.0, 10.0];
        f.count = u32::MAX;
        assert!(f.validate().unwrap_err().contains("maximum"));
    }
}
