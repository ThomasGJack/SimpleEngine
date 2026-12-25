//! Réglages de l'écran de chargement d'un jeu (`loading.toml`, dans ses assets).
//!
//! ```toml
//! version = 1
//! style = "bar"                # bar, ring, steps, image
//! accent = "#f2782a"
//! logo = "ui/logo.png"
//! tips = ["Maintiens Maj pour courir."]
//! ```

use std::path::Path;

use se_ui::{Theme, Transition};
use serde::{Deserialize, Serialize};

/// Fichier des réglages, relatif aux assets.
pub const CONFIG_FILE: &str = "loading.toml";
/// Version du format.
pub const CONFIG_VERSION: u32 = 1;
/// Étapes du jeu, au plus.
const MOST_STEPS: usize = 6;
/// Durée minimale de l'écran, au plus (s) : au-delà, le joueur attendrait pour rien.
const MOST_SECONDS: f32 = 30.0;

/// Réglage refusé.
#[derive(Debug, thiserror::Error)]
pub enum LoadingError {
    /// Fichier illisible.
    #[error("écran de chargement « {path} » : {reason}")]
    File {
        /// Fichier.
        path: String,
        /// Raison.
        reason: String,
    },
    /// Valeur hors des bornes.
    #[error("écran de chargement : {0}")]
    Value(String),
    /// Écran impossible à construire ou à dessiner.
    #[error(transparent)]
    Screen(#[from] se_ui::UiError),
}

/// Modèle d'écran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Barre en bas, logo ou titre au centre.
    #[default]
    Bar,
    /// Anneau au centre, pourcentage dedans.
    Ring,
    /// Liste des étapes qui se cochent.
    Steps,
    /// Image plein écran, astuces et barre fine en bas.
    Image,
}

impl Style {
    /// Noms acceptés.
    pub const NAMES: [&'static str; 4] = ["bar", "ring", "steps", "image"];

    /// Nom dans le fichier.
    #[must_use]
    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// Ce que l'écran attend avant de laisser jouer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Wait {
    /// Tout ce que montre la scène.
    #[default]
    All,
    /// Le moteur, les shaders et les étapes du jeu ; modèles, images et sons arrivent en jouant.
    Essential,
}

/// Que faire d'un fichier absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OnMissing {
    /// Le dire et laisser choisir : réessayer, continuer.
    #[default]
    Ask,
    /// Jouer avec un remplaçant ; la console le dit.
    Continue,
}

/// Étape ajoutée par le jeu, finie quand un script appelle `loading.finish(id)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CustomStep {
    /// Identifiant.
    pub id: String,
    /// Texte montré, ou `@clé` d'une traduction.
    pub text: String,
}

/// Réglages de l'écran de chargement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct LoadingConfig {
    /// Version du format (1).
    pub version: u32,
    /// Modèle d'écran.
    pub style: Style,
    /// Couleur de fond.
    pub background: String,
    /// Couleur de la barre et des repères.
    pub accent: String,
    /// Couleur des textes.
    pub text: String,
    /// Image du logo, relative aux assets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logo: Option<String>,
    /// Image plein écran.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// Titre (ou `@clé`) ; absent : le nom du jeu, vide : aucun.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Astuces (ou `@clé`), l'une après l'autre.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tips: Vec<String>,
    /// Durée d'une astuce (s).
    pub tip_seconds: f32,
    /// Musique jouée pendant l'attente.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub music: Option<String>,
    /// Disparition de l'écran.
    pub transition: Transition,
    /// Durée minimale de l'écran (s) ; 0 : le jeu commence dès qu'il est prêt.
    pub min_seconds: f32,
    /// Attend que le joueur appuie pour commencer.
    pub press_to_play: bool,
    /// Montré au changement de scène ; sinon la scène s'ouvre aussitôt, et ses modèles arrivent
    /// en jouant.
    pub on_scene_change: bool,
    /// Ce qui est attendu.
    pub wait: Wait,
    /// Fichier absent.
    pub missing: OnMissing,
    /// Étapes du jeu (génération du monde…).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<CustomStep>,
}

impl Default for LoadingConfig {
    fn default() -> Self {
        Self {
            version: CONFIG_VERSION,
            style: Style::default(),
            background: "#101114".to_owned(),
            accent: "#f08a3c".to_owned(),
            text: "#e6e6e8".to_owned(),
            logo: None,
            image: None,
            title: None,
            tips: Vec::new(),
            tip_seconds: 6.0,
            music: None,
            transition: Transition::default(),
            min_seconds: 0.0,
            press_to_play: false,
            on_scene_change: true,
            wait: Wait::default(),
            missing: OnMissing::default(),
            steps: Vec::new(),
        }
    }
}

