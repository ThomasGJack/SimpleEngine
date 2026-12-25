//! Phase 25 : passage du monde ECS au rendu 2D éclairé (`se_render2d`).
//!
//! Utilisé dès qu'une scène contient un composant 2D avancé (`Lighting2d`, `Light2d`,
//! `Occluder2d`, `SpriteNormal`, `ParallaxLayer`, `Weather2d`, `PixelStyle`, `Tilemap`) ;
//! les autres scènes gardent le moteur de sprites de base.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result};
use bevy_ecs::query::{Or, With};
use bevy_ecs::world::World;
use glam::Vec2;
use se_core::{interpolated_transform, scene_entities};
use se_ecs::{
    ComponentRegistry, Light2d, Light2dKind, Lighting2d, Occluder2d, ParallaxLayer, PixelStyle,
    Sprite, SpriteFilter, SpriteNormal, Tilemap, Weather2d, Weather2dKind,
};
use se_render::{
    Camera2d, GpuContext, ImageData, OffscreenRenderer, RenderError, SplitView, TextureFilter,
    TextureId,
};
use se_render2d::{Frame2d, Occluder, Renderer2d, Sprite2d, Weather, WeatherKind};

use crate::view::{SceneTextures, load_image};

/// `true` si le monde contient au moins un composant 2D avancé.
pub fn has_advanced_2d(world: &mut World) -> bool {
    world
        .query_filtered::<(), Or<(
            Or<(
                With<Lighting2d>,
                With<Light2d>,
                With<Occluder2d>,
                With<SpriteNormal>,
            )>,
            Or<(
                With<ParallaxLayer>,
                With<Weather2d>,
                With<PixelStyle>,
                With<Tilemap>,
            )>,
        )>>()
        .iter(world)
        .next()
        .is_some()
}

fn to_filter(filter: SpriteFilter) -> TextureFilter {
    match filter {
        SpriteFilter::Nearest => TextureFilter::Nearest,
        SpriteFilter::Linear => TextureFilter::Linear,
    }
}

/// Élément dessiné, avant application de la caméra (parallax) : un sprite simple ou une
/// couche de parallax.
#[derive(Debug, Clone, Copy)]
enum Item {
    Sprite(Sprite2d),
    Parallax(Sprite2d, ParallaxLayer),
}

/// Contenu 2D d'une image, rassemblé depuis le monde.
#[derive(Debug, Clone, Default)]
pub struct World2d {
    items: Vec<Item>,
    /// Lumières.
    pub lights: Vec<se_render2d::Light2d>,
    /// Occulteurs (composants `Occluder2d` + tuiles des tilemaps qui bloquent la lumière).
    pub occluders: Vec<Occluder>,
    /// Réglages d'éclairage (`None` = scène non éclairée).
    pub lighting: Option<Lighting2d>,
    /// Météo.
    pub weather: Option<Weather2d>,
    /// Temps de la scène en secondes (météo).
    pub time: f64,
}

impl World2d {
    /// Rectangle englobant les sprites hors parallax (cadrage automatique de la caméra).
    #[must_use]
    pub fn bounds(&self) -> Option<(Vec2, Vec2)> {
        self.items.iter().fold(None, |acc, item| {
            let Item::Sprite(s) = item else { return acc };
            let half = s.size.abs() * 0.5;
            let (lo, hi) = (s.position - half, s.position + half);
            Some(match acc {
                None => (lo, hi),
                Some((min, max)) => (min.min(lo), max.max(hi)),
            })
        })
    }

    /// Sprites finaux pour `camera` (parallax appliqué, météo ajoutée devant).
    #[must_use]
    pub fn sprites(&self, camera: &Camera2d, aspect: f32) -> Vec<Sprite2d> {
        let half = camera.visible_size(aspect) * 0.5;
        let (min, max) = (camera.position - half, camera.position + half);
        let mut out = Vec::with_capacity(self.items.len());
        for item in &self.items {
            match item {
                Item::Sprite(s) => out.push(*s),
                Item::Parallax(s, layer) => out.extend(se_render2d::parallax_sprites(
                    s,
                    Vec2::from(layer.factor),
                    (layer.repeat_x, layer.repeat_y),
                    camera.position,
                    min,
                    max,
                )),
            }
        }
        if let Some(w) = &self.weather {
            let weather = Weather {
                kind: match w.kind {
                    Weather2dKind::Clear => WeatherKind::Clear,
                    Weather2dKind::Rain => WeatherKind::Rain,
                    Weather2dKind::Snow => WeatherKind::Snow,
                    Weather2dKind::Fog => WeatherKind::Fog,
                },
                intensity: w.intensity,
                wind: w.wind,
                seed: w.seed,
            };
            out.extend(se_render2d::weather_sprites(
                &weather,
                self.time,
                Renderer2d::WHITE,
                min,
                max,
            ));
        }
        out
    }

