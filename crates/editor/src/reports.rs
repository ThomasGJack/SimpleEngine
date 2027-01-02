//! Phase 226 : rapports de plantage et statistiques d'usage, avec l'accord de la personne.
//!
//! Deux choix séparés, refusés tant qu'elle n'a rien coché dans la fenêtre « Rapports et
//! statistiques ». Rien d'autre ne peut les changer : ni un outil MCP, ni un parcours, ni un
//! réglage de projet. Le lien n'est ouvert que par la vraie fenêtre de l'éditeur
//! ([`Reports::open`], appelé par le programme) ; un éditeur sans fenêtre n'en a pas.
//!
//! Ce qui part ne contient que des textes écrits par le moteur : voir `se_creator::strict` et
//! `se_debug::crash::step`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use se_creator::{
    CreatorLink, ENGINE_ERASE_DAYS, ENGINE_KEEP_DAYS, ENGINE_REPORTS_URL, Preview, engine_config,
    sha256_hex,
};
use se_debug::crash;
use serde_json::{Value, json};

use crate::palette::PaletteAction;
use crate::state::{EditorState, Severity};

/// Adresse d'essai du serveur, pour l'équipe : remplace celle du moteur.
pub const URL_VARIABLE: &str = "SE_RAPPORTS_URL";
/// Attente à la fermeture ; ce qui reste partira au prochain lancement.
const CLOSING: Duration = Duration::from_millis(1500);

/// Ce que l'éditeur envoie à l'équipe, et le choix de la personne.
pub struct Reports {
    link: CreatorLink,
    dir: PathBuf,
    /// Projet dont les noms sont effacés des rapports.
    named: u64,
}

impl Reports {
    /// Ouvre les rapports de l'éditeur. `data` : dossier de l'utilisateur.
    ///
    /// # Errors
    /// Adresse du serveur refusée.
    pub fn open(data: &Path) -> Result<Self, String> {
        let url = std::env::var(URL_VARIABLE).unwrap_or_else(|_| ENGINE_REPORTS_URL.to_owned());
        let crashes = crash::installed_dir().unwrap_or_else(|| crash::default_dir("editor"));
        Self::open_at(url.trim(), data, &crashes)
    }

    /// Comme [`Self::open`], avec l'adresse et le dossier des plantages.
    ///
    /// # Errors
    /// Adresse du serveur refusée.
    pub fn open_at(url: &str, data: &Path, crashes: &Path) -> Result<Self, String> {
        // Un accord donné pour un serveur ne vaut pas pour un autre : chacun a son dossier.
        let dir = data
            .join("rapports")
            .join(&sha256_hex(url.as_bytes())[..12]);
        let names = private_names(&se_starter::RecentProjects::load(
            &data.join(se_starter::RECENT_FILE),
        ));
        let link = CreatorLink::open_engine(engine_config(url), &dir, crashes, names)
            .map_err(|e| e.to_string())?;
        Ok(Self {
            link,
            dir: data.to_path_buf(),
            named: 0,
        })
    }

    /// Lien avec le serveur : choix, aperçu, envois.
    pub fn link(&mut self) -> &mut CreatorLink {
        &mut self.link
    }

    /// `true` quand il faut poser la question : un serveur existe et la personne n'a pas répondu.
    #[must_use]
    pub fn should_ask(&self) -> bool {
        self.link.has_server() && !self.link.consent().asked
    }

    /// Une image de l'éditeur vient d'être affichée.
    pub fn frame(&mut self, seconds: f32, project: u64) {
        if self.named != project {
            self.named = project;
            let recent = se_starter::RecentProjects::load(&self.dir.join(se_starter::RECENT_FILE));
            self.link.set_names(private_names(&recent));
        }
        self.link.frame(seconds);
    }

    /// Fermeture de l'éditeur.
    pub fn close(&mut self) {
        if let Err(e) = self.link.finish(CLOSING) {
            eprintln!("statistiques d'usage : {e}");
        }
    }
}

