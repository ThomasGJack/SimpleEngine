//! Image de l'écran de chargement sans relancer le jeu : captures (outil MCP `loading_preview`)
//! et panneau « Chargement » de l'éditeur, qui la dessine dans son propre thread.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread::JoinHandle;
use std::time::SystemTime;

use glam::Vec2;
use se_ecs::world::World;
use se_i18n::Translator;
use se_loading::{LoadingLook, LoadingPreview, LoadingView};
use se_render::{Camera2d, ImageData, OffscreenRenderer};
use se_ui::AccessibilitySettings;

/// Ce dont dépend l'écran, en dehors de l'avancement : il est refait quand cela change.
#[derive(PartialEq)]
struct Made {
    look: LoadingLook,
    language: String,
    /// Dates de l'écran du projet et des images.
    files: Vec<Option<SystemTime>>,
}

/// Langue et confort de lecture du joueur.
#[derive(Clone)]
pub struct Reading {
    tr: Translator,
    accessibility: AccessibilitySettings,
}

impl Reading {
    /// Ceux de la partie, ou ceux de la machine.
    ///
    /// # Errors
    /// Textes du moteur illisibles.
    pub fn of(world: &World) -> Result<Self, String> {
        Ok(Self {
            tr: crate::loading::translator(world).map_err(|e| failed(&e))?,
            accessibility: crate::accessibility::current(world),
        })
    }
}

fn failed(e: &dyn std::fmt::Display) -> String {
    format!("écran de chargement : {e}")
}

/// Dessine l'écran de chargement hors de la fenêtre, et le garde d'une image à l'autre.
#[derive(Default)]
pub(crate) struct LoadingPainter {
    made: Option<(Made, Box<LoadingView>)>,
}

impl LoadingPainter {
    /// Image de `preview`, à la taille de `renderer`.
    ///
    /// # Errors
    /// Police, écran ou rendu impossible.
    pub(crate) fn paint(
        &mut self,
        renderer: &mut OffscreenRenderer,
        size: (u32, u32),
        assets: &Path,
        preview: &LoadingPreview,
        reading: &Reading,
    ) -> Result<ImageData, String> {
        let config = &preview.look.config;
        let own = ["ui/loading.seui".to_owned()];
        let files = own.iter().chain(&config.logo).chain(&config.image);
        let made = Made {
            look: preview.look.clone(),
            language: reading.tr.language().to_owned(),
            files: files
                .map(|f| crate::view::modified_time(&assets.join(f)))
                .collect(),
        };
        let mut view = match self.made.take() {
            Some((known, view)) if known == made => view,
            _ => {
                let font = crate::hud::project_font(assets).map_err(|e| failed(&e))?;
                let (view, messages) =
                    LoadingView::new(assets, font, config, &made.look.name, &reading.tr)
                        .map_err(|e| failed(&e))?;
                for message in messages {
                    eprintln!("[capture] {message}");
                }
                Box::new(view)
            }
        };
        let camera = Camera2d::new(Vec2::ZERO, se_ui::DEFAULT_VIRTUAL_HEIGHT);
        let moment = (preview.seconds, preview.press);
        view.set_accessibility(&reading.accessibility)
            .and_then(|()| {
                let ui = crate::game_ui::ui_size(size);
                view.show(&preview.loading, &reading.tr, ui, moment)
            })
            .map_err(|e| failed(&e))?;
        let sprites = view
            .sprites(renderer, &camera, size)
            .map_err(|e| failed(&e))?;
        let image = renderer.render(&camera, &sprites).map_err(|e| failed(&e))?;
        self.made = Some((made, view));
        Ok(image)
    }
}

type Order = (PathBuf, LoadingPreview, Reading);

/// Aperçus dessinés dans un thread à part : l'éditeur ne s'arrête jamais pour eux, sauf en se
/// fermant.
pub struct LoadingStudio {
    /// `None` : le thread doit finir.
    ask: Option<Sender<Order>>,
    thread: Option<JoinHandle<()>>,
    images: Receiver<Result<ImageData, String>>,
    waiting: bool,
}

impl LoadingStudio {
    /// Prêt à dessiner des images de `size` pixels.
    ///
    /// # Errors
    /// Thread refusé par le système.
    pub fn new(size: (u32, u32)) -> std::io::Result<Self> {
        let (ask, asked) = channel::<Order>();
        let (send, images) = channel();
        let thread = std::thread::Builder::new()
            .name("aperçu du chargement".to_owned())
            .spawn(move || {
                let mut renderer = None;
                let mut painter = LoadingPainter::default();
                while let Ok((assets, preview, reading)) = asked.recv() {
                    let image = match &mut renderer {
                        Some(renderer) => Ok(renderer),
                        None => OffscreenRenderer::new(size.0, size.1)
                            .map(|r| renderer.insert(r))
                            .map_err(|e| failed(&e)),
                    }
                    .and_then(|r| painter.paint(r, size, &assets, &preview, &reading));
                    if send.send(image).is_err() {
                        return;
                    }
                }
            })?;
        Ok(Self {
            ask: Some(ask),
            thread: Some(thread),
            images,
            waiting: false,
        })
    }

    /// Une image est en train d'être dessinée.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.waiting
    }

    /// Demande une image ; à appeler quand rien n'est en cours ([`Self::busy`]).
    pub fn draw(&mut self, assets: &Path, preview: LoadingPreview, reading: Reading) {
        let order = (assets.to_path_buf(), preview, reading);
        self.waiting = (self.ask.as_ref()).is_some_and(|ask| ask.send(order).is_ok());
    }

    /// Image terminée depuis le dernier appel.
    pub fn take(&mut self) -> Option<Result<ImageData, String>> {
        match self.images.try_recv() {
            Ok(image) => {
                self.waiting = false;
                Some(image)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                let stopped = std::mem::take(&mut self.waiting);
                stopped.then(|| Err(failed(&"le dessin de l'aperçu s'est arrêté")))
            }
        }
    }
}

impl Drop for LoadingStudio {
    /// Attend la fin du thread : il rend sa carte graphique en partant, et un pilote retiré de la
    /// mémoire pendant que le programme se termine le fait planter.
    fn drop(&mut self) {
        self.ask = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
