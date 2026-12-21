//! Catalogue : coûts des pièces, meubles (empreinte au sol), espèces de plantes et
//! d'arbres. Données en dur pour l'instant (un `.seres` de jeu pourra les surcharger).

use crate::components::PieceKind;

/// Matériau « bois ».
pub const WOOD: &str = "bois";
/// Matériau « pierre ».
pub const STONE: &str = "pierre";

/// Coût d'une pièce : `(matériau, quantité)`.
#[must_use]
pub const fn piece_cost(kind: PieceKind) -> &'static [(&'static str, u32)] {
    match kind {
        PieceKind::Foundation => &[(STONE, 4)],
        PieceKind::Floor | PieceKind::Roof => &[(WOOD, 3)],
        PieceKind::Wall | PieceKind::Stairs => &[(WOOD, 4)],
        PieceKind::Door => &[(WOOD, 5)],
        PieceKind::Window => &[(WOOD, 3), (STONE, 1)],
    }
}

/// Type de meuble.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FurnitureSpec {
    /// Identifiant (`bed`…).
    pub id: &'static str,
    /// Nom français.
    pub label: &'static str,
    /// Largeur (X, sans rotation) en m.
    pub width: f32,
    /// Profondeur (Z, sans rotation) en m.
    pub depth: f32,
    /// Hauteur (m), pour l'affichage.
    pub height: f32,
    /// Coût en bois.
    pub wood: u32,
    /// Couleur RGBA de l'affichage.
    pub color: [f32; 4],
}

/// Meubles connus.
pub const FURNITURE: [FurnitureSpec; 7] = [
    FurnitureSpec {
        id: "bed",
        label: "lit",
        width: 2.0,
        depth: 1.0,
        height: 0.6,
        wood: 6,
        color: [0.85, 0.85, 0.95, 1.0],
    },
    FurnitureSpec {
        id: "table",
        label: "table",
        width: 1.5,
        depth: 1.0,
        height: 0.8,
        wood: 4,
        color: [0.55, 0.35, 0.2, 1.0],
    },
    FurnitureSpec {
        id: "chair",
        label: "chaise",
        width: 0.5,
        depth: 0.5,
        height: 0.9,
        wood: 2,
        color: [0.6, 0.4, 0.25, 1.0],
    },
    FurnitureSpec {
        id: "chest",
        label: "coffre",
        width: 1.0,
        depth: 0.5,
        height: 0.6,
        wood: 4,
        color: [0.45, 0.3, 0.15, 1.0],
    },
    FurnitureSpec {
        id: "lamp",
        label: "lampe",
        width: 0.5,
        depth: 0.5,
        height: 1.5,
        wood: 1,
        color: [1.0, 0.9, 0.5, 1.0],
    },
    FurnitureSpec {
        id: "shelf",
        label: "étagère",
        width: 1.5,
        depth: 0.5,
        height: 1.8,
        wood: 3,
        color: [0.5, 0.33, 0.2, 1.0],
    },
    FurnitureSpec {
        id: "sofa",
        label: "canapé",
        width: 2.0,
        depth: 1.0,
        height: 0.8,
        wood: 6,
        color: [0.3, 0.45, 0.7, 1.0],
    },
];

/// Meuble `id`.
#[must_use]
pub fn furniture(id: &str) -> Option<&'static FurnitureSpec> {
    FURNITURE.iter().find(|f| f.id == id)
}

/// Liste des meubles connus (« bed, table, … »).
#[must_use]
pub fn furniture_ids() -> String {
    FURNITURE
        .iter()
        .map(|f| f.id)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Espèce de plante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlantSpec {
    /// Identifiant.
    pub id: &'static str,
    /// Ticks de graine à pousse.
    pub sprout_ticks: u64,
    /// Ticks de graine à maturité.
    pub mature_ticks: u64,
    /// Récolte (matériau, quantité).
    pub harvest: (&'static str, u32),
}

/// Plantes connues (20 ticks = 1 s au rythme du serveur).
pub const PLANTS: [PlantSpec; 3] = [
    PlantSpec {
        id: "radis",
        sprout_ticks: 100,
        mature_ticks: 240,
        harvest: ("radis", 3),
    },
    PlantSpec {
        id: "carotte",
        sprout_ticks: 600,
        mature_ticks: 2400,
        harvest: ("carotte", 4),
    },
    PlantSpec {
        id: "ble",
        sprout_ticks: 1200,
        mature_ticks: 6000,
        harvest: ("ble", 6),
    },
];

/// Plante `id`.
#[must_use]
pub fn plant(id: &str) -> Option<&'static PlantSpec> {
    PLANTS.iter().find(|p| p.id == id)
}

/// Liste des plantes connues.
#[must_use]
pub fn plant_ids() -> String {
    PLANTS.iter().map(|p| p.id).collect::<Vec<_>>().join(", ")
}

/// Espèce d'arbre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TreeSpec {
    /// Identifiant.
    pub id: &'static str,
    /// Points de vie.
    pub hp: u32,
    /// Bois obtenu en l'abattant.
    pub wood: u32,
    /// Ticks pour qu'une souche redevienne un arbre.
    pub regrow_ticks: u64,
}

/// Arbres connus.
pub const TREES: [TreeSpec; 3] = [
    TreeSpec {
        id: "chene",
        hp: 100,
        wood: 12,
        regrow_ticks: 12_000,
    },
    TreeSpec {
        id: "pin",
        hp: 75,
        wood: 8,
        regrow_ticks: 6_000,
    },
    TreeSpec {
        id: "bouleau",
        hp: 50,
        wood: 5,
        regrow_ticks: 3_000,
    },
];

/// Arbre `id`.
#[must_use]
pub fn tree(id: &str) -> Option<&'static TreeSpec> {
    TREES.iter().find(|t| t.id == id)
}

/// Liste des arbres connus.
#[must_use]
pub fn tree_ids() -> String {
    TREES.iter().map(|t| t.id).collect::<Vec<_>>().join(", ")
}
