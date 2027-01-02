//! Création d'un projet à partir d'un modèle.

use std::path::{Path, PathBuf};

use crate::templates::{Template, template};
use crate::{StarterError, recent};

/// Projet qui vient d'être créé ou copié.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreatedProject {
    /// Nom affiché.
    pub name: String,
    /// Dossier du projet.
    pub dir: PathBuf,
    /// Fichier `.seproj`.
    pub file: PathBuf,
}

/// Noms de fichiers réservés par Windows.
const RESERVED: [&str; 8] = ["con", "prn", "aux", "nul", "com1", "com2", "lpt1", "lpt2"];

/// Nom de dossier sûr sur tous les systèmes, dérivé du nom du projet.
///
/// # Errors
/// [`StarterError::BadName`] si aucun caractère n'est utilisable.
pub fn folder_name(name: &str) -> Result<String, StarterError> {
    let cleaned: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .map(|c| if r#"<>:"/\|?*"#.contains(c) { '-' } else { c })
        .take(60)
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ', '-']).to_owned();
    if !cleaned.chars().any(char::is_alphanumeric) {
        return Err(StarterError::BadName(name.to_owned()));
    }
    let stem = cleaned.split('.').next().unwrap_or(&cleaned).to_lowercase();
    Ok(if RESERVED.contains(&stem.as_str()) {
        format!("Jeu {cleaned}")
    } else {
        cleaned
    })
}

/// `parent`, s'il est complet : un chemin relatif créerait le projet là où le programme a été lancé.
pub(crate) fn complete(parent: &Path) -> Result<&Path, StarterError> {
    if parent.is_absolute() {
        Ok(parent)
    } else {
        Err(StarterError::RelativeFolder(parent.to_owned()))
    }
}

/// Dossier où sera créé le projet `name` dans `parent`, vérifié : libre ou vide.
///
/// # Errors
/// Nom invalide, dossier parent incomplet, dossier déjà rempli.
pub fn planned_dir(name: &str, parent: &Path) -> Result<PathBuf, StarterError> {
    let folder = folder_name(name)?;
    let dir = complete(parent)?.join(folder);
    let used = match std::fs::read_dir(&dir) {
        Ok(mut entries) => entries.next().is_some(),
        Err(_) => dir.exists(),
    };
    if used {
        Err(StarterError::AlreadyExists(dir))
    } else {
        Ok(dir)
    }
}

/// Lettre sans son accent ; les autres restent.
fn plain(c: char) -> &'static str {
    match c {
        'à' | 'á' | 'â' | 'ä' | 'ã' | 'å' => "a",
        'è' | 'é' | 'ê' | 'ë' => "e",
        'ì' | 'í' | 'î' | 'ï' => "i",
        'ò' | 'ó' | 'ô' | 'ö' | 'õ' | 'ø' => "o",
        'ù' | 'ú' | 'û' | 'ü' => "u",
        'ý' | 'ÿ' => "y",
        'ç' => "c",
        'ñ' => "n",
        'œ' => "oe",
        'æ' => "ae",
        'ß' => "ss",
        _ => "",
    }
}

/// Nom d'exécutable sans accent ni espace (`Mon été` → `MonEte`), `None` si rien ne reste.
fn executable_name(name: &str) -> Option<String> {
    let mut latin = String::new();
    for c in name.chars() {
        match plain(c.to_lowercase().next().unwrap_or(c)) {
            "" => latin.push(c),
            letters if c.is_uppercase() => latin.push_str(&letters.to_uppercase()),
            letters => latin.push_str(letters),
        }
    }
    let mut out = String::new();
    for word in latin.split(|c: char| !c.is_ascii_alphanumeric()) {
        let mut chars = word.chars();
        if let Some(first) = chars.next() {
            out.push(first.to_ascii_uppercase());
            out.push_str(chars.as_str());
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Un projet neuf a la vraie échelle de lumière (phase 186) ; un ancien garde la sienne.
const RENDER_SETTINGS: &[u8] = "# Lumière du projet : \"real\" donne au soleil, au ciel, aux lampes et aux écrans leur force\n\
     # réelle, et l'image s'habitue comme un œil. \"classic\" est l'ancienne échelle du moteur.\n\
     version = 1\n\
     light_scale = \"real\"\n"
    .as_bytes();

/// Texte du `.seproj` d'un projet créé depuis `template`.
fn project_text(name: &str, template: &Template) -> String {
    let quoted = |s: &str| toml::Value::String(s.to_owned()).to_string();
    let executable = executable_name(name).unwrap_or_else(|| "Jeu".to_owned());
    let mut text = format!(
        "# Projet SimpleEngine : double-clique sur ce fichier pour l'ouvrir dans l'éditeur.\n\
         version = 1\n\
         engine = \"{}\"\n\
         name = {}\n\
         game_version = \"0.1.0\"\n\
         executable = {}\n\
         assets = \"assets\"\n\
         start_scene = {}\n\
         filter = {}\n",
        env!("CARGO_PKG_VERSION"),
        quoted(name),
        quoted(&executable),
        quoted(template.start_scene),
        quoted(template.filter),
    );
    if !template.extra.is_empty() {
        text.push('\n');
        text.push_str(&crate::with_public_relay(template.extra));
    }
    text
}

fn write(path: &Path, content: &[u8]) -> Result<(), StarterError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(StarterError::io(dir))?;
    }
    std::fs::write(path, content).map_err(StarterError::io(path))
}

/// Crée le projet `name` dans un nouveau dossier de `parent`, à partir du modèle
/// `template_id` (voir [`crate::TEMPLATES`]).
///
/// # Errors
/// Nom ou modèle invalide, dossier déjà rempli, disque plein ou protégé.
pub fn create_project(
    name: &str,
    parent: &Path,
    template_id: &str,
) -> Result<CreatedProject, StarterError> {
    let template = template(template_id)?;
    let name = name.trim();
    let dir = planned_dir(name, parent)?;
    let generated = match template.generate {
        Some(generate) => generate(name).map_err(StarterError::Generate)?,
        None => Vec::new(),
    };
    for (path, content) in &generated {
        write(&dir.join("assets").join(path), content)?;
    }
    for file in template.files {
        write(&dir.join(file.path), file.content)?;
    }
    write(&dir.join("assets/render.toml"), RENDER_SETTINGS)?;
    write(
        &dir.join(".gitignore"),
        b".simpleengine/\ncaptures/\ndist/\n",
    )?;
    let file = dir.join(format!("{}.seproj", folder_name(name)?));
    // Écrit en dernier : un projet interrompu en route n'est pas pris pour un projet complet.
    write(&file, project_text(name, template).as_bytes())?;
    Ok(CreatedProject {
        name: name.to_owned(),
        dir,
        file,
    })
}

/// Fichier `.seproj` d'un dossier de projet (le premier par ordre alphabétique).
///
/// # Errors
/// [`StarterError::NotAProject`] s'il n'y en a pas.
pub fn project_file_in(dir: &Path) -> Result<PathBuf, StarterError> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(StarterError::io(dir))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file() && p.extension().is_some_and(|e| e == "seproj"))
        .collect();
    found.sort();
    found
        .into_iter()
        .next()
        .ok_or_else(|| StarterError::NotAProject(dir.to_path_buf()))
}

/// Nom affiché d'un projet, lu dans son `.seproj`.
///
/// # Errors
/// Fichier absent ou illisible.
pub fn project_name(file: &Path) -> Result<String, StarterError> {
    Ok(recent::read_head(file)?.name)
}
