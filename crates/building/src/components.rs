//! Composants ECS du monde modifiable. Tous sont sérialisables et enregistrés dans le
//! registre (scènes, MCP `get_component` / `set_component`, persistance).
//!
//! Chaque objet persistant porte un [`WorldObject`] (`uid` stable, indépendant des
//! `EntityId` qui peuvent changer d'un démarrage à l'autre) et **un** composant de nature :
//! [`BuildPiece`] (+ [`Door`] pour une porte), [`Furniture`], [`GroundEdit`], [`Plant`],
//! [`Tree`], [`Property`], [`Key`] ou [`Ledger`].

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::resource::Resource;
use se_ecs::{ComponentRegistry, EcsError};
use serde::{Deserialize, Serialize};

use crate::grid::Cell;

/// Identité persistante d'un objet du monde.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldObject {
    /// Identifiant stable (jamais réutilisé, conservé en base).
    pub uid: u64,
}

/// Type de pièce de construction modulaire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    /// Dalle au niveau 0, posée sur le terrain.
    Foundation,
    /// Plancher d'un étage (niveau ≥ 1), porté par des murs.
    Floor,
    /// Mur plein sur un bord de case.
    Wall,
    /// Mur avec porte (composant [`Door`]).
    Door,
    /// Mur avec fenêtre.
    Window,
    /// Toit (niveau ≥ 1), porté par des murs ; rien ne se construit dessus.
    Roof,
    /// Escalier dans le volume d'une case.
    Stairs,
}

impl PieceKind {
    /// Tous les types, dans l'ordre d'affichage.
    pub const ALL: [Self; 7] = [
        Self::Foundation,
        Self::Floor,
        Self::Wall,
        Self::Door,
        Self::Window,
        Self::Roof,
        Self::Stairs,
    ];

    /// Nom JSON (`foundation`, `wall`…).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Foundation => "foundation",
            Self::Floor => "floor",
            Self::Wall => "wall",
            Self::Door => "door",
            Self::Window => "window",
            Self::Roof => "roof",
            Self::Stairs => "stairs",
        }
    }

    /// Nom français avec article (« le mur »).
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Foundation => "la fondation",
            Self::Floor => "le sol",
            Self::Wall => "le mur",
            Self::Door => "la porte",
            Self::Window => "la fenêtre",
            Self::Roof => "le toit",
            Self::Stairs => "l'escalier",
        }
    }

    /// Pièce posée sur un bord de case (mur, porte, fenêtre).
    #[must_use]
    pub const fn is_edge(self) -> bool {
        matches!(self, Self::Wall | Self::Door | Self::Window)
    }

    /// Pièce qui couvre le dessus d'une case (fondation, sol, toit).
    #[must_use]
    pub const fn is_surface(self) -> bool {
        matches!(self, Self::Foundation | Self::Floor | Self::Roof)
    }

    /// Surface sur laquelle on marche et on construit (fondation, sol).
    #[must_use]
    pub const fn is_walkable(self) -> bool {
        matches!(self, Self::Foundation | Self::Floor)
    }
}

/// Pièce de construction posée sur la grande grille.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildPiece {
    /// Type.
    pub kind: PieceKind,
    /// Case `[x, niveau, z]`.
    pub cell: [i32; 3],
    /// Quarts de tour autour de Y (0 à 3) ; pour un mur, le côté de la case (0 = +Z,
    /// 1 = +X, 2 = −Z, 3 = −X).
    #[serde(default)]
    pub rotation: u8,
    /// Joueur qui l'a construite (« système » pour le serveur).
    #[serde(default)]
    pub builder: String,
}

impl BuildPiece {
    /// Case de la pièce.
    #[must_use]
    pub const fn cell(&self) -> Cell {
        Cell::from_array(self.cell)
    }
}

/// État d'une porte (sur une [`BuildPiece`] de type `door`).
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Door {
    /// Ouverte.
    #[serde(default)]
    pub open: bool,
    /// Verrouillée : seuls le propriétaire, les colocataires ayant le droit « ouvrir » et
    /// les porteurs d'une [`Key`] peuvent l'ouvrir ou la fermer.
    #[serde(default = "default_true")]
    pub locked: bool,
}

const fn default_true() -> bool {
    true
}

