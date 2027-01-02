//! Rendu de la scène 3D dans une texture quelconque (phase 108) : la vue 3D de l'éditeur.
//!
//! Même chemin que la fenêtre du jeu ([`crate::view3d::render_window`]), avec un
//! [`Renderer3d`] et un [`GpuContext`] fournis par l'appelant et une caméra libre.

use std::path::Path;

use anyhow::Result;
use glam::{DVec3, Mat4, Vec3};
use se_ecs::ComponentRegistry;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_render::{
    Camera3d, FieldId, FieldSettings, GpuContext, ModelData, RenderError, Renderer3d,
    ScatterInstance, ShaderId,
};

use crate::effects3d::ShaderHost;
use crate::view3d::{
    self, FieldHost, FrameSettings, SceneModels, collect_3d, load_scene_model, prepare_post,
    publish_lueur, resolve_shaders, sync_fields, sync_maille, sync_plants,
};

/// Temps donné à l'envoi des modèles lus à côté, par image de l'éditeur : il n'a pas la cadence
/// d'un jeu à tenir, et la scène se remplit plus vite.
const ARRIVAL_TIME: std::time::Duration = std::time::Duration::from_millis(8);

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
    fn gpu_and_massive(
        &mut self,
    ) -> Result<(&GpuContext, &mut se_render::MassiveRenderer), RenderError> {
        Ok((self.gpu, self.three.massive_mut()))
    }
    fn massive(&mut self) -> Option<&mut se_render::MassiveRenderer> {
        Some(self.three.massive_mut())
    }
    fn maille_supported(&mut self) -> bool {
        self.three.maille().is_supported()
    }
}

impl ShaderHost for Host<'_> {
    fn set_material_shader(&mut self, name: &str, source: &str) -> Result<ShaderId, RenderError> {
        self.three.set_material_shader(self.gpu, name, source)
    }

    fn gpu_and_3d(
        &mut self,
    ) -> Result<(&se_render::GpuContext, &mut se_render::Renderer3d), RenderError> {
        Ok((self.gpu, self.three))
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

/// Boîtes des modèles d'une image.
#[derive(Debug, Clone)]
pub enum Boxes {
    /// Les mêmes qu'à l'image `known`.
    Same,
    /// Celles de l'image `known`, sauf la position des modèles donnés par leur place.
    Moved(Vec<(u32, Mat4)>),
    /// Un élément par modèle, dans l'ordre de la scène.
    All(Vec<ModelBox>),
}

/// Image 3D dessinée : la caméra utilisée et les modèles visibles.
#[derive(Debug, Clone)]
pub struct DrawnView {
    /// Phase 113 : point du monde d'où sont mesurés la caméra et les modèles.
    pub origin: DVec3,
    /// Caméra de l'image.
    pub camera: Camera3d,
    /// Boîtes des modèles.
    pub boxes: Boxes,
    /// À redonner à l'image suivante ([`TextureTarget::known`]).
    pub revision: Option<u64>,
}

/// Où et comment dessiner.
pub struct TextureTarget<'a> {
    /// GPU partagé.
    pub gpu: &'a GpuContext,
    /// Moteur 3D créé pour le format de `view`.
    pub three: &'a mut Renderer3d,
    /// Moteur de sprites du même format, pour les écrans posés dans la scène.
    pub sprites: &'a mut se_render::SpriteRenderer,
    /// Commandes de l'image.
    pub encoder: &'a mut wgpu::CommandEncoder,
    /// Texture visée.
    pub view: &'a wgpu::TextureView,
    /// Taille en pixels.
    pub size: (u32, u32),
    /// Une partie est en cours : les modèles qui manquent se lisent sans prendre tous les cœurs.
    pub playing: bool,
    /// Montre le tri d'une autre caméra au lieu de la scène telle quelle.
    pub sort: Option<&'a mut crate::sort_view::SortView>,
    /// [`DrawnView::revision`] des boîtes que l'appelant a encore ; `None` : aucune.
    pub known: Option<u64>,
}

/// Ce qu'une image montre, lu dans le monde et prêt à dessiner.
struct Gathered {
    scene: view3d::Scene3d,
    agents: Vec<se_render::CrowdAgent>,
    movers: Vec<se_render::Mover>,
    panels: Vec<Vec<se_render::Panel3d>>,
    camera: Camera3d,
    settings: FrameSettings,
    origin: DVec3,
}

/// Moteurs et réglages que demande [`gather`].
struct Around<'a> {
    gpu: &'a GpuContext,
    three: &'a mut Renderer3d,
    sprites: &'a mut se_render::SpriteRenderer,
    size: (u32, u32),
    playing: bool,
}

