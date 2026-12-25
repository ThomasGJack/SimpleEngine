//! Composants de la destruction et des corps mous. Tout l'état est ici : la simulation se
//! reconstruit à partir d'eux.

use glam::Vec3;
use se_ecs::component::Component;
use se_ecs::resource::Resource;
use se_ecs::{ComponentRegistry, EcsError};
use se_physics::ColliderShape3d;
use serde::{Deserialize, Serialize};

/// Par où un objet cassable tient au reste du décor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Anchors {
    /// Par le bas : mur posé sur sa fondation.
    #[default]
    Bottom,
    /// Par ses quatre bords : vitre dans son cadre, cloison entre deux murs.
    Edges,
    /// Par rien : tout tombe au premier choc qui casse. Toujours le cas d'un objet mobile.
    None,
}

/// Façon dont une matière se découpe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cut {
    /// Blocs : béton, pierre, brique, terre cuite.
    #[default]
    Blocks,
    /// Longs éclats qui partent du point d'impact, coupés par des cercles : verre.
    Radial,
    /// Échardes allongées dans le sens des fibres : bois.
    Splinters,
    /// Tronçons droits, le long de chaque axe : métal rompu.
    Slices([u8; 3]),
    /// Petits dés, tant de par carré de 5 cm : verre trempé. Au-delà du nombre de morceaux
    /// permis, un morceau est un paquet de dés encore serrés, qui s'égrène en tombant.
    Dice(u16),
}

/// Sens des fibres d'un bois, dans le repère de l'objet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Grain {
    /// Le long de X.
    X,
    /// Le long de Y.
    Y,
    /// Le long de Z.
    Z,
}

/// Façon dont une fissure court.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrackKind {
    /// Un plan qui coupe la pièce et monte depuis sa face tendue : poutre, planche, pied d'un
    /// mur.
    #[default]
    Line,
    /// Des rayons et des cercles autour du point touché : vitre, dalle.
    Star,
}

/// Aspect d'une fissure selon la matière.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrackLook {
    /// Béton, pierre, brique : trait qui zigzague entre les grains.
    #[default]
    Rough,
    /// Verre : rayons presque droits, reliés par des cercles.
    Clean,
    /// Bois : la fissure saute d'une fibre à l'autre et file le long du fil.
    Fibrous,
}

impl CrackLook {
    /// Aspect d'une famille de matériaux.
    #[must_use]
    pub fn of_family(family: &str) -> Self {
        match family {
            "glass" | "ice" | "polymer" => Self::Clean,
            "wood" => Self::Fibrous,
            _ => Self::Rough,
        }
    }
}

/// Fissure visible d'un objet encore d'un seul tenant.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fissure {
    /// Où elle est née, depuis le centre de la forme (repère de l'objet, m).
    pub at: Vec3,
    /// Sens de la charge qui l'a ouverte (repère de l'objet, normé) : la face tendue est de ce
    /// côté.
    pub push: Vec3,
    /// Longueur (m) atteinte autour de `at`.
    pub reach: f32,
    /// Part de l'épaisseur déjà coupée (0 à 1).
    pub depth: f32,
    /// Forme.
    #[serde(default)]
    pub kind: CrackKind,
}

/// Fissures visibles et usure d'un objet cassable encore entier. Une fissure naît au point le
/// plus chargé, s'allonge avec la charge et s'arrête quand la charge s'en va.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Fissures {
    /// Usure par les charges répétées (0 : neuf, 1 : rompu).
    pub wear: f32,
    /// Aspect, selon la matière.
    pub texture: CrackLook,
    /// Fissures, de la plus ancienne à la plus récente.
    pub cracks: Vec<Fissure>,
}

impl Cut {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Découpe d'une famille de matériaux (`metal` : `grid` tronçons).
    #[must_use]
    pub fn of_family(family: &str, grid: [u8; 3]) -> Self {
        match family {
            "glass" => Self::Radial,
            "wood" => Self::Splinters,
            "metal" => Self::Slices(grid),
            _ => Self::Blocks,
        }
    }
}

