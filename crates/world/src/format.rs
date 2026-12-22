//! Fichier de carte `.seworld` (JSON versionné) et coordonnées de tuiles.
//!
//! ```json
//! {
//!   "version": 1,
//!   "name": "monde",
//!   "id": 1,
//!   "tile_size": 125.0,
//!   "extent": { "min": [0, 0], "max": [31, 31] },
//!   "id_range": [1000000, 1307199],
//!   "tiles": [ { "coord": [0, 0], "file": "tiles/0_0.sescene", "entities": 300 } ],
//!   "interiors": [ { "id": 1, "name": "maison", "door": [60.0, 60.0], "spawn": [1000.0, 0.0, 1000.0],
//!                    "file": "interiors/maison.sescene", "entities": 12 } ],
//!   "instance_templates": [ { "name": "donjon", "world": "../donjon/donjon.seworld", "entrance": [5.0, 5.0] } ]
//! }
//! ```
//!
//! Chaque tuile est un fragment de scène `.sescene` ordinaire (ouvrable dans l'éditeur) dont
//! les entités portent un composant `WorldId` (ID stable). Le sol est le plan X/Z en 3D
//! (`Transform3d`), X/Y en 2D (`Transform`) ; la tuile (x, z) couvre
//! `[x·taille, (x+1)·taille[ × [z·taille, (z+1)·taille[`.

use std::path::Path;

use glam::Vec2;
use se_core::{SCENE_VERSION, SceneFile};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::WorldError;

/// Version actuelle du format `.seworld`.
pub const WORLD_VERSION: u32 = 1;

/// Extension des fichiers de carte (sans le point).
pub const WORLD_EXTENSION: &str = "seworld";

/// Coordonnées d'une tuile dans la grille de sa carte. Sérialisé `[x, z]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "[i32; 2]", into = "[i32; 2]")]
pub struct TileCoord {
    /// Colonne (axe X).
    pub x: i32,
    /// Rangée (axe Z en 3D, Y en 2D).
    pub z: i32,
}

impl From<[i32; 2]> for TileCoord {
    fn from([x, z]: [i32; 2]) -> Self {
        Self { x, z }
    }
}

impl From<TileCoord> for [i32; 2] {
    fn from(c: TileCoord) -> Self {
        [c.x, c.z]
    }
}

impl std::fmt::Display for TileCoord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "({}, {})", self.x, self.z)
    }
}

impl TileCoord {
    /// Nouvelle coordonnée.
    #[must_use]
    pub const fn new(x: i32, z: i32) -> Self {
        Self { x, z }
    }

    /// Tuile contenant le point au sol `p`.
    #[must_use]
    pub fn containing(p: Vec2, tile_size: f32) -> Self {
        Self {
            x: (p.x / tile_size).floor() as i32,
            z: (p.y / tile_size).floor() as i32,
        }
    }

    /// Coin minimal et coin maximal de la tuile, en mètres.
    #[must_use]
    pub fn bounds(self, tile_size: f32) -> (Vec2, Vec2) {
        let min = Vec2::new(self.x as f32, self.z as f32) * tile_size;
        (min, min + Vec2::splat(tile_size))
    }

    /// Centre de la tuile.
    #[must_use]
    pub fn center(self, tile_size: f32) -> Vec2 {
        let (min, max) = self.bounds(tile_size);
        (min + max) * 0.5
    }

    /// Distance du point `p` au rectangle de la tuile (0 si `p` est dedans).
    #[must_use]
    pub fn distance_to(self, p: Vec2, tile_size: f32) -> f32 {
        let (min, max) = self.bounds(tile_size);
        let d = (min - p).max(p - max).max(Vec2::ZERO);
        d.length()
    }

    /// Chemin relatif du fichier de la tuile : `tiles/x_z.sescene`.
    #[must_use]
    pub fn file_name(self) -> String {
        format!("tiles/{}_{}.sescene", self.x, self.z)
    }
}

/// Étendue de la grille (bornes incluses).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TileExtent {
    /// Tuile minimale.
    pub min: TileCoord,
    /// Tuile maximale (incluse).
    pub max: TileCoord,
}

impl TileExtent {
    /// `true` si `c` est dans l'étendue.
    #[must_use]
    pub fn contains(self, c: TileCoord) -> bool {
        (self.min.x..=self.max.x).contains(&c.x) && (self.min.z..=self.max.z).contains(&c.z)
    }

    /// Nombre de tuiles en X et en Z.
    #[must_use]
    pub fn size(self) -> (u32, u32) {
        let side = |min: i32, max: i32| {
            let count = i64::from(max) - i64::from(min) + 1;
            u32::try_from(count.max(0)).unwrap_or(u32::MAX)
        };
        (side(self.min.x, self.max.x), side(self.min.z, self.max.z))
    }
}

