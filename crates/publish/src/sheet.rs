//! Fiche de la page d'un jeu : `publication.toml`, à côté du `.seproj`.

use std::path::{Path, PathBuf};

use se_build::ProjectFile;
use se_input::{Binding, InputMap};
use serde::{Deserialize, Serialize};

use crate::PublishError;

/// Fichier de la fiche, à côté du `.seproj`.
pub const SHEET_FILE: &str = "publication.toml";
/// Version du format.
const SHEET_VERSION: u32 = 1;
/// Âges conseillés, les mêmes que sur le portail de mods.
pub const AGES: [u8; 5] = [3, 7, 12, 16, 18];

const MAX_TITLE: usize = 80;
const MAX_DESCRIPTION: usize = 4000;
const MAX_KEYS: usize = 40;

/// Qui peut trouver le jeu.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    /// Un lien impossible à deviner, à donner à qui l'on veut.
    #[default]
    Private,
    /// Un lien court à partager ; le jeu n'est dans aucune liste.
    Unlisted,
    /// Le jeu est aussi dans la liste des jeux, une fois relu.
    Public,
}

impl Visibility {
    /// Noms acceptés dans la fiche et par MCP.
    pub const NAMES: [&str; 3] = ["private", "unlisted", "public"];

    /// Lit un nom de [`Self::NAMES`].
    ///
    /// # Errors
    /// Nom inconnu.
    pub fn parse(name: &str) -> Result<Self, PublishError> {
        match name {
            "private" => Ok(Self::Private),
            "unlisted" => Ok(Self::Unlisted),
            "public" => Ok(Self::Public),
            other => Err(PublishError::Sheet(format!(
                "visibilité « {other} » inconnue ; acceptées : {}",
                Self::NAMES.join(", ")
            ))),
        }
    }

    /// Ce que cela veut dire, pour la personne qui publie.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Private => "Privé : seuls ceux qui ont le lien",
            Self::Unlisted => "À partager : un lien court, dans aucune liste",
            Self::Public => "Public : aussi dans la liste des jeux, après relecture",
        }
    }
}

/// Une ligne des commandes du jeu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyLine {
    /// Touches, comme le joueur les lit : « ZQSD ou flèches ».
    pub keys: String,
    /// Ce qu'elles font.
    pub action: String,
}

/// Page d'un jeu publié.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageSheet {
    /// Version du format.
    pub version: u32,
    /// Titre.
    pub title: String,
    /// Présentation, en texte simple.
    #[serde(default)]
    pub description: String,
    /// Âge conseillé (voir [`AGES`]).
    pub age: u8,
    /// Image PNG ou JPEG, relative au `.seproj` ; vide : aucune.
    #[serde(default)]
    pub image: String,
    /// Qui peut trouver le jeu.
    #[serde(default)]
    pub visibility: Visibility,
    /// Propose aussi une version à télécharger pour jouer sans navigateur.
    #[serde(default = "yes")]
    pub download: bool,
    /// Commandes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KeyLine>,
    /// Service où le jeu est publié, et son nom là-bas : republier garde le lien.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub published: Option<Place>,
}

/// Où un jeu est publié.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// Adresse du service.
    pub service: String,
    /// Identifiant du jeu.
    pub game: String,
}

fn yes() -> bool {
    true
}

impl PageSheet {
    /// Fichier de la fiche du projet `project`.
    #[must_use]
    pub fn file(project: &Path) -> PathBuf {
        project.with_file_name(SHEET_FILE)
    }

