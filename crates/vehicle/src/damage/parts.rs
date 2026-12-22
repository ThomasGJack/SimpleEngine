//! Pièces d'une carrosserie : leurs noms dans un modèle, leur place et leur charnière.
//!
//! Un modèle venu de Blender nomme ses objets (`door_fl`, `capot`…, voir la page de wiki
//! « Des voitures qui se déforment »). Un modèle d'un seul bloc n'a que sa caisse.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;

use glam::{Mat4, Quat, Vec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Une pièce. L'ordre donne son bit dans [`Parts`] : ne rien intercaler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[allow(missing_docs)]
pub enum Role {
    Body,
    Hood,
    Trunk,
    DoorFl,
    DoorFr,
    DoorRl,
    DoorRr,
    BumperFront,
    BumperRear,
    FenderFl,
    FenderFr,
    FenderRl,
    FenderRr,
    WheelFl,
    WheelFr,
    WheelRl,
    WheelRr,
    Windshield,
    RearWindow,
    WindowFl,
    WindowFr,
    WindowRl,
    WindowRr,
    HeadlightL,
    HeadlightR,
    TaillightL,
    TaillightR,
    MirrorL,
    MirrorR,
    Spoiler,
    Interior,
    Engine,
}

impl Role {
    /// Toutes les pièces, dans l'ordre de leurs bits.
    pub const ALL: [Self; 32] = [
        Self::Body,
        Self::Hood,
        Self::Trunk,
        Self::DoorFl,
        Self::DoorFr,
        Self::DoorRl,
        Self::DoorRr,
        Self::BumperFront,
        Self::BumperRear,
        Self::FenderFl,
        Self::FenderFr,
        Self::FenderRl,
        Self::FenderRr,
        Self::WheelFl,
        Self::WheelFr,
        Self::WheelRl,
        Self::WheelRr,
        Self::Windshield,
        Self::RearWindow,
        Self::WindowFl,
        Self::WindowFr,
        Self::WindowRl,
        Self::WindowRr,
        Self::HeadlightL,
        Self::HeadlightR,
        Self::TaillightL,
        Self::TaillightR,
        Self::MirrorL,
        Self::MirrorR,
        Self::Spoiler,
        Self::Interior,
        Self::Engine,
    ];
    /// Les quatre roues, dans l'ordre de la physique.
    pub const WHEELS: [Self; 4] = [Self::WheelFl, Self::WheelFr, Self::WheelRl, Self::WheelRr];

    /// Nom anglais, celui des fichiers et des outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        const NAMES: [&str; 32] = [
            "body",
            "hood",
            "trunk",
            "door_fl",
            "door_fr",
            "door_rl",
            "door_rr",
            "bumper_front",
            "bumper_rear",
            "fender_fl",
            "fender_fr",
            "fender_rl",
            "fender_rr",
            "wheel_fl",
            "wheel_fr",
            "wheel_rl",
            "wheel_rr",
            "windshield",
            "rear_window",
            "window_fl",
            "window_fr",
            "window_rl",
            "window_rr",
            "headlight_l",
            "headlight_r",
            "taillight_l",
            "taillight_r",
            "mirror_l",
            "mirror_r",
            "spoiler",
            "interior",
            "engine",
        ];
        NAMES[self as usize]
    }

    /// Rang de la roue (0 à 3).
    #[must_use]
    pub fn wheel(self) -> Option<usize> {
        Self::WHEELS.iter().position(|w| *w == self)
    }

    /// Vitre.
    #[must_use]
    pub fn is_glass(self) -> bool {
        (Self::Windshield..=Self::WindowRr).contains(&self)
    }

    /// Phare ou feu.
    #[must_use]
    pub fn is_light(self) -> bool {
        (Self::HeadlightL..=Self::TaillightR).contains(&self)
    }

    /// Portière.
    #[must_use]
    pub fn is_door(self) -> bool {
        (Self::DoorFl..=Self::DoorRr).contains(&self)
    }

    /// Pièce qui peut pendre avant de tomber.
    #[must_use]
    pub fn hangs(self) -> bool {
        (Self::Hood..=Self::FenderRr).contains(&self) || self == Self::Spoiler
    }

    /// Pièce qui porte celle-ci : elle la suit, et l'emmène si elle tombe.
    #[must_use]
    pub fn carrier(self) -> Option<Self> {
        match self {
            Self::WindowFl | Self::MirrorL => Some(Self::DoorFl),
            Self::WindowFr | Self::MirrorR => Some(Self::DoorFr),
            Self::WindowRl => Some(Self::DoorRl),
            Self::WindowRr => Some(Self::DoorRr),
            _ => None,
        }
    }
}

