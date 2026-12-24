//! Kits modulaires (`.sekit`, JSON versionné) : pièces de bâtiments, de rues et de décor
//! posées sur une grille, et assemblage de bâtiments par règles.

use glam::{Vec2, Vec3};
use se_nav::Rng;
use serde::{Deserialize, Serialize};

use crate::PopulateError;
use crate::glb::{GlbBuilder, MeshPart};

/// Version du format `.sekit`.
pub const KIT_VERSION: u32 = 1;
/// Extension des kits.
pub const KIT_EXTENSION: &str = "sekit";

/// Sorte de pièce : ce que l'assembleur sait en faire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    /// Mur plein (largeur = grille, face extérieure vers +Z).
    Wall,
    /// Mur avec fenêtre.
    WallWindow,
    /// Mur avec porte.
    WallDoor,
    /// Toit plat (pièce unitaire, étirée en X/Z).
    RoofFlat,
    /// Toit à deux pans (prisme unitaire, faîtage selon X).
    RoofGable,
    /// Chaussée (unitaire).
    Road,
    /// Trottoir (unitaire).
    Sidewalk,
    /// Dallage de place (unitaire).
    Plaza,
    /// Pelouse de parc (unitaire).
    Park,
    /// Sol de la carte (unitaire).
    Ground,
    /// Arbre.
    Tree,
    /// Buisson.
    Bush,
    /// Rocher.
    Rock,
    /// Lampadaire.
    Lamp,
    /// Banc.
    Bench,
    /// Fontaine.
    Fountain,
    /// PNJ.
    Npc,
    /// Barrière / obstacle (unitaire).
    Barrier,
}

impl PieceKind {
    /// Nom dans les fichiers.
    #[must_use]
    pub fn name(self) -> String {
        serde_json::to_value(self)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    }
}

/// Une pièce : un modèle `.glb` et sa taille nominale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KitPiece {
    /// Identifiant unique dans le kit.
    pub id: String,
    /// Sorte.
    pub kind: PieceKind,
    /// Chemin du `.glb`, relatif aux assets.
    pub model: String,
    /// Taille nominale `[x, y, z]` (m) ; 1 pour les pièces unitaires étirées.
    pub size: [f32; 3],
}

/// Kit modulaire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Kit {
    /// Version du format.
    pub version: u32,
    /// Nom du kit.
    pub name: String,
    /// Pas de la grille des bâtiments (largeur d'un mur, m).
    pub grid: f32,
    /// Hauteur d'un étage (m).
    pub floor_height: f32,
    /// Épaisseur des murs (m).
    pub wall_thickness: f32,
    /// Pièces.
    pub pieces: Vec<KitPiece>,
}

