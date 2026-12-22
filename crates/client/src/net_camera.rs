//! Caméra du joueur en ligne, hors ville et hors course : si la scène du serveur porte un
//! `PlayerCamera`, elle suit le joueur à pied et en véhicule. Tout se passe chez le joueur ; le
//! serveur ne reçoit que la direction de sa marche.

use std::time::Duration;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{DVec3, Quat, Vec3};
use se_camera::solo::{HiddenBody, apply_blur, show_vehicle, vehicle_kind};
use se_camera::{CameraOptions, CameraPose, CameraRig, Look, Subject, SubjectKind};
use se_ecs::{Camera3d, PlayerCamera, Transform3d};
use se_net::NetClient;
use se_vehicle::{Vehicle, VehicleClient};

/// Degrés par pixel de souris.
const MOUSE: f32 = 0.12;
/// Degrés par seconde, stick poussé à fond.
const STICK: f32 = 150.0;
/// Part de la hauteur debout quand on est accroupi.
const CROUCHED: f32 = 0.62;

/// Mémoire de la caméra de ce joueur.
#[derive(Default)]
pub struct NetCamera {
    rig: CameraRig,
    look: Look,
    /// Lacet du regard à pied, si cette caméra est à l'écran.
    heading: Option<f32>,
    active: bool,
    /// Véhicule que cette caméra peut cacher ou ralentir.
    staged: Option<Entity>,
}

/// Réglages posés dans la scène reçue.
fn settings(world: &mut World) -> Option<PlayerCamera> {
    world
        .query::<&PlayerCamera>()
        .iter(world)
        .find(|c| c.enabled)
        .cloned()
}

/// Joueur local tel qu'affiché, et l'entité que les rayons ignorent.
#[must_use]
pub fn subject(
    net: &NetClient,
    vehicles: &VehicleClient,
    world: &World,
) -> Option<(Option<Entity>, Subject)> {
    if let Some(shown) = vehicles.display_transform(net) {
        let car = vehicles.vehicle().and_then(|id| net.mirror_entity(id))?;
        let params = &world.get::<Vehicle>(car)?.params;
        let subject = Subject {
            position: shown.position(),
            rotation: shown.quat(),
            velocity: vehicles
                .predicted_state()
                .map_or(Vec3::ZERO, |s| s.velocity),
            kind: vehicle_kind(params, 0),
        };
        return Some((Some(car), subject));
    }
    let id = net.player()?;
    let pose = net.display_pose(id)?;
    let crouched = net.walk_state().crouched;
    let subject = Subject {
        position: pose.feet(),
        rotation: Quat::from_rotation_y(pose.transform.rotation),
        velocity: Vec3::ZERO,
        kind: SubjectKind::Foot {
            stature: if crouched { CROUCHED } else { 1.0 },
        },
    };
    Some((net.mirror_entity(id), subject))
}

impl NetCamera {
    /// Souris déplacée de `x`, `y` pixels.
    pub fn move_mouse(&mut self, x: f32, y: f32) {
        self.look.right += x * MOUSE;
        self.look.up -= y * MOUSE;
    }

    /// Stick droit tenu en `x`, `y` (−1 à 1, haut positif) pendant `dt` secondes.
    pub fn move_stick(&mut self, x: f32, y: f32, dt: f32) {
        self.look.right += x * STICK * dt;
        self.look.up += y * STICK * dt;
    }

    /// Regard demandé depuis le dernier appel.
    pub fn take_look(&mut self) -> Look {
        std::mem::take(&mut self.look)
    }

    /// Vue suivante.
    pub fn next_view(&mut self) {
        if self.active {
            self.rig.next_view();
        }
    }

    /// Cette caméra est à l'écran : la souris sert à regarder.
    #[must_use]
    pub fn active(&self) -> bool {
        self.active
    }

    /// Lacet (degrés) depuis lequel mesurer la marche, si cette caméra est à l'écran.
    #[must_use]
    pub fn heading(&self) -> Option<f32> {
        self.heading
    }