/// Ensemble de pièces (un bit par [`Role`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(from = "Vec<Role>", into = "Vec<Role>")]
pub struct Parts(pub u32);

impl From<Vec<Role>> for Parts {
    fn from(roles: Vec<Role>) -> Self {
        Self(roles.into_iter().fold(0, |bits, r| bits | 1 << r as u32))
    }
}

impl From<Parts> for Vec<Role> {
    fn from(parts: Parts) -> Self {
        parts.iter().collect()
    }
}

impl Parts {
    /// Aucune pièce.
    pub const NONE: Self = Self(0);

    /// `role` en fait partie.
    #[must_use]
    pub fn has(self, role: Role) -> bool {
        self.0 >> role as u32 & 1 != 0
    }

    /// Ajoute `role` ; `true` si elle n'y était pas.
    pub fn add(&mut self, role: Role) -> bool {
        let new = !self.has(role);
        self.0 |= 1 << role as u32;
        new
    }

    /// Retire `role`.
    pub fn remove(&mut self, role: Role) {
        self.0 &= !(1 << role as u32);
    }

    /// Aucune pièce dedans.
    #[must_use]
    pub fn is_none(&self) -> bool {
        self.0 == 0
    }

    /// Pièces, dans l'ordre.
    pub fn iter(self) -> impl Iterator<Item = Role> {
        Role::ALL.into_iter().filter(move |r| self.has(*r))
    }
}

/// Ce que dit le nom d'un objet du modèle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    /// Une pièce.
    One(Role),
    /// Moyeu ou étrier de la roue : braque sans tourner.
    Hub(usize),
    /// Plusieurs pièces du même genre dans un seul objet, à séparer par la place.
    Several(Group),
}

/// Genre de pièces regroupées dans un objet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Group {
    Doors,
    Bumpers,
    Fenders,
    Wheels,
    Glass,
    Headlights,
    Taillights,
    Mirrors,
}

impl Group {
    /// Pièce de ce genre qui se trouve en `at`, sur une voiture dont la caisse va de `low` à
    /// `high`.
    #[must_use]
    pub fn at(self, at: Vec3, (low, high): (Vec3, Vec3)) -> Role {
        let middle = (low + high) * 0.5;
        let half = ((high - low) * 0.5).max(Vec3::splat(0.01));
        let p = (at - middle) / half;
        let corner = usize::from(p.x > 0.0) + 2 * usize::from(p.z > 0.0);
        let side = usize::from(p.x > 0.0);
        match self {
            Self::Doors => {
                [Role::DoorFl, Role::DoorFr, Role::DoorRl, Role::DoorRr][
                    // Milieu de l'habitacle : un peu derrière le milieu de la voiture.
                    side + 2 * usize::from(p.z > 0.12)]
            }
            Self::Bumpers => [Role::BumperFront, Role::BumperRear][usize::from(p.z > 0.0)],
            Self::Fenders => [
                Role::FenderFl,
                Role::FenderFr,
                Role::FenderRl,
                Role::FenderRr,
            ][corner],
            Self::Wheels => Role::WHEELS[corner],
            Self::Glass if p.x.abs() < 0.3 => {
                [Role::Windshield, Role::RearWindow][usize::from(p.z > 0.1)]
            }
            Self::Glass => [
                Role::WindowFl,
                Role::WindowFr,
                Role::WindowRl,
                Role::WindowRr,
            ][side + 2 * usize::from(p.z > 0.12)],
            Self::Headlights => [Role::HeadlightL, Role::HeadlightR][side],
            Self::Taillights => [Role::TaillightL, Role::TaillightR][side],
            Self::Mirrors => [Role::MirrorL, Role::MirrorR][side],
        }
    }

