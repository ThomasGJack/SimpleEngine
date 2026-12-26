//! La liste des arbres du moteur : la coupe, les saisons et l'affichage lisent celle-ci.
//!
//! Les hauteurs et les diamètres par âge viennent de tables publiées ; [`TreeKind::source`] dit
//! lesquelles. Entre deux âges, on interpole ; un arbre précis se place entre la mauvaise et la
//! bonne station selon sa graine.

/// Taille d'une espèce à un âge donné, entre une station médiocre et une bonne station.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    /// Âge (années).
    pub age: f32,
    /// Hauteurs basse et haute (m).
    pub height: [f32; 2],
    /// Diamètres bas et haut du tronc à 1,30 m (cm).
    pub trunk: [f32; 2],
}

const fn size(age: f32, low: f32, high: f32, thin: f32, thick: f32) -> Size {
    Size {
        age,
        height: [low, high],
        trunk: [thin, thick],
    }
}

/// Port général.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Habit {
    /// Couronne de feuillu : les branches remplissent l'espace libre.
    Broad,
    /// Un tronc droit et des couronnes de branches, une par année.
    Whorled,
    /// Un stipe et un bouquet de palmes.
    Palm,
}

/// Dessin de l'écorce.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bark {
    /// Crêtes longues et sillons profonds (chêne).
    Ridges,
    /// Lisse et grise (hêtre, jeune sapin).
    Smooth,
    /// Blanche, traits noirs couchés (bouleau).
    Papery,
    /// Grandes plaques (pin).
    Plates,
    /// Petites écailles (épicéa, érable, pommier).
    Scales,
    /// Anneaux laissés par les palmes.
    Rings,
}

/// Forme d'une feuille.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leaf {
    /// Lobes arrondis.
    Lobed,
    /// Ovale.
    Oval,
    /// Triangulaire et dentée.
    Triangle,
    /// Cinq pointes.
    Palmate,
    /// Aiguilles tout autour du rameau.
    Brush,
    /// Aiguilles à plat, de chaque côté.
    Comb,
    /// Longues aiguilles en bouquets.
    Tuft,
    /// Palme.
    Frond,
}

/// Une espèce d'arbre.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TreeKind {
    /// Nom dans les fichiers et les outils, le même que dans les saisons.
    pub name: &'static str,
    /// Nom français.
    pub label: &'static str,
    /// Nom utilisé par la coupe avant cette liste, encore accepté.
    pub old_name: &'static str,
    /// Mots qui la désignent, sans accent, au singulier.
    pub words: &'static [&'static str],
    /// Port.
    pub habit: Habit,
    /// Tailles par âge croissant.
    pub sizes: &'static [Size],
    /// D'où viennent les tailles.
    pub source: &'static str,
    /// Âges d'un jeune arbre, d'un adulte et d'un vieil arbre (années).
    pub ages: [f32; 3],
    /// Âge au plus (années).
    pub oldest: f32,
    /// Bas de la couronne, en part de la hauteur, jeune puis vieux.
    pub crown_base: [f32; 2],
    /// Rayon de la couronne, en part de la hauteur, jeune puis vieux.
    pub crown_radius: [f32; 2],
    /// Hauteur où la couronne est la plus large (0 : en bas, 1 : en haut), jeune puis vieux.
    pub widest: [f32; 2],
    /// Part de la hauteur où l'on suit encore un seul tronc.
    pub leader: f32,
    /// Angle des branches avec le tronc (degrés).
    pub branch_angle: f32,
    /// Bout des branches : monte (> 0) ou pend (< 0).
    pub tip: f32,
    /// Feuille.
    pub leaf: Leaf,
    /// Longueur d'une feuille ou d'une aiguille (m).
    pub leaf_length: f32,
    /// Longueur d'un rameau feuillu (m).
    pub sprig: f32,
    /// Garde ses feuilles l'hiver.
    pub evergreen: bool,
    /// Vert des feuilles (RGB linéaire).
    pub green: [f32; 3],
    /// Couleurs d'automne (RGB linéaire).
    pub autumn: [[f32; 3]; 2],
    /// Écorce.
    pub bark: Bark,
    /// Couleurs de l'écorce, creux puis relief (RGB linéaire).
    pub bark_colors: [[f32; 3]; 2],
    /// Masse volumique du bois vert (kg/m³).
    pub density: f32,
    /// Raideur du bois vert (GPa).
    pub stiffness: f32,
    /// Matière du bois dans `se_matter`.
    pub matter: &'static str,
    /// Points de vie à la hache.
    pub hp: u32,
    /// Bois obtenu en l'abattant.
    pub wood: u32,
    /// Ticks pour qu'une souche redevienne un arbre.
    pub regrow_ticks: u64,
}

