//! Animation en jeu : composant `SpriteAnimation` et son système à pas fixe.
//!
//! Le composant référence un `.seanim` ; le système avance son temps à chaque tick et écrit
//! l'image et la frame (`region`) du composant `Sprite`. L'état (temps écoulé) vit dans l'ECS ;
//! les `.seanim` modifiés sur le disque sont relus automatiquement (rechargement à chaud).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;

use bevy_ecs::prelude::{Component, Mut, Query, Res, ResMut, Resource, World};
use se_core::FixedStep;
use se_ecs::{ComponentRegistry, EcsError, Sprite};
use serde::{Deserialize, Serialize};

use crate::AnimSheet;

/// Joue un clip d'un `.seanim` sur le `Sprite` de l'entité.
///
/// ```json
/// {"SpriteAnimation": {"anim": "sprites/piece.seanim", "clip": "idle"}}
/// ```
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SpriteAnimation {
    /// Chemin du `.seanim`, relatif au dossier d'assets.
    pub anim: String,
    /// Clip joué ; absent = le premier clip (ou toutes les frames).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<String>,
    /// Vitesse de lecture (1 = normale, 0 = figée).
    #[serde(default = "one")]
    pub speed: f32,
    /// Temps écoulé dans le clip, en secondes.
    #[serde(default)]
    pub time: f32,
}

fn one() -> f32 {
    1.0
}

impl SpriteAnimation {
    /// Joue le premier clip de `anim` depuis le début.
    #[must_use]
    pub fn new(anim: impl Into<String>) -> Self {
        Self {
            anim: anim.into(),
            clip: None,
            speed: 1.0,
            time: 0.0,
        }
    }
}

/// Enregistre `SpriteAnimation` dans le registre (scènes, MCP).
///
/// # Errors
/// [`EcsError::DuplicateName`] s'il est déjà enregistré.
pub fn register_pixel_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    registry.register::<SpriteAnimation>("SpriteAnimation")
}

/// Nombre de ticks entre deux vérifications d'un `.seanim` sur le disque (0,5 s à 20 Hz).
pub const ANIM_RELOAD_TICKS: u64 = 10;

struct Cached {
    modified: Option<SystemTime>,
    checked_at: u64,
    sheet: Result<Arc<AnimSheet>, String>,
}

/// Cache des `.seanim` lus depuis le dossier d'assets, rechargés quand ils changent.
#[derive(Resource)]
pub struct AnimLibrary {
    root: PathBuf,
    cache: HashMap<String, Cached>,
    tick: u64,
    messages: Vec<String>,
}

impl AnimLibrary {
    /// Bibliothèque lisant les `.seanim` sous `root` (dossier d'assets).
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            cache: HashMap::new(),
            tick: 0,
            messages: Vec::new(),
        }
    }

    /// Messages à afficher (erreurs de lecture, rechargements), vidés à la lecture.
    pub fn take_messages(&mut self) -> Vec<String> {
        std::mem::take(&mut self.messages)
    }

    fn read(&self, rel: &str) -> (Option<SystemTime>, Result<Arc<AnimSheet>, String>) {
        let path = se_core::asset_path(&self.root, rel);
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let sheet = std::fs::read_to_string(&path)
            .map_err(|e| {
                format!(
                    "animation « {rel} » illisible (dossier d'assets « {} ») : {e}",
                    self.root.display()
                )
            })
            .and_then(|text| AnimSheet::from_json(&text, rel).map_err(|e| e.to_string()))
            .map(Arc::new);
        (modified, sheet)
    }

    /// Animation `rel`, relue si le fichier a changé (vérifié tous les
    /// [`ANIM_RELOAD_TICKS`] ticks).
    pub fn get(&mut self, rel: &str) -> Result<Arc<AnimSheet>, String> {
        let tick = self.tick;
        let stale = match self.cache.get(rel) {
            None => true,
            Some(c) if tick.saturating_sub(c.checked_at) >= ANIM_RELOAD_TICKS => {
                let path = se_core::asset_path(&self.root, rel);
                let now = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
                if now == c.modified {
                    if let Some(c) = self.cache.get_mut(rel) {
                        c.checked_at = tick;
                    }
                    false
                } else {
                    true
                }
            }
            Some(_) => false,
        };
        if stale {
            let reload = self.cache.contains_key(rel);
            let (modified, sheet) = self.read(rel);
            match &sheet {
                Err(e) => self.messages.push(e.clone()),
                Ok(_) if reload => self
                    .messages
                    .push(format!("animation « {rel} » rechargée à chaud")),
                Ok(_) => {}
            }
            self.cache.insert(
                rel.to_owned(),
                Cached {
                    modified,
                    checked_at: tick,
                    sheet,
                },
            );
        }
        self.cache.get(rel).map_or_else(
            || Err(format!("animation « {rel} » absente")),
            |c| c.sheet.clone(),
        )
    }
}

/// Système à pas fixe : avance les animations et met à jour `Sprite::image` / `region`.
///
/// À ajouter avec `Engine::add_fixed_systems`, après avoir inséré une [`AnimLibrary`].
pub fn animate_sprites(
    step: Res<FixedStep>,
    mut library: ResMut<AnimLibrary>,
    mut query: Query<(&mut SpriteAnimation, &mut Sprite)>,
) {
    animate(step.0, &mut library, query.iter_mut());
}

/// Avance de `dt` secondes les sprites animés d'un monde sans pas fixe : un joueur en ligne
/// anime lui-même ce que le serveur lui décrit. Sans [`AnimLibrary`], ne fait rien.
pub fn animate_sprites_by(world: &mut World, dt: f32) {
    if !world.contains_resource::<AnimLibrary>() {
        return;
    }
    world.resource_scope(|world, mut library: Mut<AnimLibrary>| {
        let mut query = world.query::<(&mut SpriteAnimation, &mut Sprite)>();
        animate(dt, &mut library, query.iter_mut(world));
    });
}

fn animate<'w>(
    dt: f32,
    library: &mut AnimLibrary,
    sprites: impl Iterator<Item = (Mut<'w, SpriteAnimation>, Mut<'w, Sprite>)>,
) {
    library.tick += 1;
    for (mut anim, mut sprite) in sprites {
        if anim.speed != 0.0 {
            anim.time += dt * anim.speed;
        }
        let Ok(sheet) = library.get(&anim.anim) else {
            continue;
        };
        let clip = match sheet.clip(anim.clip.as_deref()) {
            Ok(c) => c,
            Err(e) => {
                if !library.messages.contains(&e) {
                    library.messages.push(e);
                }
                continue;
            }
        };
        if clip.looping
            && let Some(time) = se_ecs::fold_loop(anim.time, sheet.seconds(&clip))
        {
            anim.time = time;
        }
        let index = sheet.frame_at(&clip, f64::from(anim.time));
        let Some(frame) = sheet.frames.get(index) else {
            continue;
        };
        if sprite.image != sheet.image {
            sprite.image.clone_from(&sheet.image);
        }
        if sprite.region != Some(frame.rect) {
            sprite.region = Some(frame.rect);
        }
    }
}