    /// Pièces de ce genre.
    #[must_use]
    pub fn roles(self) -> &'static [Role] {
        use Role as R;
        match self {
            Self::Doors => &[R::DoorFl, R::DoorFr, R::DoorRl, R::DoorRr],
            Self::Bumpers => &[R::BumperFront, R::BumperRear],
            Self::Fenders => &[R::FenderFl, R::FenderFr, R::FenderRl, R::FenderRr],
            Self::Wheels => &R::WHEELS,
            Self::Glass => &[
                R::Windshield,
                R::RearWindow,
                R::WindowFl,
                R::WindowFr,
                R::WindowRl,
                R::WindowRr,
            ],
            Self::Headlights => &[R::HeadlightL, R::HeadlightR],
            Self::Taillights => &[R::TaillightL, R::TaillightR],
            Self::Mirrors => &[R::MirrorL, R::MirrorR],
        }
    }
}

/// Début d'un nom et ce qu'il désigne. Les plus longs d'abord.
const WORDS: &[(&str, What)] = {
    use What::{Hub, Only, Pair};
    &[
        ("rear_window", Only(Role::RearWindow)),
        ("rearwindow", Only(Role::RearWindow)),
        ("rear_glass", Only(Role::RearWindow)),
        ("vitre_arriere", Only(Role::RearWindow)),
        ("lunette", Only(Role::RearWindow)),
        ("windshield", Only(Role::Windshield)),
        ("windscreen", Only(Role::Windshield)),
        ("pare_brise", Only(Role::Windshield)),
        ("parebrise", Only(Role::Windshield)),
        ("carrosserie", Only(Role::Body)),
        ("chassis", Only(Role::Body)),
        ("caisse", Only(Role::Body)),
        ("body", Only(Role::Body)),
        ("bonnet", Only(Role::Hood)),
        ("capot", Only(Role::Hood)),
        ("hood", Only(Role::Hood)),
        ("tailgate", Only(Role::Trunk)),
        ("coffre", Only(Role::Trunk)),
        ("hayon", Only(Role::Trunk)),
        ("trunk", Only(Role::Trunk)),
        ("spoiler", Only(Role::Spoiler)),
        ("aileron", Only(Role::Spoiler)),
        ("interieur", Only(Role::Interior)),
        ("habitacle", Only(Role::Interior)),
        ("interior", Only(Role::Interior)),
        ("moteur", Only(Role::Engine)),
        ("engine", Only(Role::Engine)),
        ("portieres", Pair(Group::Doors)),
        ("portiere", Pair(Group::Doors)),
        ("portes", Pair(Group::Doors)),
        ("porte", Pair(Group::Doors)),
        ("doors", Pair(Group::Doors)),
        ("door", Pair(Group::Doors)),
        ("pare_chocs", Pair(Group::Bumpers)),
        ("parechocs", Pair(Group::Bumpers)),
        ("bumpers", Pair(Group::Bumpers)),
        ("bumper", Pair(Group::Bumpers)),
        ("ailes", Pair(Group::Fenders)),
        ("aile", Pair(Group::Fenders)),
        ("fenders", Pair(Group::Fenders)),
        ("fender", Pair(Group::Fenders)),
        ("etriers", Hub),
        ("etrier", Hub),
        ("moyeu", Hub),
        ("caliper", Hub),
        ("hub", Hub),
        ("roues", Pair(Group::Wheels)),
        ("roue", Pair(Group::Wheels)),
        ("wheels", Pair(Group::Wheels)),
        ("wheel", Pair(Group::Wheels)),
        ("vitres", Pair(Group::Glass)),
        ("vitre", Pair(Group::Glass)),
        ("windows", Pair(Group::Glass)),
        ("window", Pair(Group::Glass)),
        ("glass", Pair(Group::Glass)),
        ("feux_arriere", Pair(Group::Taillights)),
        ("feu_arriere", Pair(Group::Taillights)),
        ("feux", Pair(Group::Taillights)),
        ("feu", Pair(Group::Taillights)),
        ("taillights", Pair(Group::Taillights)),
        ("taillight", Pair(Group::Taillights)),
        ("phares", Pair(Group::Headlights)),
        ("phare", Pair(Group::Headlights)),
        ("headlights", Pair(Group::Headlights)),
        ("headlight", Pair(Group::Headlights)),
        ("retroviseurs", Pair(Group::Mirrors)),
        ("retroviseur", Pair(Group::Mirrors)),
        ("retros", Pair(Group::Mirrors)),
        ("retro", Pair(Group::Mirrors)),
        ("mirrors", Pair(Group::Mirrors)),
        ("mirror", Pair(Group::Mirrors)),
    ]
};

#[derive(Clone, Copy)]
enum What {
    Only(Role),
    Pair(Group),
    Hub,
}