const STAND: &str = "hauteur moyenne et diamètre moyen des classes de production III et I, \
     institut Thünen, « Hilfstabellen zur Abschätzung der Kohlenstoffspeicherung in \
     Waldbeständen »";

const OAK: TreeKind = TreeKind {
    name: "oak",
    label: "chêne",
    old_name: "chene",
    words: &["chene", "oak"],
    habit: Habit::Broad,
    sizes: &[
        size(20.0, 3.8, 7.8, 2.6, 4.2),
        size(40.0, 8.8, 15.6, 6.0, 12.5),
        size(60.0, 13.7, 20.5, 12.8, 19.5),
        size(80.0, 16.9, 23.8, 18.6, 26.8),
        size(100.0, 19.4, 26.0, 23.9, 34.0),
        size(120.0, 21.8, 28.1, 29.1, 41.4),
        size(140.0, 23.5, 30.0, 35.1, 48.7),
        size(160.0, 24.5, 31.7, 41.1, 55.9),
        size(300.0, 25.0, 35.0, 70.0, 110.0),
    ],
    source: STAND,
    ages: [30.0, 140.0, 280.0],
    oldest: 1000.0,
    crown_base: [0.12, 0.17],
    crown_radius: [0.27, 0.42],
    widest: [0.35, 0.42],
    leader: 0.42,
    branch_angle: 62.0,
    tip: 0.12,
    leaf: Leaf::Lobed,
    leaf_length: 0.11,
    sprig: 0.62,
    evergreen: false,
    green: [0.075, 0.135, 0.028],
    autumn: [[0.42, 0.20, 0.04], [0.26, 0.10, 0.025]],
    bark: Bark::Ridges,
    bark_colors: [[0.035, 0.026, 0.018], [0.20, 0.165, 0.125]],
    density: 1000.0,
    stiffness: 8.3,
    matter: "oak",
    hp: 100,
    wood: 12,
    regrow_ticks: 12_000,
};

