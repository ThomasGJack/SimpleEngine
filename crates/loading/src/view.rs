//! L'écran de chargement prêt à dessiner : interface, animation d'attente, textes.

use std::path::{Path, PathBuf};

use glam::Vec2;
use se_i18n::Translator;
use se_render::{Camera2d, ImageData, Sprite, SpriteArc, TextureFilter, TextureId};
use se_ui::{
    AccessibilitySettings, FlowEvent, Font, Rect, ScreenDoc, THEME_FILE, TextureLoader, Theme,
    ThemeFile, UiFlow, UiInput, UiRenderer,
};

use crate::screen::{BAR, SCREEN};
use crate::{Answer, Loading, LoadingConfig, LoadingError, screen};

/// Tours du reflet par seconde.
const SHINE_SPEED: f32 = 0.55;
/// Au début (s), la barre se place sans glisser : le chargement a commencé avant la fenêtre.
const SETTLING: f64 = 0.3;

/// Écran de chargement. Il vit à côté des écrans du jeu : ouvrir ou fermer un menu n'y change
/// rien.
pub struct LoadingView {
    flow: UiFlow,
    renderer: UiRenderer,
    config: LoadingConfig,
    white: Option<TextureId>,
    /// Secondes d'affichage : astuces et reflet.
    seconds: f64,
    /// Avancement montré la dernière fois.
    progress: f32,
}

impl LoadingView {
    /// Écran de `config` pour le jeu `name`, ou `ui/loading.seui` du projet s'il montre
    /// l'avancement réel. Une image absente ou illisible est retirée : l'écran s'affiche
    /// toujours. Les messages rendus sont pour la console.
    ///
    /// # Errors
    /// Police ou couleur illisible.
    pub fn new(
        assets: &Path,
        font: Font,
        config: &LoadingConfig,
        name: &str,
        tr: &Translator,
    ) -> Result<(Self, Vec<String>), LoadingError> {
        let mut messages = Vec::new();
        let mut config = config.clone();
        for path in [&mut config.logo, &mut config.image] {
            if let Some(file) = path
                && let Err(e) = ImageData::from_png_file(assets.join(&*file))
            {
                messages.push(format!(
                    "écran de chargement : image « {file} » retirée : {e}"
                ));
                *path = None;
            }
        }
        let ui = assets.join("ui");
        let own = ui.join(format!("{SCREEN}.{}", se_ui::SEUI_EXTENSION));
        let doc = if own.is_file() {
            match ScreenDoc::load(&own) {
                Ok(doc) if screen::is_bound(&doc) => Some(doc),
                Ok(_) => {
                    messages.push(format!(
                        "écran de chargement : « {} » ne montre pas l'avancement (liaison « {}.progress ») : écran du moteur utilisé",
                        own.display(),
                        screen::ROOT
                    ));
                    None
                }
                Err(e) => {
                    messages.push(e.to_string());
                    None
                }
            }
        } else {
            None
        };
        let base = ThemeFile::load_or_default(&ui.join(THEME_FILE))
            .and_then(|f| f.theme())
            .unwrap_or_else(|e| {
                messages.push(e.to_string());
                Theme::forge_doux()
            });
        let view = Self::with_screen(assets, font, config, doc, (&base, name), tr)?;
        Ok((view, messages))
    }

    /// Écran d'un jeu sans dossier d'assets (navigateur) : ses images se demandent avec
    /// [`LoadingView::renderer`].
    ///
    /// # Errors
    /// Couleur illisible.
    pub fn remote(
        font: Font,
        config: &LoadingConfig,
        name: &str,
        tr: &Translator,
    ) -> Result<Self, LoadingError> {
        let theme = Theme::forge_doux();
        let look = (&theme, name);
        let mut view = Self::with_screen(Path::new(""), font, config.clone(), None, look, tr)?;
        view.renderer = UiRenderer::remote();
        Ok(view)
    }

