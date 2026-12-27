//! Espèces de plantes. Les seuils de croissance sont des ordres de grandeur publiés
//! (coefficients et profondeurs de racines : FAO-56, tableaux 12 et 22 ; degrés-jours et
//! rendements : fiches agronomiques courantes).

use se_tree::{TREES as KINDS, TreeKind};

/// Façon de vivre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Growth {
    /// Pousse, donne et meurt dans l'année.
    Annual,
    /// Vit des années et perd ses feuilles en hiver.
    Deciduous,
    /// Vit des années, toujours vert.
    Evergreen,
}

/// Une espèce.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Species {
    /// Nom dans les fichiers et les outils.
    pub name: &'static str,
    /// Nom français.
    pub label: &'static str,
    /// Façon de vivre.
    pub growth: Growth,
    /// Modèle affiché ; vide pour un arbre, que `se_tree` fait pousser.
    pub model: &'static str,
    /// Hauteur du modèle (m).
    pub model_height: f32,
    /// Hauteur adulte (m).
    pub height: f32,
    /// Années pour devenir adulte (vivaces).
    pub mature_years: f32,
    /// Durée de vie, en vies d'adulte : elle meurt vers `mature_years` × ce nombre.
    pub lifespan: f32,
    /// Plants par m² qui couvrent tout le sol, et densité conseillée.
    pub density: f32,
    /// Surface de feuilles par m² de sol à pleine couverture.
    pub leaf_area: f32,
    /// Température sous laquelle rien ne pousse (°C).
    pub base: f32,
    /// Degrés-jours (depuis la levée ou le 1er janvier) : feuilles, fleurs, fruits mûrs.
    pub leaf_at: f32,
    /// Floraison.
    pub flower_at: f32,
    /// Fruits ou grains mûrs.
    pub ripe_at: f32,
    /// Température qui tue (°C).
    pub frost: f32,
    /// Profondeur des racines adultes (m).
    pub roots: f32,
    /// Besoin en eau par rapport à une pelouse (coefficient cultural).
    pub thirst: f32,
    /// Jours sans eau supportés avant de mourir.
    pub drought_days: f32,
    /// Part de lumière sous laquelle elle dépérit.
    pub shade: f32,
    /// Matière sèche par lumière captée (g/MJ).
    pub efficiency: f32,
    /// Part de la matière récoltée.
    pub harvest: f32,
    /// Ce qu'on récolte (vide : rien).
    pub product: &'static str,
    /// Couleur d'automne (RGB linéaire).
    pub autumn: [f32; 3],
    /// Part qui survit à un incendie.
    pub fire: f32,
}

/// Nom, taille, feuillage et couleur d'automne viennent de la liste commune des arbres
/// ([`se_tree::TREES`]) ; `plant` dit comment il vit.
const fn tree(rank: usize, height: f32, plant: Species) -> Species {
    let kind: &TreeKind = &KINDS[rank];
    Species {
        name: kind.name,
        label: kind.label,
        growth: if kind.evergreen {
            Growth::Evergreen
        } else {
            Growth::Deciduous
        },
        model: "",
        model_height: height,
        height,
        autumn: kind.autumn[0],
        ..plant
    }
}

const TREE: Species = Species {
    name: "",
    label: "",
    growth: Growth::Deciduous,
    model: "",
    model_height: 0.0,
    height: 0.0,
    mature_years: 60.0,
    lifespan: 5.0,
    density: 0.02,
    leaf_area: 5.0,
    base: 5.0,
    leaf_at: 110.0,
    flower_at: 160.0,
    ripe_at: 1500.0,
    frost: -32.0,
    roots: 1.6,
    thirst: 1.0,
    drought_days: 90.0,
    shade: 0.12,
    efficiency: 0.9,
    harvest: 0.03,
    product: "acorn",
    autumn: [0.42, 0.20, 0.04],
    fire: 0.35,
};

