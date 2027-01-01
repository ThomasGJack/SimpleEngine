//! Phase 135 : quelle entité est sous le curseur ? Sert au clic des scripts (`on_click`).
//!
//! En 2D, le sprite dessiné le plus en avant. En 3D, le premier collider rencontré par le
//! rayon qui part de la caméra : un objet cliquable a donc besoin d'un `Collider3d`.

use glam::{DVec3, Vec2, Vec3};
use se_command::{EntityId, Signal, Signals};
use se_core::scene_entities;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Sprite, Transform, Transform3d};
use se_physics::{Physics3d, RayQuery3d};

/// Portée d'un clic en 3D, en mètres.
const CLICK_RANGE: f32 = 1000.0;

/// Entité 2D dessinée sous `point` (coordonnées du monde), la plus en avant.
#[must_use]
pub fn pick_2d(world: &mut World, registry: &ComponentRegistry, point: Vec2) -> Option<EntityId> {
    let hit = |world: &World, e: Entity| {
        let sprite = world.get::<Sprite>(e)?;
        let t = world.get::<Transform>(e).copied().unwrap_or_default();
        let local = Vec2::from_angle(-t.rotation).rotate(point - t.translation);
        let half = (sprite.size * t.scale).abs() * 0.5;
        (local.x.abs() <= half.x && local.y.abs() <= half.y).then_some(())
    };
    // `scene_entities` suit l'ordre de dessin : le dernier est devant.
    scene_entities(world, registry)
        .into_iter()
        .rev()
        .find(|e| hit(world, *e).is_some())
        .and_then(|e| world.get::<EntityId>(e).copied())
}

/// Premier collider 3D touché par le rayon `origin` → `dir`.
#[must_use]
pub fn pick_3d(world: &World, origin: Vec3, dir: Vec3) -> Option<EntityId> {
    let hit = world
        .get_resource::<Physics3d>()?
        .cast_rays(&[RayQuery3d {
            origin,
            dir,
            max_distance: CLICK_RANGE,
        }])
        .into_iter()
        .next()??;
    world.get::<EntityId>(hit.entity).copied()
}

/// Rayon de la caméra 3D de la scène sous le pixel `cursor` d'une image de `size` pixels :
/// départ et direction unitaire. `None` sans caméra 3D.
#[must_use]
pub fn camera_ray(world: &mut World, cursor: Vec2, size: Vec2) -> Option<(Vec3, Vec3)> {
    let view = camera_view(world, cursor, size)?;
    Some((view.eye.as_vec3(), view.dir))
}

/// Caméra 3D de la scène et rayon sous un pixel, mesurés depuis l'œil : exacts aussi loin du
/// centre du monde.
#[derive(Debug, Clone, Copy)]
pub struct CameraView {
    /// Place de l'œil dans le monde.
    pub eye: DVec3,
    /// Caméra du rendu, mesurée depuis `eye`.
    pub camera: se_render::Camera3d,
    /// Direction unitaire du rayon.
    pub dir: Vec3,
}

/// Comme [`camera_ray`], avec la caméra d'où part le rayon.
#[must_use]
pub fn camera_view(world: &mut World, cursor: Vec2, size: Vec2) -> Option<CameraView> {
    let (eye, camera) = world
        .query::<(
            &Transform3d,
            Option<&se_core::ShownPose>,
            &se_ecs::Camera3d,
        )>()
        .iter(world)
        .next()
        .map(|(t, shown, c)| {
            // Le joueur vise ce que l'image lui montre.
            let t = shown.map_or(t, |s| &s.now);
            (
                t.position(),
                crate::view3d::to_render_camera(t, c, t.position()),
            )
        })?;
    let size = size.max(Vec2::ONE);
    let ndc = Vec2::new(cursor.x / size.x * 2.0 - 1.0, 1.0 - cursor.y / size.y * 2.0);
    let forward = (camera.target - camera.position).normalize_or(Vec3::NEG_Z);
    let right = forward.cross(camera.up).normalize_or(Vec3::X);
    let up = right.cross(forward);
    let half = (camera.fov_y * 0.5).tan();
    let dir = forward + right * (ndc.x * half * size.x / size.y) + up * (ndc.y * half);
    Some(CameraView {
        eye,
        camera,
        dir: dir.normalize(),
    })
}

/// Entité sous le pixel `cursor` d'une fenêtre de `size` pixels : caméra 3D de la scène s'il
/// y en a une, sinon caméra 2D `camera`.
#[must_use]
pub fn pick(
    world: &mut World,
    registry: &ComponentRegistry,
    camera: &se_render::Camera2d,
    cursor: Vec2,
    size: Vec2,
) -> Option<EntityId> {
    if let Some((origin, dir)) = camera_ray(world, cursor, size) {
        return pick_3d(world, origin, dir);
    }
    pick_2d(world, registry, camera.screen_to_world(cursor, size))
}

/// Point du monde 2D sous le pixel `cursor` : dans la vue du joueur qu'il survole si l'écran est
/// partagé, sinon par `camera`. `None` dans une scène 3D.
#[must_use]
pub fn point_2d(
    world: &mut World,
    camera: &se_render::Camera2d,
    cursor: Vec2,
    size: Vec2,
) -> Option<Vec2> {
    if crate::view3d::has_3d(world) {
        return None;
    }
    let size = size.max(Vec2::ONE);
    let views = crate::split_view::views_2d(world, 1.0);
    if views.is_empty() {
        return Some(camera.screen_to_world(cursor, size));
    }
    views.iter().find_map(|(view, camera)| {
        let r = view.rect;
        let part = Vec2::new(r.width, r.height) * size;
        let at = cursor - Vec2::new(r.x, r.y) * size;
        let inside = at.cmpge(Vec2::ZERO).all() && at.cmplt(part).all();
        inside.then(|| camera.screen_to_world(at, part))
    })
}

