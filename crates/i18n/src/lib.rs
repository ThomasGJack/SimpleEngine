//! Localisation de SimpleEngine : des clés (`menu.play`) traduites par un fichier JSON par langue.
//!
//! Fichier `assets/i18n/fr.json` :
//! ```json
//! { "version": 1, "language": "fr", "name": "Français",
//!   "strings": { "menu.play": "Jouer", "hud.score": "Score : {left} – {right}",
//!                "lobby.players.one": "{count} joueur", "lobby.players.other": "{count} joueurs" },
//!   "context": { "menu.play": "Bouton du menu principal, 12 caractères max." } }
//! ```
//!
//! Phase 64 : langues livrées (13 depuis la phase 143) ([`SUPPORTED_LANGUAGES`]), pluriels ([`plural_category`]),
//! nombres et dates ([`format_number`], [`format_date`]), détection de la langue du système
//! ([`detect_language`]), rapport de couverture ([`Translator::coverage`]) et textes du moteur
//! ([`engine_translator`]).
//!
//! ```no_run
//! use se_i18n::Translator;
//! # fn demo() -> Result<(), se_i18n::I18nError> {
//! let mut tr = Translator::load_dir("assets/i18n", "en")?;
//! tr.set_language("fr")?;
//! assert_eq!(tr.t("menu.play"), "Jouer");
//! let score = tr.t_args("hud.score", &[("left", "3"), ("right", "1")]);
//! assert_eq!(tr.t_count("lobby.players", 1, &[]), "1 joueur");
//! # Ok(()) }
//! ```

mod coverage;
mod engine;
mod error;
mod format;
mod languages;
mod plural;
mod translator;

pub use coverage::{LanguageCoverage, RequiredKey, language_coverage, placeholders, required_keys};
pub use engine::{ENGINE_LOCALES, engine_locales, engine_translator};
pub use error::I18nError;
pub use format::{format_date, format_integer, format_number, format_percent};
pub use languages::{
    LanguageInfo, SUPPORTED_LANGUAGES, detect_from_tags, detect_language, is_right_to_left,
    language_info, match_language, system_language_tags,
};
pub use plural::{PluralCategory, plural_categories, plural_category};
pub use translator::{LOCALE_EXTENSION, LOCALE_VERSION, LocaleFile, Translator};