/// Élément porteur d'un bâtiment : poteau, poutre, dalle ou mur. Il porte son poids et celui
/// de ce qui repose sur lui ; quand il cède, l'effort passe à ses voisins. Il lui faut un
/// `Collider3d` en forme de boîte, un `RealMaterial` et un `Breakable`.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StructurePart {
    /// Armatures d'acier en long, en part de la section (béton armé : 0,005 à 0,03).
    pub rebar: f32,
    /// Armatures qui passent dans ses liaisons avec ses voisins, en part de la section ;
    /// absent : toutes, comme un béton coulé d'un seul tenant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tie: Option<f32>,
    /// Simplement posé sur ses voisins, sans scellement ni soudure.
    pub resting: bool,
    /// Charge répartie en plus de son poids (kg) : meubles, public, toiture.
    pub load: f32,
}

/// Joint abîmé d'un élément porteur.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crack {
    /// Place du joint (monde, m).
    pub at: Vec3,
    /// Part de raideur gardée ; 0 : rompu.
    pub soft: f32,
    /// Pli qui reste (rad).
    #[serde(default)]
    pub bend: Vec3,
}

/// Fissures et plis d'un élément porteur, gardés dans les sauvegardes.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StructureWear {
    /// Joints abîmés.
    pub cracks: Vec<Crack>,
    /// Boîte d'origine d'un élément plié : sa forme de collision suit ses plis.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub straight: Option<Straight>,
}

/// Élément avant qu'il plie.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Straight {
    /// Demi-tailles de la boîte (m).
    pub half: Vec3,
    /// Centre dans le repère de l'entité (m, à l'échelle).
    pub offset: Vec3,
    /// Modèle affiché.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Teinte.
    #[serde(default = "Rubble::white")]
    pub tint: [f32; 4],
}

/// Objet qui se brise quand un choc ou une charge dépasse la résistance de sa matière
/// (`RealMaterial`). Il lui faut un `Collider3d`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Breakable {
    /// Nombre de morceaux ; absent : d'après l'énergie du choc et la ténacité de la matière.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pieces: Option<u16>,
    /// Épaisseur des parois d'un objet creux (m) : caisse, vase. Absente : plein.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell: Option<f32>,
    /// Points d'attache.
    pub anchors: Anchors,
    /// Part de la résistance réelle de la matière : 1 = matière saine. Le feu, l'usure ou un
    /// réglage de jeu la baissent.
    pub strength: f32,
    /// Résistance à la flexion des joints (MPa), pour un mur maçonné : il cède au mortier
    /// bien avant la brique.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub joint: Option<f32>,
    /// Sens des fibres du bois ; absent : le long du plus grand côté.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grain: Option<Grain>,
    /// Graine de la découpe.
    pub seed: u32,
}

impl Default for Breakable {
    fn default() -> Self {
        Self {
            pieces: None,
            shell: None,
            anchors: Anchors::Bottom,
            strength: 1.0,
            joint: None,
            grain: None,
            seed: 1,
        }
    }
}