    /// Phase 122 : contenu entre `self` (`t` = 0) et `next` (`t` = 1).
    pub(crate) fn between(&self, next: &Self, t: f32) -> Self {
        let mut out = self.clone();
        if self.items.len() == next.items.len() {
            for (item, to) in out.items.iter_mut().zip(&next.items) {
                match (item, to) {
                    (Item::Sprite(s), Item::Sprite(to))
                    | (Item::Parallax(s, _), Item::Parallax(to, _)) => {
                        *s = crate::frame_blend::mix_sprite2d(s, to, t);
                    }
                    _ => {}
                }
            }
        }
        if self.lights.len() == next.lights.len() {
            for (light, to) in out.lights.iter_mut().zip(&next.lights) {
                light.position = light.position.lerp(to.position, t);
            }
        }
        out.time += (next.time - self.time) * f64::from(t);
        out
    }

    /// Phase 131 : dessine une vue d'écran partagé.
    ///
    /// # Errors
    /// Voir [`Renderer2d::draw`].
    pub fn draw_view(
        &self,
        renderer: &mut Renderer2d,
        camera: &Camera2d,
        target: SplitView<'_>,
    ) -> Result<(), RenderError> {
        let aspect = target.size.0.max(1) as f32 / target.size.1.max(1) as f32;
        let sprites = self.sprites(camera, aspect);
        let frame = self.frame(camera, &sprites, [0.05, 0.05, 0.08, 1.0]);
        renderer.draw(
            target.gpu,
            target.encoder,
            target.target,
            target.size,
            &frame,
        )
    }

    /// Image à dessiner : `sprites` vient de [`Self::sprites`] pour la même caméra.
    #[must_use]
    pub fn frame<'a>(
        &'a self,
        camera: &'a Camera2d,
        sprites: &'a [Sprite2d],
        clear_color: [f64; 4],
    ) -> Frame2d<'a> {
        let lighting = self.lighting.filter(|l| l.enabled);
        Frame2d {
            camera,
            sprites,
            lights: &self.lights,
            occluders: &self.occluders,
            ambient: lighting.map_or([1.0; 3], |l| l.ambient),
            lighting: lighting.is_some(),
            shadows: lighting.is_some_and(|l| l.shadows),
            clear_color,
        }
    }
}

/// Image, style `PixelStyle` sérialisé, angle RotSprite en degrés.
type StyleKey = (String, String, i32);

/// Textures de la scène pour un [`Renderer2d`] : couleurs, normal maps, images transformées
/// par `PixelStyle` (RotSprite, palette swap, contour).
pub struct Scene2d {
    colors: SceneTextures,
    normals: SceneTextures,
    styled: HashMap<StyleKey, (TextureId, (u32, u32))>,
}

/// Rotation RotSprite arrondie au degré (une texture par angle, mise en cache).
fn rotation_key(radians: f32) -> i32 {
    (radians.to_degrees().round() as i32).rem_euclid(360)
}

fn to_rgba_image(image: &ImageData) -> Option<image::RgbaImage> {
    image::RgbaImage::from_raw(image.width(), image.height(), image.rgba().to_vec())
}