    fn with_screen(
        assets: &Path,
        font: Font,
        config: LoadingConfig,
        doc: Option<ScreenDoc>,
        (base, name): (&Theme, &str),
        tr: &Translator,
    ) -> Result<Self, LoadingError> {
        let theme = screen::theme(base, &config)?;
        // Dossier sans écrans : seul celui du chargement est lu, tout de suite.
        let mut flow = UiFlow::new(PathBuf::from("@loading"), font, theme)?;
        flow.set_language(tr.strings(), se_i18n::is_right_to_left(tr.language()))?;
        flow.insert(doc.unwrap_or_else(|| screen::describe(&config, name)))?;
        Ok(Self {
            flow,
            renderer: UiRenderer::new(assets),
            config,
            white: None,
            seconds: 0.0,
            progress: 0.0,
        })
    }

    /// Réglages affichés.
    #[must_use]
    pub fn config(&self) -> &LoadingConfig {
        &self.config
    }

    /// Écrans, pour le lecteur d'écran.
    pub fn flow_mut(&mut self) -> &mut UiFlow {
        &mut self.flow
    }

    /// Dessin de l'interface.
    pub fn renderer(&mut self) -> &mut UiRenderer {
        &mut self.renderer
    }

    /// Le GPU a été perdu : les textures seront recréées.
    pub fn gpu_lost(&mut self) {
        self.renderer.forget_textures();
        self.white = None;
    }

    /// Accessibilité du joueur.
    ///
    /// # Errors
    /// Écran impossible à reconstruire.
    pub fn set_accessibility(&mut self, to: &AccessibilitySettings) -> Result<(), LoadingError> {
        Ok(self.flow.set_accessibility(to)?)
    }

