//! Passage du monde ECS à une image 3D (phase 17).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy_ecs::world::World;
use glam::Vec3;
use se_core::{interpolated_transform3d, scene_entities};
use se_ecs::{Animator, ComponentRegistry, Model3d, Transform3d};
use se_render::{
    AnimationPose, Camera3d, DirectionalLight, FrameStatus, ModelData, ModelId, ModelInstance,
    OffscreenRenderer, Renderer3d, WindowRenderer,
};

/// Modèles chargés, par chemin `.glb` de la scène.
pub struct SceneModels {
    asset_root: PathBuf,
    by_path: HashMap<String, ModelId>,
    /// Chemin foule (phase 33) : personnages animés, réglages `crowd.toml`.
    pub crowd: crate::crowd_view::CrowdView,
}

impl SceneModels {
    /// Cache vide ; les modèles sont cherchés dans `asset_root`.
    #[must_use]
    pub fn new(asset_root: impl Into<PathBuf>) -> Self {
        let asset_root = asset_root.into();
        Self {
            crowd: crate::crowd_view::CrowdView::new(asset_root.clone()),
            asset_root,
            by_path: HashMap::new(),
        }
    }

    /// Nombre de modèles chargés.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_path.len()
    }

    /// `true` si aucun modèle n'est chargé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_path.is_empty()
    }

    /// Modèle `path`, chargé avec `load` à la première demande.
    ///
    /// # Errors
    /// Erreur de `load`, avec le chemin complet essayé.
    pub fn get_or_load<E>(
        &mut self,
        path: &str,
        load: &mut impl FnMut(&Path) -> Result<ModelId, E>,
    ) -> Result<ModelId>
    where
        E: std::error::Error + Send + Sync + 'static,
    {
        if let Some(id) = self.by_path.get(path) {
            return Ok(*id);
        }
        let full = self.asset_root.join(path);
        let id = load(&full).with_context(|| {
            format!(
                "modèle « {path} » introuvable ou invalide (dossier d'assets : « {} »)",
                self.asset_root.display()
            )
        })?;
        self.by_path.insert(path.to_owned(), id);
        Ok(id)
    }
}

/// Contenu 3D d'une scène, prêt à dessiner.
pub struct Scene3d {
    /// Caméra de la scène (`None` : aucune entité `Camera3d`, cadrer automatiquement).
    pub camera: Option<Camera3d>,
    /// Soleil (celui par défaut si la scène n'a pas de `DirectionalLight`).
    pub light: DirectionalLight,
    /// Modèles à dessiner, dans l'ordre de la scène.
    pub instances: Vec<ModelInstance>,
    /// Animations demandées : (indice dans `instances`, clip, temps, boucle).
    pub animations: Vec<(usize, String, f32, bool)>,
    /// Entité de chaque instance (même ordre que `instances`).
    pub entities: Vec<bevy_ecs::entity::Entity>,
    /// Boîte englobante des personnages passés au chemin foule (cadrage automatique).
    pub crowd_bounds: Option<(Vec3, Vec3)>,
}

