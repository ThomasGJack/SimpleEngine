use std::collections::HashMap;
use std::path::PathBuf;

use glam::Vec2;
use se_render::{
    Camera2d, ImageData, OffscreenRenderer, RenderError, Sprite, TextureFilter, TextureId,
    WindowRenderer,
};

use crate::{DrawCmd, Rect, Ui, UiError};

/// Ce qui sait envoyer une image au GPU (fenêtre ou rendu hors écran).
pub trait TextureLoader {
    /// Charge une image et renvoie son identifiant de texture.
    ///
    /// # Errors
    /// [`RenderError`] si l'envoi au GPU échoue.
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError>;
}

impl TextureLoader for WindowRenderer {
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError> {
        WindowRenderer::load_texture(self, image)
    }
}

impl TextureLoader for OffscreenRenderer {
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError> {
        OffscreenRenderer::load_texture(self, image)
    }
}

#[derive(Clone, Copy)]
struct CachedText {
    texture: TextureId,
    size_px: Vec2,
    used: bool,
}

/// Transforme la liste de dessin d'un [`Ui`] en sprites, par-dessus la scène.
///
/// Le texte est rastérisé à la taille réelle en pixels (net à toute résolution) et mis en cache ;
/// les textes non affichés pendant une image sont oubliés du cache (leurs textures restent sur le GPU
/// jusqu'à la fermeture : acceptable pour des menus, à revoir avec un atlas plus tard).
pub struct UiRenderer {
    white: Option<TextureId>,
    texts: HashMap<(String, u32), CachedText>,
    images: HashMap<String, (TextureId, Vec2)>,
    asset_root: PathBuf,
}

impl UiRenderer {
    /// `asset_root` sert à résoudre les chemins relatifs des images.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            white: None,
            texts: HashMap::new(),
            images: HashMap::new(),
            asset_root: asset_root.into(),
        }
    }

    /// Nombre de textes en cache (tests).
    #[must_use]
    pub fn cached_texts(&self) -> usize {
        self.texts.len()
    }

    /// Sprites de l'UI pour une caméra et un écran donnés, à ajouter **après** ceux de la scène.
    ///
    /// # Errors
    /// [`UiError`] si une image ou un texte ne peut pas être chargé.
    pub fn sprites(
        &mut self,
        loader: &mut dyn TextureLoader,
        ui: &Ui,
        camera: &Camera2d,
        screen_size: (u32, u32),
    ) -> Result<Vec<Sprite>, UiError> {
        let screen = Vec2::new(screen_size.0.max(1) as f32, screen_size.1.max(1) as f32);
        let visible = camera.visible_size(screen.x / screen.y);
        let ui_size = ui.size();
        // Unités virtuelles → monde, et → pixels réels (pour la netteté du texte).
        let to_world = visible / ui_size;
        let px_per_unit = screen.y / ui_size.y;
        let top_left = camera.position + Vec2::new(-visible.x * 0.5, visible.y * 0.5);
        let world_center = |r: &Rect| {
            top_left
                + Vec2::new(
                    (r.x + r.w * 0.5) * to_world.x,
                    -(r.y + r.h * 0.5) * to_world.y,
                )
        };

        for cached in self.texts.values_mut() {
            cached.used = false;
        }
        let mut sprites = Vec::new();
        for cmd in ui.draw_list() {
            match cmd {
                DrawCmd::Rect { rect, color } => {
                    let white = self.white(loader)?;
                    let mut s = Sprite::new(
                        white,
                        world_center(&rect),
                        Vec2::new(rect.w, rect.h) * to_world,
                    );
                    s.color = color;
                    s.filter = Some(TextureFilter::Nearest);
                    sprites.push(s);
                }
                DrawCmd::Text {
                    rect,
                    text,
                    size,
                    color,
                } => {
                    if text.is_empty() {
                        continue;
                    }
                    let size_px = (size * px_per_unit).round().max(1.0) as u32;
                    let cached = self.text(loader, ui, &text, size_px)?;
                    // La texture a 1 pixel de marge : on la centre sur la zone du texte.
                    let size_world = cached.size_px / px_per_unit * to_world;
                    let mut s = Sprite::new(cached.texture, world_center(&rect), size_world);
                    s.color = color;
                    s.filter = Some(TextureFilter::Linear);
                    sprites.push(s);
                }
                DrawCmd::Image { rect, path, tint } => {
                    let (texture, _) = self.image(loader, &path)?;
                    let mut s = Sprite::new(
                        texture,
                        world_center(&rect),
                        Vec2::new(rect.w, rect.h) * to_world,
                    );
                    s.color = tint;
                    sprites.push(s);
                }
            }
        }
        self.texts.retain(|_, c| c.used);
        Ok(sprites)
    }

    fn white(&mut self, loader: &mut dyn TextureLoader) -> Result<TextureId, UiError> {
        if let Some(id) = self.white {
            return Ok(id);
        }
        let id = loader.load_texture(&ImageData::from_rgba(1, 1, vec![255; 4])?)?;
        self.white = Some(id);
        Ok(id)
    }

    fn text(
        &mut self,
        loader: &mut dyn TextureLoader,
        ui: &Ui,
        text: &str,
        size_px: u32,
    ) -> Result<CachedText, UiError> {
        let key = (text.to_owned(), size_px);
        if let Some(cached) = self.texts.get_mut(&key) {
            cached.used = true;
            return Ok(*cached);
        }
        let image = ui.font().rasterize(text, size_px as f32)?;
        let cached = CachedText {
            texture: loader.load_texture(&image)?,
            size_px: Vec2::new(image.width() as f32, image.height() as f32),
            used: true,
        };
        self.texts.insert(key, cached);
        Ok(cached)
    }

    fn image(
        &mut self,
        loader: &mut dyn TextureLoader,
        path: &str,
    ) -> Result<(TextureId, Vec2), UiError> {
        if let Some(found) = self.images.get(path) {
            return Ok(*found);
        }
        let image = ImageData::from_png_file(self.asset_root.join(path))?;
        let entry = (
            loader.load_texture(&image)?,
            Vec2::new(image.width() as f32, image.height() as f32),
        );
        self.images.insert(path.to_owned(), entry);
        Ok(entry)
    }
}
