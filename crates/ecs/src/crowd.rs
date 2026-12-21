//! Foules (phase 33) : réglages du rendu de foule (fichier `crowd.toml` versionné),
//! priorité d'affichage (amis, groupe), tenue composée de pièces, statistiques.
//!
//! Ces types ne dépendent d'aucune brique graphique : l'IA les lit et les modifie par MCP
//! (le serveur MCP ne connaît pas `se_render`), le client les traduit pour le moteur de rendu.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

/// Version actuelle du fichier `crowd.toml`.
pub const CROWD_SETTINGS_VERSION: u32 = 1;

/// Chemin du fichier de réglages, relatif au dossier des assets.
pub const CROWD_SETTINGS_FILE: &str = "crowd.toml";

/// Réglages du rendu de foule (`assets/crowd.toml`).
///
/// Les distances sont données pour un personnage de 1,8 m vu avec un champ vertical de 50° :
/// le moteur les convertit en **taille à l'écran**, donc zoomer change aussi le niveau.
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrowdSettings {
    /// Version du format (actuellement [`CROWD_SETTINGS_VERSION`]).
    pub version: u32,
    /// Chemin foule actif (animation sur GPU, LOD, imposteurs). `false` : chemin classique.
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Distances (m) de passage au LOD 1 (simplifié) puis au LOD 2 (très simplifié).
    #[serde(default = "CrowdSettings::default_lod_distances")]
    pub lod_distances: [f32; 2],
    /// Distance (m) au-delà de laquelle un personnage devient un imposteur (billboard).
    #[serde(default = "CrowdSettings::default_impostor_distance")]
    pub impostor_distance: f32,
    /// Imposteurs actifs.
    #[serde(default = "yes")]
    pub impostors: bool,
    /// Hystérésis relative (0.1 = 10 %) : évite les changements de niveau en boucle.
    #[serde(default = "CrowdSettings::default_hysteresis")]
    pub hysteresis: f32,
    /// Largeur relative du fondu tramé maillage ↔ imposteur (0.1 = ±10 % de la distance).
    #[serde(default = "CrowdSettings::default_fade_band")]
    pub fade_band: f32,
    /// Nombre maximal de personnages au LOD 0 (hors amis et groupe, toujours détaillés).
    #[serde(default = "CrowdSettings::default_budget")]
    pub detailed_budget: u32,
    /// Fréquence d'animation (Hz) par niveau : LOD 0, LOD 1, LOD 2, imposteur.
    /// 0 = chaque image.
    #[serde(default = "CrowdSettings::default_anim_rates")]
    pub anim_rates: [f32; 4],
    /// Distance (m) au-delà de laquelle les personnages ne sont plus dessinés.
    #[serde(default = "CrowdSettings::default_max_distance")]
    pub max_distance: f32,
    /// Ombres portées des personnages en maillage (les imposteurs n'en ont pas).
    #[serde(default = "yes")]
    pub shadows: bool,
    /// Couleurs de débogage : vert LOD 0, jaune LOD 1, orange LOD 2, rouge imposteur,
    /// bleu ami.
    #[serde(default)]
    pub debug_colors: bool,
}

fn yes() -> bool {
    true
}

impl CrowdSettings {
    fn default_lod_distances() -> [f32; 2] {
        [15.0, 35.0]
    }
    fn default_impostor_distance() -> f32 {
        70.0
    }
    fn default_hysteresis() -> f32 {
        0.1
    }
    fn default_fade_band() -> f32 {
        0.08
    }
    fn default_budget() -> u32 {
        100
    }
    fn default_anim_rates() -> [f32; 4] {
        [0.0, 30.0, 15.0, 10.0]
    }
    fn default_max_distance() -> f32 {
        400.0
    }