/// Une tuile non vide de la carte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TileEntry {
    /// Coordonnées.
    pub coord: TileCoord,
    /// Fichier `.sescene`, relatif au dossier du `.seworld`.
    pub file: String,
    /// Nombre d'entités (indicatif : budget, mémoire, aperçu).
    #[serde(default)]
    pub entities: u32,
}

/// Intérieur (maison, magasin) : sous-cellule chargée en arrière-plan à l'approche de sa
/// porte, active quand on entre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteriorDef {
    /// ID (≥ 1), porté par les entités de l'intérieur (`InteriorId`).
    pub id: u32,
    /// Nom unique dans la carte.
    pub name: String,
    /// Position au sol de la porte.
    pub door: [f32; 2],
    /// Distance à la porte à partir de laquelle l'intérieur est préchargé (m).
    #[serde(default = "default_preload")]
    pub preload_radius: f32,
    /// Point d'apparition à l'intérieur (coordonnées de l'intérieur).
    #[serde(default)]
    pub spawn: [f32; 3],
    /// Fichier `.sescene` de l'intérieur, relatif au dossier du `.seworld`.
    pub file: String,
    /// Nombre d'entités (indicatif).
    #[serde(default)]
    pub entities: u32,
}

fn default_preload() -> f32 {
    40.0
}

/// Modèle d'instance (donjon, appartement) : une autre carte copiée pour chaque groupe.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InstanceTemplate {
    /// Nom du modèle.
    pub name: String,
    /// Fichier `.seworld` du modèle, relatif au dossier de cette carte.
    pub world: String,
    /// Point d'arrivée au sol dans le modèle.
    #[serde(default)]
    pub entrance: [f32; 2],
}

/// Contenu d'un fichier `.seworld`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WorldFile {
    /// Version du format ([`WORLD_VERSION`]).
    pub version: u32,
    /// Nom de la carte.
    pub name: String,
    /// ID de la carte (composant `MapId`), ≥ 1, unique sur le serveur.
    pub id: u32,
    /// Côté d'une tuile en mètres.
    pub tile_size: f32,
    /// Étendue de la grille.
    pub extent: TileExtent,
    /// Plage des `WorldId` utilisés par la carte (bornes incluses) : réservée dans
    /// l'allocateur d'IDs du moteur à l'ouverture.
    #[serde(default)]
    pub id_range: [u64; 2],
    /// Rayon de chargement propre à la carte (m), sinon celui du streamer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_radius: Option<f32>,
    /// Tuiles non vides.
    #[serde(default)]
    pub tiles: Vec<TileEntry>,
    /// Intérieurs.
    #[serde(default)]
    pub interiors: Vec<InteriorDef>,
    /// Modèles d'instance.
    #[serde(default)]
    pub instance_templates: Vec<InstanceTemplate>,
}

fn check_version(raw: &Value, origin: &str, supported: u32) -> Result<(), WorldError> {
    let version = raw
        .get("version")
        .ok_or_else(|| WorldError::Format {
            origin: origin.to_owned(),
            message: "champ « version » manquant".to_owned(),
        })?
        .as_u64()
        .ok_or_else(|| WorldError::Format {
            origin: origin.to_owned(),
            message: "« version » doit être un entier positif".to_owned(),
        })?;
    if version == 0 || version > u64::from(supported) {
        return Err(WorldError::UnsupportedVersion {
            origin: origin.to_owned(),
            found: version,
            supported,
        });
    }
    Ok(())
}