impl Scene2d {
    /// Textures cherchées dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<std::path::PathBuf>) -> Self {
        let root = asset_root.into();
        Self {
            colors: SceneTextures::new(root.clone()),
            normals: SceneTextures::new(root),
            styled: HashMap::new(),
        }
    }

    /// Recharge les images modifiées sur le disque (même identifiant de texture).
    pub fn reload_changed(&mut self, renderer: &mut Renderer2d, gpu: &GpuContext) {
        let mut replace = |id: TextureId, path: &Path| {
            let img = load_image(path)?;
            renderer.replace_texture(gpu, id, &img)?;
            Ok::<_, se_render::RenderError>((img.width(), img.height()))
        };
        for (image, result) in self.colors.reload_changed(&mut replace) {
            if let Err(e) = result {
                eprintln!("[2d] {e}");
            } else {
                // Les variantes PixelStyle de cette image sont à refaire.
                self.styled.retain(|k, _| k.0 != image);
            }
        }
        for (_, result) in self.normals.reload_changed(&mut replace) {
            if let Err(e) = result {
                eprintln!("[2d] {e}");
            }
        }
    }

    fn color(
        &mut self,
        renderer: &mut Renderer2d,
        gpu: &GpuContext,
        image: &str,
    ) -> Result<(TextureId, (u32, u32))> {
        self.color_from(renderer, gpu, image, &mut load_image)
    }

    /// Comme [`Self::color`], avec un lecteur d'images à soi : l'écran de chargement les a déjà
    /// décodées.
    pub(crate) fn color_from(
        &mut self,
        renderer: &mut Renderer2d,
        gpu: &GpuContext,
        image: &str,
        read: &mut dyn FnMut(&Path) -> Result<ImageData, RenderError>,
    ) -> Result<(TextureId, (u32, u32))> {
        let mut load = |path: &Path| {
            let img = read(path)?;
            let size = (img.width(), img.height());
            renderer.load_texture(gpu, &img).map(|id| (id, size))
        };
        self.colors.get_or_load(image, &mut load)
    }

    fn normal(
        &mut self,
        renderer: &mut Renderer2d,
        gpu: &GpuContext,
        image: &str,
    ) -> Result<TextureId> {
        self.normal_from(renderer, gpu, image, &mut load_image)
    }

    /// Comme [`Self::normal`], avec un lecteur d'images à soi.
    pub(crate) fn normal_from(
        &mut self,
        renderer: &mut Renderer2d,
        gpu: &GpuContext,
        image: &str,
        read: &mut dyn FnMut(&Path) -> Result<ImageData, RenderError>,
    ) -> Result<TextureId> {
        let mut load = |path: &Path| {
            let img = read(path)?;
            let size = (img.width(), img.height());
            renderer.load_normal_map(gpu, &img).map(|id| (id, size))
        };
        self.normals
            .get_or_load(image, &mut load)
            .map(|(id, _)| id)
            .context("normal map (composant SpriteNormal)")
    }

    fn styled(
        &mut self,
        renderer: &mut Renderer2d,
        gpu: &GpuContext,
        image: &str,
        style: &PixelStyle,
        rotation: f32,
    ) -> Result<(TextureId, (u32, u32))> {
        let angle = if style.rotsprite {
            rotation_key(rotation)
        } else {
            0
        };
        let key = (
            image.to_owned(),
            serde_json::to_string(style).unwrap_or_default(),
            angle,
        );
        if let Some(found) = self.styled.get(&key) {
            return Ok(*found);
        }
        let path = self.colors.path_of(image);
        let source = load_image(&path)
            .with_context(|| format!("image « {image} » (PixelStyle) introuvable ou invalide"))?;
        let rgba = to_rgba_image(&source).context("image PixelStyle invalide")?;
        let out = se_pixel::apply_pixel_style(&rgba, style, (angle as f32).to_radians())
            .with_context(|| format!("PixelStyle de « {image} »"))?;
        let (w, h) = out.dimensions();
        let data = ImageData::from_rgba(w, h, out.into_raw())?;
        let id = renderer.load_texture(gpu, &data)?;
        self.styled.insert(key, (id, (w, h)));
        Ok((id, (w, h)))
    }

    /// Rassemble sprites, tilemaps, lumières, occulteurs et météo du monde.
    ///
    /// # Errors
    /// Image introuvable ou invalide (le message nomme l'image et le dossier d'assets).
    pub fn collect(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        alpha: f32,
        time: f64,
        renderer: &mut Renderer2d,
        gpu: &GpuContext,
    ) -> Result<World2d> {
        let mut out = World2d {
            time,
            ..World2d::default()
        };
        // Plan de chaque élément : une tilemap est au plan 0.
        let mut layers: Vec<i32> = Vec::new();
        for entity in scene_entities(world, registry) {
            let Ok(e) = world.get_entity(entity) else {
                continue;
            };
            let transform = interpolated_transform(&e, alpha).unwrap_or_default();
            if let Some(l) = e.get::<Lighting2d>() {
                out.lighting = Some(*l);
            }
            if let Some(w) = e.get::<Weather2d>() {
                out.weather = Some(*w);
            }
            if let Some(light) = e.get::<Light2d>() {
                out.lights.push(se_render2d::Light2d {
                    position: transform.translation,
                    height: light.height,
                    radius: light.radius,
                    color: light.color,
                    intensity: light.intensity,
                    cone: (light.kind == Light2dKind::Spot)
                        .then(|| (light.direction.to_radians(), light.angle.to_radians())),
                    shadows: light.shadows,
                });
            }
            if let Some(occ) = e.get::<Occluder2d>() {
                out.occluders.push(Occluder {
                    center: transform.translation,
                    size: Vec2::from(occ.size) * transform.scale,
                    rotation: transform.rotation,
                });
            }
            if let Some(map) = e.get::<Tilemap>() {
                let origin = transform.translation;
                let scale = transform.scale;
                for (center, size) in se_tilemap::occluder_rects(map) {
                    out.occluders.push(Occluder {
                        center: origin + center * scale,
                        size: size * scale,
                        rotation: 0.0,
                    });
                }
                if !map.tileset.is_empty() && map.width > 0 && map.height > 0 {
                    let map = map.clone();
                    let (texture, tileset_px) = self
                        .color(renderer, gpu, &map.tileset)
                        .context("tileset de la tilemap")?;
                    for quad in se_tilemap::tile_quads(&map, tileset_px) {
                        out.items.push(Item::Sprite(Sprite2d {
                            rotation: quad.rotation,
                            uv: quad.uv,
                            filter: Some(TextureFilter::Nearest),
                            ..Sprite2d::new(
                                texture,
                                origin + quad.center * scale,
                                quad.size * scale,
                            )
                        }));
                    }
                }
            }
            // Nouvel accès à l'entité, après les chargements de textures de la tilemap.
            let Ok(e) = world.get_entity(entity) else {
                continue;
            };
            let Some(sprite) = e.get::<Sprite>().cloned() else {
                continue;
            };
            let normal_image = e.get::<SpriteNormal>().map(|n| n.image.clone());
            let style = e.get::<PixelStyle>().cloned();
            let parallax = e.get::<ParallaxLayer>().copied();
            let mut rotation = transform.rotation;
            let (texture, texture_size) = match &style {
                Some(style) => {
                    let found = self.styled(renderer, gpu, &sprite.image, style, rotation)?;
                    if style.rotsprite {
                        rotation = 0.0;
                    }
                    found
                }
                None => self.color(renderer, gpu, &sprite.image)?,
            };
            let normal = match normal_image.filter(|n| !n.is_empty()) {
                Some(image) => Some(self.normal(renderer, gpu, &image)?),
                None => None,
            };
            let mut size = sprite.size * transform.scale;
            if style.is_some() {
                // L'image transformée est plus grande (contour, rotation) : même densité de
                // pixels que l'image d'origine.
                if let Ok(original) = self.color(renderer, gpu, &sprite.image) {
                    let (ow, oh) = original.1;
                    size *= Vec2::new(
                        texture_size.0 as f32 / ow.max(1) as f32,
                        texture_size.1 as f32 / oh.max(1) as f32,
                    );
                }
            }
            let uv = match (&style, sprite.region) {
                (None, Some(rect)) => se_render::Sprite::uv_from_pixels(rect, texture_size),
                _ => se_render::Sprite::FULL_UV,
            };
            let s = Sprite2d {
                texture,
                normal,
                position: transform.translation,
                size,
                rotation,
                color: sprite.color,
                uv,
                filter: sprite
                    .filter
                    .map(to_filter)
                    .or_else(|| self.colors.filter_of(&sprite.image)),
                lit: true,
            };
            layers.resize(out.items.len(), 0);
            layers.push(sprite.layer);
            out.items.push(match parallax {
                Some(layer) => Item::Parallax(s, layer),
                None => Item::Sprite(s),
            });
        }
        if layers.iter().any(|l| *l != 0) {
            layers.resize(out.items.len(), 0);
            let mut items: Vec<_> = layers.into_iter().zip(out.items).collect();
            items.sort_by_key(|(layer, _)| *layer);
            out.items = items.into_iter().map(|(_, item)| item).collect();
        }
        self.colors.missing.publish(world);
        self.normals.missing.publish(world);
        Ok(out)
    }
}

