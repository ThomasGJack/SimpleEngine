//! Composants d'éclairage de la phase 20 : lumières ponctuelles et sonde de réflexion. La
//! position vient du [`crate::Transform3d`] de l'entité. Le cycle jour / nuit est porté par
//! [`crate::Environment`] (phase 22).

use crate::component::Component;
use serde::{Deserialize, Serialize};

/// Sorte de lampe (phase 121).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LampKind {
    /// Ampoule, torche, feu : éclaire partout.
    #[default]
    Point,
    /// Projecteur, phare, lampe torche : cône vers l'avant de l'entité (−Z).
    Spot,
    /// Panneau rectangulaire lumineux qui éclaire vers l'avant de l'entité (−Z).
    Panel,
    /// Tube, néon : le long de l'axe X de l'entité.
    Tube,
}

/// Lampe placée au `Transform3d` de l'entité : ampoule, projecteur, panneau, tube, ou luminaire
/// mesuré (fichier IES). Un projecteur, un panneau et un luminaire mesuré éclairent vers l'avant
/// de l'entité (−Z) ; un tube suit son axe X.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointLight {
    /// Couleur RGB linéaire.
    #[serde(default = "PointLight::default_color")]
    pub color: [f32; 3],
    /// Intensité (8 ≈ torche à 2 m ; 1 = 100 candelas). Si `lumens` est donné, seul 0 compte : la lampe est éteinte.
    #[serde(default = "PointLight::default_intensity")]
    pub intensity: f32,
    /// Portée en mètres (s'éteint doucement à cette distance).
    #[serde(default = "PointLight::default_range")]
    pub range: f32,
    /// Ombres portées.
    #[serde(default = "PointLight::default_shadows")]
    pub shadows: bool,
    /// Sorte de lampe.
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: LampKind,
    /// Flux lumineux en lumens, comme sur l'emballage d'une ampoule ; remplace `intensity`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lumens: Option<f32>,
    /// Projecteur : ouverture du cône, en degrés.
    #[serde(
        default = "PointLight::default_angle",
        skip_serializing_if = "PointLight::is_default_angle"
    )]
    pub angle: f32,
    /// Projecteur : part du cône où la lumière baisse vers le bord (0 : bord net, 1 : dès le
    /// centre).
    #[serde(
        default = "PointLight::default_blend",
        skip_serializing_if = "PointLight::is_default_blend"
    )]
    pub blend: f32,
    /// Panneau : largeur et hauteur ; tube : longueur et diamètre (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[f32; 2]>,
    /// Ampoule ou projecteur : fichier IES (`.ies`, chemin dans les assets) qui donne la lumière
    /// mesurée dans chaque direction ; sans `lumens`, le flux est celui du fichier.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ies: String,
    /// Panneau et tube : montre la surface lumineuse.
    #[serde(
        default = "PointLight::default_shadows",
        skip_serializing_if = "is_true"
    )]
    pub visible: bool,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[allow(clippy::trivially_copy_pass_by_ref)] // signature demandée par serde
fn is_true(value: &bool) -> bool {
    *value
}

impl Default for PointLight {
    fn default() -> Self {
        Self {
            color: Self::default_color(),
            intensity: Self::default_intensity(),
            range: Self::default_range(),
            shadows: Self::default_shadows(),
            kind: LampKind::Point,
            lumens: None,
            angle: Self::default_angle(),
            blend: Self::default_blend(),
            size: None,
            ies: String::new(),
            visible: true,
        }
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)] // signatures demandées par serde
impl PointLight {
    fn default_color() -> [f32; 3] {
        [1.0, 0.8, 0.55]
    }
    fn default_intensity() -> f32 {
        8.0
    }
    fn default_range() -> f32 {
        8.0
    }
    fn default_shadows() -> bool {
        true
    }
    fn default_angle() -> f32 {
        45.0
    }
    fn is_default_angle(v: &f32) -> bool {
        *v == Self::default_angle()
    }
    fn default_blend() -> f32 {
        0.3
    }
    fn is_default_blend(v: &f32) -> bool {
        *v == Self::default_blend()
    }

    /// Taille donnée, ou celle d'une dalle de bureau et d'un néon courants.
    #[must_use]
    pub fn size_or_default(&self) -> [f32; 2] {
        self.size.unwrap_or(match self.kind {
            LampKind::Tube => [1.2, 0.026],
            _ => [0.6, 0.6],
        })
    }
}

/// Sonde de réflexion : les reflets de la scène sont vus depuis le `Transform3d` de
/// l'entité. Sans sonde, elle se place au centre de la scène, 1,5 m au-dessus du sol.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReflectionProbe {}

/// Lumière du décor fixe calculée à l'avance, puis lue en jeu presque gratuitement (outil MCP
/// `light_bake`). Elle sert aux qualités basse et moyenne, tant que le soleil et les lampes sont
/// ceux du calcul ; sinon la scène s'éclaire en direct.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BakedLighting {
    /// Fichier `.selight`, depuis le dossier des assets.
    pub file: String,
    /// Faux : la scène s'éclaire en direct, le fichier est gardé.
    pub enabled: bool,
}

impl Default for BakedLighting {
    fn default() -> Self {
        Self {
            file: "lumiere/decor.selight".to_owned(),
            enabled: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_json_uses_defaults() {
        let l: PointLight = serde_json::from_str(r#"{"intensity": 3}"#).unwrap();
        assert_eq!(l.range, 8.0);
        assert!(l.shadows);
        // Une ancienne lampe s'enregistre comme avant : quatre champs.
        let saved = serde_json::to_value(&l).unwrap();
        assert_eq!(saved.as_object().unwrap().len(), 4, "{saved}");
        let panel: PointLight =
            serde_json::from_str(r#"{"kind": "panel", "lumens": 3600, "size": [1.2, 0.3]}"#)
                .unwrap();
        assert_eq!(panel.kind, LampKind::Panel);
        let back: PointLight =
            serde_json::from_value(serde_json::to_value(&panel).unwrap()).unwrap();
        assert_eq!(back, panel);
        let p: ReflectionProbe = serde_json::from_str("{}").unwrap();
        assert_eq!(p, ReflectionProbe {});
        assert!(serde_json::from_str::<PointLight>(r#"{"power": 3}"#).is_err());
    }
}
