//! Essais des mains (phase 201), communs aux tests et au tableau de fidélité.

use std::path::Path;

use glam::{Affine3A, Vec3};
use se_core::Engine;
use se_ecs::{Grip, Transform3d};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, ExternalForce3d, Physics3dConfig, RigidBody3d,
};

use crate::catalog::things;
use crate::choice::Need;
use crate::force::{Squeeze, support};
use crate::mesh::Mesh;
use crate::plan::{Item, Touch, plans};
use crate::poles::needed;
use crate::skin::HandSkin;

const G: f32 = 9.81;

/// Un objet du catalogue pris par la vraie peau d'un corps.
#[derive(Debug, Clone, Copy)]
pub struct Grasped {
    /// Objet.
    pub name: &'static str,
    /// Prise attendue.
    pub expected: Grip,
    /// Prise choisie, `None` si aucune ne va.
    pub grip: Option<Grip>,
    /// De combien la peau s'enfonce dans l'objet (m).
    pub depth: f32,
    /// Plus grand espace entre l'objet et un doigt utile (m).
    pub gap: f32,
}

/// Prend les trente objets du catalogue avec une main de `body`, un `.glb` à squelette.
///
/// # Errors
/// Corps illisible, ou sans doigts.
pub fn grasp_all(body: &Path, right: bool) -> Result<Vec<Grasped>, String> {
    let skin = HandSkin::load(body, right)?;
    let skeleton = se_anim::skeleton::load_skeleton_glb(body).map_err(|e| e.to_string())?;
    let hand = skeleton.hands[usize::from(!right)]
        .as_ref()
        .ok_or("ce corps n'a pas de doigts")?;
    let list = things();
    let done = se_core::par_map(&list, 1, |_, thing| {
        let mesh = Mesh::new(thing.triangles.iter().copied())?;
        let item = Item::new(mesh, Need::new(thing.name, thing.mass));
        let mut out = Grasped {
            name: thing.name,
            expected: thing.expected,
            grip: None,
            depth: f32::INFINITY,
            gap: f32::INFINITY,
        };
        if let Some(best) = plans(&item, &hand.shape).into_iter().next() {
            let place = Affine3A::from_rotation_translation(best.turn, best.at);
            let check = skin.check(&best.closed, &item.mesh, place);
            let used = needed(best.grip).into_iter().zip(check.gaps);
            out.grip = Some(best.grip);
            out.depth = check.depth;
            out.gap = used.filter(|(n, _)| *n).map(|(_, g)| g).fold(0.0, f32::max);
        }
        Ok(out)
    });
    done.into_iter().collect()
}

fn block(half: Vec3, friction: f32) -> Collider3d {
    let mut c = Collider3d::new(ColliderShape3d::Box { half_extents: half });
    c.friction = friction;
    c
}

/// L'objet de `mass` kg, pressé de `force` N, tient-il une seconde dans le moteur physique ?
fn holds(mass: f32, friction: f32, force: f32) -> Result<bool, String> {
    let mut engine = Engine::new(20.0).map_err(|e| e.to_string())?;
    let config = Physics3dConfig {
        gravity: Vec3::NEG_Y * G,
        ..Physics3dConfig::default()
    };
    se_physics::add_physics3d_systems(&mut engine, config);
    engine.world.spawn((
        Transform3d::from_xyz(-0.12, 0.0, 0.0),
        block(Vec3::new(0.1, 5.0, 0.5), friction),
    ));
    let mut body = block(Vec3::splat(0.02), friction);
    body.density = mass / 0.04f32.powi(3);
    let rigid = RigidBody3d {
        lock_rotation: true,
        ..RigidBody3d::new(BodyKind::Dynamic)
    };
    let item = engine
        .world
        .spawn((Transform3d::IDENTITY, body, rigid))
        .id();
    for _ in 0..20 {
        let mut push = ExternalForce3d::default();
        push.force = Vec3::NEG_X * force;
        push.settling = true;
        engine.world.entity_mut(item).insert(push);
        engine.tick();
    }
    // Rien ne retient : il serait tombé de 4,9 m.
    let at = engine.world.get::<Transform3d>(item);
    Ok(at.is_some_and(|t| t.translation.y > -0.05))
}

/// Le plus petit serrage (N) qui retient un objet, au moteur physique puis selon la loi de la main.
///
/// # Errors
/// Moteur impossible à créer.
pub fn thresholds(mass: f32, friction: f32) -> Result<(f32, f32), String> {
    let search = |holds: &dyn Fn(f32) -> Result<bool, String>| {
        let (mut low, mut high) = (0.0, 40.0 * mass * G);
        for _ in 0..12 {
            let middle = 0.5 * (low + high);
            if holds(middle)? {
                high = middle;
            } else {
                low = middle;
            }
        }
        Ok::<f32, String>(high)
    };
    let touch = [Touch {
        digit: 1,
        at: Vec3::ZERO,
        normal: Vec3::X,
    }];
    let k = support(&touch, friction, Vec3::NEG_Y);
    let law = search(&|most| {
        let load = mass * G;
        let mut hand = Squeeze::ready(load, k, most);
        for _ in 0..20 {
            hand.step(load, k, mass, most, 0.05);
        }
        Ok(hand.slid < 0.05)
    })?;
    Ok((search(&|force| holds(mass, friction, force))?, law))
}
