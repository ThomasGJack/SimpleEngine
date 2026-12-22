//! Jetons du thème « Forge Doux » (voir `docs/ui-design.md`), partagés par l'UI en jeu et l'éditeur.
//!
//! Un jeu change l'allure de toute son interface avec un fichier `ui/theme.toml` (phase 144) :
//!
//! ```toml
//! version = 1
//! base = "midnight"          # forge, light, midnight, parchment, arcade
//! panel_radius = 8           # facultatif
//! [colors]                   # facultatif : jetons à remplacer
//! accent = "#4fd1c5"
//! ```

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::UiError;
use crate::draw::{Color, hex};

/// Version du format `theme.toml`.
pub const THEME_VERSION: u32 = 1;
/// Fichier du thème d'un jeu, dans le dossier des écrans.
pub const THEME_FILE: &str = "theme.toml";
/// Contraste minimal d'un texte sur son fond (WCAG AA).
pub const MIN_CONTRAST: f32 = 4.5;
/// Bornes des rayons de coin d'un thème.
const RADIUS_RANGE: (f32, f32) = (0.0, 40.0);

/// Couleurs sRGB `0xRRGGBB` du thème Forge Doux (l'éditeur egui les lit aussi).
pub mod forge {
    /// Fond de l'application.
    pub const BG: u32 = 0x18_19_1c;
    /// Panneaux, fenêtres.
    pub const PANEL: u32 = 0x23_24_28;
    /// En-têtes, menus déroulants, boutons secondaires.
    pub const PANEL_HEADER: u32 = 0x2a_2b_30;
    /// Bordures, pistes, interrupteurs éteints.
    pub const BORDER: u32 = 0x38_3a_41;
    /// Texte principal.
    pub const TEXT: u32 = 0xe6_e6_e8;
    /// Libellés, en-têtes de section.
    pub const TEXT_MUTED: u32 = 0xa3_a6_ae;
    /// Contrôles désactivés.
    pub const TEXT_DISABLED: u32 = 0x6b_6e_76;
    /// Accent (action principale, focus, sélection).
    pub const ACCENT: u32 = 0xf0_8a_3c;
    /// Texte sur l'accent.
    pub const ON_ACCENT: u32 = 0x1c_1d_20;
    /// Succès.
    pub const OK: u32 = 0x7b_d8_8f;
    /// Alerte.
    pub const WARN: u32 = 0xf2_c1_4e;
    /// Erreur.
    pub const ERROR: u32 = 0xff_7b_72;
    /// Fond du viewport de l'éditeur.
    pub const VIEWPORT: u32 = 0x15_16_1a;
    /// Bleu des informations (manette X, mana).
    pub const INFO: u32 = 0x6f_a8_ff;
}

/// Thème de l'UI en jeu : couleurs linéaires prêtes pour le rendu, rayons et tailles.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Fond.
    pub bg: Color,
    /// Panneau (légèrement transparent en jeu).
    pub panel: Color,
    /// En-tête, bouton secondaire.
    pub panel_header: Color,
    /// Bordure.
    pub border: Color,
    /// Texte.
    pub text: Color,
    /// Texte doux.
    pub text_muted: Color,
    /// Texte désactivé.
    pub text_disabled: Color,
    /// Accent.
    pub accent: Color,
    /// Texte sur l'accent.
    pub on_accent: Color,
    /// Fond de sélection (accent à 16 %).
    pub selection: Color,
    /// Succès.
    pub ok: Color,
    /// Alerte.
    pub warn: Color,
    /// Erreur.
    pub error: Color,
    /// Information.
    pub info: Color,
    /// Fond de champ.
    pub field: Color,
    /// Voile derrière une pause ou une fenêtre (l'opacité est donnée par l'écran).
    pub scrim: Color,
    /// Bordure d'un bouton qui a le focus.
    pub focus_border: Color,
    /// Rayon des panneaux.
    pub panel_radius: f32,
    /// Rayon des contrôles en jeu (boutons, listes).
    pub control_radius: f32,
}

impl Theme {
    /// Thème « Forge Doux » choisi par Thomas.
    #[must_use]
    pub fn forge_doux() -> Self {
        use forge::*;
        Self {
            bg: hex(BG, 1.0),
            panel: hex(0x18_19_1c, 0.92),
            panel_header: hex(PANEL, 0.9),
            border: hex(BORDER, 1.0),
            text: hex(TEXT, 1.0),
            text_muted: hex(TEXT_MUTED, 1.0),
            text_disabled: hex(TEXT_DISABLED, 1.0),
            accent: hex(ACCENT, 1.0),
            on_accent: hex(ON_ACCENT, 1.0),
            selection: hex(ACCENT, 0.16),
            ok: hex(OK, 1.0),
            warn: hex(WARN, 1.0),
            error: hex(ERROR, 1.0),
            info: hex(INFO, 1.0),
            field: hex(BG, 1.0),
            scrim: hex(0x0c_0d_10, 0.6),
            focus_border: hex(0xff_c0_8a, 1.0),
            panel_radius: 16.0,
            control_radius: 14.0,
        }
    }