/// Première image d'une vue, à dessiner hors écran sur un autre fil avant de montrer la scène :
/// ciel, nuages, eau et effets se compilent sans arrêter la fenêtre.
pub struct FirstLook(view3d::WindowFrame);

impl FirstLook {
    /// Lit la scène de `world` sans la dessiner. Paramètres : voir [`render_texture`].
    ///
    /// # Errors
    /// Modèle introuvable, erreur GPU.
    pub fn new(
        (gpu, three): (&GpuContext, &mut Renderer3d),
        sprites: &mut se_render::SpriteRenderer,
        size: (u32, u32),
        world: &mut World,
        registry: &ComponentRegistry,
        models: &mut SceneModels,
        (eye, choose): (
            Option<DVec3>,
            impl FnOnce(&dyn Fn() -> Camera3d, DVec3) -> Camera3d,
        ),
    ) -> Result<Self> {
        let around = Around {
            gpu,
            three,
            sprites,
            size,
            playing: false,
        };
        let seen = gather(around, world, registry, 1.0, models, 0.05, (eye, choose))?;
        Ok(Self(view3d::WindowFrame::of(
            seen.scene,
            (seen.agents, seen.movers),
            seen.camera,
            seen.panels,
            seen.settings,
        )))
    }

    /// Compile ce que l'image montre, la dessine hors écran et attend le GPU.
    ///
    /// # Errors
    /// Erreur GPU.
    pub fn draw(
        &self,
        gpu: &GpuContext,
        three: &mut Renderer3d,
        size: (u32, u32),
    ) -> Result<(), RenderError> {
        self.0.warm_up(gpu, three, size, || {}).map(|_| ())
    }
}

/// Dessine la scène 3D du monde dans une texture. `choose` reçoit de quoi calculer la caméra de
/// la scène (ou un cadrage de l'ensemble s'il n'y en a pas, plus long) et l'origine d'où elle est
/// mesurée, et rend celle à utiliser. `eye` : position de l'œil dans le monde, `None` pour la
/// caméra de la scène.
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
    (eye, choose): (
        Option<DVec3>,
        impl FnOnce(&dyn Fn() -> Camera3d, DVec3) -> Camera3d,
    ),
) -> Result<DrawnView> {
    let TextureTarget {
        gpu,
        three,
        sprites,
        encoder,
        view,
        size,
        playing,
        sort,
        known,
    } = target;
    let around = Around {
        gpu,
        three,
        sprites,
        size,
        playing,
    };
    let Gathered {
        scene,
        agents,
        mut movers,
        panels,
        camera,
        mut settings,
        origin,
    } = gather(around, world, registry, alpha, models, dt, (eye, choose))?;
    // La vue de l'éditeur a sa propre caméra : jamais d'écran partagé.
    let views = [(se_render::ViewRect::FULL, camera)];
    let mut instances = scene.view_instances(&views);
    three.massive_mut().watched = None;
    if let (Some(sort), Some(instances)) = (sort, instances.first_mut()) {
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        sort.apply(
            (gpu, &mut *three, &mut models.field_beam),
            (origin, size),
            |three| scene.camera_or_framing(three, aspect),
            (instances, &mut movers),
            &mut settings.post,
        )?;
    }
    for frame in &scene.frames(&views, &instances, (&agents, &movers), &panels, &settings) {
        three.draw(gpu, encoder, view, size, frame)?;
    }
    publish_lueur(world, gpu, three);
    // Le choix à la souris lit une boîte par place.
    models.refuse_holes();
    let revision = models.only_models(&scene).then(|| models.model_revision());
    drop(instances);
    let moved = revision.and_then(|_| models.moved_since(known));
    let kept = if revision.is_some() && revision == known {
        Some(Boxes::Same)
    } else {
        moved.map(|places| {
            Boxes::Moved(
                places
                    .iter()
                    .filter_map(|i| Some((*i, scene.instances.get(*i as usize)?.transform)))
                    .collect(),
            )
        })
    };
    if let Some(boxes) = kept {
        models.recycle(scene);
        return Ok(DrawnView {
            origin,
            camera,
            boxes,
            revision,
        });
    }
    let boxes: Vec<ModelBox> = scene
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
    // Un modèle vide n'a pas de boîte : les places ne correspondraient plus.
    let revision = revision.filter(|_| boxes.len() == scene.entities.len());
    models.recycle(scene);
    Ok(DrawnView {
        origin,
        camera,
        boxes: Boxes::All(boxes),
        revision,
    })
}

