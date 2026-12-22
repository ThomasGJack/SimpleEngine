//! Rendu de la scène 3D dans une texture quelconque (phase 108) : la vue 3D de l'éditeur.
//!
//! Même chemin que la fenêtre du jeu ([`crate::view3d::render_window`]), avec un
//! [`Renderer3d`] et un [`GpuContext`] fournis par l'appelant et une caméra libre.

use std::path::Path;

use anyhow::Result;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Mat4, Vec3};
use se_ecs::ComponentRegistry;
use se_render::{
    Camera3d, FieldId, FieldSettings, GpuContext, ModelData, RenderError, Renderer3d,
    ScatterInstance, ShaderId,
};

use crate::effects3d::ShaderHost;
use crate::view3d::{
    FieldHost, SceneModels, collect_3d, load_model_data, prepare_post, publish_lueur,
    resolve_shaders, sync_fields, sync_maille,
};

/// Moteur 3D emprunté, avec le GPU qui va avec.
struct Host<'a> {
    gpu: &'a GpuContext,
    three: &'a mut Renderer3d,
}

impl FieldHost for Host<'_> {
    fn add_field(
        &mut self,
        model: &ModelData,
        instances: Vec<ScatterInstance>,
        settings: FieldSettings,
    ) -> Result<FieldId, RenderError> {
        self.three.add_field(self.gpu, model, instances, settings)
    }
    fn remove_field(&mut self, id: FieldId) {
        self.three.massive_mut().remove_field(id);
    }
    fn maille_supported(&mut self) -> bool {
        self.three.maille().is_supported()
    }
}

impl ShaderHost for Host<'_> {
    fn set_material_shader(&mut self, name: &str, source: &str) -> Result<ShaderId, RenderError> {
        self.three.set_material_shader(self.gpu, name, source)
    }
}

/// Boîte d'un modèle affiché, pour la sélection à la souris.
#[derive(Debug, Clone, Copy)]
pub struct ModelBox {
    /// Entité.
    pub entity: Entity,
    /// Repère du modèle vers celui de l'image ([`DrawnView::origin`]).
    pub transform: Mat4,
    /// Coin minimal, dans le repère du modèle.
    pub min: Vec3,
    /// Coin maximal, dans le repère du modèle.
    pub max: Vec3,
}

impl ModelBox {
    /// Les huit coins dans le monde (bit 0 : x, bit 1 : y, bit 2 : z).
    #[must_use]
    pub fn corners(&self) -> [Vec3; 8] {
        std::array::from_fn(|i| {
            let pick = |bit: usize, a: f32, b: f32| if i & bit == 0 { a } else { b };
            self.transform.transform_point3(Vec3::new(
                pick(1, self.min.x, self.max.x),
                pick(2, self.min.y, self.max.y),
                pick(4, self.min.z, self.max.z),
            ))
        })
    }

    /// Distance le long du rayon `origin + t × direction`, `None` s'il passe à côté.
    #[must_use]
    pub fn hit(&self, origin: Vec3, direction: Vec3) -> Option<f32> {
        let inverse = self.transform.inverse();
        if !inverse.is_finite() {
            return None;
        }
        let (o, d) = (
            inverse.transform_point3(origin),
            inverse.transform_vector3(direction),
        );
        let (mut near, mut far) = (0.0_f32, f32::INFINITY);
        for axis in 0..3 {
            if d[axis].abs() < 1e-9 {
                if o[axis] < self.min[axis] || o[axis] > self.max[axis] {
                    return None;
                }
                continue;
            }
            let (a, b) = (
                (self.min[axis] - o[axis]) / d[axis],
                (self.max[axis] - o[axis]) / d[axis],
            );
            near = near.max(a.min(b));
            far = far.min(a.max(b));
        }
        (near <= far).then_some(near)
    }
}

/// Image 3D dessinée : la caméra utilisée et les modèles visibles.
#[derive(Debug, Clone)]
pub struct DrawnView {
    /// Phase 113 : point du monde d'où sont mesurés la caméra et les modèles.
    pub origin: DVec3,
    /// Caméra de l'image.
    pub camera: Camera3d,
    /// Un élément par modèle, dans l'ordre de la scène.
    pub boxes: Vec<ModelBox>,
}

/// Où et comment dessiner.
pub struct TextureTarget<'a> {
    /// GPU partagé.
    pub gpu: &'a GpuContext,
    /// Moteur 3D créé pour le format de `view`.
    pub three: &'a mut Renderer3d,
    /// Commandes de l'image.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Texture visée.
    pub view: &'a wgpu::TextureView,
    /// Taille en pixels.
    pub size: (u32, u32),
}

