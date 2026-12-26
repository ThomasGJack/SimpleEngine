//! Catalogue des pièces modulaires (`assets/characters/catalog.json`, généré par
//! `tools/blender/personnage_pieces.py`) : chaque pièce est un `.glb` sur l'armature commune
//! de `personnage.glb`.

use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::CharacterError;

/// Emplacements, dans l'ordre de dessin. Les trois premiers sont obligatoires.
pub const SLOTS: [&str; 9] = [
    "corps",
    "tete",
    "yeux",
    "cheveux",
    "haut",
    "bas",
    "chaussures",
    "chapeau",
    "cape",
];

/// Emplacements obligatoires.
pub const REQUIRED_SLOTS: [&str; 3] = ["corps", "tete", "yeux"];

/// Dossier du catalogue, relatif aux assets.
pub const CATALOG_DIR: &str = "characters";

/// Version du format du catalogue lue par ce moteur.
pub const CATALOG_VERSION: u32 = 1;

/// Une pièce de personnage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartInfo {
    /// Identifiant (ex. « cheveux_longs »).
    pub id: String,
    /// Emplacement (voir [`SLOTS`]).
    pub slot: String,
    /// Modèle `.glb`, relatif au dossier du catalogue.
    pub model: String,
    /// Mots-clés (aide au choix par l'IA).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Blend shapes du modèle.
    #[serde(default)]
    pub morphs: Vec<String>,
    /// Corps seulement : poids ajoutés aux blend shapes des autres pièces pour que les
    /// vêtements (taillés pour le corps moyen) suivent la carrure.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub fit: std::collections::BTreeMap<String, f32>,
    /// Pièce souple (cheveux longs, jupe, cape) : le vent la soulève sans réglage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub soft: Option<SoftPart>,
}

/// Souplesse d'une pièce.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoftPart {
    /// Hauteur (m) sous le haut de la pièce où elle reste attachée au corps.
    pub pin_height: f32,
    /// Masse surfacique (kg/m²).
    pub density: f32,
    /// Raideur (N/m). Un tissu garde sa forme ; des mèches glissent l'une sur l'autre.
    #[serde(default = "woven")]
    pub stretch: f32,
    /// Frottement de l'air le long de la pièce : 0,05 pour une étoffe, 0,4 pour des cheveux.
    #[serde(default = "smooth")]
    pub friction: f32,
}

fn smooth() -> f32 {
    0.05
}

/// Un tissu qui s'allonge d'environ 1 % dans un vent de 20 m/s, comme un drapeau.
fn woven() -> f32 {
    400.0
}

impl PartInfo {
    /// Chemin du modèle relatif aux assets (ex. `characters/cheveux/cheveux_longs.glb`).
    #[must_use]
    pub fn model_path(&self) -> String {
        format!("{CATALOG_DIR}/{}", self.model)
    }
}

/// Catalogue complet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Catalog {
    /// Version du format.
    pub version: u32,
    /// Os de l'armature commune.
    #[serde(default)]
    pub skeleton_bones: Vec<String>,
    /// Pièces.
    pub parts: Vec<PartInfo>,
    /// Centres des yeux (phase 200).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eyes: Option<EyeCenters>,
}

/// Centres des globes des yeux dans la tête du catalogue (m), œil gauche du personnage en x positif :
/// les yeux tournent autour.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EyeCenters {
    /// Œil gauche.
    pub left: [f32; 3],
    /// Œil droit.
    pub right: [f32; 3],
    /// Déplacement de chacun (gauche, droit) quand un trait du visage est à fond.
    #[serde(default)]
    pub moves: std::collections::BTreeMap<String, [[f32; 3]; 2]>,
}

impl EyeCenters {
    /// Centres pour les traits `morphs` : gauche, puis droit.
    #[must_use]
    pub fn at(&self, morphs: &std::collections::BTreeMap<String, f32>) -> [[f32; 3]; 2] {
        let mut out = [self.left, self.right];
        for (name, moves) in &self.moves {
            let w = morphs.get(name).copied().unwrap_or(0.0);
            for (eye, by) in out.iter_mut().zip(moves) {
                for (v, d) in eye.iter_mut().zip(by) {
                    *v += d * w;
                }
            }
        }
        out
    }
}

impl Catalog {
    /// Lit `<assets>/characters/catalog.json`.
    ///
    /// # Errors
    /// [`CharacterError::Catalog`] : fichier absent, JSON invalide, version inconnue,
    /// emplacement inconnu.
    pub fn load(assets_root: &Path) -> Result<Self, CharacterError> {
        let path = assets_root.join(CATALOG_DIR).join("catalog.json");
        let shown = path.display().to_string();
        let text = std::fs::read_to_string(&path).map_err(|e| CharacterError::Catalog {
            path: shown.clone(),
            message: format!(
                "lecture impossible ({e}) ; l'outil character_create copie les pièces du moteur dans \
                 le projet"
            ),
        })?;
        Self::from_json(&text, &shown)
    }

    /// Lit un catalogue depuis du JSON.
    ///
    /// # Errors
    /// Voir [`Self::load`].
    pub fn from_json(text: &str, origin: &str) -> Result<Self, CharacterError> {
        let fail = |message: String| CharacterError::Catalog {
            path: origin.to_owned(),
            message,
        };
        let catalog: Self =
            serde_json::from_str(text).map_err(|e| fail(format!("JSON invalide : {e}")))?;
        if catalog.version != CATALOG_VERSION {
            return Err(fail(format!(
                "version {} ; version lue : {CATALOG_VERSION}",
                catalog.version
            )));
        }
        if let Some(p) = catalog
            .parts
            .iter()
            .find(|p| !SLOTS.contains(&p.slot.as_str()))
        {
            return Err(fail(format!(
                "pièce « {} » : emplacement « {} » inconnu ; emplacements : {}",
                p.id,
                p.slot,
                SLOTS.join(", ")
            )));
        }
        for slot in REQUIRED_SLOTS {
            if catalog.parts_in(slot).next().is_none() {
                return Err(fail(format!(
                    "aucune pièce pour l'emplacement obligatoire « {slot} »"
                )));
            }
        }
        Ok(catalog)
    }

    /// Pièce `id`.
    #[must_use]
    pub fn part(&self, id: &str) -> Option<&PartInfo> {
        self.parts.iter().find(|p| p.id == id)
    }

    /// Pièces d'un emplacement.
    pub fn parts_in<'a>(&'a self, slot: &'a str) -> impl Iterator<Item = &'a PartInfo> + 'a {
        self.parts.iter().filter(move |p| p.slot == slot)
    }

    /// Identifiants des pièces d'un emplacement, séparés par des virgules (messages).
    #[must_use]
    pub fn ids_in(&self, slot: &str) -> String {
        self.parts_in(slot)
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}