impl Scene3d {
    /// Résout les noms de clips des `Animator` et pose les instances.
    ///
    /// # Errors
    /// Clip inconnu ou modèle sans squelette (message avec les clips existants). Les autres
    /// animations sont quand même appliquées.
    pub fn apply_animations(&mut self, renderer: &Renderer3d) -> Result<()> {
        let mut errors = Vec::new();
        for (index, clip, time, looping) in &self.animations {
            let Some(instance) = self.instances.get_mut(*index) else {
                continue;
            };
            match renderer.clip_index(instance.model, clip) {
                Ok(clip) => {
                    instance.pose = Some(AnimationPose {
                        clip: Some(clip),
                        time: *time,
                        looping: *looping,
                    });
                }
                Err(err) => errors.push(err.to_string()),
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            anyhow::bail!("Animator : {}", errors.join(" ; "))
        }
    }

    /// Boîte englobante des instances et des personnages de foule.
    #[must_use]
    pub fn bounds(&self, renderer: &Renderer3d) -> Option<(Vec3, Vec3)> {
        let classic = renderer.scene_bounds(&self.instances);
        match (classic, self.crowd_bounds) {
            (Some((a, b)), Some((c, d))) => Some((a.min(c), b.max(d))),
            (one, other) => one.or(other),
        }
    }

    /// Caméra de la scène, ou caméra qui cadre toutes les instances.
    #[must_use]
    pub fn camera_or_framing(&self, renderer: &Renderer3d, aspect: f32) -> Camera3d {
        self.camera.unwrap_or_else(|| {
            let (min, max) = self
                .bounds(renderer)
                .unwrap_or((Vec3::splat(-5.0), Vec3::splat(5.0)));
            Camera3d::framing(min, max, Vec3::new(0.9, 0.75, 1.3), aspect)
        })
    }
}

/// `true` si la scène contient au moins un `Model3d` ou une `Camera3d` : elle s'affiche en 3D.
#[must_use]
pub fn has_3d(world: &mut World) -> bool {
    world
        .query_filtered::<(), bevy_ecs::query::Or<(
            bevy_ecs::query::With<Model3d>,
            bevy_ecs::query::With<se_ecs::Camera3d>,
        )>>()
        .iter(world)
        .next()
        .is_some()
}

/// Rassemble caméra, lumière et modèles (positions interpolées avec `alpha`).
///
/// # Errors
/// Modèle `.glb` introuvable ou invalide.
pub fn collect_3d<E>(
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    load: &mut impl FnMut(&Path) -> Result<ModelId, E>,
) -> Result<Scene3d>
where
    E: std::error::Error + Send + Sync + 'static,
{
    let mut scene = Scene3d {
        camera: None,
        light: DirectionalLight::default(),
        instances: Vec::new(),
        animations: Vec::new(),
        entities: Vec::new(),
        crowd_bounds: None,
    };
    let step = world
        .get_resource::<se_core::FixedStep>()
        .map_or(0.05, |s| s.0);
    let mut light_found = false;
    for entity in scene_entities(world, registry) {
        let Ok(entity_ref) = world.get_entity(entity) else {
            continue;
        };
        let transform = interpolated_transform3d(&entity_ref, alpha).unwrap_or_default();
        if let Some(model) = entity_ref.get::<Model3d>() {
            let id = models.get_or_load(&model.model, load)?;
            scene.instances.push(ModelInstance {
                model: id,
                transform: transform.matrix(),
                tint: model.tint,
                pose: None,
                joints: None,
            });
            scene.entities.push(entity);
            if let Some(animator) = entity_ref.get::<Animator>() {
                // Temps interpolé entre deux ticks, comme les positions.
                let time = animator.time + alpha.clamp(0.0, 1.0) * step * animator.speed;
                scene.animations.push((
                    scene.instances.len() - 1,
                    animator.clip.clone(),
                    time,
                    animator.looping,
                ));
            }
        }
        if scene.camera.is_none()
            && let Some(camera) = entity_ref.get::<se_ecs::Camera3d>()
        {
            scene.camera = Some(to_render_camera(&transform, camera));
        }
        if !light_found && let Some(light) = entity_ref.get::<se_ecs::DirectionalLight>() {
            light_found = true;
            scene.light = DirectionalLight {
                direction: light.direction,
                color: Vec3::from(light.color),
                intensity: light.intensity,
                ambient: Vec3::from(light.ambient),
                shadows: light.shadows,
            };
        }
    }
    Ok(scene)
}

fn to_render_camera(transform: &Transform3d, camera: &se_ecs::Camera3d) -> Camera3d {
    let target = camera
        .target
        .unwrap_or_else(|| transform.translation + transform.forward());
    Camera3d {
        position: transform.translation,
        target,
        up: Vec3::Y,
        fov_y: camera.fov.to_radians(),
        near: camera.near,
        far: camera.far,
    }
}

/// Charge un `.glb` dans le moteur 3D d'une fenêtre.
fn window_loader(
    renderer: &mut WindowRenderer,
) -> impl FnMut(&Path) -> Result<ModelId, se_render::RenderError> + '_ {
    |path| ModelData::from_glb_file(path).and_then(|model| renderer.load_model(&model))
}

/// Dessine la scène 3D du monde dans la fenêtre.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn render_window(
    renderer: &mut WindowRenderer,
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
) -> Result<(FrameStatus, usize)> {
    let mut scene = collect_3d(world, registry, alpha, models, &mut window_loader(renderer))?;
    let agents = {
        let (gpu, three) = renderer.gpu_and_3d()?;
        models.crowd.extract(&mut scene, world, gpu, three)
    };
    // Clip inconnu : pose de repos à l'écran ; l'erreur détaillée remonte par la capture MCP.
    let _ = scene.apply_animations(renderer.renderer_3d()?);
    let (w, h) = renderer.size();
    let aspect = w.max(1) as f32 / h.max(1) as f32;
    let camera = scene.camera_or_framing(renderer.renderer_3d()?, aspect);
    let frame = se_render::Frame3d {
        light: scene.light,
        crowd: &agents,
        ..se_render::Frame3d::new(camera, &scene.instances)
    };
    let status = renderer.render_3d(&frame)?;
    if !agents.is_empty() {
        let stats = models.crowd.stats(renderer.renderer_3d()?, None);
        world.insert_resource(stats);
    }
    Ok((status, scene.instances.len() + agents.len()))
}