impl Kit {
    /// Lit un kit JSON (`origin` = nom du fichier pour les erreurs).
    ///
    /// # Errors
    /// JSON invalide, mauvaise version, grille ou étage invalides.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, PopulateError> {
        let kit: Self = serde_json::from_str(text).map_err(|e| PopulateError::InvalidFile {
            path: origin.to_owned(),
            reason: e.to_string(),
        })?;
        if kit.version != KIT_VERSION {
            return Err(PopulateError::Version {
                path: origin.to_owned(),
                found: kit.version,
                expected: KIT_VERSION,
            });
        }
        if !(kit.grid > 0.5 && kit.floor_height > 1.0) {
            return Err(PopulateError::InvalidFile {
                path: origin.to_owned(),
                reason: format!(
                    "grid = {} et floor_height = {} : attendus > 0,5 et > 1 m",
                    kit.grid, kit.floor_height
                ),
            });
        }
        Ok(kit)
    }

    /// JSON lisible.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Pièces d'une sorte.
    pub fn pieces_of(&self, kind: PieceKind) -> impl Iterator<Item = &KitPiece> {
        self.pieces.iter().filter(move |p| p.kind == kind)
    }

    /// Une pièce de la sorte demandée, choisie au hasard parmi les variantes.
    ///
    /// # Errors
    /// [`PopulateError::MissingPiece`] avec la liste des pièces du kit.
    pub fn pick(&self, kind: PieceKind, rng: &mut Rng) -> Result<&KitPiece, PopulateError> {
        let variants: Vec<&KitPiece> = self.pieces_of(kind).collect();
        if variants.is_empty() {
            return Err(self.missing(kind));
        }
        Ok(variants[rng.below(variants.len())])
    }

    /// Première pièce de la sorte demandée.
    ///
    /// # Errors
    /// [`PopulateError::MissingPiece`].
    pub fn first(&self, kind: PieceKind) -> Result<&KitPiece, PopulateError> {
        self.pieces_of(kind)
            .next()
            .ok_or_else(|| self.missing(kind))
    }

    /// Pièce par identifiant.
    #[must_use]
    pub fn by_id(&self, id: &str) -> Option<&KitPiece> {
        self.pieces.iter().find(|p| p.id == id)
    }

    fn missing(&self, kind: PieceKind) -> PopulateError {
        PopulateError::MissingPiece {
            kind: kind.name(),
            kit: self.name.clone(),
            available: self
                .pieces
                .iter()
                .map(|p| format!("{} ({})", p.id, p.kind.name()))
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
}

/// Dossier des modèles du kit par défaut (relatif aux assets).
pub const DEFAULT_KIT_DIR: &str = "models/kit";

/// Identifiants et sortes des pièces du kit par défaut.
const DEFAULT_PIECES: [(&str, PieceKind, [f32; 3]); 21] = [
    ("mur", PieceKind::Wall, [4.0, 3.0, 0.3]),
    ("mur_fenetre", PieceKind::WallWindow, [4.0, 3.0, 0.3]),
    ("mur_porte", PieceKind::WallDoor, [4.0, 3.0, 0.3]),
    ("toit_plat", PieceKind::RoofFlat, [1.0, 0.4, 1.0]),
    ("toit_pentu", PieceKind::RoofGable, [1.0, 1.0, 1.0]),
    ("route", PieceKind::Road, [1.0, 0.02, 1.0]),
    ("trottoir", PieceKind::Sidewalk, [1.0, 0.15, 1.0]),
    ("place", PieceKind::Plaza, [1.0, 0.16, 1.0]),
    ("parc", PieceKind::Park, [1.0, 0.16, 1.0]),
    ("sol", PieceKind::Ground, [1.0, 0.01, 1.0]),
    ("arbre", PieceKind::Tree, [3.2, 4.4, 3.2]),
    ("sapin", PieceKind::Tree, [3.0, 5.6, 3.0]),
    ("buisson", PieceKind::Bush, [1.4, 0.8, 1.4]),
    ("rocher", PieceKind::Rock, [1.6, 0.6, 1.6]),
    ("lampadaire", PieceKind::Lamp, [0.4, 4.2, 0.4]),
    ("banc", PieceKind::Bench, [1.6, 0.9, 0.5]),
    ("fontaine", PieceKind::Fountain, [6.4, 2.6, 6.4]),
    ("pnj", PieceKind::Npc, [0.5, 1.75, 0.3]),
    ("barriere", PieceKind::Barrier, [1.0, 1.0, 1.0]),
    ("mur_brique", PieceKind::Wall, [4.0, 3.0, 0.3]),
    ("mur_fenetre_brique", PieceKind::WallWindow, [4.0, 3.0, 0.3]),
];

/// Kit par défaut (modèles générés par [`default_kit_models`]).
#[must_use]
pub fn default_kit() -> Kit {
    Kit {
        version: KIT_VERSION,
        name: "ville_simple".to_owned(),
        grid: 4.0,
        floor_height: 3.0,
        wall_thickness: 0.3,
        pieces: DEFAULT_PIECES
            .iter()
            .map(|(id, kind, size)| KitPiece {
                id: (*id).to_owned(),
                kind: *kind,
                model: format!("{DEFAULT_KIT_DIR}/{id}.glb"),
                size: *size,
            })
            .collect(),
    }
}

const PLASTER: [f32; 4] = [0.86, 0.82, 0.74, 1.0];
const BRICK: [f32; 4] = [0.62, 0.3, 0.22, 1.0];
const GLASS: [f32; 4] = [0.16, 0.26, 0.36, 1.0];
const WHITE: [f32; 4] = [0.92, 0.92, 0.9, 1.0];
const WOOD: [f32; 4] = [0.42, 0.26, 0.14, 1.0];
const LEAF: [f32; 4] = [0.22, 0.48, 0.16, 1.0];
const PINE: [f32; 4] = [0.1, 0.32, 0.14, 1.0];
const STONE: [f32; 4] = [0.55, 0.55, 0.52, 1.0];

/// Dépassement et recul des languettes qui ferment la jointure de deux murs.
const TONGUE: f32 = 0.002;

/// Mur de 4 × 3 m, percé ou non d'une ouverture `(half, low, high)` : `x` de `-half` à `half`,
/// `y` de `low` à `high` (`low` nul : l'ouverture touche le sol).
///
/// Des pixels isolés montraient le noir derrière la façade. Deux précautions l'évitent :
/// - les faces partagent leurs coins, sans coin au milieu d'une arête voisine ;
/// - à la jointure de deux murs, large de quelques microns, une languette de la couleur du mur
///   dépasse derrière la façade, et les tranches, dans le noir, sont en retrait.
///
/// À l'angle d'un bâtiment, [`assemble_building`] avance les façades un peu plus loin que les
/// languettes : aucune ne perce la façade perpendiculaire.
fn wall(m: &mut MeshPart, opening: Option<(f32, f32, f32)>) {
    const X: f32 = 2.0;
    const Y: f32 = 3.0;
    const Z: f32 = 0.15;
    let door = opening.is_some_and(|(_, low, _)| low <= 0.0);
    for z in [-Z, Z] {
        let mut face = |corners: [(f32, f32); 4], z: f32| {
            m.polygon(&corners.map(|(x, y)| Vec3::new(x, y, z)), Vec3::Z * z);
        };
        // Façade ou arrière.
        let outer = [(-X, 0.0), (-X, Y), (X, Y), (X, 0.0)];
        if let Some((half, low, high)) = opening {
            let inner = [(-half, low), (-half, high), (half, high), (half, low)];
            // Trois côtés autour d'une porte, quatre autour d'une fenêtre.
            for k in 0..if door { 3 } else { 4 } {
                let next = (k + 1) % 4;
                face([outer[k], outer[next], inner[next], inner[k]], z);
            }
        } else {
            face(outer, z);
        }
        // Languettes : à gauche, à droite et en haut.
        let (far_x, far_y) = (X + TONGUE, Y + TONGUE);
        let (near_x, near_y) = (X - 0.02, Y - 0.02);
        for (min, max) in [
            ((-far_x, 0.0), (-near_x, far_y)),
            ((near_x, 0.0), (far_x, far_y)),
            ((-near_x, near_y), (near_x, far_y)),
        ] {
            let corners = [min, (max.0, min.1), max, (min.0, max.1)];
            face(corners, z - TONGUE * z.signum());
        }
    }
    // Tranche plate entre deux points de la façade.
    let mut edge = |(ax, ay): (f32, f32), (bx, by): (f32, f32), z: f32, out: Vec3| {
        let corners = [(ax, ay, -z), (bx, by, -z), (bx, by, z), (ax, ay, z)];
        m.polygon(&corners.map(Vec3::from), out);
    };
    // Loin sous les languettes : à 50 m, la profondeur ne sépare plus deux faces à 2 mm.
    let (x, y, z) = (X - TONGUE, Y - TONGUE, Z - 0.03);
    edge((-x, TONGUE), (-x, y), z, Vec3::NEG_X);
    edge((x, TONGUE), (x, y), z, Vec3::X);
    edge((-x, y), (x, y), z, Vec3::Y);
    // Le dessous d'un mur à porte repose au sol : personne ne le voit.
    if !door {
        edge((-x, TONGUE), (x, TONGUE), z, Vec3::NEG_Y);
    }
    if let Some((half, low, high)) = opening {
        edge((-half, low), (-half, high), Z, Vec3::X);
        edge((half, low), (half, high), Z, Vec3::NEG_X);
        edge((-half, high), (half, high), Z, Vec3::NEG_Y);
        if !door {
            edge((-half, low), (half, low), Z, Vec3::Y);
        }
    }
}

fn wall_model(color: [f32; 4], opening: Option<bool>) -> GlbBuilder {
    let mut b = GlbBuilder::new();
    let v = Vec3::new;
    let m = b.part("facade", color);
    match opening {
        None => wall(m, None),
        Some(true) => {
            // Porte.
            wall(m, Some((0.6, 0.0, 2.3)));
            b.part("porte", WOOD)
                .cuboid(v(-0.6, 0.0, -0.05), v(0.6, 2.3, 0.05));
        }
        Some(false) => {
            wall(m, Some((0.8, 1.0, 2.2)));
            let glass = b.part("vitre", GLASS);
            glass.roughness = 0.15;
            glass.metallic = 0.4;
            glass.cuboid(v(-0.8, 1.0, -0.04), v(0.8, 2.2, 0.04));
            // L'appui entre dans l'ouverture : son bord ne longe pas celui du mur.
            b.part("appui", WHITE)
                .cuboid(v(-0.9, 0.92, 0.02), v(0.9, 1.02, 0.27));
        }
    }
    b
}

fn slab(color: [f32; 4], height: f32) -> GlbBuilder {
    let mut b = GlbBuilder::new();
    b.part("dalle", color)
        .cuboid(Vec3::new(-0.5, 0.0, -0.5), Vec3::new(0.5, height, 0.5));
    b
}

/// Modèles du kit par défaut : `(chemin relatif aux assets, octets .glb)`.
#[must_use]
pub fn default_kit_models() -> Vec<(String, Vec<u8>)> {
    let v = Vec3::new;
    let mut out = Vec::new();
    for (id, _, _) in DEFAULT_PIECES {
        let b = match id {
            "mur" => wall_model(PLASTER, None),
            "mur_fenetre" => wall_model(PLASTER, Some(false)),
            "mur_porte" => wall_model(PLASTER, Some(true)),
            "mur_brique" => wall_model(BRICK, None),
            "mur_fenetre_brique" => wall_model(BRICK, Some(false)),
            "toit_plat" => slab([0.32, 0.32, 0.34, 1.0], 0.4),
            "toit_pentu" => {
                let mut b = GlbBuilder::new();
                let r = b.part("tuiles", [0.62, 0.26, 0.16, 1.0]);
                let (a, bb, c, d) = (
                    v(-0.5, 0.0, -0.5),
                    v(0.5, 0.0, -0.5),
                    v(0.5, 0.0, 0.5),
                    v(-0.5, 0.0, 0.5),
                );
                let (r0, r1) = (v(-0.5, 1.0, 0.0), v(0.5, 1.0, 0.0));
                r.polygon(&[a, bb, r1, r0], v(0.0, 0.5, -1.0));
                r.polygon(&[d, c, r1, r0], v(0.0, 0.5, 1.0));
                r.polygon(&[a, d, r0], v(-1.0, 0.0, 0.0));
                r.polygon(&[bb, c, r1], v(1.0, 0.0, 0.0));
                r.polygon(&[a, bb, c, d], v(0.0, -1.0, 0.0));
                b
            }
            "route" => slab([0.11, 0.11, 0.12, 1.0], 0.02),
            "trottoir" => slab([0.56, 0.55, 0.52, 1.0], 0.15),
            "place" => slab([0.72, 0.63, 0.5, 1.0], 0.16),
            "parc" => slab([0.27, 0.52, 0.2, 1.0], 0.16),
            "sol" => slab([0.36, 0.44, 0.26, 1.0], 0.01),
            "arbre" => {
                let mut b = GlbBuilder::new();
                b.part("tronc", WOOD).frustum(Vec3::ZERO, 0.2, 0.14, 2.2, 6);
                let f = b.part("feuillage", LEAF);
                f.frustum(v(0.0, 1.8, 0.0), 1.1, 1.6, 1.0, 8);
                f.frustum(v(0.0, 2.8, 0.0), 1.6, 0.5, 1.6, 8);
                b
            }
            "sapin" => {
                let mut b = GlbBuilder::new();
                b.part("tronc", WOOD)
                    .frustum(Vec3::ZERO, 0.18, 0.12, 1.4, 6);
                let f = b.part("aiguilles", PINE);
                f.frustum(v(0.0, 1.0, 0.0), 1.5, 0.0, 2.6, 8);
                f.frustum(v(0.0, 2.4, 0.0), 1.1, 0.0, 2.1, 8);
                f.frustum(v(0.0, 3.8, 0.0), 0.7, 0.0, 1.8, 8);
                b
            }
            "buisson" => {
                let mut b = GlbBuilder::new();
                b.part("feuilles", [0.2, 0.42, 0.14, 1.0])
                    .frustum(Vec3::ZERO, 0.7, 0.4, 0.8, 7);
                b
            }
            "rocher" => {
                let mut b = GlbBuilder::new();
                b.part("roche", STONE).frustum(Vec3::ZERO, 0.8, 0.3, 0.6, 5);
                b
            }
            "lampadaire" => {
                let mut b = GlbBuilder::new();
                b.part("mat", [0.15, 0.15, 0.16, 1.0])
                    .frustum(Vec3::ZERO, 0.08, 0.05, 4.0, 6);
                b.part("lampe", [1.0, 0.92, 0.6, 1.0])
                    .cuboid(v(-0.2, 3.95, -0.2), v(0.2, 4.2, 0.2));
                b
            }
            "banc" => {
                let mut b = GlbBuilder::new();
                let w = b.part("bois", WOOD);
                w.cuboid(v(-0.8, 0.42, -0.25), v(0.8, 0.5, 0.25));
                w.cuboid(v(-0.8, 0.5, 0.18), v(0.8, 0.9, 0.25));
                let f = b.part("pieds", [0.2, 0.2, 0.2, 1.0]);
                f.cuboid(v(-0.75, 0.0, -0.2), v(-0.65, 0.42, 0.2));
                f.cuboid(v(0.65, 0.0, -0.2), v(0.75, 0.42, 0.2));
                b
            }
            "fontaine" => {
                let mut b = GlbBuilder::new();
                let s = b.part("pierre", STONE);
                s.frustum(Vec3::ZERO, 3.2, 3.0, 0.6, 12);
                s.frustum(Vec3::ZERO, 0.3, 0.25, 2.2, 8);
                s.frustum(v(0.0, 2.2, 0.0), 0.6, 1.0, 0.35, 10);
                let w = b.part("eau", [0.2, 0.45, 0.75, 1.0]);
                w.roughness = 0.1;
                w.frustum(v(0.0, 0.05, 0.0), 2.85, 2.85, 0.5, 12);
                b
            }
            "pnj" => {
                let mut b = GlbBuilder::new();
                b.part("jambes", [0.25, 0.25, 0.3, 1.0])
                    .cuboid(v(-0.15, 0.0, -0.1), v(0.15, 0.85, 0.1));
                b.part("corps", [0.95, 0.95, 0.95, 1.0]).frustum(
                    v(0.0, 0.85, 0.0),
                    0.24,
                    0.2,
                    0.65,
                    8,
                );
                b.part("tete", [0.9, 0.72, 0.58, 1.0])
                    .cuboid(v(-0.12, 1.5, -0.12), v(0.12, 1.75, 0.12));
                b
            }
            "barriere" => {
                let mut b = GlbBuilder::new();
                b.part("rouge", [0.8, 0.1, 0.08, 1.0])
                    .cuboid(v(-0.5, 0.0, -0.5), v(0.5, 0.5, 0.5));
                b.part("blanc", WHITE)
                    .cuboid(v(-0.5, 0.5, -0.5), v(0.5, 1.0, 0.5));
                b
            }
            _ => continue,
        };
        out.push((format!("{DEFAULT_KIT_DIR}/{id}.glb"), b.to_glb(id)));
    }
    out
}

/// Côté d'un bâtiment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// +Z.
    North,
    /// −Z.
    South,
    /// +X.
    East,
    /// −X.
    West,
}

