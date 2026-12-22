//! Phase 127 : gestes du corps pour les scripts (`anim.look_at`, `anim.reach`, `anim.hold`,
//! `anim.release`) et choix du point touché, partagé avec les outils MCP.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use mlua::Value as LuaValue;
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{BoneSocket, Parent, Transform3d};
use serde_json::{Value, json};

use crate::api::{ApiContext, apply, runtime, to_id};

/// Point de `target` que `actor` touche naturellement (la surface la plus proche de sa
/// poitrine), et direction sortante, dans le repère de `target`. Sans `Collider3d` : son
/// origine.
#[must_use]
pub fn hand_point(world: &World, actor: Entity, target: Entity) -> (Vec3, Option<Vec3>) {
    let place = |e: Entity| world.get::<Transform3d>(e).copied().unwrap_or_default();
    let (me, at) = (place(actor), place(target));
    let Some(collider) = world.get::<se_physics::Collider3d>(target) else {
        return (Vec3::ZERO, None);
    };
    let chest = me.matrix().transform_point3(Vec3::Y * 1.2);
    let from = at.quat().inverse() * (chest - at.translation);
    let (point, normal) = se_physics::touch_point(&collider.shape, at.scale, from);
    (point / at.scale.max(Vec3::splat(1e-3)), Some(normal))
}

/// Main la plus proche du point `at` (monde) : `true` pour la droite.
#[must_use]
pub fn nearest_hand(world: &World, actor: Entity, at: Vec3) -> bool {
    world
        .get::<Transform3d>(actor)
        .is_none_or(|me| (at - me.translation).dot(me.quat() * Vec3::X) >= 0.0)
}

fn point(value: &LuaValue) -> mlua::Result<Option<Vec3>> {
    let LuaValue::Table(t) = value else {
        return Ok(None);
    };
    let axis = |name: &str| {
        t.get::<Option<f32>>(name)?.ok_or_else(|| {
            mlua::Error::runtime(format!(
                "anim : point {{x, y, z}} attendu, « {name} » manque"
            ))
        })
    };
    Ok(Some(Vec3::new(axis("x")?, axis("y")?, axis("z")?)))
}

fn set(ctx: &ApiContext<'_>, id: EntityId, name: &str, value: Value) -> mlua::Result<()> {
    apply(
        ctx,
        Command::SetComponent {
            id,
            name: name.to_owned(),
            value,
        },
    )?;
    Ok(())
}

/// `anim.look_at(id, cible)`.
pub(crate) fn look_at(ctx: &ApiContext<'_>, id: &LuaValue, target: &LuaValue) -> mlua::Result<()> {
    let look = match point(target)? {
        Some(p) => json!({ "point": p }),
        None => json!({ "target": to_id(target)?.0 }),
    };
    set(ctx, to_id(id)?, se_ecs::LOOK_AT, look)
}

/// `anim.reach(id, cible, main?)`.
pub(crate) fn reach(
    ctx: &ApiContext<'_>,
    id: &LuaValue,
    target: &LuaValue,
    hand: Option<&str>,
) -> mlua::Result<()> {
    let id = to_id(id)?;
    let side = match hand {
        None => None,
        Some("right") => Some(true),
        Some("left") => Some(false),
        Some(other) => {
            return Err(mlua::Error::runtime(format!(
                "anim.reach : main « {other} » inconnue (\"right\" ou \"left\")"
            )));
        }
    };
    let value = {
        let mut world = ctx.world.borrow_mut();
        let me = entity_by_id(&mut world, id).map_err(runtime)?;
        let (goal, at) = match point(target)? {
            Some(p) => (json!({ "point": p }), p),
            None => {
                let target = to_id(target)?;
                let e = entity_by_id(&mut world, target).map_err(runtime)?;
                let (p, normal) = hand_point(&world, me, e);
                let at = world
                    .get::<Transform3d>(e)
                    .map_or(p, |t| t.matrix().transform_point3(p));
                (
                    json!({ "target": target.0, "point": p, "normal": normal }),
                    at,
                )
            }
        };
        let right = side.unwrap_or_else(|| nearest_hand(&world, me, at));
        // L'autre main garde ce qu'elle touche déjà.
        let mut value = world
            .get::<se_ecs::Reach>(me)
            .filter(|r| !r.auto)
            .and_then(|r| serde_json::to_value(r).ok())
            .unwrap_or_else(|| json!({}));
        value[if right { "right" } else { "left" }] = goal;
        value
    };
    set(ctx, id, se_ecs::REACH, value)
}

/// `anim.hold(id, objet, os?)`.
pub(crate) fn hold(
    ctx: &ApiContext<'_>,
    id: &LuaValue,
    item: &LuaValue,
    bone: Option<&str>,
) -> mlua::Result<()> {
    let (id, item) = (to_id(id)?, to_id(item)?);
    let scale = {
        let mut world = ctx.world.borrow_mut();
        let e = entity_by_id(&mut world, item).map_err(runtime)?;
        world.get::<Transform3d>(e).map_or(Vec3::ONE, |t| t.scale)
    };
    let local = json!({ "translation": [0, 0, 0], "scale": scale });
    apply(
        ctx,
        Command::Batch {
            label: "objet tenu (script)".into(),
            commands: vec![
                Command::SetComponent {
                    id: item,
                    name: "BoneSocket".into(),
                    value: json!({ "bone": bone.unwrap_or("main_droite") }),
                },
                Command::SetComponent {
                    id: item,
                    name: "Parent".into(),
                    value: json!({ "id": id.0, "local": local }),
                },
            ],
        },
    )?;
    Ok(())
}

/// `anim.release(id, quoi?)` : `"hands"`, `"gaze"`, `"items"`, ou tout.
pub(crate) fn release(ctx: &ApiContext<'_>, id: &LuaValue, what: Option<&str>) -> mlua::Result<()> {
    if let Some(other) = what.filter(|w| !["hands", "gaze", "items"].contains(w)) {
        return Err(mlua::Error::runtime(format!(
            "anim.release : « {other} » inconnu (\"hands\", \"gaze\" ou \"items\")"
        )));
    }
    let id = to_id(id)?;
    let wants = |name: &str| what.is_none_or(|w| w == name);
    let commands: Vec<Command> = {
        let mut world = ctx.world.borrow_mut();
        let me = entity_by_id(&mut world, id).map_err(runtime)?;
        let mut remove: Vec<(EntityId, &str)> = Vec::new();
        if wants("hands") && world.get::<se_ecs::Reach>(me).is_some() {
            remove.push((id, se_ecs::REACH));
        }
        if wants("gaze") && world.get::<se_ecs::LookAt>(me).is_some() {
            remove.push((id, se_ecs::LOOK_AT));
        }
        if wants("items") {
            let mut query = world.query::<(&EntityId, &Parent, &BoneSocket)>();
            let mut held: Vec<EntityId> = query
                .iter(&world)
                .filter(|(_, p, _)| p.id == id)
                .map(|(item, ..)| *item)
                .collect();
            held.sort_unstable();
            for item in held {
                remove.extend([(item, "BoneSocket"), (item, "Parent")]);
            }
        }
        remove
            .into_iter()
            .map(|(id, name)| Command::RemoveComponent {
                id,
                name: name.to_owned(),
            })
            .collect()
    };
    if commands.is_empty() {
        return Ok(());
    }
    apply(
        ctx,
        Command::Batch {
            label: "gestes relâchés (script)".into(),
            commands,
        },
    )?;
    Ok(())
}