/// Rend la scène 3D du monde hors écran (capture MCP).
///
/// `eye` / `look_at` remplacent la caméra de la scène sans la modifier (point de vue libre
/// de l'IA) ; sans `look_at`, l'œil regarde le centre de la scène.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn render_offscreen(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    view: (Option<Vec3>, Option<Vec3>),
) -> Result<se_render::ImageData> {
    offscreen_frame(renderer, size, engine, models, view, |r, f| r.render_3d(f))
}

/// Comme [`render_offscreen`], mais soumet l'image sans relire les pixels (mesures de
/// performance, exemple `crowd --offscreen --bench`).
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn draw_offscreen(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
) -> Result<()> {
    offscreen_frame(renderer, size, engine, models, (None, None), |r, f| {
        r.draw_3d(f)
    })
}

fn offscreen_frame<T>(
    renderer: &mut OffscreenRenderer,
    size: (u32, u32),
    engine: &mut se_core::Engine,
    models: &mut SceneModels,
    (eye, look_at): (Option<Vec3>, Option<Vec3>),
    render: impl FnOnce(
        &mut OffscreenRenderer,
        &se_render::Frame3d<'_>,
    ) -> Result<T, se_render::RenderError>,
) -> Result<T> {
    let alpha = engine.alpha();
    let mut load =
        |path: &Path| ModelData::from_glb_file(path).and_then(|model| renderer.load_model(&model));
    let mut scene = collect_3d(
        &mut engine.world,
        &engine.registry,
        alpha,
        models,
        &mut load,
    )?;
    let agents = {
        let (gpu, three) = renderer.gpu_and_3d()?;
        models.crowd.extract(&mut scene, &engine.world, gpu, three)
    };
    scene.apply_animations(renderer.renderer_3d()?)?;
    let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
    let three = renderer.renderer_3d()?;
    let mut camera = scene.camera_or_framing(three, aspect);
    if let Some(eye) = eye {
        let target = look_at.unwrap_or_else(|| {
            scene
                .bounds(three)
                .map_or(Vec3::ZERO, |(min, max)| (min + max) * 0.5)
        });
        camera = Camera3d {
            far: camera.far.max(eye.distance(target) * 4.0),
            near: 0.1,
            ..Camera3d::look_at(eye, target)
        };
    }
    let frame = se_render::Frame3d {
        light: scene.light,
        crowd: &agents,
        ..se_render::Frame3d::new(camera, &scene.instances)
    };
    let image = render(renderer, &frame)?;
    if !agents.is_empty() {
        let stats = models.crowd.stats(renderer.renderer_3d()?, None);
        engine.world.insert_resource(stats);
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn camera_looks_forward_without_target() {
        let transform = Transform3d {
            translation: Vec3::new(0.0, 2.0, 5.0),
            rotation: Vec3::new(0.0, 90.0, 0.0),
            ..Transform3d::IDENTITY
        };
        let cam = to_render_camera(&transform, &se_ecs::Camera3d::default());
        assert!((cam.target - Vec3::new(-1.0, 2.0, 5.0)).length() < 1e-5);
        assert!((cam.fov_y - 50f32.to_radians()).abs() < 1e-6);
    }

    #[test]
    fn scene_with_model_is_3d_and_models_load_once() {
        let registry = ComponentRegistry::with_base_components();
        let mut world = World::new();
        assert!(!has_3d(&mut world));
        world.spawn((Model3d::new("a.glb"), Transform3d::from_xyz(1.0, 0.0, 0.0)));
        world.spawn(Model3d::new("a.glb"));
        assert!(has_3d(&mut world));
        let mut models = SceneModels::new("/assets");
        let mut calls = 0;
        let mut load = |_: &Path| -> Result<ModelId, std::io::Error> {
            calls += 1;
            Ok(ModelId(3))
        };
        let scene = collect_3d(&mut world, &registry, 1.0, &mut models, &mut load).unwrap();
        assert_eq!(scene.instances.len(), 2);
        assert!(scene.camera.is_none());
        assert_eq!(calls, 1);
    }
}
