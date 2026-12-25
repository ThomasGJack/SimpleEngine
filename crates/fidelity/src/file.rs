//! Fichiers de références `.seref` (TOML).
//!
//! ```toml
//! version = 1
//! id = "chute"
//! title = "Chute des objets"
//!
//! [[line]]
//! id = "bille"
//! title = "Bille lâchée de 5 m : hauteur après une demi-seconde"
//! expected = 3.774
//! unit = "m"
//! tolerance = "2 %"
//! source = "h − g t² / 2"
//! scene = { file = "scenes/bille.sescene", entity = "Bille", field = "Transform3d.translation.1", seconds = 0.5 }
//! ```

use std::path::Path;

use serde::Deserialize;

use crate::error::FidelityError;

/// Version du format.
const VERSION: u32 = 1;

include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

/// Écart permis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tolerance {
    /// Part de la valeur attendue (%).
    Percent(f64),
    /// Dans l'unité de la mesure.
    Absolute(f64),
}

/// Un sujet : un fichier.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
    /// Version du format.
    pub version: u32,
    /// Identifiant court, unique.
    pub id: String,
    /// Titre lisible.
    pub title: String,
    /// Place dans le tableau (petit d'abord).
    #[serde(default)]
    pub order: i32,
    /// Fiche à lire avant les chiffres.
    #[serde(default)]
    pub sheet: Option<String>,
    /// Références.
    #[serde(default, rename = "line")]
    pub lines: Vec<Line>,
}

/// Une référence.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Line {
    /// Identifiant, unique dans son sujet.
    pub id: String,
    /// Ce qui est comparé.
    pub title: String,
    /// Valeur attendue ; absente si la sonde la calcule.
    #[serde(default)]
    pub expected: Option<f64>,
    /// Unité des valeurs.
    #[serde(default)]
    pub unit: String,
    /// Écart permis : « 2 % » ou « 0.05 m ».
    #[serde(default)]
    tolerance: Option<String>,
    /// Ou plage de valeurs acceptées, [de, à].
    #[serde(default)]
    pub accept: Option<[f64; 2]>,
    /// D'où vient la valeur attendue.
    pub source: String,
    /// Sonde qui la mesure.
    #[serde(default)]
    pub probe: Option<String>,
    /// Mesure de cette sonde.
    #[serde(default)]
    pub measure: Option<String>,
    /// Ou scène à jouer, sans code.
    #[serde(default)]
    pub scene: Option<Scene>,
    /// Phase qui la branchera, si rien ne la mesure encore.
    #[serde(default)]
    pub phase: Option<u32>,
    /// Trop longue pour le mode court.
    #[serde(default)]
    pub full: bool,
    /// Préréglages de qualité tenus à la tolérance ; les autres sont suivis d'une version à
    /// l'autre. Vide : tous.
    #[serde(default)]
    pub promised: Vec<String>,
    /// Durée, qui varie d'un passage à l'autre : seule la tolérance alerte, pas une hausse.
    #[serde(default)]
    pub noisy: bool,
    /// Vidéo ou image à regarder à côté.
    #[serde(default)]
    pub look: Option<String>,
}

/// Comment tirer une valeur de la suite relevée à chaque tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Take {
    /// La dernière.
    #[default]
    Last,
    /// La plus grande.
    Max,
    /// La plus petite.
    Min,
    /// La moyenne.
    Mean,
    /// L'instant (s) où elle passe sous `level`.
    TimeBelow,
    /// L'instant (s) où elle passe au-dessus de `level`.
    TimeAbove,
}

/// Scène jouée par le moteur, et ce qu'on y lit.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// Scène, relative au dossier du fichier `.seref` ou aux assets.
    pub file: String,
    /// Nom de l'entité suivie.
    pub entity: String,
    /// Composant et champ : « Transform3d.translation.1 » est la hauteur.
    pub field: String,
    /// Durée jouée (s).
    pub seconds: f64,
    /// Début de la mesure (s).
    #[serde(default)]
    pub from: f64,
    /// Valeur gardée.
    #[serde(default)]
    pub take: Take,
    /// Seuil de `time_below` et `time_above`.
    #[serde(default)]
    pub level: f64,
}

