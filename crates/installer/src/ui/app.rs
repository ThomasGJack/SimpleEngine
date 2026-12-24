//! La fenêtre : `winit` (événements) + `softbuffer` (affichage de l'image logicielle).
//! Les opérations longues (installation, téléchargement, liste des releases) tournent
//! dans des fils séparés et renvoient leurs messages par [`EventLoopProxy`].

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::window::{Icon, Window, WindowId};

use super::fx::Fx;
use super::model::{Action, Confirm, Fetch, Model, Screen, SysToggle, Work};
use super::paint::{Fonts, Painter, R};
use super::screens::{self, Pointer, Slides};
use super::{HEIGHT, WIDTH};
use crate::error::{Result, SetupError};
use crate::install::{self, InstallRequest, Progress};
use crate::payload::Payload;
use crate::releases::{self, Release};
use crate::state::InstallState;
use crate::system;

/// Messages des tâches de fond.
#[derive(Debug)]
pub enum Msg {
    Progress(Progress),
    Download {
        done: u64,
        total: u64,
    },
    WorkDone(std::result::Result<Installed, String>),
    Releases(std::result::Result<Vec<Release>, String>),
    Picked(Option<PathBuf>),
    ProjectsFolder(Option<PathBuf>),
    Notice(String, Option<InstallState>),
    ShortcutsMissing(bool),
    /// Les raccourcis d'une ancienne version viennent d'être ramenés à un seul.
    OneShortcut,
}

/// Pendant un mouvement : 60 images par seconde.
const FAST: Duration = Duration::from_micros(16_667);
/// Braises seules, curseur de saisie : la moitié suffit et ménage le processeur.
const CALM: Duration = Duration::from_millis(33);
/// Sans un geste pendant ce temps, le décor s'arrête.
const REST: Duration = Duration::from_secs(30);

/// Fin d'une installation : état, phrase de succès, et ce qui n'a pas pu se faire.
type Installed = (InstallState, String, Option<String>);

struct App {
    model: Model,
    fonts: Fonts,
    slides: Slides,
    /// Exécutable courant (porte la charge utile embarquée, s'il y en a une).
    exe: PathBuf,
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    pointer: Pointer,
    fx: Fx,
    /// Éditeur en cours de démarrage.
    launched: Option<system::Launched>,
    /// Fenêtre au premier plan, et heure du dernier geste : sinon, les braises se reposent.
    focused: bool,
    touched: Instant,
    /// Heure de l'image suivante.
    next: Instant,
    hits: Vec<R>,
    modifiers: ModifiersState,
    proxy: EventLoopProxy<Msg>,
    cancel: Arc<AtomicBool>,
    busy: bool,
    close_when_idle: bool,
    started: Instant,
    /// Début de l'étape en cours (téléchargement, puis installation).
    step: Instant,
    error: Option<String>,
}

/// Ouvre la fenêtre de SimpleEngine Setup et rend la main à la fermeture.
///
/// `ask` : question ou message à montrer d'abord, sur le hub.
///
/// `versions` : ouvre la page des versions au lieu de l'accueil.
pub fn run(
    exe: PathBuf,
    root: Option<PathBuf>,
    ask: Option<Confirm>,
    versions: bool,
) -> Result<()> {
    let payload = Payload::from_exe(&exe).ok().map(|p| p.manifest);
    let root = root.unwrap_or_else(crate::state::detect_root);
    let state = InstallState::load(&root)?;
    let mut model = Model::new(payload, root, state);
    if (ask.is_some() || versions) && model.state.is_some() {
        model.screen = Screen::Hub;
        model.confirm = ask;
    }
    model
        .projects
        .refresh(&se_starter::RecentProjects::default_file());
    se_starter::check_window_libraries().map_err(|e| SetupError::System(e.to_string()))?;
    let event_loop = EventLoop::<Msg>::with_user_event()
        .build()
        .map_err(|e| SetupError::System(format!("fenêtre impossible à créer : {e}")))?;
    let mut app = App {
        model,
        fonts: Fonts::load()?,
        slides: Slides::load()?,
        exe,
        window: None,
        surface: None,
        pointer: Pointer::default(),
        fx: Fx::moving(),
        launched: None,
        focused: true,
        touched: Instant::now(),
        next: Instant::now(),
        hits: Vec::new(),
        modifiers: ModifiersState::empty(),
        proxy: event_loop.create_proxy(),
        cancel: Arc::new(AtomicBool::new(false)),
        busy: false,
        close_when_idle: false,
        started: Instant::now(),
        step: Instant::now(),
        error: None,
    };
    if matches!(app.model.screen, Screen::Hub | Screen::Home) {
        app.fetch_releases();
        app.keep_one_shortcut();
        app.look_for_shortcuts();
    }
    event_loop
        .run_app(&mut app)
        .map_err(|e| SetupError::System(format!("boucle de la fenêtre : {e}")))?;
    match app.error {
        Some(e) => Err(SetupError::System(e)),
        None => Ok(()),
    }
}

