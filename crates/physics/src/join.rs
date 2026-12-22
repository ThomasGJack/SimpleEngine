//! Créer et régler une articulation comme on la dessine : points et axes du monde (phase 116).
//!
//! Commun aux outils MCP et aux scripts : ils décrivent l'articulation, ce module calcule les
//! composants à écrire, et l'appelant les applique à sa façon (commande annulable, script).

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::{Vec2, Vec3};
use se_command::{EntityId, entity_by_id};
use se_ecs::{Transform, Transform3d};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value, json};

use crate::{
    Collider, Collider3d, ColliderShape, ColliderShape3d, Joint2d, Joint3d, JointKind, JointState,
    Joints2d, Joints3d, Physics, Physics3d, RigidBody, RigidBody3d,
};

/// Réglages en plus de ceux de [`Joint3d`] : points du monde.
const WORLD_KEYS: [&str; 2] = ["at", "to_at"];

/// Composants à écrire sur l'entité.
#[derive(Debug, Clone, PartialEq)]
pub struct JointEdit {
    /// (nom du composant, valeur complète).
    pub components: Vec<(&'static str, Value)>,
    /// Rang de l'articulation touchée.
    pub index: usize,
    /// Articulations de l'entité après la modification.
    pub count: usize,
}

/// Position, orientation et échelle d'une entité 2D ou 3D.
#[derive(Clone, Copy)]
enum Place {
    Plane(Transform),
    Space(Transform3d),
}

fn place(world: &World, entity: Entity, id: EntityId) -> Result<Place, String> {
    if let Some(t) = world.get::<Transform3d>(entity) {
        return Ok(Place::Space(*t));
    }
    if let Some(t) = world.get::<Transform>(entity) {
        return Ok(Place::Plane(*t));
    }
    Err(format!(
        "l'entité {id} n'a pas de position (Transform3d en 3D, Transform en 2D)"
    ))
}

fn read<T: DeserializeOwned>(value: &Value, what: &str) -> Result<T, String> {
    serde_json::from_value(value.clone()).map_err(|_| format!("« {what} » : reçu {value}"))
}

fn plane_point(value: &Value, what: &str) -> Result<Vec2, String> {
    read(value, &format!("{what} (attendu [x, y], entité 2D)"))
}

fn space_point(value: &Value, what: &str) -> Result<Vec3, String> {
    read(value, &format!("{what} (attendu [x, y, z], entité 3D)"))
}

/// Une échelle nulle sur un axe ne doit pas donner un point infini.
fn unscale(p: f32, scale: f32) -> f32 {
    if scale.abs() < 1e-6 { 0.0 } else { p / scale }
}

impl Place {
    /// Point du monde → point de l'entité, avant l'échelle.
    fn local_point(&self, value: &Value, what: &str) -> Result<Value, String> {
        Ok(match self {
            Self::Plane(t) => {
                let p = plane_point(value, what)? - t.translation;
                let p = Vec2::from_angle(-t.rotation).rotate(p);
                json!([unscale(p.x, t.scale.x), unscale(p.y, t.scale.y)])
            }
            Self::Space(t) => {
                let p = t.quat().inverse() * {
                    let point = space_point(value, what)?.as_dvec3() - t.position();
                    point.as_vec3()
                };
                json!([
                    unscale(p.x, t.scale.x),
                    unscale(p.y, t.scale.y),
                    unscale(p.z, t.scale.z)
                ])
            }
        })
    }

