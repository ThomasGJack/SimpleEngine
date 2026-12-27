//! Phase 214 : le jeu solo dans une page web, sans serveur.
//!
//! C'est le même programme que sur PC : la page lui donne ses fichiers en mémoire
//! (`crates/page/web/wasi.js`), un canevas et une image à la fois.

use std::cell::RefCell;
use std::rc::Rc;

use se_render::RenderError;
use winit::platform::web::{EventLoopExtWebSys, WindowAttributesExtWebSys};
use winit::window::WindowAttributes;

use super::*;

/// Dossier gardé d'une visite à l'autre par le navigateur : réglages et parties du joueur.
const PLAYER_DIR: &str = "/joueur";

/// Ce que le jeu dit à sa page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PageEvent {
    /// La première image du jeu est à l'écran.
    FirstImage,
    /// Le jeu est fini : quitté par le joueur, ou arrêté par une erreur.
    Stopped(Option<String>),
}

/// Lecture des modèles pendant que le navigateur prépare les programmes de dessin.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Reading {
    /// Rien ne se prépare : les modèles se lisent à chaque image.
    #[default]
    Idle,
    /// Un modèle au prochain tour.
    Next,
    /// Tous lus, ou plus de place : ils attendent leur envoi.
    Done,
}

type Opened = Rc<RefCell<Option<Result<WindowRenderer, RenderError>>>>;

/// Lien du jeu avec sa page.
#[derive(Default)]
pub(super) struct Page {
    /// Carte graphique en cours d'ouverture, et le canevas qui l'attend.
    opening: Option<(Arc<Window>, Opened)>,
    told: bool,
    reading: Reading,
    tell: Option<Box<dyn Fn(PageEvent)>>,
}

/// Canevas du jeu, ajouté à la page.
pub(super) fn window(title: String) -> WindowAttributes {
    Window::default_attributes()
        .with_title(title)
        .with_append(true)
}

impl Page {
    /// Ouvre la carte graphique ; [`App::page_turn`] reçoit la réponse.
    pub(super) fn open(&mut self, window: Arc<Window>) {
        let opened = Opened::default();
        self.opening = Some((window.clone(), opened.clone()));
        wasm_bindgen_futures::spawn_local(async move {
            let renderer = WindowRenderer::open(window).await;
            *opened.borrow_mut() = Some(renderer);
        });
    }

    fn say(&self, event: PageEvent) {
        if let Some(tell) = &self.tell {
            tell(event);
        }
    }
}

impl App {
    /// À chaque tour : la carte graphique a-t-elle répondu, le jeu est-il à l'écran ?
    pub(super) fn page_turn(&mut self) -> Result<()> {
        let answer = (self.page.opening.as_ref()).and_then(|(_, opened)| opened.take());
        if let Some(renderer) = answer
            && let Some((window, _)) = self.page.opening.take()
        {
            let mut renderer = renderer?;
            // Le navigateur a pu donner sa taille au canevas pendant l'ouverture.
            let size = window.inner_size();
            renderer.resize(size.width, size.height);
            self.show_window(window, renderer);
        }
        if self.total_frames > 0 && !self.page.told {
            self.page.told = true;
            self.page.say(PageEvent::FirstImage);
        }
        // Pendant qu'il prépare les programmes de dessin, un navigateur peut ne plus demander
        // d'image : les modèles se lisent alors ici. Le premier tour les laisse d'abord partir.
        let busy =
            self.total_frames == 0 && self.renderer.is_some() && crate::warmup::page::is_busy();
        self.page.reading = match self.page.reading {
            _ if !busy => Reading::Idle,
            Reading::Idle => Reading::Next,
            Reading::Next if self.models.read_next(&mut self.engine.world) => Reading::Next,
            Reading::Next | Reading::Done => Reading::Done,
        };
        Ok(())
    }

    /// Un modèle reste à lire tout de suite, sans attendre l'image suivante.
    pub(super) fn page_reads(&self) -> bool {
        self.page.reading == Reading::Next
    }

    /// Le jeu s'arrête : la page garde ses parties et le dit au joueur.
    pub(super) fn leave_page(&mut self) {
        if let Err(e) = crate::player_data::close(&mut self.engine.world) {
            println!("données du joueur : {e}");
        }
        self.save_settings();
        let error = self.error.take().map(|e| format!("{e:#}"));
        self.page.say(PageEvent::Stopped(error));
    }
}

/// Lance le jeu de l'archive `pak`, un fichier que la page a déposé en mémoire. Rend la main tout
/// de suite : le navigateur appelle ensuite le jeu à chaque image.
///
/// # Errors
/// Archive illisible, projet invalide ou scène de départ impossible à charger.
pub fn run_page(pak: &Path, tell: impl Fn(PageEvent) + 'static) -> Result<()> {
    let launched = Instant::now();
    se_platform::paths::set_base_dir(PathBuf::from(PLAYER_DIR));
    let game = GameSource::from_pak(pak)?;
    // Le jeu est extrait : l'archive tiendrait deux fois sa place en mémoire.
    let _ = std::fs::remove_file(pak);
    // Rien n'est gardé d'une visite à l'autre à part les données du joueur.
    se_render::set_prepared_cache_dir(None);
    let mut options = Options {
        no_mods: true,
        ..Options::default()
    };
    options.use_game(Some(game))?;
    let Ok(platform) = start_platform(&mut options) else {
        return Ok(());
    };
    let mut engine = build_engine(&options)?;
    engine.world.insert_resource(platform);
    let event_loop = EventLoop::new().context("création de la boucle d'événements impossible")?;
    event_loop.set_control_flow(ControlFlow::Poll);
    let mut app = App::new(options, engine, None, (None, None), None)?;
    app.launched = launched;
    app.page.tell = Some(Box::new(tell));
    app.start_loading(false);
    event_loop.spawn_app(app);
    Ok(())
}
