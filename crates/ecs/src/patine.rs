//! Matière Patine (phase 172) portée par un objet, et fiche de ses images calculées.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Extension des fichiers de matière.
pub const PATINE_EXTENSION: &str = "sepatine";

/// Façon de poser l'image sur l'objet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PatinePlacement {
    /// À sa taille réelle, face par face : une brique garde sa taille sur un petit mur comme
    /// sur un grand.
    #[default]
    Meters,
    /// Selon les coordonnées de texture du modèle.
    Model,
}

/// Matière Patine d'un objet. Dans un fichier, le chemin seul suffit :
/// `"patine": "matieres/mur.sepatine"`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(try_from = "serde_json::Value")]
pub struct Patine {
    /// Fichier `.sepatine` ou `.ptex`, relatif aux assets.
    pub file: String,
    /// Côté réel de l'image en mètres ; 0 : celui du fichier.
    #[serde(skip_serializing_if = "is_zero")]
    pub meters: f32,
    /// Réglages simples changés pour cet objet (`{"wet": 0.8}`), aussi pendant la partie.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub values: BTreeMap<String, f32>,
    /// Façon de poser l'image.
    #[serde(skip_serializing_if = "is_default")]
    pub placement: PatinePlacement,
    /// Matériau du modèle à remplacer, par son nom ; vide : tous.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub part: String,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_default(p: &PatinePlacement) -> bool {
    *p == PatinePlacement::default()
}

impl TryFrom<serde_json::Value> for Patine {
    type Error = String;

    fn try_from(value: serde_json::Value) -> Result<Self, String> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Full {
            file: String,
            #[serde(default)]
            meters: f32,
            #[serde(default)]
            values: BTreeMap<String, f32>,
            #[serde(default)]
            placement: PatinePlacement,
            #[serde(default)]
            part: String,
        }
        if let serde_json::Value::String(file) = value {
            return Ok(Self {
                file,
                ..Self::default()
            });
        }
        let full: Full = serde_json::from_value(value).map_err(|e| {
            format!("« patine » : {e} ; attendu : un chemin .sepatine, ou {{file, meters, values, placement, part}}")
        })?;
        Ok(Self {
            file: full.file,
            meters: full.meters,
            values: full.values,
            placement: full.placement,
            part: full.part,
        })
    }
}

impl Patine {
    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Message qui dit quel champ est hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        if !is_patine_file(&self.file) {
            return Err(format!(
                "« patine.file » doit être un fichier .sepatine ou .ptex relatif aux assets (reçu « {} »)",
                self.file
            ));
        }
        if !(self.meters == 0.0 || (0.01..=1000.0).contains(&self.meters)) {
            return Err(format!(
                "« patine.meters » doit être entre 0.01 et 1000, ou 0 pour la taille du fichier (reçu {})",
                self.meters
            ));
        }
        if let Some((name, v)) = self.values.iter().find(|(_, v)| !v.is_finite()) {
            return Err(format!(
                "« patine.values.{name} » n'est pas un nombre ({v})"
            ));
        }
        Ok(())
    }
}

/// `true` si ce chemin est celui d'une matière.
#[must_use]
pub fn is_patine_file(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, e)| {
        e.eq_ignore_ascii_case(PATINE_EXTENSION) || e.eq_ignore_ascii_case("ptex")
    })
}

/// Dossier des images calculées d'une matière : `matieres/mur.sepatine` → `matieres/mur.patine`.
#[must_use]
pub fn patine_folder(file: &str) -> String {
    format!("{}.patine", file.rsplit_once('.').map_or(file, |f| f.0))
}

/// Fiche `patine.json` d'un dossier d'images calculées.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatineSheet {
    /// Version de la fiche.
    pub version: u32,
    /// Empreinte de la matière : différente, les images sont à refaire.
    pub hash: String,
    /// Côté réel en mètres.
    pub meters: f32,
    /// Cartes présentes (`color`, `normal`, `surface`, `emission`, `height`).
    pub maps: Vec<String>,
    /// Force de la lumière émise.
    #[serde(default = "one")]
    pub emission: f32,
    /// Force du relief.
    #[serde(default = "one")]
    pub normal: f32,
    /// L'alpha de la couleur rend transparent.
    #[serde(default)]
    pub transparent: bool,
    /// Vrai creux, en mètres : la hauteur est dans l'alpha de `surface` (0 : aucun).
    #[serde(default)]
    pub depth: f32,
}

fn one() -> f32 {
    1.0
}

impl PatineSheet {
    /// Nom du fichier de la fiche.
    pub const FILE: &'static str = "patine.json";

    /// Vrai creux, en part du côté de l'image.
    #[must_use]
    pub fn relief(&self) -> f32 {
        if self.meters > 0.0 {
            self.depth / self.meters
        } else {
            0.0
        }
    }
}
