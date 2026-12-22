//! Passage du monde ECS aux sprites du moteur de rendu.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use anyhow::{Context, Result};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;
use se_assets::{AssetManifest, SyncReport, resolve_in};
use se_core::{PreviousTransform, SceneOrder};
use se_ecs::{EntityId, Sprite, SpriteFilter, Transform};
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

pub use se_look::{BUILTIN_WHITE, MISSING_IMAGE};

/// Assets remplacés par un dessin bien visible, avec la date du fichier au moment de l'échec :
/// on réessaie dès qu'elle change (fichier ajouté ou réparé).
#[derive(Debug, Clone, Default)]
pub(crate) struct Missing {
    failed: HashMap<String, Option<SystemTime>>,
    news: Vec<(String, Option<String>)>,
}

impl Missing {
    /// `true` si `asset` est remplacé et que son fichier n'a pas changé depuis.
    pub(crate) fn still(&self, asset: &str, path: &Path) -> bool {
        self.failed
            .get(asset)
            .is_some_and(|at| *at == modified_time(path))
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.failed.is_empty()
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.failed.keys().map(String::as_str)
    }

    pub(crate) fn contains(&self, asset: &str) -> bool {
        self.failed.contains_key(asset)
    }

    pub(crate) fn fail(&mut self, asset: &str, path: &Path, message: String) {
        self.failed.insert(asset.to_owned(), modified_time(path));
        self.news.push((asset.to_owned(), Some(message)));
    }

    pub(crate) fn found(&mut self, asset: &str) {
        if self.failed.remove(asset).is_some() {
            self.news.push((asset.to_owned(), None));
        }
    }

    /// Dit chaque nouvel échec une seule fois, dans la console et dans `get_logs`.
    pub(crate) fn publish(&mut self, world: &mut World) {
        if self.news.is_empty() {
            return;
        }
        let mut fresh = Vec::new();
        let mut list = world.get_resource_or_insert_with(se_core::MissingAssets::default);
        for (asset, message) in self.news.drain(..) {
            match message {
                // La vue et les captures ont chacune leurs textures : la seconde se tait.
                Some(m) if list.0.get(&asset) != Some(&m) => {
                    list.0.insert(asset, m.clone());
                    fresh.push(m);
                }
                Some(_) => {}
                None => {
                    list.0.remove(&asset);
                }
            }
        }
        let Some(mut host) = world.get_non_send_mut::<se_script::ScriptHost>() else {
            return;
        };
        for message in fresh {
            host.logs
                .push(se_script::LogLevel::Error, "scène", None, message);
        }
    }
}

/// Décode l'image d'un sprite : fichier PNG, ou image intégrée ([`BUILTIN_WHITE`]).
///
/// # Errors
/// Fichier illisible ou PNG invalide.
pub fn load_image(path: &Path) -> Result<se_render::ImageData, se_render::RenderError> {
    if let Some(image) = path
        .file_name()
        .and_then(|n| se_look::builtin_image(n.to_str()?))
    {
        return image;
    }
    // Phase 60 : PNG ou KTX2 (BC7) produit par le pipeline d'assets.
    se_render::ImageData::from_file(path)
}

/// Texture chargée et ce qu'il faut pour la recharger à chaud.
#[derive(Debug, Clone, Copy)]
struct Loaded {
    id: TextureId,
    size: (u32, u32),
    modified: Option<SystemTime>,
    /// Filtrage imposé par la fiche de l'image (phase 133).
    filter: Option<TextureFilter>,
}

pub(crate) fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Textures chargées, par chemin d'image de la scène.
///
/// Avec le streaming d'assets ([`Self::apply_sync`]), les images sont lues dans le cache
/// téléchargé depuis le serveur ; sinon dans le dossier d'assets local.
pub struct SceneTextures {
    asset_root: PathBuf,
    by_image: HashMap<String, Loaded>,
    /// Cache de streaming : dossier + index (chemin d'asset → objet).
    streamed: Option<(PathBuf, AssetManifest)>,
    pub(crate) missing: Missing,
}

