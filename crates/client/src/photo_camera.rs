//! Phase 210 : applique l'appareil photo de la scène ([`PhotoCamera`]) à la caméra et aux réglages
//! d'une image.

use glam::Vec3;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Name, PhotoCamera, PhotoRequest, PhotoResult};
use se_render::{Camera3d, GpuContext, PostSettings, Renderer3d};

use crate::view3d::Scene3d;

/// Appareil de l'image : celui de la capture demandée, sinon celui de la caméra de la scène
/// (`own` : l'image est vue par elle).
pub(crate) fn chosen(world: &World, scene: &Scene3d, own: bool) -> Option<PhotoCamera> {
    world
        .get_resource::<PhotoRequest>()
        .map(|r| r.camera.clone())
        .or_else(|| scene.photo.clone().filter(|_| own))
        .filter(|c| c.enabled)
}

/// Donne à `camera` le champ de la focale, et à `post` l'appareil photo.
pub(crate) fn apply(
    world: &mut World,
    three: &Renderer3d,
    scene: &Scene3d,
    photo: &PhotoCamera,
    (camera, aspect): (&mut Camera3d, f32),
    post: &mut PostSettings,
) {
    let fov = photo.fov_for(camera.fov_y.to_degrees(), aspect);
    camera.fov_y = fov.to_radians();
    let Some(mut physical) = se_look::physical_camera(photo, aspect) else {
        return;
    };
    let subject = if photo.focus_on.is_empty() {
        None
    } else {
        subject(world, three, scene, &photo.focus_on)
    };
    if let Some(subject) = &subject
        && world
            .get_resource::<PhotoRequest>()
            .is_some_and(|r| r.frame)
    {
        subject.frame(camera);
    }
    if let (None, Some(Subject { at, .. })) = (photo.focus, subject) {
        // La carte graphique vise la surface du sujet, au pixel près ; hors de l'image, sa
        // distance suffit.
        let seen = camera.view_projection(aspect).project_point3(at);
        let away =
            (at - camera.position).dot((camera.target - camera.position).normalize_or_zero());
        if away > camera.near && seen.x.abs() < 0.98 && seen.y.abs() < 0.98 {
            physical.focus_at = [seen.x * 0.5 + 0.5, 0.5 - seen.y * 0.5];
        } else if away > camera.near {
            physical.focus = Some(away);
        }
    }
    let access = crate::accessibility::current(world);
    if access.reduced_motion {
        physical.motion_blur = false;
        physical.breathing = 0.0;
    }
    if access.clear_image {
        physical = physical.clean();
    }
    post.camera = Some(physical);
}

/// Objet photographié.
struct Subject {
    /// Point à garder net : le visage pour ce qui est debout, sinon le milieu.
    at: Vec3,
    /// Avant de l'objet.
    ahead: Vec3,
    /// Hauteur à montrer (m) : un buste, ou l'objet entier.
    shown: f32,
}

impl Subject {
    /// Place la caméra devant l'objet, de trois quarts, à la distance qui le cadre.
    fn frame(&self, camera: &mut Camera3d) {
        let flat = Vec3::new(self.ahead.x, 0.0, self.ahead.z).normalize_or(Vec3::NEG_Z);
        let side = glam::Quat::from_rotation_y(0.35) * flat;
        let away = self.shown * 0.5 / (camera.fov_y * 0.5).tan();
        // Le visage au tiers haut de l'image.
        let target = self.at - Vec3::Y * self.shown * 0.12;
        *camera = Camera3d {
            position: target + side * away.max(0.3),
            target,
            up: Vec3::Y,
            near: 0.05,
            ..*camera
        };
    }
}

fn subject(world: &mut World, three: &Renderer3d, scene: &Scene3d, name: &str) -> Option<Subject> {
    let entity = world
        .query::<(Entity, &Name)>()
        .iter(world)
        .find(|(_, n)| n.0 == name)
        .map(|(e, _)| e)?;
    let parts = se_ecs::descendants_of(world, entity);
    let drawn: Vec<_> = (scene.instances.iter().zip(&scene.entities))
        .filter(|(_, e)| **e == entity || parts.contains(e))
        .map(|(i, _)| i.clone())
        .collect();
    let place = world.get::<se_ecs::Transform3d>(entity)?;
    let ahead = place.forward();
    if let Some((min, max)) = three.scene_bounds(&drawn) {
        let size = max - min;
        let standing = size.y > 1.5 * size.x.max(size.z);
        let height = if standing { 0.92 } else { 0.5 };
        let at = (min + max) * 0.5;
        return Some(Subject {
            at: at.with_y(min.y + size.y * height),
            ahead,
            shown: if standing {
                size.y * 0.5
            } else {
                size.length() * 1.1
            },
        });
    }
    Some(Subject {
        at: (place.position() - scene.origin).as_vec3(),
        ahead,
        shown: 1.0,
    })
}

/// Garde dans le monde les réglages utilisés pour l'image qui vient d'être dessinée.
pub(crate) fn publish(world: &mut World, gpu: &GpuContext, three: &Renderer3d) {
    world.remove_resource::<PhotoRequest>();
    match three.camera_reading(gpu) {
        Some(reading) => world.insert_resource(PhotoResult(se_look::photo_reading(&reading))),
        None => {
            world.remove_resource::<PhotoResult>();
        }
    }
}
