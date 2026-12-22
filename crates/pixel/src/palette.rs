//! Palette du projet (`.sepalette`, JSON).
//!
//! ```json
//! {"version": 1, "name": "simple16", "colors": ["#1a1c2c", "#5d275d", "…"]}
//! ```

use serde::{Deserialize, Serialize};

use crate::{PixelError, Rgba};

/// Version du format `.sepalette`.
pub const PALETTE_VERSION: u32 = 1;
/// Extension des palettes.
pub const PALETTE_EXTENSION: &str = "sepalette";

/// Palette nommée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    /// Version du format.
    pub version: u32,
    /// Nom affiché.
    pub name: String,
    /// Couleurs, dans l'ordre d'affichage.
    pub colors: Vec<Rgba>,
}

impl Palette {
    /// Palette par défaut de SimpleEngine : 16 couleurs, du sombre au clair.
    #[must_use]
    pub fn simple16() -> Self {
        let colors = [
            "#14121c", "#3b3346", "#6e6577", "#b3adb8", "#f4f1ea", "#7a2f2f", "#c8553d", "#f08a3c",
            "#f2c14e", "#7bd88f", "#3e8a5a", "#28504f", "#2f6db5", "#6fb3e0", "#8a5fbf", "#d97cb3",
        ];
        Self {
            version: PALETTE_VERSION,
            name: "simple16".to_owned(),
            colors: colors.iter().filter_map(|c| Rgba::parse(c).ok()).collect(),
        }
    }

    /// Lit une palette JSON.
    ///
    /// # Errors
    /// [`PixelError::BadFile`] : JSON invalide ou version inconnue.
    pub fn from_json(text: &str, file: &str) -> Result<Self, PixelError> {
        let text = text.trim_start_matches('\u{feff}');
        let palette: Self = serde_json::from_str(text).map_err(|e| PixelError::BadFile {
            file: file.to_owned(),
            reason: e.to_string(),
        })?;
        if palette.version != PALETTE_VERSION {
            return Err(PixelError::BadFile {
                file: file.to_owned(),
                reason: format!(
                    "version {} non prise en charge (attendue : {PALETTE_VERSION})",
                    palette.version
                ),
            });
        }
        Ok(palette)
    }

    /// JSON lisible (une couleur par ligne).
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default() + "\n"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_version_check() {
        let p = Palette::simple16();
        assert_eq!(p.colors.len(), 16);
        assert_eq!(Palette::from_json(&p.to_json(), "p").unwrap(), p);
        let err = Palette::from_json(
            r#"{"version": 9, "name": "x", "colors": []}"#,
            "x.sepalette",
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("x.sepalette") && err.contains("version 9"),
            "{err}"
        );
    }
}
