//! Rendu dans une fenêtre `winit` : surface wgpu, redimensionnement, présentation.

use std::sync::Arc;

use winit::window::Window;

use crate::hdr::{self, HdrRequest, HdrStatus, WhiteScale};
#[cfg(not(target_arch = "wasm32"))]
use crate::paced::{Pair, Presenter};
use crate::{
    Camera2d, Frame3d, GpuContext, GpuTimer, ModelData, ModelId, PerfOverlay, RenderError,
    Renderer3d, SplitDraw, Sprite, SpriteRenderer, ViewRect, split::SplitScreen,
};

/// Contenu d'une image : sprites 2D, scène 3D ou dessin fourni par un autre crate.
enum Content<'a> {
    Sprites(&'a Camera2d, &'a [Sprite]),
    Scene3d(&'a Frame3d<'a>),
    Custom(&'a mut crate::CustomDraw<'a>),
    Split(&'a [ViewRect], &'a mut SplitDraw<'a>),
}

/// Résultat d'une tentative de rendu d'image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FrameStatus {
    /// L'image a été rendue et présentée.
    Presented,
    /// Image sautée (fenêtre minimisée, cachée ou surface en cours de reconfiguration).
    Skipped,
}

/// Ce qu'il faut pour rouvrir le rendu d'une fenêtre après une perte du GPU (phase 120) : la
/// fenêtre et les réglages. Textures et modèles sont à recharger par l'appelant.
pub struct WindowRecovery {
    window: Arc<Window>,
    present_mode: wgpu::PresentMode,
    frame_latency: u32,
    filter: crate::TextureFilter,
    perf_overlay: bool,
    hdr: HdrRequest,
    reason: String,
    /// Garde le pilote chargé jusqu'à la réouverture : le décharger puis le relire du disque peut
    /// prendre des secondes. Rendu au premier échec, au cas où le pilote viendrait d'être mis à
    /// jour.
    driver: Option<wgpu::Instance>,
}

impl WindowRecovery {
    /// Raison de la perte.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Crée un nouveau périphérique et une nouvelle surface. À réessayer un peu plus tard en
    /// cas d'échec : un pilote qui redémarre met parfois une à deux secondes.
    ///
    /// # Errors
    /// Voir [`WindowRenderer::new`].
    pub fn restore(&mut self) -> Result<WindowRenderer, RenderError> {
        let opened = pollster::block_on(WindowRenderer::new_async(self.window.clone(), self.hdr));
        self.driver = None;
        let mut renderer = opened?;
        renderer.sprites.set_default_filter(self.filter);
        renderer.config.present_mode = self.present_mode;
        renderer.config.desired_maximum_frame_latency = self.frame_latency;
        renderer.reconfigure();
        renderer.set_perf_overlay(self.perf_overlay);
        Ok(renderer)
    }
}

/// Rendu de sprites dans une fenêtre.
pub struct WindowRenderer {
    window: Arc<Window>,
    /// Image d'écran déjà obtenue par [`Self::wait_surface`]. Déclarée avant la surface, comme le
    /// fil d'affichage : wgpu refuse de détruire une surface dont une image est encore tenue.
    ready: Option<wgpu::CurrentSurfaceTexture>,
    /// Images créées entre deux vraies, si le jeu en demande.
    #[cfg(not(target_arch = "wasm32"))]
    creation: Option<Creation>,
    /// Absente quand le système a repris la fenêtre (application Android en arrière-plan).
    surface: Option<Arc<wgpu::Surface<'static>>>,
    config: wgpu::SurfaceConfiguration,
    gpu: GpuContext,
    sprites: SpriteRenderer,
    three: Option<Box<Renderer3d>>,
    /// Compteur FPS en surimpression (variable `SE_FPS_OVERLAY` ou [`Self::set_perf_overlay`]).
    perf: Option<PerfOverlay>,
    timer: Option<GpuTimer>,
    /// Taille demandée par la fenêtre (peut être 0 × 0 si minimisée).
    requested_size: (u32, u32),
    /// Modes de présentation acceptés par la surface (phase 97).
    present_modes: Vec<wgpu::PresentMode>,
    /// Attente de la surface avant la dernière image (ms).
    surface_wait_ms: f32,
    /// Interface dessinée par-dessus la prochaine image 3D (phase 65).
    overlay: Option<(Camera2d, Vec<Sprite>)>,
    /// Écran partagé (phase 131), créé à la première image à plusieurs vues.
    split: Option<SplitScreen>,
    /// Sortie HDR (phase 124) : demande, possibilité, état.
    hdr_request: HdrRequest,
    hdr_supported: bool,
    hdr_status: HdrStatus,
    white: Option<WhiteScale>,
}