/// Côtés dits par la fin d'un nom : (avant, arrière, gauche, droite).
pub(super) fn sides(rest: &str) -> (bool, bool, bool, bool) {
    let mut found = (false, false, false, false);
    for word in rest.split('_') {
        let (front, rear, left, right) = match word {
            "fl" | "lf" | "avg" | "ag" => (true, false, true, false),
            "fr" | "rf" | "avd" | "ad" => (true, false, false, true),
            "rl" | "bl" | "arg" => (false, true, true, false),
            "rr" | "br" | "ard" => (false, true, false, true),
            "front" | "av" | "avant" | "f" => (true, false, false, false),
            "rear" | "ar" | "arriere" | "back" => (false, true, false, false),
            "l" | "g" | "left" | "gauche" => (false, false, true, false),
            "r" | "d" | "right" | "droit" | "droite" => (false, false, false, true),
            _ => continue,
        };
        found.0 |= front;
        found.1 |= rear;
        found.2 |= left;
        found.3 |= right;
    }
    found
}

/// Nom en minuscules, sans accent, mots séparés par « _ ».
pub(super) fn plain(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'à' | 'â' => 'a',
            'ô' => 'o',
            'î' | 'ï' => 'i',
            ' ' | '-' => '_',
            c => c,
        })
        .collect()
}

/// Pièce désignée par le nom d'un objet ; `None` : un nom inconnu, qui suit la caisse.
#[must_use]
pub fn named(name: &str) -> Option<Named> {
    let own = name.split('.').next().unwrap_or(name);
    let text = plain(own);
    let (rest, what) = WORDS.iter().find_map(|(word, what)| {
        let rest = text.strip_prefix(word)?;
        (rest.is_empty() || rest.starts_with(['_', '0', '1', '2', '3', '4']))
            .then_some((rest, *what))
    })?;
    let (front, rear, left, right) = sides(rest);
    let corner =
        (front != rear && left != right).then(|| usize::from(right) + 2 * usize::from(rear));
    let pick = |roles: &'static [Role]| match roles.len() {
        4 => corner.map(|i| roles[i]),
        // Vitres : pare-brise et lunette d'abord.
        6 => corner.map(|i| roles[i + 2]).or(match (front, rear) {
            (true, false) if !left && !right => Some(roles[0]),
            (false, true) if !left && !right => Some(roles[1]),
            _ => None,
        }),
        _ if std::ptr::eq(roles, Group::Bumpers.roles()) => {
            (front != rear).then(|| roles[usize::from(rear)])
        }
        _ => (left != right).then(|| roles[usize::from(right)]),
    };
    Some(match what {
        What::Only(role) => Named::One(role),
        What::Pair(group) => pick(group.roles()).map_or(Named::Several(group), Named::One),
        What::Hub => Named::Hub(corner?),
    })
}

/// Place d'une pièce dans le repère du modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// Coin bas de sa boîte.
    pub low: Vec3,
    /// Coin haut.
    pub high: Vec3,
    /// Charnière ou axe, s'il vient du modèle.
    pub pivot: Option<Vec3>,
}

impl Place {
    /// Centre de sa boîte.
    #[must_use]
    pub fn center(&self) -> Vec3 {
        (self.low + self.high) * 0.5
    }

    fn cover(&mut self, other: &Self) {
        self.low = self.low.min(other.low);
        self.high = self.high.max(other.high);
        self.pivot = self.pivot.or(other.pivot);
    }
}

/// Hélice ou rotor d'un modèle.
#[derive(Debug, Clone, PartialEq)]
pub struct Blades {
    /// Nom de son objet.
    pub name: String,
    /// Moyeu : l'origine de l'objet, sinon le milieu de sa boîte.
    pub center: Vec3,
    /// Axe de rotation.
    pub axis: Vec3,
    /// Rayon (m).
    pub radius: f32,
}

/// Axe d'une hélice ou d'un rotor d'après le nom de son objet ; `None` pour un autre objet.
#[must_use]
pub fn blade_axis(name: &str) -> Option<Vec3> {
    let text = plain(name.split('.').next().unwrap_or(name));
    let word = |w: &str| {
        text.strip_prefix(w)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['_', '1', '2', '3', '4']))
    };
    let is = |words: &[&str]| words.iter().any(|w| word(w));
    let tail = (text.split('_')).any(|w| matches!(w, "queue" | "tail" | "anticouple"));
    if is(&["rotor", "rotors", "pales", "blades"]) || (tail && text.contains("rotor")) {
        return Some(if tail { Vec3::X } else { Vec3::Y });
    }
    is(&["helice", "helices", "propeller", "propellers", "prop"]).then_some(Vec3::Z)
}

