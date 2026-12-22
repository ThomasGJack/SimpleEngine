//! Scènes du projet (phase 109) : en créer une vide, choisir celle qui s'ouvre au lancement
//! du jeu ; retrouver et lancer le jeu compilé.

use std::path::PathBuf;

use se_build::ProjectFile;
use se_command::Command;

use crate::state::{EditorState, Severity};

/// Scène sans entité.
const EMPTY_SCENE: &str = "{\n  \"version\": 1,\n  \"entities\": []\n}\n";

/// Nom de fichier tiré d'un nom écrit par l'utilisateur : lettres sans accent, chiffres et
/// tirets ; `None` si rien ne reste.
#[must_use]
pub fn file_stem(name: &str) -> Option<String> {
    let mut stem = String::new();
    for c in name.to_lowercase().chars() {
        let plain = match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_ascii_alphanumeric() => c,
            _ => '-',
        };
        if plain != '-' || !(stem.is_empty() || stem.ends_with('-')) {
            stem.push(plain);
        }
    }
    let stem = stem.trim_end_matches('-');
    (!stem.is_empty()).then(|| stem.to_owned())
}

/// `text` (un `.seproj`) avec une autre scène de départ ; commentaires et ordre gardés.
fn with_start_scene(text: &str, scene: &str) -> Option<String> {
    let mut found = false;
    let mut in_section = false;
    let mut out = String::with_capacity(text.len() + scene.len());
    for line in text.split_inclusive('\n') {
        in_section |= line.trim_start().starts_with('[');
        let key = line.split('=').next().unwrap_or_default().trim();
        if !found && !in_section && key == "start_scene" {
            found = true;
            out.push_str(&format!("start_scene = \"{scene}\""));
            out.push_str(if line.ends_with("\r\n") { "\r\n" } else { "\n" });
        } else {
            out.push_str(line);
        }
    }
    found.then_some(out)
}

impl EditorState {
    /// Fichier que créerait [`Self::create_scene`] pour ce nom.
    ///
    /// # Errors
    /// Nom sans lettre ni chiffre, ou scène déjà existante.
    pub fn planned_scene(&self, name: &str) -> Result<PathBuf, String> {
        let stem = file_stem(name)
            .ok_or("donner un nom à la scène, avec au moins une lettre ou un chiffre")?;
        let path = self.assets_root.join(format!("scenes/{stem}.sescene"));
        if path.exists() {
            return Err(format!("la scène « scenes/{stem}.sescene » existe déjà"));
        }
        Ok(path)
    }

