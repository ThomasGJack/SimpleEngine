//! Matières à partir d'une phrase : « un mur de briques mouillé », « vieux parquet foncé »,
//! « mossy cobblestone ». Le résultat est un graphe ordinaire, à retoucher ensuite.

use serde_json::{Map, Value, json};

use crate::PatineError;
use crate::document::{Control, Document, Target};
use crate::values::{Color, color, color_value};

/// Motif de départ.
#[derive(Debug, Clone, Copy)]
enum Pattern {
    /// Un nœud ; sorties du motif, des zones ou de la variation, du grain.
    Node {
        kind: &'static str,
        params: &'static [(&'static str, f64)],
        pattern: usize,
        zones: Zones,
        grain: Option<usize>,
    },
    /// Surface sans éléments.
    Plain,
}

/// D'où vient la valeur au hasard de chaque élément.
#[derive(Debug, Clone, Copy)]
enum Zones {
    /// Sortie « zones » : une valeur au hasard par zone.
    Fill(usize),
    /// Sortie déjà en gris.
    Grey(usize),
}

/// Grain de la surface.
#[derive(Debug, Clone, Copy)]
enum Grain {
    /// Bruit : numéro du bruit de `fbm4`, taille en x et y, détails, persistance.
    Noise(u8, f64, f64, f64, f64),
    /// Veines : taille en x et y, détails, persistance, plis.
    Veins(f64, f64, f64, f64, f64),
    /// Rayures : longueur, largeur, couches, angle, désordre.
    Scratches(f64, f64, f64, f64, f64),
}

/// Une famille de matières.
struct Recipe {
    name: &'static str,
    label: &'static str,
    /// Mots qui la désignent, sans accent.
    words: &'static [&'static str],
    pattern: Pattern,
    grain: Grain,
    /// Sombre, moyenne, claire, joint.
    colors: [&'static str; 4],
    /// Réglages du nœud Surface.
    surface: &'static [(&'static str, f64)],
    /// Force du relief dans la normal map.
    relief: f64,
    meters: f32,
    /// Vrai creux, en mètres (0 : trop fin pour se voir).
    depth: f32,
}