    /// L'écran est ouvert.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.flow.current().is_some()
    }

    /// Ouvre l'écran ; `fade` : il apparaît selon sa transition.
    ///
    /// # Errors
    /// Écran invalide.
    pub fn open(&mut self, fade: bool) -> Result<(), LoadingError> {
        if !self.is_open() {
            if fade {
                self.flow.advance(0.0);
            }
            self.flow.open(SCREEN)?;
            self.seconds = 0.0;
        }
        Ok(())
    }

    /// Ferme l'écran, qui disparaît selon sa transition.
    pub fn close(&mut self) {
        self.flow.advance(0.0);
        while self.flow.close_top() {}
    }

    /// Il reste quelque chose à dessiner : écran ouvert, ou qui disparaît.
    #[must_use]
    pub fn visible(&self) -> bool {
        self.is_open() || self.flow.in_transition()
    }

    /// Une image : valeurs de `loading`, entrées du joueur (`input.pointer` en unités de
    /// l'écran virtuel). `press` : tout est prêt, un appui lance le jeu.
    ///
    /// # Errors
    /// Mise en page impossible.
    pub fn frame(
        &mut self,
        loading: &Loading,
        tr: &Translator,
        input: &UiInput,
        (size, seconds): (Vec2, f32),
        press: bool,
    ) -> Result<Option<Answer>, LoadingError> {
        self.seconds += f64::from(seconds);
        self.progress = loading.progress() as f32;
        let values = screen::values(loading, &self.config, tr, self.seconds, press);
        // Avant d'avancer : à l'ouverture, la barre part de sa valeur et non de zéro.
        self.flow
            .apply_bindings(&|path| screen::resolve(&values, path));
        self.flow.advance(seconds.min(0.1));
        if self.seconds < SETTLING {
            self.flow.settle_bars();
        }
        let events = self.flow.frame(input, size)?;
        let answer = events.iter().find_map(|e| match e {
            FlowEvent::Action { action, .. } => Answer::from_action(action),
            _ => None,
        });
        // Toute touche lance le jeu, pas seulement un clic précis sur le bouton.
        Ok(answer.or_else(|| (press && (input.accept || input.click)).then_some(Answer::Play)))
    }

    /// Montre `loading` d'un coup, sans animation : aperçus et captures.
    ///
    /// # Errors
    /// Mise en page impossible.
    pub fn show(
        &mut self,
        loading: &Loading,
        tr: &Translator,
        size: Vec2,
        (seconds, press): (f64, bool),
    ) -> Result<(), LoadingError> {
        if !self.is_open() {
            self.flow.open(SCREEN)?;
        }
        self.seconds = seconds;
        self.progress = loading.progress() as f32;
        let values = screen::values(loading, &self.config, tr, seconds, press);
        self.flow
            .apply_bindings(&|path| screen::resolve(&values, path));
        self.flow.frame(&UiInput::default(), size)?;
        Ok(())
    }

    /// Sprites de l'écran, à dessiner par-dessus la scène.
    ///
    /// # Errors
    /// Image ou texte impossible à envoyer au GPU.
    pub fn sprites(
        &mut self,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Vec<Sprite>, LoadingError> {
        let layers = self.flow.visible();
        let mut sprites = self
            .renderer
            .sprites_layers(loader, &layers, camera, screen)?;
        let still = self.flow.accessibility().reduced_motion;
        if self.is_open() && !still && self.progress < 1.0 {
            sprites.extend(self.shine(loader, camera, screen)?);
        }
        Ok(sprites)
    }

    /// Reflet qui parcourt la barre : l'attente se voit vivante quand une étape est longue.
    fn shine(
        &mut self,
        loader: &mut dyn TextureLoader,
        camera: &Camera2d,
        screen: (u32, u32),
    ) -> Result<Option<Sprite>, LoadingError> {
        let Some(ui) = self.flow.top() else {
            return Ok(None);
        };
        let Some(rect) = ui.find(BAR).and_then(|id| ui.rect(id)) else {
            return Ok(None);
        };
        if rect.w <= 0.0 || ui.effect().alpha < 1.0 {
            return Ok(None);
        }
        let round = ui
            .widgets_info()
            .iter()
            .any(|w| w.key.as_deref() == Some(BAR) && w.kind == "Gauge");
        let turn = (self.seconds as f32 * SHINE_SPEED).fract();
        let aspect = screen.0.max(1) as f32 / screen.1.max(1) as f32;
        let visible = camera.visible_size(aspect);
        let to_world = visible / ui.size();
        let corner = camera.position + Vec2::new(-visible.x * 0.5, visible.y * 0.5);
        let place = |r: Rect| {
            let c = r.center();
            corner + Vec2::new(c.x * to_world.x, -c.y * to_world.y)
        };
        let white = match self.white {
            Some(id) => id,
            None => {
                let image =
                    ImageData::from_rgba(1, 1, vec![255; 4]).map_err(se_ui::UiError::from)?;
                let id = loader.load_texture(&image).map_err(se_ui::UiError::from)?;
                *self.white.insert(id)
            }
        };
        let alpha = 0.32 * (turn * std::f32::consts::PI).sin();
        if round {
            let side = rect.w.min(rect.h);
            let zone = Rect {
                x: rect.center().x - side * 0.5,
                y: rect.center().y - side * 0.5,
                w: side,
                h: side,
            };
            let mut s = Sprite::new(white, place(zone), Vec2::splat(side) * to_world);
            s.arc = Some(SpriteArc {
                start: turn * std::f32::consts::TAU,
                sweep: 0.5,
                width: 9.0 * to_world.y,
            });
            s.color = [1.0, 1.0, 1.0, alpha];
            s.filter = Some(TextureFilter::Nearest);
            return Ok(Some(s));
        }
        // Dans la partie remplie seulement : le reflet ne fait pas croire à plus d'avance.
        let filled = rect.w * self.progress;
        let width = (filled * 0.35).min(120.0);
        let zone = Rect {
            x: rect.x + (filled - width) * turn,
            w: width,
            ..rect
        };
        let mut s = Sprite::new(white, place(zone), Vec2::new(zone.w, zone.h) * to_world);
        s.color = [1.0, 1.0, 1.0, alpha];
        s.radius = zone.h * 0.5 * to_world.y;
        s.filter = Some(TextureFilter::Nearest);
        Ok(Some(s))
    }
}
