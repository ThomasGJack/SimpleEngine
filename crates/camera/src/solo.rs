//! Caméra d'un jeu en solo : l'entité qui porte `Camera3d` et [`PlayerCamera`] suit le joueur.
//!
//! Actions d'`input.toml` lues si elles existent : `camera_view` (vue suivante) et
//! `camera_look_left`, `camera_look_right`, `camera_look_up`, `camera_look_down` (souris ou
//! stick). La pose est calculée à chaque tick ; le rendu l'interpole.

use glam::{DVec3, Vec3};
use se_core::{Engine, FixedStep};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::{With, Without};
use se_ecs::schedule::IntoScheduleConfigs;
use se_ecs::world::World;
use se_ecs::{Camera3d, CameraBlur, Name, PlayerCamera, Transform3d};
use se_physics::{CharacterController, Collider3d};
use se_script::ScriptActions;
use se_vehicle::{Seated, Vehicle, VehicleParams, VehicleState};

use crate::live::{self, Turning};
use crate::{CameraOptions, CameraPose, CameraRig, Look, Subject, SubjectKind};

/// Vue suivante.
pub const VIEW_ACTION: &str = "camera_view";
/// Regard : gauche, droite, haut, bas.
pub const LOOK_ACTIONS: [&str; 4] = [
    "camera_look_left",
    "camera_look_right",
    "camera_look_up",
    "camera_look_down",
];

/// Une autre règle (jeu de voiture) tient déjà cette caméra.
#[derive(Component, Debug, Clone, Copy)]
pub struct HeldByGame;

/// Véhicule que la caméra de cette entité cache ou ralentit.
#[derive(Component, Debug, Clone, Copy)]
struct Staged(Entity);

/// Corps du joueur que sa caméra ne montre pas (première personne).
#[derive(se_ecs::resource::Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HiddenBody(pub Option<Entity>);

/// Ajoute la caméra du joueur à un jeu en solo. Sans [`PlayerCamera`], rien ne change.
pub fn install(engine: &mut Engine) {
    engine.add_fixed_systems(step.after(se_vehicle::vehicle_step_system));
}

/// Regard demandé depuis le tick précédent.
#[must_use]
pub fn look_of(world: &World) -> Look {
    let actions = world.get_resource::<ScriptActions>();
    let Some(actions) = actions.and_then(|a| a.player(1).ok()) else {
        return Look::default();
    };
    let [left, right, up, down] = LOOK_ACTIONS.map(|a| actions.motion(a));
    Look {
        right: right - left,
        up: up - down,
    }
}

/// Donne au rendu le flou de mouvement voulu par le joueur, ou par le jeu.
pub fn apply_blur(world: &mut World, settings: &PlayerCamera, options: &CameraOptions) {
    let wanted = options.motion_blur.or(settings.motion_blur);
    let wanted = wanted.map(|b| CameraBlur(b.clamp(0.0, 1.0)));
    if world.get_resource::<CameraBlur>().copied() == wanted {
        return;
    }
    match wanted {
        Some(blur) => world.insert_resource(blur),
        None => {
            world.remove_resource::<CameraBlur>();
        }
    }
}

/// Entité suivie : celle que nomme le réglage, sinon le joueur de la scène.
fn followed(world: &mut World, name: &str) -> Option<Entity> {
    if !name.is_empty() {
        return world
            .query::<(Entity, &Name)>()
            .iter(world)
            .find(|(_, n)| n.0 == name)
            .map(|(e, _)| e);
    }
    let player = world
        .query_filtered::<Entity, With<se_script::Player>>()
        .iter(world)
        .next();
    player.or_else(|| {
        world
            .query_filtered::<Entity, With<CharacterController>>()
            .iter(world)
            .next()
    })
}

/// Le véhicule de fiche `params` vu par la place `seat`.
#[must_use]
pub fn vehicle_kind(params: &VehicleParams, seat: usize) -> SubjectKind {
    SubjectKind::Vehicle {
        length: params.length(),
        top_speed: params.top_speed(),
        seat: se_vehicle::seat_offset(params, seat),
    }
}

