//! Écran **Projets** du hub (phase 108) : nouveau projet (nom, dossier, modèle) et projets
//! récents, partagés avec l'écran d'accueil de l'éditeur (`se_starter`).

use std::path::{Path, PathBuf};

use se_starter::{RecentProject, RecentProjects, TEMPLATES};

use super::model::{Action, Model};
use super::paint::{R, Weight};
use super::screens::{Frame, Kind, draw_logo, draw_wordmark, wrap};
use super::theme::*;
use super::{HEIGHT, WIDTH};

/// Champ de texte actif.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Name,
    Parent,
}

/// État de l'écran.
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectsForm {
    pub name: String,
    pub parent: String,
    /// Indice dans [`TEMPLATES`].
    pub template: usize,
    pub focus: Option<Field>,
    pub recent: Vec<RecentProject>,
    pub error: Option<String>,
}

impl Default for ProjectsForm {
    fn default() -> Self {
        Self {
            name: "Mon jeu".into(),
            parent: se_starter::default_projects_dir().display().to_string(),
            template: 0,
            focus: None,
            recent: Vec::new(),
            error: None,
        }
    }
}

impl ProjectsForm {
    /// Relit les projets récents et propose un nom libre.
    pub fn refresh(&mut self, recent_file: &Path) {
        self.recent = RecentProjects::load(recent_file)
            .projects
            .into_iter()
            .filter(RecentProject::exists)
            .collect();
        self.error = None;
        let parent = PathBuf::from(self.parent.trim());
        if let Some(name) = std::iter::once("Mon jeu".to_owned())
            .chain((2..100).map(|n| format!("Mon jeu {n}")))
            .find(|name| se_starter::planned_dir(name, &parent).is_ok())
        {
            self.name = name;
        }
    }

    /// Texte du champ actif.
    pub fn focused(&mut self) -> Option<&mut String> {
        match self.focus? {
            Field::Name => Some(&mut self.name),
            Field::Parent => Some(&mut self.parent),
        }
    }

    /// Dossier du futur projet, ou ce qui l'empêche.
    pub fn plan(&self) -> Result<PathBuf, String> {
        let parent = PathBuf::from(self.parent.trim());
        if !parent.is_absolute() {
            return Err("Indique un dossier complet, ou choisis-le avec « Parcourir… ».".into());
        }
        se_starter::planned_dir(&self.name, &parent).map_err(|e| e.to_string())
    }

    /// Crée le projet et rend son dossier.
    ///
    /// # Errors
    /// Nom ou dossier refusé, disque plein ou protégé.
    pub fn create(&self) -> Result<PathBuf, String> {
        self.plan()?;
        let template = &TEMPLATES[self.template.min(TEMPLATES.len() - 1)];
        se_starter::create_project(&self.name, Path::new(self.parent.trim()), template.id)
            .map(|p| p.dir)
            .map_err(|e| e.to_string())
    }
}

fn label(f: &mut Frame<'_, '_>, x: f32, y: f32, t: &str) {
    f.p.text(x, y, &t.to_uppercase(), Weight::SemiBold, 11.0, muted());
}

fn field(f: &mut Frame<'_, '_>, m: &Model, r: R, value: &str, which: Field) {
    let focused = m.projects.focus == Some(which);
    f.p.panel(r, 8.0, panel(), if focused { accent() } else { border() });
    let shown = f.p.ellipsize(value, Weight::Medium, 14.0, r.w - 24.0);
    let w =
        f.p.text(r.x + 12.0, r.y + 10.0, &shown, Weight::Medium, 14.0, text());
    if focused && (m.time * 2.0) as i64 % 2 == 0 {
        f.p.fill_rect(R::new(r.x + 13.0 + w, r.y + 10.0, 1.5, 18.0), accent());
    }
    f.hit(r, Action::FocusField(which));
}