impl SceneTextures {
    /// Cache vide ; les images sont cherchées dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        Self {
            asset_root: asset_root.into(),
            by_image: HashMap::new(),
            streamed: None,
            missing: Missing::default(),
        }
    }

    /// Oublie les textures chargées (GPU perdu, phase 120) ; elles sont relues au prochain
    /// dessin, depuis les mêmes fichiers.
    pub fn gpu_lost(&mut self) {
        self.by_image.clear();
    }

    /// Fichier à lire pour `image` : objet du cache de streaming s'il le contient, sinon
    /// le dossier d'assets local.
    #[must_use]
    pub fn path_of(&self, image: &str) -> PathBuf {
        self.streamed
            .as_ref()
            .and_then(|(root, index)| resolve_in(root, index, image))
            .unwrap_or_else(|| se_core::asset_path(&self.asset_root, image))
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
            let Some(id) = self.by_image.get(image).map(|l| l.id) else {
                continue;
            };
            let path = self.path_of(image);
            match reload(id, &path) {
                Ok(()) => {
                    reloaded += 1;
                    let size = load_image(&path).map(|img| (img.width(), img.height()));
                    if let Some(loaded) = self.by_image.get_mut(image) {
                        loaded.modified = modified_time(&path);
                        if let Ok(size) = size {
                            loaded.size = size;
                        }
                    }
                }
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

    /// Texture de `image` et sa taille en pixels, chargée avec `load` à la première demande.
    ///
    /// # Errors
    /// Un fichier absent ou illisible est remplacé par [`MISSING_IMAGE`] ; erreur seulement si
    /// ce remplaçant ne se charge pas non plus.
    pub fn get_or_load<E>(
        &mut self,
        image: &str,
        load: &mut impl FnMut(&Path) -> Result<(TextureId, (u32, u32)), E>,
    ) -> Result<(TextureId, (u32, u32))>
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        if let Some(loaded) = self.by_image.get(image)
            && (self.missing.is_empty()
                || !self.missing.contains(image)
                || self.missing.still(image, &self.path_of(image)))
        {
            return Ok((loaded.id, loaded.size));
        }
        let path = if image == BUILTIN_WHITE {
            PathBuf::from(BUILTIN_WHITE)
        } else {
            self.path_of(image)
        };
        let modified = modified_time(&path);
        let (id, size) = match load(&path) {
            Ok(loaded) => {
                self.missing.found(image);
                loaded
            }
            Err(e) => {
                let message = se_core::missing_asset_message(
                    &self.asset_root,
                    "image",
                    image,
                    &e.to_string(),
                );
                let drawn = load(Path::new(MISSING_IMAGE)).with_context(|| message.clone())?;
                self.missing.fail(image, &path, message);
                drawn
            }
        };
        self.by_image.insert(
            image.to_owned(),
            Loaded {
                id,
                size,
                modified,
                filter: self.sheet_filter(image),
            },
        );
        Ok((id, size))
    }

    /// Filtrage imposé à `image` par sa fiche d'asset ; `None` : celui du projet.
    #[must_use]
    pub fn filter_of(&self, image: &str) -> Option<TextureFilter> {
        self.by_image.get(image).and_then(|l| l.filter)
    }

    fn sheet_filter(&self, image: &str) -> Option<TextureFilter> {
        se_core::asset_filter(&self.asset_root, image)?.parse().ok()
    }

    /// Rechargement à chaud : recharge avec `replace` (même identifiant de texture) chaque
    /// image dont le fichier a changé depuis son chargement. Renvoie, par image, `Ok` ou
    /// l'erreur (l'ancienne texture reste alors affichée et on réessaiera au prochain
    /// changement du fichier).
    pub fn reload_changed<E: std::fmt::Display>(
        &mut self,
        replace: &mut impl FnMut(TextureId, &Path) -> Result<(u32, u32), E>,
    ) -> Vec<(String, Result<(), String>)> {
        let mut report = Vec::new();
        let mut names: Vec<&String> = self.by_image.keys().collect();
        names.sort();
        let names: Vec<String> = names.into_iter().cloned().collect();
        for image in names {
            let path = self.path_of(&image);
            let modified = modified_time(&path);
            let filter = self.sheet_filter(&image);
            let Some(loaded) = self.by_image.get_mut(&image) else {
                continue;
            };
            loaded.filter = filter;
            if modified.is_none() || modified == loaded.modified {
                continue;
            }
            loaded.modified = modified;
            let result = match replace(loaded.id, &path) {
                Ok(size) => {
                    loaded.size = size;
                    self.missing.found(&image);
                    Ok(())
                }
                Err(e) => Err(format!("image « {image} » non rechargée : {e}")),
            };
            report.push((image, result));
        }
        report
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
    alpha: f32,
    textures: &mut SceneTextures,
    load: &mut impl FnMut(&Path) -> Result<(TextureId, (u32, u32)), E>,
) -> Result<Vec<se_render::Sprite>>
where
    E: std::error::Error + Send + Sync + 'static,
{
    collect_sprites_with(world, alpha, textures, load, |_, _| ())
}

/// Comme [`collect_sprites`], et donne à `each` chaque sprite avec l'identifiant de son entité.
///
/// # Errors
/// Voir [`collect_sprites`].
pub fn collect_sprites_with<E>(
    world: &mut World,
    alpha: f32,
    textures: &mut SceneTextures,
    load: &mut impl FnMut(&Path) -> Result<(TextureId, (u32, u32)), E>,
    mut each: impl FnMut(Option<EntityId>, &se_render::Sprite),
) -> Result<Vec<se_render::Sprite>>
where
    E: std::error::Error + Send + Sync + 'static,
{
    // Une seule lecture du monde : relire chaque entité par son numéro coûte plus que le reste.
    let mut query = world.query::<(
        Entity,
        Option<&SceneOrder>,
        &Sprite,
        (Option<&Transform>, Option<&PreviousTransform>),
        Option<&EntityId>,
    )>();
    let mut found: Vec<_> = query
        .iter(world)
        .map(|(entity, order, sprite, place, id)| {
            let order = order.map_or(u64::MAX, |o| o.0);
            let order = (sprite.layer, order, entity.index_u32());
            (order, sprite, place, id)
        })
        .collect();
    // Même ordre que `se_core::sprites_in_order`.
    found.sort_unstable_by_key(|(order, ..)| *order);
    let mut sprites = Vec::with_capacity(found.len());
    // Des sprites voisins partagent souvent leur image : elle n'est cherchée qu'une fois.
    let mut last: Option<(&str, _)> = None;
    for (_, sprite, (current, previous), id) in found {
        let transform = match (current, previous) {
            (Some(current), Some(previous)) => previous.0.lerp(current, alpha.clamp(0.0, 1.0)),
            (Some(current), None) => *current,
            (None, _) => Transform::default(),
        };
        let (texture, texture_size, sheet_filter) = match last {
            Some((image, known)) if image == sprite.image => known,
            _ => {
                let (texture, size) = textures.get_or_load(&sprite.image, load)?;
                let filter = textures.filter_of(&sprite.image);
                last = Some((&sprite.image, (texture, size, filter)));
                (texture, size, filter)
            }
        };
        let uv = sprite.region.map_or(se_render::Sprite::FULL_UV, |rect| {
            se_render::Sprite::uv_from_pixels(rect, texture_size)
        });
        let shown = se_render::Sprite {
            rotation: transform.rotation,
            color: sprite.color,
            filter: sprite.filter.map(to_render_filter).or(sheet_filter),
            uv,
            ..se_render::Sprite::new(
                texture,
                transform.translation,
                sprite.size * transform.scale,
            )
        };
        each(id.copied(), &shown);
        sprites.push(shown);
    }
    textures.missing.publish(world);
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
    fn sprites_keep_their_drawing_order() {
        let mut world = World::new();
        for i in 0..60_u32 {
            let mut sprite = Sprite::new(format!("{}.png", i % 3));
            sprite.layer = (i as i32 % 4) - 1;
            let mut entity = world.spawn((sprite, Transform::from_xy(i as f32, 0.0)));
            if i % 5 != 0 {
                entity.insert(SceneOrder(u64::from(i * 7 % 13)));
            }
            entity.insert(EntityId(u64::from(i)));
        }
        let wanted: Vec<_> = se_core::sprites_in_order(&mut world)
            .into_iter()
            .map(|e| world.get::<EntityId>(e).copied())
            .collect();
        let mut textures = SceneTextures::new("/assets");
        let mut load = |path: &Path| -> Result<(TextureId, (u32, u32)), std::io::Error> {
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
            Ok((TextureId(name.parse().unwrap()), (4, 4)))
        };
        let mut found = Vec::new();
        let sprites = collect_sprites_with(&mut world, 1.0, &mut textures, &mut load, |id, s| {
            found.push((id, s.position.x));
        })
        .unwrap();
        assert_eq!(found.iter().map(|f| f.0).collect::<Vec<_>>(), wanted);
        // Chaque sprite garde sa place et son image.
        for (sprite, (id, x)) in sprites.iter().zip(found) {
            let id = id.unwrap().0;
            assert_eq!((sprite.position.x, x), (id as f32, id as f32));
            assert_eq!(u64::from(sprite.texture.0), id % 3);
        }
    }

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
        let mut load = |path: &Path| -> Result<(TextureId, (u32, u32)), std::io::Error> {
            calls += 1;
            if path.ends_with("absent.png") {
                Err(std::io::Error::new(std::io::ErrorKind::NotFound, "absent"))
            } else {
                Ok((TextureId(7), (4, 4)))
            }
        };
        assert_eq!(
            textures.get_or_load("a.png", &mut load).unwrap(),
            (TextureId(7), (4, 4))
        );
        assert_eq!(
            textures.get_or_load("a.png", &mut load).unwrap().0,
            TextureId(7)
        );
        // Image absente : le damier, une seule erreur, et le reste de la scène s'affiche.
        for _ in 0..3 {
            textures.get_or_load("absent.png", &mut load).unwrap();
        }
        let mut world = World::new();
        textures.missing.publish(&mut world);
        textures.missing.publish(&mut world);
        let list = &world.resource::<se_core::MissingAssets>().0;
        assert_eq!(list.len(), 1);
        let text = &list["absent.png"];
        assert!(text.contains("« absent.png » introuvable"), "{text}");
        assert_eq!(calls, 3);
    }

    #[test]
    fn changed_files_are_reloaded_with_same_texture() {
        let dir = std::env::temp_dir().join(format!("se_view_reload_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.png");
        std::fs::write(&file, b"v1").unwrap();
        let mut textures = SceneTextures::new(&dir);
        let mut load = |_: &Path| -> Result<(TextureId, (u32, u32)), std::io::Error> {
            Ok((TextureId(3), (2, 2)))
        };
        textures.get_or_load("a.png", &mut load).unwrap();
        let mut replaced = Vec::new();
        let mut replace = |id: TextureId, _: &Path| -> Result<(u32, u32), String> {
            replaced.push(id);
            Ok((8, 2))
        };
        assert!(textures.reload_changed(&mut replace).is_empty());
        // Date de modification différente (certains systèmes n'ont qu'une précision d'1 s).
        let later = SystemTime::now() + std::time::Duration::from_secs(5);
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(later)
            .unwrap();
        let report = textures.reload_changed(&mut replace);
        assert_eq!(report.len(), 1);
        assert!(report[0].1.is_ok());
        assert_eq!(replaced, vec![TextureId(3)]);
        assert_eq!(textures.get_or_load("a.png", &mut load).unwrap().1, (8, 2));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
