//! Erreurs de `se_tilemap`, lisibles par un humain comme par une IA : chaque message dit
//! ce qui ne va pas, ce qui existe et, si possible, comment corriger.

/// Erreur de `se_tilemap`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TilemapError {
    /// Un tableau de la carte n'a pas la taille `width × height`.
    #[error(
        "champ « {field} » de la tilemap : {len} valeurs, attendu {expected} \
         (width {width} × height {height}){hint}"
    )]
    SizeMismatch {
        /// Champ fautif (`tiles`, `terrain`).
        field: &'static str,
        /// Nombre de valeurs présentes.
        len: usize,
        /// Nombre attendu.
        expected: usize,
        /// Largeur de la carte.
        width: u32,
        /// Hauteur de la carte.
        height: u32,
        /// Précision (ex. « ; laisse `terrain` vide pour désactiver l'auto-tiling »).
        hint: &'static str,
    },

    /// Cellule hors de la carte.
    #[error(
        "cellule ({x}, {y}) hors de la carte : colonnes 0 à {max_x}, lignes 0 à {max_y} \
         (carte de {width} × {height})"
    )]
    CellOutOfBounds {
        /// Colonne demandée.
        x: u32,
        /// Ligne demandée.
        y: u32,
        /// Largeur de la carte.
        width: u32,
        /// Hauteur de la carte.
        height: u32,
        /// Dernière colonne valide (0 si la carte est vide).
        max_x: u32,
        /// Dernière ligne valide (0 si la carte est vide).
        max_y: u32,
    },

    /// Disposition d'auto-tiling inconnue.
    #[error(
        "disposition d'auto-tiling « {0} » inconnue ; valeurs valides : « simple16 », « blob47 »"
    )]
    UnknownLayout(String),

    /// Terrain peint sans règle d'auto-tiling.
    #[error(
        "terrain {terrain} peint en ({x}, {y}) mais aucune règle d'auto-tiling pour lui ; \
         terrains avec règle : {existing}. Ajoute une entrée à `autotile` \
         (ex. {{\"terrain\": {terrain}, \"layout\": \"simple16\", \"first_tile\": 0}})"
    )]
    MissingRule {
        /// Terrain sans règle.
        terrain: u8,
        /// Colonne de la première cellule concernée.
        x: u32,
        /// Ligne de la première cellule concernée.
        y: u32,
        /// Terrains qui ont une règle, ex. « 1, 2 » ou « aucun ».
        existing: String,
    },

    /// Tuile qui n'existe pas dans le tileset.
    #[error(
        "tuile {tile} en ({x}, {y}) hors du tileset : il contient {count} tuiles \
         ({columns} colonnes × {rows} lignes, indices 0 à {last})"
    )]
    TileOutOfTileset {
        /// Colonne.
        x: u32,
        /// Ligne.
        y: u32,
        /// Indice de tuile (sans retournements, en partant de 0).
        tile: u32,
        /// Nombre de tuiles du tileset.
        count: u32,
        /// Colonnes du tileset.
        columns: u32,
        /// Lignes du tileset.
        rows: u32,
        /// Dernier indice valide.
        last: u32,
    },

    /// Réglage de carte invalide (taille de cellule, colonnes du tileset…).
    #[error("tilemap invalide : {0}")]
    InvalidMap(String),

    /// Lecture de fichier impossible.
    #[error("lecture de « {path} » impossible : {reason}")]
    Io {
        /// Chemin.
        path: String,
        /// Cause.
        reason: String,
    },

    /// XML mal formé.
    #[error("XML invalide dans « {file} », ligne {line} : {reason}")]
    Xml {
        /// Fichier (ou description de la source).
        file: String,
        /// Ligne (à partir de 1).
        line: usize,
        /// Ce qui ne va pas.
        reason: String,
    },

    /// Fichier Tiled (`.tmx` / `.tsx`) bien formé mais non pris en charge ou incohérent.
    #[error("import Tiled « {file} » : {reason}")]
    Tmx {
        /// Fichier.
        file: String,
        /// Ce qui ne va pas, et comment le corriger.
        reason: String,
    },
}

/// Liste lisible : « 1, 2, 7 » ou « aucun ».
pub(crate) fn format_list<T: std::fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    let parts: Vec<String> = items.into_iter().map(|i| i.to_string()).collect();
    if parts.is_empty() {
        "aucun".to_owned()
    } else {
        parts.join(", ")
    }
}
