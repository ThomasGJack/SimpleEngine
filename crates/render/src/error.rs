//! Erreurs du crate de rendu, rédigées pour être lisibles par un humain comme par une IA.

use std::path::PathBuf;

/// Toutes les erreurs que peut renvoyer `se_render`.
#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    /// Aucun adaptateur GPU compatible (pilote absent, GPU trop ancien…).
    #[error(
        "aucun adaptateur GPU compatible trouvé ({0}). Vérifier les pilotes graphiques \
         (Vulkan, DirectX 12 ou Metal) ; la variable WGPU_BACKEND permet de forcer un backend"
    )]
    NoAdapter(String),

    /// DirectX 12 sans DXC : l'image resterait noire.
    #[error(
        "il manque le fichier « dxcompiler.dll » à côté du programme, nécessaire avec DirectX 12. \
         Réparer l'installation ou remettre tous les fichiers du jeu ; un pilote graphique à jour, \
         avec Vulkan, s'en passe"
    )]
    NoShaderCompiler,

    /// L'adaptateur a refusé de créer un périphérique logique.
    #[error("impossible de créer le périphérique GPU : {0}")]
    RequestDevice(String),

    /// La surface de la fenêtre n'a pas pu être créée.
    #[error("impossible de créer la surface de rendu de la fenêtre : {0}")]
    CreateSurface(String),

    /// La surface ne supporte aucun format de couleur utilisable.
    #[error("la surface de la fenêtre n'est pas compatible avec l'adaptateur GPU choisi")]
    UnsupportedSurface,

    /// Lecture d'un fichier image impossible.
    #[error("impossible de lire l'image « {path} » : {source}")]
    ReadImage {
        /// Chemin demandé.
        path: PathBuf,
        /// Erreur d'entrée/sortie d'origine.
        source: std::io::Error,
    },

    /// Contenu PNG invalide.
    #[error("image PNG invalide ({origin}) : {message}")]
    DecodeImage {
        /// Fichier ou origine des octets.
        origin: String,
        /// Message du décodeur.
        message: String,
    },

    /// Ray tracing matériel demandé sur un GPU qui ne l'a pas (phase 24).
    #[error(
        "ray tracing indisponible : {0}. Le rendu classique (carte d'ombre, capture normale) reste utilisable"
    )]
    RayTracingUnavailable(String),

    /// Image de référence ou comparaison impossible (phase 149).
    #[error("image de référence : {0}")]
    Reference(String),

    /// Shader de matériau WGSL invalide (phase 23).
    #[error("shader de matériau « {name} » invalide : {message}")]
    Shader {
        /// Nom (chemin) du shader.
        name: String,
        /// Erreur avec ligne et colonne dans le fichier.
        message: String,
    },

    /// Encodage PNG impossible (capture d'écran).
    #[error("encodage PNG impossible : {0}")]
    EncodeImage(String),

    /// Image vide ou trop grande pour le GPU.
    #[error(
        "taille d'image {width}×{height} non supportée : chaque côté doit être entre 1 et {max} pixels"
    )]
    InvalidImageSize {
        /// Largeur demandée.
        width: u32,
        /// Hauteur demandée.
        height: u32,
        /// Taille maximale supportée par le GPU.
        max: u32,
    },

    /// Les octets fournis ne correspondent pas à la taille annoncée.
    #[error(
        "données RGBA de {actual} octets pour une image {width}×{height} (attendu : {expected})"
    )]
    InvalidImageData {
        /// Largeur annoncée.
        width: u32,
        /// Hauteur annoncée.
        height: u32,
        /// Taille attendue (largeur × hauteur × 4).
        expected: usize,
        /// Taille reçue.
        actual: usize,
    },

    /// Un sprite référence une texture qui n'a pas été chargée.
    #[error("texture {requested} introuvable ; textures chargées : {existing}")]
    UnknownTexture {
        /// Identifiant demandé.
        requested: u32,
        /// Identifiants existants, déjà formatés (ex. « 0, 1, 2 » ou « aucune »).
        existing: String,
    },

    /// Valeur de filtrage inconnue (ex. dans un `.seproj`).
    #[error("filtrage « {0} » inconnu ; valeurs possibles : \"nearest\", \"linear\"")]
    UnknownFilter(String),

    /// Échec de la relecture d'une image rendue hors écran.
    #[error("relecture de l'image rendue impossible : {0}")]
    Readback(String),

    /// Fichier `.glb` illisible ou invalide.
    #[error("modèle 3D « {origin} » invalide : {message}")]
    Model {
        /// Fichier ou origine des octets.
        origin: String,
        /// Ce qui ne va pas, et quoi faire.
        message: String,
    },

    /// Une instance 3D référence un modèle qui n'a pas été chargé.
    #[error("modèle 3D {requested} introuvable ; modèles chargés : {existing}")]
    UnknownModel {
        /// Identifiant demandé.
        requested: u32,
        /// Identifiants existants, déjà formatés.
        existing: String,
    },

    /// LUT d'étalonnage aux mauvaises dimensions.
    #[error(
        "LUT invalide : {width}×{height} px ; attendu une bande de N tuiles N×N (largeur = hauteur², ex. 256×16 ou 1024×32)"
    )]
    InvalidLut {
        /// Largeur reçue.
        width: u32,
        /// Hauteur reçue.
        height: u32,
    },

    /// Un champ d'occurrences massif (phase 21) n'existe pas.
    #[error("champ d'occurrences {requested} introuvable ; champs chargés : {existing}")]
    UnknownField {
        /// Identifiant demandé.
        requested: u32,
        /// Identifiants existants, déjà formatés.
        existing: String,
    },

    /// La surface de la fenêtre est perdue et n'a pas pu être recréée.
    #[error("surface de la fenêtre perdue : {0}")]
    SurfaceLost(String),
}

/// Formate une liste d'identifiants pour les messages d'erreur (« aucune » si vide).
pub(crate) fn format_ids(ids: impl Iterator<Item = u32>) -> String {
    let list: Vec<String> = ids.map(|id| id.to_string()).collect();
    if list.is_empty() {
        "aucune".to_owned()
    } else {
        list.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_texture_lists_existing_ids() {
        let err = RenderError::UnknownTexture {
            requested: 42,
            existing: format_ids([1, 2, 7].into_iter()),
        };
        assert_eq!(
            err.to_string(),
            "texture 42 introuvable ; textures chargées : 1, 2, 7"
        );
    }

    #[test]
    fn empty_id_list_says_none() {
        assert_eq!(format_ids(std::iter::empty()), "aucune");
    }
}
