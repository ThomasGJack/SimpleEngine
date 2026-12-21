//! Viewport : la scène est rendue dans une texture GPU affichée par egui.

use client::view::{SceneTextures, collect_sprites, load_image};
use egui::{Pos2, Rect, Vec2 as EVec2};
use glam::Vec2;
use se_core::Engine;
use se_render::{Camera2d, GpuContext, Sprite, SpriteRenderer, TextureFilter};

/// Format de la texture du viewport.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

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
}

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
        }
    }

    /// Vue de la texture du viewport telle qu'egui la lit (à enregistrer dans le rendu egui
    /// d'une autre fenêtre). `None` avant le premier rendu.
    #[must_use]
    pub fn egui_view(&self) -> Option<&wgpu::TextureView> {
        self.egui_view.as_ref()
    }

    /// Temps GPU (ms) du rendu de la scène, si l'adaptateur sait horodater.
    #[must_use]
    pub fn gpu_frame_ms(&self) -> Option<f64> {
        self.timer.as_ref().and_then(se_render::GpuTimer::last_ms)
    }

    /// Rend la scène à `size` pixels et met à jour la texture egui.
    pub fn render(
        &mut self,
        gpu: &GpuContext,
        egui_renderer: &mut egui_wgpu::Renderer,
        engine: &mut Engine,
        size: (u32, u32),
    ) -> Result<(), String> {
        let size = (size.0.clamp(1, 8192), size.1.clamp(1, 8192));
        if self.target.as_ref().is_none_or(|(_, _, s)| *s != size) {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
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
                    | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[wgpu::TextureFormat::Rgba8Unorm],
            });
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
        // Rechargement à chaud des images modifiées (spritesheets du pixel art, PNG externes).
        if self
            .last_reload_check
            .is_none_or(|t| t.elapsed() >= std::time::Duration::from_millis(500))
        {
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
        let sprites = collect_sprites(
            &mut engine.world,
            &engine.registry,
            alpha,
            &mut self.textures,
            &mut load,
        )
        .map_err(|e| format!("{e:#}"))?;
        // Associe chaque sprite à son entité (même ordre que `collect_sprites`).
        let ids = sprite_ids(engine);
        self.last_sprites = ids.into_iter().zip(sprites.iter().copied()).collect();
        let Some((_, view, size)) = &self.target else {
            return Ok(());
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("editor.viewport_encoder"),
            });
        if let Some(timer) = self.timer.as_mut() {
            timer.poll(gpu, false);
            timer.begin(&mut encoder);
        }
        self.sprites
            .draw(gpu, &mut encoder, view, *size, &self.camera, &sprites)
            .map_err(|e| e.to_string())?;
        if let Some(timer) = self.timer.as_mut() {
            timer.end(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        if let Some(timer) = self.timer.as_mut() {
            timer.after_submit();
        }
        Ok(())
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
        self.last_sprites.iter().rev().find_map(|(id, s)| {
            let local = rotate(world - s.position, -s.rotation);
            let half = s.size.abs() * 0.5;
            (local.x.abs() <= half.x && local.y.abs() <= half.y).then_some(*id)
        })
    }

    /// Cadre la caméra sur toute la scène.
    pub fn frame_all(&mut self, aspect: f32) {
        if let Some((min, max)) = client::view::sprite_bounds(
            &self
                .last_sprites
                .iter()
                .map(|(_, s)| *s)
                .collect::<Vec<_>>(),
        ) {
            let extent = (max - min).max(Vec2::splat(1.0));
            self.camera = Camera2d::new((min + max) * 0.5, extent.y.max(extent.x / aspect) * 1.2);
        }
    }
}

fn rotate(v: Vec2, angle: f32) -> Vec2 {
    let (s, c) = angle.sin_cos();
    Vec2::new(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn sprite_ids(engine: &mut Engine) -> Vec<se_command::EntityId> {
    let entities = se_core::scene_entities(&mut engine.world, &engine.registry);
    entities
        .into_iter()
        .filter(|e| engine.world.get::<se_ecs::Sprite>(*e).is_some())
        .map(|e| {
            engine
                .world
                .get::<se_command::EntityId>(e)
                .copied()
                .unwrap_or(se_command::EntityId(0))
        })
        .collect()
}

impl Viewport {
    /// Couleur de fond (linéaire).
    pub fn set_clear_color(&mut self, color: [f64; 4]) {
        self.sprites.clear_color = color;
    }
}
