//! Erreurs de persistance, lisibles par un humain comme par une IA.

/// Erreur d'accès au stockage des joueurs.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PersistError {
    /// Connexion à PostgreSQL impossible.
    #[error(
        "connexion PostgreSQL impossible à {url} : {reason} ; vérifie que le service tourne \
         (scripts/dev-postgres.sh en local) et que SE_DATABASE_URL est correcte"
    )]
    Connect {
        /// URL sans mot de passe.
        url: String,
        /// Message du pilote.
        reason: String,
    },

    /// Création ou vérification du schéma impossible.
    #[error("schéma PostgreSQL : {0}")]
    Schema(String),

    /// La base a été créée par une version plus récente du moteur.
    #[error(
        "la base est au schéma v{found}, ce moteur ne connaît que jusqu'à v{supported} ; \
         mets le serveur à jour ou utilise une autre base"
    )]
    SchemaTooNew {
        /// Version trouvée dans `se_schema_version`.
        found: i32,
        /// Version maximale gérée.
        supported: i32,
    },

    /// Requête refusée par la base.
    #[error("requête PostgreSQL « {query} » échouée : {reason}")]
    Query {
        /// Nom court de la requête (ex. « charger le joueur »).
        query: String,
        /// Message du pilote.
        reason: String,
    },

    /// Enregistrement invalide (champ vide, JSON illisible…).
    #[error("enregistrement du joueur « {token} » invalide : {reason}")]
    InvalidRecord {
        /// Jeton concerné.
        token: String,
        /// Ce qui ne va pas.
        reason: String,
    },

    /// Objet du monde invalide (phase 29).
    #[error("objet du monde {uid} invalide : {reason}")]
    InvalidWorldObject {
        /// Identifiant de l'objet.
        uid: u64,
        /// Ce qui ne va pas.
        reason: String,
    },

    /// Journal local des joueurs inutilisable (phase 142).
    #[error(
        "journal des joueurs « {path} » : {reason} ; vérifie les droits et la place sur le \
         disque (dossier choisi avec --save-dir)"
    )]
    Journal {
        /// Fichier.
        path: String,
        /// Ce qui ne va pas.
        reason: String,
    },

    /// Runtime `tokio` du fil de persistance impossible à créer.
    #[error("runtime tokio de la persistance impossible à créer : {0}")]
    Runtime(String),

    /// Le fil de sauvegarde s'est arrêté (panique ou arrêt déjà demandé).
    #[error("le fil de sauvegarde par lots est arrêté ; {0}")]
    SaverStopped(String),
}