fn window_icon(fonts: &Fonts) -> Option<Icon> {
    let mut p = Painter::new(64.0, 64.0, 1.0, fonts).ok()?;
    p.logo(0.0, 0.0, 64.0);
    Icon::from_rgba(p.to_rgba(), 64, 64).ok()
}

impl App {
    fn fetch_releases(&mut self) {
        self.model.releases = Fetch::Loading;
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let r = releases::fetch_releases().map_err(|e| e.to_string());
            let _ = proxy.send_event(Msg::Releases(r));
        });
    }

    fn look_for_shortcuts(&self) {
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            if let Ok(missing) = system::shortcuts_missing() {
                let _ = proxy.send_event(Msg::ShortcutsMissing(missing));
            }
        });
    }

    /// Installation mise à jour par la 0.2.1 ou avant : un seul raccourci, vers cette page.
    fn keep_one_shortcut(&self) {
        if self.model.state.as_ref().is_none_or(|s| s.one_shortcut) {
            return;
        }
        let root = self.model.root.clone();
        let proxy = self.proxy.clone();
        std::thread::spawn(move || match system::keep_one_shortcut(&root) {
            Ok(true) => {
                let _ = proxy.send_event(Msg::OneShortcut);
            }
            Ok(false) => {}
            // Nouvel essai au prochain lancement.
            Err(e) => eprintln!("SimpleEngine : {e}"),
        });
    }

    /// L'éditeur démarre : la page le dit, et se ferme quand il est affiché.
    fn opening(&mut self, what: String, launched: Result<system::Launched>) {
        match launched {
            Ok(l) => {
                self.launched = Some(l);
                self.model.opening = Some(what);
                self.touched = Instant::now();
            }
            Err(e) => self.model.confirm = Some(failure("SimpleEngine ne démarre pas", &e)),
        }
    }

    /// L'éditeur est-il affiché ?
    fn watch_editor(&mut self, event_loop: &ActiveEventLoop) {
        let Some(launched) = &mut self.launched else {
            return;
        };
        match launched.poll() {
            Ok(false) => {}
            Ok(true) => event_loop.exit(),
            Err(e) => {
                self.launched = None;
                self.model.opening = None;
                self.model.confirm = Some(failure("SimpleEngine ne démarre pas", &e));
            }
        }
    }

    /// Recrée les raccourcis, même écartés à l'installation.
    fn create_shortcuts(&mut self) {
        let Some(mut state) = self.model.state.clone() else {
            return;
        };
        let root = self.model.root.clone();
        self.model.notice = Some("Création des raccourcis…".into());
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            state.system.desktop_shortcut = true;
            state.system.start_menu = true;
            state.one_shortcut = true;
            let done = state
                .save(&root)
                .and_then(|_| system::integrate(&root, &state));
            let text = match done {
                Ok(()) => "Raccourcis créés sur le bureau et dans le menu Démarrer".into(),
                Err(e) => e.to_string(),
            };
            let _ = proxy.send_event(Msg::Notice(text, Some(state)));
        });
    }

    fn redraw(&self) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }

    fn paint(&mut self) -> Result<Vec<Action>> {
        let (Some(window), Some(surface)) = (&self.window, &mut self.surface) else {
            return Ok(Vec::new());
        };
        let size = window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return Ok(Vec::new());
        };
        self.model.time = self.started.elapsed().as_secs_f32();
        let scale = size.width as f32 / WIDTH;
        let (actions, hits) = screens::animate(
            &mut self.fx,
            &self.model,
            &self.fonts,
            &self.slides,
            scale,
            self.pointer,
        )?;
        self.hits = hits;
        self.pointer.clicked = false;
        surface
            .resize(w, h)
            .map_err(|e| SetupError::System(format!("affichage : {e}")))?;
        let mut buf = surface
            .buffer_mut()
            .map_err(|e| SetupError::System(format!("affichage : {e}")))?;
        if let Some(image) = self.fx.shown() {
            let line = image.width() as usize * 4;
            let rows = image.data().chunks_exact(line);
            for (to, from) in buf.chunks_exact_mut(w.get() as usize).zip(rows) {
                for (d, s) in to.iter_mut().zip(from.as_chunks::<4>().0) {
                    *d = (u32::from(s[0]) << 16) | (u32::from(s[1]) << 8) | u32::from(s[2]);
                }
            }
        }
        buf.present()
            .map_err(|e| SetupError::System(format!("affichage : {e}")))?;
        Ok(actions)
    }

    fn components_for_update(&self) -> Vec<String> {
        self.model
            .state
            .as_ref()
            .and_then(|s| s.current_version())
            .map(|v| v.components.clone())
            .unwrap_or_default()
    }

    fn start_install(&mut self) {
        let Some(manifest) = self.model.payload.clone() else {
            return;
        };
        let root = PathBuf::from(self.model.root_text.trim());
        self.model.root = root.clone();
        self.model.back_to = Screen::Braise;
        self.model.screen = Screen::Atelier;
        self.model.work = Work::new("Installation en cours", manifest.engine_version.clone());
        let req = InstallRequest {
            root: root.clone(),
            components: self.model.selected.clone(),
            make_current: true,
        };
        let exe = self.exe.clone();
        let system = self.model.system.clone();
        self.spawn_work(move |proxy, cancel| {
            let mut payload = Payload::from_exe(&exe)?;
            let mut send = |p| {
                let _ = proxy.send_event(Msg::Progress(p));
            };
            let report = install::install(&mut payload, &req, &mut send, cancel)?;
            finish_install(&exe, &root, report.state, system, true).map(|(s, warning)| {
                let text = format!("SimpleEngine {} est installé", report.version);
                (s, text, warning)
            })
        });
    }

    fn start_download(&mut self, version: String, make_current: bool) {
        let Fetch::Ready(list) = &self.model.releases else {
            return;
        };
        let Some(release) = list.iter().find(|r| r.version() == version).cloned() else {
            return;
        };
        let root = self.model.root.clone();
        self.model.back_to = self.model.screen;
        self.model.notice = None;
        self.model.screen = Screen::Atelier;
        self.model.work = Work::download(&version, release.portable_name(crate::current_target()));
        let components = self.components_for_update();
        let exe = self.exe.clone();
        let system = self
            .model
            .state
            .as_ref()
            .map(|s| s.system.clone())
            .unwrap_or_default();
        self.spawn_work(move |proxy, cancel| {
            let tmp = std::env::temp_dir().join("simpleengine-setup");
            let zip = releases::download_portable(
                &release,
                crate::current_target(),
                &tmp,
                &mut |done, total| {
                    let _ = proxy.send_event(Msg::Download { done, total });
                },
                cancel,
            )?;
            let mut payload = Payload::from_zip(&zip)?;
            let comps = if components.is_empty() {
                payload.manifest.default_components()
            } else {
                components
                    .into_iter()
                    .filter(|c| payload.manifest.components.iter().any(|k| &k.id == c))
                    .collect()
            };
            let req = InstallRequest {
                root: root.clone(),
                components: comps,
                make_current,
            };
            let mut send = |p| {
                let _ = proxy.send_event(Msg::Progress(p));
            };
            let report = install::install(&mut payload, &req, &mut send, cancel);
            let _ = std::fs::remove_file(&zip);
            let report = report?;
            let verb = if make_current {
                "installée et utilisée"
            } else {
                "installée à côté"
            };
            finish_install(&exe, &root, report.state, system, make_current)
                .map(|(s, warning)| (s, format!("Version {} {verb}", report.version), warning))
        });
    }

    fn spawn_work<F>(&mut self, job: F)
    where
        F: FnOnce(&EventLoopProxy<Msg>, &AtomicBool) -> Result<Installed> + Send + 'static,
    {
        self.busy = true;
        self.step = Instant::now();
        self.cancel.store(false, Ordering::Relaxed);
        let proxy = self.proxy.clone();
        let cancel = self.cancel.clone();
        std::thread::spawn(move || {
            let r = job(&proxy, &cancel).map_err(|e| e.to_string());
            let _ = proxy.send_event(Msg::WorkDone(r));
        });
    }

    fn repair(&mut self) {
        let root = self.model.root.clone();
        let Some(cur) = self.model.state.as_ref().and_then(|s| s.current.clone()) else {
            return;
        };
        let state = self.model.state.clone();
        let exe = self.exe.clone();
        let release = match &self.model.releases {
            Fetch::Ready(list) => list.iter().find(|r| r.version() == cur).cloned(),
            _ => None,
        };
        self.model.notice = Some(format!("Vérification de {cur}…"));
        let proxy = self.proxy.clone();
        std::thread::spawn(move || {
            let msg = (|| -> Result<String> {
                let bad = install::verify(&root, &cur)?;
                if let Some(state) = &state {
                    system::integrate(&root, state)?;
                }
                if bad.is_empty() {
                    return Ok(format!(
                        "Tout est intact : {cur} vérifiée fichier par fichier"
                    ));
                }
                let mut payload = match Payload::from_exe(&exe) {
                    Ok(p) if p.manifest.engine_version == cur => p,
                    _ => {
                        let release = release.ok_or_else(|| {
                            SetupError::System(format!(
                                "{} fichier(s) abîmé(s) et aucune source pour {cur} : \
                                 reconnecte-toi à Internet puis réessaie",
                                bad.len()
                            ))
                        })?;
                        let tmp = std::env::temp_dir().join("simpleengine-setup");
                        let never = AtomicBool::new(false);
                        let zip = releases::download_portable(
                            &release,
                            crate::current_target(),
                            &tmp,
                            &mut |_, _| {},
                            &never,
                        )?;
                        Payload::from_zip(&zip)?
                    }
                };
                let fixed = install::repair(&root, &cur, &mut payload)?;
                Ok(format!(
                    "Réparation terminée : {} fichier(s) réécrit(s)",
                    fixed.len()
                ))
            })();
            let text = msg.unwrap_or_else(|e| format!("Réparation impossible : {e}"));
            let _ = proxy.send_event(Msg::Notice(text, None));
        });
    }

    /// Ouvre un projet dans l'éditeur de la version qui l'a enregistré.
    fn open_project(&mut self, dir: &Path) {
        let m = &self.model;
        let Some(state) = &m.state else { return };
        let launched = system::launch_project(&m.root, state, dir);
        let name = m
            .projects
            .recent
            .iter()
            .find(|p| p.path == dir)
            .map(|p| p.name.clone())
            .or_else(|| dir.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        self.opening(format!("« {name} »"), launched);
    }

    fn act(&mut self, event_loop: &ActiveEventLoop, action: Action) {
        let m = &mut self.model;
        match action {
            Action::Close => {
                if self.busy {
                    self.cancel.store(true, Ordering::Relaxed);
                    m.work.cancelling = true;
                    self.close_when_idle = true;
                } else {
                    event_loop.exit();
                }
            }
            Action::Minimize => {
                if let Some(w) = &self.window {
                    w.set_minimized(true);
                }
            }
            Action::Drag => {
                if let Some(w) = &self.window {
                    let _ = w.drag_window();
                }
            }
            Action::Install => {
                m.show_options = false;
                m.path_focused = false;
                self.start_install();
            }
            Action::ToggleOptions => {
                m.show_options = !m.show_options;
                m.path_focused = false;
            }
            Action::BrowseFolder => {
                let start = existing_parent(&m.root_text);
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let picked =
                        se_starter::pick_folder("Dossier d'installation de SimpleEngine", &start);
                    let _ = proxy.send_event(Msg::Picked(picked));
                });
            }
            Action::FocusPath => m.path_focused = true,
            Action::ToggleComponent(id) => {
                if let Some(i) = m.selected.iter().position(|c| c == &id) {
                    m.selected.remove(i);
                } else {
                    m.selected.push(id);
                }
            }
            Action::ToggleSys(t) => {
                let s = &mut m.system;
                match t {
                    SysToggle::Desktop => s.desktop_shortcut = !s.desktop_shortcut,
                    SysToggle::StartMenu => s.start_menu = !s.start_menu,
                    SysToggle::FileAssociation => s.file_association = !s.file_association,
                }
            }
            Action::ToggleLicense => m.license_ok = !m.license_ok,
            Action::OpenUrl(url) => {
                if let Err(e) = system::open_url(&url) {
                    m.notice = Some(e.to_string());
                }
            }
            Action::CancelWork => {
                self.cancel.store(true, Ordering::Relaxed);
                m.work.cancelling = true;
            }
            Action::Back => {
                m.screen = m.back_to;
                m.work.error = None;
            }
            Action::Launch => {
                if let Some(state) = &m.state {
                    let launched = system::launch(&m.root, state, &[]);
                    self.opening(crate::PRODUCT.into(), launched);
                }
            }
            Action::ShowProjects => {
                m.projects
                    .refresh(&se_starter::RecentProjects::default_file());
                m.screen = Screen::Projects;
            }
            Action::ShowHub => {
                m.screen = Screen::Hub;
                self.look_for_shortcuts();
            }
            Action::ShowHome => m.screen = Screen::Home,
            Action::ToggleMotion => {
                if let Some(state) = &mut m.state {
                    state.animations = !state.animations;
                    let _ = state.save(&m.root);
                }
            }
            Action::FocusField(field) => m.projects.focus = Some(field),
            Action::PickTemplate(i) => m.projects.template = i,
            Action::BrowseProjects => {
                let start = existing_parent(&m.projects.parent);
                let proxy = self.proxy.clone();
                std::thread::spawn(move || {
                    let picked = se_starter::pick_folder("Dossier du nouveau projet", &start);
                    let _ = proxy.send_event(Msg::ProjectsFolder(picked));
                });
            }
            Action::CreateProject => match m.projects.create() {
                Ok(dir) => self.open_project(&dir),
                Err(e) => m.projects.error = Some(e),
            },
            Action::OpenProject(dir) => self.open_project(&dir),
            Action::Repair => self.repair(),
            Action::Update(v) => self.start_download(v, true),
            Action::InstallSide(v) => self.start_download(v, false),
            Action::UseVersion(v) => {
                if let Some(state) = &mut m.state {
                    state.current = Some(v.clone());
                    let r = state
                        .save(&m.root)
                        .and_then(|_| system::integrate(&m.root, state));
                    m.notice = Some(match r {
                        Ok(()) => format!("SimpleEngine {v} est maintenant la version utilisée"),
                        Err(e) => e.to_string(),
                    });
                }
            }
            Action::RemoveVersion(v) => match install::remove_version(&m.root, &v) {
                Ok(s) => {
                    m.state = Some(s);
                    m.notice = Some(format!("Version {v} retirée"));
                }
                Err(e) => m.confirm = Some(failure("Version toujours installée", &e)),
            },
            Action::AskUninstall => m.confirm = Some(uninstall_confirm()),
            Action::CancelConfirm => m.confirm = None,
            Action::ConfirmUninstall => {
                m.confirm = None;
                match uninstall_everything(&m.root, &self.exe) {
                    Ok(()) => event_loop.exit(),
                    Err(e) => m.confirm = Some(failure("Désinstallation arrêtée", &e)),
                }
            }
            Action::SetChannel(ch) => {
                m.channel = ch;
                if let Some(state) = &mut m.state {
                    state.channel = ch;
                    let _ = state.save(&m.root);
                }
            }
            Action::RetryFetch => self.fetch_releases(),
            Action::CreateShortcuts => self.create_shortcuts(),
        }
    }
}

