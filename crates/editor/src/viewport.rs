//! Viewport : la scène est rendue dans une texture GPU affichée par egui. Scène 2D : sprites
//! et caméra 2D. Scène 3D (phase 108) : même rendu que le jeu, avec une caméra libre.

use client::hud::{Hud, visible_labels};
use client::sort_view::SortView;
use client::view::{SceneTextures, collect_sprites_with, load_image};
use client::view3d::{SceneModels, has_3d};
use client::view3d_texture::{Boxes, FirstLook, ModelBox, TextureTarget, render_texture};
use egui::{Pos2, Rect, Vec2 as EVec2};
use glam::{DVec3, Vec2, Vec3};
use se_command::EntityId;
use se_core::Engine;
use se_render::{
    Camera2d, Camera3d, GpuContext, ImageData, RenderError, Renderer3d, Sprite, SpriteRenderer,
    TextureFilter, TextureId,
};

use crate::orbit::{self, Orbit};

/// Format de la texture du viewport.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

/// Moteur 3D en cours de création sur un autre fil.
type Opening = se_core::beside::Job<Result<Box<Renderer3d>, RenderError>>;

fn open_renderer(gpu: &GpuContext, beside: bool) -> Result<Box<Renderer3d>, RenderError> {
    let mut renderer = Renderer3d::boxed(gpu, FORMAT)?;
    renderer.show_when_ready = beside;
    Ok(renderer)
}

/// Vue 3D : moteur 3D, modèles chargés et caméra libre.
struct View3d {
    renderer: Box<Renderer3d>,
    models: SceneModels,
    last_frame: std::time::Instant,
}

/// Charge les textures du HUD dans le rendu de sprites du viewport.
struct HudLoader<'a> {
    sprites: &'a mut SpriteRenderer,
    gpu: &'a GpuContext,
}

impl se_ui::TextureLoader for HudLoader<'_> {
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError> {
        self.sprites.load_texture(self.gpu, image)
    }

    fn replace_texture(&mut self, id: TextureId, image: &ImageData) -> Result<(), RenderError> {
        self.sprites.replace_texture(self.gpu, id, image)
    }
}

/// Cible de rendu du viewport + caméra de l'éditeur.
pub struct Viewport {
    sprites: SpriteRenderer,
    textures: SceneTextures,
    last_reload_check: Option<std::time::Instant>,
    target: Option<(wgpu::Texture, wgpu::TextureView, (u32, u32))>,
    /// Temps GPU du rendu de la scène (phase 63), si l'adaptateur sait horodater.
    timer: Option<se_render::GpuTimer>,
    /// Texture enregistrée auprès d'egui (fenêtre principale).
    pub texture_id: Option<egui::TextureId>,
    /// Vue de la texture lue par egui, pour l'afficher aussi dans une fenêtre détachée.
    egui_view: Option<wgpu::TextureView>,
    /// Augmente à chaque recréation de la texture (changement de taille).
    pub generation: u64,
    /// Caméra de l'éditeur (indépendante du jeu).
    pub camera: Camera2d,
    /// Derniers sprites dessinés (sélection à la souris).
    pub last_sprites: Vec<(se_command::EntityId, Sprite)>,
    asset_root: std::path::PathBuf,
    hud: Hud,
    /// Rendu 2D éclairé : tilemaps, lumières, parallax, météo.
    lit: Option<Box<(se_render2d::Renderer2d, client::view2d::Scene2d)>>,
    /// Étendue du dernier dessin 2D éclairé (une carte de tuiles n'est pas un sprite).
    lit_bounds: Option<(Vec2, Vec2)>,
    /// Caméra d'édition, gardée pendant que la vue suit celle du jeu.
    before_play: Option<Camera2d>,
    /// À part en mémoire : des dizaines de Ko.
    three: Option<Box<View3d>>,
    /// La dernière image était en 3D.
    pub is_3d: bool,
    /// Caméra libre de la vue 3D ; `None` : reprise de la caméra de la scène.
    pub orbit: Option<Orbit>,
    /// Phase 113 : point du monde d'où sont mesurés la caméra et les modèles de la dernière
    /// image 3D.
    pub origin: DVec3,
    /// Tri d'une caméra montré à la place du jeu, vu par la caméra libre.
    pub sort: Option<SortView>,
    /// Caméra qui suit le véhicule conduit depuis l'atelier (phase 166).
    pub chase: Option<Orbit>,
    /// Caméra de la dernière image 3D.
    pub camera3d: Camera3d,
    /// La dernière image 3D était vue par la caméra du jeu.
    shown_game: bool,
    /// Modèles de la dernière image 3D (sélection à la souris).
    pub last_models: Vec<(EntityId, ModelBox)>,
    /// Révision des modèles de `last_models`.
    models_revision: Option<u64>,
    /// Les modèles se lisent à côté de la fenêtre, qui reste utilisable.
    beside: bool,
    opening: Option<Opening>,
    /// Modèles de la scène pendant que le moteur 3D prépare sa première image.
    warming: Option<Box<SceneModels>>,
    /// (arrivés, demandés) pendant que les modèles de la scène arrivent.
    coming: Option<(usize, usize)>,
    /// Vue du jeu en cours quand il n'est pas dans la scène ([`crate::play_place`]).
    pub game: Option<Box<Viewport>>,
    /// Taille voulue pour la vue du jeu, en pixels.
    pub game_pixels: (u32, u32),
    /// Finesse de la vue du jeu (1 : un pixel par point), pour l'éditeur sans carte graphique.
    pub game_scale: f32,
    /// Dernier dessin de la scène pendant que le jeu tourne ailleurs.
    drawn_at: Option<std::time::Instant>,
    /// La scène était à l'écran à la dernière image, et la souris dessus.
    seen: Option<bool>,
}