/// Pièces d'un modèle et leur place.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Layout {
    /// Pièces nommées par le modèle.
    pub places: BTreeMap<Role, Place>,
    /// Hélices et rotors.
    pub blades: Vec<Blades>,
}

/// Place habituelle d'une pièce : boîte en parts de la demi-taille de la voiture (−1 à 1).
fn usual(role: Role) -> ([f32; 3], [f32; 3]) {
    use Role as R;
    match role {
        R::Body | R::Interior => ([-1.0; 3], [1.0; 3]),
        R::Hood => ([-0.8, -0.1, -0.95], [0.8, 0.15, -0.35]),
        R::Trunk => ([-0.75, 0.0, 0.65], [0.75, 0.3, 0.97]),
        R::DoorFl => ([-1.0, -0.75, -0.35], [-0.88, 0.1, 0.12]),
        R::DoorFr => ([0.88, -0.75, -0.35], [1.0, 0.1, 0.12]),
        R::DoorRl => ([-1.0, -0.75, 0.12], [-0.88, 0.1, 0.5]),
        R::DoorRr => ([0.88, -0.75, 0.12], [1.0, 0.1, 0.5]),
        R::BumperFront => ([-0.95, -0.85, -1.0], [0.95, -0.4, -0.9]),
        R::BumperRear => ([-0.95, -0.85, 0.9], [0.95, -0.4, 1.0]),
        R::FenderFl => ([-1.0, -0.7, -0.9], [-0.85, 0.05, -0.35]),
        R::FenderFr => ([0.85, -0.7, -0.9], [1.0, 0.05, -0.35]),
        R::FenderRl => ([-1.0, -0.7, 0.45], [-0.85, 0.1, 0.9]),
        R::FenderRr => ([0.85, -0.7, 0.45], [1.0, 0.1, 0.9]),
        R::WheelFl => ([-1.0, -1.0, -0.77], [-0.78, -0.4, -0.46]),
        R::WheelFr => ([0.78, -1.0, -0.77], [1.0, -0.4, -0.46]),
        R::WheelRl => ([-1.0, -1.0, 0.46], [-0.78, -0.4, 0.77]),
        R::WheelRr => ([0.78, -1.0, 0.46], [1.0, -0.4, 0.77]),
        R::Windshield => ([-0.75, 0.15, -0.4], [0.75, 0.9, -0.05]),
        R::RearWindow => ([-0.7, 0.2, 0.45], [0.7, 0.9, 0.7]),
        R::WindowFl => ([-0.95, 0.15, -0.25], [-0.8, 0.85, 0.12]),
        R::WindowFr => ([0.8, 0.15, -0.25], [0.95, 0.85, 0.12]),
        R::WindowRl => ([-0.95, 0.15, 0.12], [-0.8, 0.85, 0.45]),
        R::WindowRr => ([0.8, 0.15, 0.12], [0.95, 0.85, 0.45]),
        R::HeadlightL => ([-0.95, -0.3, -1.0], [-0.55, -0.05, -0.9]),
        R::HeadlightR => ([0.55, -0.3, -1.0], [0.95, -0.05, -0.9]),
        R::TaillightL => ([-0.95, -0.2, 0.9], [-0.6, 0.1, 1.0]),
        R::TaillightR => ([0.6, -0.2, 0.9], [0.95, 0.1, 1.0]),
        R::MirrorL => ([-1.1, 0.1, -0.3], [-0.95, 0.35, -0.2]),
        R::MirrorR => ([0.95, 0.1, -0.3], [1.1, 0.35, -0.2]),
        R::Spoiler => ([-0.8, 0.3, 0.8], [0.8, 0.5, 1.0]),
        R::Engine => ([-0.5, -0.6, -0.8], [0.5, 0.0, -0.45]),
    }
}

/// Place de `role` sur une voiture dont la caisse va de `low` à `high`.
#[must_use]
pub fn usual_place(role: Role, low: Vec3, high: Vec3) -> Place {
    let (middle, half) = ((low + high) * 0.5, (high - low) * 0.5);
    let (a, b) = usual(role);
    Place {
        low: middle + half * Vec3::from(a),
        high: middle + half * Vec3::from(b),
        pivot: None,
    }
}

