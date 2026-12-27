//! Donner un ordre aux mains d'un personnage et lire ce qu'elles font : même porte d'entrée pour
//! les outils MCP et les scripts.

use se_command::{EntityId, entity_by_id};
use se_ecs::world::World;
use se_ecs::{Model3d, Transform3d};
use serde_json::{Value, json};

use crate::act::{HandEvents, label};
use crate::live::{Act, Hands, Order, Side, What};

/// Vérifie `order` pour le personnage `who` et rend son nouveau composant [`Hands`], à écrire
/// avec une commande.
///
/// # Errors
/// Personnage ou objet inconnu, modèle sans mains, réglage hors limites.
pub fn request(world: &mut World, who: EntityId, order: Order) -> Result<Value, String> {
    let entity = entity_by_id(world, who).map_err(|e| e.to_string())?;
    let model = world
        .get::<Model3d>(entity)
        .map(|m| m.model.clone())
        .ok_or_else(|| format!("l'entité {who} n'a pas de Model3d : personnage attendu"))?;
    if se_anim::hand_place(world, entity, true).is_none() {
        return Err(format!(
            "« {model} » n'a pas de mains : modèle à squelette humain attendu (par exemple models/corps_reference.glb)"
        ));
    }
    let object = |world: &mut World, id: u64| {
        if id == who.0 {
            return Err(format!("l'entité {who} ne peut pas se saisir elle-même"));
        }
        let e = entity_by_id(world, EntityId(id)).map_err(|e| e.to_string())?;
        world
            .get::<Transform3d>(e)
            .map(|_| e)
            .ok_or_else(|| format!("l'entité {id} n'a pas de Transform3d : objet 3D attendu"))
    };
    let within = |name: &str, value: f32, low: f32, high: f32| {
        if value.is_finite() && (low..=high).contains(&value) {
            Ok(())
        } else {
            Err(format!("« {name} » = {value} : de {low} à {high} attendu"))
        }
    };
    let place = |name: &str, v: glam::Vec3| {
        if v.is_finite() {
            Ok(())
        } else {
            Err(format!("« {name} » invalide : trois nombres attendus"))
        }
    };
    match &order.act {
        Act::Take { item, .. } => {
            object(world, *item)?;
        }
        Act::Lift { item, with, .. } => {
            object(world, *item)?;
            if let Some(with) = with {
                let other = object(world, *with)?;
                if se_anim::hand_place(world, other, true).is_none() {
                    return Err(format!("l'entité {with} n'a pas de mains pour aider"));
                }
            }
        }
        Act::Push {
            item,
            force,
            seconds,
        } => {
            object(world, *item)?;
            within("force", *force, 1.0, 2000.0)?;
            within("seconds", *seconds, 0.05, 60.0)?;
        }
        Act::Turn {
            item,
            degrees,
            axis,
            seconds,
        } => {
            object(world, *item)?;
            within("degrees", *degrees, -3600.0, 3600.0)?;
            within("seconds", *seconds, 0.05, 60.0)?;
            place("axis", *axis)?;
            if axis.length() < 1e-3 {
                return Err("« axis » nul : [0, 0, 1] par exemple".to_owned());
            }
        }
        Act::Give { to } => {
            let other = object(world, *to)?;
            if se_anim::hand_place(world, other, true).is_none() {
                return Err(format!(
                    "l'entité {to} n'a pas de mains pour recevoir l'objet"
                ));
            }
        }
        Act::Put { at, yaw } => {
            place("at", *at)?;
            within("yaw", yaw.unwrap_or(0.0), -3600.0, 3600.0)?;
        }
        Act::Throw { at, velocity } => {
            place("at", at.unwrap_or_default())?;
            place("velocity", velocity.unwrap_or_default())?;
        }
        Act::Receive { .. } => return Err("ordre réservé au moteur : utiliser give".to_owned()),
        Act::Pass | Act::Drop => {}
    }
    let mut hands = world.get::<Hands>(entity).cloned().unwrap_or_default();
    if hands.orders.len() >= 32 {
        return Err("32 ordres attendent déjà : laisser la partie avancer".to_owned());
    }
    hands.orders.push(order);
    serde_json::to_value(&hands).map_err(|e| e.to_string())
}

/// Ce que tiennent et font les mains de `who`.
///
/// # Errors
/// Entité inconnue.
pub fn state(world: &mut World, who: EntityId) -> Result<Value, String> {
    let entity = entity_by_id(world, who).map_err(|e| e.to_string())?;
    let hands = world.get::<Hands>(entity).cloned().unwrap_or_default();
    let one = |side: Side| {
        let doing = hands.work[side.index()]
            .as_ref()
            .and_then(|w| serde_json::to_value(&w.act).ok())
            .and_then(|v| v.get("do").cloned());
        let step = hands.work[side.index()]
            .as_ref()
            .and_then(|w| serde_json::to_value(w.step).ok());
        let held = hands.held(side).map(|h| {
            json!({
                "item": h.item,
                "grip": label(h.grip),
                "grasp_number": h.grip.number(),
                "mass": round(h.mass),
                "squeeze": round(h.squeeze.force),
                "load": round(h.squeeze.load),
                "can_hold": round(h.squeeze.grip),
                "slid_mm": round(h.squeeze.slid * 1000.0),
            })
        });
        json!({ "held": held, "doing": doing, "step": step })
    };
    let events: Vec<Value> = world.get_resource::<HandEvents>().map_or_else(Vec::new, |e| {
        let mine: Vec<Value> = e
            .list
            .iter()
            .rev()
            .filter(|e| e.who == who.0)
            .take(8)
            .map(|e| {
                json!({ "tick": e.tick, "what": e.what, "item": e.item, "hand": e.hand, "detail": e.detail })
            })
            .collect();
        mine.into_iter().rev().collect()
    });
    let failed = world
        .get_resource::<HandEvents>()
        .and_then(|e| e.list.iter().rev().find(|e| e.who == who.0))
        .filter(|e| e.what == What::Failed)
        .map(|e| e.detail.clone());
    let carried = hands.haul.map(|h| {
        json!({ "item": h.item, "way": h.way, "stage": h.stage, "mass": round(h.mass), "with": h.with })
    });
    Ok(json!({
        "id": who.0,
        "carries": carried,
        "right": one(Side::Right),
        "left": one(Side::Left),
        "waiting": hands.orders.len(),
        "error": failed,
        "events": events,
    }))
}

fn round(x: f32) -> f64 {
    (f64::from(x) * 100.0).round() / 100.0
}
