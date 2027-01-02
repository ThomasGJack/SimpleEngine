//! Captures d'écran hors écran de la scène (outil MCP `screenshot`).

use glam::{Vec2, Vec3};
use se_assets::SyncReport;
use se_core::Engine;
use se_render::ScreenshotRequest;
use se_render::{Camera2d, OffscreenRenderer, TextureFilter};

use crate::view::{SceneTextures, collect_sprites, load_image, sprite_bounds};
use crate::view2d::{self, Scene2d};
use crate::view3d::{self, SceneModels};
use se_render2d::Renderer2d;

/// Écran de chargement à montrer à la place de la scène : aperçu demandé, ou chargement en cours.
fn loading_shown(world: &mut se_ecs::world::World) -> Option<se_loading::LoadingPreview> {
    if let Some(asked) = world.remove_resource::<se_loading::LoadingPreview>() {
        return Some(asked);
    }
    let loading = world.get_resource::<se_loading::Loading>()?;
    let look = world.get_resource::<se_loading::LoadingLook>()?;
    loading.active().then(|| se_loading::LoadingPreview {
        seconds: loading.elapsed(),
        press: loading.is_complete(),
        loading: loading.clone(),
        look: look.clone(),
    })
}

/// Rend la scène dans une image, avec son propre contexte GPU (indépendant de la fenêtre).
pub struct Capturer {
    // En boîte : le moteur 3D pèse lourd sur la pile de ce qui contient le `Capturer`.
    renderer: Option<(u32, u32, Box<OffscreenRenderer>)>,
    textures: SceneTextures,
    /// Calcul de lumière en cours.
    baker: crate::light_bake::LightBaker,
    models: SceneModels,
    /// Phase 25 : rendu 2D éclairé (créé à la première scène 2D avancée).
    lit2d: Option<Box<(Renderer2d, Scene2d)>>,
    asset_root: std::path::PathBuf,
    filter: TextureFilter,
    /// Dernière synchronisation du streaming (réappliquée si le contexte GPU change).
    last_sync: Option<SyncReport>,
    /// Phase 43 : textes `UiLabel` dessinés sur la capture (l'IA voit le HUD).
    hud: crate::hud::Hud,
    /// Rendu de l'UI en jeu (écrans `.seui` ouverts), par-dessus la scène.
    ui: se_ui::UiRenderer,
    /// Écran de chargement, gardé d'une capture à l'autre.
    loading: crate::loading_preview::LoadingPainter,
    /// Noms au-dessus des joueurs d'une partie en ligne.
    names: Option<crate::name_tags::NameTags>,
}

