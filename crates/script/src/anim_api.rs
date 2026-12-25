//! API Luau `anim.*` (phase 31) : raccourcis vers les composants d'animation avancée
//! (`AnimGraph`, `Emote`, `Ragdoll`, `Interaction`), écrits par `Command` comme
//! `entity.set`. L'état reste dans l'ECS ; sans `se_anim` installé, l'erreur dit quel
//! composant manque.
//!
//! - `anim.set_param(id, nom, valeur)` : paramètre du graphe (nombre ou booléen).
//! - `anim.trigger(id, nom)` : déclencheur (consommé par la transition).
//! - `anim.play_emote(id, clip, masque?)` : émote, masque = liste d'os racines.
//! - `anim.ragdoll(id, impulsion?)` : ragdoll, impulsion = `{x, y, z}` en m/s.
//! - `anim.start_interaction(a, b, clip?)` : interaction à deux (défaut : poignée de main).
//! - `anim.push(id, vitesse, os?)` : poussée du ragdoll actif (phase 33 bis), vitesse =
//!   `{x, y, z}` en m/s ; il titube, se rattrape ou tombe en se protégeant, puis se relève.
//! - `anim.trip(id, sens)` : croc-en-jambe (pieds balayés dans `sens`).
//! - `anim.ragdoll_state(id)` : `"standing"`, `"stumbling"`, `"falling"`, `"down"` ou
//!   `"getting_up"` (`"standing"` sans ragdoll actif).
//! - `anim.look_at`, `anim.reach`, `anim.hold`, `anim.release` (phase 127) : regard, mains
//!   posées et objets tenus.
//! - `anim.stride(id, actif?)`, `anim.gait(id, mesurer?)` (phase 190) : marche d'une vraie
//!   personne, et ses mesures pendant la partie.

use mlua::{Lua, Scope, Table, Value as LuaValue};
use se_command::Command;
use serde_json::{Value, json};

use crate::api::{ApiContext, apply, runtime, to_id};
use crate::convert::{json_to_lua, lua_to_json};
use crate::gestures;

fn number(value: &LuaValue) -> mlua::Result<f64> {
    match value {
        LuaValue::Integer(i) => Ok(*i as f64),
        LuaValue::Number(n) => Ok(*n),
        LuaValue::Boolean(b) => Ok(if *b { 1.0 } else { 0.0 }),
        other => Err(mlua::Error::runtime(format!(
            "anim : valeur attendue (nombre ou booléen), reçu : {}",
            other.type_name()
        ))),
    }
}

fn set(ctx: &ApiContext<'_>, id: &LuaValue, name: &str, value: Value) -> mlua::Result<()> {
    apply(
        ctx,
        Command::SetComponent {
            id: to_id(id)?,
            name: name.to_owned(),
            value,
        },
    )?;
    Ok(())
}

fn set_param(ctx: &ApiContext<'_>, id: &LuaValue, name: &str, value: f64) -> mlua::Result<()> {
    let eid = to_id(id)?;
    let mut graph = {
        let mut world = ctx.world.borrow_mut();
        let e = se_command::entity_by_id(&mut world, eid).map_err(runtime)?;
        ctx.registry
            .get(&world, e, "AnimGraph")
            .map_err(runtime)?
            .ok_or_else(|| {
                mlua::Error::runtime(format!(
                    "anim.set_param : l'entité {} n'a pas d'AnimGraph ; ajouter d'abord entity.set(id, \"AnimGraph\", {{graph = \"anim/x.seanimgraph\"}})",
                    eid.0
                ))
            })?
    };
    if let Some(obj) = graph.as_object_mut() {
        let params = obj.entry("params").or_insert_with(|| json!({}));
        if let Some(p) = params.as_object_mut() {
            p.insert(name.to_owned(), json!(value));
        }
    }
    set(ctx, id, "AnimGraph", graph)
}

