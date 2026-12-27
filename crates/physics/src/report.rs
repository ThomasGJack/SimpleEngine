//! Ce que fait le corps d'un personnage, en un relevé lisible (MCP, scripts, console).

use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde_json::{Value, json};

use crate::character::{CharacterInput, CharacterState};
use crate::effort;
use crate::{Burden, CharacterController, Trek, TrekStatus};

fn round(x: f32) -> f64 {
    (f64::from(x) * 100.0).round() / 100.0
}

/// Trajet confié au personnage de `entity` : le composant [`Trek`] à poser, et le contrôleur à
/// ajouter s'il n'en a pas. Un corps qui saute, grimpe et nage a des réglages réalistes.
///
/// # Errors
/// Points ou allure hors limites, entité sans `Transform3d`.
pub fn plan_trek(
    world: &World,
    entity: Entity,
    to: Vec<glam::DVec3>,
    speed: Option<f32>,
    sprint: bool,
) -> Result<(Trek, Option<CharacterController>), String> {
    if world.get::<Transform3d>(entity).is_none() {
        return Err("ce personnage n'a pas de `Transform3d` : il n'est nulle part".to_owned());
    }
    if to.is_empty() || to.len() > 64 {
        return Err(format!(
            "trajet de {} points : de 1 à 64 attendus",
            to.len()
        ));
    }
    if let Some(p) = to.iter().find(|p| !p.is_finite()) {
        return Err(format!("point {p} invalide : trois nombres finis attendus"));
    }
    let speed = speed.unwrap_or(1.4);
    if !(0.1..=12.0).contains(&speed) {
        return Err(format!("allure de {speed} m/s : de 0,1 à 12 attendue"));
    }
    let new = world
        .get::<CharacterController>(entity)
        .is_none()
        .then(CharacterController::default);
    let mut trek = Trek::to(to, speed);
    trek.sprint = sprint;
    Ok((trek, new))
}

/// Relevé du corps : appuis, vitesse, charge, effort, trajet.
///
/// # Errors
/// L'entité n'est pas un personnage.
pub fn body_report(world: &World, entity: Entity) -> Result<Value, String> {
    let Some(c) = world.get::<CharacterController>(entity) else {
        return Err(
            "pas de composant `CharacterController` : un trajet en ajoute un, ou ajoutez-le"
                .to_owned(),
        );
    };
    let s: &CharacterState = &c.state;
    let input: &CharacterInput = &c.input;
    let gesture = world.get::<se_ecs::Gesture>(entity).copied();
    let kind = gesture.map(|g| g.kind).unwrap_or_default();
    let does = if kind != se_ecs::GestureKind::None {
        serde_json::to_value(kind).unwrap_or(Value::Null)
    } else if !s.grounded {
        json!("air")
    } else if input.wish.length_squared() > 1e-6 {
        json!("walk")
    } else {
        json!("stand")
    };
    let walking = input.wish.length();
    let trek = world.get::<Trek>(entity).map(|t| {
        json!({
            "status": t.status,
            "next": t.next,
            "points": t.to.len(),
            "seconds": round(t.seconds),
            "distance": round(t.distance),
            "swum_seconds": round(t.swum),
            "climbed_seconds": round(t.climbed),
            "jumps": t.jumps,
            "arrived": t.status == TrekStatus::Arrived,
        })
    });
    Ok(json!({
        "position": world.get::<Transform3d>(entity).map(|t| t.position()),
        "does": does,
        "grounded": s.grounded,
        "speed": round(s.moving.length()),
        "vertical_speed": round(s.vertical_speed),
        "load": round(world.get::<Burden>(entity).map_or(s.load, |b| b.total().mass)),
        "loaded_pace": round(effort::loaded_pace(c.config.mass, s.load, walking)),
        "lean": round(gesture.map_or(0.0, |g| g.lean)),
        "fatigue": if c.config.stamina > 0.0 { round(s.effort / c.config.stamina) } else { 0.0 },
        "winded": s.winded,
        "travel": trek,
    }))
}