    /// Fiche enregistrée, ou proposée d'après le projet.
    ///
    /// # Errors
    /// Projet ou fiche illisible.
    pub fn open(project: &Path) -> Result<Self, PublishError> {
        let path = Self::file(project);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let sheet: Self =
                    toml::from_str(&text).map_err(|e| PublishError::file(&path, e))?;
                if sheet.version != SHEET_VERSION {
                    return Err(PublishError::file(
                        &path,
                        format!(
                            "version {} inconnue ; connue : {SHEET_VERSION}",
                            sheet.version
                        ),
                    ));
                }
                sheet.validate().map(|()| sheet)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let file = ProjectFile::load(project)?;
                Ok(Self::propose(&file, &assets_of(project, &file)))
            }
            Err(e) => Err(PublishError::file(&path, e)),
        }
    }

    /// Propose une page complète d'après le projet : rien n'est à écrire pour publier.
    #[must_use]
    pub fn propose(project: &ProjectFile, assets: &Path) -> Self {
        let mut title = project.name.trim().to_owned();
        truncate(&mut title, MAX_TITLE);
        let mut description = project.description.trim().to_owned();
        truncate(&mut description, MAX_DESCRIPTION);
        Self {
            version: SHEET_VERSION,
            title,
            description,
            age: propose_age(assets),
            image: String::new(),
            visibility: Visibility::Private,
            download: true,
            keys: propose_keys(assets),
            published: None,
        }
    }

    /// Enregistre la fiche à côté du projet.
    ///
    /// # Errors
    /// Fiche refusée ou fichier impossible à écrire.
    pub fn save(&self, project: &Path) -> Result<(), PublishError> {
        self.validate()?;
        let path = Self::file(project);
        let text = toml::to_string_pretty(self).map_err(|e| PublishError::file(&path, e))?;
        se_core::write_atomic(&path, text).map_err(|e| PublishError::file(&path, e))
    }

    /// Contrôle les longueurs et l'âge.
    ///
    /// # Errors
    /// [`PublishError::Sheet`] avec la valeur attendue.
    pub fn validate(&self) -> Result<(), PublishError> {
        let too_long = |what: &str, text: &str, max: usize| {
            let found = text.chars().count();
            (found > max).then(|| format!("{what} : {found} caractères, {max} au plus"))
        };
        let problem = if self.title.trim().is_empty() {
            Some("il faut un titre".to_owned())
        } else if !AGES.contains(&self.age) {
            Some(format!("âge {} refusé ; acceptés : {AGES:?}", self.age))
        } else if self.keys.len() > MAX_KEYS {
            Some(format!(
                "{} lignes de commandes, {MAX_KEYS} au plus",
                self.keys.len()
            ))
        } else {
            too_long("titre", &self.title, MAX_TITLE)
                .or_else(|| too_long("présentation", &self.description, MAX_DESCRIPTION))
                .or_else(|| {
                    self.keys.iter().find_map(|k| {
                        too_long("touches", &k.keys, 80)
                            .or_else(|| too_long("commande", &k.action, 120))
                    })
                })
        };
        problem.map_or(Ok(()), |p| Err(PublishError::Sheet(p)))
    }

    /// Image de la page, lue à côté du projet ; `None` sans image.
    ///
    /// # Errors
    /// Fichier absent, trop gros, ou ni PNG ni JPEG.
    pub fn read_image(&self, project: &Path) -> Result<Option<Vec<u8>>, PublishError> {
        if self.image.is_empty() {
            return Ok(None);
        }
        let path = project.with_file_name("").join(&self.image);
        let data = std::fs::read(&path).map_err(|e| PublishError::file(&path, e))?;
        image_kind(&data).map_err(|reason| PublishError::file(&path, reason))?;
        Ok(Some(data))
    }
}

/// Taille la plus grande de l'image d'une page.
pub(crate) const MAX_IMAGE: usize = 4 * 1024 * 1024;

/// Extension d'une image acceptée : `png` ou `jpg`.
pub(crate) fn image_kind(data: &[u8]) -> Result<&'static str, String> {
    if data.len() > MAX_IMAGE {
        return Err(format!(
            "image de {} Mo, {} au plus",
            data.len() >> 20,
            MAX_IMAGE >> 20
        ));
    }
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Ok("png")
    } else if data.starts_with(&[0xff, 0xd8, 0xff]) {
        Ok("jpg")
    } else {
        Err("l'image doit être un PNG ou un JPEG".to_owned())
    }
}

/// Dossier des assets du projet `project`.
pub(crate) fn assets_of(project: &Path, file: &ProjectFile) -> PathBuf {
    file.assets_dir(project.parent().unwrap_or(Path::new(".")))
}

fn truncate(text: &mut String, max: usize) {
    if let Some((at, _)) = text.char_indices().nth(max) {
        text.truncate(at);
    }
}

/// 12 ans dès que le jeu a des armes, 3 sinon : une proposition, que l'auteur corrige.
fn propose_age(assets: &Path) -> u8 {
    const WEAPONS: [&str; 4] = ["\"Weapon", "\"Gun", "\"Melee", "\"Explosive"];
    let files = se_assetpipe::refs::list_files(assets).unwrap_or_default();
    let armed = files
        .iter()
        .filter(|f| f.ends_with(".sescene") || f.ends_with(".seprefab"))
        .filter_map(|f| std::fs::read_to_string(assets.join(f)).ok())
        .any(|text| WEAPONS.iter().any(|w| text.contains(w)));
    if armed { 12 } else { 3 }
}

