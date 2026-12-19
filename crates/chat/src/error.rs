use thiserror::Error;

/// Erreurs du chat, lisibles par une IA (et affichées au joueur).
#[derive(Debug, Error, Clone, PartialEq)]
pub enum ChatError {
    /// Message vide.
    #[error("message vide : tape du texte après la commande")]
    Empty,
    /// Message trop long.
    #[error("message trop long : {len} caractères, {max} au plus")]
    TooLong {
        /// Longueur reçue.
        len: usize,
        /// Maximum.
        max: usize,
    },
    /// Débit dépassé.
    #[error(
        "trop de messages : attends {wait_secs:.1} s ({burst} messages d'affilée, puis {per_second} par seconde)"
    )]
    RateLimited {
        /// Attente avant le prochain message.
        wait_secs: f32,
        /// Rafale autorisée.
        burst: u32,
        /// Débit soutenu.
        per_second: f32,
    },
    /// Commande inconnue.
    #[error("commande « {command} » inconnue ; commandes : {known}")]
    UnknownCommand {
        /// Commande tapée.
        command: String,
        /// Commandes disponibles.
        known: String,
    },
    /// Argument manquant.
    #[error("argument manquant pour {command} ; usage : {usage}")]
    MissingArgument {
        /// Commande.
        command: &'static str,
        /// Exemple d'usage.
        usage: &'static str,
    },
    /// Destinataire introuvable.
    #[error("joueur « {name} » introuvable ; joueurs : {known}")]
    UnknownRecipient {
        /// Nom tapé.
        name: String,
        /// Quelques noms existants.
        known: String,
    },
    /// Expéditeur inconnu du chat.
    #[error("entité {id} inconnue du chat ; participants : {known}")]
    UnknownSender {
        /// Entité.
        id: u32,
        /// Participants.
        known: String,
    },
    /// Pas de guilde.
    #[error("tu n'es dans aucune guilde : le canal de guilde est indisponible")]
    NoGuild,
    /// Tâche de traduction inconnue.
    #[error("traduction n° {id} introuvable ; en attente : {pending}")]
    UnknownJob {
        /// Tâche demandée.
        id: u64,
        /// Tâches en attente.
        pending: String,
    },
    /// Fichier de filtre ou de configuration invalide.
    #[error("{0}")]
    File(String),
}