impl Side {
    /// Les quatre côtés.
    pub const ALL: [Self; 4] = [Self::North, Self::South, Self::East, Self::West];

    /// Lacet (degrés) qui tourne la face +Z d'une pièce vers ce côté.
    #[must_use]
    pub fn yaw_degrees(self) -> f32 {
        match self {
            Self::North => 0.0,
            Self::South => 180.0,
            Self::East => 90.0,
            Self::West => -90.0,
        }
    }

    /// Normale extérieure dans le plan XZ.
    #[must_use]
    pub fn normal(self) -> Vec2 {
        match self {
            Self::North => Vec2::Y,
            Self::South => -Vec2::Y,
            Self::East => Vec2::X,
            Self::West => -Vec2::X,
        }
    }
}

/// Style architectural : choix des pièces et des toits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Style {
    /// Immeubles à toit plat, beaucoup de fenêtres.
    Modern,
    /// Maisons basses à toit pentu.
    Village,
    /// Mélange (centre moderne, périphérie village).
    #[default]
    Mixed,
}

/// Plan d'un bâtiment (empreinte en cases de la grille du kit).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildingPlan {
    /// Centre `(x, z)`.
    pub center: Vec2,
    /// Cases `[x, z]`.
    pub cells: [u32; 2],
    /// Étages (≥ 1).
    pub floors: u32,
    /// Côté de la porte (face à la rue).
    pub door_side: Side,
    /// Toit pentu ?
    pub gable_roof: bool,
    /// Façade en brique ?
    pub brick: bool,
    /// Teinte de façade.
    pub tint: [f32; 4],
}

