use serde::Serialize;

use crate::{
    Finish, Library, Material, Origin, Property, attenuation, reflectance_color, wet_color,
};

/// Épaisseur (m) qui teinte un verre à l'écran : le rendu ne connaît pas celle de l'objet.
const GLASS_THICKNESS: f64 = 0.01;

/// Aspect prêt pour le rendu.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Appearance {
    /// Modèle d'éclairage.
    pub shading: String,
    /// Couleur de base (sRVB linéaire) : réflexion d'un métal, albédo sinon.
    pub base_color: [f32; 3],
    /// D'où vient la couleur.
    pub color_origin: Origin,
    /// Source ou calcul de la couleur.
    pub color_detail: String,
    /// 1 pour les métaux et les corps opaques dont on connaît le spectre.
    pub metallic: f32,
    /// Rugosité, réglée par la finition.
    pub roughness: f32,
    /// Opacité.
    pub opacity: f32,
    /// Indice de réfraction.
    pub ior: f32,
    /// Motif.
    pub pattern: String,
    /// Couleur du motif.
    pub pattern_color: [f32; 3],
    /// Part du motif.
    pub pattern_amount: f32,
}

impl Library {
    /// Aspect d'un matériau avec une finition, sec ou mouillé.
    ///
    /// La couleur d'une matière dont l'indice optique est mesuré est **calculée** (Fresnel,
    /// CIE 1931, D65). Les autres utilisent leur couleur mesurée, ou une couleur d'affichage
    /// signalée par [`Origin::Estimated`].
    #[must_use]
    pub fn appearance(&self, material: &Material, finish: &Finish, wet: bool) -> Appearance {
        let spectrum = material
            .spectrum
            .as_deref()
            .and_then(|id| self.spectrum(id));
        let transparent = material.is_transparent();
        let near = material.spectrum_note.is_some();
        let (mut base_color, color_origin, color_detail) = match (spectrum, &material.color) {
            (Some(s), _) if transparent => (
                attenuation(self, s, GLASS_THICKNESS),
                if near {
                    Origin::Estimated
                } else {
                    Origin::Computed
                },
                format!("transmission à travers 10 mm, calculée : {}", s.reference),
            ),
            (Some(s), _) => (
                reflectance_color(self, s),
                if near {
                    Origin::Estimated
                } else {
                    Origin::Computed
                },
                format!(
                    "réflexion calculée depuis l'indice optique complexe : {}{}",
                    s.reference,
                    material
                        .spectrum_note
                        .as_ref()
                        .map(|n| format!(" ({n})"))
                        .unwrap_or_default()
                ),
            ),
            (None, Some(c)) => (
                c.value,
                if c.estimated {
                    Origin::Estimated
                } else {
                    Origin::Measured
                },
                c.note.clone().unwrap_or_else(|| c.source.clone()),
            ),
            (None, None) => (
                [0.5; 3],
                Origin::EngineDefault,
                "couleur inconnue".to_owned(),
            ),
        };
        let conductor = material.is("metal") || (spectrum.is_some() && !transparent);
        let mut metallic = if conductor { 1.0 } else { 0.0 };
        let mut roughness = finish.roughness;
        let mut pattern = material.pattern.clone();
        let mut pattern_color = base_color.map(|c| c * 0.45);
        let mut pattern_amount = if pattern == "none" { 0.0 } else { 0.35 };
        if finish.id == "rusted" {
            // Hématite : la rouille est un oxyde, pas un métal.
            let rust = self
                .material("hematite")
                .ok()
                .and_then(|m| m.color.as_ref())
                .map_or([0.147, 0.028, 0.021], |c| c.value);
            pattern = "rust".to_owned();
            pattern_color = rust;
            pattern_amount = 0.75;
            metallic = 0.6;
        }
        if wet && !conductor && !transparent {
            base_color = wet_color(base_color);
            pattern_color = wet_color(pattern_color);
        }
        if wet {
            // Le film d'eau lisse remplit les creux.
            roughness = (roughness * 0.35).max(0.05);
        }
        let shading = if finish.id == "rusted" {
            "standard"
        } else {
            material.shading.as_str()
        };
        Appearance {
            shading: shading.to_owned(),
            base_color,
            color_origin,
            color_detail,
            metallic,
            roughness,
            opacity: if transparent { 0.15 } else { 1.0 },
            ior: material
                .value(Property::Ior)
                .map_or(1.5, |v| v.clamp(1.0, 3.0) as f32),
            pattern,
            pattern_color,
            pattern_amount,
        }
    }
}
