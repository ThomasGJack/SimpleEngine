//! UI en jeu de SimpleEngine (egui reste réservé à l'éditeur).
//!
//! - mise en page flexbox par `taffy`, dans une **résolution virtuelle** (hauteur fixe, par défaut 720) ;
//! - widgets minimaux : panneau, texte, image, bouton ;
//! - focus au clavier / à la manette (navigation spatiale) et à la souris ;
//! - rendu par sprites `se_render` (texte rastérisé par `ab_glyph`, mis en cache) ;
//! - toutes les écritures (arabe, hébreu, hindi, japonais…) mises en forme par Parley, avec
//!   des polices de secours ([`Font::default_with_fallbacks`]) et une interface en miroir
//!   ([`Ui::set_right_to_left`]) ;
//! - gras, couleurs et icônes dans une phrase ([`RichText`]) ;
//! - thèmes ([`ThemeFile`]), transitions entre écrans ([`Transition`]), cartes ([`MapView`]) ;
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
mod edit;
mod error;
mod flow;
mod font;
mod gauge;
mod list;
mod map;
pub mod orders;
pub mod reader;
#[cfg(feature = "render")]
mod render;
mod rich;
mod seui;
mod shape;
pub mod templates;
mod theme;
mod transition;
mod tree;

pub use accessibility::{
    ACCESSIBILITY_FILE, ACCESSIBILITY_VERSION, AccessibilitySettings, MAX_SUBTITLE_LINES,
    SUBTITLE_SCALE_RANGE, SubtitleKind, SubtitleLine, Subtitles, reading_time,
};
pub use draw::{Color, DrawCmd, Picture, Rect, hex, srgb};
pub use edit::{DEFAULT_MAX_CHARS, EditKey, LineEditor, TextEdit};
pub use error::UiError;
pub use flow::{FlowEvent, FlowSnapshot, Layer, MapRequest, UiFlow};
pub use font::{CJK_FALLBACK_FONT, DEFAULT_FONT, FALLBACK_FONTS, Font, engine_fonts};
pub use gauge::GaugeLook;
pub use list::{SCREEN_LIST_FILE, ScreenList};
pub use map::{MapGround, MapLook, MapPoint, MapShape, MapView};
pub use reader::{AccessNode, AccessRole};
#[cfg(feature = "render")]
pub use render::{TextureLoader, UiRenderer};
pub use rich::{RichText, Span};
pub use seui::{
    Bindings, Condition, Fit, MapSource, Node, NodeType, SEUI_EXTENSION, SEUI_VERSION, ScreenDoc,
    build_screen, field_at, parse_color,
};
pub use taffy;
pub use theme::{MIN_CONTRAST, THEME_FILE, THEME_VERSION, Theme, ThemeFile, contrast_ratio, forge};
pub use transition::{
    DEFAULT_TRANSITION_SECONDS, Effect, MAX_TRANSITION_SECONDS, Transition, TransitionKind,
};
pub use tree::{
    ButtonStyle, DEFAULT_VIRTUAL_HEIGHT, Nav, PanelStyle, TEXT_SCALE_RANGE, TextStyle, Ui, UiInput,
    UiResponse, UiValue, WidgetId, WidgetInfo,
};