impl BuildingPlan {
    /// Demi-taille de l'empreinte `(x, z)` en mètres.
    #[must_use]
    pub fn half_extents(&self, kit: &Kit) -> Vec2 {
        Vec2::new(self.cells[0] as f32, self.cells[1] as f32) * kit.grid * 0.5
    }

    /// Hauteur totale sans le toit.
    #[must_use]
    pub fn height(&self, kit: &Kit) -> f32 {
        self.floors as f32 * kit.floor_height
    }
}

/// Une pièce posée dans le monde.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Placement {
    /// Identifiant de la pièce dans le kit.
    pub piece: String,
    /// Sorte.
    pub kind: PieceKind,
    /// Modèle `.glb`.
    pub model: String,
    /// Position (base de la pièce).
    pub translation: Vec3,
    /// Lacet en degrés.
    pub yaw_degrees: f32,
    /// Échelle.
    pub scale: Vec3,
    /// Teinte.
    pub tint: [f32; 4],
}

impl Placement {
    /// Pièce `piece` posée en `translation`, sans rotation ni échelle.
    #[must_use]
    pub fn new(piece: &KitPiece, translation: Vec3) -> Self {
        Self {
            piece: piece.id.clone(),
            kind: piece.kind,
            model: piece.model.clone(),
            translation,
            yaw_degrees: 0.0,
            scale: Vec3::ONE,
            tint: [1.0; 4],
        }
    }
}

