//! Patine : le créateur de matières de SimpleEngine (phase 172).
//!
//! Une matière est un graphe de nœuds : un motif de briques, un bruit, un dégradé de couleurs…
//! reliés jusqu'aux cartes d'un matériau (couleur, relief, rugosité, métal, occlusion, lumière,
//! hauteur). Le graphe a la même forme que ceux de Material Maker (licence MIT) : un fichier
//! `.ptex` s'ouvre tel quel, et les nœuds de sa bibliothèque sont repris.
//!
//! Le calcul se fait sur la carte graphique ([`gpu`]) ; le résultat est aussi écrit en PNG, pour
//! que les téléphones, le navigateur et le serveur n'aient rien à calculer.

pub mod document;
pub mod files;
pub mod generate;
pub mod gpu;
pub mod graph;
pub mod library;
pub mod model;
pub mod preview;
pub mod program;
pub mod recipes;
pub mod shader;
pub mod text;
pub mod values;

/// Licence des nœuds de Material Maker, à joindre à tout programme qui les contient.
pub const MATERIAL_MAKER_LICENSE: &str = include_str!("../data/LICENSE-material-maker.md");
/// Licences des autres auteurs dont ces nœuds reprennent du code.
pub const OTHER_LICENSES: &str = include_str!("../data/AUTRES-LICENCES.md");

/// Erreurs de lecture ou de calcul d'une matière.
#[derive(Debug, thiserror::Error)]
pub enum PatineError {
    /// Le fichier n'est pas un graphe de nœuds.
    #[error("ce n'est pas un graphe de matière : il manque la liste « nodes »")]
    NotAGraph,
    /// Trop de nœuds ou de sous-graphes emboîtés.
    #[error("graphe trop gros (20 000 nœuds et 40 niveaux au plus)")]
    TooBig,
    /// Nœud absent de la bibliothèque.
    #[error("{0}")]
    UnknownNode(String),
    /// Pas de nœud de sortie.
    #[error("le graphe n'a pas de nœud « material » : l'ajouter et relier ses entrées")]
    NoMaterial,
    /// Sortie de sous-graphe reliée à rien.
    #[error("cette sortie n'est reliée à aucun nœud")]
    NothingThere,
    /// Images qui dépendent d'elles-mêmes.
    #[error("les liens autour de « {0} » forment une boucle ; passer par un nœud iterate_buffer")]
    Cycle(String),
    /// Shader refusé.
    #[error("shader refusé : {0}")]
    Shader(String),
    /// Erreur de la carte graphique.
    #[error("carte graphique : {0}")]
    Gpu(String),
    /// Lecture ou écriture d'un fichier.
    #[error("{0}")]
    File(String),
}