pub(super) fn projects(f: &mut Frame<'_, '_>, m: &Model) {
    f.p.clear(bg());
    draw_logo(f.p, 18.0, 12.0, 24.0);
    let ww = draw_wordmark(f.p, 52.0, 14.0, 16.0);
    f.p.text(
        52.0 + ww + 6.0,
        14.0,
        "Projets",
        Weight::SemiBold,
        15.0,
        muted(),
    );
    f.p.fill_rect(R::new(0.0, 47.0, WIDTH, 1.0), panel_header());
    f.window_buttons();
    f.button(
        R::new(WIDTH - 200.0, 8.0, 104.0, 30.0),
        "Versions",
        Kind::Secondary,
        true,
        Action::ShowHub,
    );

    // Nouveau projet, à gauche.
    let (x, w) = (24.0, 500.0);
    f.p.text(x, 64.0, "Nouveau projet", Weight::ExtraBold, 20.0, text());
    let mut y = 100.0;
    label(f, x, y, "Modèle");
    y += 20.0;
    for (i, t) in TEMPLATES.iter().enumerate() {
        let r = R::new(x, y, w, 62.0);
        let on = m.projects.template == i;
        let fill = if on || f.hover(r) {
            panel_header()
        } else {
            panel()
        };
        f.p.panel(r, 10.0, fill, if on { accent() } else { border() });
        f.p.text(r.x + 16.0, r.y + 9.0, t.title, Weight::Bold, 14.0, text());
        for (n, line) in wrap(f.p, t.summary, Weight::Regular, 12.0, w - 32.0)
            .iter()
            .take(2)
            .enumerate()
        {
            f.p.text(
                r.x + 16.0,
                r.y + 28.0 + n as f32 * 15.0,
                line,
                Weight::Regular,
                12.0,
                muted(),
            );
        }
        f.hit(r, Action::PickTemplate(i));
        y += 70.0;
    }
    y += 6.0;
    label(f, x, y, "Nom");
    y += 18.0;
    field(f, m, R::new(x, y, w, 38.0), &m.projects.name, Field::Name);
    y += 50.0;
    label(f, x, y, "Dossier");
    y += 18.0;
    field(
        f,
        m,
        R::new(x, y, w - 120.0, 38.0),
        &m.projects.parent,
        Field::Parent,
    );
    f.button(
        R::new(x + w - 112.0, y, 112.0, 38.0),
        "Parcourir…",
        Kind::Secondary,
        true,
        Action::BrowseProjects,
    );
    y += 48.0;
    let plan = m.projects.plan();
    let installed = m.state.as_ref().is_some_and(|s| s.current.is_some());
    let (message, color) = match (&m.projects.error, &plan) {
        (Some(e), _) => (e.clone(), error()),
        (None, Err(e)) => (e.clone(), accent()),
        (None, Ok(_)) if !installed => (
            "Installe d'abord une version de SimpleEngine.".to_owned(),
            accent(),
        ),
        (None, Ok(dir)) => (dir.display().to_string(), muted()),
    };
    for (n, line) in wrap(f.p, &message, Weight::Regular, 12.0, w - 190.0)
        .iter()
        .take(3)
        .enumerate()
    {
        let line = f.p.ellipsize(line, Weight::Regular, 12.0, w - 190.0);
        f.p.text(x, y + n as f32 * 16.0, &line, Weight::Regular, 12.0, color);
    }
    f.button(
        R::new(x + w - 176.0, y, 176.0, 40.0),
        "Créer et ouvrir",
        Kind::Primary,
        plan.is_ok() && installed,
        Action::CreateProject,
    );

    // Projets récents, à droite.
    let (rx, rw) = (560.0, WIDTH - 560.0 - 24.0);
    f.p.text(rx, 64.0, "Projets récents", Weight::ExtraBold, 20.0, text());
    if m.projects.recent.is_empty() {
        f.p.text(
            rx,
            104.0,
            "Aucun projet pour l'instant.",
            Weight::Regular,
            13.0,
            muted(),
        );
    }
    let mut y = 102.0;
    for project in &m.projects.recent {
        if y + 50.0 > HEIGHT - 16.0 {
            break;
        }
        let r = R::new(rx, y, rw, 48.0);
        let hov = installed && f.hover(r);
        f.p.panel(
            r,
            8.0,
            if hov { panel_header() } else { panel() },
            if hov { accent() } else { border() },
        );
        let name = f.p.ellipsize(&project.name, Weight::Bold, 13.0, rw - 24.0);
        f.p.text(r.x + 12.0, r.y + 7.0, &name, Weight::Bold, 13.0, text());
        let path = project.path.display().to_string();
        let path = f.p.ellipsize(&path, Weight::Regular, 11.0, rw - 24.0);
        f.p.text(
            r.x + 12.0,
            r.y + 27.0,
            &path,
            Weight::Regular,
            11.0,
            muted(),
        );
        if installed {
            f.hit(r, Action::OpenProject(project.path.clone()));
        }
        y += 54.0;
    }
}
