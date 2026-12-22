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

    /// Remplace l'image d'une texture qui ne sert plus.
    ///
    /// # Errors
    /// [`RenderError`] si l'envoi au GPU échoue.
    fn replace_texture(&mut self, id: TextureId, image: &ImageData) -> Result<(), RenderError>;
}

impl TextureLoader for WindowRenderer {
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError> {
        WindowRenderer::load_texture(self, image)
    }

    fn replace_texture(&mut self, id: TextureId, image: &ImageData) -> Result<(), RenderError> {
        WindowRenderer::replace_texture(self, id, image)
    }
}

impl TextureLoader for OffscreenRenderer {
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError> {
        OffscreenRenderer::load_texture(self, image)
    }

    fn replace_texture(&mut self, id: TextureId, image: &ImageData) -> Result<(), RenderError> {
        OffscreenRenderer::replace_texture(self, id, image)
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
/// les textes non affichés pendant une image sont oubliés, et leurs textures servent aux textes
/// suivants : un nombre qui change sans cesse n'occupe pas plus de mémoire vidéo.
pub struct UiRenderer {
    white: Option<TextureId>,
    disc: Option<TextureId>,
    texts: HashMap<(String, u32), CachedText>,
    /// Textures de textes oubliés, à réemployer.
    spare: Vec<TextureId>,
    images: HashMap<String, (TextureId, Vec2)>,
    asset_root: PathBuf,
}

impl UiRenderer {
    /// `asset_root` sert à résoudre les chemins relatifs des images.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            white: None,
            disc: None,
            texts: HashMap::new(),
            spare: Vec::new(),
            images: HashMap::new(),
            asset_root: asset_root.into(),
        }
    }

    /// Oublie toutes les textures : le moteur de sprites qui les portait n'existe plus (GPU
    /// perdu, phase 120). Elles sont recréées au prochain dessin.
    pub fn forget_textures(&mut self) {
        self.white = None;
        self.disc = None;
        self.texts.clear();
        self.spare.clear();
        self.images.clear();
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
        self.sprites_layers(loader, &[ui], camera, screen_size)
    }

    /// Comme [`UiRenderer::sprites`] pour plusieurs couches empilées (écran + superpositions),
    /// dessinées dans l'ordre du tableau.
    ///
    /// # Errors
    /// [`UiError`] si une image ou un texte ne peut pas être chargé.
    pub fn sprites_layers(
        &mut self,
        loader: &mut dyn TextureLoader,
        layers: &[&Ui],
        camera: &Camera2d,
        screen_size: (u32, u32),
    ) -> Result<Vec<Sprite>, UiError> {
        for cached in self.texts.values_mut() {
            cached.used = false;
        }
        let mut sprites = Vec::new();
        for ui in layers {
            self.layer_sprites(loader, ui, camera, screen_size, &mut sprites)?;
        }
        let spare = &mut self.spare;
        self.texts.retain(|_, c| {
            if !c.used {
                spare.push(c.texture);
            }
            c.used
        });
        Ok(sprites)
    }

