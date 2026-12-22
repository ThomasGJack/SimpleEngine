//! Caméra d'un jeu de voiture : la caméra du joueur ([`se_camera`]), arrêtée aussi par le relief,
//! la mer et les gros obstacles du circuit. La même en solo et en ligne.

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::world::World;
use glam::{DVec3, Vec3};
use se_camera::{CameraOptions, CameraPose, CameraRig, Look, Subject};
use se_ecs::{Camera3d, PlayerCamera, Transform3d};
use se_vehicle::Ground;

use crate::ground::RaceGround;
use crate::state::{Phase, RaceCamera, RaceState};
use crate::systems::{CarView, showroom};

/// Hauteur gardée au-dessus du sol et de l'eau (m).
const CLEARANCE: f32 = 0.35;

/// Replacements déjà vus de la voiture suivie.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
struct SeenRespawns(u32);

/// Réglages de la caméra : ceux de [`PlayerCamera`] s'ils sont posés, sinon les valeurs par
/// défaut avec la distance et la hauteur de `race`.
#[must_use]
pub fn camera_settings(race: &RaceCamera, fine: Option<&PlayerCamera>) -> PlayerCamera {
    fine.filter(|f| f.enabled)
        .cloned()
        .unwrap_or_else(|| PlayerCamera {
            drive_distance: race.distance,
            drive_height: race.height,
            ..PlayerCamera::default()
        })
}

/// Caméra du menu : devant la grille, de cap `yaw` (degrés) ; la voiture `place` est à droite de
/// l'image, le menu à gauche.
#[must_use]
pub fn menu_pose(place: DVec3, yaw: f32, ground: &RaceGround) -> (DVec3, Vec3) {
    let angle = yaw.to_radians();
    let forward = Vec3::new(-angle.sin(), 0.0, -angle.cos());
    let side = forward.cross(Vec3::Y);
    let eye = above(
        ground,
        place + (forward * 6.4 + side * 1.2 + Vec3::Y * 1.3).as_dvec3(),
        0.6,
    );
    let to = (place - eye).as_vec3() + side * 1.5 + Vec3::Y * 0.1;
    (eye, se_ecs::look_rotation(to))
}

/// Jamais sous le sol, ni sous l'eau.
fn above(ground: &RaceGround, eye: DVec3, clearance: f32) -> DVec3 {
    // Le sol se lit autour du milieu du circuit, exact même loin du centre du monde.
    let here = eye - ground.origin();
    let (x, z) = (here.x as f32, here.z as f32);
    let floor = ground
        .height(x, z)
        .max(ground.water_level(x, z).unwrap_or(f32::MIN));
    eye.with_y(eye.y.max(f64::from(floor + clearance)))
}

/// Avance `rig` et rend la pose pour la voiture `own`.
#[expect(clippy::too_many_arguments, reason = "tout ce que voit la caméra")]
pub fn drive_pose(
    world: &World,
    rig: &mut CameraRig,
    settings: &PlayerCamera,
    options: &CameraOptions,
    (own, subject): (Option<Entity>, &Subject),
    look: Look,
    dt: f32,
    ground: &RaceGround,
) -> CameraPose {
    let sight = |from: DVec3, dir: Vec3, max: f32| {
        let land = ground.sight((from - ground.origin()).as_vec3(), dir, max);
        let solid = se_camera::sight::blocked(world, own, from, dir, land.unwrap_or(max));
        solid.or(land)
    };
    let mut pose = rig.step(settings, options, subject, look, dt, &sight);
    pose.eye = above(ground, pose.eye, CLEARANCE);
    pose
}

/// Caméra d'une course en solo : suit la voiture du joueur, tourne autour de la grille au menu.
pub(crate) fn follow(
    world: &mut World,
    list: &[CarView],
    ground: &RaceGround,
    state: &RaceState,
    switch: bool,
    dt: f32,
) {
    let Some(player) = list.iter().find(|v| !v.car.traffic && v.car.slot == 0) else {
        return;
    };
    let found = world
        .query_filtered::<(Entity, &RaceCamera, Option<&PlayerCamera>), With<Camera3d>>()
        .iter(world)
        .next()
        .map(|(e, race, fine)| (e, race.clone(), camera_settings(race, fine)));
    let Some((camera, mut race, settings)) = found else {
        return;
    };
    let car = &player.state;
    race.yaw = car.yaw.to_degrees();
    if state.phase == Phase::Menu {
        let grid = showroom(world, ground, player, state.clock);
        let (eye, rotation) = menu_pose(car.exact(), grid, ground);
        se_camera::solo::stage(world, camera, Some(player.entity), None);
        let mut entity = world.entity_mut(camera);
        if let Some(mut transform) = entity.get_mut::<Transform3d>() {
            transform.set_position(eye);
            transform.rotation = rotation;
        }
        entity.insert((se_camera::solo::HeldByGame, race));
        return;
    }
    // En pause, les voitures sont arrêtées net : ce n'est pas un choc, l'image reste.
    if state.paused && !switch {
        return;
    }
    let mut rig = world.get::<CameraRig>(camera).cloned().unwrap_or_default();
    let respawns = SeenRespawns(player.progress.respawns);
    let moved = world
        .get::<SeenRespawns>(camera)
        .is_some_and(|seen| *seen != respawns);
    if moved || state.phase == Phase::Countdown && state.clock < dt * 1.5 {
        rig.settle();
    }
    // La vue du composant se règle aussi de l'extérieur (éditeur, MCP).
    if rig.drive_view(&settings) != race.view.into() {
        rig.set_drive_view(&settings, race.view.into());
    }
    if switch {
        rig.next_view();
    }
    race.view = rig.drive_view(&settings).into();
    let subject = Subject {
        position: car.exact(),
        rotation: car.rotation(),
        velocity: car.velocity,
        kind: se_camera::solo::vehicle_kind(&player.params, 0),
    };
    let options = CameraOptions::read(world);
    let look = se_camera::solo::look_of(world);
    let dt = if state.paused { 0.0 } else { dt };
    let followed = (Some(player.entity), &subject);
    let pose = drive_pose(
        world, &mut rig, &settings, &options, followed, look, dt, ground,
    );
    se_camera::solo::stage(world, camera, Some(player.entity), Some(&pose));
    se_camera::solo::apply_blur(world, &settings, &options);
    let held = (se_camera::solo::HeldByGame, respawns);
    world
        .entity_mut(camera)
        .insert((pose.components(&settings), rig, race, held));
}