/// Assemble un bâtiment par règles : murs sur le pourtour de chaque étage (porte au
/// milieu de la façade sur rue au rez-de-chaussée, fenêtres en alternance selon la
/// graine), puis le toit étiré sur l'empreinte.
///
/// # Errors
/// Pièce manquante dans le kit, ou bâtiment vide.
pub fn assemble_building(
    kit: &Kit,
    plan: &BuildingPlan,
    base_y: f32,
    rng: &mut Rng,
) -> Result<Vec<Placement>, PopulateError> {
    if plan.cells[0] == 0 || plan.cells[1] == 0 || plan.floors == 0 {
        return Err(PopulateError::InvalidParam(format!(
            "bâtiment vide : cases {:?}, étages {} (au moins 1 × 1 × 1)",
            plan.cells, plan.floors
        )));
    }
    let wall_kind = |kind: PieceKind| -> Result<&KitPiece, PopulateError> {
        // Variante brique si le kit en a une (identifiant contenant « brique »).
        let mut variants: Vec<&KitPiece> = kit.pieces_of(kind).collect();
        if variants.is_empty() {
            return Err(kit.missing(kind));
        }
        let brick: Vec<&KitPiece> = variants
            .iter()
            .copied()
            .filter(|p| p.id.contains("brique"))
            .collect();
        if plan.brick && !brick.is_empty() {
            variants = brick;
        } else if variants.len() > brick.len() {
            variants.retain(|p| !p.id.contains("brique"));
        }
        Ok(variants[0])
    };
    let wall = wall_kind(PieceKind::Wall)?;
    let window = wall_kind(PieceKind::WallWindow)?;
    let door = kit.first(PieceKind::WallDoor)?;
    let half = plan.half_extents(kit);
    // Les façades passent juste devant les languettes des murs perpendiculaires.
    let inset = kit.wall_thickness * 0.5 - 1.5 * TONGUE;
    let mut out = Vec::new();
    let window_rate = if plan.gable_roof { 0.5 } else { 0.8 };
    for floor in 0..plan.floors {
        let y = base_y + floor as f32 * kit.floor_height;
        for side in Side::ALL {
            let along_x = matches!(side, Side::North | Side::South);
            let n = if along_x {
                plan.cells[0]
            } else {
                plan.cells[1]
            };
            let door_at = n / 2;
            for k in 0..n {
                let offset = (k as f32 + 0.5) * kit.grid - n as f32 * kit.grid * 0.5;
                let piece = if floor == 0 && side == plan.door_side && k == door_at {
                    door
                } else if rng.chance(window_rate) {
                    window
                } else {
                    wall
                };
                let normal = side.normal();
                let edge = if along_x { half.y } else { half.x } - inset;
                let pos2 = plan.center
                    + normal * edge
                    + if along_x {
                        Vec2::new(offset, 0.0)
                    } else {
                        Vec2::new(0.0, offset)
                    };
                let mut p = Placement::new(piece, Vec3::new(pos2.x, y, pos2.y));
                p.yaw_degrees = side.yaw_degrees();
                p.tint = plan.tint;
                out.push(p);
            }
        }
    }
    let top = base_y + plan.height(kit);
    let size = half * 2.0;
    if plan.gable_roof {
        let roof = kit.first(PieceKind::RoofGable)?;
        let mut p = Placement::new(roof, Vec3::new(plan.center.x, top, plan.center.y));
        // Faîtage selon le grand côté.
        let height = (size.x.min(size.y) * 0.45).clamp(1.5, 5.0);
        if size.x >= size.y {
            p.scale = Vec3::new(size.x + 0.4, height, size.y + 0.4);
        } else {
            p.yaw_degrees = 90.0;
            p.scale = Vec3::new(size.y + 0.4, height, size.x + 0.4);
        }
        out.push(p);
    } else {
        let roof = kit.first(PieceKind::RoofFlat)?;
        let mut p = Placement::new(roof, Vec3::new(plan.center.x, top, plan.center.y));
        p.scale = Vec3::new(size.x + 0.2, 1.0, size.y + 0.2);
        out.push(p);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kit_roundtrips_and_reports_missing_pieces() {
        let kit = default_kit();
        let text = kit.to_json();
        assert!(text.contains("\"version\": 1"));
        let back = Kit::from_json(&text, "ville.sekit").unwrap();
        assert_eq!(back, kit);
        let err = Kit::from_json(&text.replace("\"version\": 1", "\"version\": 9"), "v.sekit")
            .unwrap_err();
        assert!(err.to_string().contains("version 9"), "{err}");
        let mut small = kit.clone();
        small.pieces.retain(|p| p.kind != PieceKind::WallDoor);
        let plan = BuildingPlan {
            center: Vec2::ZERO,
            cells: [3, 2],
            floors: 2,
            door_side: Side::South,
            gable_roof: false,
            brick: false,
            tint: [1.0; 4],
        };
        let err = assemble_building(&small, &plan, 0.0, &mut Rng::new(1)).unwrap_err();
        assert!(
            err.to_string().contains("wall_door") && err.to_string().contains("mur ("),
            "{err}"
        );
        assert_eq!(default_kit_models().len(), kit.pieces.len());
    }

    #[test]
    fn walls_have_no_crack() {
        // Un coin posé au milieu d'une arête voisine laisse passer des pixels du fond.
        for opening in [None, Some(false), Some(true)] {
            let wall = wall_model(PLASTER, opening);
            let part = &wall.parts[0];
            let at = |i: u32| Vec3::from(part.positions[i as usize]);
            let mut area = 0.0;
            for t in part.indices.chunks(3) {
                let normal = (at(t[1]) - at(t[0])).cross(at(t[2]) - at(t[0]));
                assert!(normal.dot(Vec3::from(part.normals[t[0] as usize])) > 0.0);
                if normal.z > 0.0 && at(t[0]).z == 0.15 {
                    area += normal.length() / 2.0;
                }
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    let (a, b) = (at(t[a]), at(t[b]));
                    // Derrière la façade, personne ne voit les languettes se croiser.
                    if a.z.abs() < 0.15 || b.z.abs() < 0.15 {
                        continue;
                    }
                    for p in part.positions.iter().map(|p| Vec3::from(*p)) {
                        let k = (p - a).dot(b - a) / a.distance_squared(b);
                        let off = p.distance(a + (b - a) * k);
                        assert!(
                            !(0.001..=0.999).contains(&k) || off > 1e-3,
                            "{opening:?} : {p} coupe l'arête {a} → {b}"
                        );
                    }
                }
            }
            let hole = match opening {
                None => 0.0,
                Some(true) => 1.2 * 2.3,
                Some(false) => 1.6 * 1.2,
            };
            // La languette passe derrière le mur voisin, posé à 4 m ou à 3 m.
            let reach = part.positions.iter().map(|p| Vec3::from(*p));
            let (min, max) = reach.fold((Vec3::MAX, Vec3::MIN), |(a, b), p| (a.min(p), b.max(p)));
            assert!(max.x - min.x > 4.001 && max.y - min.y > 3.001);
            assert!((area - (12.0 - hole)).abs() < 1e-3, "{opening:?} : {area}");
        }
    }

    #[test]
    fn building_has_walls_on_perimeter_one_door_and_a_roof() {
        let kit = default_kit();
        let plan = BuildingPlan {
            center: Vec2::new(10.0, 20.0),
            cells: [3, 2],
            floors: 3,
            door_side: Side::South,
            gable_roof: true,
            brick: true,
            tint: [1.0; 4],
        };
        let pieces = assemble_building(&kit, &plan, 0.15, &mut Rng::new(3)).unwrap();
        // Pourtour 2 × (3 + 2) = 10 murs par étage, 3 étages, + 1 toit.
        assert_eq!(pieces.len(), 31);
        let doors: Vec<&Placement> = pieces
            .iter()
            .filter(|p| p.kind == PieceKind::WallDoor)
            .collect();
        assert_eq!(doors.len(), 1);
        assert!(
            doors[0].translation.z < 20.0 - 3.5,
            "porte au sud : {:?}",
            doors[0].translation
        );
        assert_eq!(doors[0].yaw_degrees, 180.0);
        assert!(
            pieces
                .iter()
                .filter(|p| p.kind == PieceKind::Wall)
                .all(|p| p.piece == "mur_brique")
        );
        let roof = pieces.last().unwrap();
        assert_eq!(roof.kind, PieceKind::RoofGable);
        assert!((roof.translation.y - 9.15).abs() < 1e-4);
        // Tous les murs restent dans l'empreinte (12 × 8 m).
        for p in &pieces {
            assert!((p.translation.x - 10.0).abs() <= 6.0 && (p.translation.z - 20.0).abs() <= 4.0);
        }
    }
}