/// Lit dans le monde ce que l'image montre, et envoie au GPU ce qui lui manque.
fn gather(
    Around {
        gpu,
        three,
        sprites,
        size,
        playing,
    }: Around<'_>,
    world: &mut World,
    registry: &ComponentRegistry,
    alpha: f32,
    models: &mut SceneModels,
    dt: f32,
    (eye, choose): (
        Option<DVec3>,
        impl FnOnce(&dyn Fn() -> Camera3d, DVec3) -> Camera3d,
    ),
) -> Result<Gathered> {
    models.follow_eye(world, alpha, eye);
    let origin = models.origin();
    sync_fields(world, models, &mut Host { gpu, three })?;
    sync_plants(world, models, &mut Host { gpu, three }, Some(dt))?;
    if models.is_beside() {
        let send = |model: &_, prep| Ok(three.load_prepared_model(gpu, model, prep)?);
        models.receive(world, send, ARRIVAL_TIME, !playing)?;
    } else {
        models.preload(world, |model| three.load_model(gpu, model));
    }
    sync_maille(world, models, gpu, three)?;
    let mut load =
        |path: &Path| load_scene_model(path).and_then(|model| three.load_model(gpu, &model));
    let mut scene = collect_3d(world, registry, alpha, models, &mut load)?;
    models
        .rubble
        .extract(&mut scene.rubble(), world, (gpu, &mut *three), alpha)?;
    let near = eye.map(|e| (e - origin).as_vec3());
    let look = crate::damage_view::Look::of(&scene, near, alpha, false);
    models.dress_cars(&mut scene, world, (gpu, &mut *three), look);
    models
        .collisions
        .extract(&mut scene, world, (gpu, &mut *three), (near, alpha))?;
    models
        .wheels
        .extract(&mut scene, world, (gpu, &mut *three), alpha)?;
    let agents = models.crowd.extract(&mut scene, world, gpu, three);
    for error in resolve_shaders(&mut scene, models, &mut Host { gpu, three }) {
        eprintln!("[rendu] {error}");
    }
    // Clip inconnu : pose de repos, comme dans la fenêtre du jeu.
    let _ = scene.apply_animations(three);
    scene.dress_people(world, gpu, three, false);
    let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
    let mut camera = choose(&|| scene.camera_or_framing(three, aspect), origin);
    let look = crate::view3d::Look {
        asset_root: &models.asset_root,
        camera,
        height: size.1,
        capture: false,
    };
    scene.simulate_cloth(world, gpu, three, look);
    scene.map_wind(world, camera.position);
    let mut post = prepare_post(
        world,
        gpu,
        three,
        &models.asset_root,
        (scene.settings.as_ref(), scene.quality.as_ref()),
        size,
    );
    // Phase 210 : la caméra libre de l'éditeur reste nette ; celle du jeu a son appareil photo.
    if scene.camera == Some(camera)
        && let Some(photo) = crate::photo_camera::chosen(world, &scene, true)
    {
        let lens = (&mut camera, aspect);
        crate::photo_camera::apply(world, three, &scene, &photo, lens, &mut post);
    }
    crate::detail_budget::follow(world, &mut post, three.profile());
    sprites.color_matrix = crate::accessibility::color_matrix(world);
    crate::world_panels::sync(world, registry, &models.asset_root);
    let mut target = crate::world_panels::TexturePanels {
        gpu,
        three,
        sprites,
    };
    let mut panels = models.panels.prepare(
        world,
        &models.asset_root,
        &mut target,
        (&[camera], origin, alpha),
    );
    models.part_labels.add(
        &scene.part_labels,
        world,
        &models.asset_root,
        &mut target,
        (&[camera], &mut panels),
    );
    scene.gather_solids(world, three);
    let ahead = alpha.clamp(0.0, 1.0)
        * world
            .get_resource::<se_core::FixedStep>()
            .map_or(0.0, |s| s.0);
    scene.look_up((world, models), &camera, (alpha, ahead, true));
    view3d::watch_liquids(world, &[camera], origin, size);
    let movers = scene.movers();
    models
        .flesh
        .read(&mut scene, world, (gpu, &mut *three), (&[camera], size, dt))?;
    scene.advance_flesh(dt, false);
    scene.flesh.upload(gpu, three)?;
    let settings = FrameSettings {
        post,
        dt,
        continuous: true,
        ahead,
        upscaling: models.upscaling_for(scene.quality.as_ref()),
    };
    Ok(Gathered {
        scene,
        agents,
        movers,
        panels,
        camera,
        settings,
        origin,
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
