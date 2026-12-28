//! API Luau des événements (phase 135) : `timer`, `message`, `zone`.
//!
//! Aucune fonction Luau n'est gardée : les minuteries et les abonnements retiennent un nom de
//! fonction dans l'ECS ([`ScriptState`]), au nom du script en cours (l'entité `self`, ou le
//! script global).

use mlua::{Lua, Scope, Table, Value as LuaValue};
use se_command::{Command, EntityId, Signal, Signals, entity_by_id};
use serde_json::Value;

use crate::api::{ApiContext, apply, runtime, to_id};
use crate::component::Script;
use crate::convert::lua_to_json;
use crate::state::{GlobalScriptStates, ScriptState, TimerRef};
use crate::zone::{Zone, ZoneOccupants};

/// État du script en cours : composant de l'entité, ou ressource des scripts globaux.
fn read_state(ctx: &ApiContext<'_>) -> mlua::Result<ScriptState> {
    let path = ctx.current.borrow().clone();
    let mut world = ctx.world.borrow_mut();
    let state = match ctx.entity.get() {
        Some(id) => {
            let e = entity_by_id(&mut world, id).map_err(runtime)?;
            world
                .get::<ScriptState>(e)
                .and_then(|s| s.of(&path))
                .cloned()
        }
        None => world
            .get_resource::<GlobalScriptStates>()
            .and_then(|g| g.0.get(&path).cloned()),
    };
    Ok(state
        .filter(|s| s.script == path)
        .unwrap_or_else(|| ScriptState::new(&path)))
}

fn write_state(ctx: &ApiContext<'_>, state: ScriptState) -> mlua::Result<()> {
    match ctx.entity.get() {
        Some(id) => {
            let mut world = ctx.world.borrow_mut();
            let e = entity_by_id(&mut world, id).map_err(runtime)?;
            // Le script en cours ne change que sa part : les autres scripts de l'objet gardent
            // la leur.
            let first = (world.get::<Script>(e)).is_none_or(|s| s.path == state.script);
            let mut all = world.get::<ScriptState>(e).cloned().unwrap_or_default();
            let state = if first {
                ScriptState {
                    others: all.others,
                    ..state
                }
            } else {
                all.others.insert(state.script.clone(), state);
                all
            };
            drop(world);
            let value = serde_json::to_value(state).map_err(runtime)?;
            apply(
                ctx,
                Command::SetComponent {
                    id,
                    name: "ScriptState".to_owned(),
                    value,
                },
            )?;
        }
        None => {
            ctx.world
                .borrow_mut()
                .get_resource_or_insert_with(GlobalScriptStates::default)
                .0
                .insert(state.script.clone(), state);
        }
    }
    Ok(())
}

fn check_function(ctx: &ApiContext<'_>, function: &str) -> mlua::Result<()> {
    (ctx.has_function)(&ctx.current.borrow(), function).map_err(runtime)
}

fn timer_ref(value: &LuaValue) -> mlua::Result<TimerRef> {
    match value {
        LuaValue::String(s) => Ok(TimerRef::Function(s.to_string_lossy())),
        #[allow(clippy::cast_sign_loss)]
        LuaValue::Integer(i) if *i > 0 => Ok(TimerRef::Id(*i as u64)),
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        LuaValue::Number(n) if *n >= 1.0 => Ok(TimerRef::Id(*n as u64)),
        other => Err(runtime(format!(
            "minuterie attendue : son numéro (renvoyé par timer.after) ou le nom de sa \
             fonction, reçu : {}",
            other.type_name()
        ))),
    }
}

fn json_arg(value: Option<LuaValue>) -> mlua::Result<Value> {
    value.map_or(Ok(Value::Null), |v| lua_to_json(&v, 0))
}

/// Table `timer`, valable le temps d'un tick.
pub(crate) fn timer_table<'scope, 'env: 'scope, 'w>(
    lua: &Lua,
    scope: &'scope Scope<'scope, 'env>,
    ctx: &'env ApiContext<'w>,
) -> mlua::Result<Table> {
    let timer = lua.create_table()?;
    for (name, repeat) in [("after", false), ("every", true)] {
        timer.set(
            name,
            scope.create_function(
                move |_, (seconds, function, data): (f64, String, Option<LuaValue>)| {
                    check_function(ctx, &function)?;
                    let data = json_arg(data)?;
                    let mut state = read_state(ctx)?;
                    let id = state
                        .add_timer(&function, seconds, repeat, data)
                        .map_err(|e| runtime(format!("timer.{name} : {e}")))?;
                    write_state(ctx, state)?;
                    Ok(id)
                },
            )?,
        )?;
    }
    timer.set(
        "cancel",
        scope.create_function(|_, which: LuaValue| {
            let which = timer_ref(&which)?;
            let mut state = read_state(ctx)?;
            let n = state.cancel(&which);
            if n > 0 {
                write_state(ctx, state)?;
            }
            Ok(n)
        })?,
    )?;
    timer.set(
        "remaining",
        scope.create_function(|_, which: LuaValue| {
            Ok(read_state(ctx)?.remaining(&timer_ref(&which)?))
        })?,
    )?;
    timer.set_readonly(true);
    Ok(timer)
}