/// Objet brisé : de quoi recalculer ses morceaux, chez le serveur comme chez les clients.
/// Le `Transform3d` de l'entité reste celui de l'objet entier.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rubble {
    /// Forme de l'objet entier, à l'échelle.
    pub shape: ColliderShape3d,
    /// Centre de la forme dans le repère de l'entité (m, à l'échelle).
    #[serde(default)]
    pub offset: Vec3,
    /// Nombre de morceaux demandés.
    pub pieces: u16,
    /// Point d'impact dans le repère de la forme : les morceaux y sont plus petits.
    pub origin: [f32; 3],
    /// Graine.
    pub seed: u32,
    /// Épaisseur des parois d'un objet creux (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<f32>,
    /// Points d'attache.
    pub anchors: Anchors,
    /// Part de la résistance restante.
    pub strength: f32,
    /// Résistance des joints (MPa).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joint: Option<f32>,
    /// Densité (kg/m³).
    pub density: f32,
    /// Frottement.
    pub friction: f32,
    /// Tick où l'objet s'est brisé : les plus anciens débris partent les premiers.
    #[serde(default)]
    pub broken_at: u64,
    /// Teinte de l'objet entier.
    #[serde(default = "Rubble::white")]
    pub tint: [f32; 4],
    /// Modèle de l'objet entier, pour le réparer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// L'objet entier était un corps mobile.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub movable: bool,
    /// Découpe propre à la matière.
    #[serde(default, skip_serializing_if = "Cut::is_default")]
    pub cut: Cut,
    /// Sens des fibres du bois ; absent : le long du plus grand côté.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grain: Option<Grain>,
    /// Armatures, en part de la section : elles dépassent des cassures.
    #[serde(default, skip_serializing_if = "Rubble::is_plain")]
    pub rebar: f32,
}

impl Rubble {
    fn white() -> [f32; 4] {
        [1.0; 4]
    }

    #[allow(clippy::trivially_copy_pass_by_ref)]
    fn is_plain(rebar: &f32) -> bool {
        *rebar <= 0.0
    }
}

/// Lit une orientation. Un quaternion très loin de la longueur 1 fausserait le corps du morceau,
/// et avec lui tout le monde physique ; une lecture normale n'est pas touchée.
fn unit_rotation<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[f32; 4], D::Error> {
    let raw = <[f32; 4]>::deserialize(d)?;
    let q = glam::Quat::from_array(raw);
    if (q.length_squared() - 1.0).abs() < 1e-3 {
        return Ok(raw);
    }
    // En deux temps : le carré d'un nombre énorme déborde.
    let largest = raw.iter().fold(0.0_f32, |m, c| m.max(c.abs()));
    let q = glam::Quat::from_array(raw.map(|c| c / largest)).normalize();
    Ok(if q.is_finite() {
        q.to_array()
    } else {
        glam::Quat::IDENTITY.to_array()
    })
}

/// Morceau détaché.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LooseShard {
    /// Numéro du morceau.
    pub shard: u16,
    /// Centre de masse (monde, m). Loin du centre du monde, mesuré depuis
    /// [`se_ecs::local_origin`] de la position de l'objet, pour rester précis (phase 113).
    pub position: Vec3,
    /// Orientation (quaternion).
    #[serde(deserialize_with = "unit_rotation")]
    pub rotation: [f32; 4],
    /// Vitesse (m/s).
    #[serde(default)]
    pub velocity: Vec3,
    /// Rotation (rad/s).
    #[serde(default)]
    pub spin: Vec3,
    /// Immobile et endormi.
    #[serde(default)]
    pub resting: bool,
}

/// État des morceaux d'un [`Rubble`]. Un morceau absent des deux listes est encore en place.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct RubbleShards {
    /// Morceaux détachés, par numéro croissant.
    pub loose: Vec<LooseShard>,
    /// Morceaux retirés par le budget, par numéro croissant.
    pub gone: Vec<u16>,
}

impl RubbleShards {
    /// `true` si le morceau `i` est encore en place.
    #[must_use]
    pub fn held(&self, i: usize) -> bool {
        self.loose
            .binary_search_by_key(&i, |s| usize::from(s.shard))
            .is_err()
            && self
                .gone
                .binary_search_by_key(&i, |s| usize::from(*s))
                .is_err()
    }
}

