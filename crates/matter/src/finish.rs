use serde::Serialize;

/// État de surface.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finish {
    /// Identifiant (`polished`).
    pub id: String,
    /// Nom français.
    pub name_fr: String,
    /// Nom anglais.
    pub name_en: String,
    /// Autres noms acceptés.
    pub aliases: Vec<String>,
    /// Rugosité du rendu : réglage du moteur, pas une mesure.
    pub roughness: f32,
}