/// Une erreur, en entier : le pied du hub ne montre qu'une ligne.
fn failure(title: &str, error: &SetupError) -> Confirm {
    Confirm::message(title, error.to_string())
}

/// Le premier dossier qui existe en remontant depuis `text`.
fn existing_parent(text: &str) -> PathBuf {
    Path::new(text.trim())
        .ancestors()
        .find(|p| p.is_dir())
        .map_or_else(std::env::temp_dir, Path::to_path_buf)
}

/// La boîte « Désinstaller SimpleEngine ? ».
pub fn uninstall_confirm() -> Confirm {
    Confirm {
        title: "Désinstaller SimpleEngine ?".into(),
        body: "Toutes les versions installées, les raccourcis et l'entrée du panneau \
               de configuration seront supprimés. Tes projets ne sont pas touchés."
            .into(),
        confirm_label: "Désinstaller".into(),
    }
}

/// Après une installation : copie le hub dans le dossier, enregistre les options système
/// et crée raccourcis / entrée de désinstallation. Sans raccourcis possibles (PowerShell bloqué
/// par l'administrateur…), le moteur est installé quand même : le second résultat le dit.
fn finish_install(
    exe: &Path,
    root: &Path,
    mut state: InstallState,
    system_opts: crate::state::SystemOptions,
    integrate: bool,
) -> Result<(InstallState, Option<String>)> {
    crate::pack::copy_program(exe, &root.join(crate::setup_exe_name()))?;
    state.system = system_opts;
    // Une version ajoutée à côté ne refait pas les raccourcis.
    state.one_shortcut |= integrate;
    state.save(root)?;
    // La version téléchargée apporte son hub. Au pire, l'ancien reste.
    let _ = se_starter::refresh_hub(root);
    let warning = integrate
        .then(|| system::integrate(root, &state).err())
        .flatten()
        .map(|e| {
            format!(
                "Les raccourcis n'ont pas pu être créés. Pour ouvrir SimpleEngine, lance « {} ». \
                 Détail : {e}",
                root.join(crate::setup_exe_name()).display()
            )
        });
    Ok((state, warning))
}