/// Objet mou : se déforme selon la rigidité réelle de sa matière (`RealMaterial`) et reprend
/// sa forme. Remplace `RigidBody3d` et `Collider3d`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoftBody {
    /// Forme au repos, avant l'échelle.
    pub shape: ColliderShape3d,
    /// Cellules le long du plus grand côté (2 à 10).
    #[serde(default = "SoftBody::default_cells")]
    pub cells: u8,
    /// Module d'Young imposé (MPa) à la place de celui de la matière.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub young: Option<f32>,
    /// Coefficient de Poisson imposé (0 à 0,49).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poisson: Option<f32>,
    /// Densité imposée (kg/m³).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub density: Option<f32>,
    /// Frottement.
    #[serde(default = "SoftBody::default_friction")]
    pub friction: f32,
    /// Part de l'énergie de déformation perdue à chaque oscillation (0 à 1).
    #[serde(default = "SoftBody::default_damping")]
    pub damping: f32,
    /// Part de la rigidité réelle : 1 = matière saine.
    #[serde(default = "SoftBody::default_strength")]
    pub strength: f32,
    /// Points du dessous fixés à leur place.
    #[serde(default)]
    pub pinned: bool,
}

impl SoftBody {
    fn default_cells() -> u8 {
        4
    }
    fn default_friction() -> f32 {
        0.6
    }
    fn default_damping() -> f32 {
        0.1
    }
    fn default_strength() -> f32 {
        1.0
    }

    /// Corps mou de cette forme, réglages par défaut.
    #[must_use]
    pub fn new(shape: ColliderShape3d) -> Self {
        Self {
            shape,
            cells: Self::default_cells(),
            young: None,
            poisson: None,
            density: None,
            friction: Self::default_friction(),
            damping: Self::default_damping(),
            strength: Self::default_strength(),
            pinned: false,
        }
    }
}

/// Points d'un [`SoftBody`] (monde). Vide : au repos, à la place donnée par `Transform3d`.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct SoftShape {
    /// Positions (monde, m). Loin du centre du monde, mesurées depuis
    /// [`se_ecs::local_origin`] de la position de l'objet, pour rester précises (phase 113).
    pub points: Vec<Vec3>,
    /// Vitesses (m/s).
    pub velocities: Vec<Vec3>,
    /// Immobile.
    pub resting: bool,
}

/// Présente dans un monde miroir : les poses changent à chaque image, déjà lissées. L'affichage
/// ne les interpole pas entre deux ticks.
#[derive(Resource, Debug, Clone, Copy, Default)]
pub struct SmoothMotion;

/// Limites de la destruction dans la scène (une seule entité la porte ; sans elle, les
/// valeurs par défaut).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct DestructionSettings {
    /// Morceaux détachés gardés en même temps ; au-delà, les plus anciens au repos partent.
    pub max_debris: u32,
    /// Morceaux d'un objet au plus.
    pub max_pieces: u16,
    /// Débit réservé aux morceaux et aux corps mous, par joueur (Ko/s).
    pub network_kb: f32,
}

impl Default for DestructionSettings {
    fn default() -> Self {
        Self {
            max_debris: 800,
            max_pieces: 200,
            network_kb: 8.0,
        }
    }
}

/// Noms des composants envoyés aux clients. Les poses voyagent à part (voir [`crate::stream`]).
pub const REPLICATED: &[&str] = &[
    "Breakable",
    "Rubble",
    "SoftBody",
    "Material3d",
    "Fissures",
    "TestBench",
];

/// Enregistre les composants (sans effet s'ils le sont déjà).
///
/// # Errors
/// [`EcsError::DuplicateName`] si un autre composant porte l'un de ces noms.
pub fn register_destruction_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if registry.contains("Breakable") {
        return Ok(());
    }
    se_detail::register_detail_components(registry)?;
    registry.register::<Breakable>("Breakable")?;
    registry.register::<Rubble>("Rubble")?;
    registry.register::<RubbleShards>("RubbleShards")?;
    registry.register::<Fissures>("Fissures")?;
    registry.register::<crate::lab::TestBench>("TestBench")?;
    registry.register::<SoftBody>("SoftBody")?;
    registry.register::<SoftShape>("SoftShape")?;
    registry.register::<StructurePart>("StructurePart")?;
    registry.register::<StructureWear>("StructureWear")?;
    registry.register::<crate::step::Fallen>("Fallen")?;
    registry.register::<DestructionSettings>("DestructionSettings")
}
