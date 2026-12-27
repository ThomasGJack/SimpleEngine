//! Ce qui circule entre un joueur, le relais et l'hôte.
//!
//! | Premier octet | Sens | Suite |
//! |---|---|---|
//! | 1 | joueur → relais : bonjour | version, clé jetable, témoin, remplissage |
//! | 2 | relais → joueur : témoin à répéter | début de la clé, témoin |
//! | 3 | relais → joueur : bienvenue | début de la clé, clé jetable, numéro et adresse scellés |
//! | 4 | service entre un joueur et le relais | numéro de liaison, message scellé |
//! | 5 | partie transportée par le relais | canal (2 octets), paquet entre joueurs |
//! | 7 | partie en direct | paquet entre joueurs |
//!
//! Un paquet entre joueurs ([`crate::peer`]) est scellé de bout en bout : le relais n'en voit que
//! la taille. Il commence par 1 (demande), 2 (réponse) ou 3 (partie ouverte).

use serde::{Deserialize, Serialize};

use crate::InviteCode;

/// Version du protocole d'invitation, à part de celle du jeu.
pub const INVITE_VERSION: u8 = 1;

pub(crate) const HELLO: u8 = 1;
pub(crate) const COOKIE: u8 = 2;
pub(crate) const WELCOME: u8 = 3;
pub(crate) const SERVICE: u8 = 4;
pub(crate) const RELAYED: u8 = 5;
pub(crate) const DIRECT: u8 = 7;

/// Taille d'un bonjour. La réponse n'est jamais plus grosse : le relais ne peut pas servir à
/// noyer quelqu'un d'autre sous des réponses.
pub(crate) const HELLO_BYTES: usize = 200;
pub(crate) const COOKIE_BYTES: usize = 16;

/// Canal du relais vers l'hôte, vu d'un invité.
pub const HOST_CHANNEL: u16 = 0;

/// Ce qu'un code ouvre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    /// Une partie.
    Game,
    /// Un projet ouvert dans l'éditeur.
    Editor,
}

impl RoomKind {
    /// Pour une phrase : « Ce code ouvre … ».
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Game => "une partie",
            Self::Editor => "un projet dans l'éditeur",
        }
    }
}

/// Droit de reprendre une partie, donné par le relais ou par l'hôte à son successeur.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ticket(pub String);

impl Ticket {
    /// Nouveau droit au hasard.
    #[must_use]
    pub fn random() -> Self {
        use std::fmt::Write;
        let mut text = String::new();
        for byte in crate::crypto::random_bytes::<20>() {
            let _ = write!(text, "{byte:02x}");
        }
        Self(text)
    }

    /// Comparaison en temps constant.
    #[must_use]
    pub fn matches(&self, other: &Self) -> bool {
        use subtle::ConstantTimeEq;
        self.0.as_bytes().ct_eq(other.0.as_bytes()).into()
    }
}

impl std::fmt::Debug for Ticket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ticket(……)")
    }
}

/// D'un joueur au relais.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum ToRelay {
    /// L'hôte ouvre une partie, ou en reprend une avec `ticket`.
    Open {
        /// Ce que le code ouvrira.
        kind: RoomKind,
        /// Jeu (ou éditeur) : un code d'un autre jeu est refusé avec une phrase claire.
        app: String,
        /// Clé fixe de l'hôte (hexadécimal).
        key: String,
        /// Invités au plus.
        places: u16,
        /// Droit de reprise.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ticket: Option<Ticket>,
        /// Code à garder si le relais a redémarré, ou pour une partie sans internet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<InviteCode>,
    },
    /// Remplace le code : l'ancien ne marche plus, les invités restent.
    Renew {
        /// Code voulu, pour le relais d'une partie sans internet seulement.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<InviteCode>,
    },
    /// Retire le code : plus personne n'entre.
    Revoke,
    /// Successeurs possibles, le meilleur d'abord : ils ont une copie de la partie.
    Heirs {
        /// Canaux des invités.
        channels: Vec<u16>,
    },
    /// L'hôte s'en va : un successeur peut reprendre.
    Leaving,
    /// L'hôte a accepté l'invité de ce canal.
    Seated {
        /// Canal de l'invité.
        channel: u16,
    },
    /// L'hôte renvoie l'invité de ce canal.
    Dismiss {
        /// Canal de l'invité.
        channel: u16,
    },
    /// L'hôte ferme la partie.
    Close,
    /// Un invité demande à entrer.
    Join {
        /// Code tapé.
        code: InviteCode,
        /// Ce qu'il veut ouvrir.
        kind: RoomKind,
        /// Son jeu.
        app: String,
    },
    /// Un invité déjà entré revient par une autre connexion.
    Return {
        /// Place reçue en entrant.
        seat: Ticket,
    },
    /// L'invité s'en va.
    Leave,
}