impl Capturer {
    /// Capteur pour les images du dossier `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<std::path::PathBuf>, filter: TextureFilter) -> Self {
        let asset_root = asset_root.into();
        se_core::register_asset_root(&asset_root);
        Self {
            renderer: None,
            textures: SceneTextures::new(asset_root.clone()),
            models: SceneModels::new(asset_root.clone()),
            baker: crate::light_bake::LightBaker::default(),
            lit2d: None,
            hud: crate::hud::Hud::new(asset_root.clone()),
            ui: se_ui::UiRenderer::new(asset_root.clone()),
            loading: crate::loading_preview::LoadingPainter::default(),
            names: None,
            asset_root,
            filter,
            last_sync: None,
        }
    }

    /// Phase 84 : modèles sans entité à dessiner sur la prochaine capture (mains des joueurs
    /// VR).
    pub fn set_overlay(&mut self, overlay: Vec<view3d::OverlayModel>) {
        self.models.overlay = overlay;
    }

    /// Noms des joueurs à dessiner sous l'interface des prochaines captures.
    pub fn set_names(&mut self, names: crate::name_tags::NameTags) {
        self.names = Some(names);
    }

    /// Périphérique de rendu, une fois la première capture faite.
    #[must_use]
    pub fn gpu(&self) -> Option<&se_render::GpuContext> {
        self.renderer.as_ref().map(|(_, _, r)| r.gpu())
    }

    /// Temps GPU (ms) de la dernière capture, si l'adaptateur sait horodater (phase 63).
    #[must_use]
    pub fn gpu_frame_ms(&self) -> Option<f64> {
        self.renderer
            .as_ref()
            .and_then(|(_, _, r)| r.gpu_frame_ms())
    }

    /// Prend en compte une synchronisation du streaming d'assets (textures rechargées).
    ///
    /// # Errors
    /// Texte lisible si une texture ne peut pas être rechargée.
    pub fn apply_sync(&mut self, report: &SyncReport) -> Result<usize, String> {
        self.last_sync = Some(report.clone());
        let Some((_, _, renderer)) = self.renderer.as_mut() else {
            return Ok(0);
        };
        let mut reload = |id, path: &std::path::Path| {
            load_image(path).and_then(|img| renderer.replace_texture(id, &img))
        };
        self.textures
            .apply_sync(report, &mut reload)
            .map_err(|e| format!("{e:#}"))
    }

    /// Capture PNG de la scène.
    ///
    /// # Errors
    /// Texte lisible : pas de GPU, image de sprite introuvable…
    pub fn capture(
        &mut self,
        engine: &mut Engine,
        request: &ScreenshotRequest,
    ) -> Result<Vec<u8>, String> {
        // Phase 120 : perte du GPU provoquée pour un essai, ou réelle depuis la dernière
        // capture. Le rendu est recréé et la capture refaite une fois.
        if engine
            .world
            .remove_resource::<se_ecs::GpuLossRequest>()
            .is_some()
            && let Some((_, _, r)) = &self.renderer
        {
            r.gpu().health.force_loss(&r.gpu().device);
        }
        let started = std::time::Instant::now();
        let mut image = None;
        if self.lost().is_none() {
            image = Some(self.capture_once(engine, request, None));
        }
        let Some(reason) = self.lost() else {
            return image.unwrap_or_else(|| Err("capture impossible : pas de rendu".to_owned()));
        };
        let mut steps = crate::gpu_recovery::Steps::since(started);
        // Le pilote reste chargé jusqu'à la réouverture, comme dans une fenêtre.
        let mut driver = self
            .renderer
            .take()
            .map(|(_, _, r)| r.gpu().instance.clone());
        crate::gpu_recovery::forget_in_world(&mut engine.world);
        steps.done("ancien rendu fermé");
        let mut image = self.capture_once(engine, request, Some(&mut steps));
        if driver.take().is_some() && self.renderer.is_none() {
            // Pilote mis à jour : le relire du disque.
            image = self.capture_once(engine, request, Some(&mut steps));
        }
        let image = image?;
        steps.done("image");
        crate::gpu_recovery::record(&mut engine.world, started, reason, steps);
        Ok(image)
    }

    /// Écran de chargement demandé en aperçu, ou qui cache le jeu.
    fn capture_loading(
        &mut self,
        world: &se_ecs::world::World,
        preview: &se_loading::LoadingPreview,
    ) -> Result<Vec<u8>, String> {
        let Some((width, height, renderer)) = self.renderer.as_mut() else {
            return Err("capture impossible : pas de rendu".to_owned());
        };
        let reading = crate::loading_preview::Reading::of(world)?;
        let size = (*width, *height);
        self.loading
            .paint(renderer, size, &self.asset_root, preview, &reading)?
            .to_png()
            .map_err(|e| e.to_string())
    }

    fn lost(&self) -> Option<String> {
        self.renderer
            .as_ref()
            .and_then(|(_, _, r)| r.gpu().health.lost())
    }

    /// Rendu prêt à la taille `size`.
    fn open(&mut self, size: (u32, u32)) -> Result<(), String> {
        if self
            .renderer
            .as_ref()
            .is_none_or(|(w, h, _)| (*w, *h) != size)
        {
            let mut renderer = OffscreenRenderer::new(size.0, size.1)
                .map_err(|e| format!("capture impossible : {e}"))?;
            renderer.sprites_mut().set_default_filter(self.filter);
            self.renderer = Some((size.0, size.1, Box::new(renderer)));
            // Nouveau contexte GPU : les textures doivent être rechargées.
            self.textures = SceneTextures::new(self.asset_root.clone());
            self.models.gpu_lost();
            self.hud.gpu_lost();
            self.lit2d = None;
            self.ui = se_ui::UiRenderer::new(self.asset_root.clone());
            self.loading = crate::loading_preview::LoadingPainter::default();
            if let Some(report) = &self.last_sync {
                // Aucune texture chargée : seule la résolution vers le cache change.
                let mut none = |_, _: &std::path::Path| Ok::<(), std::io::Error>(());
                let _ = self.textures.apply_sync(report, &mut none);
            }
        }
        Ok(())
    }

    /// Phase 186 : répond aux demandes du luxmètre ([`se_ecs::LightMeter`]). Sans demande, ne
    /// coûte rien. Une raison lisible va dans le relevé si la mesure est impossible.
    pub fn measure_light(&mut self, engine: &mut Engine) {
        if !se_ecs::LightMeter::waiting(&engine.world) {
            return;
        }
        let size = self.renderer.as_ref().map_or((64, 36), |r| (r.0, r.1));
        let done = self.open(size).and_then(|()| {
            let Some((_, _, renderer)) = self.renderer.as_mut() else {
                return Err("pas de rendu".to_owned());
            };
            if !view3d::has_3d(&mut engine.world) {
                return Err("la scène n'a pas d'objet 3D".to_owned());
            }
            crate::light_meter::answer(renderer, engine, &mut self.models)
        });
        if let (Err(e), Some(mut meter)) =
            (done, engine.world.get_resource_mut::<se_ecs::LightMeter>())
        {
            meter.give_up(&format!("mesure de lumière impossible : {e}"));
        }
    }

    /// Avance le calcul de la lumière du décor fixe demandé dans [`se_ecs::LightBake`]. Sans
    /// demande, ne coûte rien. Une raison lisible va dans la réponse s'il est impossible.
    pub fn bake_light(&mut self, engine: &mut Engine) {
        if !se_ecs::LightBake::waiting(&engine.world) {
            return;
        }
        let size = self.renderer.as_ref().map_or((64, 36), |r| (r.0, r.1));
        let ready = self.open(size).and_then(|()| {
            (view3d::has_3d(&mut engine.world))
                .then_some(())
                .ok_or_else(|| "la scène n'a pas d'objet 3D".to_owned())
        });
        match (ready, self.renderer.as_mut()) {
            (Ok(()), Some((_, _, renderer))) => {
                self.baker.answer(renderer, engine, &mut self.models);
            }
            (done, _) => {
                let reason = done.err().unwrap_or_else(|| "pas de rendu".to_owned());
                let mut bake =
                    (engine.world).get_resource_or_insert_with(se_ecs::LightBake::default);
                bake.order = None;
                bake.answer = Some(Err(format!("calcul de la lumière impossible : {reason}")));
            }
        }
    }

    /// `steps` : étapes à chronométrer quand la capture suit une perte du GPU.
    fn capture_once(
        &mut self,
        engine: &mut Engine,
        request: &ScreenshotRequest,
        steps: Option<&mut crate::gpu_recovery::Steps>,
    ) -> Result<Vec<u8>, String> {
        let size = (request.width, request.height);
        self.open(size)?;
        if let Some(preview) = loading_shown(&mut engine.world) {
            return self.capture_loading(&engine.world, &preview);
        }
        let Some((_, _, renderer)) = self.renderer.as_mut() else {
            return Err("capture impossible : pas de rendu".to_owned());
        };
        if !engine.world.contains_resource::<se_ecs::GpuCapabilities>() {
            engine
                .world
                .insert_resource(gpu_capabilities(renderer.gpu()));
        }
        let is_3d = view3d::has_3d(&mut engine.world);
        if is_3d && se_ecs::LightBake::waiting(&engine.world) {
            (self.baker).answer(renderer, engine, &mut self.models);
        }
        if is_3d && se_ecs::LightMeter::waiting(&engine.world) {
            crate::light_meter::answer(renderer, engine, &mut self.models)
                .map_err(|e| format!("mesure de lumière impossible : {e}"))?;
        }
        if let Some(steps) = steps {
            steps.done("carte graphique rouverte");
            if is_3d {
                renderer
                    .renderer_3d()
                    .map_err(|e| format!("capture impossible : {e}"))?;
                steps.done("shaders 3D");
            }
        }
        // Phase 131 : vues des joueurs, sauf si l'appel impose son point de vue.
        let free_view = request.center.is_some() || request.view_height.is_some();
        let views = if is_3d || free_view {
            Vec::new()
        } else {
            let alpha = engine.alpha();
            crate::split_view::views_2d(&mut engine.world, alpha)
        };
        let advanced = !is_3d && view2d::has_advanced_2d(&mut engine.world);
        // Interface posée par-dessus la 3D, la 2D éclairée et les vues des joueurs.
        let screen = Camera2d::new(Vec2::ZERO, se_ui::DEFAULT_VIRTUAL_HEIGHT);
        let traced = engine.world.contains_resource::<se_ecs::PathTraceRequest>();
        if is_3d && request.eye.is_none() && !traced {
            // Phase 171 : écrans du jeu, comme dans la fenêtre. Un point de vue libre (`eye`)
            // montre la scène nue.
            for line in crate::race_view::headless_ui(
                &mut engine.world,
                &engine.registry,
                &self.asset_root,
                crate::game_ui::ui_size(size),
            ) {
                eprintln!("[capture] {line}");
            }
        }
        if (is_3d && request.eye.is_none() && !traced) || advanced || !views.is_empty() {
            let mut sprites = match &mut self.names {
                Some(names) => names
                    .sprites(&mut **renderer, &screen, size)
                    .map_err(|e| format!("noms des joueurs : {e:#}"))?,
                None => Vec::new(),
            };
            sprites.extend(interface_sprites(
                &self.asset_root,
                &mut self.hud,
                &mut self.ui,
                engine,
                renderer,
                &screen,
                size,
            )?);
            if !sprites.is_empty() {
                renderer.set_overlay(screen, sprites);
            }
        }
        if is_3d {
            // Scène 3D : vue de sa caméra, ou de `eye` / `look_at` (`center` / `view_height`
            // ne servent qu'en 2D).
            let view = (request.eye.map(Vec3::from), request.look_at.map(Vec3::from));
            // Phase 24 : capture path tracée si l'outil l'a demandé.
            let image = match engine.world.remove_resource::<se_ecs::PathTraceRequest>() {
                Some(pt) if pt.compare => {
                    let report = view3d::compare_offscreen(
                        renderer,
                        size,
                        engine,
                        &mut self.models,
                        view,
                        se_render::PathTraceSettings {
                            samples: pt.samples,
                            bounces: pt.bounces,
                        },
                    )
                    .map_err(|e| format!("comparaison impossible : {e:#}"))?;
                    engine
                        .world
                        .insert_resource(reference_comparison(&report).map_err(|e| e.to_string())?);
                    Ok(report.realtime)
                }
                Some(pt) => view3d::render_offscreen_path_traced(
                    renderer,
                    size,
                    engine,
                    &mut self.models,
                    view,
                    se_render::PathTraceSettings {
                        samples: pt.samples,
                        bounces: pt.bounces,
                    },
                ),
                None => view3d::render_offscreen(renderer, size, engine, &mut self.models, view),
            }
            .map_err(|e| format!("capture impossible : {e:#}"))?;
            return image.to_png().map_err(|e| e.to_string());
        }
        if advanced {
            let lit2d = self.lit2d.get_or_insert_with(|| {
                let mut r2d = Renderer2d::new(renderer.gpu(), renderer.format());
                r2d.set_default_filter(self.filter);
                Box::new((r2d, Scene2d::new(self.asset_root.clone())))
            });
            let (r2d, scene) = &mut **lit2d;
            r2d.color_matrix = crate::accessibility::color_matrix(&engine.world);
            let alpha = engine.alpha();
            let time = view2d::scene_time(engine);
            let image = view2d::render_offscreen(
                renderer,
                r2d,
                scene,
                &mut engine.world,
                &engine.registry,
                alpha,
                time,
                (request.center.map(Vec2::from), request.view_height),
                &views,
            )
            .map_err(|e| format!("capture impossible : {e:#}"))?;
            return image.to_png().map_err(|e| e.to_string());
        }
        let reloaded = self
            .textures
            .reload_changed(&mut |id, path: &std::path::Path| {
                let img = load_image(path)?;
                renderer.replace_texture(id, &img)?;
                Ok::<_, se_render::RenderError>((img.width(), img.height()))
            });
        for (_, result) in reloaded {
            if let Err(e) = result {
                eprintln!("[capture] {e}");
            }
        }
        let mut load = |path: &std::path::Path| {
            let img = load_image(path)?;
            let size = (img.width(), img.height());
            renderer.load_texture(&img).map(|id| (id, size))
        };
        let alpha = engine.alpha();
        let mut sprites = collect_sprites(&mut engine.world, alpha, &mut self.textures, &mut load)
            .map_err(|e| format!("{e:#}"))?;
        if !views.is_empty() {
            let rects: Vec<_> = views.iter().map(|(v, _)| v.rect).collect();
            let image = renderer
                .render_split(&rects, &mut |target| {
                    crate::split_view::draw_sprites(&views[target.index].1, &sprites, target)
                })
                .map_err(|e| format!("capture impossible : {e}"))?;
            return image.to_png().map_err(|e| e.to_string());
        }
        let scene_sprites = sprites.len();
        let aspect = size.0 as f32 / size.1 as f32;
        let script_view = se_script_api::camera::view_2d(&mut engine.world, alpha);
        let camera = match (request.center, request.view_height) {
            (None, None) if let Some((center, height)) = script_view => {
                Camera2d::new(center, height)
            }
            // Comme en jeu.
            (None, None) => {
                crate::view2d::default_view(sprite_bounds(&sprites[..scene_sprites]), aspect)
            }
            (Some(c), Some(h)) => Camera2d::new(Vec2::from(c), h),
            _ => {
                let (min, max) = sprite_bounds(&sprites[..scene_sprites])
                    .unwrap_or((Vec2::splat(-5.0), Vec2::splat(5.0)));
                let extent = (max - min).max(Vec2::splat(1.0));
                let center = request.center.map_or((min + max) * 0.5, Vec2::from);
                let height = request
                    .view_height
                    .unwrap_or_else(|| extent.y.max(extent.x / aspect) * 1.15);
                Camera2d::new(center, height)
            }
        };
        if let Some(names) = &mut self.names {
            sprites.extend(
                names
                    .sprites(&mut **renderer, &camera, size)
                    .map_err(|e| format!("noms des joueurs : {e:#}"))?,
            );
        }
        sprites.extend(interface_sprites(
            &self.asset_root,
            &mut self.hud,
            &mut self.ui,
            engine,
            renderer,
            &camera,
            size,
        )?);
        let image = renderer
            .render(&camera, &sprites)
            .map_err(|e| format!("capture impossible : {e}"))?;
        image.to_png().map_err(|e| e.to_string())
    }
}