/// Tous les arbres.
pub const TREES: [TreeKind; 9] = [
    OAK,
    TreeKind {
        name: "beech",
        label: "hêtre",
        old_name: "hetre",
        words: &["hetre", "beech", "fayard"],
        sizes: &[
            size(20.0, 3.1, 5.8, 2.1, 3.5),
            size(40.0, 7.8, 13.2, 5.7, 9.1),
            size(60.0, 14.5, 21.3, 11.8, 16.8),
            size(80.0, 19.5, 26.9, 18.4, 25.1),
            size(100.0, 23.3, 31.4, 25.2, 33.6),
            size(120.0, 23.3, 34.8, 25.2, 42.0),
            size(140.0, 23.3, 37.3, 25.2, 50.2),
        ],
        ages: [30.0, 110.0, 180.0],
        oldest: 300.0,
        crown_base: [0.10, 0.20],
        crown_radius: [0.25, 0.35],
        widest: [0.35, 0.45],
        leader: 0.6,
        branch_angle: 48.0,
        tip: 0.05,
        leaf: Leaf::Oval,
        leaf_length: 0.085,
        sprig: 0.6,
        green: [0.066, 0.140, 0.024],
        autumn: [[0.60, 0.22, 0.03], [0.34, 0.12, 0.025]],
        bark: Bark::Smooth,
        bark_colors: [[0.13, 0.125, 0.11], [0.26, 0.255, 0.23]],
        density: 990.0,
        stiffness: 8.9,
        matter: "beech",
        hp: 95,
        wood: 12,
        regrow_ticks: 12_000,
        ..OAK
    },
    TreeKind {
        name: "birch",
        label: "bouleau",
        old_name: "bouleau",
        words: &["bouleau", "birch"],
        sizes: &[
            size(10.0, 2.4, 5.4, 2.0, 5.0),
            size(20.0, 5.2, 9.7, 4.5, 10.0),
            size(30.0, 7.7, 13.6, 7.0, 15.0),
            size(40.0, 10.0, 16.8, 9.5, 20.0),
            size(60.0, 13.5, 21.3, 14.0, 29.0),
            size(80.0, 16.0, 24.1, 18.0, 38.0),
        ],
        source: "hauteurs : Schwappach, 1903 et 1926 ; diamètres : sous 40 cm d'après l'atlas \
                 européen des essences forestières (JRC), répartis avec l'âge",
        ages: [15.0, 50.0, 80.0],
        oldest: 150.0,
        crown_base: [0.14, 0.26],
        crown_radius: [0.20, 0.24],
        widest: [0.30, 0.38],
        leader: 0.9,
        branch_angle: 38.0,
        tip: -0.55,
        leaf: Leaf::Triangle,
        leaf_length: 0.055,
        sprig: 0.55,
        green: [0.105, 0.185, 0.030],
        autumn: [[0.78, 0.50, 0.04], [0.60, 0.34, 0.03]],
        bark: Bark::Papery,
        bark_colors: [[0.028, 0.024, 0.022], [0.62, 0.59, 0.54]],
        density: 960.0,
        stiffness: 8.8,
        matter: "birch",
        hp: 50,
        wood: 5,
        regrow_ticks: 3_000,
        ..OAK
    },
    TreeKind {
        name: "maple",
        label: "érable",
        old_name: "erable",
        words: &["erable", "maple", "sycomore", "sycamore"],
        sizes: &[
            size(20.0, 3.6, 5.1, 2.1, 4.0),
            size(40.0, 10.9, 15.1, 5.7, 12.0),
            size(60.0, 18.5, 23.7, 11.8, 20.0),
            size(80.0, 23.8, 29.5, 18.4, 30.0),
            size(100.0, 28.0, 34.2, 25.2, 40.0),
        ],
        source: "hauteurs : table du hêtre et de l'érable, Schober, 1967 ; diamètres : hêtre \
                 des mêmes classes, institut Thünen",
        ages: [28.0, 75.0, 130.0],
        oldest: 400.0,
        crown_base: [0.12, 0.18],
        crown_radius: [0.26, 0.37],
        widest: [0.40, 0.46],
        leader: 0.45,
        branch_angle: 46.0,
        tip: 0.12,
        leaf: Leaf::Palmate,
        leaf_length: 0.13,
        sprig: 0.62,
        green: [0.080, 0.155, 0.026],
        autumn: [[0.70, 0.09, 0.02], [0.75, 0.30, 0.03]],
        bark: Bark::Scales,
        bark_colors: [[0.075, 0.062, 0.050], [0.24, 0.215, 0.185]],
        density: 930.0,
        stiffness: 8.4,
        matter: "maple",
        hp: 80,
        wood: 10,
        regrow_ticks: 9_000,
        ..OAK
    },
    TreeKind {
        name: "pine",
        label: "pin",
        old_name: "pin",
        words: &["pin", "pine"],
        sizes: &[
            size(20.0, 5.2, 8.2, 5.2, 7.4),
            size(40.0, 10.7, 15.7, 11.2, 16.0),
            size(60.0, 11.7, 21.6, 13.5, 23.8),
            size(80.0, 14.4, 25.4, 17.6, 29.8),
            size(100.0, 16.3, 28.0, 21.2, 35.3),
            size(120.0, 17.8, 30.0, 24.5, 39.9),
            size(140.0, 18.7, 31.5, 27.7, 43.0),
        ],
        ages: [25.0, 100.0, 180.0],
        oldest: 500.0,
        crown_base: [0.20, 0.55],
        crown_radius: [0.22, 0.25],
        widest: [0.15, 0.40],
        leader: 0.88,
        branch_angle: 68.0,
        tip: 0.30,
        leaf: Leaf::Tuft,
        leaf_length: 0.065,
        sprig: 0.50,
        evergreen: true,
        green: [0.052, 0.098, 0.040],
        autumn: [[0.35, 0.18, 0.05], [0.25, 0.12, 0.04]],
        bark: Bark::Plates,
        bark_colors: [[0.045, 0.028, 0.020], [0.31, 0.165, 0.092]],
        density: 1000.0,
        stiffness: 7.3,
        matter: "pine",
        hp: 75,
        wood: 8,
        regrow_ticks: 6_000,
        ..OAK
    },
    SPRUCE,
    TreeKind {
        name: "fir",
        label: "sapin",
        old_name: "sapin",
        words: &["sapin", "fir"],
        sizes: &[
            size(20.0, 4.8, 5.5, 4.6, 7.5),
            size(40.0, 16.3, 18.1, 15.2, 18.0),
            size(60.0, 23.2, 25.1, 21.6, 25.0),
            size(80.0, 27.1, 29.0, 26.0, 31.5),
            size(100.0, 29.7, 31.6, 30.5, 37.0),
            size(120.0, 31.8, 33.7, 35.0, 43.0),
            size(140.0, 33.5, 35.5, 38.0, 50.0),
        ],
        source: "hauteurs : Schmidt, 1955 ; diamètres : mêmes élancements que l'épicéa, \
                 institut Thünen",
        ages: [25.0, 80.0, 140.0],
        oldest: 550.0,
        crown_base: [0.02, 0.09],
        crown_radius: [0.23, 0.165],
        widest: [0.05, 0.16],
        branch_angle: 86.0,
        tip: 0.02,
        leaf: Leaf::Comb,
        leaf_length: 0.024,
        green: [0.028, 0.072, 0.030],
        bark: Bark::Smooth,
        bark_colors: [[0.10, 0.098, 0.088], [0.23, 0.225, 0.205]],
        density: 970.0,
        stiffness: 7.6,
        matter: "spruce",
        hp: 80,
        wood: 9,
        ..SPRUCE
    },
    TreeKind {
        name: "apple",
        label: "pommier",
        old_name: "pommier",
        words: &["pommier", "apple"],
        sizes: &[
            size(5.0, 2.0, 3.5, 3.0, 6.0),
            size(15.0, 4.0, 6.5, 8.0, 16.0),
            size(30.0, 5.5, 8.0, 15.0, 28.0),
            size(60.0, 7.3, 9.1, 25.0, 45.0),
        ],
        source: "plein vent : 24 à 30 pieds de haut et 30 pieds de large (Extension Foundation, \
                 « Understanding apple tree size ») ; diamètres estimés, sans table publiée",
        ages: [8.0, 28.0, 60.0],
        oldest: 100.0,
        crown_base: [0.24, 0.24],
        crown_radius: [0.36, 0.52],
        widest: [0.40, 0.42],
        leader: 0.30,
        branch_angle: 60.0,
        tip: -0.10,
        leaf: Leaf::Oval,
        leaf_length: 0.075,
        sprig: 0.42,
        green: [0.088, 0.150, 0.040],
        autumn: [[0.60, 0.38, 0.05], [0.40, 0.20, 0.04]],
        bark: Bark::Scales,
        bark_colors: [[0.060, 0.048, 0.038], [0.215, 0.185, 0.150]],
        density: 1000.0,
        stiffness: 8.0,
        matter: "oak",
        hp: 45,
        wood: 4,
        regrow_ticks: 4_000,
        ..OAK
    },
    TreeKind {
        name: "palm",
        label: "palmier",
        old_name: "palmier",
        words: &["palmier", "cocotier", "palm", "coconut"],
        habit: Habit::Palm,
        sizes: &[
            size(5.0, 1.0, 2.5, 30.0, 40.0),
            size(20.0, 6.0, 10.0, 30.0, 40.0),
            size(40.0, 10.0, 18.0, 30.0, 40.0),
            size(70.0, 15.0, 25.0, 30.0, 40.0),
        ],
        source: "cocotier : stipe de 25 m et 30 à 40 cm, palmes de 4 à 7 m (FAO, Ecocrop) ; \
                 9 à 18 m d'ordinaire (Little et Skolmen, 1989)",
        ages: [10.0, 32.0, 65.0],
        oldest: 100.0,
        crown_base: [0.95, 0.95],
        crown_radius: [0.5, 0.3],
        leaf: Leaf::Frond,
        leaf_length: 0.85,
        sprig: 4.6,
        evergreen: true,
        green: [0.092, 0.165, 0.030],
        autumn: [[0.45, 0.32, 0.10], [0.32, 0.20, 0.07]],
        bark: Bark::Rings,
        bark_colors: [[0.10, 0.085, 0.065], [0.29, 0.255, 0.205]],
        density: 900.0,
        stiffness: 6.0,
        matter: "palm",
        hp: 60,
        wood: 5,
        regrow_ticks: 6_000,
        ..OAK
    },
];

