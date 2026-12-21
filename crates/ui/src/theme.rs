//! Jetons du thème « Forge Doux » (voir `docs/ui-design.md`), partagés par l'UI en jeu et l'éditeur.

use crate::draw::{Color, hex};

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
    ];
}

impl Default for Theme {
    fn default() -> Self {
        Self::forge_doux()
    }
}