impl Line {
    /// Écart permis, lu dans le texte.
    ///
    /// # Errors
    /// Texte illisible, ou unité différente de celle de la valeur.
    pub fn tolerance(&self) -> Result<Option<Tolerance>, String> {
        let Some(text) = &self.tolerance else {
            return Ok(None);
        };
        let text = text.trim();
        let end = text
            .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | ',' | '-')))
            .unwrap_or(text.len());
        let (number, unit) = text.split_at(end);
        let unit = unit.trim();
        let value: f64 = number.replace(',', ".").parse().map_err(|_| {
            format!("tolérance « {text} » illisible ; exemples : \"2 %\", \"0.05 m\"")
        })?;
        if !(value.is_finite() && value > 0.0) {
            return Err(format!("tolérance « {text} » : nombre positif attendu"));
        }
        if unit == "%" && self.unit != "%" {
            Ok(Some(Tolerance::Percent(value)))
        } else if unit == self.unit || unit.is_empty() {
            Ok(Some(Tolerance::Absolute(value)))
        } else {
            Err(format!(
                "tolérance en « {unit} », valeur en « {} » : même unité ou % attendu",
                self.unit
            ))
        }
    }

    /// `true` si quelque chose la mesure déjà.
    #[must_use]
    pub fn wired(&self) -> bool {
        self.probe.is_some() || self.scene.is_some()
    }

    fn check(&self) -> Result<(), String> {
        let tolerance = self.tolerance()?;
        if self.source.trim().is_empty() {
            return Err("`source` vide : dire d'où vient la valeur attendue".to_owned());
        }
        if self.probe.is_some() && self.scene.is_some() {
            return Err("`probe` ou `scene`, pas les deux".to_owned());
        }
        if self.probe.is_some() != self.measure.is_some() {
            return Err("`probe` et `measure` vont ensemble".to_owned());
        }
        if !self.wired() && self.phase.is_none() {
            return Err(
                "rien ne la mesure : donner `scene`, `probe` et `measure`, ou la `phase` qui la branchera"
                    .to_owned(),
            );
        }
        if let Some([low, high]) = self.accept {
            if low.partial_cmp(&high) != Some(std::cmp::Ordering::Less) {
                return Err(format!("`accept` : [de, à] attendu, reçu [{low}, {high}]"));
            }
            if self.expected.is_some_and(|e| e < low || e > high) {
                return Err("`expected` hors de la plage `accept`".to_owned());
            }
            if tolerance.is_some() {
                return Err("`accept` ou `tolerance`, pas les deux".to_owned());
            }
        } else if self.expected.is_none() && self.probe.is_none() {
            return Err("`expected` ou `accept` manque".to_owned());
        } else if self.expected.is_some() && tolerance.is_none() {
            return Err("`tolerance` manque ; exemples : \"2 %\", \"0.05 m\"".to_owned());
        }
        if self.expected == Some(0.0) && matches!(tolerance, Some(Tolerance::Percent(_))) {
            return Err(
                "un pour cent de zéro ne veut rien dire : tolérance dans l'unité".to_owned(),
            );
        }
        if let Some(s) = &self.scene
            && !(s.seconds > 0.0 && s.seconds <= 600.0 && s.from >= 0.0 && s.from < s.seconds)
        {
            return Err("`scene` : `seconds` de 0 à 600, `from` avant la fin".to_owned());
        }
        Ok(())
    }
}

impl Subject {
    /// Lit et vérifie le texte d'un fichier ; `path` sert aux messages.
    ///
    /// # Errors
    /// TOML invalide ou ligne incomplète.
    pub fn parse(path: &str, text: &str) -> Result<Self, FidelityError> {
        let wrong = |reason: String| FidelityError::File {
            path: path.to_owned(),
            reason,
        };
        let subject: Self = toml::from_str(text).map_err(|e| wrong(e.to_string()))?;
        if subject.version != VERSION {
            return Err(wrong(format!(
                "version {} ; version lue par ce moteur : {VERSION}",
                subject.version
            )));
        }
        for (i, line) in subject.lines.iter().enumerate() {
            let twice = subject.lines[..i].iter().any(|l| l.id == line.id);
            let reason = if twice {
                Err("identifiant déjà pris dans ce fichier".to_owned())
            } else {
                line.check()
            };
            reason.map_err(|reason| FidelityError::Line {
                path: path.to_owned(),
                line: line.id.clone(),
                reason,
            })?;
        }
        Ok(subject)
    }

    /// Références livrées avec le moteur.
    ///
    /// # Errors
    /// Voir [`Self::parse`].
    pub fn builtin() -> Result<Vec<Self>, FidelityError> {
        EMBEDDED
            .iter()
            .map(|(name, text)| Self::parse(name, text))
            .collect()
    }

    /// Références d'un dossier (celles d'un jeu) ; vide s'il n'existe pas.
    ///
    /// # Errors
    /// Fichier illisible, ou voir [`Self::parse`].
    pub fn in_folder(folder: &Path) -> Result<Vec<Self>, FidelityError> {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return Ok(Vec::new());
        };
        let mut files: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "seref"))
            .collect();
        files.sort();
        files
            .iter()
            .map(|path| {
                let name = path.display().to_string();
                let text = std::fs::read_to_string(path).map_err(|e| FidelityError::File {
                    path: name.clone(),
                    reason: e.to_string(),
                })?;
                Self::parse(&name, &text)
            })
            .collect()
    }
}