/// Dessine la scène 3D du monde dans une texture. `choose` reçoit la caméra de la scène (ou
/// un cadrage de l'ensemble s'il n'y en a pas) et l'origine d'où elle est mesurée, et rend celle
/// à utiliser. `eye` : position de l'œil dans le monde, `None` pour la caméra de la scène.
///
/// # Errors
/// Modèle introuvable, erreur GPU.
pub fn render_texture(
    target: TextureTarget<'_>,
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    dt: f32,
    (eye, choose): (Option<DVec3>, impl FnOnce(Camera3d, DVec3) -> Camera3d),
) -> Result<DrawnView> {
    let TextureTarget {
        gpu,
        three,
        encoder,
        view,
        size,
    } = target;
    models.follow_eye(world, alpha, eye);
    let origin = models.origin();
    sync_fields(world, models, &mut Host { gpu, three })?;
    models.preload(world, |model| three.load_model(gpu, model));
    sync_maille(world, models, gpu, three)?;
    let mut load =
        |path: &Path| load_model_data(path).and_then(|model| three.load_model(gpu, &model));
    let mut scene = collect_3d(world, registry, alpha, models, &mut load)?;
    models
        .rubble
        .extract(&mut scene, world, (gpu, &mut *three), alpha)?;
    let agents = models.crowd.extract(&mut scene, world, gpu, three);
    for error in resolve_shaders(&mut scene, models, &mut Host { gpu, three }) {
        eprintln!("[rendu] {error}");
    }
    // Clip inconnu : pose de repos, comme dans la fenêtre du jeu.
    let _ = scene.apply_animations(three);
    scene.simulate_cloth(world, gpu, three);
    let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
    let camera = choose(scene.camera_or_framing(three, aspect), origin);
    let post = prepare_post(
        world,
        gpu,
        three,
        &models.asset_root,
        (scene.settings.as_ref(), scene.quality.as_ref()),
    );
    scene.gather_solids(world, three);
    let instances = scene.all_instances(camera.position);
    let movers = scene.movers();
    let frame = se_render::Frame3d {
        light: scene.light,
        post,
        dt,
        continuous: true,
        joint_palette: &scene.joint_palette,
        morph_weights: &scene.morph_weights,
        sky: scene.sky,
        water: &scene.water,
        tanks: &scene.tanks,
        grass: &scene.grass,
        crowd: &agents,
        movers: &movers,
        point_lights: &scene.point_lights,
        reflection_probe: scene.reflection_probe,
        time: scene.time
            + alpha.clamp(0.0, 1.0)
                * world
                    .get_resource::<se_core::FixedStep>()
                    .map_or(0.0, |s| s.0),
        particles: &scene.particles,
        volumes: &scene.volumes,
        obstacles: &scene.obstacles,
        grounds: &scene.grounds,
        decals: &scene.decals,
        style: scene.style,
        upscaling: models.upscaling_for(scene.quality.as_ref()),
        origin,
        ..se_render::Frame3d::new(camera, &instances)
    };
    three.draw(gpu, encoder, view, size, &frame)?;
    publish_lueur(world, gpu, three);
    let boxes = scene
        .entities
        .iter()
        .zip(&scene.instances)
        .filter_map(|(entity, instance)| {
            let (min, max) = three.model_bounds(instance.model)?;
            Some(ModelBox {
                entity: *entity,
                transform: instance.transform,
                min,
                max,
            })
        })
        .collect();
    Ok(DrawnView {
        origin,
        camera,
        boxes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_hits_the_turned_box_only() {
        let model = ModelBox {
            entity: Entity::PLACEHOLDER,
            transform: Mat4::from_translation(Vec3::new(5.0, 0.0, 0.0))
                * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_4)
                * Mat4::from_scale(Vec3::splat(2.0)),
            min: Vec3::splat(-0.5),
            max: Vec3::splat(0.5),
        };
        let t = model.hit(Vec3::ZERO, Vec3::X).unwrap();
        assert!((t - (5.0 - 2f32.sqrt())).abs() < 1e-4, "{t}");
        assert!(model.hit(Vec3::ZERO, Vec3::NEG_X).is_none());
        assert!(model.hit(Vec3::new(0.0, 1.1, 0.0), Vec3::X).is_none());
        assert_eq!(model.corners().len(), 8);
    }
}