/// Noms à effacer de tout ce qui part : session, ordinateur, projets et leurs dossiers.
fn private_names(recent: &se_starter::RecentProjects) -> Vec<String> {
    let mut names: Vec<String> = ["USERNAME", "USER", "LOGNAME", "COMPUTERNAME", "HOSTNAME"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .collect();
    names.extend(std::fs::read_to_string("/etc/hostname").ok());
    let last = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    for home in ["HOME", "USERPROFILE"] {
        names.extend(std::env::var_os(home).and_then(|h| last(Path::new(&h))));
    }
    for project in &recent.projects {
        names.push(project.name.clone());
        names.extend(last(&project.path));
    }
    for name in &mut names {
        *name = name.trim().to_owned();
    }
    names.retain(|n| !n.is_empty());
    // Les plus longs d'abord : « Château Hanté » avant « Château ».
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    names.dedup();
    names
}

/// Nom d'une action de l'éditeur dans les statistiques. `None` : rien d'utile à compter.
fn feature(action: &PaletteAction) -> Option<&'static str> {
    Some(match action {
        PaletteAction::Focus(tab) | PaletteAction::Detach(tab) => tab.title(),
        PaletteAction::PlayMultiplayer => "Essai à plusieurs",
        PaletteAction::NewEntity => "Nouvel objet",
        PaletteAction::Duplicate => "Dupliquer",
        PaletteAction::Group => "Grouper",
        PaletteAction::Undo => "Annuler",
        PaletteAction::Redo => "Rétablir",
        PaletteAction::Save => "Enregistrer",
        PaletteAction::Play => "Lecture",
        PaletteAction::Build => "Exporter",
        PaletteAction::Shot => "Capture d'écran",
        PaletteAction::LightBake => "Lumière précalculée",
        PaletteAction::LightMeter => "Luxmètre",
        PaletteAction::SortView => "Ce que le moteur dessine",
        PaletteAction::Learn => "Apprendre",
        _ => return None,
    })
}

/// Nom d'outil MCP tel qu'il est écrit dans le moteur.
fn tool_name(asked: &str) -> Option<&'static str> {
    static NAMES: OnceLock<HashSet<&'static str>> = OnceLock::new();
    NAMES
        .get_or_init(|| {
            let engine = se_mcp::tool_defs().into_iter().map(|t| t.name);
            let editor = crate::mcp_tools::editor_tool_defs().into_iter();
            engine.chain(editor.map(|t| t.name)).collect()
        })
        .get(asked)
        .copied()
}

impl EditorState {
    /// Note qu'une fonction de l'éditeur a servi : étape d'un éventuel rapport de plantage, et
    /// statistiques si la personne les accepte.
    pub fn used(&mut self, what: &'static str) {
        crash::step(what);
        if let Some(reports) = &mut self.reports {
            reports.link.tool(what);
        }
    }

    pub(crate) fn used_action(&mut self, action: &PaletteAction) {
        if let Some(what) = feature(action) {
            self.used(what);
        }
    }

    pub(crate) fn used_tool(&mut self, tool: &str) {
        if let Some(name) = tool_name(tool) {
            self.used(name);
        }
    }

    /// Choix de la personne, fait dans la fenêtre. Aucun outil MCP n'arrive ici.
    pub(crate) fn answer_reports(&mut self, crashes: bool, usage: bool) {
        let Some(reports) = &mut self.reports else {
            return;
        };
        let link = &mut reports.link;
        if let Err(e) = link
            .answer(crashes, usage)
            .and_then(|()| link.start_session())
        {
            self.say(Severity::Error, format!("choix non enregistré : {e}"));
        }
    }

    /// Réponse de l'outil `reports_status` : les deux choix et l'aperçu, en lecture seule.
    pub(crate) fn reports_status(&mut self) -> Value {
        let rule =
            "seule la personne peut changer ces choix : Paramètres > Rapports et statistiques";
        let Some(reports) = &mut self.reports else {
            return json!({
                "available": false, "crashes": false, "usage": false, "answered": false,
                "note": format!("éditeur sans fenêtre : rien n'est envoyé ; {rule}"),
            });
        };
        let link = &mut reports.link;
        let sent = link.sent();
        let preview: Preview = link.preview();
        json!({
            "available": link.has_server(),
            "crashes": link.consent().crashes,
            "usage": link.consent().stats,
            "answered": link.consent().asked,
            "keep_days": ENGINE_KEEP_DAYS,
            "erase_days": ENGINE_ERASE_DAYS,
            "sent_since_launch": sent.done,
            "last_error": sent.last_error,
            "preview": preview.to_json(),
            "note": rule,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_written_in_the_engine_are_counted() {
        assert_eq!(tool_name("capture_view"), Some("capture_view"));
        assert_eq!(tool_name("mon projet secret"), None);
        assert_eq!(feature(&PaletteAction::Open("boss.sescene".into())), None);
    }

    #[test]
    fn project_names_and_folders_are_hidden() {
        let mut recent = se_starter::RecentProjects::default();
        recent.push("Château Hanté", Path::new("/jeux/chateau-hante"));
        let names = private_names(&recent);
        for name in ["Château Hanté", "chateau-hante"] {
            assert!(names.iter().any(|n| n == name), "{names:?}");
        }
    }
}
