//! Localisation de SimpleEngine : des clés (`menu.play`) traduites par un fichier JSON par langue.
//!
//! Fichier `assets/i18n/fr.json` :
//! ```json
//! { "version": 1, "language": "fr", "name": "Français",
//!   "strings": { "menu.play": "Jouer", "hud.score": "Score : {left} – {right}" } }
//! ```
//!
//! ```no_run
//! use se_i18n::Translator;
//! # fn demo() -> Result<(), se_i18n::I18nError> {
//! let mut tr = Translator::load_dir("assets/i18n", "en")?;
//! tr.set_language("fr")?;
//! assert_eq!(tr.t("menu.play"), "Jouer");
//! let score = tr.t_args("hud.score", &[("left", "3"), ("right", "1")]);
//! # Ok(()) }
//! ```

mod error;
mod translator;

pub use error::I18nError;
pub use translator::{LOCALE_EXTENSION, LOCALE_VERSION, LocaleFile, Translator};