fn push_message(
    ctx: &ApiContext<'_>,
    to: Option<EntityId>,
    name: String,
    data: Option<LuaValue>,
) -> mlua::Result<()> {
    let data = json_arg(data)?;
    ctx.world
        .borrow_mut()
        .get_resource_or_insert_with(Signals::default)
        .push(Signal::Message {
            name,
            data,
            from: ctx.entity.get(),
            to,
        });
    Ok(())
}

/// Début du nom interne des messages venus du réseau. Refusé dans `message.*` : un client ne
/// peut pas se faire passer pour un script du serveur, ni l'inverse.
pub const NET_MESSAGE_PREFIX: &str = "net:";

fn check_local_name(name: &str) -> mlua::Result<()> {
    if name.starts_with(NET_MESSAGE_PREFIX) {
        return Err(runtime(format!(
            "message « {name} » : le début « {NET_MESSAGE_PREFIX} » est réservé au réseau ; \
             utiliser net.on, net.send, net.broadcast ou net.to_server"
        )));
    }
    Ok(())
}

fn subscribe(ctx: &ApiContext<'_>, name: &str, function: &str) -> mlua::Result<()> {
    check_function(ctx, function)?;
    let mut state = read_state(ctx)?;
    state.subscribe(name, function);
    write_state(ctx, state)
}

fn unsubscribe(ctx: &ApiContext<'_>, name: &str, function: Option<&str>) -> mlua::Result<usize> {
    let mut state = read_state(ctx)?;
    let n = state.unsubscribe(name, function);
    if n > 0 {
        write_state(ctx, state)?;
    }
    Ok(n)
}

/// Table `net` : abonnements aux messages du réseau. L'envoi vient de `se_script_api`.
pub(crate) fn net_table<'scope, 'env: 'scope, 'w>(
    lua: &Lua,
    scope: &'scope Scope<'scope, 'env>,
    ctx: &'env ApiContext<'w>,
) -> mlua::Result<Table> {
    let net = lua.create_table()?;
    net.set(
        "on",
        scope.create_function(|_, (name, function): (String, String)| {
            subscribe(ctx, &format!("{NET_MESSAGE_PREFIX}{name}"), &function)
        })?,
    )?;
    net.set(
        "off",
        scope.create_function(|_, (name, function): (String, Option<String>)| {
            let name = format!("{NET_MESSAGE_PREFIX}{name}");
            unsubscribe(ctx, &name, function.as_deref())
        })?,
    )?;
    Ok(net)
}

/// Table `message`, valable le temps d'un tick.
pub(crate) fn message_table<'scope, 'env: 'scope, 'w>(
    lua: &Lua,
    scope: &'scope Scope<'scope, 'env>,
    ctx: &'env ApiContext<'w>,
) -> mlua::Result<Table> {
    let message = lua.create_table()?;
    message.set(
        "on",
        scope.create_function(|_, (name, function): (String, String)| {
            check_local_name(&name)?;
            subscribe(ctx, &name, &function)
        })?,
    )?;
    message.set(
        "off",
        scope.create_function(|_, (name, function): (String, Option<String>)| {
            unsubscribe(ctx, &name, function.as_deref())
        })?,
    )?;
    message.set(
        "send",
        scope.create_function(
            |_, (id, name, data): (LuaValue, String, Option<LuaValue>)| {
                let id = to_id(&id)?;
                check_local_name(&name)?;
                entity_by_id(&mut ctx.world.borrow_mut(), id).map_err(runtime)?;
                push_message(ctx, Some(id), name, data)
            },
        )?,
    )?;
    message.set(
        "broadcast",
        scope.create_function(|_, (name, data): (String, Option<LuaValue>)| {
            check_local_name(&name)?;
            push_message(ctx, None, name, data)
        })?,
    )?;
    message.set_readonly(true);
    Ok(message)
}

fn occupants(ctx: &ApiContext<'_>, id: &LuaValue) -> mlua::Result<Vec<u64>> {
    let id = to_id(id)?;
    let mut world = ctx.world.borrow_mut();
    let e = entity_by_id(&mut world, id).map_err(runtime)?;
    if world.get::<Zone>(e).is_none() {
        return Err(runtime(format!(
            "l'entité {id} n'a pas de Zone ; en ajouter une : entity.set({id}, \"Zone\", \
             {{ size = {{ 4, 3, 4 }} }})"
        )));
    }
    Ok(world
        .get::<ZoneOccupants>(e)
        .map(|o| o.0.iter().map(|i| i.0).collect())
        .unwrap_or_default())
}

/// Table `zone`, valable le temps d'un tick.
pub(crate) fn zone_table<'scope, 'env: 'scope, 'w>(
    lua: &Lua,
    scope: &'scope Scope<'scope, 'env>,
    ctx: &'env ApiContext<'w>,
) -> mlua::Result<Table> {
    let zone = lua.create_table()?;
    zone.set(
        "inside",
        scope.create_function(|_, id: LuaValue| occupants(ctx, &id))?,
    )?;
    zone.set(
        "count",
        scope.create_function(|_, id: LuaValue| Ok(occupants(ctx, &id)?.len()))?,
    )?;
    zone.set_readonly(true);
    Ok(zone)
}