/// Désinstallation complète (raccourcis, registre, fichiers, puis le dossier lui-même).
pub fn uninstall_everything(root: &Path, exe: &Path) -> Result<()> {
    // D'abord les versions : si SimpleEngine est ouvert, tout reste en place, raccourcis compris.
    install::remove_all_versions(root)?;
    system::unintegrate(root)?;
    install::remove_all_files(root)?;
    let inside = exe
        .canonicalize()
        .ok()
        .zip(root.canonicalize().ok())
        .is_some_and(|(e, r)| e.starts_with(r));
    if inside {
        system::schedule_self_delete(root)?;
    }
    Ok(())
}

impl ApplicationHandler<Msg> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title(crate::PRODUCT)
            .with_inner_size(LogicalSize::new(WIDTH as f64, HEIGHT as f64))
            .with_resizable(false)
            .with_decorations(false)
            .with_window_icon(window_icon(&self.fonts));
        let window = match event_loop.create_window(attrs) {
            Ok(w) => Rc::new(w),
            Err(e) => {
                self.error = Some(format!("fenêtre impossible à créer : {e}"));
                event_loop.exit();
                return;
            }
        };
        let surface = softbuffer::Context::new(window.clone())
            .and_then(|ctx| softbuffer::Surface::new(&ctx, window.clone()));
        match surface {
            Ok(s) => self.surface = Some(s),
            Err(e) => {
                self.error = Some(format!("affichage logiciel impossible : {e}"));
                event_loop.exit();
                return;
            }
        }
        self.window = Some(window);
        self.redraw();
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, msg: Msg) {
        let m = &mut self.model;
        match msg {
            Msg::Progress(p) => {
                let comps = match &m.payload {
                    Some(pl) => pl.components.clone(),
                    None => crate::pack::standard_components(),
                };
                if let Progress::Start { .. } = p {
                    m.work.title = if m.back_to != Screen::Braise {
                        format!("Installation de {}", m.work.version)
                    } else {
                        "Installation en cours".into()
                    };
                    m.work.elapsed = 0.0;
                    self.step = Instant::now();
                }
                m.work.apply(&p, &comps);
            }
            Msg::Download { done, total } => {
                m.work.downloaded(done, total);
            }
            Msg::WorkDone(r) => {
                self.busy = false;
                match r {
                    Ok((state, notice, warning)) => {
                        m.state = Some(state);
                        m.confirm = warning.map(|w| Confirm::message(notice.clone(), w));
                        m.notice = Some(notice);
                        // Une version ajoutée à côté se retrouve dans la liste des versions.
                        m.screen = match m.back_to {
                            Screen::Hub => Screen::Hub,
                            _ => Screen::Home,
                        };
                        self.fx.strike();
                        self.look_for_shortcuts();
                        let m = &self.model;
                        if !matches!(m.releases, Fetch::Ready(_)) {
                            self.fetch_releases();
                        }
                    }
                    Err(e) if m.work.cancelling => {
                        let _ = e;
                        m.screen = m.back_to;
                    }
                    Err(e) => m.work.error = Some(e),
                }
                if self.close_when_idle {
                    event_loop.exit();
                }
            }
            Msg::Releases(r) => {
                m.releases = match r {
                    Ok(list) => Fetch::Ready(list),
                    Err(e) => Fetch::Failed(e),
                };
            }
            Msg::Picked(p) => {
                if let Some(p) = p {
                    // Si l'utilisateur choisit un dossier parent, on y ajoute « SimpleEngine ».
                    let p = if p.file_name().is_some_and(|n| n == crate::PRODUCT) {
                        p
                    } else {
                        p.join(crate::PRODUCT)
                    };
                    m.root_text = p.display().to_string();
                }
            }
            Msg::ProjectsFolder(p) => {
                if let Some(p) = p {
                    m.projects.parent = p.display().to_string();
                    m.projects.error = None;
                }
            }
            Msg::Notice(text, state) => {
                m.notice = Some(text);
                if state.is_some() {
                    m.state = state;
                }
                self.look_for_shortcuts();
            }
            Msg::ShortcutsMissing(missing) => m.shortcuts_missing = missing,
            Msg::OneShortcut => {
                if let Some(state) = &mut m.state {
                    state.one_shortcut = true;
                }
            }
        }
        self.redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if matches!(
            event,
            WindowEvent::CursorMoved { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::KeyboardInput { .. }
        ) {
            self.touched = Instant::now();
        }
        match event {
            WindowEvent::Focused(on) => {
                self.focused = on;
                self.touched = Instant::now();
                self.redraw();
            }
            WindowEvent::CloseRequested => self.act(event_loop, Action::Close),
            WindowEvent::RedrawRequested => {
                let dt_work = self.model.screen == Screen::Atelier;
                match self.paint() {
                    Ok(actions) => {
                        for a in actions {
                            self.act(event_loop, a);
                        }
                    }
                    Err(e) => {
                        self.error = Some(e.to_string());
                        event_loop.exit();
                    }
                }
                if dt_work && self.busy {
                    self.model.work.elapsed = self.step.elapsed().as_secs_f32();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                if let Some(w) = &self.window {
                    let s = w.inner_size().width as f32 / WIDTH;
                    self.pointer.pos = Some((position.x as f32 / s, position.y as f32 / s));
                }
                self.redraw();
            }
            WindowEvent::CursorLeft { .. } => {
                self.pointer.pos = None;
                self.redraw();
            }
            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => match state {
                ElementState::Pressed => {
                    self.fx.down = true;
                    self.redraw();
                    if let Some(pos) = self.pointer.pos {
                        if screens::is_drag_zone(&self.hits, pos) {
                            self.act(event_loop, Action::Drag);
                        }
                        self.model.path_focused = false;
                        self.model.projects.focus = None;
                    }
                }
                ElementState::Released => {
                    self.fx.down = false;
                    self.pointer.clicked = true;
                    self.redraw();
                }
            },
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let m = &mut self.model;
                let typing = if m.path_focused {
                    Some(&mut m.root_text)
                } else if m.screen == Screen::Projects {
                    m.projects.focused()
                } else {
                    None
                };
                if let Some(buffer) = typing {
                    match &event.logical_key {
                        Key::Named(NamedKey::Backspace) => {
                            buffer.pop();
                        }
                        Key::Named(NamedKey::Enter | NamedKey::Escape) => {
                            m.path_focused = false;
                            m.projects.focus = None;
                        }
                        Key::Character(c) if self.modifiers.control_key() => {
                            if c.as_str().eq_ignore_ascii_case("v")
                                && let Some(t) = system::clipboard_text()
                            {
                                *buffer = t;
                            }
                        }
                        _ => {
                            if let Some(t) = &event.text {
                                buffer.extend(t.chars().filter(|c| !c.is_control()));
                            }
                        }
                    }
                    m.projects.error = None;
                } else if event.logical_key == Key::Named(NamedKey::Escape) {
                    if m.confirm.is_some() {
                        m.confirm = None;
                    } else if m.show_options {
                        m.show_options = false;
                    } else if matches!(m.screen, Screen::Hub | Screen::Projects)
                        && screens::current_installed(m)
                    {
                        m.screen = Screen::Home;
                    }
                } else if event.logical_key == Key::Named(NamedKey::Enter)
                    && !event.repeat
                    && m.opening.is_none()
                {
                    if m.confirm.is_some() {
                        // Une question attend une réponse choisie, pas une touche au hasard.
                    } else if m.screen == Screen::Home {
                        self.act(event_loop, Action::Launch);
                    } else if m.screen == Screen::Braise && !m.show_options && m.license_ok {
                        self.act(event_loop, Action::Install);
                    }
                }
                self.redraw();
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.watch_editor(event_loop);
        let m = &self.model;
        let working = m.animating() || m.path_focused || m.projects.focus.is_some();
        let resting = !self.focused || self.touched.elapsed() > REST;
        let scenery = matches!(m.screen, Screen::Home | Screen::Braise);
        let pace = if self.fx.busy() || (self.fx.motion() && m.animating()) {
            Some(FAST)
        } else if working || (scenery && self.fx.motion() && !resting) {
            Some(CALM)
        } else {
            None
        };
        let Some(pace) = pace else {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        };
        let now = Instant::now();
        if now >= self.next {
            // Cadence fixe : une image lente n'en retarde pas dix autres.
            self.next = (self.next + pace).max(now);
            self.redraw();
        }
        let wake = self.next.min(now + pace);
        self.next = wake;
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}
