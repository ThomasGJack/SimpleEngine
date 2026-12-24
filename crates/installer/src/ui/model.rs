//! État de l'interface et actions. Aucun effet de bord ici : [`super::app`] exécute les
//! actions, les écrans ne font que dessiner le modèle.

use std::collections::VecDeque;
use std::path::PathBuf;

use super::projects::{Field, ProjectsForm};
use crate::install::Progress;
use crate::payload::{Component, PayloadManifest};
use crate::releases::Release;
use crate::state::{Channel, InstallState, SystemOptions};

/// Écran affiché.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Screen {
    /// Première page du moteur installé : mise à jour, ouvrir, projets récents.
    Home,
    /// Installation en un clic.
    Braise,
    /// Vitrine pendant la copie (installation, mise à jour, réparation).
    Atelier,
    /// Gestionnaire de versions.
    Hub,
    /// Nouveau projet et projets récents.
    Projects,
}

/// Case à cocher d'intégration système.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SysToggle {
    Desktop,
    StartMenu,
    FileAssociation,
}

/// Ce que l'utilisateur a demandé (clic, touche).
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Close,
    Minimize,
    /// Glisser la fenêtre (barre de titre).
    Drag,
    Install,
    ToggleOptions,
    BrowseFolder,
    FocusPath,
    ToggleComponent(String),
    ToggleSys(SysToggle),
    ToggleLicense,
    OpenUrl(String),
    CancelWork,
    /// Revenir à l'écran précédent après une erreur.
    Back,
    Launch,
    Repair,
    Update(String),
    InstallSide(String),
    UseVersion(String),
    RemoveVersion(String),
    AskUninstall,
    ConfirmUninstall,
    CancelConfirm,
    SetChannel(Channel),
    RetryFetch,
    CreateShortcuts,
    ShowProjects,
    ShowHub,
    ShowHome,
    /// Coupe ou remet les animations.
    ToggleMotion,
    FocusField(Field),
    PickTemplate(usize),
    BrowseProjects,
    CreateProject,
    OpenProject(PathBuf),
}

/// État d'une requête réseau.
#[derive(Debug, Clone, PartialEq)]
pub enum Fetch<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// Ce que l'accueil sait des mises à jour.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateStatus {
    Checking,
    UpToDate,
    Available(Release),
    /// Pas de connexion, ou GitHub ne répond pas.
    Unknown,
}

/// Avancement d'un composant sur l'écran Atelier.
#[derive(Debug, Clone, PartialEq)]
pub struct ComponentRow {
    pub id: String,
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub state: RowState,
}

/// État d'une ligne de composant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Waiting,
    Running,
    Verified,
}

/// Écran Atelier : une tâche longue en cours.
#[derive(Debug, Clone, PartialEq)]
pub struct Work {
    /// « Installation en cours », « Téléchargement de 0.2.0 »…
    pub title: String,
    pub version: String,
    pub done: u64,
    pub total: u64,
    pub rows: Vec<ComponentRow>,
    pub log: VecDeque<String>,
    /// Secondes écoulées depuis le début (pour estimer le temps restant).
    pub elapsed: f32,
    pub error: Option<String>,
    pub cancelling: bool,
}