impl LoadingConfig {
    /// Lit les réglages de `assets` ; sans fichier, ceux du moteur.
    ///
    /// # Errors
    /// [`LoadingError`] si le fichier est illisible ou une valeur refusée.
    pub fn load(assets: &Path) -> Result<Self, LoadingError> {
        let path = assets.join(CONFIG_FILE);
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text, &path.display().to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(LoadingError::File {
                path: path.display().to_string(),
                reason: e.to_string(),
            }),
        }
    }

    /// Lit des réglages écrits en TOML (`origin` pour les messages).
    ///
    /// # Errors
    /// Voir [`LoadingConfig::load`].
    pub fn parse(text: &str, origin: &str) -> Result<Self, LoadingError> {
        let file = |reason: String| LoadingError::File {
            path: origin.to_owned(),
            reason,
        };
        let config: Self =
            toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| file(e.to_string()))?;
        config.validate().map_err(|e| file(e.to_string()))?;
        Ok(config)
    }

    /// Texte TOML du fichier.
    ///
    /// # Errors
    /// Valeur que TOML ne sait pas écrire.
    pub fn to_toml(&self) -> Result<String, LoadingError> {
        toml::to_string(self).map_err(|e| LoadingError::Value(e.to_string()))
    }

    /// Vérifie couleurs, chemins et bornes.
    ///
    /// # Errors
    /// [`LoadingError::Value`] qui dit ce qui est attendu.
    pub fn validate(&self) -> Result<(), LoadingError> {
        let bad = |what: String| Err(LoadingError::Value(what));
        if self.version != CONFIG_VERSION {
            return bad(format!(
                "version {} non prise en charge (attendu {CONFIG_VERSION})",
                self.version
            ));
        }
        let theme = Theme::forge_doux();
        for (name, color) in [
            ("background", &self.background),
            ("accent", &self.accent),
            ("text", &self.text),
        ] {
            if let Err(e) = se_ui::parse_color(color, &theme) {
                return bad(format!("`{name}` : {e}"));
            }
        }
        for (name, path) in [("logo", &self.logo), ("image", &self.image)] {
            let Some(path) = path else { continue };
            if !relative(path) || !path.to_ascii_lowercase().ends_with(".png") {
                return bad(format!(
                    "`{name}` = « {path} » : attendu un PNG des assets, ex. « ui/{name}.png »"
                ));
            }
        }
        if let Some(path) = self.music.as_ref().filter(|p| !relative(p)) {
            return bad(format!(
                "`music` = « {path} » : attendu un son des assets, ex. « audio/attente.ogg »"
            ));
        }
        if !(1.0..=120.0).contains(&self.tip_seconds) {
            return bad(format!(
                "`tip_seconds` = {} : attendu entre 1 et 120",
                self.tip_seconds
            ));
        }
        if !(0.0..=MOST_SECONDS).contains(&self.min_seconds) {
            return bad(format!(
                "`min_seconds` = {} : attendu entre 0 et {MOST_SECONDS}",
                self.min_seconds
            ));
        }
        if let Err(e) = self.transition.validate() {
            return bad(format!("`transition` : {e}"));
        }
        if self.steps.len() > MOST_STEPS {
            return bad(format!("{} étapes, {MOST_STEPS} au plus", self.steps.len()));
        }
        let mut seen = std::collections::HashSet::new();
        for step in &self.steps {
            let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
            if step.id.is_empty() || !step.id.chars().all(plain) {
                return bad(format!(
                    "étape « {} » : lettres, chiffres, « _ » et « - »",
                    step.id
                ));
            }
            if crate::steps::ALL.contains(&step.id.as_str()) || !seen.insert(&step.id) {
                return bad(format!(
                    "étape « {} » déjà prise ; étapes du moteur : {}",
                    step.id,
                    crate::steps::ALL.join(", ")
                ));
            }
        }
        Ok(())
    }
}

/// Chemin qui reste dans les assets.
fn relative(path: &str) -> bool {
    !path.is_empty()
        && !path.contains(':')
        && !path.starts_with(['/', '\\'])
        && !path.split(['/', '\\']).any(|part| part == "..")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_written_and_read_back() {
        let config = LoadingConfig {
            style: Style::Ring,
            logo: Some("ui/logo.png".to_owned()),
            tips: vec!["Cours \"vite\" !".to_owned()],
            min_seconds: 1.5,
            steps: vec![CustomStep {
                id: "monde".to_owned(),
                text: "Génération du monde".to_owned(),
            }],
            ..LoadingConfig::default()
        };
        let text = config.to_toml().unwrap();
        assert_eq!(LoadingConfig::parse(&text, "essai").unwrap(), config);
        assert_eq!(
            LoadingConfig::parse("version = 1", "essai").unwrap(),
            LoadingConfig::default()
        );
    }

    #[test]
    fn a_refused_value_says_what_is_expected() {
        for (text, expected) in [
            ("accent = \"orange\"", "accent"),
            ("logo = \"../../secret.png\"", "ui/logo.png"),
            ("logo = \"C:/x.png\"", "ui/logo.png"),
            ("min_seconds = 900", "entre 0 et 30"),
            ("style = \"barre\"", "ring"),
            ("steps = [{ id = \"models\", text = \"x\" }]", "déjà prise"),
            ("couleur = \"#fff\"", "accent"),
        ] {
            let error = LoadingConfig::parse(text, "loading.toml").unwrap_err();
            assert!(error.to_string().contains(expected), "{text} : {error}");
        }
    }
}