/// Temps entre deux images de la scène pendant que le jeu tourne ailleurs, sauf sous la souris :
/// le reste de l'ordinateur est pour le jeu.
const SCENE_PACE: std::time::Duration = std::time::Duration::from_millis(33);

impl Viewport {
    /// Viewport pour les images de `asset_root`.
    #[must_use]
    pub fn new(gpu: &GpuContext, asset_root: &std::path::Path) -> Self {
        let mut sprites = SpriteRenderer::new(gpu, FORMAT);
        sprites.set_default_filter(TextureFilter::Nearest);
        Self {
            sprites,
            textures: SceneTextures::new(asset_root),
            last_reload_check: None,
            target: None,
            timer: se_render::GpuTimer::new(gpu),
            texture_id: None,
            egui_view: None,
            generation: 0,
            camera: Camera2d::new(Vec2::ZERO, 12.0),
            last_sprites: Vec::new(),
            asset_root: asset_root.to_path_buf(),
            hud: Hud::new(asset_root),
            lit: None,
            lit_bounds: None,
            before_play: None,
            three: None,
            is_3d: false,
            orbit: None,
            origin: DVec3::ZERO,
            sort: None,
            chase: None,
            camera3d: Camera3d::default(),
            shown_game: false,
            last_models: Vec::new(),
            models_revision: None,
            beside: false,
            opening: None,
            warming: None,
            coming: None,
            game: None,
            game_pixels: (1280, 720),
            game_scale: 1.0,
            drawn_at: None,
            seen: None,
        }
    }

    /// La scène est à l'écran ; `busy` : la souris est dessus.
    pub(crate) fn seen(&mut self, busy: bool) {
        self.seen = Some(busy);
    }

    /// Faut-il redessiner la scène alors que le jeu tourne ailleurs ?
    pub(crate) fn scene_due(&mut self) -> bool {
        let due = match self.seen.take() {
            // Cachée derrière un autre onglet.
            None => self.drawn_at.is_none(),
            Some(busy) => busy || self.drawn_at.is_none_or(|t| t.elapsed() >= SCENE_PACE),
        };
        if due {
            self.drawn_at = Some(std::time::Instant::now());
        }
        due
    }

    /// La vue du jeu attend la partie suivante ; longtemps sans jouer, sa mémoire est rendue.
    pub(crate) fn rest_game(&mut self, egui_renderer: &mut egui_wgpu::Renderer) {
        const KEPT: std::time::Duration = std::time::Duration::from_secs(120);
        if self.game.is_some() && self.drawn_at.is_none_or(|t| t.elapsed() > KEPT) {
            self.drop_game(egui_renderer);
        }
    }

    /// Retire la vue du jeu et libère sa texture.
    pub(crate) fn drop_game(&mut self, egui_renderer: &mut egui_wgpu::Renderer) {
        if let Some(id) = self.game.take().and_then(|game| game.texture_id) {
            egui_renderer.free_texture(&id);
        }
    }