const CROP: Species = Species {
    name: "wheat",
    label: "blé",
    growth: Growth::Annual,
    model: "@ble",
    model_height: 0.9,
    height: 0.9,
    mature_years: 1.0,
    lifespan: 1.0,
    density: 9.0,
    leaf_area: 5.0,
    base: 0.0,
    leaf_at: 110.0,
    flower_at: 1050.0,
    ripe_at: 1850.0,
    frost: -9.0,
    roots: 1.2,
    thirst: 1.15,
    drought_days: 16.0,
    shade: 0.3,
    efficiency: 1.35,
    harvest: 0.45,
    product: "wheat",
    autumn: [0.72, 0.52, 0.16],
    fire: 0.0,
};

/// Toutes les espèces.
pub const SPECIES: [Species; 17] = [
    tree(0, 24.0, TREE),
    tree(
        1,
        28.0,
        Species {
            mature_years: 70.0,
            lifespan: 4.0,
            leaf_at: 150.0,
            flower_at: 190.0,
            drought_days: 60.0,
            shade: 0.04,
            product: "",
            fire: 0.1,
            ..TREE
        },
    ),
    tree(
        2,
        18.0,
        Species {
            mature_years: 25.0,
            lifespan: 3.2,
            density: 0.04,
            leaf_area: 3.5,
            leaf_at: 75.0,
            flower_at: 90.0,
            frost: -45.0,
            drought_days: 60.0,
            shade: 0.3,
            product: "",
            fire: 0.05,
            ..TREE
        },
    ),
    tree(
        3,
        22.0,
        Species {
            mature_years: 40.0,
            leaf_at: 100.0,
            shade: 0.08,
            product: "",
            ..TREE
        },
    ),
    tree(
        4,
        25.0,
        Species {
            mature_years: 45.0,
            lifespan: 4.5,
            density: 0.03,
            leaf_area: 4.0,
            leaf_at: 0.0,
            flower_at: 250.0,
            frost: -48.0,
            drought_days: 150.0,
            shade: 0.25,
            product: "",
            fire: 0.45,
            ..TREE
        },
    ),
    tree(
        5,
        30.0,
        Species {
            mature_years: 50.0,
            lifespan: 4.0,
            density: 0.035,
            leaf_area: 6.5,
            leaf_at: 0.0,
            flower_at: 250.0,
            frost: -50.0,
            drought_days: 55.0,
            shade: 0.08,
            product: "",
            fire: 0.05,
            ..TREE
        },
    ),
    tree(
        6,
        30.0,
        Species {
            mature_years: 60.0,
            lifespan: 4.0,
            density: 0.035,
            leaf_area: 6.5,
            leaf_at: 0.0,
            flower_at: 250.0,
            frost: -35.0,
            drought_days: 70.0,
            shade: 0.03,
            product: "",
            fire: 0.05,
            ..TREE
        },
    ),
    tree(
        7,
        4.5,
        Species {
            mature_years: 7.0,
            lifespan: 6.0,
            density: 0.06,
            leaf_area: 3.0,
            leaf_at: 130.0,
            flower_at: 200.0,
            ripe_at: 1650.0,
            roots: 1.2,
            drought_days: 45.0,
            shade: 0.3,
            harvest: 0.5,
            product: "apple",
            fire: 0.1,
            ..TREE
        },
    ),
    Species {
        name: "bush",
        label: "buisson",
        model: "@buisson",
        model_height: 1.4,
        height: 1.5,
        mature_years: 4.0,
        lifespan: 6.0,
        density: 0.4,
        leaf_area: 2.5,
        leaf_at: 70.0,
        flower_at: 220.0,
        ripe_at: 1300.0,
        roots: 0.7,
        drought_days: 60.0,
        shade: 0.06,
        harvest: 0.08,
        product: "berry",
        autumn: [0.55, 0.12, 0.04],
        fire: 0.4,
        ..TREE
    },
    CROP,
    Species {
        name: "corn",
        label: "maïs",
        model: "@mais",
        model_height: 2.2,
        height: 2.3,
        density: 6.0,
        base: 8.0,
        leaf_at: 60.0,
        flower_at: 700.0,
        ripe_at: 1250.0,
        frost: -1.0,
        roots: 1.3,
        thirst: 1.2,
        drought_days: 14.0,
        efficiency: 1.7,
        harvest: 0.5,
        product: "corn",
        ..CROP
    },
    Species {
        name: "sunflower",
        label: "tournesol",
        model: "@tournesol",
        model_height: 1.8,
        height: 1.8,
        density: 5.0,
        leaf_area: 3.5,
        base: 6.0,
        leaf_at: 80.0,
        flower_at: 850.0,
        ripe_at: 1500.0,
        frost: -2.0,
        roots: 1.6,
        drought_days: 24.0,
        efficiency: 1.2,
        harvest: 0.3,
        product: "sunflower_seed",
        autumn: [0.30, 0.20, 0.08],
        ..CROP
    },
    Species {
        name: "potato",
        label: "pomme de terre",
        model: "@legume",
        model_height: 0.5,
        height: 0.6,
        density: 4.0,
        leaf_area: 4.0,
        base: 4.0,
        leaf_at: 120.0,
        flower_at: 700.0,
        ripe_at: 1500.0,
        frost: -1.5,
        roots: 0.5,
        drought_days: 12.0,
        efficiency: 1.3,
        harvest: 0.75,
        product: "potato",
        autumn: [0.40, 0.33, 0.10],
        ..CROP
    },
    Species {
        name: "tomato",
        label: "tomate",
        model: "@legume",
        model_height: 0.5,
        height: 1.1,
        density: 2.5,
        leaf_area: 3.5,
        base: 9.0,
        leaf_at: 60.0,
        flower_at: 450.0,
        ripe_at: 1000.0,
        frost: 0.0,
        roots: 0.9,
        drought_days: 10.0,
        efficiency: 1.2,
        harvest: 0.6,
        product: "tomato",
        autumn: [0.35, 0.25, 0.08],
        ..CROP
    },
    Species {
        name: "poppy",
        label: "coquelicot",
        model: "@fleur",
        model_height: 0.45,
        height: 0.5,
        density: 6.0,
        leaf_area: 1.5,
        base: 3.0,
        leaf_at: 90.0,
        flower_at: 520.0,
        ripe_at: 1100.0,
        frost: -10.0,
        roots: 0.4,
        thirst: 0.8,
        drought_days: 20.0,
        shade: 0.25,
        efficiency: 0.7,
        harvest: 0.0,
        product: "",
        ..CROP
    },
    Species {
        name: "grass",
        label: "herbe haute",
        growth: Growth::Evergreen,
        model: "@herbe",
        model_height: 0.6,
        height: 0.6,
        mature_years: 0.4,
        lifespan: 12.0,
        density: 8.0,
        leaf_area: 2.5,
        base: 3.0,
        leaf_at: 40.0,
        flower_at: 450.0,
        ripe_at: 900.0,
        frost: -40.0,
        roots: 0.6,
        thirst: 0.95,
        drought_days: 50.0,
        shade: 0.15,
        efficiency: 0.9,
        harvest: 0.7,
        product: "hay",
        autumn: [0.50, 0.40, 0.16],
        fire: 0.7,
    },
    tree(
        8,
        14.0,
        Species {
            mature_years: 20.0,
            lifespan: 4.0,
            density: 0.03,
            leaf_area: 3.0,
            base: 14.0,
            leaf_at: 0.0,
            flower_at: 900.0,
            ripe_at: 3000.0,
            frost: -4.0,
            roots: 1.2,
            drought_days: 110.0,
            shade: 0.2,
            harvest: 0.2,
            product: "coconut",
            fire: 0.5,
            ..TREE
        },
    ),
];

/// Espèce nommée `name` ; l'erreur liste les noms.
///
/// # Errors
/// Nom inconnu.
pub fn species(name: &str) -> Result<&'static Species, String> {
    SPECIES.iter().find(|s| s.name == name).ok_or_else(|| {
        format!(
            "plante « {name} » inconnue ; plantes possibles : {}",
            SPECIES.map(|s| s.name).join(", ")
        )
    })
}