/// Commandes de `input.toml`, au clavier et à la souris, une ligne par action.
fn propose_keys(assets: &Path) -> Vec<KeyLine> {
    let Ok(map) = InputMap::load(assets.join("input.toml")) else {
        return Vec::new();
    };
    // Quatre directions, une ligne : à pied, puis au volant.
    let (mut walk, mut drive) = (Directions::default(), Directions::default());
    let (mut lines, mut comforts) = (Vec::new(), Vec::new());
    for action in map.actions() {
        let keys: Vec<String> = map
            .bindings(action)
            .iter()
            .filter(|b| !b.is_gamepad())
            .map(french_label)
            .fold(Vec::new(), |mut all, label| {
                if !all.contains(&label) {
                    all.push(label);
                }
                all
            });
        if keys.is_empty() {
            continue;
        }
        match action {
            "left" | "right" | "up" | "down" | "move_left" | "move_right" | "move_up"
            | "move_down" | "forward" | "back" => walk.add(keys),
            "race_throttle" | "race_brake" | "race_left" | "race_right" => drive.add(keys),
            _ => {
                let line = KeyLine {
                    keys: keys.join(" ou "),
                    action: action_name(action),
                };
                // On conduit très bien sans : à la fin de la liste.
                if action.starts_with("race_indicator") || action == "race_aids" {
                    comforts.push(line);
                } else {
                    lines.push(line);
                }
            }
        }
    }
    let moves = [walk.line("Se déplacer"), drive.line("Conduire")];
    let mut lines: Vec<KeyLine> = moves
        .into_iter()
        .flatten()
        .chain(lines)
        .chain(comforts)
        .collect();
    for line in &mut lines {
        truncate(&mut line.keys, 80);
        truncate(&mut line.action, 120);
    }
    lines.truncate(MAX_KEYS);
    lines
}

/// Touches des quatre directions.
#[derive(Default)]
struct Directions {
    letters: bool,
    arrows: bool,
    others: Vec<String>,
}

impl Directions {
    fn add(&mut self, keys: Vec<String>) {
        for key in keys {
            match key.as_str() {
                "Z" | "Q" | "S" | "D" => self.letters = true,
                "←" | "→" | "↑" | "↓" => self.arrows = true,
                _ => self.others.push(key),
            }
        }
    }

    /// « ZQSD ou flèches : `action` », si le jeu a ces touches.
    fn line(self, action: &str) -> Option<KeyLine> {
        let mut keys = Vec::new();
        keys.extend(self.letters.then(|| "ZQSD".to_owned()));
        keys.extend(self.arrows.then(|| "flèches".to_owned()));
        keys.extend(self.others);
        (!keys.is_empty()).then(|| KeyLine {
            keys: keys.join(" ou "),
            action: action.to_owned(),
        })
    }
}

/// Touche telle qu'elle est gravée sur un clavier français : la page est en français, et une
/// liaison désigne une place sur le clavier.
fn french_label(binding: &Binding) -> String {
    let label = binding.label();
    match label.as_str() {
        "W" => "Z".to_owned(),
        "Z" => "W".to_owned(),
        "A" => "Q".to_owned(),
        "Q" => "A".to_owned(),
        _ => label,
    }
}

/// Nom d'une action pour un joueur : les plus courantes sont traduites.
fn action_name(action: &str) -> String {
    let known = match action {
        "move" => "Se déplacer",
        "jump" => "Sauter",
        "fire" | "shoot" | "attack" => "Tirer ou frapper",
        "aim" => "Viser",
        "look" => "Regarder",
        "run" | "sprint" => "Courir",
        "crouch" => "S'accroupir",
        "use" | "interact" | "action" => "Agir",
        "reload" => "Recharger",
        "pause" | "menu" => "Pause",
        "map" => "Carte",
        "inventory" => "Inventaire",
        "race_throttle" | "throttle" => "Accélérer",
        "race_brake" | "brake" => "Freiner",
        "race_left" | "steer_left" => "Tourner à gauche",
        "race_right" | "steer_right" => "Tourner à droite",
        "race_handbrake" | "handbrake" => "Frein à main",
        "race_camera" | "camera" => "Changer de vue",
        "race_respawn" | "race_reset" | "reset" => "Remettre la voiture sur ses roues",
        "race_lights" => "Phares",
        "race_aids" => "Aides à la conduite",
        "race_indicator_left" => "Clignotant gauche",
        "race_indicator_right" => "Clignotant droit",
        "restart" => "Recommencer",
        "race_horn" | "horn" => "Klaxonner",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_owned();
    }
    let mut text = action.replace(['_', '.'], " ");
    if let Some(first) = text.get(..1) {
        let upper = first.to_uppercase();
        text.replace_range(..1, &upper);
    }
    text
}
