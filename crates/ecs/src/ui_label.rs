//! Phase 43 : texte d'interface posé à l'écran par la scène ou un script (HUD minimal).
//!
//! L'état vit dans l'ECS : un script change l'objectif affiché par
//! `entity.set(id, "UiLabel", {...})`. Le client le dessine par-dessus la scène, la capture
//! d'écran aussi, et l'outil MCP `read_ui` le lit tel quel (même sans fenêtre) : l'IA sait
//! ce que voit le joueur.

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Texte affiché à l'écran.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UiLabel {
    /// Texte.
    pub text: String,
    /// Position du coin haut gauche, en pixels virtuels (écran de 720 px de haut, origine en
    /// haut à gauche).
    #[serde(default = "default_position")]
    pub position: [f32; 2],
    /// Taille du texte en pixels virtuels.
    #[serde(default = "default_size")]
    pub size: f32,
    /// Couleur sRGB (0 à 1) avec alpha.
    #[serde(default = "default_color")]
    pub color: [f32; 4],
    /// Rôle lisible par l'IA (« objectif », « dialogue », « vie »…).
    #[serde(default)]
    pub role: String,
    /// Masqué sans être supprimé.
    #[serde(default = "yes")]
    pub visible: bool,
    /// Phase 131 : joueur dont la vue porte ce texte, en écran partagé (`position` part alors
    /// du coin de sa vue) ; 0 : tout l'écran.
    #[serde(default, skip_serializing_if = "is_default")]
    pub player: u8,
    /// Phase 131 : point de départ de `position`.
    #[serde(default, skip_serializing_if = "is_default")]
    pub anchor: LabelAnchor,
    /// Fond sombre derrière le texte (à couper pour un viseur).
    #[serde(default = "yes", skip_serializing_if = "Clone::clone")]
    pub background: bool,
    /// Phase 143 : lit les balises de `text` : `[b]gras[/b]`, `[u]souligné[/u]`,
    /// `[color=#f2782a]couleur[/color]`, `[icon=ui/piece.png]` (`[[` pour un crochet).
    #[serde(default, skip_serializing_if = "is_default")]
    pub rich: bool,
}

/// Point de départ de la position d'un [`UiLabel`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelAnchor {
    /// Coin haut gauche de l'écran (ou de la vue du joueur).
    #[default]
    TopLeft,
    /// Centre de l'écran (ou de la vue) : le texte y est centré, puis décalé de `position`.
    Center,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn default_position() -> [f32; 2] {
    [24.0, 24.0]
}
fn default_size() -> f32 {
    28.0
}
fn default_color() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}
fn yes() -> bool {
    true
}

impl UiLabel {
    /// Fond derrière le texte (couleur sRGB et opacité) : assez opaque pour rester lisible
    /// devant un décor blanc.
    pub const BACK: (u32, f32) = (0x14_14_18, 0.94);

    /// Texte visible en haut à gauche, taille et couleur par défaut.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            position: default_position(),
            size: default_size(),
            color: default_color(),
            role: String::new(),
            visible: true,
            player: 0,
            anchor: LabelAnchor::TopLeft,
            rich: false,
            background: true,
        }
    }
}