    /// Vue d'une vraie fenêtre : les modèles se lisent sur d'autres fils et apparaissent un à un.
    /// Sans cet appel, chaque image attend toute la scène (captures, éditeur sans fenêtre).
    #[must_use]
    pub fn beside_window(mut self) -> Self {
        self.beside = true;
        self.coming = Some((0, 0));
        self
    }

    pub(crate) fn is_beside(&self) -> bool {
        self.beside
    }

    /// (arrivés, demandés) pendant que les modèles de la scène arrivent ; `None` : tout est là.
    #[must_use]
    pub fn coming(&self) -> Option<(usize, usize)> {
        self.coming
    }

    /// Repart de zéro pour les assets d'un autre projet ; la texture affichée reste.
    pub fn change_project(&mut self, gpu: &GpuContext, asset_root: &std::path::Path) {
        let mut next = Self::new(gpu, asset_root);
        next.beside = self.beside;
        // Rien n'a encore été dessiné : une capture attend.
        next.coming = self.beside.then_some((0, 0));
        next.sprites.clear_color = self.sprites.clear_color;
        next.target = self.target.take();
        next.egui_view = self.egui_view.take();
        next.texture_id = self.texture_id;
        next.generation = self.generation;
        next.game_scale = self.game_scale;
        next.game = self.game.take();
        if let Some(game) = &mut next.game {
            game.change_project(gpu, asset_root);
        }
        *self = next;
    }

    /// Repart de zéro sur un nouveau GPU (phase 120) : même projet, mêmes caméras ; textures,
    /// modèles et image sont recréés au prochain rendu.
    pub fn gpu_restored(&mut self, gpu: &GpuContext) {
        let mut next = Self::new(gpu, &self.asset_root);
        next.beside = self.beside;
        next.coming = self.beside.then_some((0, 0));
        next.sprites.clear_color = self.sprites.clear_color;
        next.generation = self.generation + 1;
        next.camera = self.before_play.unwrap_or(self.camera);
        next.camera3d = self.camera3d;
        next.origin = self.origin;
        next.orbit = self.orbit.take();
        next.game_pixels = self.game_pixels;
        next.game_scale = self.game_scale;
        *self = next;
    }

    /// Vue de la texture du viewport telle qu'egui la lit (à enregistrer dans le rendu egui
    /// d'une autre fenêtre). `None` avant le premier rendu.
    #[must_use]
    pub fn egui_view(&self) -> Option<&wgpu::TextureView> {
        self.egui_view.as_ref()
    }

    /// Mesures du moteur 3D pour la dernière image, si la scène est en 3D.
    #[must_use]
    pub fn render_profile(&self) -> Option<&se_render::RenderProfile> {
        self.three.as_ref().map(|three| three.renderer.profile())
    }

    /// Moteur 3D de la vue, si la scène est en 3D.
    #[must_use]
    pub fn renderer_3d(&self) -> Option<&Renderer3d> {
        self.three.as_ref().map(|three| &*three.renderer)
    }

    /// Temps GPU (ms) du rendu de la scène, si l'adaptateur sait horodater.
    #[must_use]
    pub fn gpu_frame_ms(&self) -> Option<f64> {
        self.timer.as_ref().and_then(se_render::GpuTimer::last_ms)
    }