/// Du relais à un joueur.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "t", rename_all = "snake_case")]
pub enum FromRelay {
    /// Partie ouverte.
    Opened {
        /// Code à donner.
        code: InviteCode,
        /// Durée de vie du code (s).
        seconds: u32,
        /// Droit de reprendre la partie après une coupure.
        ticket: Ticket,
        /// Nombre de fois où la partie a changé d'hôte.
        epoch: u32,
    },
    /// Partie introuvable, ou reprise par un autre.
    NotYours,
    /// Trop de parties ouvertes depuis ce réseau.
    TooManyRooms,
    /// Un invité arrive sur ce canal.
    Knock {
        /// Canal de l'invité.
        channel: u16,
        /// Des codes sont essayés au hasard : l'accord de l'hôte est nécessaire.
        ask: bool,
    },
    /// L'invité de ce canal est parti.
    Gone {
        /// Canal.
        channel: u16,
    },
    /// La partie existe : voici la clé de l'hôte.
    Found {
        /// Clé fixe de l'hôte (hexadécimal).
        key: String,
        /// Place de l'invité, à présenter s'il change de connexion.
        seat: Ticket,
        /// Voir [`FromRelay::Opened`].
        epoch: u32,
    },
    /// Code inconnu ou expiré.
    Unknown,
    /// Trop d'essais.
    Wait {
        /// Attente (s).
        seconds: u32,
    },
    /// Plus de place.
    Full,
    /// Le code ouvre autre chose.
    Other {
        /// Ce que le code ouvre.
        kind: RoomKind,
        /// Jeu du code.
        app: String,
    },
    /// Plus d'hôte pour l'instant : la partie est en pause.
    Paused,
    /// À ce joueur de reprendre la partie, avec ce droit.
    TakeOver {
        /// À présenter dans [`ToRelay::Open`].
        ticket: Ticket,
    },
    /// Un nouvel hôte a repris la partie.
    Host {
        /// Sa clé fixe (hexadécimal).
        key: String,
        /// Voir [`FromRelay::Opened`].
        epoch: u32,
    },
    /// Partie terminée, ou invité renvoyé.
    Closed,
}

/// Lit une clé écrite en hexadécimal.
#[must_use]
pub fn key_from_hex(text: &str) -> Option<[u8; 32]> {
    let text = text.as_bytes();
    if text.len() != 64 {
        return None;
    }
    let mut key = [0; 32];
    for (byte, pair) in key.iter_mut().zip(text.as_chunks::<2>().0) {
        let digit = |c: u8| char::from(c).to_digit(16);
        *byte = (digit(pair[0])? * 16 + digit(pair[1])?) as u8;
    }
    Some(key)
}

/// Écrit une clé en hexadécimal.
#[must_use]
pub fn key_to_hex(key: &[u8; 32]) -> String {
    key.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn json<T: Serialize>(message: &T) -> Vec<u8> {
    serde_json::to_vec(message).unwrap_or_default()
}

/// Quatre octets à `at`, petit-boutistes.
pub(crate) fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    let b = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_written_and_read_back() {
        let key = std::array::from_fn(|i| (i * 9) as u8);
        assert_eq!(key_from_hex(&key_to_hex(&key)), Some(key));
        for bad in ["", "zz", &"g".repeat(64), &"é".repeat(32)] {
            assert_eq!(key_from_hex(bad), None);
        }
    }
}
