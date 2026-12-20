//! Analyse d'une ligne tapée : texte simple (proximité) ou commande `/…`.

use crate::ChatError;

/// Commandes reconnues (affichées dans les erreurs et `/help`).
pub const COMMANDS: &str = "/me, /do, /g (global), /guild, /w <nom> (privé), /lang <code>, /radio <MHz|off>, /call <nom>, /hangup, /vc <canal|off>, /help";

/// Ligne analysée.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatLine {
    /// Parole de proximité (texte sans commande).
    Say(String),
    /// Action de son personnage, à la troisième personne (`/me danse`).
    Me(String),
    /// Description de l'environnement (`/do la porte est fermée`).
    Do(String),
    /// Chat global (`/g`, `/all`, `/ooc`).
    Global(String),
    /// Chat de guilde (`/guild`, `/gu`).
    Guild(String),
    /// Message privé (`/w nom texte`, `/msg`, `/mp`).
    Whisper {
        /// Nom (ou `#id`) du destinataire.
        to: String,
        /// Texte.
        text: String,
    },
    /// Change sa langue (`/lang en`), pour la traduction IA.
    Language(String),
    /// Règle la radio (`/radio 101.5`) ou l'éteint (`/radio off`).
    Radio(Option<String>),
    /// Appelle un joueur (`/call nom`).
    Call(String),
    /// Raccroche.
    HangUp,
    /// Rejoint un canal vocal (`/vc equipe`) ou le quitte (`/vc off`).
    VoiceChannel(Option<String>),
    /// Aide.
    Help,
}

fn rest(text: &str, command: &'static str, usage: &'static str) -> Result<String, ChatError> {
    let text = text.trim();
    if text.is_empty() {
        Err(ChatError::MissingArgument { command, usage })
    } else {
        Ok(text.to_owned())
    }
}

fn on_off(arg: &str) -> Option<String> {
    let arg = arg.trim();
    if arg.is_empty() || arg.eq_ignore_ascii_case("off") {
        None
    } else {
        Some(arg.to_owned())
    }
}

/// Analyse une ligne.
///
/// # Errors
/// Ligne vide, commande inconnue, argument manquant.
pub fn parse_line(line: &str) -> Result<ChatLine, ChatError> {
    let line = line.trim();
    if line.is_empty() {
        return Err(ChatError::Empty);
    }
    let Some(body) = line.strip_prefix('/') else {
        return Ok(ChatLine::Say(line.to_owned()));
    };
    let (command, arg) = body.split_once(char::is_whitespace).unwrap_or((body, ""));
    let command = command.to_lowercase();
    Ok(match command.as_str() {
        "me" => ChatLine::Me(rest(arg, "/me", "/me sort son téléphone")?),
        "do" => ChatLine::Do(rest(arg, "/do", "/do la porte est verrouillée")?),
        "g" | "all" | "ooc" | "global" => {
            ChatLine::Global(rest(arg, "/g", "/g bonjour tout le monde")?)
        }
        "guild" | "gu" => ChatLine::Guild(rest(arg, "/guild", "/guild rendez-vous au port")?),
        "w" | "msg" | "mp" | "tell" => {
            let arg = rest(arg, "/w", "/w Alice salut !")?;
            let (to, text) =
                arg.split_once(char::is_whitespace)
                    .ok_or(ChatError::MissingArgument {
                        command: "/w",
                        usage: "/w Alice salut !",
                    })?;
            ChatLine::Whisper {
                to: to.to_owned(),
                text: rest(text, "/w", "/w Alice salut !")?,
            }
        }
        "lang" | "langue" => ChatLine::Language(rest(arg, "/lang", "/lang en")?.to_lowercase()),
        "radio" => ChatLine::Radio(on_off(arg)),
        "call" | "appel" => ChatLine::Call(rest(arg, "/call", "/call Alice")?),
        "hangup" | "raccrocher" => ChatLine::HangUp,
        "vc" | "canal" => ChatLine::VoiceChannel(on_off(arg)),
        "help" | "aide" | "?" => ChatLine::Help,
        _ => {
            return Err(ChatError::UnknownCommand {
                command: format!("/{command}"),
                known: COMMANDS.to_owned(),
            });
        }
    })
}