    /// Couleur d'un jeton par son nom (`accent`, `text_muted`…), pour les fichiers `.seui`.
    #[must_use]
    pub fn token(&self, name: &str) -> Option<Color> {
        Some(match name {
            "bg" => self.bg,
            "panel" => self.panel,
            "panel_header" => self.panel_header,
            "border" => self.border,
            "text" => self.text,
            "text_muted" => self.text_muted,
            "text_disabled" => self.text_disabled,
            "accent" => self.accent,
            "on_accent" => self.on_accent,
            "selection" => self.selection,
            "ok" => self.ok,
            "warn" => self.warn,
            "error" => self.error,
            "info" => self.info,
            "field" => self.field,
            "scrim" => self.scrim,
            "focus_border" => self.focus_border,
            _ => return None,
        })
    }

    /// Noms des jetons acceptés par [`Theme::token`].
    pub const TOKENS: &'static [&'static str] = &[
        "bg",
        "panel",
        "panel_header",
        "border",
        "text",
        "text_muted",
        "text_disabled",
        "accent",
        "on_accent",
        "selection",
        "ok",
        "warn",
        "error",
        "info",
        "field",
        "scrim",
        "focus_border",
    ];

    /// Noms des thèmes livrés avec le moteur.
    pub const PRESETS: &'static [&'static str] =
        &["forge", "light", "midnight", "parchment", "arcade"];

    /// Thème livré avec le moteur, par son nom ([`Theme::PRESETS`]).
    #[must_use]
    pub fn preset(name: &str) -> Option<Self> {
        // Fond, panneau, en-tête, bordure, texte, texte doux, texte éteint, accent, texte sur
        // l'accent, bordure de focus ; puis rayons des panneaux et des contrôles.
        let (c, radius): ([u32; 10], (f32, f32)) = match name {
            "forge" => return Some(Self::forge_doux()),
            "light" => (
                [
                    0xf3_f4_f6, 0xff_ff_ff, 0xe6_e8_ec, 0xc2_c7_d0, 0x1b_1e_24, 0x50_56_62,
                    0x8b_91_9c, 0xb4_4d_08, 0xff_ff_ff, 0x7a_33_04,
                ],
                (16.0, 14.0),
            ),
            "midnight" => (
                [
                    0x0e_13_20, 0x16_1d_2f, 0x1d_27_3e, 0x33_40_5e, 0xe6_ec_f8, 0xa0_ad_c6,
                    0x66_72_8c, 0x5a_b0_ff, 0x08_12_20, 0xb8_dc_ff,
                ],
                (14.0, 10.0),
            ),
            "parchment" => (
                [
                    0xe9_d9_b4, 0xf3_e7_c9, 0xdc_c7_98, 0xa5_86_4f, 0x33_22_12, 0x5e_46_2b,
                    0x94_7d_5c, 0x8c_2f_1b, 0xfb_f3_df, 0x4f_17_0b,
                ],
                (6.0, 4.0),
            ),
            "arcade" => (
                [
                    0x10_08_1f, 0x1a_0d_33, 0x29_15_4d, 0x5b_2f_a0, 0xf6_f0_ff, 0xc0_ab_e6,
                    0x80_6a_a8, 0x2b_f5_c8, 0x06_1c_17, 0xff_5f_c4,
                ],
                (0.0, 0.0),
            ),
            _ => return None,
        };
        let light = matches!(name, "light" | "parchment");
        let state = |dark: u32, on_light: u32| hex(if light { on_light } else { dark }, 1.0);
        Some(Self {
            bg: hex(c[0], 1.0),
            panel: hex(c[1], 0.94),
            panel_header: hex(c[2], 0.95),
            border: hex(c[3], 1.0),
            text: hex(c[4], 1.0),
            text_muted: hex(c[5], 1.0),
            text_disabled: hex(c[6], 1.0),
            accent: hex(c[7], 1.0),
            on_accent: hex(c[8], 1.0),
            selection: hex(c[7], 0.16),
            ok: state(forge::OK, 0x1c_6b_33),
            warn: state(forge::WARN, 0x7d_55_00),
            error: state(forge::ERROR, 0xb0_24_1c),
            info: state(forge::INFO, 0x1d_56_b0),
            field: hex(c[0], 1.0),
            // Un voile clair garde lisibles les textes foncés écrits directement dessus.
            scrim: if light {
                hex(c[0], 0.6)
            } else {
                hex(0x0c_0d_10, 0.6)
            },
            focus_border: hex(c[9], 1.0),
            panel_radius: radius.0,
            control_radius: radius.1,
        })
    }

    /// Thème contraste élevé (accessibilité) : fonds noirs, textes blancs, accent jaune ; les
    /// formes restent celles du jeu.
    #[must_use]
    pub fn high_contrast(&self) -> Self {
        let (black, white, yellow) = (hex(0, 1.0), hex(0xff_ff_ff, 1.0), hex(0xff_d4_00, 1.0));
        Self {
            bg: black,
            panel: black,
            panel_header: black,
            border: white,
            text: white,
            text_muted: white,
            text_disabled: hex(0xb0_b0_b0, 1.0),
            accent: yellow,
            on_accent: black,
            selection: hex(0xff_d4_00, 0.3),
            ok: hex(0x6d_ff_8f, 1.0),
            warn: yellow,
            error: hex(0xff_9a_92, 1.0),
            info: hex(0x9c_c8_ff, 1.0),
            field: black,
            scrim: hex(0, 0.9),
            focus_border: white,
            panel_radius: self.panel_radius,
            control_radius: self.control_radius,
        }
    }

    fn token_mut(&mut self, name: &str) -> Option<&mut Color> {
        Some(match name {
            "bg" => &mut self.bg,
            "panel" => &mut self.panel,
            "panel_header" => &mut self.panel_header,
            "border" => &mut self.border,
            "text" => &mut self.text,
            "text_muted" => &mut self.text_muted,
            "text_disabled" => &mut self.text_disabled,
            "accent" => &mut self.accent,
            "on_accent" => &mut self.on_accent,
            "selection" => &mut self.selection,
            "ok" => &mut self.ok,
            "warn" => &mut self.warn,
            "error" => &mut self.error,
            "info" => &mut self.info,
            "field" => &mut self.field,
            "scrim" => &mut self.scrim,
            "focus_border" => &mut self.focus_border,
            _ => return None,
        })
    }

    /// Couples texte / fond trop peu contrastés (moins de [`MIN_CONTRAST`]), en clair :
    /// « text_muted sur panel : 2,8 (4,5 au moins) ».
    #[must_use]
    pub fn contrast_issues(&self) -> Vec<String> {
        [
            ("text", "bg", self.text, self.bg),
            ("text", "panel", self.text, self.panel),
            ("text", "panel_header", self.text, self.panel_header),
            ("text_muted", "panel", self.text_muted, self.panel),
            ("on_accent", "accent", self.on_accent, self.accent),
            ("text", "field", self.text, self.field),
        ]
        .into_iter()
        .filter_map(|(text, back, a, b)| {
            let ratio = contrast_ratio(a, b);
            (ratio < MIN_CONTRAST).then(|| {
                format!(
                    "« {text} » sur « {back} » : contraste {ratio:.1} ({MIN_CONTRAST} au moins)"
                )
            })
        })
        .collect()
    }
}