/// Ce qu'il faut pour montrer des images créées.
#[cfg(not(target_arch = "wasm32"))]
struct Creation {
    presenter: Presenter,
    copy: wgpu::RenderPipeline,
    images: Option<((u32, u32), [wgpu::TextureView; 2])>,
}

#[cfg(not(target_arch = "wasm32"))]
impl Creation {
    /// Images finies, interface comprise : la vraie, puis la créée.
    fn images(
        &mut self,
        device: &wgpu::Device,
        size: (u32, u32),
        format: wgpu::TextureFormat,
    ) -> [wgpu::TextureView; 2] {
        let (_, images) = self
            .images
            .take()
            .filter(|(s, _)| *s == size)
            .unwrap_or_else(|| {
                let make = |label| {
                    device
                        .create_texture(&wgpu::TextureDescriptor {
                            label: Some(label),
                            size: wgpu::Extent3d {
                                width: size.0,
                                height: size.1,
                                depth_or_array_layers: 1,
                            },
                            mip_level_count: 1,
                            sample_count: 1,
                            dimension: wgpu::TextureDimension::D2,
                            format,
                            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                                | wgpu::TextureUsages::TEXTURE_BINDING,
                            view_formats: &[],
                        })
                        .create_view(&wgpu::TextureViewDescriptor::default())
                };
                (
                    size,
                    ["se_render.shown_real", "se_render.shown_created"].map(make),
                )
            });
        self.images = Some((size, images.clone()));
        images
    }
}

/// Format dans lequel le jeu dessine sur un écran de format `surface`.
fn drawn_format(surface: wgpu::TextureFormat) -> wgpu::TextureFormat {
    if cfg!(target_arch = "wasm32") {
        surface.add_srgb_suffix()
    } else {
        surface
    }
}

impl WindowRenderer {
    /// Initialise wgpu pour `window` (bloquant).
    ///
    /// # Errors
    /// Création de surface, d'adaptateur ou de périphérique impossible.
    pub fn new(window: Arc<Window>) -> Result<Self, RenderError> {
        pollster::block_on(Self::new_async(window, HdrRequest::default()))
    }

    /// Libère tout ce qui dépend d'un GPU perdu et garde de quoi rouvrir la même fenêtre
    /// (phase 120). La surface est rendue avant d'en créer une autre : une fenêtre n'en
    /// accepte qu'une.
    #[must_use]
    pub fn into_recovery(self) -> WindowRecovery {
        WindowRecovery {
            present_mode: self.config.present_mode,
            frame_latency: self.config.desired_maximum_frame_latency,
            filter: self.sprites.default_filter(),
            perf_overlay: self.perf.is_some(),
            hdr: self.hdr_request,
            reason: self
                .gpu
                .health
                .lost()
                .unwrap_or_else(|| "rendu relancé".to_owned()),
            window: self.window.clone(),
            driver: Some(self.gpu.instance.clone()),
        }
    }

    /// Comme [`Self::new`], sans bloquer : dans une page web, attendre arrêterait le navigateur.
    ///
    /// # Errors
    /// Voir [`Self::new`].
    #[cfg(target_arch = "wasm32")]
    pub async fn open(window: Arc<Window>) -> Result<Self, RenderError> {
        Self::new_async(window, HdrRequest::default()).await
    }

    async fn new_async(window: Arc<Window>, hdr: HdrRequest) -> Result<Self, RenderError> {
        #[cfg(not(target_arch = "wasm32"))]
        let instance = GpuContext::create_instance();
        // Un canevas ne change plus de mode : WebGPU ou WebGL2 se choisit avant de l'ouvrir.
        #[cfg(target_arch = "wasm32")]
        let instance = wgpu::util::new_instance_with_webgpu_detection(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        )
        .await;
        let surface = instance
            .create_surface(window.clone())
            .map_err(|e| RenderError::CreateSurface(e.to_string()))?;
        let gpu = GpuContext::from_instance(instance, Some(&surface)).await?;

        let size = window.inner_size();
        let (width, height) = (size.width.max(1), size.height.max(1));
        let mut config = surface
            .get_default_config(&gpu.adapter, width, height)
            .ok_or(RenderError::UnsupportedSurface)?;
        // Préférer un format sRGB : les couleurs des PNG s'affichent telles quelles.
        let caps = surface.get_capabilities(&gpu.adapter);
        if let Some(srgb) = caps.formats.iter().copied().find(|f| f.is_srgb()) {
            config.format = srgb;
        }
        // Phase 124 : scRGB si une sortie HDR est demandée et que l'écran est en HDR.
        let hdr_supported = hdr::supported(&caps);
        let hdr_status = hdr::plan(&hdr, hdr_supported, &surface.display_hdr_info(&gpu.adapter));
        if hdr_status.active {
            config.format = hdr::HDR_SURFACE_FORMAT;
            config.color_space = wgpu::SurfaceColorSpace::ExtendedSrgbLinear;
        }
        config.present_mode = wgpu::PresentMode::AutoVsync;
        let present_modes = caps.present_modes.clone();
        // Une page n'a que des écrans sans sRGB : le jeu y dessine par une vue sRGB.
        if drawn_format(config.format) != config.format {
            config.view_formats.push(drawn_format(config.format));
        }
        surface.configure(&gpu.device, &config);

        let sprites = SpriteRenderer::new(&gpu, drawn_format(config.format));
        let timer = GpuTimer::new(&gpu);
        Ok(Self {
            window,
            surface: Some(Arc::new(surface)),
            #[cfg(not(target_arch = "wasm32"))]
            creation: None,
            ready: None,
            config,
            gpu,
            sprites,
            three: None,
            perf: PerfOverlay::from_env(),
            timer,
            requested_size: (size.width, size.height),
            present_modes,
            surface_wait_ms: 0.0,
            overlay: None,
            split: None,
            hdr_request: hdr,
            hdr_supported,
            hdr_status,
            white: None,
        })
    }