/// Joueur suivi, et l'entité que les rayons ignorent.
fn subject(
    world: &mut World,
    entity: Entity,
    dt: f32,
    last: Option<DVec3>,
) -> Option<(Subject, Entity)> {
    let seated = world.get::<Seated>(entity).copied();
    let seat = seated.map_or(0, |s| usize::from(s.seat));
    let car = match seated {
        Some(s) => se_vehicle::seats::entity_of(world, s.vehicle),
        None => Some(entity),
    };
    if let Some(car) = car
        && let (Some(vehicle), Some(t)) = (world.get::<Vehicle>(car), world.get::<Transform3d>(car))
    {
        let velocity = world
            .get::<VehicleState>(car)
            .map_or(Vec3::ZERO, |s| s.velocity);
        let subject = Subject {
            position: t.position(),
            rotation: t.quat(),
            velocity,
            kind: vehicle_kind(&vehicle.params, seat),
        };
        return Some((subject, car));
    }
    let t = world.get::<Transform3d>(entity)?;
    // L'origine d'un personnage solo est souvent au milieu de sa capsule.
    let feet = world.get::<Collider3d>(entity).map_or(0.0, |c| {
        (c.shape.bounds().0.y + c.offset.y) * t.scale.y.abs()
    });
    let position = t.position() + Vec3::new(0.0, feet, 0.0).as_dvec3();
    let subject = Subject {
        position,
        rotation: t.quat(),
        velocity: last.map_or(Vec3::ZERO, |l| (position - l).as_vec3() / dt.max(1e-3)),
        kind: SubjectKind::Foot { stature: 1.0 },
    };
    Some((subject, entity))
}

fn step(world: &mut World) {
    let camera = world
        .query_filtered::<(Entity, &PlayerCamera), (With<Camera3d>, Without<HeldByGame>)>()
        .iter(world)
        .next()
        .map(|(e, c)| (e, c.clone()));
    let Some((camera, settings)) = camera else {
        if world.contains_resource::<HiddenBody>() {
            world.remove_resource::<HiddenBody>();
        }
        return;
    };
    if !settings.enabled || se_script_api::camera::is_scripted(world) {
        world.insert_resource(HiddenBody(None));
        live::release(world, camera);
        stage(world, camera, None, None);
        return;
    }
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let Some(player) = followed(world, &settings.follow) else {
        return;
    };
    let mut rig = world.get::<CameraRig>(camera).cloned().unwrap_or_default();
    let last = rig.position();
    let Some((subject, own)) = subject(world, player, dt, last) else {
        return;
    };
    let options = CameraOptions::read(world);
    if world
        .get_resource::<ScriptActions>()
        .is_some_and(|a| a.just_pressed(VIEW_ACTION))
    {
        rig.next_view();
    }
    let look = look_of(world);
    let sight = |from, dir, max| crate::sight::blocked(world, Some(own), from, dir, max);
    let pose = rig.step(&settings, &options, &subject, look, dt, &sight);
    let hidden = pose.hide_body.then_some(player);
    stage(world, camera, Some(own), Some(&pose));
    world.insert_resource(HiddenBody(hidden));
    apply_blur(world, &settings, &options);
    let (transform, lens) = pose.components(&settings);
    let turning = rig.turning();
    world.entity_mut(camera).insert((transform, lens, rig));
    match turning {
        Some((center, look)) => {
            let up = if options.invert_y { -1.0 } else { 1.0 };
            let turning = Turning {
                player: 1,
                actions: LOOK_ACTIONS.map(str::to_owned),
                scale: [options.sensitivity, options.sensitivity * up],
                limits: settings.pitch_limits(),
                own: Some(own),
                margin: settings.margin.clamp(0.02, 2.0),
            };
            live::hold(world, camera, turning, center, look);
        }
        None => live::release(world, camera),
    }
}

/// Comme [`show_vehicle`], et remet à sa place le véhicule que `camera` montrait avant.
pub fn stage(
    world: &mut World,
    camera: Entity,
    vehicle: Option<Entity>,
    pose: Option<&CameraPose>,
) {
    let before = world.get::<Staged>(camera).map(|s| s.0);
    if let Some(old) = before
        && vehicle != Some(old)
    {
        show_vehicle(world, old, None);
    }
    if let Some(vehicle) = vehicle {
        show_vehicle(world, vehicle, pose);
        if before != Some(vehicle) {
            world.entity_mut(camera).insert(Staged(vehicle));
        }
    }
}

/// Montre `vehicle` comme le demande `pose` : au ralenti pendant un accident, pas du tout depuis
/// le poste de conduite, sinon à sa vraie place. La simulation n'en sait rien.
pub fn show_vehicle(world: &mut World, vehicle: Entity, pose: Option<&CameraPose>) {
    let real = world.get::<Transform3d>(vehicle).copied();
    let shown = pose.zip(real).and_then(|(pose, real)| {
        if pose.hide_vehicle {
            // Un point : ses pièces attachées disparaissent avec lui.
            return Some(Transform3d {
                scale: real.scale * 1e-4,
                ..real
            });
        }
        pose.shown_vehicle.map(|(position, rotation)| Transform3d {
            rotation: crate::rig::angles(rotation),
            scale: real.scale,
            ..Transform3d::at(position)
        })
    });
    se_core::show_at(world, vehicle, shown);
}
