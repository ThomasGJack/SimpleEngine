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
    /// Distance (m) en deçà de laquelle un personnage dont le modèle a du relief, de la
    /// rugosité ou de grandes images est dessiné comme un objet, avec toutes ses cartes : la
    /// foule n'en garde que la couleur, réduite. 0 = jamais.
    #[serde(default = "CrowdSettings::default_full_distance")]
    pub full_distance: f32,
    /// Nombre maximal de personnages dessinés ainsi, les plus proches d'abord.
    #[serde(default = "CrowdSettings::default_full_budget")]
    pub full_budget: u32,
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
    fn default_full_distance() -> f32 {
        20.0
    }
    fn default_full_budget() -> u32 {
        24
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
        "full_distance",
        "full_budget",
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
        if !(self.full_distance.is_finite() && self.full_distance >= 0.0) {
            return Err(format!(
                "crowd.toml : full_distance ({}) doit être ≥ 0 (0 = jamais)",
                self.full_distance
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
            full_distance: Self::default_full_distance(),
            full_budget: Self::default_full_budget(),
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

/// Pièces recolorables d'un personnage de foule (phase 81, Cohue) : la couleur de chaque
/// matériau est choisie d'après son nom (`se_render::look_slot_of`).
pub const LOOK_SLOTS: [&str; 4] = ["peau", "haut", "bas", "cheveux"];

/// Composant (phase 81, Cohue) : apparence propre d'un personnage de foule. Couleurs sRGB
/// 0..1 des pièces (absentes = couleur du modèle), taille et carrure (échelles autour de 1).
/// Rendu sur le GPU sans maillage supplémentaire : 1000 personnages tous différents restent
/// dans quelques appels de dessin.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CrowdLook {
    /// Peau.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<[f32; 3]>,
    /// Haut (chemise, veste…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<[f32; 3]>,
    /// Bas (pantalon, jupe…).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<[f32; 3]>,
    /// Cheveux et chapeau.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair: Option<[f32; 3]>,
    /// Échelle verticale (0,8 à 1,2).
    #[serde(default = "one")]
    pub height: f32,
    /// Échelle horizontale (0,8 à 1,3).
    #[serde(default = "one")]
    pub build: f32,
}

fn one() -> f32 {
    1.0
}

impl Default for CrowdLook {
    fn default() -> Self {
        Self {
            skin: None,
            top: None,
            bottom: None,
            hair: None,
            height: 1.0,
            build: 1.0,
        }
    }
}

/// Teintes de peau réalistes (sRGB), de très claire à très foncée.
const SKIN_TONES: [[f32; 3]; 10] = [
    [0.98, 0.86, 0.78],
    [0.95, 0.80, 0.69],
    [0.91, 0.74, 0.62],
    [0.87, 0.68, 0.53],
    [0.80, 0.60, 0.45],
    [0.72, 0.52, 0.38],
    [0.62, 0.43, 0.30],
    [0.52, 0.35, 0.24],
    [0.42, 0.28, 0.19],
    [0.32, 0.21, 0.15],
];

/// Cheveux : noir, bruns, châtains, blonds, roux, gris, blanc.
const HAIR: [[f32; 3]; 10] = [
    [0.06, 0.05, 0.05],
    [0.14, 0.10, 0.07],
    [0.25, 0.16, 0.10],
    [0.36, 0.24, 0.15],
    [0.55, 0.40, 0.24],
    [0.80, 0.66, 0.42],
    [0.92, 0.82, 0.58],
    [0.55, 0.22, 0.10],
    [0.55, 0.55, 0.55],
    [0.85, 0.85, 0.83],
];

/// Petit générateur déterministe (SplitMix64).
fn mix(state: &mut u64) -> f32 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = (h.fract() + 1.0).fract() * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

impl CrowdLook {
    /// Apparence réaliste tirée de `seed` (déterministe) : teinte de peau, cheveux, vêtements
    /// aux couleurs portables (neutres, sombres, quelques couleurs vives), taille et carrure.
    #[must_use]
    pub fn generate(seed: u64) -> Self {
        let mut state = seed ^ 0xC0E5_A11E_u64;
        let mut r = || mix(&mut state);
        let skin = SKIN_TONES[((r() * SKIN_TONES.len() as f32) as usize).min(SKIN_TONES.len() - 1)];
        let hair = HAIR[((r() * HAIR.len() as f32) as usize).min(HAIR.len() - 1)];
        let cloth = |r: &mut dyn FnMut() -> f32| {
            let kind = r();
            if kind < 0.35 {
                // Neutres : gris, beige, blanc cassé, noir.
                let v = 0.12 + r() * 0.8;
                hsv(0.08 + r() * 0.05, r() * 0.18, v)
            } else if kind < 0.7 {
                // Sombres : marine, bordeaux, vert forêt, brun.
                hsv(r(), 0.35 + r() * 0.4, 0.15 + r() * 0.3)
            } else {
                // Vives.
                hsv(r(), 0.45 + r() * 0.45, 0.45 + r() * 0.5)
            }
        };
        let top = cloth(&mut r);
        let bottom = cloth(&mut r);
        let height = 0.9 + (r() + r()) * 0.1;
        let build = 0.88 + (r() + r()) * 0.15;
        Self {
            skin: Some(skin),
            top: Some(top),
            bottom: Some(bottom),
            hair: Some(hair),
            height: (height * 1000.0).round() / 1000.0,
            build: (build * 1000.0).round() / 1000.0,
        }
    }

    /// Couleurs des emplacements 1 à 4 (peau, haut, bas, cheveux), sRGB 0..1.
    #[must_use]
    pub fn slots(&self) -> [Option<[f32; 3]>; 4] {
        [self.skin, self.top, self.bottom, self.hair]
    }

    /// Vérifie les bornes.
    ///
    /// # Errors
    /// Couleur hors de 0..1, taille ou carrure hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        for (name, color) in LOOK_SLOTS.iter().zip(self.slots()) {
            if let Some(c) = color
                && c.iter().any(|v| !(0.0..=1.0).contains(v))
            {
                return Err(format!("couleur « {name} » {c:?} hors de 0..1"));
            }
        }
        if !(0.6..=1.5).contains(&self.height) || !(0.6..=1.6).contains(&self.build) {
            return Err(format!(
                "taille {} (0,6 à 1,5) ou carrure {} (0,6 à 1,6) hors bornes",
                self.height, self.build
            ));
        }
        Ok(())
    }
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
    /// Personnages proches dessinés avec toutes les cartes de leur modèle, hors de `total`.
    pub full: u32,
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
mod look_tests {
    use super::*;

    #[test]
    fn looks_are_varied_and_valid() {
        let looks: Vec<CrowdLook> = (0..1000).map(CrowdLook::generate).collect();
        for l in &looks {
            l.validate().unwrap();
        }
        let mut keys: Vec<String> = looks.iter().map(|l| format!("{l:?}")).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 1000);
        assert_eq!(CrowdLook::generate(7), CrowdLook::generate(7));
    }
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