    /// Direction du monde → direction dans le repère de l'entité.
    fn local_axis(&self, value: &Value) -> Result<Value, String> {
        Ok(match self {
            Self::Plane(t) => {
                json!(Vec2::from_angle(-t.rotation).rotate(plane_point(value, "axis")?))
            }
            Self::Space(t) => json!(t.quat().inverse() * space_point(value, "axis")?),
        })
    }
}

/// Une liste d'articulations, en 2D ou en 3D.
trait List: Component + Clone + Default + Serialize {
    const NAME: &'static str;
    type Joint: DeserializeOwned + Serialize;
    fn links(&mut self) -> &mut Vec<Self::Joint>;
    fn check(joint: &Self::Joint) -> Result<(), String>;
}

macro_rules! list {
    ($list:ident, $joint:ident, $name:literal) => {
        impl List for $list {
            const NAME: &'static str = $name;
            type Joint = $joint;
            fn links(&mut self) -> &mut Vec<$joint> {
                &mut self.links
            }
            fn check(joint: &$joint) -> Result<(), String> {
                joint.validate()
            }
        }
    };
}
list!(Joints2d, Joint2d, "Joints2d");
list!(Joints3d, Joint3d, "Joints3d");

fn parse<L: List>(fields: Map<String, Value>) -> Result<L::Joint, String> {
    let joint = serde_json::from_value(Value::Object(fields))
        .map_err(|e| format!("articulation invalide : {e}"))?;
    L::check(&joint)?;
    Ok(joint)
}

fn stored<L: List>(world: &World, entity: Entity) -> L {
    world.get::<L>(entity).cloned().unwrap_or_default()
}

fn written<L: List>(mut list: L, index: usize) -> Result<JointEdit, String> {
    let count = list.links().len();
    let value = serde_json::to_value(&list).map_err(|e| e.to_string())?;
    Ok(JointEdit {
        components: vec![(L::NAME, value)],
        index,
        count,
    })
}

fn find(world: &mut World, id: EntityId) -> Result<Entity, String> {
    entity_by_id(world, id).map_err(|e| e.to_string())
}

/// Ajoute une articulation à l'entité `id`.
///
/// `fields` reprend les champs de [`Joint3d`] (ou [`Joint2d`] si l'entité est en 2D), avec
/// deux différences : `axis` est une direction du **monde**, et `at` / `to_at` donnent les
/// points d'attache dans le **monde** à la place de `anchor` / `to_anchor`. Un objet sans corps
/// en reçoit un, dynamique, avec une boîte d'un mètre (multipliée par son échelle) s'il n'a pas
/// de collider.
///
/// # Errors
/// Entité introuvable ou sans position, réglage inconnu ou incompatible avec le genre.
pub fn add_joint(
    world: &mut World,
    id: EntityId,
    fields: &Map<String, Value>,
) -> Result<JointEdit, String> {
    let entity = find(world, id)?;
    let own = place(world, entity, id)?;
    let mut fields = localize(world, &own, id, fields)?;
    if !fields.contains_key("kind") {
        fields.insert("kind".into(), json!(JointKind::Hinge));
    }
    match own {
        Place::Plane(_) => {
            let mut list: Joints2d = stored(world, entity);
            list.links.push(parse::<Joints2d>(fields)?);
            let index = list.links.len() - 1;
            let mut edit = written(list, index)?;
            if world.get::<RigidBody>(entity).is_none() {
                edit.components.push(("RigidBody", json!({})));
            }
            if world.get::<Collider>(entity).is_none() {
                let shape = ColliderShape::Box {
                    half_extents: Vec2::splat(0.5),
                };
                edit.components
                    .push(("Collider", json!(Collider::new(shape))));
            }
            Ok(edit)
        }
        Place::Space(_) => {
            let mut list: Joints3d = stored(world, entity);
            list.links.push(parse::<Joints3d>(fields)?);
            let index = list.links.len() - 1;
            let mut edit = written(list, index)?;
            if world.get::<RigidBody3d>(entity).is_none() {
                edit.components.push(("RigidBody3d", json!({})));
            }
            if world.get::<Collider3d>(entity).is_none() {
                let shape = ColliderShape3d::Box {
                    half_extents: Vec3::splat(0.5),
                };
                edit.components
                    .push(("Collider3d", json!(Collider3d::new(shape))));
            }
            Ok(edit)
        }
    }
}

/// Remplace les points et l'axe du monde par ceux du repère de l'entité ; vérifie `to`.
fn localize(
    world: &mut World,
    own: &Place,
    id: EntityId,
    fields: &Map<String, Value>,
) -> Result<Map<String, Value>, String> {
    let mut out: Map<String, Value> = fields
        .iter()
        .filter(|(k, v)| !v.is_null() && !WORLD_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let to = match out.get("to") {
        None => None,
        Some(v) => {
            let to: EntityId = read(v, "to (attendu : l'ID d'une entité)")?;
            if to == id {
                return Err("« to » désigne l'entité elle-même".to_owned());
            }
            let target = find(world, to)?;
            Some(place(world, target, to)?)
        }
    };
    if let Some(at) = fields.get("at").filter(|v| !v.is_null()) {
        out.insert("anchor".into(), own.local_point(at, "at")?);
    }
    if let Some(at) = fields.get("to_at").filter(|v| !v.is_null()) {
        let point = match &to {
            Some(other) => other.local_point(at, "to_at")?,
            None => at.clone(),
        };
        out.insert("to_anchor".into(), point);
    }
    let axis = match (fields.get("axis").filter(|v| !v.is_null()), own) {
        (Some(axis), _) => Some(own.local_axis(axis)?),
        (None, Place::Space(_)) => Some(own.local_axis(&json!([0, 1, 0]))?),
        (None, Place::Plane(_)) => Some(own.local_axis(&json!([1, 0]))?),
    };
    if let Some(axis) = axis {
        out.insert("axis".into(), axis);
    }
    Ok(out)
}

/// Change une articulation existante : chaque champ donné remplace l'ancien, `null` l'enlève.
/// Points et axe comme dans [`add_joint`].
///
/// # Errors
/// Articulation inexistante, ou réglage refusé.
pub fn change_joint(
    world: &mut World,
    id: EntityId,
    index: usize,
    fields: &Map<String, Value>,
) -> Result<JointEdit, String> {
    let entity = find(world, id)?;
    let own = place(world, entity, id)?;
    let mut changes = localize(world, &own, id, fields)?;
    if fields.get("axis").is_none_or(Value::is_null) {
        changes.remove("axis");
    }
    for (key, value) in fields {
        if value.is_null() && !WORLD_KEYS.contains(&key.as_str()) {
            changes.insert(key.clone(), Value::Null);
        }
    }
    match own {
        Place::Plane(_) => patch::<Joints2d>(world, entity, id, index, changes),
        Place::Space(_) => patch::<Joints3d>(world, entity, id, index, changes),
    }
}

fn known<L: List>(world: &World, entity: Entity, id: EntityId, index: usize) -> Result<L, String> {
    let mut list: L = stored(world, entity);
    match list.links().len() {
        0 => Err(format!("l'entité {id} ne porte aucune articulation")),
        n if index >= n => Err(format!(
            "l'entité {id} n'a pas d'articulation {index} (de 0 à {})",
            n - 1
        )),
        _ => Ok(list),
    }
}

fn patch<L: List>(
    world: &World,
    entity: Entity,
    id: EntityId,
    index: usize,
    changes: Map<String, Value>,
) -> Result<JointEdit, String> {
    let mut list: L = known(world, entity, id, index)?;
    let Value::Object(mut fields) =
        serde_json::to_value(&list.links()[index]).map_err(|e| e.to_string())?
    else {
        return Err("articulation illisible".to_owned());
    };
    for (key, value) in changes {
        if value.is_null() {
            fields.remove(&key);
        } else {
            fields.insert(key, value);
        }
    }
    list.links()[index] = parse::<L>(fields)?;
    written(list, index)
}

/// Enlève une articulation, ou toutes celles que porte l'entité.
///
/// # Errors
/// Aucune articulation à ce rang.
pub fn remove_joint(
    world: &mut World,
    id: EntityId,
    index: Option<usize>,
) -> Result<JointEdit, String> {
    fn without<L: List>(
        world: &World,
        entity: Entity,
        id: EntityId,
        index: Option<usize>,
    ) -> Result<JointEdit, String> {
        let mut list: L = known(world, entity, id, index.unwrap_or(0))?;
        match index {
            Some(i) => {
                list.links().remove(i);
            }
            None => list.links().clear(),
        }
        written(list, index.unwrap_or(0))
    }
    let entity = find(world, id)?;
    match place(world, entity, id)? {
        Place::Plane(_) => without::<Joints2d>(world, entity, id, index),
        Place::Space(_) => without::<Joints3d>(world, entity, id, index),
    }
}

/// Ce que font les articulations portées par l'entité : vide avant le premier tick.
///
/// # Errors
/// Entité introuvable.
pub fn joint_states(world: &mut World, id: EntityId) -> Result<Vec<JointState>, String> {
    let entity = find(world, id)?;
    let deep = world
        .get_resource::<Physics3d>()
        .map(|p| p.joint_states(entity))
        .unwrap_or_default();
    if !deep.is_empty() {
        return Ok(deep);
    }
    Ok(world
        .get_resource::<Physics>()
        .map(|p| p.joint_states(entity))
        .unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn world_points_become_local_anchors() {
        let mut world = World::new();
        let door = EntityId(1);
        world.spawn((
            door,
            Transform3d {
                translation: Vec3::new(5.0, 1.0, 0.0),
                rotation: Vec3::new(0.0, 90.0, 0.0),
                scale: Vec3::new(2.0, 1.0, 1.0),
                ..Transform3d::IDENTITY
            },
        ));
        let edit = add_joint(
            &mut world,
            door,
            &fields(json!({ "at": [5, 1, 1], "axis": [0, 0, 1], "kind": "slider" })),
        )
        .unwrap();
        let names: Vec<&str> = edit.components.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, ["Joints3d", "RigidBody3d", "Collider3d"]);
        let list: Joints3d = serde_json::from_value(edit.components[0].1.clone()).unwrap();
        // Un tour de 90° autour de Y : l'axe X de l'objet pointe vers -Z.
        let link = list.links[0];
        assert!(
            link.anchor.abs_diff_eq(Vec3::new(-0.5, 0.0, 0.0), 1e-5),
            "{}",
            link.anchor
        );
        assert!(link.axis.abs_diff_eq(Vec3::NEG_X, 1e-5), "{}", link.axis);
    }

    #[test]
    fn a_joint_is_changed_then_removed_and_mistakes_are_explained() {
        let mut world = World::new();
        let id = EntityId(3);
        let e = world.spawn((id, Transform::IDENTITY)).id();
        let none = change_joint(&mut world, id, 0, &Map::new()).unwrap_err();
        assert!(none.contains("aucune articulation"), "{none}");
        let edit = add_joint(&mut world, id, &fields(json!({ "limits": [0, 90] }))).unwrap();
        let list: Joints2d = serde_json::from_value(edit.components[0].1.clone()).unwrap();
        world.entity_mut(e).insert(list);
        let edit = change_joint(
            &mut world,
            id,
            0,
            &fields(json!({ "limits": null, "motor": { "speed": 30 } })),
        )
        .unwrap();
        let link = &edit.components[0].1["links"][0];
        assert!(
            link.get("limits").is_none() && link["motor"]["speed"] == 30.0,
            "{link}"
        );
        assert_eq!(remove_joint(&mut world, id, None).unwrap().count, 0);
        for (bad, word) in [
            (json!({ "at": [1, 2, 3] }), "[x, y]"),
            (json!({ "to": 3 }), "elle-même"),
            (json!({ "to": 9 }), "9"),
            (json!({ "kind": "rope", "limits": [0, 1] }), "limits"),
            (json!({ "vitesse": 3 }), "vitesse"),
        ] {
            let e = add_joint(&mut world, id, &fields(bad)).unwrap_err();
            assert!(e.contains(word), "{e}");
        }
    }
}
