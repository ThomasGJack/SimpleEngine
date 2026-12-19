//! Passage du monde ECS aux sprites du moteur de rendu.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy_ecs::world::World;
use glam::Vec2;
use se_assets::{AssetManifest, SyncReport, resolve_in};
use se_core::{interpolated_transform, scene_entities};
use se_ecs::{ComponentRegistry, Sprite, SpriteFilter};
use se_render::{TextureFilter, TextureId};

/// Dossier d'assets d'une scène : le premier dossier parent nommé `assets`, sinon le
/// dossier de la scène. Les chemins `Sprite::image` sont relatifs à ce dossier.
#[must_use]
pub fn find_asset_root(scene_path: &Path) -> PathBuf {
    let scene_dir = scene_path.parent().unwrap_or(Path::new("."));
    scene_dir
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == "assets"))
        .unwrap_or(scene_dir)
        .to_path_buf()
}

/// Image intégrée au moteur : carré blanc (teinté par `Sprite::color`), pratique pour
/// prototyper sans fichier (raquettes, murs, balles…).
pub const BUILTIN_WHITE: &str = "@white";

/// Décode l'image d'un sprite : fichier PNG, ou image intégrée ([`BUILTIN_WHITE`]).
///
/// # Errors
/// Fichier illisible ou PNG invalide.
pub fn load_image(path: &Path) -> Result<se_render::ImageData, se_render::RenderError> {
    if path.file_name().is_some_and(|n| n == BUILTIN_WHITE) {
        return se_render::ImageData::from_rgba(4, 4, vec![255; 4 * 4 * 4]);
    }
    se_render::ImageData::from_png_file(path)
}

/// Textures chargées, par chemin d'image de la scène.
///
/// Avec le streaming d'assets ([`Self::apply_sync`]), les images sont lues dans le cache
/// téléchargé depuis le serveur ; sinon dans le dossier d'assets local.
pub struct SceneTextures {
    asset_root: PathBuf,
    by_image: HashMap<String, TextureId>,
    /// Cache de streaming : dossier + index (chemin d'asset → objet).
    streamed: Option<(PathBuf, AssetManifest)>,
}

impl SceneTextures {
    /// Cache vide ; les images sont cherchées dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            asset_root: asset_root.into(),
            by_image: HashMap::new(),
            streamed: None,
        }
    }

    /// Fichier à lire pour `image` : objet du cache de streaming s'il le contient, sinon
    /// le dossier d'assets local.
    #[must_use]
    pub fn path_of(&self, image: &str) -> PathBuf {
        self.streamed
            .as_ref()
            .and_then(|(root, index)| resolve_in(root, index, image))
            .unwrap_or_else(|| self.asset_root.join(image))
    }

    /// Prend en compte une synchronisation du streaming : les textures déjà chargées dont
    /// l'asset a été téléchargé à nouveau (ou retiré du cache) sont rechargées en place avec
    /// `reload(id, fichier)` — même [`TextureId`], sans redémarrer. Renvoie le nombre de
    /// textures rechargées.
    ///
    /// # Errors
    /// Première erreur de `reload` ; les textures en échec sont oubliées et seront
    /// rechargées (avec un message lisible) à la prochaine demande.
    pub fn apply_sync<E>(
        &mut self,
        report: &SyncReport,
        reload: &mut impl FnMut(TextureId, &Path) -> Result<(), E>,
    ) -> Result<usize>
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        self.streamed = Some((report.cache_root.clone(), report.index.clone()));
        let mut reloaded = 0;
        let mut first_error = None;
        for image in report.downloaded.iter().chain(&report.removed) {
            let Some(id) = self.by_image.get(image).copied() else {
                continue;
            };
            let path = self.path_of(image);
            match reload(id, &path) {
                Ok(()) => reloaded += 1,
                Err(e) => {
                    self.by_image.remove(image);
                    if first_error.is_none() {
                        first_error = Some(anyhow::Error::new(e).context(format!(
                            "rechargement de « {image} » impossible (fichier « {} »)",
                            path.display()
                        )));
                    }
                }
            }
        }
        match first_error {
            Some(e) => Err(e),
            None => Ok(reloaded),
        }
    }

    /// Dossier d'assets utilisé.
    #[must_use]
    pub fn asset_root(&self) -> &Path {
        &self.asset_root
    }

    /// Nombre de textures chargées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_image.len()
    }

    /// `true` si aucune texture n'est chargée.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_image.is_empty()
    }

    /// Texture de `image`, chargée avec `load` à la première demande.
    ///
    /// # Errors
    /// Erreur de `load` (fichier absent, PNG invalide), avec le chemin complet essayé.
    pub fn get_or_load<E>(
        &mut self,
        image: &str,
        load: &mut impl FnMut(&Path) -> Result<TextureId, E>,
    ) -> Result<TextureId>
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        if let Some(id) = self.by_image.get(image) {
            return Ok(*id);
        }
        let path = if image == BUILTIN_WHITE {
            PathBuf::from(BUILTIN_WHITE)
        } else {
            self.path_of(image)
        };
        let id = load(&path).with_context(|| {
            format!(
                "image « {image} » du sprite introuvable ou invalide (dossier d'assets : « {} »)",
                self.asset_root.display()
            )
        })?;
        self.by_image.insert(image.to_owned(), id);
        Ok(id)
    }
}