    /// Crée une scène vide dans `scenes/` et l'ouvre ; avec `start`, le jeu démarre dessus.
    /// Les modifications non enregistrées de la scène ouverte sont perdues : à vérifier avant.
    ///
    /// # Errors
    /// Nom refusé, scène existante, fichier impossible à écrire.
    pub fn create_scene(&mut self, name: &str, start: bool) -> Result<PathBuf, String> {
        let path = self.planned_scene(name)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("« {} » : {e}", dir.display()))?;
        }
        se_core::write_atomic(&path, EMPTY_SCENE)
            .map_err(|e| format!("« {} » : {e}", path.display()))?;
        self.open_scene(&path);
        if start {
            self.set_start_scene(None)?;
        }
        Ok(path)
    }

    /// Le jeu démarre sur `scene` (relative aux assets), ou sur la scène ouverte si `None`.
    /// Modifie une ligne du `.seproj`, le reste est gardé tel quel. Annulable.
    ///
    /// # Errors
    /// Aucun projet ouvert, scène introuvable ou jamais enregistrée.
    pub fn set_start_scene(&mut self, scene: Option<&str>) -> Result<String, String> {
        let project = self
            .project
            .clone()
            .ok_or("aucun projet ouvert : ouvrir un projet avec un fichier .seproj")?;
        let scene = match scene {
            Some(scene) => scene.replace('\\', "/"),
            None => self
                .scene_path
                .as_ref()
                .and_then(|p| p.strip_prefix(&self.assets_root).ok())
                .map(|p| p.display().to_string().replace('\\', "/"))
                .ok_or("enregistrer la scène dans le projet d'abord")?,
        };
        if !scene.ends_with(".sescene") || !self.assets_root.join(&scene).is_file() {
            let mut known: Vec<String> = std::fs::read_dir(self.assets_root.join("scenes"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".sescene"))
                .map(|n| format!("scenes/{n}"))
                .collect();
            known.sort();
            return Err(format!(
                "scène « {scene} » introuvable ; scènes du projet : {}",
                known.join(", ")
            ));
        }
        let shown = project.file.display();
        let text =
            std::fs::read_to_string(&project.file).map_err(|e| format!("« {shown} » : {e}"))?;
        let text = with_start_scene(&text, &scene)
            .ok_or_else(|| format!("« {shown} » : ligne « start_scene » absente"))?;
        let settings =
            ProjectFile::from_toml(&text, &shown.to_string()).map_err(|e| e.to_string())?;
        self.execute(Command::WriteFile {
            path: shown.to_string(),
            contents: Some(text.into_bytes()),
        })
        .ok_or_else(|| format!("« {shown} » : écriture impossible"))?;
        if let Some(open) = &mut self.project {
            open.settings = settings;
        }
        self.say(Severity::Info, format!("le jeu démarre sur « {scene} »"));
        Ok(scene)
    }

    /// Dossier du dernier jeu compilé : celui du build de cette session, sinon `dist/`.
    #[must_use]
    pub fn built_folder(&self) -> Option<PathBuf> {
        if let Some(game) = se_mcp::last_build_output(&self.engine.world) {
            // Jeu en ligne : « game » et « serveur » sont côte à côte.
            return Some(match game.dir.parent() {
                Some(parent) if parent.join("serveur").is_dir() => parent.to_path_buf(),
                _ => game.dir,
            });
        }
        let dist = self.project.as_ref()?.dir.join("dist");
        dist.is_dir().then_some(dist)
    }

    /// Ouvre le dossier du jeu compilé dans l'explorateur de fichiers.
    pub fn open_built_folder(&mut self) {
        let Some(dir) = self.built_folder() else {
            self.say(
                Severity::Warn,
                "aucun jeu compilé pour l'instant : clique sur Build d'abord",
            );
            return;
        };
        if let Err(e) = se_starter::open_folder(&dir) {
            self.say(Severity::Error, format!("{} : {e}", dir.display()));
        }
    }

    /// Lance le jeu compilé pendant cette session.
    ///
    /// # Errors
    /// Aucun build terminé, ou programme impossible à lancer.
    pub fn run_built_game(&self) -> Result<String, String> {
        let game = se_mcp::last_build_output(&self.engine.world)
            .ok_or("aucun jeu compilé depuis l'ouverture de l'éditeur : lancer un build d'abord")?;
        if game.executable.extension().is_some_and(|e| e == "apk") {
            return Err(format!(
                "« {} » se joue sur un téléphone Android : y copier ce fichier et l'ouvrir, ou \
                 « adb install -r » avec le téléphone branché",
                game.executable.display()
            ));
        }
        std::process::Command::new(&game.executable)
            .current_dir(&game.dir)
            .spawn()
            .map(|_| format!("jeu lancé : {}", game.executable.display()))
            .map_err(|e| format!("« {} » : {e}", game.executable.display()))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn names_become_plain_file_names() {
        assert_eq!(file_stem("carré").as_deref(), Some("carre"));
        assert_eq!(
            file_stem("Ma porte (copie)").as_deref(),
            Some("ma-porte-copie")
        );
        assert_eq!(file_stem("★"), None);
    }

    #[test]
    fn only_the_start_scene_line_changes() {
        let text =
            "# Mon jeu\nversion = 1\nstart_scene = \"scenes/a.sescene\"\n\n[x]\nstart_scene = 2\n";
        let new = with_start_scene(text, "scenes/b.sescene").unwrap();
        assert_eq!(new, text.replacen("scenes/a", "scenes/b", 1));
        assert!(with_start_scene("version = 1\n", "x").is_none());
    }
}