/// Contraste entre deux couleurs opaques (WCAG, de 1 à 21).
#[must_use]
pub fn contrast_ratio(a: Color, b: Color) -> f32 {
    let light = |c: Color| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2] + 0.05;
    let (a, b) = (light(a), light(b));
    a.max(b) / a.min(b)
}

/// Fichier `ui/theme.toml` : un thème livré, dont on remplace ce qu'on veut.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeFile {
    /// Version du format (1).
    pub version: u32,
    /// Thème de départ ([`Theme::PRESETS`]).
    #[serde(default = "default_base")]
    pub base: String,
    /// Rayon des panneaux.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_radius: Option<f32>,
    /// Rayon des boutons et des contrôles.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub control_radius: Option<f32>,
    /// Couleurs remplacées : jeton → `#rrggbb`, avec une opacité facultative (`#rrggbb@0.9`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, String>,
}

fn default_base() -> String {
    "forge".to_owned()
}

impl Default for ThemeFile {
    fn default() -> Self {
        Self {
            version: THEME_VERSION,
            base: default_base(),
            panel_radius: None,
            control_radius: None,
            colors: BTreeMap::new(),
        }
    }
}

impl ThemeFile {
    /// Thème décrit par ce fichier.
    ///
    /// # Errors
    /// [`UiError::Theme`] : base, jeton, couleur ou rayon invalide (avec ce qui existe).
    pub fn theme(&self) -> Result<Theme, UiError> {
        if self.version != THEME_VERSION {
            return Err(UiError::Theme(format!(
                "version {} inconnue (version gérée : {THEME_VERSION})",
                self.version
            )));
        }
        let base = Theme::preset(&self.base).ok_or_else(|| {
            UiError::Theme(format!(
                "thème « {} » inconnu ; thèmes : {}",
                self.base,
                Theme::PRESETS.join(", ")
            ))
        })?;
        let mut theme = base.clone();
        for (token, color) in &self.colors {
            let value = crate::parse_color(color, &base).map_err(UiError::Theme)?;
            let slot = theme.token_mut(token).ok_or_else(|| {
                UiError::Theme(format!(
                    "couleur « {token} » inconnue ; couleurs : {}",
                    Theme::TOKENS.join(", ")
                ))
            })?;
            *slot = value;
        }
        // La sélection suit l'accent choisi, sauf si le fichier la donne.
        if self.colors.contains_key("accent") && !self.colors.contains_key("selection") {
            theme.selection = [theme.accent[0], theme.accent[1], theme.accent[2], 0.16];
        }
        for (name, value, slot) in [
            ("panel_radius", self.panel_radius, &mut theme.panel_radius),
            (
                "control_radius",
                self.control_radius,
                &mut theme.control_radius,
            ),
        ] {
            let Some(v) = value else { continue };
            let (lo, hi) = RADIUS_RANGE;
            if !(v.is_finite() && (lo..=hi).contains(&v)) {
                return Err(UiError::Theme(format!(
                    "« {name} » = {v} hors bornes (de {lo} à {hi})"
                )));
            }
            *slot = v;
        }
        Ok(theme)
    }