const RECIPES: &[Recipe] = &[
    Recipe {
        name: "bricks",
        label: "Briques",
        words: &[
            "brique",
            "briques",
            "brick",
            "bricks",
            "mur de briques",
            "mur",
            "wall",
        ],
        pattern: Pattern::Node {
            kind: "bricks3",
            params: &[
                ("pattern", 0.0),
                ("rows", 14.0),
                ("columns", 4.0),
                ("mortar", 0.09),
                ("bevel", 0.12),
                ("round", 0.08),
            ],
            pattern: 0,
            zones: Zones::Fill(1),
            grain: None,
        },
        grain: Grain::Noise(1, 14.0, 14.0, 7.0, 0.65),
        colors: ["#5f2a20", "#8c4331", "#b5715a", "#9a9489"],
        surface: &[
            ("variety", 0.8),
            ("speckle", 0.9),
            ("bumps", 0.35),
            ("tilt", 0.2),
            ("roughness", 0.82),
        ],
        relief: 1.0,
        meters: 1.05,
        depth: 0.012,
    },
    Recipe {
        name: "stone_wall",
        label: "Mur de pierres",
        words: &[
            "pierre", "pierres", "stone", "stones", "muraille", "rempart", "chateau", "castle",
            "moellon",
        ],
        pattern: Pattern::Node {
            kind: "bricks_uneven4",
            params: &[
                ("x", 9.0),
                ("y", 6.0),
                ("randomness", 0.6),
                ("mortar", 0.1),
                ("bevel", 0.45),
                ("round", 0.35),
            ],
            pattern: 0,
            zones: Zones::Fill(1),
            grain: None,
        },
        grain: Grain::Noise(1, 8.0, 8.0, 8.0, 0.62),
        colors: ["#5c5a55", "#86827a", "#aea99e", "#5d574d"],
        surface: &[
            ("round", 1.0),
            ("variety", 0.6),
            ("speckle", 0.9),
            ("relief", 0.85),
            ("bumps", 0.5),
            ("tilt", 0.35),
            ("roughness", 0.85),
        ],
        relief: 1.2,
        meters: 2.5,
        depth: 0.05,
    },
    Recipe {
        name: "cobblestone",
        label: "Pavés",
        words: &[
            "pave",
            "paves",
            "cobblestone",
            "cobble",
            "cobbles",
            "rue",
            "ruelle",
            "paving",
        ],
        pattern: Pattern::Node {
            kind: "arc_pavement",
            params: &[
                ("repeat", 2.0),
                ("rows", 12.0),
                ("bricks", 8.0),
                ("mortar", 0.06),
                ("bevel", 0.2),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 12.0, 12.0, 7.0, 0.6),
        colors: ["#4c4b4b", "#706e6b", "#95918a", "#3a352e"],
        surface: &[
            ("round", 1.0),
            ("variety", 0.7),
            ("speckle", 0.8),
            ("relief", 0.9),
            ("bumps", 0.3),
            ("tilt", 0.25),
            ("roughness", 0.7),
        ],
        relief: 0.7,
        meters: 2.0,
        depth: 0.03,
    },
    Recipe {
        name: "pebbles",
        label: "Galets",
        words: &[
            "galet",
            "galets",
            "gravier",
            "graviers",
            "gravillons",
            "cailloux",
            "pebble",
            "pebbles",
            "gravel",
        ],
        pattern: Pattern::Node {
            kind: "voronoi2",
            params: &[
                ("scale_x", 14.0),
                ("scale_y", 14.0),
                ("intensity", 1.0),
                ("randomness", 0.85),
            ],
            pattern: 1,
            zones: Zones::Fill(2),
            grain: None,
        },
        grain: Grain::Noise(1, 12.0, 12.0, 6.0, 0.5),
        colors: ["#55524d", "#8d867b", "#c4bcae", "#3d362c"],
        surface: &[
            ("round", 1.0),
            ("edge", 0.2),
            ("variety", 1.0),
            ("speckle", 0.5),
            ("relief", 1.0),
            ("bumps", 0.08),
            ("tilt", 0.6),
            ("roughness", 0.6),
        ],
        relief: 1.0,
        meters: 1.0,
        depth: 0.03,
    },
    Recipe {
        name: "tiles",
        label: "Carrelage",
        words: &[
            "carrelage",
            "carreau",
            "carreaux",
            "faience",
            "tile",
            "tiles",
            "ceramique",
            "ceramic",
            "salle de bain",
            "bathroom",
        ],
        pattern: Pattern::Node {
            kind: "bricks3",
            params: &[
                ("pattern", 0.0),
                ("rows", 5.0),
                ("columns", 5.0),
                ("row_offset", 0.0),
                ("mortar", 0.02),
                ("bevel", 0.03),
            ],
            pattern: 0,
            zones: Zones::Fill(1),
            grain: None,
        },
        grain: Grain::Noise(1, 4.0, 4.0, 4.0, 0.45),
        colors: ["#d9dcdc", "#e6e8e7", "#f2f3f2", "#8b8a86"],
        surface: &[
            ("variety", 0.5),
            ("speckle", 0.3),
            ("relief", 0.5),
            ("bumps", 0.0),
            ("tilt", 0.02),
            ("roughness", 0.12),
            ("uneven", 0.05),
        ],
        relief: 0.5,
        meters: 1.0,
        depth: 0.003,
    },
    Recipe {
        name: "planks",
        label: "Planches de bois",
        words: &[
            "bois", "planche", "planches", "wood", "wooden", "plank", "planks", "lambris",
        ],
        pattern: Pattern::Node {
            kind: "se_planks",
            params: &[
                ("rows", 8.0),
                ("columns", 1.0),
                ("joint", 0.05),
                ("veins", 30.0),
                ("waves", 0.35),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: Some(2),
        },
        grain: Grain::Noise(1, 4.0, 4.0, 4.0, 0.5),
        colors: ["#4a2f1b", "#7a5230", "#a67a4c", "#1d130b"],
        surface: &[
            ("variety", 0.5),
            ("speckle", 1.0),
            ("relief", 0.6),
            ("bumps", 0.12),
            ("tilt", 0.12),
            ("roughness", 0.65),
            ("uneven", 0.15),
        ],
        relief: 0.8,
        meters: 1.4,
        depth: 0.005,
    },
    Recipe {
        name: "parquet",
        label: "Parquet",
        words: &[
            "parquet",
            "plancher",
            "floorboards",
            "wooden floor",
            "chevron",
            "baton rompu",
        ],
        pattern: Pattern::Node {
            kind: "se_planks",
            params: &[
                ("rows", 10.0),
                ("columns", 2.0),
                ("joint", 0.015),
                ("veins", 40.0),
                ("waves", 0.3),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: Some(2),
        },
        grain: Grain::Noise(1, 4.0, 4.0, 4.0, 0.5),
        colors: ["#6d4526", "#97683d", "#bb8d5b", "#2a1a0e"],
        surface: &[
            ("variety", 0.6),
            ("speckle", 0.8),
            ("relief", 0.25),
            ("bumps", 0.02),
            ("tilt", 0.0),
            ("roughness", 0.32),
            ("uneven", 0.1),
        ],
        relief: 0.4,
        meters: 1.4,
        depth: 0.0,
    },
    Recipe {
        name: "concrete",
        label: "Béton",
        words: &["beton", "ciment", "concrete", "cement", "parpaing"],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 4.0, 4.0, 9.0, 0.62),
        colors: ["#7a7975", "#96948f", "#aeaca6", "#7a7975"],
        surface: &[("speckle", 0.9), ("bumps", 0.3), ("roughness", 0.82)],
        relief: 0.5,
        meters: 2.5,
        depth: 0.0,
    },
    Recipe {
        name: "plaster",
        label: "Crépi",
        words: &[
            "platre",
            "crepi",
            "enduit",
            "stuc",
            "plaster",
            "stucco",
            "peinture murale",
        ],
        pattern: Pattern::Plain,
        grain: Grain::Noise(2, 14.0, 14.0, 7.0, 0.6),
        colors: ["#cfc4ae", "#ddd4c0", "#e9e2d2", "#cfc4ae"],
        surface: &[("speckle", 0.6), ("bumps", 0.45), ("roughness", 0.9)],
        relief: 0.8,
        meters: 2.0,
        depth: 0.006,
    },
    Recipe {
        name: "asphalt",
        label: "Goudron",
        words: &[
            "goudron", "asphalte", "bitume", "asphalt", "tarmac", "route", "road",
        ],
        pattern: Pattern::Plain,
        grain: Grain::Noise(2, 32.0, 32.0, 4.0, 0.9),
        colors: ["#242425", "#3a3a3b", "#5d5c5a", "#242425"],
        surface: &[("speckle", 1.1), ("bumps", 0.5), ("roughness", 0.85)],
        relief: 0.8,
        meters: 1.5,
        depth: 0.005,
    },
    Recipe {
        name: "marble",
        label: "Marbre",
        words: &["marbre", "marble"],
        pattern: Pattern::Plain,
        grain: Grain::Veins(3.0, 4.0, 9.0, 0.55, 1.0),
        colors: ["#b4b3b8", "#e3e2e0", "#f4f3f1", "#8e8d90"],
        surface: &[
            ("speckle", 1.4),
            ("bumps", 0.0),
            ("roughness", 0.1),
            ("uneven", 0.03),
        ],
        relief: 0.2,
        meters: 2.0,
        depth: 0.0,
    },
    Recipe {
        name: "rock",
        label: "Roche",
        words: &[
            "roche", "rocher", "falaise", "rock", "cliff", "grotte", "cave", "granit", "granite",
        ],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 4.0, 7.0, 9.0, 0.62),
        colors: ["#474440", "#75706a", "#a19b92", "#474440"],
        surface: &[("speckle", 1.6), ("bumps", 1.0), ("roughness", 0.88)],
        relief: 2.0,
        meters: 3.0,
        depth: 0.15,
    },
    Recipe {
        name: "metal",
        label: "Métal brossé",
        words: &[
            "metal",
            "acier",
            "steel",
            "fer",
            "iron",
            "aluminium",
            "chrome",
            "inox",
            "tole",
            "brushed",
        ],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 3.0, 32.0, 6.0, 0.8),
        colors: ["#9b9c9e", "#b4b5b7", "#cbcccd", "#9b9c9e"],
        surface: &[
            ("speckle", 0.4),
            ("bumps", 0.03),
            ("roughness", 0.32),
            ("uneven", 0.18),
            ("metal", 1.0),
            ("joint_metal", 1.0),
        ],
        relief: 0.3,
        meters: 1.0,
        depth: 0.0,
    },
    Recipe {
        name: "panels",
        label: "Panneaux de métal",
        words: &[
            "panneau",
            "panneaux",
            "vaisseau",
            "panel",
            "panels",
            "spaceship",
            "sci-fi",
            "blindage",
            "plaque",
            "plaques",
        ],
        pattern: Pattern::Node {
            kind: "bricks_uneven4",
            params: &[
                ("x", 4.0),
                ("y", 3.0),
                ("randomness", 0.5),
                ("mortar", 0.02),
                ("bevel", 0.03),
                ("round", 0.06),
            ],
            pattern: 0,
            zones: Zones::Fill(1),
            grain: None,
        },
        grain: Grain::Scratches(0.3, 0.3, 6.0, 20.0, 1.0),
        colors: ["#5b6268", "#7d858b", "#9ca3a8", "#1c1f22"],
        surface: &[
            ("variety", 0.7),
            ("speckle", 0.15),
            ("relief", 0.5),
            ("bumps", 0.02),
            ("tilt", 0.1),
            ("roughness", 0.38),
            ("uneven", 0.12),
            ("metal", 1.0),
        ],
        relief: 0.6,
        meters: 2.0,
        depth: 0.01,
    },
    Recipe {
        name: "gold",
        label: "Or",
        words: &["or", "dore", "gold", "golden", "laiton", "brass"],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 6.0, 6.0, 6.0, 0.55),
        colors: ["#e0a94a", "#f0c266", "#fbd98a", "#e0a94a"],
        surface: &[
            ("speckle", 0.4),
            ("bumps", 0.06),
            ("roughness", 0.22),
            ("uneven", 0.15),
            ("metal", 1.0),
            ("joint_metal", 1.0),
        ],
        relief: 0.4,
        meters: 1.0,
        depth: 0.0,
    },
    Recipe {
        name: "copper",
        label: "Cuivre",
        words: &["cuivre", "copper", "bronze"],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 6.0, 6.0, 6.0, 0.55),
        colors: ["#b0603f", "#d68660", "#eba688", "#b0603f"],
        surface: &[
            ("speckle", 0.5),
            ("bumps", 0.06),
            ("roughness", 0.3),
            ("uneven", 0.2),
            ("metal", 1.0),
            ("joint_metal", 1.0),
        ],
        relief: 0.4,
        meters: 1.0,
        depth: 0.0,
    },
    Recipe {
        name: "roof",
        label: "Toit de tuiles",
        words: &[
            "toit", "toiture", "tuile", "tuiles", "roof", "roofing", "shingle", "shingles",
        ],
        pattern: Pattern::Node {
            kind: "se_roof",
            params: &[
                ("columns", 7.0),
                ("rows", 8.0),
                ("round", 0.5),
                ("bulge", 0.4),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 12.0, 12.0, 6.0, 0.6),
        colors: ["#6e3322", "#98503a", "#bb7657", "#2b1711"],
        surface: &[
            ("variety", 0.9),
            ("speckle", 0.6),
            ("relief", 1.0),
            ("bumps", 0.12),
            ("tilt", 0.08),
            ("roughness", 0.8),
        ],
        relief: 1.0,
        meters: 1.6,
        depth: 0.04,
    },
    Recipe {
        name: "slate",
        label: "Ardoise",
        words: &["ardoise", "ardoises", "slate"],
        pattern: Pattern::Node {
            kind: "se_roof",
            params: &[
                ("columns", 7.0),
                ("rows", 10.0),
                ("round", 0.0),
                ("bulge", 0.0),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 9.0, 24.0, 6.0, 0.6),
        colors: ["#2c3138", "#444b55", "#626a74", "#121417"],
        surface: &[
            ("variety", 0.9),
            ("speckle", 0.5),
            ("relief", 0.8),
            ("bumps", 0.12),
            ("tilt", 0.05),
            ("roughness", 0.55),
        ],
        relief: 0.8,
        meters: 1.6,
        depth: 0.012,
    },
    Recipe {
        name: "scales",
        label: "Écailles",
        words: &[
            "ecaille", "ecailles", "scales", "dragon", "serpent", "lezard", "poisson", "reptile",
        ],
        pattern: Pattern::Node {
            kind: "se_roof",
            params: &[
                ("columns", 12.0),
                ("rows", 16.0),
                ("round", 1.0),
                ("bulge", 0.8),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 16.0, 16.0, 5.0, 0.5),
        colors: ["#1f3b26", "#3a6a3b", "#7a9c4c", "#101a10"],
        surface: &[
            ("variety", 0.7),
            ("speckle", 0.5),
            ("relief", 1.0),
            ("bumps", 0.05),
            ("tilt", 0.05),
            ("roughness", 0.35),
        ],
        relief: 1.0,
        meters: 1.0,
        depth: 0.02,
    },
    Recipe {
        name: "grass",
        label: "Herbe",
        words: &["herbe", "gazon", "pelouse", "grass", "lawn", "prairie"],
        pattern: Pattern::Node {
            kind: "se_blades",
            params: &[
                ("count", 26.0),
                ("length", 1.0),
                ("width", 0.24),
                ("angle", 90.0),
                ("mess", 0.45),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 5.0, 5.0, 5.0, 0.5),
        colors: ["#2b431a", "#4a6a2a", "#7d9445", "#1b2411"],
        surface: &[
            ("variety", 0.9),
            ("speckle", 0.7),
            ("relief", 1.0),
            ("bumps", 0.0),
            ("tilt", 0.0),
            ("roughness", 0.85),
        ],
        relief: 0.8,
        meters: 1.2,
        depth: 0.04,
    },
    Recipe {
        name: "straw",
        label: "Paille",
        words: &["paille", "foin", "chaume", "straw", "hay", "thatch"],
        pattern: Pattern::Node {
            kind: "se_blades",
            params: &[
                ("count", 18.0),
                ("length", 1.0),
                ("width", 0.16),
                ("angle", 0.0),
                ("mess", 0.35),
            ],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 8.0, 8.0, 5.0, 0.5),
        colors: ["#7c5f2c", "#b3924c", "#dcc27c", "#3d2d14"],
        surface: &[
            ("variety", 1.0),
            ("speckle", 0.4),
            ("relief", 1.0),
            ("bumps", 0.0),
            ("tilt", 0.0),
            ("roughness", 0.75),
        ],
        relief: 0.8,
        meters: 0.8,
        depth: 0.03,
    },
    Recipe {
        name: "dirt",
        label: "Terre",
        words: &[
            "terre", "boue", "sol", "soil", "mud", "earth", "ground", "chemin", "dirt",
        ],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 6.0, 6.0, 9.0, 0.68),
        colors: ["#33241a", "#543d2b", "#7a5d43", "#33241a"],
        surface: &[("speckle", 1.3), ("bumps", 0.9), ("roughness", 0.93)],
        relief: 1.4,
        meters: 2.0,
        depth: 0.04,
    },
    Recipe {
        name: "sand",
        label: "Sable",
        words: &["sable", "plage", "desert", "dune", "dunes", "sand", "beach"],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 2.0, 12.0, 8.0, 0.45),
        colors: ["#b3935f", "#cdb07b", "#e2ca9a", "#b3935f"],
        surface: &[("speckle", 0.6), ("bumps", 0.5), ("roughness", 0.9)],
        relief: 1.0,
        meters: 2.0,
        depth: 0.03,
    },
    Recipe {
        name: "snow",
        label: "Neige",
        words: &["neige", "snow"],
        pattern: Pattern::Plain,
        grain: Grain::Noise(1, 4.0, 4.0, 8.0, 0.45),
        colors: ["#d5dfea", "#e8eef4", "#f6f9fb", "#d5dfea"],
        surface: &[("speckle", 0.6), ("bumps", 0.6), ("roughness", 0.7)],
        relief: 0.8,
        meters: 2.5,
        depth: 0.05,
    },
    Recipe {
        name: "ice",
        label: "Glace",
        words: &["glace", "gel", "banquise", "ice", "icy", "frozen"],
        pattern: Pattern::Node {
            kind: "voronoi2",
            params: &[("scale_x", 4.0), ("scale_y", 4.0), ("intensity", 1.0)],
            pattern: 1,
            zones: Zones::Fill(2),
            grain: None,
        },
        grain: Grain::Noise(1, 4.0, 4.0, 9.0, 0.65),
        colors: ["#7fa9bf", "#a9cbd9", "#d8ebf1", "#e6f3f7"],
        surface: &[
            ("round", 1.0),
            ("edge", 0.05),
            ("variety", 0.25),
            ("speckle", 1.0),
            ("relief", 0.12),
            ("bumps", 0.12),
            ("tilt", 0.02),
            ("roughness", 0.1),
            ("uneven", 0.1),
            ("joint_roughness", 0.35),
        ],
        relief: 0.4,
        meters: 3.0,
        depth: 0.0,
    },
    Recipe {
        name: "lava",
        label: "Lave",
        words: &["lave", "magma", "volcan", "lava", "volcano"],
        pattern: Pattern::Node {
            kind: "voronoi2",
            params: &[("scale_x", 5.0), ("scale_y", 5.0), ("intensity", 1.0)],
            pattern: 1,
            zones: Zones::Fill(2),
            grain: None,
        },
        grain: Grain::Noise(1, 5.0, 5.0, 9.0, 0.65),
        colors: ["#17110f", "#2a201d", "#463632", "#ff6a1c"],
        surface: &[
            ("round", 1.0),
            ("edge", 0.16),
            ("variety", 0.4),
            ("speckle", 1.0),
            ("relief", 0.9),
            ("bumps", 0.7),
            ("tilt", 0.3),
            ("roughness", 0.85),
            ("joint_roughness", 0.5),
            ("glow", 1.0),
        ],
        relief: 1.2,
        meters: 3.0,
        depth: 0.12,
    },
    Recipe {
        name: "fabric",
        label: "Tissu",
        words: &[
            "tissu", "toile", "coton", "lin", "rideau", "fabric", "cloth", "cotton", "canvas",
            "linen",
        ],
        pattern: Pattern::Node {
            kind: "se_cloth",
            params: &[("threads", 48.0), ("loose", 0.12)],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 6.0, 6.0, 7.0, 0.6),
        colors: ["#7e7466", "#a89c8a", "#c9bfae", "#3c362e"],
        surface: &[
            ("variety", 0.4),
            ("speckle", 0.5),
            ("relief", 0.8),
            ("bumps", 0.08),
            ("tilt", 0.05),
            ("roughness", 0.92),
        ],
        relief: 0.5,
        meters: 0.2,
        depth: 0.0008,
    },
    Recipe {
        name: "denim",
        label: "Jean",
        words: &["jean", "jeans", "denim"],
        pattern: Pattern::Node {
            kind: "se_cloth",
            params: &[("threads", 64.0), ("loose", 0.1), ("twill", 1.0)],
            pattern: 0,
            zones: Zones::Grey(1),
            grain: None,
        },
        grain: Grain::Noise(1, 6.0, 6.0, 7.0, 0.6),
        colors: ["#1b2a45", "#2f466b", "#6e86a8", "#101829"],
        surface: &[
            ("variety", 0.6),
            ("speckle", 0.6),
            ("relief", 0.8),
            ("bumps", 0.08),
            ("tilt", 0.05),
            ("roughness", 0.9),
        ],
        relief: 0.5,
        meters: 0.15,
        depth: 0.0004,
    },
    Recipe {
        name: "leather",
        label: "Cuir",
        words: &["cuir", "leather", "peau", "skin"],
        pattern: Pattern::Node {
            kind: "voronoi2",
            params: &[
                ("scale_x", 28.0),
                ("scale_y", 28.0),
                ("intensity", 1.0),
                ("randomness", 0.9),
            ],
            pattern: 1,
            zones: Zones::Fill(2),
            grain: None,
        },
        grain: Grain::Noise(1, 5.0, 5.0, 7.0, 0.6),
        colors: ["#3a1f12", "#5a3420", "#7d4e33", "#25130b"],
        surface: &[
            ("round", 1.0),
            ("edge", 0.5),
            ("variety", 0.15),
            ("speckle", 0.6),
            ("relief", 0.35),
            ("bumps", 0.15),
            ("tilt", 0.05),
            ("roughness", 0.45),
            ("uneven", 0.12),
            ("joint_roughness", 0.7),
        ],
        relief: 0.5,
        meters: 0.25,
        depth: 0.0008,
    },
];

/// Réglages simples de chaque matière, dans l'ordre d'application.
const WEATHER: [(&str, &str, &[&str]); 6] = [
    (
        "wet",
        "Humidité",
        &[
            "mouille", "humide", "trempe", "pluie", "flaque", "flaques", "wet", "damp", "rainy",
            "puddle", "puddles", "soaked",
        ],
    ),
    (
        "dirt",
        "Saleté",
        &[
            "sale",
            "poussiereux",
            "crasseux",
            "boueux",
            "dirty",
            "dusty",
            "muddy",
            "grimy",
        ],
    ),
    (
        "wear",
        "Usure",
        &[
            "use",
            "vieux",
            "vieille",
            "ancien",
            "ancienne",
            "abime",
            "abandonne",
            "worn",
            "old",
            "aged",
            "weathered",
            "damaged",
            "abandoned",
        ],
    ),
    (
        "rust",
        "Rouille",
        &["rouille", "rouillee", "oxyde", "rust", "rusty", "rusted"],
    ),
    (
        "moss",
        "Mousse",
        &[
            "moussu",
            "moussue",
            "mousse",
            "envahi",
            "moss",
            "mossy",
            "overgrown",
        ],
    ),
    (
        "snow",
        "Neige",
        &["enneige", "enneigee", "neige", "neigeux", "snow", "snowy"],
    ),
];

const COLORS: &[(&[&str], &str)] = &[
    (&["rouge", "red"], "#9c2a22"),
    (&["orange"], "#c8691f"),
    (&["jaune", "yellow"], "#d2ac35"),
    (&["vert", "green"], "#3f7a3a"),
    (&["turquoise", "cyan"], "#2f8f92"),
    (&["bleu", "blue"], "#2f5592"),
    (&["violet", "purple"], "#6a3f88"),
    (&["rose", "pink"], "#cc7f93"),
    (&["marron", "brun", "brown"], "#6b4529"),
    (&["beige", "creme", "cream"], "#cdbb98"),
    (&["blanc", "white"], "#dedcd6"),
    (&["gris", "grey", "gray"], "#828282"),
    (&["noir", "black"], "#262626"),
];

/// Ce que la phrase a donné.
#[derive(Debug, Clone, PartialEq)]
pub struct Made {
    /// La matière.
    pub document: Document,
    /// Nom de la recette (`bricks`).
    pub recipe: &'static str,
    /// Nom affiché.
    pub label: &'static str,
    /// Mots compris de la phrase.
    pub understood: Vec<String>,
}

/// Noms, noms affichés et mots des recettes.
#[must_use]
pub fn list() -> Vec<(&'static str, &'static str, &'static [&'static str])> {
    RECIPES.iter().map(|r| (r.name, r.label, r.words)).collect()
}