impl Default for Door {
    fn default() -> Self {
        Self {
            open: false,
            locked: true,
        }
    }
}

/// Meuble posé à l'intérieur d'une construction.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Furniture {
    /// Type (voir `catalog::FURNITURE`) : `bed`, `table`, `chair`…
    pub kind: String,
    /// Position du centre au sol (m) ; `y` = hauteur du sol porteur.
    pub position: [f32; 3],
    /// Rotation autour de Y (degrés).
    #[serde(default)]
    pub rotation: f32,
    /// Joueur qui l'a posé.
    #[serde(default)]
    pub owner: String,
}

/// Modification du sol (creuser si `depth > 0`, remblayer si `depth < 0`), rejouable sur
/// n'importe quel terrain via [`crate::GroundEditor`].
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GroundEdit {
    /// Centre X (m).
    pub x: f32,
    /// Centre Z (m).
    pub z: f32,
    /// Rayon (m).
    pub radius: f32,
    /// Profondeur au centre (m) ; négative = remblai.
    pub depth: f32,
}

/// Stade de croissance d'une plante.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlantStage {
    /// Graine tout juste semée.
    Seed,
    /// Pousse.
    Sprout,
    /// Mûre : récoltable.
    Mature,
}

impl PlantStage {
    /// Nom français.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Seed => "graine",
            Self::Sprout => "pousse",
            Self::Mature => "mûre",
        }
    }
}

/// Plante semée (croissance à pas fixe, déterministe : voir [`crate::advance_growth`]).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plant {
    /// Espèce (voir `catalog::PLANTS`).
    pub species: String,
    /// Position X (m).
    pub x: f32,
    /// Position Z (m).
    pub z: f32,
    /// Tick de l'horloge du monde ([`BuildClock`]) où elle a été semée.
    pub planted_at: u64,
    /// Stade actuel.
    pub stage: PlantStage,
    /// Joueur qui l'a semée.
    #[serde(default)]
    pub planter: String,
}

/// État d'un arbre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TreeState {
    /// Debout.
    Standing,
    /// Abattu : il reste une souche, qui repousse après un temps.
    Stump,
}

/// Arbre à abattre (points de vie → souche → repousse).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree {
    /// Espèce (voir `catalog::TREES`).
    pub species: String,
    /// Position X (m).
    pub x: f32,
    /// Position Z (m).
    pub z: f32,
    /// Points de vie restants.
    pub hp: u32,
    /// Points de vie d'un arbre debout.
    pub max_hp: u32,
    /// Debout ou souche.
    pub state: TreeState,
    /// Tick où il a été abattu (souche).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub felled_at: Option<u64>,
}

/// Droits d'un colocataire.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rights {
    /// Construire, démolir, creuser, planter, abattre.
    #[serde(default = "default_true")]
    pub build: bool,
    /// Poser, déplacer, ramasser des meubles.
    #[serde(default = "default_true")]
    pub furnish: bool,
    /// Ouvrir les portes verrouillées.
    #[serde(default = "default_true")]
    pub open: bool,
}

impl Default for Rights {
    fn default() -> Self {
        Self::ALL
    }
}

impl Rights {
    /// Tous les droits.
    pub const ALL: Self = Self {
        build: true,
        furnish: true,
        open: true,
    };

    /// Liste française (« construire, meubler, ouvrir »).
    #[must_use]
    pub fn describe(self) -> String {
        let mut out = Vec::new();
        if self.build {
            out.push("construire");
        }
        if self.furnish {
            out.push("meubler");
        }
        if self.open {
            out.push("ouvrir");
        }
        if out.is_empty() {
            "aucun droit".to_owned()
        } else {
            out.join(", ")
        }
    }
}

/// Colocataire d'une propriété.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Roommate {
    /// Nom du joueur.
    pub name: String,
    /// Ses droits.
    #[serde(default)]
    pub rights: Rights,
}

/// Propriété (parcelle) : rectangle de cases de la grande grille, avec propriétaire et
/// colocataires. Tout ce qui est construit dedans lui appartient.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Property {
    /// Nom affiché.
    pub name: String,
    /// Propriétaire ; `None` = parcelle libre (un joueur peut la prendre).
    #[serde(default)]
    pub owner: Option<String>,
    /// Colocataires.
    #[serde(default)]
    pub roommates: Vec<Roommate>,
    /// Première case `[x, z]` (incluse).
    pub min: [i32; 2],
    /// Dernière case `[x, z]` (incluse).
    pub max: [i32; 2],
}