/// Hauteur visible d'un jeu 2D sans caméra (mètres).
const DEFAULT_HEIGHT: f32 = 10.0;

/// Vue d'un jeu 2D sans `Camera2d` : 10 m de haut autour du centre du monde, ou tout le décor
/// de départ s'il en dépasse. Cadrer un héros seul remplirait l'écran avec lui, et le reste du
/// jeu se passerait hors champ.
#[must_use]
pub fn default_view(bounds: Option<(Vec2, Vec2)>, aspect: f32) -> Camera2d {
    let half = Vec2::new(DEFAULT_HEIGHT * aspect, DEFAULT_HEIGHT) * 0.5;
    match bounds {
        Some((min, max)) if min.cmplt(-half).any() || max.cmpgt(half).any() => {
            let extent = max - min;
            let height = extent.y.max(extent.x / aspect) * 1.1;
            Camera2d::new((min + max) * 0.5, height.max(DEFAULT_HEIGHT))
        }
        _ => Camera2d::new(Vec2::ZERO, DEFAULT_HEIGHT),
    }
}

/// Caméra cadrant tout le contenu (marge 15 %), ou imposée par `center` / `view_height`.
#[must_use]
pub fn fit_camera(
    content: &World2d,
    aspect: f32,
    center: Option<Vec2>,
    view_height: Option<f32>,
) -> Camera2d {
    let (min, max) = content
        .bounds()
        .unwrap_or((Vec2::splat(-5.0), Vec2::splat(5.0)));
    let extent = (max - min).max(Vec2::splat(1.0));
    let center = center.unwrap_or((min + max) * 0.5);
    let height = view_height.unwrap_or_else(|| extent.y.max(extent.x / aspect) * 1.15);
    Camera2d::new(center, height)
}

