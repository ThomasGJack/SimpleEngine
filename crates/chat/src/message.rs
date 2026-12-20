//! Message de chat tel qu'il circule (JSON dans `ServerMessage::Chat`) et s'affiche.

use serde::{Deserialize, Serialize};

/// Canal d'un message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatChannel {
    /// Joueurs dans le rayon de proximité.
    Proximity,
    /// Tout le serveur.
    Global,
    /// Membres de la guilde.
    Guild,
    /// Un seul destinataire.
    Private,
    /// Message du serveur (erreurs, annonces, réponses aux commandes).
    System,
}

impl ChatChannel {
    /// Lit un nom (`proximity`, `global`, `guild`, `private`, `system`).
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "proximity" => Self::Proximity,
            "global" => Self::Global,
            "guild" => Self::Guild,
            "private" => Self::Private,
            "system" => Self::System,
            _ => return None,
        })
    }

    /// Libellé court affiché devant le message.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Proximity => "Proximité",
            Self::Global => "Global",
            Self::Guild => "Guilde",
            Self::Private => "Privé",
            Self::System => "Serveur",
        }
    }
}

/// Nature du message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatKind {
    /// Parole.
    Say,
    /// Action du personnage (`/me`).
    Me,
    /// Description de l'environnement (`/do`).
    Do,
    /// Message du serveur.
    System,
    /// Traduction d'un message précédent (champ `translation_of`).
    Translation,
}

/// Un message de chat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Identifiant (croissant).
    pub id: u64,
    /// Tick du serveur.
    pub tick: u64,
    /// Canal.
    pub channel: ChatChannel,
    /// Nature.
    pub kind: ChatKind,
    /// Entité de l'auteur (`None` : serveur ou IA).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u32>,
    /// Nom affiché de l'auteur.
    pub from_name: String,
    /// Destinataire d'un message privé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<u32>,
    /// Guilde (canal guilde).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guild: Option<String>,
    /// Texte (déjà filtré).
    pub text: String,
    /// Langue du texte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Durée de la bulle au-dessus de l'auteur (proximité seulement).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bubble_seconds: Option<f32>,
    /// Message traduit (pour [`ChatKind::Translation`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation_of: Option<u64>,
    /// Le filtre a masqué au moins un mot.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub filtered: bool,
}

impl ChatMessage {
    /// Ligne affichée dans la fenêtre de chat.
    #[must_use]
    pub fn display(&self) -> String {
        let label = self.channel.label();
        match self.kind {
            ChatKind::Me => format!("* {} {}", self.from_name, self.text),
            ChatKind::Do => format!("* {} (( {} ))", self.text, self.from_name),
            ChatKind::System => format!("[{label}] {}", self.text),
            ChatKind::Translation => format!(
                "[{}] {} : {}",
                self.language.as_deref().unwrap_or("?"),
                self.from_name,
                self.text
            ),
            ChatKind::Say => match &self.guild {
                Some(g) if self.channel == ChatChannel::Guild => {
                    format!("[{label} {g}] {} : {}", self.from_name, self.text)
                }
                _ => format!("[{label}] {} : {}", self.from_name, self.text),
            },
        }
    }

    /// Texte de la bulle au-dessus de la tête (`None` : pas de bulle).
    #[must_use]
    pub fn bubble_text(&self) -> Option<String> {
        self.bubble_seconds?;
        Some(match self.kind {
            ChatKind::Me => format!("* {} *", self.text),
            ChatKind::Do => format!("(( {} ))", self.text),
            _ => self.text.clone(),
        })
    }

    /// JSON envoyé aux clients.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }

    /// Relit un message reçu du réseau.
    #[must_use]
    pub fn from_json(value: &serde_json::Value) -> Option<Self> {
        serde_json::from_value(value.clone()).ok()
    }
}
