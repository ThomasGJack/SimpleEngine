//! Projets (phase 108) : ouvrir, créer, copier un exemple, sans relancer l'éditeur.
//!
//! Le serveur MCP, sa configuration et le journal IA de la session continuent d'un projet à
//! l'autre : l'IA qui crée un projet peut travailler dedans aussitôt.

use std::path::{Path, PathBuf};

use se_build::ProjectFile;
use se_mcp::BuildJobs;
use se_starter::{CreatedProject, RecentProjects};

use crate::state::{EditorState, Severity};

/// Projet ouvert.
#[derive(Debug, Clone)]
pub struct OpenProject {
    /// Dossier.
    pub dir: PathBuf,
    /// Fichier `.seproj`.
    pub file: PathBuf,
    /// Contenu du `.seproj`.
    pub settings: ProjectFile,
}

impl OpenProject {
    /// Projet du dossier `path`, ou du fichier `.seproj` `path`.
    ///
    /// # Errors
    /// Pas de `.seproj`, ou fichier invalide.
    pub fn load(path: &Path) -> Result<Self, String> {
        let file = if path.extension().is_some_and(|e| e == "seproj") {
            path.to_path_buf()
        } else {
            se_starter::project_file_in(path).map_err(|e| e.to_string())?
        };
        let settings = ProjectFile::load(&file).map_err(|e| e.to_string())?;
        let dir = file
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        Ok(Self {
            dir,
            file,
            settings,
        })
    }

    /// Dossier des assets.
    #[must_use]
    pub fn assets(&self) -> PathBuf {
        self.settings.assets_dir(&self.dir)
    }

    /// Scène de départ.
    #[must_use]
    pub fn start_scene(&self) -> PathBuf {
        self.assets().join(&self.settings.start_scene)
    }
}

impl EditorState {
    /// Ouvre le projet `path` (dossier ou `.seproj`) à la place du projet actuel et l'ajoute
    /// aux projets récents. Les modifications non enregistrées sont perdues : à vérifier avant.
    ///
    /// # Errors
    /// Projet illisible ; l'éditeur garde alors le projet actuel.
    pub fn open_project(&mut self, path: &Path) -> Result<(), String> {
        let project = OpenProject::load(path)?;
        self.stop_multiplayer();
        self.live_leave();
        self.collab_leave();
        let mut next = Self::new(project.assets(), self.mcp_config_path.clone())
            .map_err(|e| format!("{e:#}"))?;
        next.mcp = self.mcp.take();
        next.mcp_config = self.mcp_config.clone();
        next.mcp_error = self.mcp_error.take();
        next.mcp_log = std::mem::take(&mut self.mcp_log);
        next.console = std::mem::take(&mut self.console);
        next.autosave_interval = self.autosave_interval;
        next.project_generation = self.project_generation + 1;
        next.recent_file.clone_from(&self.recent_file);
        next.quality = self.quality;
        next.projects_dir.clone_from(&self.projects_dir);
        next.link_dir.clone_from(&self.link_dir);
        next.machine.clone_from(&self.machine);
        next.live_enable(self.team.live.enabled());
        next.team.bugs = std::mem::take(&mut self.team.bugs);
        // Un build lancé avant le changement continue : son résultat sera annoncé ici.
        if let Some(jobs) = self.engine.world.remove_resource::<BuildJobs>() {
            next.engine.world.insert_resource(jobs);
        }
        // Une publication commencée aussi ; le service d'essai reste ouvert.
        if let Some(desk) = self.engine.world.remove_resource::<se_mcp::PublishDesk>() {
            next.engine.world.insert_resource(desk);
        }
        next.keep_job_counters(self);
        *self = next;
        self.set_project(project);
        Ok(())
    }

    /// Note le projet ouvert, l'ajoute aux récents et ouvre sa scène de départ.
    pub fn set_project(&mut self, project: OpenProject) {
        let scene = project.start_scene();
        self.say(
            Severity::Info,
            format!(
                "projet « {} » ouvert : {}",
                project.settings.name,
                project.dir.display()
            ),
        );
        // La copie d'une version, ouverte pour un bug, n'est pas un projet de la personne.
        let copy = self.team.bugs.is_copy(&project.dir);
        if !copy {
            self.team.bugs.away = None;
        }
        if !copy
            && let Err(e) =
                RecentProjects::remember(&self.recent_file, &project.settings.name, &project.dir)
        {
            self.say(Severity::Warn, format!("projets récents : {e}"));
        }
        self.open_tuning(&project.dir);
        self.project = Some(project);
        self.open_scene(&scene);
        self.announce_compat();
    }

    /// Crée un projet depuis un modèle puis l'ouvre.
    ///
    /// # Errors
    /// Nom, dossier ou modèle refusé.
    pub fn create_project(
        &mut self,
        name: &str,
        parent: &Path,
        template: &str,
    ) -> Result<CreatedProject, String> {
        let created =
            se_starter::create_project(name, parent, template).map_err(|e| e.to_string())?;
        self.open_project(&created.dir)?;
        Ok(created)
    }

    /// Copie l'exemple `id` dans `parent` puis ouvre la copie.
    ///
    /// # Errors
    /// Exemple inconnu, copie impossible.
    pub fn open_example(&mut self, id: &str, parent: &Path) -> Result<CreatedProject, String> {
        let root = se_starter::engine_root()
            .ok_or("exemples introuvables : dossier « examples » absent de l'installation")?;
        let example = se_starter::example(&root, id).map_err(|e| e.to_string())?;
        let created = se_starter::copy_example(&example, parent).map_err(|e| e.to_string())?;
        self.open_project(&created.dir)?;
        Ok(created)
    }
}