/// Rend la scène 2D avancée hors écran (capture MCP) : vues des joueurs (`views`) ou caméra
/// `camera`.
///
/// # Errors
/// Image introuvable, GPU indisponible.
#[allow(clippy::too_many_arguments)]
pub fn render_offscreen(
    target: &mut OffscreenRenderer,
    renderer: &mut Renderer2d,
    scene: &mut Scene2d,
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    time: f64,
    camera: (Option<Vec2>, Option<f32>),
    views: &[(crate::split_view::ActiveView, Camera2d)],
) -> Result<ImageData> {
    let (w, h) = target.size();
    let aspect = w.max(1) as f32 / h.max(1) as f32;
    scene.reload_changed(renderer, target.gpu());
    let content = scene.collect(world, registry, alpha, time, renderer, target.gpu())?;
    if !views.is_empty() {
        let rects: Vec<_> = views.iter().map(|(v, _)| v.rect).collect();
        return Ok(target.render_split(&rects, &mut |view| {
            content.draw_view(renderer, &views[view.index].1, view)
        })?);
    }
    let camera = match se_script_api::camera::view_2d(world, alpha) {
        Some((center, height)) if camera == (None, None) => Camera2d::new(center, height),
        _ if camera == (None, None) => default_view(content.bounds(), aspect),
        _ => fit_camera(&content, aspect, camera.0, camera.1),
    };
    let sprites = content.sprites(&camera, aspect);
    let frame = content.frame(&camera, &sprites, [0.05, 0.05, 0.08, 1.0]);
    Ok(target.render_custom(&mut |gpu, encoder, view, size| {
        renderer.draw(gpu, encoder, view, size, &frame)
    })?)
}

/// Temps de la scène en secondes (ticks × pas fixe), pour la météo.
#[must_use]
pub fn scene_time(engine: &se_core::Engine) -> f64 {
    let step = engine
        .world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| f64::from(s.0));
    engine.tick_count() as f64 * step
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Un vaisseau seul en bas de l'écran ne devient pas un gros plan.
    #[test]
    fn a_game_without_camera_shows_its_playground() {
        let ship = Some((Vec2::new(-0.6, -4.6), Vec2::new(0.6, -3.4)));
        let view = default_view(ship, 16.0 / 9.0);
        assert_eq!((view.position, view.view_height), (Vec2::ZERO, 10.0));
        let level = Some((Vec2::new(-20.0, -6.0), Vec2::new(20.0, 6.0)));
        let view = default_view(level, 2.0);
        assert!(view.view_height > 20.0, "{view:?}");
        let far = Some((Vec2::new(100.0, 0.0), Vec2::new(101.0, 1.0)));
        let view = default_view(far, 2.0);
        assert_eq!(
            (view.position, view.view_height),
            (Vec2::new(100.5, 0.5), 10.0)
        );
    }

    #[test]
    fn detects_advanced_components() {
        let mut world = World::new();
        world.spawn(Sprite::new("a.png"));
        assert!(!has_advanced_2d(&mut world));
        world.spawn(Light2d::default());
        assert!(has_advanced_2d(&mut world));
    }

    #[test]
    fn rotation_key_wraps() {
        assert_eq!(rotation_key(-std::f32::consts::FRAC_PI_2), 270);
        assert_eq!(rotation_key(std::f32::consts::TAU), 0);
    }
}