fn vec3(t: Option<Table>) -> mlua::Result<[f64; 3]> {
    Ok(match t {
        Some(t) => [
            t.get::<Option<f64>>("x")?.unwrap_or(0.0),
            t.get::<Option<f64>>("y")?.unwrap_or(0.0),
            t.get::<Option<f64>>("z")?.unwrap_or(0.0),
        ],
        None => [0.0; 3],
    })
}

/// Composant `ActiveRagdoll` actuel (objet vide s'il manque : valeurs par défaut).
fn active_ragdoll(ctx: &ApiContext<'_>, id: &LuaValue) -> mlua::Result<Value> {
    let eid = to_id(id)?;
    let mut world = ctx.world.borrow_mut();
    let e = se_command::entity_by_id(&mut world, eid).map_err(runtime)?;
    if !ctx.registry.contains("ActiveRagdoll") {
        return Err(mlua::Error::runtime(
            "anim : ragdoll actif non installé (se_anim::install_anim)",
        ));
    }
    Ok(ctx
        .registry
        .get(&world, e, "ActiveRagdoll")
        .map_err(runtime)?
        .unwrap_or_else(|| json!({})))
}

fn ragdoll_impulse(
    ctx: &ApiContext<'_>,
    id: &LuaValue,
    field: &str,
    v: [f64; 3],
    bone: Option<String>,
) -> mlua::Result<()> {
    let mut rag = active_ragdoll(ctx, id)?;
    if let Some(o) = rag.as_object_mut() {
        o.insert(field.to_owned(), json!(v));
        if let Some(b) = bone {
            o.insert("push_bone".into(), json!(b));
        }
    }
    set(ctx, id, "ActiveRagdoll", rag)
}

/// Composant `name` de l'entité, `None` s'il manque.
fn current(ctx: &ApiContext<'_>, id: &LuaValue, name: &str) -> mlua::Result<Option<Value>> {
    let eid = to_id(id)?;
    let mut world = ctx.world.borrow_mut();
    let e = se_command::entity_by_id(&mut world, eid).map_err(runtime)?;
    if !ctx.registry.contains(name) {
        return Err(mlua::Error::runtime(format!(
            "anim : composant « {name} » non installé (se_anim::install_anim)"
        )));
    }
    ctx.registry.get(&world, e, name).map_err(runtime)
}

/// Marche mesurée du personnage : le premier appel commence la mesure et rend `nil`.
fn gait(ctx: &ApiContext<'_>, id: &LuaValue, on: bool) -> mlua::Result<Option<Value>> {
    let probe = current(ctx, id, "GaitProbe")?;
    match (probe, on) {
        (Some(mut probe), true) => Ok(probe.get_mut("result").map(Value::take)),
        (None, true) => set(ctx, id, "GaitProbe", json!({})).map(|()| None),
        (Some(_), false) => {
            apply(
                ctx,
                Command::RemoveComponent {
                    id: to_id(id)?,
                    name: "GaitProbe".to_owned(),
                },
            )?;
            Ok(None)
        }
        (None, false) => Ok(None),
    }
}