impl Layout {
    /// Pièces d'un `.glb`, d'après les noms et les boîtes de son en-tête : ni sommet ni
    /// texture n'est lu. `None` si le fichier est illisible.
    #[must_use]
    pub fn of_glb(bytes: &[u8]) -> Option<Self> {
        let size = u32::from_le_bytes(bytes.get(12..16)?.try_into().ok()?) as usize;
        let doc: Value = serde_json::from_slice(bytes.get(20..20 + size)?).ok()?;
        let list = |key: &str| doc[key].as_array().map_or(&[][..], Vec::as_slice);
        let (nodes, meshes, accessors) = (list("nodes"), list("meshes"), list("accessors"));
        let scene = &doc["scenes"][doc["scene"].as_u64().unwrap_or(0) as usize]["nodes"];
        let index = |v: &Value| v.as_u64().map(|i| i as usize);
        let mut stack: Vec<(usize, Mat4)> = scene
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|v| Some((index(v)?, Mat4::IDENTITY)))
            .collect();
        let mut found: Vec<(Option<Named>, Place)> = Vec::new();
        let mut blades = Vec::new();
        // Un fichier abîmé peut faire tourner ses nœuds en rond.
        let mut left = nodes.len();
        while let Some((i, parent)) = stack.pop() {
            let (Some(node), true) = (nodes.get(i), left > 0) else {
                continue;
            };
            left -= 1;
            let world = parent * matrix(node);
            for child in node["children"].as_array().into_iter().flatten() {
                stack.extend(index(child).map(|c| (c, world)));
            }
            let Some(mesh) = index(&node["mesh"]).and_then(|m| meshes.get(m)) else {
                continue;
            };
            let name = node["name"].as_str().or_else(|| mesh["name"].as_str());
            let mut bounds: Option<(Vec3, Vec3)> = None;
            for primitive in mesh["primitives"].as_array().into_iter().flatten() {
                let Some(a) =
                    index(&primitive["attributes"]["POSITION"]).and_then(|a| accessors.get(a))
                else {
                    continue;
                };
                let (Some(lo), Some(hi)) = (vec3(&a["min"]), vec3(&a["max"])) else {
                    continue;
                };
                for k in 0..8 {
                    let pick = glam::BVec3::new(k & 1 == 0, k & 2 == 0, k & 4 == 0);
                    let p = world.transform_point3(Vec3::select(pick, lo, hi));
                    let (l, h) = bounds.unwrap_or((p, p));
                    bounds = Some((l.min(p), h.max(p)));
                }
            }
            let Some((low, high)) = bounds else { continue };
            let pivot = world.w_axis.truncate();
            let place = Place {
                low,
                high,
                pivot: (pivot.length_squared() > 1e-6).then_some(pivot),
            };
            if let Some((name, usual)) = name.and_then(|n| Some((n, blade_axis(n)?))) {
                let center = place.pivot.unwrap_or_else(|| place.center());
                // Axe choisi par l'auteur du modèle : propriété « axis » de l'objet.
                let axis = vec3(&node["extras"]["axis"])
                    .map_or(usual, |a| world.transform_vector3(a))
                    .normalize_or(usual);
                let reach = (high - center).abs().max((low - center).abs());
                blades.push(Blades {
                    name: name.to_owned(),
                    center,
                    axis,
                    radius: (reach - reach * axis.abs()).max_element().max(0.05),
                });
            }
            found.push((name.and_then(named), place));
        }
        blades.sort_by(|a: &Blades, b| a.name.cmp(&b.name));
        Some(Self {
            blades,
            ..Self::of_places(found)
        })
    }

    fn of_places(found: Vec<(Option<Named>, Place)>) -> Self {
        let mut all: Option<Place> = None;
        for (_, p) in &found {
            all.get_or_insert(Place { pivot: None, ..*p })
                .cover(&Place { pivot: None, ..*p });
        }
        let Some(all) = all else {
            return Self::default();
        };
        let mut places = BTreeMap::new();
        for (name, place) in found {
            match name {
                None => {
                    let body = Place {
                        pivot: None,
                        ..place
                    };
                    places.entry(Role::Body).or_insert(body).cover(&body);
                }
                Some(Named::Hub(_)) => {}
                Some(Named::One(role)) => {
                    places.entry(role).or_insert(place).cover(&place);
                }
                Some(Named::Several(group)) => {
                    // Séparées pour de bon à l'affichage, d'après leurs morceaux.
                    let small = (place.high - place.low).x < 0.45 * (all.high - all.low).x;
                    if small {
                        let role = group.at(place.center(), (all.low, all.high));
                        places.entry(role).or_insert(place).cover(&place);
                        continue;
                    }
                    for role in group.roles() {
                        places
                            .entry(*role)
                            .or_insert_with(|| usual_place(*role, all.low, all.high));
                    }
                }
            }
        }
        Self {
            places,
            blades: Vec::new(),
        }
    }

    /// Le modèle nomme cette pièce.
    #[must_use]
    pub fn has(&self, role: Role) -> bool {
        self.places.contains_key(&role)
    }

    /// Pièces d'un modèle de la scène : fichier des assets, ou forme de l'atelier. Gardées en
    /// mémoire. Un modèle introuvable n'a pas de pièces.
    #[must_use]
    pub fn of_model(path: &str) -> Arc<Self> {
        type Seen = (Option<SystemTime>, Arc<Layout>);
        static KNOWN: Mutex<BTreeMap<String, Seen>> = Mutex::new(BTreeMap::new());
        /// Modèles gardés au plus.
        const MOST: usize = 256;
        let virtual_model = path.starts_with('@');
        let file = (!virtual_model)
            .then(|| se_core::declared_asset(path))
            .flatten();
        // Un modèle réexporté de Blender pendant la partie est relu.
        let date = file
            .as_ref()
            .and_then(|f| f.metadata().ok()?.modified().ok());
        let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((seen, layout)) = known.get(path)
            && *seen == date
        {
            return layout.clone();
        }
        let bytes = if virtual_model {
            crate::workshop::model_glb(path)
        } else {
            file.and_then(|f| std::fs::read(f).ok())
        };
        let layout = Arc::new(bytes.and_then(|b| Self::of_glb(&b)).unwrap_or_default());
        if known.len() >= MOST {
            known.pop_first();
        }
        known.insert(path.to_owned(), (date, layout.clone()));
        layout
    }
}