    /// Phase 124 : demande une sortie HDR et relit l'état de l'écran (la fenêtre a pu changer
    /// d'écran). Luminances et marge s'appliquent tout de suite. `true` : passer d'un mode à
    /// l'autre change le format de la surface, donc tous les pipelines ; il faut rouvrir le
    /// rendu avec [`Self::into_recovery`].
    #[must_use]
    pub fn set_hdr(&mut self, request: HdrRequest) -> bool {
        self.hdr_request = request;
        let Some(surface) = &self.surface else {
            return false;
        };
        let plan = hdr::plan(
            &request,
            self.hdr_supported,
            &surface.display_hdr_info(&self.gpu.adapter),
        );
        let active = self.hdr_status.active;
        let reopen = plan.active != active;
        self.hdr_status = HdrStatus { active, ..plan };
        reopen
    }

    /// Phase 124 : état de la sortie HDR.
    #[must_use]
    pub fn hdr_status(&self) -> &HdrStatus {
        &self.hdr_status
    }

    /// Temps GPU (ms) d'une image récente, si l'adaptateur sait horodater (phase 63).
    #[must_use]
    pub fn gpu_frame_ms(&self) -> Option<f64> {
        self.timer.as_ref().and_then(GpuTimer::last_ms)
    }

    /// `true` si les temps GPU sont mesurables sur cet adaptateur.
    #[must_use]
    pub fn gpu_timing_supported(&self) -> bool {
        self.timer.is_some()
    }

    /// Contexte GPU.
    #[must_use]
    pub fn gpu(&self) -> &GpuContext {
        &self.gpu
    }

    /// Moteur de sprites (textures, filtrage par défaut, couleur de fond).
    #[must_use]
    pub fn sprites(&self) -> &SpriteRenderer {
        &self.sprites
    }

    /// Moteur de sprites, modifiable.
    pub fn sprites_mut(&mut self) -> &mut SpriteRenderer {
        &mut self.sprites
    }