impl Property {
    /// Vrai si la case `(x, z)` est dans la parcelle.
    #[must_use]
    pub const fn contains(&self, x: i32, z: i32) -> bool {
        x >= self.min[0] && x <= self.max[0] && z >= self.min[1] && z <= self.max[1]
    }

    /// Colocataire `name`, s'il existe.
    #[must_use]
    pub fn roommate(&self, name: &str) -> Option<&Roommate> {
        self.roommates.iter().find(|r| r.name == name)
    }

    /// « Bob (construire, meubler), Carole (ouvrir) » ou « aucun ».
    #[must_use]
    pub fn describe_roommates(&self) -> String {
        if self.roommates.is_empty() {
            return "aucun".to_owned();
        }
        self.roommates
            .iter()
            .map(|r| format!("{} ({})", r.name, r.rights.describe()))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// Clé : jeton qui ouvre une porte verrouillée, détenu par un joueur.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Key {
    /// `uid` de la porte.
    pub door: u64,
    /// Joueur qui la détient.
    pub holder: String,
}

/// Comptes de matériaux des joueurs (bois, pierre, récoltes), utilisés quand le coût en
/// ressources est activé ([`BuildRules::costs`]). Un seul objet par monde.
#[derive(Component, Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ledger {
    /// Joueur → matériau → quantité.
    #[serde(default)]
    pub accounts: BTreeMap<String, BTreeMap<String, u32>>,
}

impl Ledger {
    /// Quantité de `item` détenue par `who`.
    #[must_use]
    pub fn amount(&self, who: &str, item: &str) -> u32 {
        self.accounts
            .get(who)
            .and_then(|a| a.get(item))
            .copied()
            .unwrap_or(0)
    }
}

/// Horloge du monde modifiable (ticks), persistée : la croissance des plantes et la
/// repousse des arbres continuent au même point après un redémarrage.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BuildClock {
    /// Ticks écoulés depuis la création du monde.
    pub tick: u64,
}

/// Règles du monde modifiable (ressource ECS).
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildRules {
    /// Construire et meubler coûte des matériaux (bois, pierre) pris dans le [`Ledger`].
    pub costs: bool,
    /// Les joueurs peuvent construire hors de toute parcelle.
    pub allow_wild_build: bool,
    /// Dégâts d'un coup de hache (décidés par le serveur, jamais par le client).
    pub chop_damage: u32,
    /// Rayon maximal d'un trou (m).
    pub max_dig_radius: f32,
    /// Profondeur maximale d'un trou ou d'un remblai (m).
    pub max_dig_depth: f32,
    /// Part du coût rendue à la démolition (%).
    pub refund_percent: u32,
}

impl Default for BuildRules {
    fn default() -> Self {
        Self {
            costs: false,
            allow_wild_build: false,
            chop_damage: 25,
            max_dig_radius: 4.0,
            max_dig_depth: 2.0,
            refund_percent: 50,
        }
    }
}

/// Noms des composants dans le registre.
pub const COMPONENT_NAMES: [&str; 10] = [
    "WorldObject",
    "BuildPiece",
    "Door",
    "Furniture",
    "GroundEdit",
    "Plant",
    "Tree",
    "Property",
    "Key",
    "Ledger",
];

/// Enregistre les composants du monde modifiable (sans erreur s'ils le sont déjà).
///
/// # Errors
/// [`EcsError`] si un autre composant porte déjà l'un de ces noms.
pub fn register_building_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("WorldObject") {
        return Ok(());
    }
    registry.register::<WorldObject>("WorldObject")?;
    registry.register::<BuildPiece>("BuildPiece")?;
    registry.register::<Door>("Door")?;
    registry.register::<Furniture>("Furniture")?;
    registry.register::<GroundEdit>("GroundEdit")?;
    registry.register::<Plant>("Plant")?;
    registry.register::<Tree>("Tree")?;
    registry.register::<Property>("Property")?;
    registry.register::<Key>("Key")?;
    registry.register::<Ledger>("Ledger")
}
