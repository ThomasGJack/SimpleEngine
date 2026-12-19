//! Erreurs du pixel art, lisibles par un humain comme par une IA.

/// Erreur de `se_pixel`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PixelError {
    /// Couleur mal écrite.
    #[error("couleur « {0} » invalide : attendu « #rrggbb », « #rrggbbaa » ou « transparent »")]
    BadColor(String),

    /// Indice de frame hors limites.
    #[error("frame {index} introuvable ; frames existantes : 0 à {last} ({count} au total)")]
    FrameNotFound {
        /// Indice demandé.
        index: usize,
        /// Dernier indice valide.
        last: usize,
        /// Nombre de frames.
        count: usize,
    },

    /// Indice de calque hors limites.
    #[error("calque {index} introuvable ; calques : {existing}")]
    LayerNotFound {
        /// Indice demandé.
        index: usize,
        /// Calques existants, ex. « 0 (fond), 1 (contour) ».
        existing: String,
    },

    /// Taille d'image refusée.
    #[error("taille {width}×{height} invalide : de 1×1 à {max}×{max} pixels")]
    BadSize {
        /// Largeur demandée.
        width: u32,
        /// Hauteur demandée.
        height: u32,
        /// Côté maximal.
        max: u32,
    },

    /// Fichier de données invalide (JSON, version, contenu incohérent).
    #[error("fichier « {file} » invalide : {reason}")]
    BadFile {
        /// Nom du fichier (ou description de la source).
        file: String,
        /// Ce qui ne va pas.
        reason: String,
    },

    /// Argument d'une opération de dessin invalide.
    #[error("{0}")]
    BadArgument(String),

    /// Encodage ou décodage d'image impossible.
    #[error("image : {0}")]
    Image(String),
}
