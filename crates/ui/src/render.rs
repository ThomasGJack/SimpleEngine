use std::collections::HashMap;
use std::path::PathBuf;

use glam::Vec2;
use se_render::{
    Camera2d, ImageData, OffscreenRenderer, RenderError, Sprite, SpriteArc, TextureFilter,
    TextureId, WindowRenderer,
};

use crate::draw::Color;
use crate::font::Ink;
use crate::shape::TextRequest;
use crate::transition::Effect;
use crate::{DrawCmd, Fit, Picture, Rect, RichText, Ui, UiError};

/// Ce qui sait envoyer une image au GPU (fenêtre ou rendu hors écran).
pub trait TextureLoader {
    /// Charge une image et renvoie son identifiant de texture.
    ///
    /// # Errors
    /// [`RenderError`] si l'envoi au GPU échoue.
    fn load_texture(&mut self, image: &ImageData) -> Result<TextureId, RenderError>;

    /// Remplace l'image d'une texture déjà chargée (textes et cartes qui changent : la mémoire
    /// vidéo ne grossit pas).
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

/// Texte, pixels par unité (bits) et couleur de base.
type TextKey = (TextRequest, u32, Ink);

#[derive(Clone, Copy)]
struct CachedText {
    texture: TextureId,
    /// Coin de l'image par rapport au coin du texte (pixels).
    origin: Vec2,
    size_px: Vec2,
    used: bool,
}

impl CachedText {
    /// Sprite de ce texte, dont le coin haut gauche est celui de `rect`.
    fn sprite(
        &self,
        rect: &Rect,
        px_per_unit: f32,
        color: Color,
        world_center: &dyn Fn(&Rect) -> Vec2,
        to_world: Vec2,
    ) -> Sprite {
        let (origin, size) = (self.origin / px_per_unit, self.size_px / px_per_unit);
        let zone = Rect {
            x: rect.x + origin.x,
            y: rect.y + origin.y,
            w: size.x,
            h: size.y,
        };
        let mut s = Sprite::new(self.texture, world_center(&zone), size * to_world);
        s.color = color;
        s.filter = Some(TextureFilter::Linear);
        s
    }
}

/// Couleur linéaire → sRGB sur 8 bits (pixels d'une image).
/// Image blanche, teintée de `color` au dessin.
fn tinted(color: Color) -> Ink {
    Ink {
        dark: Ink::is_dark(to_srgb8(color)),
        ..Ink::WHITE
    }
}

fn to_srgb8([r, g, b, _]: Color) -> [u8; 3] {
    [r, g, b].map(|c| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        };
        (s * 255.0).round() as u8
    })
}

/// Transforme la liste de dessin d'un [`Ui`] en sprites, par-dessus la scène.
///
/// Le texte est rastérisé à la taille réelle en pixels (net à toute résolution) et mis en cache ;
/// la texture d'un texte qui n'est plus affiché sert au texte suivant. Appeler
/// [`UiRenderer::sprites_layers`] une fois par image dessinée, et prendre un `UiRenderer` par
/// cible (écran, panneau dans la 3D).
pub struct UiRenderer {
    white: Option<TextureId>,
    /// Textures de textes disparus, à réutiliser.
    free: Vec<TextureId>,
    /// Cartes : numéro de la carte → (texture, révision affichée).
    pictures: HashMap<u64, (TextureId, u64)>,
    texts: HashMap<TextKey, CachedText>,
    images: HashMap<String, (TextureId, Vec2)>,
    asset_root: PathBuf,
    /// Images à télécharger, quand il n'y a pas de dossier d'assets ([`UiRenderer::remote`]).
    wanted: Option<Vec<String>>,
}