impl Work {
    pub fn new(title: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            version: version.into(),
            done: 0,
            total: 0,
            rows: Vec::new(),
            log: VecDeque::new(),
            elapsed: 0.0,
            error: None,
            cancelling: false,
        }
    }

    /// Téléchargement de l'archive `file` : une seule ligne, puis l'installation prend la suite.
    pub fn download(version: &str, file: String) -> Self {
        let mut work = Self::new(format!("Téléchargement de {version}"), version);
        work.rows = vec![ComponentRow {
            id: "download".into(),
            name: "Archive de SimpleEngine".into(),
            done: 0,
            total: 0,
            state: RowState::Running,
        }];
        work.log = VecDeque::from([file, "Connexion à GitHub…".to_string()]);
        work
    }

    /// Avancement du téléchargement, en octets.
    pub fn downloaded(&mut self, done: u64, total: u64) {
        self.done = done;
        self.total = total;
        if let Some(r) = self.rows.first_mut() {
            r.done = done;
            r.total = total;
        }
        if let Some(line) = self.log.get_mut(1) {
            *line = if done < total {
                format!("reçu     {}", sizes(done, total))
            } else {
                "sha256   vérifié à la réception".into()
            };
        }
    }

    /// Fraction terminée (0 → 1).
    pub fn fraction(&self) -> f32 {
        if self.total == 0 {
            0.0
        } else {
            (self.done as f64 / self.total as f64).clamp(0.0, 1.0) as f32
        }
    }

    /// « Environ 40 secondes restantes ».
    pub fn remaining_text(&self) -> String {
        let f = self.fraction();
        if f < 0.03 || self.elapsed < 1.0 {
            return "Estimation du temps restant…".into();
        }
        let left = (self.elapsed / f - self.elapsed).max(0.0).round() as u64;
        match left {
            0..=4 => "Presque terminé".into(),
            5..=59 => format!("Environ {left} secondes restantes"),
            _ => format!("Environ {} min restantes", left.div_ceil(60)),
        }
    }

    pub fn push_log(&mut self, line: String) {
        self.log.push_back(line);
        while self.log.len() > 3 {
            self.log.pop_front();
        }
    }

    /// Applique un événement de l'installation.
    pub fn apply(&mut self, p: &Progress, names: &[Component]) {
        let name_of = |id: &str| {
            names
                .iter()
                .find(|c| c.id == id)
                .map(|c| c.name.clone())
                .unwrap_or_else(|| id.to_string())
        };
        match p {
            Progress::Start {
                total_bytes,
                components,
                sizes,
            } => {
                self.log.clear();
                self.total = *total_bytes;
                self.done = 0;
                self.rows = components
                    .iter()
                    .zip(sizes)
                    .map(|(id, size)| ComponentRow {
                        id: id.clone(),
                        name: name_of(id),
                        done: 0,
                        total: *size,
                        state: RowState::Waiting,
                    })
                    .collect();
            }
            Progress::Component { id } => {
                if let Some(r) = self.rows.iter_mut().find(|r| &r.id == id) {
                    r.state = RowState::Running;
                }
            }
            Progress::Bytes {
                path,
                component,
                done_bytes,
                file_done,
                file_size,
            } => {
                self.done = *done_bytes;
                // Les composants se suivent : ce qui précède celui-ci est déjà écrit.
                let before: u64 = self
                    .rows
                    .iter()
                    .take_while(|r| &r.id != component)
                    .map(|r| r.total)
                    .sum();
                if let Some(r) = self.rows.iter_mut().find(|r| &r.id == component) {
                    r.done = done_bytes.saturating_sub(before);
                }
                let line = format!("extrait  {path}  {}", sizes(*file_done, *file_size));
                match self.log.back_mut() {
                    Some(last) if last.starts_with(&format!("extrait  {path}  ")) => *last = line,
                    _ => self.push_log(line),
                }
            }
            Progress::Verified { path } => {
                if let Some(last) = self.log.back_mut()
                    && last.starts_with(&format!("extrait  {path}  "))
                {
                    *last = format!("sha256   {path}  ok");
                } else {
                    self.push_log(format!("sha256   {path}  ok"));
                }
            }
            Progress::ComponentDone { id } => {
                if let Some(r) = self.rows.iter_mut().find(|r| &r.id == id) {
                    r.state = RowState::Verified;
                }
            }
        }
    }
}

fn sizes(done: u64, total: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    if total >= 1024 * 1024 {
        format!("{:.1} / {:.0} Mo", done as f64 / MB, total as f64 / MB).replace('.', ",")
    } else {
        format!("{} / {} Ko", done / 1024, total.div_ceil(1024))
    }
}

/// Une boîte de confirmation.
#[derive(Debug, Clone, PartialEq)]
pub struct Confirm {
    pub title: String,
    pub body: String,
    /// Vide : simple message, avec le seul bouton « Compris ».
    pub confirm_label: String,
}

impl Confirm {
    /// Message à lire, sans choix. Le texte d'une erreur devient une phrase.
    pub fn message(title: impl Into<String>, body: impl Into<String>) -> Self {
        let body: String = body.into();
        let mut chars = body.chars();
        let body = chars.next().map_or_else(String::new, |c| {
            c.to_uppercase().chain(chars).collect::<String>()
        });
        Self {
            title: title.into(),
            body,
            confirm_label: String::new(),
        }
    }
}