/// Donne aux scripts le point visé (`input.mouse_position`), avant les ticks d'une image.
pub fn aim(
    world: &mut World,
    camera: &se_render::Camera2d,
    cursor: Option<Vec2>,
    screen: Option<(u32, u32)>,
) {
    let point = cursor.zip(screen).and_then(|(cursor, (w, h))| {
        point_2d(world, camera, cursor, Vec2::new(w as f32, h as f32))
    });
    world.insert_resource(se_core::MousePoint(point.map(|p| p.to_array())));
}

/// Signale aux scripts un clic sur `target` (`on_click`). `by` : le joueur local, s'il n'y
/// en a qu'un dans le monde.
pub fn send_click(world: &mut World, target: EntityId, button: &str) {
    let mut players = world.query_filtered::<&EntityId, se_ecs::query::With<se_script::Player>>();
    let by = {
        let mut it = players.iter(world);
        it.next().copied().filter(|_| it.next().is_none())
    };
    world
        .get_resource_or_insert_with(Signals::default)
        .push(Signal::Click {
            target,
            button: button.to_owned(),
            by,
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use se_command::assign_ids;
    use se_core::Engine;
    use se_physics::{Collider3d, ColliderShape3d};

    #[test]
    fn front_sprite_wins_and_rotation_counts() {
        let mut engine = Engine::new(20.0).unwrap();
        let sprite = |w: f32, h: f32| {
            let mut s = Sprite::new("carre.png");
            s.size = Vec2::new(w, h);
            s
        };
        engine
            .world
            .spawn((EntityId(1), sprite(4.0, 4.0), Transform::default()));
        engine.world.spawn((
            EntityId(2),
            sprite(4.0, 0.2),
            Transform {
                rotation: std::f32::consts::FRAC_PI_2,
                ..Transform::default()
            },
        ));
        assign_ids(&mut engine.world, &engine.registry);
        let registry = engine.registry.clone();
        let cam = se_render::Camera2d::new(Vec2::ZERO, 10.0);
        let size = Vec2::new(1000.0, 1000.0);
        let mut at = |x, y| pick(&mut engine.world, &registry, &cam, Vec2::new(x, y), size);
        assert_eq!(at(500.0, 350.0), Some(EntityId(2)), "barre tournée, devant");
        assert_eq!(at(650.0, 500.0), Some(EntityId(1)));
        assert_eq!(at(950.0, 500.0), None);
    }

    #[test]
    fn ray_from_the_camera_hits_the_first_collider() {
        let mut engine = Engine::new(20.0).unwrap();
        se_physics::install_physics3d(&mut engine, se_physics::Physics3dConfig::default()).unwrap();
        for (id, x, z) in [(1, 0.0, 0.0), (2, 0.0, -5.0), (3, 3.0, 0.0)] {
            engine.world.spawn((
                EntityId(id),
                Transform3d::from_xyz(x, 0.0, z),
                Collider3d::new(ColliderShape3d::Sphere { radius: 0.5 }),
            ));
        }
        engine.world.spawn((
            EntityId(4),
            Transform3d::from_xyz(0.0, 0.0, 10.0),
            se_ecs::Camera3d {
                fov: 90.0,
                ..se_ecs::Camera3d::default()
            },
        ));
        engine.tick();
        let registry = engine.registry.clone();
        let cam = se_render::Camera2d::new(Vec2::ZERO, 10.0);
        let size = Vec2::new(2000.0, 1000.0);
        let mut at = |x, y| pick(&mut engine.world, &registry, &cam, Vec2::new(x, y), size);
        assert_eq!(at(1000.0, 500.0), Some(EntityId(1)));
        // À 10 m, un champ de 90° couvre 20 m de haut : 3 m = 150 pixels.
        assert_eq!(at(1150.0, 500.0), Some(EntityId(3)));
        assert_eq!(at(1000.0, 100.0), None);
    }

    #[test]
    fn the_mouse_points_into_the_view_it_is_over() {
        let mut world = World::new();
        let camera = se_render::Camera2d::new(Vec2::new(5.0, 0.0), 10.0);
        let size = Vec2::new(1000.0, 500.0);
        let at = |world: &mut World, x, y| point_2d(world, &camera, Vec2::new(x, y), size);
        let alone = at(&mut world, 600.0, 200.0).unwrap();
        assert!((alone - Vec2::new(7.0, 1.0)).length() < 1e-3, "{alone}");

        // Deux joueurs côte à côte : le point est pris dans la moitié survolée.
        for (player, x) in [(1, -100.0), (2, 100.0)] {
            let mut view = se_ecs::PlayerView::new(player);
            view.view_height = 10.0;
            world.spawn((Transform::from_xy(x, 0.0), view));
        }
        let left = at(&mut world, 250.0, 250.0).unwrap();
        let right = at(&mut world, 800.0, 250.0).unwrap();
        assert!((left - Vec2::new(-100.0, 0.0)).length() < 1e-3, "{left}");
        assert!((right - Vec2::new(101.0, 0.0)).length() < 1e-3, "{right}");

        aim(&mut world, &camera, None, Some((1000, 500)));
        assert_eq!(world.resource::<se_core::MousePoint>().0, None);
        world.spawn((Transform3d::default(), se_ecs::Camera3d::default()));
        assert_eq!(at(&mut world, 600.0, 200.0), None, "scène 3D");
    }
}