    fn layer_sprites(
        &mut self,
        loader: &mut dyn TextureLoader,
        ui: &Ui,
        camera: &Camera2d,
        screen_size: (u32, u32),
        sprites: &mut Vec<Sprite>,
    ) -> Result<(), UiError> {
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
                DrawCmd::RoundRect {
                    rect,
                    color,
                    radius,
                } => {
                    let white = self.white(loader)?;
                    let disc = self.disc(loader)?;
                    for (r, uv, round) in round_rect_parts(&rect, radius) {
                        let mut s = Sprite::new(
                            if round { disc } else { white },
                            world_center(&r),
                            Vec2::new(r.w, r.h) * to_world,
                        );
                        s.color = color;
                        s.uv = uv;
                        s.filter = Some(if round {
                            TextureFilter::Linear
                        } else {
                            TextureFilter::Nearest
                        });
                        sprites.push(s);
                    }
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
        Ok(())
    }

    fn white(&mut self, loader: &mut dyn TextureLoader) -> Result<TextureId, UiError> {
        if let Some(id) = self.white {
            return Ok(id);
        }
        let id = loader.load_texture(&ImageData::from_rgba(1, 1, vec![255; 4])?)?;
        self.white = Some(id);
        Ok(id)
    }

    fn disc(&mut self, loader: &mut dyn TextureLoader) -> Result<TextureId, UiError> {
        if let Some(id) = self.disc {
            return Ok(id);
        }
        let id = loader.load_texture(&disc_image()?)?;
        self.disc = Some(id);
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
        let texture = match self.spare.pop() {
            Some(id) => {
                loader.replace_texture(id, &image)?;
                id
            }
            None => loader.load_texture(&image)?,
        };
        let cached = CachedText {
            texture,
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
        let image = ImageData::from_png_file(se_core::asset_path(&self.asset_root, path))?;
        let entry = (
            loader.load_texture(&image)?,
            Vec2::new(image.width() as f32, image.height() as f32),
        );
        self.images.insert(path.to_owned(), entry);
        Ok(entry)
    }
}

/// Taille (pixels) de la texture de disque utilisée pour les coins arrondis.
const DISC_SIZE: u32 = 128;

/// Disque blanc anticrénelé (l'alpha porte la couverture), dont on découpe les quarts.
fn disc_image() -> Result<ImageData, UiError> {
    let n = DISC_SIZE;
    let c = n as f32 * 0.5;
    let mut rgba = Vec::with_capacity((n * n * 4) as usize);
    for y in 0..n {
        for x in 0..n {
            let dx = x as f32 + 0.5 - c;
            let dy = y as f32 + 0.5 - c;
            let d = (dx * dx + dy * dy).sqrt();
            let a = (c - d + 0.5).clamp(0.0, 1.0);
            rgba.extend_from_slice(&[255, 255, 255, (a * 255.0).round() as u8]);
        }
    }
    Ok(ImageData::from_rgba(n, n, rgba)?)
}

/// Découpe un rectangle arrondi en morceaux : (zone, uv, coin arrondi ?).
/// Les coins utilisent un quart du disque ; le reste, des rectangles pleins sans chevauchement.
pub(crate) fn round_rect_parts(rect: &Rect, radius: f32) -> Vec<(Rect, [f32; 4], bool)> {
    let r = radius.min(rect.w * 0.5).min(rect.h * 0.5).max(0.0);
    if r < 0.5 {
        return vec![(*rect, se_render::Sprite::FULL_UV, false)];
    }
    let full = se_render::Sprite::FULL_UV;
    let mut parts = Vec::with_capacity(7);
    let (x, y, w, h) = (rect.x, rect.y, rect.w, rect.h);
    // Colonne centrale (pleine hauteur).
    if w - 2.0 * r > 0.01 {
        parts.push((
            Rect {
                x: x + r,
                y,
                w: w - 2.0 * r,
                h,
            },
            full,
            false,
        ));
    }
    // Bandes gauche et droite entre les coins.
    if h - 2.0 * r > 0.01 {
        parts.push((
            Rect {
                x,
                y: y + r,
                w: r,
                h: h - 2.0 * r,
            },
            full,
            false,
        ));
        parts.push((
            Rect {
                x: x + w - r,
                y: y + r,
                w: r,
                h: h - 2.0 * r,
            },
            full,
            false,
        ));
    }
    // Quatre coins.
    parts.push((Rect { x, y, w: r, h: r }, [0.0, 0.0, 0.5, 0.5], true));
    parts.push((
        Rect {
            x: x + w - r,
            y,
            w: r,
            h: r,
        },
        [0.5, 0.0, 1.0, 0.5],
        true,
    ));
    parts.push((
        Rect {
            x,
            y: y + h - r,
            w: r,
            h: r,
        },
        [0.0, 0.5, 0.5, 1.0],
        true,
    ));
    parts.push((
        Rect {
            x: x + w - r,
            y: y + h - r,
            w: r,
            h: r,
        },
        [0.5, 0.5, 1.0, 1.0],
        true,
    ));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_rect_parts_cover_area_once() {
        let rect = Rect {
            x: 10.0,
            y: 20.0,
            w: 100.0,
            h: 40.0,
        };
        let parts = round_rect_parts(&rect, 8.0);
        let area: f32 = parts.iter().map(|(r, _, _)| r.w * r.h).sum();
        assert!((area - 4000.0).abs() < 0.01, "{area}");
        assert_eq!(parts.iter().filter(|p| p.2).count(), 4);
        // Rayon plus grand que la moitié de la hauteur : pastille.
        let pill = round_rect_parts(&rect, 99.0);
        assert!(pill.iter().all(|(r, _, _)| r.h <= 40.0));
        assert_eq!(round_rect_parts(&rect, 0.0).len(), 1);
    }
}