const SPRUCE: TreeKind = TreeKind {
    name: "spruce",
    label: "épicéa",
    old_name: "epicea",
    words: &["epicea", "spruce"],
    habit: Habit::Whorled,
    sizes: &[
        size(20.0, 3.9, 7.1, 4.6, 7.5),
        size(40.0, 9.3, 16.6, 10.3, 15.5),
        size(60.0, 16.2, 24.7, 15.3, 23.0),
        size(80.0, 21.2, 29.7, 20.7, 30.7),
        size(100.0, 25.0, 33.3, 25.9, 37.6),
        size(120.0, 28.2, 35.9, 31.2, 44.3),
    ],
    source: STAND,
    ages: [25.0, 70.0, 120.0],
    oldest: 400.0,
    crown_base: [0.02, 0.08],
    crown_radius: [0.22, 0.145],
    widest: [0.04, 0.10],
    leader: 1.0,
    branch_angle: 92.0,
    tip: 0.22,
    leaf: Leaf::Brush,
    leaf_length: 0.018,
    sprig: 0.62,
    evergreen: true,
    green: [0.034, 0.078, 0.024],
    autumn: [[0.35, 0.18, 0.05], [0.25, 0.12, 0.04]],
    bark: Bark::Scales,
    bark_colors: [[0.060, 0.040, 0.030], [0.205, 0.145, 0.110]],
    density: 900.0,
    stiffness: 6.8,
    matter: "spruce",
    hp: 80,
    wood: 9,
    regrow_ticks: 7_000,
};