/// Phase 149 : résultat d'une comparaison, sous la forme lue par l'outil MCP.
fn reference_comparison(
    report: &se_render::ReferenceReport,
) -> Result<se_ecs::ReferenceComparison, se_render::RenderError> {
    let c = &report.comparison;
    let stats = report.reference.stats;
    Ok(se_ecs::ReferenceComparison {
        reference_png: report.reference.image.to_png()?,
        heatmap_png: c.heatmap.to_png()?,
        difference: c.mean,
        difference_p95: c.p95,
        visible_share: c.visible,
        luminance_ratio: c.luminance_ratio,
        exposure_ev: report.reference.exposure_ev,
        regions: c
            .regions
            .iter()
            .map(|r| se_ecs::ReferenceRegion {
                rect: [r.x, r.y, r.width, r.height],
                difference: r.difference,
                direction: r.direction().to_owned(),
                reference_luminance: r.reference_luminance,
                realtime_luminance: r.test_luminance,
            })
            .collect(),
        samples: report.reference.samples,
        instances: stats.instances,
        emitters: stats.emitters,
        lights: stats.lights,
        skipped: stats.skipped,
        simplified: stats.simplified,
    })
}

/// Textes `UiLabel` et écrans `.seui` ouverts, vus par `camera` : l'IA voit ce que voit le
/// joueur.
fn interface_sprites(
    assets: &std::path::Path,
    hud: &mut crate::hud::Hud,
    ui: &mut se_ui::UiRenderer,
    engine: &mut Engine,
    renderer: &mut OffscreenRenderer,
    camera: &Camera2d,
    size: (u32, u32),
) -> Result<Vec<se_render::Sprite>, String> {
    crate::game_ui::sync_settings(&mut engine.world);
    crate::world_map::update(&mut engine.world, assets, true);
    let labels = crate::hud::visible_labels(engine);
    crate::hud::listen(&mut engine.world, 0.0);
    hud.sync(&engine.world);
    renderer.sprites_mut().color_matrix = crate::accessibility::color_matrix(&engine.world);
    let mut sprites = hud
        .sprites(&labels, renderer, camera, size)
        .map_err(|e| format!("HUD : {e:#}"))?;
    if let Some(flow) = engine.world.get_non_send::<se_ui::UiFlow>() {
        let layers = flow.visible();
        if !layers.is_empty() {
            sprites.extend(
                ui.sprites_layers(renderer, &layers, camera, size)
                    .map_err(|e| format!("capture de l'UI impossible : {e}"))?,
            );
        }
    }
    Ok(sprites)
}

/// Phase 24 : capacités du GPU (ray tracing) pour l'outil MCP `get_render_capabilities`.
#[must_use]
pub fn gpu_capabilities(gpu: &se_render::GpuContext) -> se_ecs::GpuCapabilities {
    let rt = gpu.ray_tracing();
    se_ecs::GpuCapabilities {
        adapter: gpu.adapter_summary(),
        ray_query: rt.ray_query,
        path_tracing: rt.ray_query,
        reason: rt.reason,
    }
}