fn to_render_filter(filter: SpriteFilter) -> TextureFilter {
    match filter {
        SpriteFilter::Nearest => TextureFilter::Nearest,
        SpriteFilter::Linear => TextureFilter::Linear,
    }
}

/// Sprites à dessiner, dans l'ordre de la scène, positions interpolées avec `alpha`.
///
/// Les entités sans `Transform` sont dessinées à l'origine.
///
/// # Errors
/// Image introuvable ou invalide.
pub fn collect_sprites<E>(
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    textures: &mut SceneTextures,
    load: &mut impl FnMut(&Path) -> Result<TextureId, E>,
) -> Result<Vec<se_render::Sprite>>
where
    E: std::error::Error + Send + Sync + 'static,
{
    let entities = scene_entities(world, registry);
    let mut sprites = Vec::with_capacity(entities.len());
    for entity in entities {
        let Ok(entity_ref) = world.get_entity(entity) else {
            continue;
        };
        let Some(sprite) = entity_ref.get::<Sprite>() else {
            continue;
        };
        let transform = interpolated_transform(&entity_ref, alpha).unwrap_or_default();
        let texture = textures.get_or_load(&sprite.image, load)?;
        sprites.push(se_render::Sprite {
            texture,
            position: transform.translation,
            size: sprite.size * transform.scale,
            rotation: transform.rotation,
            color: sprite.color,
            filter: sprite.filter.map(to_render_filter),
        });
    }
    Ok(sprites)
}

/// Rectangle (min, max) englobant les sprites, en mètres ; `None` s'il n'y en a aucun.
#[must_use]
pub fn sprite_bounds(sprites: &[se_render::Sprite]) -> Option<(Vec2, Vec2)> {
    sprites.iter().fold(None, |acc, s| {
        let half = s.size.abs() * 0.5;
        let (lo, hi) = (s.position - half, s.position + half);
        Some(match acc {
            None => (lo, hi),
            Some((min, max)) => (min.min(lo), max.max(hi)),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_root_is_nearest_assets_folder() {
        let root = find_asset_root(Path::new("/jeu/assets/scenes/niveau.sescene"));
        assert_eq!(root, Path::new("/jeu/assets"));
        let fallback = find_asset_root(Path::new("/jeu/cartes/niveau.sescene"));
        assert_eq!(fallback, Path::new("/jeu/cartes"));
    }

    #[test]
    fn textures_are_loaded_once_and_errors_name_the_image() {
        let mut textures = SceneTextures::new("/assets");
        let mut calls = 0;
        let mut load = |path: &Path| -> Result<TextureId, std::io::Error> {
            calls += 1;
            if path.ends_with("absent.png") {
                Err(std::io::Error::new(std::io::ErrorKind::NotFound, "absent"))
            } else {
                Ok(TextureId(7))
            }
        };
        assert_eq!(
            textures.get_or_load("a.png", &mut load).unwrap(),
            TextureId(7)
        );
        assert_eq!(
            textures.get_or_load("a.png", &mut load).unwrap(),
            TextureId(7)
        );
        let err = format!(
            "{:#}",
            textures.get_or_load("absent.png", &mut load).unwrap_err()
        );
        assert!(
            err.contains("« absent.png »") && err.contains("/assets"),
            "{err}"
        );
        assert_eq!(calls, 2);
    }
}
