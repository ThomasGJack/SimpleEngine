use thiserror::Error;

/// Erreurs de la voix, lisibles par une IA.
#[derive(Debug, Error)]
pub enum VoiceError {
    /// Message binaire trop court.
    #[error("{what} tronquée : {got} octets reçus, {expected} attendus au moins")]
    Truncated {
        /// Ce qui était lu.
        what: &'static str,
        /// Taille minimale.
        expected: usize,
        /// Taille reçue.
        got: usize,
    },
    /// Message binaire trop long.
    #[error("{what} trop longue : {got} octets reçus, {limit} au plus")]
    TooLong {
        /// Ce qui était lu.
        what: &'static str,
        /// Taille maximale.
        limit: usize,
        /// Taille reçue.
        got: usize,
    },
    /// Le codec refuse les données ou le réglage.
    #[error("codec de la voix : {0}")]
    Codec(String),
    /// Mode de transmission inconnu.
    #[error("mode de voix {0} inconnu ; modes : 0 proximité, 1 radio, 2 téléphone, 3 canal")]
    UnknownMode(u8),
    /// Configuration illisible.
    #[error("configuration voix invalide : {0}")]
    Config(String),
    /// Participant inconnu.
    #[error("participant {id} inconnu ; participants : {known}")]
    UnknownMember {
        /// Entité demandée.
        id: u32,
        /// Entités connues.
        known: String,
    },
}