/// Tout l'état de l'interface.
#[derive(Debug, Clone)]
pub struct Model {
    pub screen: Screen,
    /// Manifeste de la charge utile embarquée (installeur complet).
    pub payload: Option<PayloadManifest>,
    pub root: PathBuf,
    pub root_text: String,
    pub path_focused: bool,
    pub selected: Vec<String>,
    pub system: SystemOptions,
    pub license_ok: bool,
    pub show_options: bool,
    pub work: Work,
    /// Écran à réafficher après une erreur dans l'Atelier.
    pub back_to: Screen,
    pub state: Option<InstallState>,
    pub releases: Fetch<Vec<Release>>,
    pub channel: Channel,
    pub confirm: Option<Confirm>,
    /// Message en bas du hub (« Réparation terminée : 2 fichiers réécrits »).
    pub notice: Option<String>,
    /// Il manque un raccourci : le hub propose de le recréer.
    pub shortcuts_missing: bool,
    /// L'éditeur démarre : ce qu'il ouvre (« Mon jeu », « SimpleEngine »).
    pub opening: Option<String>,
    /// Écran Projets.
    pub projects: ProjectsForm,
    /// Temps total en secondes (animations).
    pub time: f32,
}

impl Model {
    /// Modèle de départ : Braise si une charge utile est embarquée et pas encore installée, sinon
    /// l'Accueil. Sans rien à ouvrir, le Hub.
    pub fn new(
        payload: Option<PayloadManifest>,
        root: PathBuf,
        state: Option<InstallState>,
    ) -> Self {
        let screen = match (&payload, &state) {
            (Some(_), None) => Screen::Braise,
            (Some(p), Some(s)) if s.find(&p.engine_version).is_err() => Screen::Braise,
            (_, Some(s)) if s.current_version().is_some() => Screen::Home,
            _ => Screen::Hub,
        };
        let selected = payload
            .as_ref()
            .map(PayloadManifest::default_components)
            .unwrap_or_default();
        let channel = state.as_ref().map(|s| s.channel).unwrap_or_default();
        let system = state.as_ref().map(|s| s.system.clone()).unwrap_or_default();
        Self {
            screen,
            payload,
            root_text: root.display().to_string(),
            root,
            path_focused: false,
            selected,
            system,
            license_ok: true,
            show_options: false,
            work: Work::new("Installation en cours", ""),
            back_to: Screen::Braise,
            state,
            releases: Fetch::Loading,
            channel,
            confirm: None,
            notice: None,
            shortcuts_missing: false,
            opening: None,
            projects: ProjectsForm::default(),
            time: 0.0,
        }
    }

    /// Taille de la sélection actuelle.
    pub fn selected_size(&self) -> u64 {
        self.payload
            .as_ref()
            .map(|p| p.size_of(&self.selected))
            .unwrap_or(0)
    }

    /// Composants de la charge utile embarquée.
    pub fn components(&self) -> Vec<Component> {
        self.payload
            .as_ref()
            .map(|p| p.components.clone())
            .unwrap_or_default()
    }

    /// Mise à jour à proposer pour la version courante, sur le canal choisi.
    pub fn update_status(&self) -> UpdateStatus {
        let current = self.state.as_ref().and_then(|s| s.current.as_deref());
        match (&self.releases, current) {
            (Fetch::Loading, _) => UpdateStatus::Checking,
            (Fetch::Failed(_), _) | (_, None) => UpdateStatus::Unknown,
            (Fetch::Ready(list), Some(cur)) => crate::releases::update_for(list, self.channel, cur)
                // Publiée, mais son archive pour ce système n'est pas encore en ligne.
                .filter(|r| r.asset(&r.portable_name(crate::current_target())).is_ok())
                .cloned()
                .map_or(UpdateStatus::UpToDate, UpdateStatus::Available),
        }
    }

    /// Animations voulues.
    pub fn motion(&self) -> bool {
        self.state.as_ref().is_none_or(|s| s.animations)
    }

    /// Vrai si l'écran bouge en continu, même sans animation : une tâche avance.
    pub fn animating(&self) -> bool {
        self.screen == Screen::Atelier
            || self.opening.is_some()
            || (matches!(self.screen, Screen::Hub | Screen::Home)
                && self.releases == Fetch::Loading)
    }
}