pub(super) fn vec3(v: &Value) -> Option<Vec3> {
    let n = |i: usize| v.get(i)?.as_f64().map(|f| f as f32);
    Some(Vec3::new(n(0)?, n(1)?, n(2)?))
}

pub(super) fn matrix(node: &Value) -> Mat4 {
    if let Some(m) = node["matrix"].as_array().filter(|m| m.len() == 16) {
        let mut cells = [0.0f32; 16];
        for (c, v) in cells.iter_mut().zip(m) {
            *c = v.as_f64().unwrap_or(0.0) as f32;
        }
        return Mat4::from_cols_array(&cells);
    }
    let r = &node["rotation"];
    let turn = match (vec3(r), r.get(3).and_then(Value::as_f64)) {
        (Some(v), Some(w)) => Quat::from_xyzw(v.x, v.y, v.z, w as f32),
        _ => Quat::IDENTITY,
    };
    Mat4::from_scale_rotation_translation(
        vec3(&node["scale"]).unwrap_or(Vec3::ONE),
        turn,
        vec3(&node["translation"]).unwrap_or(Vec3::ZERO),
    )
}

/// Charnière d'une pièce qui pend : le point du modèle, sinon le bord habituel de sa boîte ;
/// et l'axe autour duquel elle tourne.
#[must_use]
pub fn hinge(role: Role, place: &Place) -> (Vec3, Vec3) {
    let (lo, hi, c) = (place.low, place.high, place.center());
    let (point, axis) = match role {
        Role::Hood => (Vec3::new(c.x, hi.y, hi.z), Vec3::X),
        Role::Trunk => (Vec3::new(c.x, hi.y, lo.z), Vec3::NEG_X),
        Role::DoorFl | Role::DoorRl => (Vec3::new(c.x, c.y, lo.z), Vec3::NEG_Y),
        Role::DoorFr | Role::DoorRr => (Vec3::new(c.x, c.y, lo.z), Vec3::Y),
        // Un pare-chocs ne tient plus que par un bout.
        Role::BumperFront => (Vec3::new(lo.x, hi.y, c.z), Vec3::NEG_Z),
        Role::BumperRear => (Vec3::new(hi.x, hi.y, c.z), Vec3::Z),
        Role::FenderFl | Role::FenderRl => (Vec3::new(hi.x, hi.y, c.z), Vec3::NEG_Z),
        Role::FenderFr | Role::FenderRr => (Vec3::new(lo.x, hi.y, c.z), Vec3::Z),
        _ => (Vec3::new(c.x, lo.y, c.z), Vec3::X),
    };
    let own = matches!(role, Role::Hood | Role::Trunk) || role.is_door();
    (place.pivot.filter(|_| own).unwrap_or(point), axis)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_both_languages() {
        for role in Role::ALL {
            assert_eq!(
                named(role.name()),
                Some(Named::One(role)),
                "{}",
                role.name()
            );
        }
        for (name, role) in [
            ("caisse", Role::Body),
            ("portiere_avg", Role::DoorFl),
            ("portiere_ard.poignee", Role::DoorRr),
            ("Portière avant droite", Role::DoorFr),
            ("parechocs_av", Role::BumperFront),
            ("pare-chocs_ar", Role::BumperRear),
            ("aile_arg", Role::FenderRl),
            ("roue_avd", Role::WheelFr),
            ("pare_brise", Role::Windshield),
            ("vitre_arriere", Role::RearWindow),
            ("vitre_avg", Role::WindowFl),
            ("phare_g", Role::HeadlightL),
            ("feu_d", Role::TaillightR),
            ("retro_g", Role::MirrorL),
            ("hood.001", Role::Hood),
            ("door_front_left", Role::DoorFl),
        ] {
            assert_eq!(named(name), Some(Named::One(role)), "{name}");
        }
        assert_eq!(named("vitres"), Some(Named::Several(Group::Glass)));
        assert_eq!(named("phares"), Some(Named::Several(Group::Headlights)));
        assert_eq!(named("roue"), Some(Named::Several(Group::Wheels)));
        assert_eq!(named("hub_rl"), Some(Named::Hub(2)));
        assert_eq!(named("Cube.003"), None);
        assert_eq!(named("bodyguard"), None);
    }

    #[test]
    fn usual_places_are_found_by_group() {
        let box_ = (Vec3::new(-0.9, -0.5, -2.2), Vec3::new(0.9, 0.95, 2.2));
        for group in [
            Group::Doors,
            Group::Bumpers,
            Group::Fenders,
            Group::Wheels,
            Group::Glass,
            Group::Headlights,
            Group::Taillights,
            Group::Mirrors,
        ] {
            for role in group.roles() {
                let place = usual_place(*role, box_.0, box_.1);
                assert_eq!(group.at(place.center(), box_), *role);
            }
        }
    }

    #[test]
    fn parts_are_saved_by_name() {
        let mut parts = Parts::NONE;
        assert!(parts.add(Role::DoorFl) && !parts.add(Role::DoorFl));
        parts.add(Role::Engine);
        let text = serde_json::to_string(&parts).unwrap();
        assert_eq!(text, r#"["door_fl","engine"]"#);
        assert_eq!(serde_json::from_str::<Parts>(&text).unwrap(), parts);
    }

    #[test]
    fn a_broken_file_has_no_parts() {
        assert!(Layout::of_glb(b"glTF").is_none());
        assert!(Layout::of_glb(&[0xff; 64]).is_none());
    }

    #[test]
    fn blades_know_their_hub_and_axis() {
        assert_eq!(blade_axis("Rotor principal"), Some(Vec3::Y));
        assert_eq!(blade_axis("rotor_queue"), Some(Vec3::X));
        assert_eq!(blade_axis("Hélice.001"), Some(Vec3::Z));
        assert_eq!(blade_axis("propulseur"), None);
        assert_eq!(blade_axis("rotorwash"), None);

        let built = crate::workshop::examples::example("helicoptere").unwrap();
        let layout = Layout::of_glb(&crate::workshop::glb("helico", &built)).unwrap();
        let [main, tail] = layout.blades.as_slice() else {
            panic!("{:?}", layout.blades);
        };
        assert!(
            main.axis.y > 0.9 && (main.radius - 5.0).abs() < 0.3,
            "{main:?}"
        );
        assert!(tail.axis.y.abs() < 0.1 && tail.center.z > 5.0, "{tail:?}");

        let plane = Layout::of_glb(&crate::models::kind_glb(crate::VehicleKind::Plane)).unwrap();
        assert_eq!(plane.blades.len(), 1);
        assert_eq!(plane.blades[0].axis, Vec3::Z);
    }
}