    /// Lit un `crowd.toml`.
    ///
    /// # Errors
    /// Message lisible : TOML invalide, champ inconnu (avec les champs existants), version
    /// non prise en charge, valeur hors limites.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let settings: Self = toml::from_str(text).map_err(|e| {
            format!(
                "crowd.toml invalide : {e}. Champs connus : {}",
                Self::FIELDS.join(", ")
            )
        })?;
        settings.validate()?;
        Ok(settings)
    }

    /// Texte TOML commenté du fichier.
    #[must_use]
    pub fn to_toml(&self) -> String {
        let body = toml::to_string_pretty(self).unwrap_or_default();
        format!(
            "# Réglages du rendu de foule (phase 33). Distances en mètres pour un personnage de\n\
             # 1,8 m vu avec un champ de 50° (converties en taille à l'écran par le moteur).\n\
             {body}"
        )
    }

    /// Noms des champs (messages d'erreur, outils MCP).
    pub const FIELDS: &'static [&'static str] = &[
        "version",
        "enabled",
        "lod_distances",
        "impostor_distance",
        "impostors",
        "hysteresis",
        "fade_band",
        "detailed_budget",
        "anim_rates",
        "max_distance",
        "shadows",
        "debug_colors",
    ];

    /// Vérifie la cohérence des valeurs.
    ///
    /// # Errors
    /// Ce qui ne va pas et la valeur attendue.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != CROWD_SETTINGS_VERSION {
            return Err(format!(
                "crowd.toml : version {} non prise en charge (attendue : {CROWD_SETTINGS_VERSION})",
                self.version
            ));
        }
        let [d1, d2] = self.lod_distances;
        if !(d1 > 0.0 && d2 > d1 && self.impostor_distance > d2) {
            return Err(format!(
                "crowd.toml : distances incohérentes (lod_distances = [{d1}, {d2}], \
                 impostor_distance = {}) ; il faut 0 < LOD 1 < LOD 2 < imposteur",
                self.impostor_distance
            ));
        }
        if !(0.0..0.5).contains(&self.hysteresis) || !(0.0..0.5).contains(&self.fade_band) {
            return Err(format!(
                "crowd.toml : hysteresis ({}) et fade_band ({}) doivent être entre 0 et 0.5",
                self.hysteresis, self.fade_band
            ));
        }
        if self.anim_rates.iter().any(|r| !r.is_finite() || *r < 0.0) {
            return Err(format!(
                "crowd.toml : anim_rates {:?} doit contenir 4 fréquences ≥ 0 (0 = chaque image)",
                self.anim_rates
            ));
        }
        if self.max_distance <= 0.0 {
            return Err("crowd.toml : max_distance doit être > 0".to_owned());
        }
        Ok(())
    }
}

impl Default for CrowdSettings {
    fn default() -> Self {
        Self {
            version: CROWD_SETTINGS_VERSION,
            enabled: true,
            lod_distances: Self::default_lod_distances(),
            impostor_distance: Self::default_impostor_distance(),
            impostors: true,
            hysteresis: Self::default_hysteresis(),
            fade_band: Self::default_fade_band(),
            detailed_budget: Self::default_budget(),
            anim_rates: Self::default_anim_rates(),
            max_distance: Self::default_max_distance(),
            shadows: true,
            debug_colors: false,
        }
    }
}

/// Priorité d'affichage d'un personnage pour le joueur local.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CrowdPriorityLevel {
    /// Ami : LOD maximal et animation pleine fréquence à toute distance visible.
    #[default]
    Friend,
    /// Membre du groupe : même traitement qu'un ami.
    Group,
}

/// Composant : ce personnage est un ami ou un membre du groupe du joueur local
/// (posé par `crowd_set_friends`, annulable).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CrowdPriority {
    /// Ami ou groupe.
    #[serde(default)]
    pub level: CrowdPriorityLevel,
}

/// Composant : pièces d'équipement (`.glb` riggés sur le même squelette) fusionnées avec le
/// `Model3d` en un seul maillage et un seul appel de dessin.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct CrowdOutfit {
    /// Chemins des pièces, relatifs au dossier des assets (ex. `models/chapeau.glb`).
    pub parts: Vec<String>,
}

/// Statistiques de la dernière image du chemin foule (lues par `crowd_stats`).
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct CrowdStats {
    /// Personnages soumis.
    pub total: u32,
    /// Hors champ ou trop loin.
    pub culled: u32,
    /// Personnages par niveau : LOD 0, LOD 1, LOD 2, imposteur (un personnage en fondu
    /// compte dans les deux).
    pub per_level: [u32; 4],
    /// Amis et groupe dessinés.
    pub friends: u32,
    /// Personnages rétrogradés du LOD 0 au LOD 1 faute de budget.
    pub over_budget: u32,
    /// Appels de dessin du chemin foule (passe d'ombre comprise).
    pub draw_calls: u32,
    /// Triangles dessinés par le chemin foule (passe principale).
    pub triangles: u64,
    /// Poses calculées sur le CPU pendant l'image (0 attendu : animation sur GPU).
    pub cpu_pose_samples: u64,
    /// Temps CPU de préparation (tri, LOD, tampons), en millisecondes.
    pub cpu_ms: f32,
    /// Temps d'attente du GPU (dernière mesure, mode `--bench`), en millisecondes.
    pub gpu_ms: Option<f32>,
    /// Modèles de foule chargés, par chemin (avec leurs pièces).
    pub models: BTreeMap<String, u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_round_trips_through_toml() {
        let settings = CrowdSettings::default();
        let text = settings.to_toml();
        assert!(text.contains("version = 1"), "{text}");
        assert_eq!(CrowdSettings::from_toml(&text).unwrap(), settings);
    }

    #[test]
    fn errors_name_fields_and_limits() {
        let err = CrowdSettings::from_toml("version = 1\nlod_distance = 3").unwrap_err();
        assert!(
            err.contains("lod_distances") && err.contains("detailed_budget"),
            "{err}"
        );
        let err = CrowdSettings::from_toml("version = 1\nlod_distances = [50, 20]").unwrap_err();
        assert!(err.contains("LOD 1 < LOD 2"), "{err}");
        let err = CrowdSettings::from_toml("version = 7").unwrap_err();
        assert!(err.contains("attendue : 1"), "{err}");
    }
}