    /// Temps GPU (ms) d'une image de la vue 3D, lots de commandes partis en avance compris.
    #[must_use]
    pub fn image_cost_ms(&self) -> Option<f64> {
        let inside = self
            .render_profile()
            .filter(|p| p.gpu_timing)
            .map(|p| f64::from(p.gpu_ms));
        match (self.gpu_frame_ms(), inside) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        }
    }

    /// Plus grande échelle de rendu des prochaines images 3D ; `None` : celle du projet.
    pub fn cap_scale(&mut self, cap: Option<f32>) {
        if let Some(three) = self.three.as_mut() {
            three.renderer.scale_cap = cap;
        }
    }

    /// Rend la scène à `size` pixels et met à jour la texture egui. `game_camera` : une
    /// scène 3D est vue par la caméra du jeu (pendant la lecture) et non par la caméra libre.
    pub fn render(
        &mut self,
        gpu: &GpuContext,
        egui_renderer: &mut egui_wgpu::Renderer,
        engine: &mut Engine,
        size: (u32, u32),
        game_camera: bool,
        game_ui: Option<&mut client::game_ui::GameUi>,
    ) -> Result<(), String> {
        let size = (size.0.clamp(1, 8192), size.1.clamp(1, 8192));
        if self.target.as_ref().is_none_or(|(_, _, s)| *s != size) {
            let texture = Self::target_texture(gpu, size);
            let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
            // egui (surface non sRGB) attend des couleurs déjà encodées en
            // gamma : il lit la même mémoire via une vue Unorm.
            let egui_view = texture.create_view(&wgpu::TextureViewDescriptor {
                format: Some(wgpu::TextureFormat::Rgba8Unorm),
                ..Default::default()
            });
            match self.texture_id {
                Some(id) => egui_renderer.update_egui_texture_from_wgpu_texture(
                    &gpu.device,
                    &egui_view,
                    wgpu::FilterMode::Nearest,
                    id,
                ),
                None => {
                    self.texture_id = Some(egui_renderer.register_native_texture(
                        &gpu.device,
                        &egui_view,
                        wgpu::FilterMode::Nearest,
                    ));
                }
            }
            self.target = Some((texture, view, size));
            self.egui_view = Some(egui_view);
            self.generation += 1;
        }
        self.draw(gpu, engine, game_camera, game_ui)
    }

    /// Texture où dessiner la vue, à lire par egui ou à copier (captures d'écran).
    #[must_use]
    pub fn target_texture(gpu: &GpuContext, size: (u32, u32)) -> wgpu::Texture {
        gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("editor.viewport"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
        })
    }

    /// Image affichée, telle qu'elle vient d'être dessinée.
    #[must_use]
    pub fn texture(&self) -> Option<&wgpu::Texture> {
        self.target.as_ref().map(|(texture, ..)| texture)
    }

    /// Dessine la même vue dans `texture` ([`Self::target_texture`]) sans toucher à l'image
    /// affichée (phase 220).
    ///
    /// # Errors
    /// Voir [`Self::render`].
    pub fn render_to(
        &mut self,
        gpu: &GpuContext,
        engine: &mut Engine,
        texture: &wgpu::Texture,
        game_camera: bool,
        game_ui: Option<&mut client::game_ui::GameUi>,
    ) -> Result<(), String> {
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let size = (texture.width(), texture.height());
        let shown = self.target.replace((texture.clone(), view, size));
        let drawn = self.draw(gpu, engine, game_camera, game_ui);
        self.target = shown;
        drawn
    }

    fn draw(
        &mut self,
        gpu: &GpuContext,
        engine: &mut Engine,
        game_camera: bool,
        game_ui: Option<&mut client::game_ui::GameUi>,
    ) -> Result<(), String> {
        let Some(size) = self.target.as_ref().map(|t| t.2) else {
            return Ok(());
        };
        let was_coming = self.coming.take().is_some();
        self.is_3d = has_3d(&mut engine.world);
        if self.is_3d {
            return self.render_3d(gpu, engine, game_camera, was_coming, game_ui);
        }
        self.last_models.clear();
        self.models_revision = None;
        // Rechargement à chaud des images modifiées (spritesheets du pixel art, PNG externes).
        let reload = self
            .last_reload_check
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(500));
        if reload {
            self.last_reload_check = Some(std::time::Instant::now());
            let sprites_renderer = &mut self.sprites;
            for (_, result) in self
                .textures
                .reload_changed(&mut |id, path: &std::path::Path| {
                    let img = load_image(path)?;
                    sprites_renderer.replace_texture(gpu, id, &img)?;
                    Ok::<_, se_render::RenderError>((img.width(), img.height()))
                })
            {
                if let Err(e) = result {
                    eprintln!("{e}");
                }
            }
        }
        let mut load = |path: &std::path::Path| {
            let img = load_image(path)?;
            let size = (img.width(), img.height());
            self.sprites.load_texture(gpu, &img).map(|id| (id, size))
        };
        let alpha = engine.alpha();
        // Pendant la lecture, la vue est celle du jeu (composant Camera2d, `camera.follow`).
        let game_view = game_camera
            .then(|| se_script_api::camera::view_2d(&mut engine.world, alpha))
            .flatten();
        match game_view {
            Some((center, height)) => {
                self.before_play.get_or_insert(self.camera);
                self.camera = Camera2d::new(center, height);
            }
            None if !game_camera => {
                if let Some(camera) = self.before_play.take() {
                    self.camera = camera;
                }
            }
            None => {}
        }
        let advanced = client::view2d::has_advanced_2d(&mut engine.world);
        self.last_sprites.clear();
        let last_sprites = &mut self.last_sprites;
        let mut sprites = collect_sprites_with(
            &mut engine.world,
            alpha,
            &mut self.textures,
            &mut load,
            |id, sprite| last_sprites.push((id.unwrap_or(EntityId(0)), *sprite)),
        )
        .map_err(|e| format!("{e:#}"))?;
        let content = if advanced {
            let (renderer, scene) = self
                .lit
                .get_or_insert_with(|| {
                    let mut renderer = se_render2d::Renderer2d::new(gpu, FORMAT);
                    renderer.set_default_filter(TextureFilter::Nearest);
                    Box::new((
                        renderer,
                        client::view2d::Scene2d::new(self.asset_root.clone()),
                    ))
                })
                .as_mut();
            if reload {
                scene.reload_changed(renderer, gpu);
            }
            let time = client::view2d::scene_time(engine);
            let content = scene
                .collect(
                    &mut engine.world,
                    &engine.registry,
                    alpha,
                    time,
                    renderer,
                    gpu,
                )
                .map_err(|e| format!("{e:#}"))?;
            sprites.clear();
            Some(content)
        } else {
            None
        };
        self.lit_bounds = content.as_ref().and_then(client::view2d::World2d::bounds);
        if game_camera && game_view.is_none() && self.before_play.is_none() {
            // Aucune caméra dans la scène : la vue que le joueur aura.
            self.before_play = Some(self.camera);
            let shown: Vec<Sprite> = self.last_sprites.iter().map(|(_, s)| *s).collect();
            let bounds = self
                .lit_bounds
                .or_else(|| client::view::sprite_bounds(&shown));
            let aspect = size.0 as f32 / size.1 as f32;
            self.camera = client::view2d::default_view(bounds, aspect);
        }
        let Some((_, view, size)) = &self.target else {
            return Ok(());
        };
        let labels = visible_labels(engine);
        self.hud.sync(&engine.world);
        self.sprites.color_matrix = client::accessibility::color_matrix(&engine.world);
        let mut loader = HudLoader {
            sprites: &mut self.sprites,
            gpu,
        };
        let hud = self.hud.sprites(&labels, &mut loader, &self.camera, *size);
        sprites.extend(hud.map_err(|e| format!("textes à l'écran : {e:#}"))?);
        // Écrans du jeu (`.seui`) pendant la lecture.
        if let Some(ui) = game_ui {
            sprites.extend(
                ui.sprites(&engine.world, &mut loader, &self.camera, *size)
                    .map_err(|e| format!("écrans du jeu : {e}"))?,
            );
        }
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("editor.viewport_encoder"),
            });
        if let Some(timer) = self.timer.as_mut() {
            timer.poll(gpu, false);
            timer.begin(&mut encoder);
        }
        match (&content, &mut self.lit) {
            (Some(content), Some(lit)) => {
                let renderer = &mut lit.0;
                let aspect = size.0 as f32 / size.1 as f32;
                let shown = content.sprites(&self.camera, aspect);
                let frame = content.frame(&self.camera, &shown, [0.05, 0.05, 0.08, 1.0]);
                renderer
                    .draw(gpu, &mut encoder, view, *size, &frame)
                    .map_err(|e| e.to_string())?;
                self.sprites
                    .draw_over(gpu, &mut encoder, view, *size, &self.camera, &sprites)
                    .map_err(|e| e.to_string())?;
            }
            _ => {
                self.sprites
                    .draw(gpu, &mut encoder, view, *size, &self.camera, &sprites)
                    .map_err(|e| e.to_string())?;
            }
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.end(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
        Ok(())
    }

    /// Crée le moteur 3D sur un autre fil, puis lui fait dessiner une image hors écran : le ciel,
    /// l'eau et les effets de la scène se compilent là. `true` quand la vue a le moteur.
    fn opened(
        &mut self,
        gpu: &GpuContext,
        engine: &mut Engine,
        game_camera: bool,
    ) -> Result<bool, String> {
        let job = match self.opening.take() {
            Some(job) => job,
            None => {
                let gpu = gpu.clone();
                let open = move || open_renderer(&gpu, true);
                match se_core::beside::spawn("vue 3D", open) {
                    Ok(job) => job,
                    // Sans fil disponible, la fenêtre attend comme avant.
                    Err(_) => return Ok(true),
                }
            }
        };
        if !job.is_finished() {
            self.opening = Some(job);
            return Ok(false);
        }
        let mut renderer = (job.join())
            .map_err(|_| "vue 3D : sa préparation s'est arrêtée".to_owned())?
            .map_err(|e| format!("vue 3D : {e}"))?;
        let models = match self.warming.take() {
            Some(models) => *models,
            None => {
                let mut models = SceneModels::beside_game(self.asset_root.clone());
                let Some((_, _, size)) = self.target else {
                    return Ok(false);
                };
                let orbit = match self.chase {
                    Some(chase) => Some(chase),
                    None => self.orbit.filter(|_| !game_camera),
                };
                let look = FirstLook::new(
                    (gpu, &mut renderer),
                    &mut self.sprites,
                    size,
                    &mut engine.world,
                    &engine.registry,
                    &mut models,
                    (
                        orbit.as_ref().map(Orbit::eye),
                        |scene: &dyn Fn() -> Camera3d, origin| {
                            orbit.as_ref().map_or_else(scene, |o| o.camera(origin))
                        },
                    ),
                )
                .map_err(|e| format!("{e:#}"))?;
                let gpu = gpu.clone();
                let draw = move || {
                    look.draw(&gpu, &mut renderer, size)?;
                    Ok(renderer)
                };
                // Sans fil disponible, le moteur est refait par la fenêtre, qui attend.
                let Ok(job) = se_core::beside::spawn("vue 3D", draw) else {
                    return Ok(true);
                };
                self.warming = Some(Box::new(models));
                self.opening = Some(job);
                return Ok(false);
            }
        };
        self.three = Some(Box::new(View3d {
            renderer,
            models,
            last_frame: std::time::Instant::now(),
        }));
        Ok(true)
    }

    /// Scène 3D, avec les textes du jeu par-dessus.
    fn render_3d(
        &mut self,
        gpu: &GpuContext,
        engine: &mut Engine,
        game_camera: bool,
        was_coming: bool,
        game_ui: Option<&mut client::game_ui::GameUi>,
    ) -> Result<(), String> {
        // La vue se promène d'abord depuis là où était la caméra à figer.
        let watching = self.sort.is_some();
        if let Some(sort) = &mut self.sort
            && let Some((.., size)) = &self.target
        {
            sort.freeze(self.origin, self.camera3d, *size);
            if self.shown_game {
                self.orbit = Some(Orbit::from_camera(&self.camera3d, self.origin));
            }
        }
        let game_camera = game_camera && !watching;
        self.shown_game = game_camera;
        self.last_sprites.clear();
        if self.three.is_none() && self.beside && !self.opened(gpu, engine, game_camera)? {
            self.coming = Some((0, 0));
            return Ok(());
        }
        let Some((_, view, size)) = &self.target else {
            return Ok(());
        };
        let three = match &mut self.three {
            Some(three) => three,
            slot => slot.insert(Box::new(View3d {
                renderer: open_renderer(gpu, self.beside).map_err(|e| format!("vue 3D : {e}"))?,
                models: if self.beside {
                    SceneModels::beside_game(self.asset_root.clone())
                } else {
                    SceneModels::new(self.asset_root.clone())
                },
                last_frame: std::time::Instant::now(),
            })),
        };
        let dt = three.last_frame.elapsed().as_secs_f32().clamp(0.001, 0.25);
        three.last_frame = std::time::Instant::now();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("editor.viewport_3d_encoder"),
            });
        if let Some(timer) = self.timer.as_mut() {
            timer.poll(gpu, false);
            timer.begin(&mut encoder);
        }
        let alpha = engine.alpha();
        let placed = (engine.world.query::<&se_ecs::Camera3d>())
            .iter(&engine.world)
            .next()
            .is_some();
        let orbit = &mut self.orbit;
        let chase = self.chase.filter(|_| !watching);
        let eye = match chase {
            Some(chase) => Some(chase.eye()),
            None => orbit.as_ref().filter(|_| !game_camera).map(Orbit::eye),
        };
        let drawn = render_texture(
            TextureTarget {
                gpu,
                three: &mut three.renderer,
                sprites: &mut self.sprites,
                encoder: &mut encoder,
                view,
                size: *size,
                playing: game_camera,
                sort: self.sort.as_mut(),
                known: self.models_revision,
            },
            &mut engine.world,
            &engine.registry,
            alpha,
            &mut three.models,
            dt,
            (eye, |scene: &dyn Fn() -> Camera3d, origin| {
                if orbit.is_none() && was_coming && !placed {
                    // Sans caméra dans la scène, on cadre ce qui est arrivé, puis l'ensemble.
                    return scene();
                }
                let free = orbit.get_or_insert_with(|| Orbit::from_camera(&scene(), origin));
                match chase {
                    Some(chase) => chase.camera(origin),
                    None if game_camera => scene(),
                    None => free.camera(origin),
                }
            }),
        )
        .map_err(|e| format!("{e:#}"))?;
        let shaders = three.renderer.waits_shaders().then_some((0, 0));
        self.coming = three.models.coming().or(shaders);
        let labels = visible_labels(engine);
        self.hud.sync(&engine.world);
        self.sprites.color_matrix = client::accessibility::color_matrix(&engine.world);
        let camera = Camera2d::new(Vec2::ZERO, 10.0);
        let mut loader = HudLoader {
            sprites: &mut self.sprites,
            gpu,
        };
        let mut hud = self
            .hud
            .sprites(&labels, &mut loader, &camera, *size)
            .map_err(|e| format!("textes à l'écran : {e:#}"))?;
        // Phase 171 : écrans du jeu pendant la lecture.
        if let Some(ui) = game_ui.filter(|_| !watching) {
            hud.extend(
                ui.sprites(&engine.world, &mut loader, &camera, *size)
                    .map_err(|e| format!("écrans du jeu : {e}"))?,
            );
        }
        if !hud.is_empty() {
            self.sprites
                .draw_over(gpu, &mut encoder, view, *size, &camera, &hud)
                .map_err(|e| e.to_string())?;
        }
        if let Some(timer) = self.timer.as_mut() {
            timer.end(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
        self.camera3d = drawn.camera;
        self.origin = drawn.origin;
        self.models_revision = drawn.revision;
        match drawn.boxes {
            Boxes::Same => {}
            Boxes::Moved(moved) => {
                for (place, transform) in moved {
                    if let Some((_, model)) = self.last_models.get_mut(place as usize) {
                        model.transform = transform;
                    }
                }
            }
            Boxes::All(boxes) => {
                let count = boxes.len();
                self.last_models.clear();
                self.last_models.extend(
                    boxes
                        .into_iter()
                        .filter_map(|b| Some((*engine.world.get::<EntityId>(b.entity)?, b))),
                );
                // Les places ne valent que pour une liste complète.
                if self.last_models.len() != count {
                    self.models_revision = None;
                }
            }
        }
        Ok(())
    }

    /// Rayon de la vue 3D sous `pos`.
    #[must_use]
    pub fn ray(&self, rect: Rect, pos: Pos2) -> (Vec3, Vec3) {
        let d = pos - rect.center();
        let ndc = Vec2::new(
            2.0 * d.x / rect.width().max(1.0),
            -2.0 * d.y / rect.height().max(1.0),
        );
        orbit::ray(&self.camera3d, ndc, aspect(rect))
    }

    /// Position écran d'un point de la scène 3D, `None` s'il est derrière la caméra.
    #[must_use]
    pub fn project(&self, rect: Rect, point: Vec3) -> Option<Pos2> {
        let p = orbit::project(&self.camera3d, point, aspect(rect))?;
        Some(rect.center() + EVec2::new(p.x * rect.width(), -p.y * rect.height()) * 0.5)
    }

    /// Cadre la vue 3D sur les objets que `wanted` choisit.
    ///
    /// Un objet sans modèle (point d'un circuit, repère) est montré par sa place `point`.
    pub fn frame_3d(&mut self, wanted: impl Fn(EntityId) -> bool, point: Option<glam::DVec3>) {
        let mut bounds: Option<(Vec3, Vec3)> = None;
        for corner in self
            .last_models
            .iter()
            .filter(|(id, _)| wanted(*id))
            .flat_map(|(_, b)| b.corners())
        {
            let (min, max) = bounds.unwrap_or((corner, corner));
            bounds = Some((min.min(corner), max.max(corner)));
        }
        if let (None, Some(point), Some(orbit)) = (bounds, point, &mut self.orbit) {
            let center = (point - self.origin).as_vec3();
            let around = Vec3::splat(POINT_FRAME);
            orbit.frame(center - around, center + around, self.origin);
            // D'assez haut pour passer au-dessus du relief voisin.
            orbit.pitch = orbit.pitch.max(POINT_PITCH);
        }
        if let (Some((min, max)), Some(orbit)) = (bounds, &mut self.orbit) {
            orbit.frame(min, max, self.origin);
        }
    }

    /// Point du monde sous `pos` (coordonnées écran egui) dans `rect`.
    #[must_use]
    pub fn screen_to_world(&self, rect: Rect, pos: Pos2) -> Vec2 {
        let scale = self.camera.view_height / rect.height().max(1.0);
        let d = pos - rect.center();
        self.camera.position + Vec2::new(d.x * scale, -d.y * scale)
    }

    /// Position écran de `world` dans `rect`.
    #[must_use]
    pub fn world_to_screen(&self, rect: Rect, world: Vec2) -> Pos2 {
        let scale = rect.height().max(1.0) / self.camera.view_height;
        let d = (world - self.camera.position) * scale;
        rect.center() + EVec2::new(d.x, -d.y)
    }

    /// Entité dessinée sous `world` (la plus en avant).
    #[must_use]
    pub fn pick(&self, world: Vec2) -> Option<se_command::EntityId> {
        self.last_sprites
            .iter()
            .rev()
            .find(|(_, s)| covers(s, world))
            .map(|(id, _)| *id)
    }

    /// Entité à déplacer depuis `world` : un objet sélectionné s'il est dessous, même cachée par un
    /// autre objet, sinon la plus en avant.
    #[must_use]
    pub fn pick_drag(&self, world: Vec2, selected: impl Fn(EntityId) -> bool) -> Option<EntityId> {
        self.last_sprites
            .iter()
            .rev()
            .find(|(id, s)| selected(*id) && covers(s, world))
            .map(|(id, _)| *id)
            .or_else(|| self.pick(world))
    }

    /// La scène 2D a quelque chose à cadrer.
    #[must_use]
    pub fn has_content_2d(&self) -> bool {
        !self.last_sprites.is_empty() || self.lit_bounds.is_some()
    }

    /// Cadre la caméra sur les sprites que `wanted` choisit, avec de l'air autour.
    pub fn frame_sprites(&mut self, wanted: impl Fn(EntityId) -> bool, aspect: f32) {
        let chosen = self.last_sprites.iter().filter(|(id, _)| wanted(*id));
        let sprites: Vec<_> = chosen.map(|(_, s)| *s).collect();
        if let Some((min, max)) = client::view::sprite_bounds(&sprites) {
            let extent = max - min;
            let height = (extent.y.max(extent.x / aspect) * 3.0).max(4.0);
            self.camera = Camera2d::new((min + max) * 0.5, height);
        }
    }

    /// Cadre la caméra sur toute la scène.
    pub fn frame_all(&mut self, aspect: f32) {
        let sprites = client::view::sprite_bounds(
            &self
                .last_sprites
                .iter()
                .map(|(_, s)| *s)
                .collect::<Vec<_>>(),
        );
        let all = match (sprites, self.lit_bounds) {
            (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.max(b.1))),
            (a, b) => a.or(b),
        };
        if let Some((min, max)) = all {
            let extent = (max - min).max(Vec2::splat(1.0));
            // Jamais plus près que la vue par défaut d'un jeu : un premier carré d'un mètre
            // remplissait l'écran.
            let height = (extent.y.max(extent.x / aspect) * 1.2).max(MIN_FRAME_HEIGHT);
            self.camera = Camera2d::new((min + max) * 0.5, height);
        }
    }
}

/// Ce qu'on montre autour d'un objet sans modèle en 3D, en mètres.
const POINT_FRAME: f32 = 20.0;

/// Hauteur minimale de l'œil au-dessus d'un tel objet, en radians.
const POINT_PITCH: f32 = 0.8;

/// Hauteur minimale de la vue « tout voir » en 2D, en mètres.
const MIN_FRAME_HEIGHT: f32 = 10.0;

fn aspect(rect: Rect) -> f32 {
    rect.width().max(1.0) / rect.height().max(1.0)
}

/// `world` est dans le rectangle du sprite.
fn covers(sprite: &Sprite, world: Vec2) -> bool {
    let local = rotate(world - sprite.position, -sprite.rotation);
    let half = sprite.size.abs() * 0.5;
    local.x.abs() <= half.x && local.y.abs() <= half.y
}

fn rotate(v: Vec2, angle: f32) -> Vec2 {
    let (s, c) = angle.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

impl Viewport {
    /// Couleur de fond (linéaire).
    pub(crate) fn clear_color(&self) -> [f64; 4] {
        self.sprites.clear_color
    }

    /// Couleur de fond.
    pub fn set_clear_color(&mut self, color: [f64; 4]) {
        self.sprites.clear_color = color;
    }
}