    /// Charge un PNG comme texture de sprite.
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::load_png_file`].
    pub fn load_png_file(
        &mut self,
        path: impl AsRef<std::path::Path>,
    ) -> Result<crate::TextureId, RenderError> {
        self.sprites.load_png_file(&self.gpu, path)
    }

    /// Charge une image déjà décodée comme texture de sprite.
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::load_texture`].
    pub fn load_texture(
        &mut self,
        image: &crate::ImageData,
    ) -> Result<crate::TextureId, RenderError> {
        self.sprites.load_texture(&self.gpu, image)
    }

    /// Remplace l'image d'une texture (rechargement à chaud).
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::replace_texture`].
    pub fn replace_texture(
        &mut self,
        id: crate::TextureId,
        image: &crate::ImageData,
    ) -> Result<(), RenderError> {
        self.sprites.replace_texture(&self.gpu, id, image)
    }

    /// Recharge un PNG dans la texture `id` (même identifiant).
    ///
    /// # Errors
    /// Voir [`SpriteRenderer::replace_texture`] et [`ImageData::from_png_file`].
    pub fn replace_png_file(
        &mut self,
        id: crate::TextureId,
        path: impl AsRef<std::path::Path>,
    ) -> Result<(), RenderError> {
        let image = crate::ImageData::from_png_file(path)?;
        self.sprites.replace_texture(&self.gpu, id, &image)
    }

    /// Taille actuelle de la surface en pixels.
    #[must_use]
    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// Active (`true`, défaut) ou coupe la synchronisation verticale.
    pub fn set_vsync(&mut self, vsync: bool) {
        self.config.present_mode = if vsync {
            wgpu::PresentMode::AutoVsync
        } else {
            wgpu::PresentMode::AutoNoVsync
        };
        self.reconfigure();
    }

    /// Phase 97 : mode de présentation (synchro verticale, synchro rapide, immédiat),
    /// avec repli sur ce que la surface accepte. Renvoie le mode wgpu appliqué.
    pub fn set_present(&mut self, choice: crate::PresentChoice) -> wgpu::PresentMode {
        let mode = choice.resolve(&self.present_modes);
        if self.config.present_mode != mode {
            self.config.present_mode = mode;
            self.reconfigure();
        }
        mode
    }

    /// Phase 97 : nombre maximal d'images en attente d'affichage (1 à 3). 1 = latence la
    /// plus faible (le CPU attend le GPU), 2 = défaut (CPU et GPU travaillent en même
    /// temps), 3 = débit maximal, plus de latence.
    pub fn set_frame_latency(&mut self, frames: u32) {
        let frames = frames.clamp(1, 3);
        if self.config.desired_maximum_frame_latency != frames {
            self.config.desired_maximum_frame_latency = frames;
            self.reconfigure();
        }
    }

    /// Mode de présentation actuel et latence maximale demandée (phase 97).
    #[must_use]
    pub fn pacing(&self) -> (wgpu::PresentMode, u32) {
        (
            self.config.present_mode,
            self.config.desired_maximum_frame_latency,
        )
    }

    /// Modes de présentation acceptés par la surface (phase 97).
    #[must_use]
    pub fn present_modes(&self) -> &[wgpu::PresentMode] {
        &self.present_modes
    }

    /// À appeler sur `WindowEvent::Resized`. Une taille nulle (fenêtre minimisée) est ignorée
    /// jusqu'au prochain redimensionnement valide.
    pub fn resize(&mut self, width: u32, height: u32) {
        self.requested_size = (width, height);
        if width == 0 || height == 0 {
            return;
        }
        let max = self.gpu.max_texture_size();
        self.config.width = width.min(max);
        self.config.height = height.min(max);
        self.reconfigure();
    }

    /// Rend les images de la surface : elle ne se règle pas tant qu'une seule est tenue.
    fn free_surface(&mut self) {
        self.ready = None;
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(creation) = &self.creation {
            creation.presenter.finish();
        }
    }

    fn reconfigure(&mut self) {
        self.free_surface();
        if self.is_minimized() {
            return;
        }
        let mut config = self.config.clone();
        if self.creates_frames() {
            // Deux images par tour.
            config.desired_maximum_frame_latency = config.desired_maximum_frame_latency.max(2);
        }
        if let Some(surface) = &self.surface {
            surface.configure(&self.gpu.device, &config);
        }
    }

    /// Le système reprend la fenêtre (application Android mise en arrière-plan) : rend la
    /// surface et garde le périphérique, les textures et les pipelines (phase 147).
    pub fn suspend(&mut self) {
        self.free_surface();
        self.surface = None;
    }

    /// La fenêtre est revenue après [`Self::suspend`] : nouvelle surface, même périphérique.
    ///
    /// # Errors
    /// [`RenderError::SurfaceLost`] si la surface ne peut pas être créée.
    pub fn resume(&mut self) -> Result<(), RenderError> {
        let size = self.window.inner_size();
        self.recreate_surface()?;
        self.resize(size.width, size.height);
        Ok(())
    }

    fn is_minimized(&self) -> bool {
        self.requested_size.0 == 0 || self.requested_size.1 == 0
    }

    /// Rend et présente une image.
    ///
    /// # Errors
    /// [`RenderError::UnknownTexture`] si un sprite référence une texture non chargée,
    /// [`RenderError::SurfaceLost`] si la surface est perdue.
    pub fn render(
        &mut self,
        camera: &Camera2d,
        sprites: &[Sprite],
    ) -> Result<FrameStatus, RenderError> {
        self.render_content(Content::Sprites(camera, sprites))
    }

    /// Contexte GPU et moteur 3D à la fois (calculs GPU qui écrivent dans les maillages,
    /// ex. tissu simulé de la phase 32).
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn gpu_and_3d(&mut self) -> Result<(&GpuContext, &mut Renderer3d), RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => Ok((&self.gpu, three)),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Shaders compilés en pleine partie par le moteur 3D (0 = tout était prêt d'avance).
    #[must_use]
    pub fn late_pipelines(&self) -> u32 {
        self.three
            .as_ref()
            .map_or(0, |three| three.profile().pipeline_stutters)
    }

    /// Moteur 3D, créé à la première demande.
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn renderer_3d(&mut self) -> Result<&mut Renderer3d, RenderError> {
        if self.three.is_none() {
            self.three = Some(Renderer3d::boxed(&self.gpu, self.format())?);
        }
        self.three
            .as_deref_mut()
            .ok_or_else(|| RenderError::SurfaceLost("moteur 3D indisponible".to_owned()))
    }

    /// Moteur 3D, s'il est déjà créé.
    #[must_use]
    pub fn loaded_3d(&self) -> Option<&Renderer3d> {
        self.three.as_deref()
    }

    /// Retire le moteur 3D, pour le préparer sur un autre fil (phase 147).
    pub fn take_3d(&mut self) -> Option<Box<Renderer3d>> {
        self.three.take()
    }

    /// Donne un moteur 3D préparé ailleurs, avec ce contexte GPU et [`Self::format`].
    pub fn set_3d(&mut self, three: Box<Renderer3d>) {
        self.three = Some(three);
    }

    /// Contexte GPU et moteur 3D (créé à la première demande), empruntés ensemble.
    ///
    /// # Errors
    /// Voir [`Renderer3d::new`].
    pub fn gpu_and_renderer_3d(&mut self) -> Result<(&GpuContext, &mut Renderer3d), RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => Ok((&self.gpu, three)),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Ajoute un champ d'occurrences massif (phase 21).
    ///
    /// # Errors
    /// Voir [`Renderer3d::add_field`].
    pub fn add_field(
        &mut self,
        model: &ModelData,
        instances: Vec<crate::ScatterInstance>,
        settings: crate::FieldSettings,
    ) -> Result<crate::FieldId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.add_field(&self.gpu, model, instances, settings),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Occurrences dessinées à la dernière image, par champ (relecture GPU bloquante).
    ///
    /// # Errors
    /// [`RenderError::Readback`] si la relecture échoue.
    pub fn massive_visible_counts(
        &mut self,
    ) -> Result<Vec<(crate::FieldId, [u32; 3])>, RenderError> {
        match self.three.as_ref() {
            Some(three) => three.massive().visible_counts(&self.gpu),
            None => Ok(Vec::new()),
        }
    }

    /// Charge ou recharge à chaud un shader de matériau (phase 23).
    ///
    /// # Errors
    /// Voir [`Renderer3d::set_material_shader`].
    pub fn set_material_shader(
        &mut self,
        name: &str,
        source: &str,
    ) -> Result<crate::ShaderId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.set_material_shader(&self.gpu, name, source),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Charge un modèle 3D sur le GPU.
    ///
    /// # Errors
    /// Voir [`Renderer3d::load_model`].
    pub fn load_model(&mut self, model: &ModelData) -> Result<ModelId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.load_model(&self.gpu, model),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Dessine le contenu d'un panneau placé dans la scène (phase 144).
    ///
    /// # Errors
    /// Voir [`Renderer3d::update_panel`].
    pub fn update_panel(
        &mut self,
        id: Option<crate::PanelId>,
        size: (u32, u32),
        content: (&Camera2d, &[Sprite]),
    ) -> Result<crate::PanelId, RenderError> {
        self.renderer_3d()?;
        match self.three.as_mut() {
            Some(three) => three.update_panel(&self.gpu, &mut self.sprites, id, size, content),
            None => Err(RenderError::SurfaceLost(
                "moteur 3D indisponible".to_owned(),
            )),
        }
    }

    /// Rend et présente une image 3D.
    ///
    /// # Errors
    /// [`RenderError::UnknownModel`] si une instance référence un modèle non chargé,
    /// [`RenderError::SurfaceLost`] si la surface est perdue.
    pub fn render_3d(&mut self, frame: &Frame3d<'_>) -> Result<FrameStatus, RenderError> {
        self.renderer_3d()?;
        self.render_content(Content::Scene3d(frame))
    }

    /// Rend et présente une image d'écran partagé (phase 131) : `draw` est appelé une fois par
    /// rectangle de `rects`, avec la texture de la vue. L'interface donnée à
    /// [`Self::set_overlay`] est dessinée par-dessus l'ensemble.
    ///
    /// # Errors
    /// Erreur renvoyée par `draw`, ou [`RenderError::SurfaceLost`].
    pub fn render_split<'a>(
        &mut self,
        rects: &'a [ViewRect],
        draw: &'a mut SplitDraw<'a>,
    ) -> Result<FrameStatus, RenderError> {
        self.render_content(Content::Split(rects, draw))
    }

    /// Écran partagé 3D : une image par rectangle (mêmes modèles, caméras différentes).
    ///
    /// # Errors
    /// Voir [`Self::render_3d`].
    pub fn render_split_3d(
        &mut self,
        rects: &[ViewRect],
        frames: &[Frame3d<'_>],
    ) -> Result<FrameStatus, RenderError> {
        self.renderer_3d()?;
        self.render_split(rects, &mut |view| crate::split::draw_frame(view, frames))
    }

    /// Interface (HUD, chat) à dessiner par-dessus la **prochaine** image 3D ; à redonner à
    /// chaque image.
    pub fn set_overlay(&mut self, camera: Camera2d, sprites: Vec<Sprite>) {
        self.overlay = (!sprites.is_empty()).then_some((camera, sprites));
    }

    /// Affiche ou masque le compteur de performances (FPS, ms par image, GPU, résolution,
    /// préréglage) en haut à gauche. Aussi activable sans code par `SE_FPS_OVERLAY`.
    pub fn set_perf_overlay(&mut self, enabled: bool) {
        match (enabled, self.perf.is_some()) {
            (true, false) => self.perf = Some(PerfOverlay::new()),
            (false, true) => self.perf = None,
            _ => {}
        }
    }

    /// Compteur de performances, s'il est affiché (titre, préréglage, lignes libres).
    pub fn perf_overlay_mut(&mut self) -> Option<&mut PerfOverlay> {
        self.perf.as_mut()
    }

    /// Format de la surface (pour créer un pipeline externe, ex. `se_render2d`).
    #[must_use]
    pub fn format(&self) -> wgpu::TextureFormat {
        drawn_format(self.config.format)
    }

    /// Rend et présente une image dessinée par `draw` (encodeur, vue de la surface, taille).
    ///
    /// # Errors
    /// Erreur renvoyée par `draw`, ou [`RenderError::SurfaceLost`].
    pub fn render_custom<'a>(
        &mut self,
        draw: &'a mut crate::CustomDraw<'a>,
    ) -> Result<FrameStatus, RenderError> {
        self.render_content(Content::Custom(draw))
    }

    /// Temps passé à attendre que la surface donne une image à dessiner (ms), pour la dernière
    /// image : la carte graphique ou l'écran n'avait pas fini les précédentes.
    #[must_use]
    pub const fn surface_wait_ms(&self) -> f32 {
        self.surface_wait_ms
    }

    /// Attend dès maintenant que l'écran et la carte graphique puissent recevoir une image. À
    /// appeler avant de lire les entrées : l'image montre alors un geste plus récent que si elle
    /// attendait une fois calculée. Sans effet si l'image est déjà là.
    pub fn wait_surface(&mut self) {
        if self.ready.is_some() || self.is_minimized() {
            return;
        }
        // Avec des images créées, c'est le fil d'affichage qui demande les images de l'écran.
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(creation) = &self.creation {
            let asked = crate::clock::Instant::now();
            creation.presenter.wait_copied();
            self.surface_wait_ms = asked.elapsed().as_secs_f32() * 1000.0;
            return;
        }
        self.take_surface();
    }

    fn take_surface(&mut self) {
        if self.ready.is_some() {
            return;
        }
        let Some(surface) = &self.surface else {
            return;
        };
        let asked = crate::clock::Instant::now();
        self.ready = Some(surface.get_current_texture());
        self.surface_wait_ms = asked.elapsed().as_secs_f32() * 1000.0;
    }

    /// Ajoute (ou non) une image créée entre deux vraies images 3D. La vraie image est alors montrée
    /// une demi-période plus tard : le mouvement est plus fluide, mais le jeu répond un peu moins
    /// vite. Les images créées ne comptent pas comme des images par seconde.
    ///
    /// # Errors
    /// Moteur 3D ou fil d'affichage impossible à créer.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn set_frame_creation(&mut self, on: bool) -> Result<(), RenderError> {
        if on == self.creates_frames() {
            return Ok(());
        }
        self.renderer_3d()?;
        if let Some(three) = self.three.as_mut() {
            three.set_frame_creation(&self.gpu, on);
        }
        self.free_surface();
        self.creation = None;
        if on {
            let presenter = Presenter::new(self.gpu.device.clone(), self.gpu.queue.clone())
                .map_err(|e| RenderError::SurfaceLost(format!("fil d'affichage : {e}")))?;
            self.creation = Some(Creation {
                presenter,
                copy: crate::three::create_copy(&self.gpu.device, self.format()),
                images: None,
            });
        }
        // La file d'attente et la synchro dépendent de ce réglage.
        self.reconfigure();
        Ok(())
    }

    /// Des images sont créées entre les vraies.
    #[must_use]
    pub fn creates_frames(&self) -> bool {
        #[cfg(not(target_arch = "wasm32"))]
        return self.creation.is_some();
        #[cfg(target_arch = "wasm32")]
        false
    }

    /// Temps entre deux rafraîchissements de l'écran de la fenêtre, s'il est connu (ms).
    #[must_use]
    pub fn refresh_ms(&self) -> Option<f32> {
        let rate = self.window.current_monitor()?.refresh_rate_millihertz()?;
        (rate > 0).then(|| 1.0e6 / rate as f32)
    }

    /// Bilan des images créées ; `None` si le jeu n'en demande pas.
    #[must_use]
    pub fn created_frames(&self) -> Option<crate::CreatedFrames> {
        #[cfg(not(target_arch = "wasm32"))]
        return self.creation.as_ref().map(|c| c.presenter.report());
        #[cfg(target_arch = "wasm32")]
        None
    }

    /// Une page n'a qu'un fil et le navigateur décide de l'affichage : pas d'image créée.
    ///
    /// # Errors
    /// Aucune.
    #[cfg(target_arch = "wasm32")]
    pub fn set_frame_creation(&mut self, _on: bool) -> Result<(), RenderError> {
        Ok(())
    }

    /// Une vraie image 3D et celle qui la précède, calculée avec la vraie d'avant.
    #[cfg(not(target_arch = "wasm32"))]
    fn draw_created_pair(&mut self, scene: &Frame3d<'_>) -> Result<FrameStatus, RenderError> {
        let size = (self.config.width, self.config.height);
        if self
            .creation
            .as_ref()
            .is_some_and(|c| c.presenter.is_broken())
        {
            self.reconfigure();
        }
        let format = self.format();
        let headroom = self.hdr_status.headroom;
        let device = self.gpu.device.clone();
        let (Some(creation), Some(three), Some(surface)) =
            (&mut self.creation, &mut self.three, &self.surface)
        else {
            return Ok(FrameStatus::Skipped);
        };
        let surface = Arc::clone(surface);
        let images = creation.images(&device, size, format);
        three.set_hdr_headroom(headroom);
        three.select_view(0, 1);
        let Some(target) = three.real_target(&self.gpu, size) else {
            return Ok(FrameStatus::Skipped);
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("se_render.pair_encoder"),
        });
        if let Some(timer) = self.timer.as_mut() {
            timer.poll(&self.gpu, false);
            timer.begin(&mut encoder);
        }
        three.cut_in_half();
        three.draw(&self.gpu, &mut encoder, &target, size, scene)?;
        let preset = three.last_post_settings().quality.name();
        three.draw_real(&self.gpu, &mut encoder, &images[0]);
        let created = three.draw_created(&self.gpu, &mut encoder, &images[1]);
        // L'interface est nette sur les deux images : elle n'est pas déformée avec la scène.
        let overlay = self.overlay.take();
        for view in images.iter().take(if created { 2 } else { 1 }) {
            self.overlay.clone_from(&overlay);
            self.draw_overlay(&mut encoder, view, size)?;
            self.draw_perf_and_white(&mut encoder, view, size, preset)?;
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.end(&mut encoder);
        }
        let (Some(creation), Some(three)) = (&self.creation, &mut self.three) else {
            return Ok(FrameStatus::Skipped);
        };
        // Sans effet si [`Self::wait_surface`] l'a déjà fait.
        creation.presenter.wait_copied();
        // Les cartes graphiques affichent dans l'ordre du travail reçu : la vraie image d'avant part
        // entre les deux moitiés de celle-ci, sans que la carte attende.
        if let Some((half, ms)) = three.take_first_half() {
            self.gpu.queue.submit([half]);
            creation.presenter.half_sent(ms);
        } else {
            // Rien à calculer pendant l'attente : la vraie image part tout de suite.
            creation.presenter.half_sent(0.0);
        }
        let asked = crate::clock::Instant::now();
        creation.presenter.wait_shown();
        self.surface_wait_ms += asked.elapsed().as_secs_f32() * 1000.0;
        three.submit(&self.gpu, encoder);
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
        let group = |view| crate::three::screen_group(&device, &creation.copy, view);
        creation.presenter.show(Pair {
            surface,
            window: self.window.clone(),
            format,
            created: created.then(|| group(&images[1])),
            real: group(&images[0]),
            copy: creation.copy.clone(),
        });
        Ok(FrameStatus::Presented)
    }

    fn render_content(&mut self, content: Content<'_>) -> Result<FrameStatus, RenderError> {
        if self.is_minimized() {
            return Ok(FrameStatus::Skipped);
        }
        #[cfg(not(target_arch = "wasm32"))]
        let content = match content {
            Content::Scene3d(scene) if self.creates_frames() => {
                return self.draw_created_pair(scene);
            }
            other => other,
        };
        // Une image sans création (menu, 2D) attend son tour derrière les précédentes.
        #[cfg(not(target_arch = "wasm32"))]
        if self.creation.as_ref().is_some_and(|c| c.presenter.finish()) {
            self.reconfigure();
        }
        self.take_surface();
        let Some(got) = self.ready.take() else {
            return Ok(FrameStatus::Skipped);
        };
        let frame = match got {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                // On affiche quand même cette image, puis on reconfigure pour la suivante.
                let status = self.draw_and_present(frame, content);
                self.reconfigure();
                return status;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.reconfigure();
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Lost => {
                self.recreate_surface()?;
                return Ok(FrameStatus::Skipped);
            }
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(RenderError::SurfaceLost(
                    "erreur de validation wgpu à l'acquisition de l'image".to_owned(),
                ));
            }
        };
        self.draw_and_present(frame, content)
    }

    fn draw_and_present(
        &mut self,
        frame: wgpu::SurfaceTexture,
        content: Content<'_>,
    ) -> Result<FrameStatus, RenderError> {
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor {
            format: Some(self.format()),
            ..wgpu::TextureViewDescriptor::default()
        });
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("se_render.frame_encoder"),
            });
        if let Some(timer) = self.timer.as_mut() {
            // Résultat de l'image précédente, sans attendre le GPU.
            timer.poll(&self.gpu, false);
            timer.begin(&mut encoder);
        }
        let size = (self.config.width, self.config.height);
        if let Some(three) = self.three.as_mut() {
            three.set_hdr_headroom(self.hdr_status.headroom);
        }
        let mut preset = "2D";
        let scene_3d = matches!(content, Content::Scene3d(_));
        match content {
            Content::Sprites(camera, sprites) => {
                self.sprites
                    .draw(&self.gpu, &mut encoder, &view, size, camera, sprites)?;
            }
            Content::Scene3d(scene) => {
                if let Some(three) = self.three.as_mut() {
                    three.select_view(0, 1);
                    three.draw(&self.gpu, &mut encoder, &view, size, scene)?;
                    preset = three.last_post_settings().quality.name();
                }
                self.draw_overlay(&mut encoder, &view, size)?;
            }
            Content::Custom(draw) => {
                draw(&self.gpu, &mut encoder, &view, size)?;
                self.draw_overlay(&mut encoder, &view, size)?;
            }
            Content::Split(rects, draw) => {
                let format = self.format();
                let split = self
                    .split
                    .get_or_insert_with(|| SplitScreen::new(&self.gpu, format));
                split.draw(
                    &self.gpu,
                    &mut self.sprites,
                    self.three.as_deref_mut(),
                    &mut encoder,
                    (&view, size),
                    rects,
                    draw,
                )?;
                if let Some(three) = &self.three {
                    preset = three.last_post_settings().quality.name();
                }
                self.draw_overlay(&mut encoder, &view, size)?;
            }
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.end(&mut encoder);
        }
        self.draw_perf_and_white(&mut encoder, &view, size, preset)?;
        match self.three.as_mut().filter(|_| scene_3d) {
            // Le temps d'envoi compte dans le profil de l'image 3D (phase 105).
            Some(three) => three.submit(&self.gpu, encoder),
            None => {
                self.gpu.queue.submit([encoder.finish()]);
            }
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
        self.window.pre_present_notify();
        self.gpu.queue.present(frame);
        Ok(FrameStatus::Presented)
    }

    /// Compteur de performances, puis blanc de l'écran HDR.
    fn draw_perf_and_white(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: (u32, u32),
        preset: &str,
    ) -> Result<(), RenderError> {
        // Après la mesure GPU : le compteur ne compte pas dans le temps qu'il affiche.
        let format = self.format();
        if let Some(perf) = self.perf.as_mut() {
            let gpu_ms = self.timer.as_ref().and_then(GpuTimer::last_ms);
            perf.draw(&self.gpu, encoder, view, format, size, preset, gpu_ms)?;
        }
        if self.hdr_status.active {
            let scale = self.hdr_status.scale;
            self.white
                .get_or_insert_with(|| WhiteScale::new(&self.gpu.device))
                .draw(encoder, view, scale);
        }
        Ok(())
    }

    fn draw_overlay(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        size: (u32, u32),
    ) -> Result<(), RenderError> {
        match self.overlay.take() {
            Some((camera, sprites)) => self
                .sprites
                .draw_over(&self.gpu, encoder, view, size, &camera, &sprites),
            None => Ok(()),
        }
    }

    fn recreate_surface(&mut self) -> Result<(), RenderError> {
        self.free_surface();
        self.surface = Some(Arc::new(
            self.gpu
                .instance
                .create_surface(self.window.clone())
                .map_err(|e| RenderError::SurfaceLost(e.to_string()))?,
        ));
        self.reconfigure();
        Ok(())
    }
}