/// Minuscules sans accents.
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c => c,
        })
        .collect::<String>()
        .replace('œ', "oe")
}

/// Mots d'une phrase, au singulier et au masculin en plus de leur forme écrite.
fn words(text: &str) -> Vec<String> {
    plain(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `word` désigne-t-il `known`, aux accords près (« mouillées » et « mouillé ») ?
fn same(word: &str, known: &str) -> bool {
    let rest = word.strip_prefix(known);
    rest.is_some_and(|r| matches!(r, "" | "s" | "e" | "es" | "x"))
        || (known == "blanc" && word.starts_with("blanche"))
        || (known == "violet" && word.starts_with("violette"))
        || (known == "gris" && word.starts_with("grise"))
        || (known == "poussiereux" && word.starts_with("poussiereuse"))
        || (known == "boueux" && word.starts_with("boueuse"))
}

/// Force donnée par le mot d'avant : « très mouillé », « légèrement sale ».
fn strength(before: Option<&String>) -> f32 {
    match before.map(String::as_str) {
        Some(
            "tres" | "completement" | "totalement" | "fortement" | "very" | "heavily" | "fully",
        ) => 0.9,
        Some("peu" | "legerement" | "slightly" | "lightly" | "partiellement") => 0.3,
        Some("pas" | "non" | "sans" | "not" | "no") => 0.0,
        _ => 0.6,
    }
}

fn node(name: &str, kind: &str, x: f64, y: f64, params: &[(&str, Value)]) -> Value {
    let params: Map<String, Value> = (params.iter())
        .map(|(k, v)| ((*k).to_owned(), v.clone()))
        .collect();
    json!({
        "name": name,
        "type": kind,
        "parameters": params,
        "node_position": { "x": x, "y": y },
    })
}

fn numbers<'a>(list: &'a [(&'a str, f64)]) -> Vec<(&'a str, Value)> {
    (list.iter())
        .map(|(k, v)| match *k {
            "twill" => (*k, json!(*v > 0.5)),
            "pattern" => (*k, json!(*v as i64)),
            _ => (*k, json!(v)),
        })
        .collect()
}

/// Teinte une palette vers `target`, en gardant les écarts de clarté.
fn tinted(palette: [Color; 3], target: Color) -> [Color; 3] {
    let light = |c: Color| 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    let middle = light(palette[1]).max(0.05);
    palette.map(|c| {
        let k = (light(c) / middle).clamp(0.4, 1.8);
        std::array::from_fn(|i| {
            if i == 3 {
                1.0
            } else {
                (target[i] * k).clamp(0.0, 1.0)
            }
        })
    })
}

/// Fabrique une matière à partir d'une phrase, en français ou en anglais.
///
/// # Errors
/// Aucune matière connue dans la phrase ; le message donne celles qui existent.
pub fn from_text(text: &str) -> Result<Made, PatineError> {
    let words = words(text);
    let joined = format!(" {} ", words.join(" "));
    let mut understood = Vec::new();
    // La matière nommée en premier, l'expression la plus longue d'abord (« mur de briques »).
    let mut found: Option<(usize, usize, &Recipe, &str)> = None;
    let conditions: Vec<&str> = WEATHER.iter().flat_map(|w| w.2.iter().copied()).collect();
    for recipe in RECIPES {
        for known in recipe.words.iter().chain([&recipe.name]) {
            let at = if known.contains(' ') || known.contains('-') {
                joined.find(&format!(" {} ", known.replace('-', " ")))
            } else {
                (words.iter())
                    .position(|w| same(w, known))
                    .and_then(|i| joined.match_indices(' ').nth(i).map(|m| m.0))
            };
            let Some(at) = at else { continue };
            // « de la pierre couverte de neige » : la neige est un état, pas la matière.
            // « un mur en pierre » : « mur » seul veut dire briques, mais toute matière nommée gagne.
            let vague = matches!(*known, "mur" | "wall");
            let late = if vague {
                2000
            } else if conditions.contains(known) {
                1000
            } else {
                0
            };
            let rank = (at + late, usize::MAX - known.len());
            if found.is_none_or(|f| rank < (f.0, f.1)) {
                found = Some((rank.0, rank.1, recipe, known));
            }
        }
    }
    let Some((_, _, recipe, known)) = found else {
        let labels: Vec<&str> = RECIPES.iter().map(|r| r.label).collect();
        return Err(PatineError::File(format!(
            "aucune matière reconnue dans « {text} » ; matières connues : {}. Pour une autre, partir d'une proche ou construire le graphe nœud par nœud",
            labels.join(", ")
        )));
    };
    understood.push((*known).to_owned());

    let mut weather = [0.0_f32; 6];
    for (value, (name, _, known)) in weather.iter_mut().zip(&WEATHER) {
        // Pour la matière neige ou terre, le mot qui la nomme n'est pas un état de plus.
        let own = known.iter().any(|k| understood.iter().any(|u| u == k));
        for (i, word) in words.iter().enumerate() {
            if let Some(k) = known.iter().find(|k| same(word, k)).filter(|_| !own) {
                let before = i.checked_sub(1).and_then(|i| words.get(i));
                *value = value.max(strength(before));
                if *value > 0.0 {
                    understood.push(format!("{k} ({name} {value})"));
                }
            }
        }
    }
    let mut palette = [recipe.colors[0], recipe.colors[1], recipe.colors[2]]
        .map(|c| color(&json!(c)).unwrap_or([0.5, 0.5, 0.5, 1.0]));
    for (names, hex) in COLORS {
        if words.iter().any(|w| names.iter().any(|n| same(w, n)))
            && let Some(target) = color(&json!(hex))
        {
            palette = tinted(palette, target);
            understood.push(names[0].to_owned());
            break;
        }
    }
    let shade = |names: &[&str]| words.iter().any(|w| names.iter().any(|n| same(w, n)));
    for (names, k) in [
        (&["fonce", "sombre", "dark"][..], 0.55),
        (&["clair", "pale", "light"][..], 1.4),
    ] {
        if shade(names) {
            palette = palette.map(|c| {
                std::array::from_fn(|i| {
                    if i == 3 {
                        1.0
                    } else {
                        (c[i] * k).clamp(0.0, 1.0)
                    }
                })
            });
            understood.push(names[0].to_owned());
        }
    }
    let mut size = 1.0;
    for (names, k) in [
        (&["grand", "gros", "grosse", "large", "big"][..], 1.7),
        (
            &["petit", "petite", "fin", "small", "tiny", "fine"][..],
            0.6,
        ),
    ] {
        if shade(names) {
            size = k;
            understood.push(names[0].to_owned());
        }
    }
    let mut extra: Vec<(&str, f64)> = Vec::new();
    if shade(&[
        "brillant", "poli", "lisse", "verni", "shiny", "polished", "glossy", "smooth",
    ]) {
        extra.push(("roughness", 0.12));
        understood.push("brillant".to_owned());
    } else if shade(&["mat", "matte", "rugueux", "rough"]) {
        extra.push(("roughness", 0.95));
        understood.push("mat".to_owned());
    }
    let document = build(recipe, palette, weather, &extra, size, text);
    document.check()?;
    Ok(Made {
        document,
        recipe: recipe.name,
        label: recipe.label,
        understood,
    })
}

fn build(
    recipe: &Recipe,
    palette: [Color; 3],
    weather: [f32; 6],
    extra: &[(&str, f64)],
    size: f32,
    text: &str,
) -> Document {
    let mut nodes = Vec::new();
    let mut links: Vec<(&str, usize, &str, usize)> = Vec::new();
    let mut own_grain = false;
    if let Pattern::Node {
        kind,
        params,
        pattern,
        zones,
        grain,
    } = recipe.pattern
    {
        nodes.push(node("Motif", kind, -900.0, 0.0, &numbers(params)));
        links.push(("Motif", pattern, "Surface", 0));
        match zones {
            Zones::Fill(output) => {
                nodes.push(node("Hasard", "fill_to_random_grey2", -600.0, 140.0, &[]));
                links.push(("Motif", output, "Hasard", 0));
                links.push(("Hasard", 0, "Surface", 1));
            }
            Zones::Grey(output) => links.push(("Motif", output, "Surface", 1)),
        }
        if let Some(output) = grain {
            own_grain = true;
            links.push(("Motif", output, "Surface", 2));
        }
    }
    if !own_grain {
        nodes.push(match recipe.grain {
            Grain::Noise(noise, x, y, iterations, persistence) => node(
                "Grain",
                "fbm4",
                -900.0,
                320.0,
                &[
                    ("noise", json!(noise)),
                    ("scale_x", json!(x)),
                    ("scale_y", json!(y)),
                    ("iterations", json!(iterations)),
                    ("persistence", json!(persistence)),
                ],
            ),
            Grain::Veins(x, y, iterations, persistence, folds) => node(
                "Grain",
                "fbm4",
                -900.0,
                320.0,
                &[
                    ("noise", json!(1)),
                    ("scale_x", json!(x)),
                    ("scale_y", json!(y)),
                    ("iterations", json!(iterations)),
                    ("persistence", json!(persistence)),
                    ("folds", json!(folds)),
                ],
            ),
            Grain::Scratches(length, width, layers, angle, randomness) => node(
                "Grain",
                "scratches2",
                -900.0,
                320.0,
                &[
                    ("length", json!(length)),
                    ("width", json!(width)),
                    ("layers", json!(layers)),
                    ("angle", json!(angle)),
                    ("randomness", json!(randomness)),
                ],
            ),
        });
        links.push(("Grain", 0, "Surface", 2));
    }
    let mut surface = vec![
        ("dark", color_value(palette[0])),
        ("middle", color_value(palette[1])),
        ("light", color_value(palette[2])),
        (
            "joint",
            color(&json!(recipe.colors[3])).map_or(Value::Null, color_value),
        ),
    ];
    surface.extend(numbers(recipe.surface));
    surface.extend(numbers(extra));
    nodes.push(node("Surface", "se_surface", -320.0, 0.0, &surface));
    nodes.push(node(
        "Temps",
        "se_weather",
        0.0,
        0.0,
        &[("scale", json!(4))],
    ));
    nodes.push(node(
        "Relief",
        "normal_map2",
        320.0,
        260.0,
        &[("size", json!(10)), ("strength", json!(recipe.relief))],
    ));
    nodes.push(node(
        "Ombres",
        "occlusion2",
        320.0,
        420.0,
        &[
            ("param0", json!(9)),
            ("param2", json!(1.0)),
            ("param1", json!(12)),
        ],
    ));
    // Material lit une profondeur : l'inverse de la hauteur.
    nodes.push(node(
        "Creux",
        "math",
        320.0,
        580.0,
        &[("op", json!(1)), ("default_in1", json!(1.0))],
    ));
    nodes.push(node("Material", "material", 660.0, 0.0, &[]));
    links.extend([
        ("Surface", 0, "Temps", 0),
        ("Surface", 1, "Temps", 1),
        ("Surface", 2, "Temps", 2),
        ("Surface", 3, "Temps", 3),
        ("Temps", 0, "Material", 0),
        ("Temps", 1, "Relief", 0),
        ("Temps", 1, "Ombres", 0),
        ("Temps", 2, "Material", 2),
        ("Temps", 3, "Material", 1),
        ("Relief", 0, "Material", 4),
        ("Ombres", 0, "Material", 5),
        ("Temps", 1, "Creux", 1),
        ("Creux", 0, "Material", 6),
    ]);
    let glows = recipe.surface.iter().any(|(k, _)| *k == "glow");
    if glows {
        links.push(("Surface", 4, "Material", 3));
    }
    let connections: Vec<Value> = (links.iter())
        .map(|(from, a, to, b)| json!({ "from": from, "from_port": a, "to": to, "to_port": b }))
        .collect();
    let mut document = Document::from_graph(json!({
        "type": "graph",
        "name": "graph",
        "label": recipe.label,
        "nodes": nodes,
        "connections": connections,
    }));
    document.description = text.trim().to_owned();
    document.meters = recipe.meters * size;
    document.depth = recipe.depth * size;
    document.controls = WEATHER
        .iter()
        .zip(weather)
        .map(|((name, label, _), value)| control(name, label, value, "Temps", name))
        .collect();
    if glows {
        let mut glow = control("glow", "Lumière", 1.0, "Surface", "glow");
        glow.value = 1.0;
        document.controls.push(glow);
    }
    document
}

fn control(name: &str, label: &str, value: f32, node: &str, param: &str) -> Control {
    Control {
        name: name.to_owned(),
        label: label.to_owned(),
        value,
        min: 0.0,
        max: 1.0,
        targets: vec![Target {
            node: node.to_owned(),
            param: param.to_owned(),
            from: json!(0.0),
            to: json!(1.0),
        }],
    }
}