impl WorldFile {
    /// Lit un `.seworld` depuis un texte JSON ; `origin` sert dans les erreurs.
    ///
    /// # Errors
    /// JSON invalide, version non prise en charge, champ manquant ou incohérent.
    pub fn from_json(text: &str, origin: &str) -> Result<Self, WorldError> {
        let format = |message: String| WorldError::Format {
            origin: origin.to_owned(),
            message,
        };
        let raw: Value = serde_json::from_str(text).map_err(|e| format(e.to_string()))?;
        check_version(&raw, origin, WORLD_VERSION)?;
        let file: Self = serde_json::from_value(raw).map_err(|e| format(e.to_string()))?;
        if !(file.tile_size.is_finite() && file.tile_size >= 1.0) {
            return Err(format(format!(
                "« tile_size » vaut {} : une taille de tuile ≥ 1 m est attendue",
                file.tile_size
            )));
        }
        if file.id == 0 {
            return Err(format(
                "« id » vaut 0 : 0 est la carte par défaut, choisir un ID ≥ 1".to_owned(),
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for interior in &file.interiors {
            if interior.id == 0 || !seen.insert(interior.id) {
                return Err(format(format!(
                    "intérieur « {} » : ID {} nul ou en double",
                    interior.name, interior.id
                )));
            }
        }
        Ok(file)
    }

    /// Lit le fichier `path`.
    ///
    /// # Errors
    /// Voir [`WorldFile::from_json`] ; lecture impossible.
    pub fn load(path: &Path) -> Result<Self, WorldError> {
        let text = std::fs::read_to_string(path).map_err(|source| WorldError::Io {
            action: "de lire",
            path: path.to_owned(),
            source,
        })?;
        Self::from_json(&text, &path.display().to_string())
    }

    /// Texte JSON indenté, terminé par un saut de ligne.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut text = serde_json::to_string_pretty(self).unwrap_or_default();
        text.push('\n');
        text
    }

    /// Tuile de la carte en `coord`, si elle existe.
    #[must_use]
    pub fn tile(&self, coord: TileCoord) -> Option<&TileEntry> {
        self.tiles.iter().find(|t| t.coord == coord)
    }

    /// Intérieur nommé `name`.
    ///
    /// # Errors
    /// [`WorldError::UnknownInterior`] avec la liste des intérieurs.
    pub fn interior(&self, name: &str) -> Result<&InteriorDef, WorldError> {
        self.interiors
            .iter()
            .find(|i| i.name == name)
            .ok_or_else(|| WorldError::UnknownInterior {
                name: name.to_owned(),
                map: self.name.clone(),
                known: crate::error::list(self.interiors.iter().map(|i| &i.name)),
            })
    }

    /// Taille de la carte en mètres (X, Z).
    #[must_use]
    pub fn size_m(&self) -> Vec2 {
        let (w, h) = self.extent.size();
        Vec2::new(w as f32, h as f32) * self.tile_size
    }
}

/// Lit un fragment de scène (tuile ou intérieur) depuis un texte.
///
/// # Errors
/// JSON invalide ou version non prise en charge.
pub fn parse_tile_scene(text: &str, origin: &str) -> Result<SceneFile, WorldError> {
    let raw: Value = serde_json::from_str(text).map_err(|e| WorldError::Format {
        origin: origin.to_owned(),
        message: e.to_string(),
    })?;
    check_version(&raw, origin, SCENE_VERSION)?;
    serde_json::from_value(raw).map_err(|e| WorldError::Format {
        origin: origin.to_owned(),
        message: e.to_string(),
    })
}

/// Texte `.sescene` déterministe d'une liste d'entités (format compact : une entité par
/// ligne, pour des tuiles légères à lire et à différencier).
#[must_use]
pub fn tile_scene_text(scene: &SceneFile) -> String {
    let mut out = format!("{{\n  \"version\": {},\n  \"entities\": [\n", scene.version);
    for (i, entity) in scene.entities.iter().enumerate() {
        out.push_str("    ");
        out.push_str(&serde_json::to_string(entity).unwrap_or_default());
        if i + 1 < scene.entities.len() {
            out.push(',');
        }
        out.push('\n');
    }
    out.push_str("  ]\n}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_math() {
        let c = TileCoord::containing(Vec2::new(-0.5, 250.0), 125.0);
        assert_eq!(c, TileCoord::new(-1, 2));
        assert_eq!(c.file_name(), "tiles/-1_2.sescene");
        assert_eq!(c.distance_to(Vec2::new(-10.0, 260.0), 125.0), 0.0);
        assert!((c.distance_to(Vec2::new(3.0, 254.0), 125.0) - 3.0).abs() < 1e-4);
    }

    #[test]
    fn world_file_round_trip_and_errors() {
        let file = WorldFile {
            version: WORLD_VERSION,
            name: "m".into(),
            id: 2,
            tile_size: 64.0,
            extent: TileExtent {
                min: TileCoord::new(0, 0),
                max: TileCoord::new(3, 1),
            },
            id_range: [10, 20],
            load_radius: None,
            tiles: vec![TileEntry {
                coord: TileCoord::new(1, 1),
                file: "tiles/1_1.sescene".into(),
                entities: 3,
            }],
            interiors: vec![],
            instance_templates: vec![],
        };
        let text = file.to_json();
        assert!(text.contains("\"coord\": [\n") || text.contains("\"coord\": ["));
        assert_eq!(WorldFile::from_json(&text, "m").unwrap(), file);
        assert_eq!(file.extent.size(), (4, 2));
        let err = WorldFile::from_json(&text.replace("\"version\": 1", "\"version\": 9"), "m")
            .unwrap_err()
            .to_string();
        assert!(err.contains("version 9"), "{err}");
        let err = WorldFile::from_json(&text.replace("64.0", "0.0"), "m")
            .unwrap_err()
            .to_string();
        assert!(err.contains("tile_size"), "{err}");
        let err = file.interior("cave").unwrap_err().to_string();
        assert!(err.contains("intérieurs : aucun"), "{err}");
    }
}
