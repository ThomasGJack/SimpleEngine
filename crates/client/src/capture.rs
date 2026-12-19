//! Captures d'écran hors écran de la scène (outil MCP `screenshot`).

use glam::Vec2;
use se_core::Engine;
use se_mcp::ScreenshotRequest;
use se_render::{Camera2d, ImageData, OffscreenRenderer, TextureFilter};

use crate::view::{SceneTextures, collect_sprites, sprite_bounds};

/// Rend la scène dans une image, avec son propre contexte GPU (indépendant de la fenêtre).
pub struct Capturer {
    renderer: Option<(u32, u32, OffscreenRenderer)>,
    textures: SceneTextures,
    asset_root: std::path::PathBuf,
    filter: TextureFilter,
}

impl Capturer {
    /// Capteur pour les images du dossier `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<std::path::PathBuf>, filter: TextureFilter) -> Self {
        let asset_root = asset_root.into();
        Self {
            renderer: None,
            textures: SceneTextures::new(asset_root.clone()),
            asset_root,
            filter,
        }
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
        let size = (request.width, request.height);
        if self
            .renderer
            .as_ref()
            .is_none_or(|(w, h, _)| (*w, *h) != size)
        {
            let mut renderer = OffscreenRenderer::new(size.0, size.1)
                .map_err(|e| format!("capture impossible : {e}"))?;
            renderer.sprites_mut().set_default_filter(self.filter);
            self.renderer = Some((size.0, size.1, renderer));
            // Nouveau contexte GPU : les textures doivent être rechargées.
            self.textures = SceneTextures::new(self.asset_root.clone());
        }
        let Some((_, _, renderer)) = self.renderer.as_mut() else {
            return Err("capture impossible : pas de rendu".to_owned());
        };
        let mut load = |path: &std::path::Path| {
            ImageData::from_png_file(path).and_then(|img| renderer.load_texture(&img))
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
        let aspect = size.0 as f32 / size.1 as f32;
        let camera = match (request.center, request.view_height) {
            (Some(c), Some(h)) => Camera2d::new(Vec2::from(c), h),
            _ => {
                let (min, max) =
                    sprite_bounds(&sprites).unwrap_or((Vec2::splat(-5.0), Vec2::splat(5.0)));
                let extent = (max - min).max(Vec2::splat(1.0));
                let center = request.center.map_or((min + max) * 0.5, Vec2::from);
                let height = request
                    .view_height
                    .unwrap_or_else(|| extent.y.max(extent.x / aspect) * 1.15);
                Camera2d::new(center, height)
            }
        };
        let image = renderer
            .render(&camera, &sprites)
            .map_err(|e| format!("capture impossible : {e}"))?;
        image.to_png().map_err(|e| e.to_string())
    }
}