    /// Lit un texte TOML et vérifie qu'il donne un thème.
    ///
    /// # Errors
    /// [`UiError::Theme`].
    pub fn from_toml(text: &str) -> Result<Self, UiError> {
        let file: Self = toml::from_str(text).map_err(|e| UiError::Theme(e.to_string()))?;
        file.theme()?;
        Ok(file)
    }

    /// Lit un fichier ; absent : thème par défaut du moteur.
    ///
    /// # Errors
    /// [`UiError::Theme`] : fichier illisible ou invalide.
    pub fn load_or_default(path: &Path) -> Result<Self, UiError> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::from_toml(&text)
                .map_err(|e| UiError::Theme(format!("« {} » : {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(UiError::Theme(format!(
                "« {} » illisible : {e}",
                path.display()
            ))),
        }
    }

    /// Texte TOML.
    ///
    /// # Errors
    /// [`UiError::Theme`] si le thème est invalide.
    pub fn to_toml(&self) -> Result<String, UiError> {
        self.theme()?;
        toml::to_string_pretty(self).map_err(|e| UiError::Theme(e.to_string()))
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::forge_doux()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_is_readable() {
        for name in Theme::PRESETS {
            let theme = Theme::preset(name).unwrap();
            assert_eq!(theme.contrast_issues(), Vec::<String>::new(), "{name}");
            assert!(theme.high_contrast().contrast_issues().is_empty());
        }
        assert!(Theme::preset("inconnu").is_none());
        let mut theme = Theme::forge_doux();
        for token in Theme::TOKENS {
            assert_eq!(theme.token(token), theme.token_mut(token).copied());
        }
    }

    #[test]
    fn theme_file_replaces_a_few_tokens() {
        let file = ThemeFile::from_toml(
            "version = 1\nbase = \"midnight\"\npanel_radius = 4\n[colors]\naccent = \"#ffd400\"\n",
        )
        .unwrap();
        let theme = file.theme().unwrap();
        assert_eq!(theme.accent, hex(0xff_d4_00, 1.0));
        assert_eq!(theme.selection, hex(0xff_d4_00, 0.16));
        assert_eq!(theme.panel_radius, 4.0);
        assert_eq!(theme.text, Theme::preset("midnight").unwrap().text);
        assert_eq!(
            ThemeFile::from_toml(&file.to_toml().unwrap()).unwrap(),
            file
        );
        for (text, wanted) in [
            ("version = 1\nbase = \"rose\"", "midnight"),
            ("version = 1\n[colors]\nfond = \"#000000\"", "panel_header"),
            ("version = 1\n[colors]\nbg = \"noir\"", "#rrggbb"),
            ("version = 1\ncontrol_radius = 900", "hors bornes"),
            ("version = 2", "version"),
        ] {
            let err = ThemeFile::from_toml(text).unwrap_err().to_string();
            assert!(err.contains(wanted), "{err}");
        }
        // Un thème illisible est accepté, mais ses défauts sont nommés.
        let grey = ThemeFile::from_toml("version = 1\n[colors]\ntext = \"#3a3a40\"").unwrap();
        assert!(grey.theme().unwrap().contrast_issues()[0].contains("« text »"));
    }
}
