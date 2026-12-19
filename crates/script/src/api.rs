//! API moteur exposée aux scripts : `entity`, `world`, `input`, `log`.
//!
//! Les fonctions sont créées pour la durée d'un tick (`Lua::scope`) : elles empruntent le
//! monde ECS sans copie, et un script qui garderait une référence vers elles ne peut plus
//! s'en servir après le tick.

use std::cell::RefCell;

use bevy_ecs::world::World;
use mlua::{Lua, Table, Value as LuaValue, Variadic};
use se_command::{Command, EntityId, entity_by_id, existing_ids};
use se_core::{PressedKeys, Tick};
use se_ecs::{ComponentRegistry, SerializedComponents};

use crate::convert::{json_to_lua, lua_to_json};
use crate::{LogLevel, ScriptLogs};

/// Ce que l'API emprunte pendant un tick.
pub(crate) struct ApiContext<'a> {
    pub world: RefCell<&'a mut World>,
    pub registry: &'a ComponentRegistry,
    pub logs: RefCell<&'a mut ScriptLogs>,
    /// Script en cours d'exécution (pour attribuer les messages).
    pub current: RefCell<String>,
}

fn to_id(value: &LuaValue) -> mlua::Result<EntityId> {
    let n = match value {
        LuaValue::Integer(i) => *i as f64,
        LuaValue::Number(n) => *n,
        other => {
            return Err(mlua::Error::runtime(format!(
                "ID d'entité attendu (nombre), reçu : {}",
                other.type_name()
            )));
        }
    };
    if n < 1.0 || n.fract() != 0.0 {
        return Err(mlua::Error::runtime(format!(
            "ID d'entité invalide : {n} (entier ≥ 1 attendu)"
        )));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(EntityId(n as u64))
}

fn runtime<E: std::fmt::Display>(e: E) -> mlua::Error {
    mlua::Error::runtime(e.to_string())
}

fn apply(ctx: &ApiContext<'_>, command: Command) -> mlua::Result<Option<EntityId>> {
    let mut world = ctx.world.borrow_mut();
    command
        .apply(&mut world, ctx.registry)
        .map(|(out, _)| out.entity)
        .map_err(runtime)
}

fn display(value: &LuaValue) -> String {
    match value {
        LuaValue::Nil => "nil".to_owned(),
        LuaValue::Boolean(b) => b.to_string(),
        LuaValue::Integer(i) => i.to_string(),
        LuaValue::Number(n) => n.to_string(),
        LuaValue::String(s) => s.to_string_lossy(),
        other => {
            lua_to_json(other, 0).map_or_else(|_| other.type_name().to_owned(), |v| v.to_string())
        }
    }
}

/// Remplit `api` (tables `entity`, `world`, `log`) puis exécute `f` ; les fonctions sont
/// invalidées en sortie.
pub(crate) fn with_api<R>(
    lua: &Lua,
    api: &Table,
    ctx: &ApiContext<'_>,
    f: impl FnOnce() -> R,
) -> mlua::Result<R> {
    lua.scope(|scope| {
        let entity = lua.create_table()?;
        entity.set(
            "get",
            scope.create_function(|lua, (id, name): (LuaValue, String)| {
                let id = to_id(&id)?;
                let mut world = ctx.world.borrow_mut();
                let e = entity_by_id(&mut world, id).map_err(runtime)?;
                match ctx.registry.get(&world, e, &name).map_err(runtime)? {
                    Some(v) => json_to_lua(lua, &v),
                    None => Ok(LuaValue::Nil),
                }
            })?,
        )?;
        entity.set(
            "set",
            scope.create_function(|_, (id, name, value): (LuaValue, String, LuaValue)| {
                let value = lua_to_json(&value, 0)?;
                apply(
                    ctx,
                    Command::SetComponent {
                        id: to_id(&id)?,
                        name,
                        value,
                    },
                )?;
                Ok(())
            })?,
        )?;
        entity.set(
            "remove",
            scope.create_function(|_, (id, name): (LuaValue, String)| {
                apply(
                    ctx,
                    Command::RemoveComponent {
                        id: to_id(&id)?,
                        name,
                    },
                )?;
                Ok(())
            })?,
        )?;
        entity.set(
            "create",
            scope.create_function(|_, components: Option<Table>| {
                let mut map = SerializedComponents::new();
                if let Some(t) = components {
                    for pair in t.pairs::<String, LuaValue>() {
                        let (k, v) = pair?;
                        map.insert(k, lua_to_json(&v, 0)?);
                    }
                }
                let id = apply(
                    ctx,
                    Command::CreateEntity {
                        id: None,
                        components: map,
                        scene_order: None,
                    },
                )?;
                Ok(id.map_or(0, |i| i.0))
            })?,
        )?;
        entity.set(
            "delete",
            scope.create_function(|_, id: LuaValue| {
                apply(ctx, Command::DeleteEntity { id: to_id(&id)? })?;
                Ok(())
            })?,
        )?;
        entity.set(
            "exists",
            scope.create_function(|_, id: LuaValue| {
                let id = to_id(&id)?;
                Ok(entity_by_id(&mut ctx.world.borrow_mut(), id).is_ok())
            })?,
        )?;
        entity.set_readonly(true);

        let world_t = lua.create_table()?;
        world_t.set(
            "query",
            scope.create_function(|_, names: Variadic<String>| {
                let mut world = ctx.world.borrow_mut();
                for name in names.iter() {
                    if !ctx.registry.contains(name) {
                        return Err(runtime(format!(
                            "composant « {name} » inconnu ; composants enregistrés : {}",
                            ctx.registry.names().join(", ")
                        )));
                    }
                }
                let mut out = Vec::new();
                for id in existing_ids(&mut world) {
                    let Ok(e) = entity_by_id(&mut world, id) else {
                        continue;
                    };
                    let all = names
                        .iter()
                        .all(|n| ctx.registry.get(&world, e, n).is_ok_and(|v| v.is_some()));
                    if all {
                        out.push(id.0);
                    }
                }
                Ok(out)
            })?,
        )?;
        world_t.set(
            "tick",
            scope.create_function(|_, ()| {
                Ok(ctx.world.borrow().get_resource::<Tick>().map_or(0, |t| t.0))
            })?,
        )?;
        world_t.set_readonly(true);

        let input = lua.create_table()?;
        input.set(
            "key_down",
            scope.create_function(|_, key: String| {
                let key = key.to_lowercase();
                Ok(ctx
                    .world
                    .borrow()
                    .get_resource::<PressedKeys>()
                    .is_some_and(|k| k.0.contains(&key)))
            })?,
        )?;
        input.set_readonly(true);

        let log = lua.create_table()?;
        for (name, level) in [
            ("info", LogLevel::Info),
            ("warn", LogLevel::Warn),
            ("error", LogLevel::Error),
        ] {
            log.set(
                name,
                scope.create_function(move |_, args: Variadic<LuaValue>| {
                    let text: Vec<String> = args.iter().map(display).collect();
                    let file = ctx.current.borrow().clone();
                    ctx.logs
                        .borrow_mut()
                        .push(level, &file, None, text.join(" "));
                    Ok(())
                })?,
            )?;
        }
        log.set_readonly(true);

        api.set_readonly(false);
        api.raw_set("entity", entity)?;
        api.raw_set("world", world_t)?;
        api.raw_set("log", log)?;
        api.raw_set("input", input)?;
        api.set_readonly(true);
        Ok(f())
    })
}
