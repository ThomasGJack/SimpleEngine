//! PNJ : fiche JSON (`data/npcs/<id>.json`) et entité de scène.

use se_core::SceneEntity;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::level::Level;
use crate::spec::{ROLES, safe_slug, zone_of};

/// Version du format des fiches de PNJ.
pub const NPC_VERSION: u32 = 1;

/// Fiche d'un PNJ.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Npc {
    /// Version du format.
    pub version: u32,
    /// Identifiant (aussi `Name` de l'entité).
    pub id: String,
    /// Prénom affiché.
    pub name: String,
    /// Métier.
    pub role: String,
    /// Lieu.
    pub zone: String,
    /// Position (m).
    pub position: [f32; 2],
    /// Répliques.
    pub dialogue: Vec<String>,
    /// Métier proposé aux joueurs qui lui parlent (s'approchent), s'il y en a un.
    #[serde(default)]
    pub job_offer: Option<String>,
}

const FIRST_NAMES: [&str; 16] = [
    "Léa", "Hugo", "Inès", "Malik", "Chloé", "Yanis", "Manon", "Théo", "Sofia", "Lucas", "Jade",
    "Nolan", "Zoé", "Rayan", "Camille", "Ethan",
];

fn role_color(role: &str) -> [f32; 4] {
    match role {
        "policier" | "garde" => [0.2, 0.3, 0.8, 1.0],
        "médecin" => [0.95, 0.3, 0.3, 1.0],
        "maire" => [0.6, 0.2, 0.6, 1.0],
        _ => [0.95, 0.8, 0.3, 1.0],
    }
}

/// Crée un PNJ d'après une description (« un médecin bavard à l'hôpital », « Malik le
/// pêcheur »), placé devant le bâtiment de son lieu (ou sur la place).
#[must_use]
pub fn create_npc(description: &str, level: &Level, index: usize) -> Npc {
    let t = description.to_lowercase();
    let role = ROLES
        .iter()
        .find(|(_, words, _, _)| words.iter().any(|w| t.contains(w)))
        .map_or("habitant", |r| r.0)
        .to_owned();
    let name = FIRST_NAMES
        .iter()
        .find(|n| description.contains(*n))
        .copied()
        .unwrap_or(FIRST_NAMES[(index * 7 + role.len()) % FIRST_NAMES.len()])
        .to_owned();
    let zone = zone_of(&role).to_owned();
    let position = level
        .zone(&zone)
        .map_or([3.0 + index as f32 * 1.5, -3.0], |z| z.door);
    let job_offer = (role != "habitant").then(|| role.clone());
    let dialogue = match &job_offer {
        Some(job) => vec![
            format!("Bonjour, je suis {name}, {role} ici."),
            format!(
                "Tu cherches du travail ? Le poste de {job} est à toi, il suffit de me parler."
            ),
            "Le salaire tombe régulièrement, tant que tu restes en service.".to_owned(),
        ],
        None => vec![format!("Salut, moi c'est {name}. Bienvenue en ville !")],
    };
    Npc {
        version: NPC_VERSION,
        id: format!("pnj_{}", safe_slug(&role)),
        name,
        role,
        zone,
        position,
        dialogue,
        job_offer,
    }
}

impl Npc {
    /// Entité de scène du PNJ (`Name`, `Transform`, `Sprite`, `Data`).
    #[must_use]
    pub fn entity(&self) -> SceneEntity {
        let components = json!({
            "Name": self.id,
            "Transform": { "translation": self.position },
            "Sprite": { "image": "test/circle_32.png", "size": [1.0, 1.0], "color": role_color(&self.role) },
            "Data": { "pnj": true, "prenom": self.name, "metier": self.role, "dialogue": self.dialogue }
        });
        let Value::Object(map) = components else {
            return SceneEntity::default();
        };
        SceneEntity {
            components: map.into_iter().collect(),
            ..SceneEntity::default()
        }
    }
}