/// Table `anim`, valable le temps d'un tick.
pub(crate) fn anim_table<'scope, 'env: 'scope, 'w>(
    lua: &Lua,
    scope: &'scope Scope<'scope, 'env>,
    ctx: &'env ApiContext<'w>,
) -> mlua::Result<Table> {
    let anim = lua.create_table()?;
    anim.set(
        "set_param",
        scope.create_function(|_, (id, name, value): (LuaValue, String, LuaValue)| {
            set_param(ctx, &id, &name, number(&value)?)
        })?,
    )?;
    anim.set(
        "trigger",
        scope
            .create_function(|_, (id, name): (LuaValue, String)| set_param(ctx, &id, &name, 1.0))?,
    )?;
    anim.set(
        "play_emote",
        scope.create_function(
            |_, (id, clip, mask): (LuaValue, String, Option<LuaValue>)| {
                let mask = match mask {
                    Some(m) => lua_to_json(&m, 0)?,
                    None => json!([]),
                };
                set(ctx, &id, "Emote", json!({ "clip": clip, "mask": mask }))
            },
        )?,
    )?;
    anim.set(
        "ragdoll",
        scope.create_function(|_, (id, impulse): (LuaValue, Option<Table>)| {
            let v = match impulse {
                Some(t) => [
                    t.get::<Option<f64>>("x")?.unwrap_or(0.0),
                    t.get::<Option<f64>>("y")?.unwrap_or(0.0),
                    t.get::<Option<f64>>("z")?.unwrap_or(0.0),
                ],
                None => [0.0; 3],
            };
            set(ctx, &id, "Ragdoll", json!({ "active": true, "impulse": v }))
        })?,
    )?;
    anim.set(
        "push",
        scope.create_function(
            |_, (id, v, bone): (LuaValue, Option<Table>, Option<String>)| {
                ragdoll_impulse(ctx, &id, "push", vec3(v)?, bone)
            },
        )?,
    )?;
    anim.set(
        "trip",
        scope.create_function(|_, (id, v): (LuaValue, Option<Table>)| {
            ragdoll_impulse(ctx, &id, "trip", vec3(v)?, None)
        })?,
    )?;
    anim.set(
        "ragdoll_state",
        scope.create_function(|_, id: LuaValue| {
            let rag = active_ragdoll(ctx, &id)?;
            Ok(rag
                .get("state")
                .and_then(Value::as_str)
                .unwrap_or("standing")
                .to_owned())
        })?,
    )?;
    anim.set(
        "start_interaction",
        scope.create_function(|_, (a, b, clip): (LuaValue, LuaValue, Option<String>)| {
            let (ia, ib) = (to_id(&a)?, to_id(&b)?);
            let value = |partner: u64| {
                let mut v = json!({ "partner": partner });
                if let (Some(c), Some(o)) = (&clip, v.as_object_mut()) {
                    o.insert("clip".into(), json!(c));
                    o.insert("kind".into(), json!(c));
                }
                v
            };
            apply(
                ctx,
                Command::Batch {
                    label: "interaction (script)".into(),
                    commands: vec![
                        Command::SetComponent {
                            id: ia,
                            name: "Interaction".into(),
                            value: value(ib.0),
                        },
                        Command::SetComponent {
                            id: ib,
                            name: "Interaction".into(),
                            value: value(ia.0),
                        },
                    ],
                },
            )?;
            Ok(())
        })?,
    )?;
    anim.set(
        "look_at",
        scope.create_function(|_, (id, target): (LuaValue, LuaValue)| {
            gestures::look_at(ctx, &id, &target)
        })?,
    )?;
    anim.set(
        "reach",
        scope.create_function(
            |_, (id, target, hand): (LuaValue, LuaValue, Option<String>)| {
                gestures::reach(ctx, &id, &target, hand.as_deref())
            },
        )?,
    )?;
    anim.set(
        "hold",
        scope.create_function(
            |_, (id, item, bone): (LuaValue, LuaValue, Option<String>)| {
                gestures::hold(ctx, &id, &item, bone.as_deref())
            },
        )?,
    )?;
    anim.set(
        "release",
        scope.create_function(|_, (id, what): (LuaValue, Option<String>)| {
            gestures::release(ctx, &id, what.as_deref())
        })?,
    )?;
    anim.set(
        "stride",
        scope.create_function(|_, (id, on): (LuaValue, Option<bool>)| {
            let mut stride = current(ctx, &id, "Stride")?.unwrap_or_else(|| json!({}));
            if let Some(o) = stride.as_object_mut() {
                o.insert("enabled".into(), json!(on.unwrap_or(true)));
            }
            set(ctx, &id, "Stride", stride)
        })?,
    )?;
    anim.set(
        "gait",
        scope.create_function(|lua, (id, on): (LuaValue, Option<bool>)| {
            match gait(ctx, &id, on.unwrap_or(true))? {
                Some(result) => json_to_lua(lua, &result),
                None => Ok(LuaValue::Nil),
            }
        })?,
    )?;
    anim.set_readonly(true);
    Ok(anim)
}