impl UiRenderer {
    /// `asset_root` sert à résoudre les chemins relatifs des images.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            white: None,
            free: Vec::new(),
            pictures: HashMap::new(),
            texts: HashMap::new(),
            images: HashMap::new(),
            asset_root: asset_root.into(),
            wanted: None,
        }
    }

    /// Sans dossier d'assets (navigateur) : une image absente n'est pas dessinée et se demande
    /// par [`UiRenderer::wanted_images`] ; la donner avec [`UiRenderer::give_image`].
    #[must_use]
    pub fn remote() -> Self {
        Self {
            wanted: Some(Vec::new()),
            ..Self::new("")
        }
    }

    /// Images que les écrans affichés attendent, chacune une fois.
    pub fn wanted_images(&mut self) -> Vec<String> {
        self.wanted.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Donne une image demandée.
    pub fn give_image(&mut self, path: &str, texture: TextureId, size: (u32, u32)) {
        let size = Vec2::new(size.0 as f32, size.1 as f32);
        self.images.insert(path.to_owned(), (texture, size));
    }

    /// Oublie toutes les textures : le moteur de sprites qui les portait n'existe plus (GPU
    /// perdu, phase 120). Elles sont recréées au prochain dessin.
    pub fn forget_textures(&mut self) {
        self.white = None;
        self.free.clear();
        self.pictures.clear();
        self.texts.clear();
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
            let start = sprites.len();
            self.layer_sprites(loader, ui, camera, screen_size, &mut sprites)?;
            let effect = ui.effect();
            if effect != Effect::NONE {
                apply_effect(&mut sprites[start..], effect, ui, camera, screen_size);
            }
        }
        let free = &mut self.free;
        self.texts.retain(|_, c| {
            if !c.used {
                free.push(c.texture);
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
                    let mut s = Sprite::new(
                        white,
                        world_center(&rect),
                        Vec2::new(rect.w, rect.h) * to_world,
                    );
                    s.color = color;
                    s.radius = radius.max(0.0) * to_world.y;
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
                    let request = TextRequest::line(RichText::plain(text), size);
                    let cached = self.text(loader, ui, request, px_per_unit, tinted(color))?;
                    sprites.push(cached.sprite(&rect, px_per_unit, color, &world_center, to_world));
                }
                DrawCmd::Paragraph {
                    rect,
                    text,
                    size,
                    color,
                    wrap,
                    right,
                } => {
                    let colored = text.spans.iter().any(|s| s.color.is_some());
                    let request = TextRequest::paragraph(text, size, wrap.then_some(rect.w + 0.5))
                        .right(right && wrap);
                    // Une seule couleur : l'image est blanche et teintée, comme un texte simple.
                    let (base, tint) = if colored {
                        (
                            Ink {
                                base: to_srgb8(color),
                                dark: false,
                            },
                            [1.0, 1.0, 1.0, color[3]],
                        )
                    } else {
                        (tinted(color), color)
                    };
                    let layout = ui.font().layout(&request);
                    if !layout.glyphs.is_empty() {
                        let cached = self.text(loader, ui, request, px_per_unit, base)?;
                        sprites.push(cached.sprite(
                            &rect,
                            px_per_unit,
                            tint,
                            &world_center,
                            to_world,
                        ));
                    }
                    for (path, x, y, side) in &layout.icons {
                        let (texture, px) = self.image(loader, path)?;
                        // L'icône garde ses proportions dans son carré.
                        let fit = px / px.max_element().max(1.0) * *side;
                        let zone = Rect {
                            x: rect.x + x + (side - fit.x) * 0.5,
                            y: rect.y + y + (side - fit.y) * 0.5,
                            w: fit.x,
                            h: fit.y,
                        };
                        let mut s = Sprite::new(texture, world_center(&zone), fit * to_world);
                        s.color = [1.0, 1.0, 1.0, color[3]];
                        sprites.push(s);
                    }
                }
                DrawCmd::Picture {
                    rect,
                    picture,
                    uv,
                    rotation,
                    radius,
                } => {
                    let texture = self.picture(loader, &picture)?;
                    let mut s = Sprite::new(
                        texture,
                        world_center(&rect),
                        Vec2::new(rect.w, rect.h) * to_world,
                    );
                    s.uv = uv;
                    s.uv_rotation = rotation;
                    s.radius = radius.max(0.0) * to_world.y;
                    s.filter = Some(TextureFilter::Linear);
                    sprites.push(s);
                }
                DrawCmd::Shape {
                    center,
                    size,
                    rotation,
                    color,
                } => {
                    let white = self.white(loader)?;
                    let zone = Rect {
                        x: center.x - size.x * 0.5,
                        y: center.y - size.y * 0.5,
                        w: size.x,
                        h: size.y,
                    };
                    let mut s = Sprite::new(white, world_center(&zone), size * to_world);
                    s.color = color;
                    // Écran : sens horaire (Y vers le bas) ; monde : sens anti-horaire.
                    s.rotation = -rotation;
                    // Un rien d'arrondi : le bord d'une forme penchée est adouci.
                    s.radius = 0.02 * to_world.y;
                    s.filter = Some(TextureFilter::Nearest);
                    sprites.push(s);
                }
                DrawCmd::Arc {
                    center,
                    radius,
                    width,
                    start,
                    sweep,
                    color,
                } => {
                    let white = self.white(loader)?;
                    let zone = Rect {
                        x: center.x - radius,
                        y: center.y - radius,
                        w: radius * 2.0,
                        h: radius * 2.0,
                    };
                    let mut s = Sprite::new(
                        white,
                        world_center(&zone),
                        Vec2::splat(radius * 2.0) * to_world,
                    );
                    s.color = color;
                    s.arc = Some(SpriteArc {
                        start,
                        sweep,
                        width: width.min(radius) * to_world.y,
                    });
                    s.filter = Some(TextureFilter::Nearest);
                    sprites.push(s);
                }
                DrawCmd::Image {
                    rect,
                    path,
                    tint,
                    fit,
                } => {
                    let (texture, px) = self.image(loader, &path)?;
                    let (size, uv) = placed(fit, Vec2::new(rect.w, rect.h), px);
                    let mut s = Sprite::new(texture, world_center(&rect), size * to_world);
                    s.uv = uv;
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

    /// Texture d'une carte ; renvoyée au GPU seulement si son contenu a changé.
    fn picture(
        &mut self,
        loader: &mut dyn TextureLoader,
        picture: &Picture,
    ) -> Result<TextureId, UiError> {
        let known = self.pictures.get(&picture.id()).copied();
        if let Some((texture, revision)) = known
            && revision == picture.revision()
        {
            return Ok(texture);
        }
        let (w, h) = picture.size();
        let image = ImageData::from_rgba(w, h, picture.rgba().to_vec())?;
        let texture = match known {
            Some((texture, _)) => {
                loader.replace_texture(texture, &image)?;
                texture
            }
            None => loader.load_texture(&image)?,
        };
        self.pictures
            .insert(picture.id(), (texture, picture.revision()));
        Ok(texture)
    }

    fn text(
        &mut self,
        loader: &mut dyn TextureLoader,
        ui: &Ui,
        request: TextRequest,
        px_per_unit: f32,
        ink: Ink,
    ) -> Result<CachedText, UiError> {
        let key = (request, px_per_unit.to_bits(), ink);
        if let Some(cached) = self.texts.get_mut(&key) {
            cached.used = true;
            return Ok(*cached);
        }
        let drawn = ui.font().draw(&key.0, ink, px_per_unit)?;
        let texture = match self.free.pop() {
            Some(id) => {
                loader.replace_texture(id, &drawn.image)?;
                id
            }
            None => loader.load_texture(&drawn.image)?,
        };
        // Un texte démesuré est dessiné plus petit, puis agrandi à sa place.
        let grow = px_per_unit / drawn.scale;
        let cached = CachedText {
            texture,
            origin: Vec2::from(drawn.origin) * grow,
            size_px: Vec2::new(drawn.image.width() as f32, drawn.image.height() as f32) * grow,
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
        if let Some(wanted) = &mut self.wanted {
            // Rien à voir en attendant : une image vide tient la place.
            let image = ImageData::from_rgba(1, 1, vec![0; 4])?;
            let empty = (loader.load_texture(&image)?, Vec2::ONE);
            wanted.push(path.to_owned());
            self.images.insert(path.to_owned(), empty);
            return Ok(empty);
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

/// Taille affichée et partie visible (`u0, v0, u1, v1`) d'une image de `px` pixels dans `frame`.
fn placed(fit: Fit, frame: Vec2, px: Vec2) -> (Vec2, [f32; 4]) {
    const WHOLE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
    if fit == Fit::Stretch || frame.min_element() <= 0.0 || px.min_element() <= 0.0 {
        return (frame, WHOLE);
    }
    let ratio = frame / px;
    if fit == Fit::Contain {
        return (px * ratio.min_element(), WHOLE);
    }
    let seen = ratio / ratio.max_element();
    let edge = (Vec2::ONE - seen) * 0.5;
    (frame, [edge.x, edge.y, 1.0 - edge.x, 1.0 - edge.y])
}

/// Applique l'effet d'une transition (opacité, décalage, taille) aux sprites d'un écran.
fn apply_effect(
    sprites: &mut [Sprite],
    effect: Effect,
    ui: &Ui,
    camera: &Camera2d,
    screen_size: (u32, u32),
) {
    let aspect = screen_size.0.max(1) as f32 / screen_size.1.max(1) as f32;
    let to_world = camera.visible_size(aspect) / ui.size();
    let shift = Vec2::new(effect.offset.x, -effect.offset.y) * to_world;
    for s in sprites {
        s.position = camera.position + (s.position - camera.position) * effect.scale + shift;
        s.size *= effect.scale;
        s.radius *= effect.scale;
        if let Some(arc) = &mut s.arc {
            arc.width *= effect.scale;
        }
        s.color[3] *= effect.alpha;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_keeps_its_shape_when_asked() {
        let (frame, wide) = (Vec2::new(100.0, 100.0), Vec2::new(400.0, 200.0));
        assert_eq!(placed(Fit::Stretch, frame, wide).0, frame);
        assert_eq!(placed(Fit::Contain, frame, wide).0, Vec2::new(100.0, 50.0));
        let (size, uv) = placed(Fit::Cover, frame, wide);
        assert_eq!((size, uv), (frame, [0.25, 0.0, 0.75, 1.0]));
    }
}
