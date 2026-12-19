//! UI en jeu de SimpleEngine (egui reste réservé à l'éditeur).
//!
//! - mise en page flexbox par `taffy`, dans une **résolution virtuelle** (hauteur fixe, par défaut 720) ;
//! - widgets minimaux : panneau, texte, image, bouton ;
//! - focus au clavier / à la manette (navigation spatiale) et à la souris ;
//! - rendu par sprites `se_render` (texte rastérisé par `ab_glyph`, mis en cache) ;
//! - polices de secours (japonais, chinois : [`Font::default_with_fallbacks`]) ;
//! - accessibilité : taille des textes, contraste élevé, filtres daltonisme, sous-titres
//!   ([`AccessibilitySettings`], [`Subtitles`]).
//!
//! ```no_run
//! use se_ui::{Ui, Font, TextStyle, ButtonStyle, UiInput};
//! # fn demo() -> Result<(), se_ui::UiError> {
//! let font = Font::from_file("assets/fonts/Manrope.ttf")?;
//! let mut ui = Ui::new(font);
//! let root = ui.root();
//! ui.text(root, "Pong", TextStyle::new(64.0));
//! let play = ui.button(root, "Jouer", ButtonStyle::default());
//! ui.set_focus(Some(play));
//! ui.layout(1280.0, 720.0)?;
//! let response = ui.handle_input(&UiInput { accept: true, ..UiInput::default() });
//! assert_eq!(response.activated, Some(play));
//! # Ok(()) }
//! ```

mod accessibility;
mod draw;
mod error;
mod font;
mod render;
mod tree;

pub use accessibility::{
    ACCESSIBILITY_FILE, ACCESSIBILITY_VERSION, AccessibilitySettings, MAX_SUBTITLE_LINES,
    SUBTITLE_SCALE_RANGE, SubtitleKind, SubtitleLine, Subtitles,
};
pub use draw::{Color, DrawCmd, Rect, hex, srgb};
pub use error::UiError;
pub use font::{CJK_FALLBACK_FONT, DEFAULT_FONT, Font};
pub use render::{TextureLoader, UiRenderer};
pub use taffy;
pub use tree::{
    ButtonStyle, DEFAULT_VIRTUAL_HEIGHT, Nav, PanelStyle, TEXT_SCALE_RANGE, TextStyle, Ui, UiInput,
    UiResponse, WidgetId,
};