/// Arbre nommé `name`, dans la langue des fichiers ou par son ancien nom.
#[must_use]
pub fn tree(name: &str) -> Option<&'static TreeKind> {
    TREES.iter().find(|t| t.name == name || t.old_name == name)
}

/// Noms de tous les arbres, pour les messages.
#[must_use]
pub fn names() -> String {
    TREES.map(|t| t.name).join(", ")
}

impl TreeKind {
    /// Fourchette de hauteur (m) et de diamètre du tronc à 1,30 m (cm) à `age` ans.
    #[must_use]
    pub fn size_at(&self, age: f32) -> Size {
        // Un plant sort de terre à 30 cm.
        let mut before = size(0.0, 0.3, 0.3, 0.3, 0.6);
        for s in self.sizes {
            if age <= s.age {
                let t = ((age - before.age) / (s.age - before.age)).clamp(0.0, 1.0);
                let between = |a: [f32; 2], b: [f32; 2]| [0, 1].map(|i| a[i] + (b[i] - a[i]) * t);
                return Size {
                    age,
                    height: between(before.height, s.height),
                    trunk: between(before.trunk, s.trunk),
                };
            }
            before = *s;
        }
        Size { age, ..before }
    }

    /// Part du chemin entre un jeune arbre (0) et un vieil arbre (1).
    #[must_use]
    pub fn maturity(&self, age: f32) -> f32 {
        ((age - self.ages[0]) / (self.ages[2] - self.ages[0])).clamp(0.0, 1.0)
    }
}
