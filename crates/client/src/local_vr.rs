//! Scène locale dans un casque (`client <scène> --vr`, ou projet avec `vr = true`).
//!
//! Le joueur démarre à la caméra de la scène, les pieds sur le sol. La caméra 3D suit sa
//! tête : les sons placés s'entendent depuis elle, et un script qui déplace la caméra
//! déplace le joueur. Les manettes arrivent aux scripts par les actions d'`input.toml`, et
//! les objets `Grabbable` se prennent à la main avec les mêmes règles que sur un serveur.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Duration;

use crate::vr::{VrFrame, VrHost};
use anyhow::Result;
use glam::Vec3;
use se_core::Engine;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Camera3d, Transform3d};
use se_xr::{Hand, Held, HoldSlot, XrClient, XrFrame, XrServer};

use super::App;

/// Vitesse de marche (m/s).
const WALK_SPEED: f32 = 3.0;
/// Hauteur au-dessus des pieds d'où l'on cherche le sol (m) : une marche se monte.
const GROUND_PROBE: f32 = 1.0;
/// Précision du sol visé par une téléportation (m).
const GROUND_CELL: f32 = 0.25;

/// La scène locale vue par un joueur VR.
pub struct LocalVr {
    pub app: Box<App>,
    /// Corps du joueur dans la scène (retiré en quittant).
    body: Entity,
    grabs: XrServer,
    avatar: Vec3,
    yaw: f32,
    camera: Option<SceneCamera>,
}

/// Caméra de la scène : état d'origine (rendu en quittant) et dernière position écrite.
struct SceneCamera {
    entity: Entity,
    original: (Transform3d, Camera3d),
    written: Vec3,
}

fn ground(world: &World, from: Vec3) -> f32 {
    se_physics::ground_height_3d(world, from + Vec3::Y * GROUND_PROBE).unwrap_or(0.0)
}

impl LocalVr {
    pub fn new(mut app: Box<App>) -> Self {
        let mut yaw = 0.0;
        let world = &mut app.engine.world;
        let camera = world
            .query::<(Entity, &Transform3d, &Camera3d)>()
            .iter(world)
            .next()
            .map(|(entity, transform, camera)| (entity, *transform, *camera));
        let start = camera.map_or(Vec3::new(0.0, 0.0, 5.0), |(_, t, _)| t.translation);
        if let Some((_, transform, camera)) = camera {
            let forward = camera
                .target
                .map_or_else(|| transform.forward(), |t| t - transform.translation);
            yaw = (-forward.x).atan2(-forward.z);
        }
        let avatar = start.with_y(ground(world, start));
        let body = world
            .spawn(Transform3d::from_xyz(avatar.x, avatar.y, avatar.z))
            .id();
        Self {
            body,
            grabs: XrServer::default(),
            avatar,
            yaw,
            camera: camera.map(|(entity, transform, camera)| SceneCamera {
                entity,
                original: (transform, camera),
                written: transform.translation,
            }),
            app,
        }
    }

    /// Un script a déplacé la caméra : le joueur suit.
    fn follow_scripted_camera(&mut self) {
        if let Some(camera) = &mut self.camera
            && let Some(t) = self.app.engine.world.get::<Transform3d>(camera.entity)
        {
            self.avatar += t.translation - camera.written;
            camera.written = t.translation;
        }
    }

    fn move_camera(&mut self, frame: &VrFrame) {
        let Some(camera) = &mut self.camera else {
            return;
        };
        let head = &frame.update.rig.head;
        camera.written = frame.avatar + head.position;
        let (y, x, z) = head.orientation.to_euler(glam::EulerRot::YXZ);
        let transform = Transform3d {
            translation: camera.written,
            rotation: Vec3::new(x, y, z) * 180.0 / std::f32::consts::PI,
            ..camera.original.0
        };
        let lens = Camera3d {
            target: None,
            ..camera.original.1
        };
        if let Ok(mut entity) = self.app.engine.world.get_entity_mut(camera.entity) {
            entity.insert((transform, lens));
        }
    }

    /// Rend la scène sans le joueur, avec sa caméra d'origine (avant une sauvegarde).
    pub fn close(self) -> Box<App> {
        let mut app = self.app;
        let world = &mut app.engine.world;
        let held: Vec<Entity> = world
            .query_filtered::<Entity, se_ecs::query::With<Held>>()
            .iter(world)
            .collect();
        for object in held {
            world.entity_mut(object).remove::<Held>();
        }
        world.despawn(self.body);
        if let Some(camera) = self.camera
            && let Ok(mut entity) = app.engine.world.get_entity_mut(camera.entity)
        {
            entity.insert(camera.original);
        }
        app
    }
}

impl VrHost for LocalVr {
    fn frame(&mut self, xr: &mut XrClient, image: &XrFrame, dt: Duration) -> Result<VrFrame> {
        self.follow_scripted_camera();
        let world = &self.app.engine.world;
        let feet = self.avatar.y;
        // L'arc de téléportation interroge souvent le sol au même endroit.
        let cells: RefCell<HashMap<(i32, i32), f32>> = RefCell::default();
        let floor = |x: f32, z: f32| {
            let cell = |v: f32| (v / GROUND_CELL).round() as i32;
            *cells
                .borrow_mut()
                .entry((cell(x), cell(z)))
                .or_insert_with(|| ground(world, Vec3::new(x, feet, z)))
        };
        let update = xr.update(
            image,
            self.app.game_io.input_mut(),
            self.avatar,
            &floor,
            dt.as_secs_f32(),
        );
        let frame = VrFrame {
            update,
            avatar: self.avatar,
            entity: Some(self.body),
        };
        self.move_camera(&frame);
        self.app.logic(dt);
        let world = &mut self.app.engine.world;
        if let Some(mut t) = world.get_mut::<Transform3d>(self.body) {
            t.translation = self.avatar;
        }
        self.grabs.tick_local(world, self.body, &update.rig);
        self.grabs.drain_events();
        // Une téléportation acceptée a déplacé le corps ; la marche s'y ajoute.
        if let Some(t) = world.get::<Transform3d>(self.body) {
            self.avatar = t.translation;
        }
        let step = update.movement.direction() * WALK_SPEED * dt.as_secs_f32();
        self.avatar += Vec3::new(step.x, 0.0, -step.y);
        self.avatar.y = ground(world, self.avatar);
        Ok(frame)
    }

    fn holding(&mut self) -> [bool; 2] {
        let world = &mut self.app.engine.world;
        let slots: Vec<HoldSlot> = world.query::<&Held>().iter(world).map(|h| h.slot).collect();
        Hand::BOTH.map(|hand| slots.contains(&HoldSlot::Hand(hand)))
    }

    fn engine(&mut self) -> &mut Engine {
        &mut self.app.engine
    }

    fn start_yaw(&self) -> f32 {
        self.yaw
    }

    fn finished(&self) -> bool {
        self.app.time_is_up()
    }
}