    /// Pose de cette image, si la scène a un `PlayerCamera`.
    pub fn update(
        &mut self,
        world: &mut World,
        dt: Duration,
        seen: Option<(Option<Entity>, Subject)>,
        look: Look,
    ) -> Option<(CameraPose, PlayerCamera)> {
        let settings = settings(world)?;
        let (own, subject) = seen?;
        let options = CameraOptions::read(world);
        let sight = |from: DVec3, dir: Vec3, max: f32| {
            se_camera::sight::blocked(world, own, from, dir, max)
        };
        let dt = dt.as_secs_f32();
        let pose = self
            .rig
            .step(&settings, &options, &subject, look, dt, &sight);
        apply_blur(world, &settings, &options);
        self.active = true;
        self.heading = matches!(subject.kind, SubjectKind::Foot { .. }).then_some(self.rig.yaw());
        Some((pose, settings))
    }

    /// Une autre caméra est à l'écran (ville, course, script).
    pub fn leave(&mut self) {
        self.active = false;
        self.heading = None;
    }

    /// Montre ce que demande `pose` : corps caché, voiture accidentée au ralenti. `None` : tout
    /// est à sa vraie place.
    pub fn stage(
        &mut self,
        world: &mut World,
        pose: Option<&CameraPose>,
        body: Option<Entity>,
        car: Option<Entity>,
    ) {
        let hidden = HiddenBody(body.filter(|_| pose.is_some_and(|p| p.hide_body)));
        if world.get_resource::<HiddenBody>() != Some(&hidden) {
            world.insert_resource(hidden);
        }
        if let Some(old) = self.staged.take()
            && car != Some(old)
        {
            show_vehicle(world, old, None);
        }
        if let Some(car) = car {
            show_vehicle(world, car, pose);
            self.staged = Some(car);
        }
    }
}

/// Portée de la caméra d'une scène sans réglage (m) : les montagnes restent visibles.
const FAR: f32 = 4000.0;

/// Caméra d'une scène sans réglage : à `offset` du joueur, tournée vers `look_at` (depuis lui),
/// et qui montre à partir de `near` mètres.
#[must_use]
pub fn fixed(player: DVec3, offset: Vec3, look_at: Vec3, near: f32) -> (Transform3d, Camera3d) {
    (
        Transform3d {
            rotation: se_ecs::look_rotation(look_at - offset),
            ..Transform3d::at(player + offset.as_dvec3())
        },
        Camera3d {
            near,
            far: FAR,
            ..Camera3d::default()
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_foot(world: &mut World) -> (Option<Entity>, Subject) {
        let body = world.spawn(Transform3d::IDENTITY).id();
        let subject = Subject {
            position: DVec3::ZERO,
            rotation: Quat::IDENTITY,
            velocity: Vec3::ZERO,
            kind: SubjectKind::Foot { stature: 1.0 },
        };
        (Some(body), subject)
    }

    #[test]
    fn nothing_changes_without_the_component() {
        let mut world = World::new();
        let seen = on_foot(&mut world);
        let mut camera = NetCamera::default();
        camera.move_mouse(100.0, 0.0);
        let look = camera.take_look();
        let dt = Duration::from_millis(16);
        assert!(camera.update(&mut world, dt, Some(seen), look).is_none());
        assert!(!camera.active() && camera.heading().is_none());
    }

    #[test]
    fn the_mouse_turns_the_walk_and_the_second_view_hides_the_body() {
        let mut world = World::new();
        world.spawn(PlayerCamera::default());
        let seen = on_foot(&mut world);
        let mut camera = NetCamera::default();
        let dt = Duration::from_millis(16);
        let mut frame = |camera: &mut NetCamera| {
            let look = camera.take_look();
            let shown = camera.update(&mut world, dt, Some(seen), look);
            let pose = shown.map(|(pose, _)| pose);
            camera.stage(&mut world, pose.as_ref(), seen.0, None);
            world.resource::<HiddenBody>().0
        };
        assert_eq!(frame(&mut camera), None);
        camera.move_mouse(90.0 / MOUSE, 0.0);
        frame(&mut camera);
        // Un quart de tour à droite : « avancer » va vers +X.
        let heading = camera.heading().unwrap();
        assert!((heading + 90.0).abs() < 0.1, "{heading}");
        let walk = se_net::MoveInput::new(0, 1).facing(heading).direction();
        assert!(walk.x > 0.99, "{walk}");
        camera.next_view();
        assert_eq!(frame(&mut camera), seen.0);
    }
}
