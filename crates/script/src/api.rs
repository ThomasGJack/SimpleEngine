//! API moteur exposée aux scripts : `entity`, `world`, `input`, `audio`, `i18n`, `log`,
//! `anim` (phase 31, voir `anim_api`), `timer`, `message`, `zone` (phase 135, voir
//! `events_api`).
//!
//! Les fonctions sont créées pour la durée d'un tick (`Lua::scope`) : elles empruntent le
//! monde ECS sans copie, et un script qui garderait une référence vers elles ne peut plus
//! s'en servir après le tick.

use std::cell::{Cell, RefCell};

use mlua::{Lua, Table, Value as LuaValue, Variadic};
use se_command::{Command, EntityId, Noise, Noises, SOUND_DB, entity_by_id, existing_ids, id_of};
use se_core::{MousePoint, PressedKeys, Tick};
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, SerializedComponents};

use crate::convert::{json_to_lua, lua_to_json};
use crate::game::{
    AUDIO_LISTENING, AudioRequest, InputRequest, MAX_SCRIPT_PLAYERS, PlayerActions, RumbleRequest,
    ScriptActions, ScriptAudio, ScriptI18n,
};
use crate::{LogLevel, ScriptLogs};

/// Ce que l'API emprunte pendant un tick.
pub(crate) struct ApiContext<'a> {
    pub world: RefCell<&'a mut World>,
    pub registry: &'a ComponentRegistry,
    pub logs: RefCell<&'a mut ScriptLogs>,
    /// Script en cours d'exécution (pour attribuer les messages).
    pub current: RefCell<String>,
    /// Entité dont le script tourne ; `None` pour un script global.
    pub entity: Cell<Option<EntityId>>,
    /// Vrai si la fonction (globale) existe dans le script : minuteries et abonnements
    /// refusent tout de suite un nom inconnu. Renvoie les fonctions connues sinon.
    pub has_function: &'a dyn Fn(&str, &str) -> Result<(), String>,
    /// Phase 157 : fonctions dépassées encore servies.
    pub compat: &'a crate::compat_api::Compat,
}

/// Numéros, triés, des entités dont le nom convient.
fn named(world: &mut World, wanted: impl Fn(&str) -> bool) -> Vec<u64> {
    let mut query = world.query::<(se_ecs::entity::Entity, &se_ecs::Name)>();
    let found: Vec<_> = query
        .iter(world)
        .filter(|(_, name)| wanted(&name.0))
        .map(|(e, _)| e)
        .collect();
    let mut ids: Vec<u64> = found
        .into_iter()
        .filter_map(|e| se_ecs::ensure_id(world, e))
        .map(|id| id.0)
        .collect();
    ids.sort_unstable();
    ids
}

/// « piece », « piece 2 » et « piece_03 » portent tous le nom « piece ».
fn numbered(name: &str, base: &str) -> bool {
    name.strip_prefix(base).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .trim_start_matches([' ', '_', '-'])
                .chars()
                .all(|c| c.is_ascii_digit())
                && rest.ends_with(|c: char| c.is_ascii_digit())
    })
}

pub(crate) fn to_id(value: &LuaValue) -> mlua::Result<EntityId> {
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

pub(crate) fn runtime<E: std::fmt::Display>(e: E) -> mlua::Error {
    mlua::Error::runtime(e.to_string())
}

pub(crate) fn apply(ctx: &ApiContext<'_>, command: Command) -> mlua::Result<Option<EntityId>> {
    let mut world = ctx.world.borrow_mut();
    // L'inverse n'est pas gardé : pas de relecture de l'ancienne valeur (phase 102).
    command
        .apply_forward(&mut world, ctx.registry)
        .map(|out| out.entity)
        .map_err(runtime)
}

pub(crate) fn display(value: &LuaValue) -> String {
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

const NO_I18N: &str = "aucune traduction chargée : ajouter un dossier assets/i18n avec un <langue>.json par langue (outil MCP set_translation)";

const NO_ACTIONS: &str = "aucune action chargée : ajouter assets/input.toml (outil MCP set_input_action) ; en attendant, input.key_down(\"w\")";

fn all_actions(world: &World) -> mlua::Result<&ScriptActions> {
    world
        .get_resource::<ScriptActions>()
        .ok_or_else(|| runtime(NO_ACTIONS))
}

fn all_actions_mut(
    world: &mut World,
) -> mlua::Result<se_ecs::change_detection::Mut<'_, ScriptActions>> {
    world
        .get_resource_mut::<ScriptActions>()
        .ok_or_else(|| runtime(NO_ACTIONS))
}

/// Actions chargées, avec une erreur lisible si `action` n'existe pas.
fn actions<'w>(world: &'w World, action: &str) -> mlua::Result<&'w ScriptActions> {
    let a = all_actions(world)?;
    if a.contains(action) {
        Ok(a)
    } else {
        let known: Vec<&str> = a.known().collect();
        Err(runtime(format!(
            "action « {action} » inconnue ; actions d'input.toml : {}",
            if known.is_empty() {
                "aucune".to_owned()
            } else {
                known.join(", ")
            }
        )))
    }
}

/// Actions d'un joueur (le premier par défaut), en vérifiant que `action` existe.
fn player_actions<'w>(
    world: &'w World,
    action: &str,
    player: Option<u8>,
) -> mlua::Result<&'w PlayerActions> {
    actions(world, action)?
        .player(player.unwrap_or(1))
        .map_err(runtime)
}

fn translator(world: &World) -> mlua::Result<&se_i18n::Translator> {
    world
        .get_resource::<ScriptI18n>()
        .map(|t| &t.0)
        .ok_or_else(|| runtime(NO_I18N))
}

/// Console connue des scripts ; celle par défaut si le jeu n'a pas encore d'audio.
fn with_audio<T>(ctx: &ApiContext<'_>, read: impl FnOnce(&ScriptAudio) -> T) -> T {
    let world = ctx.world.borrow();
    match world.get_resource::<ScriptAudio>() {
        Some(audio) => read(audio),
        None => read(&ScriptAudio::default()),
    }
}

fn check_bus(ctx: &ApiContext<'_>, bus: &str) -> mlua::Result<()> {
    with_audio(ctx, |a| a.check_bus(bus)).map_err(runtime)
}

fn check_asset(path: &str) -> mlua::Result<()> {
    let p = std::path::Path::new(path);
    let ok = !path.is_empty()
        && p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
        && p.extension().is_some_and(|e| e == "ogg" || e == "wav");
    if ok {
        Ok(())
    } else {
        Err(runtime(format!(
            "son « {path} » refusé : chemin relatif aux assets, sans « .. », en .ogg ou .wav (ex. audio/bounce.ogg)"
        )))
    }
}

fn push_audio(ctx: &ApiContext<'_>, request: AudioRequest) {
    ctx.world
        .borrow_mut()
        .get_resource_or_insert_with(ScriptAudio::default)
        .push(request);
}

/// Phase 138 : un son joué par le script d'une entité est un bruit que les PNJ entendent.
fn make_noise(ctx: &ApiContext<'_>) {
    let Some(id) = ctx.entity.get() else {
        return;
    };
    let mut world = ctx.world.borrow_mut();
    let Ok(entity) = entity_by_id(&mut world, id) else {
        return;
    };
    let (position, flat) = match (
        world.get::<se_ecs::Transform3d>(entity),
        world.get::<se_ecs::Transform>(entity),
    ) {
        (Some(t), _) => (t.translation, false),
        (None, Some(t)) => (t.translation.extend(0.0), true),
        (None, None) => return,
    };
    world
        .get_resource_or_insert_with(Noises::default)
        .push(Noise {
            position,
            loudness: SOUND_DB,
            kind: "sound".to_owned(),
            source: Some(id),
            flat,
        });
}

/// Remplit `api` (tables `entity`, `world`, `log`) puis exécute `f` ; les fonctions sont
/// invalidées en sortie.
pub(crate) fn with_api<R>(
    lua: &Lua,
    api: &Table,
    ctx: &ApiContext<'_>,
    f: impl FnOnce() -> R,
) -> mlua::Result<R> {
    let fast_keys = crate::fast::FastKeys::new(lua)?;
    let fast_keys = &fast_keys;
    lua.scope(|scope| {
        let entity = lua.create_table()?;
        entity.set(
            "get",
            scope.create_function(|lua, (id, name): (LuaValue, mlua::LuaString)| {
                let id = to_id(&id)?;
                let name = name.to_str()?;
                let mut world = ctx.world.borrow_mut();
                let e = entity_by_id(&mut world, id).map_err(runtime)?;
                // Phase 102 : chemin direct pour les composants les plus lus.
                if ctx.registry.contains(&name)
                    && let Some(fast) = crate::fast::get_fast(lua, fast_keys, &world, e, &name)
                {
                    return fast;
                }
                match ctx.registry.get(&world, e, &name).map_err(runtime)? {
                    Some(v) => json_to_lua(lua, &v),
                    None => Ok(LuaValue::Nil),
                }
            })?,
        )?;
        entity.set(
            "set",
            scope.create_function(
                |_, (id, name, value): (LuaValue, mlua::LuaString, LuaValue)| {
                    let id = to_id(&id)?;
                    let name = name.to_str()?;
                    // Phase 102 : écriture directe des transformations, même résultat que la
                    // commande `SetComponent` (appliquée sans inverse, comme `apply`).
                    if ctx.registry.contains(&name) {
                        let mut world = ctx.world.borrow_mut();
                        if let Ok(e) = entity_by_id(&mut world, id)
                            && crate::fast::set_fast(fast_keys, &mut world, e, &name, &value)
                                .is_some()
                        {
                            se_ecs::refresh_attachments(&mut world, e);
                            return Ok(());
                        }
                    }
                    let value = lua_to_json(&value, 0)?;
                    apply(
                        ctx,
                        Command::SetComponent {
                            id,
                            name: name.to_owned(),
                            value,
                        },
                    )?;
                    Ok(())
                },
            )?,
        )?;
        entity.set(
            "patch",
            scope.create_function(|_, (id, name, changes): (LuaValue, String, Table)| {
                let id = to_id(&id)?;
                let current = {
                    let mut world = ctx.world.borrow_mut();
                    let e = entity_by_id(&mut world, id).map_err(runtime)?;
                    ctx.registry.get(&world, e, &name).map_err(runtime)?
                };
                let mut value =
                    current.unwrap_or_else(|| serde_json::Value::Object(serde_json::Map::new()));
                let Some(fields) = value.as_object_mut() else {
                    return Err(runtime(format!(
                        "entity.patch : « {name} » n'a pas de champs ; utiliser entity.set"
                    )));
                };
                for pair in changes.pairs::<String, LuaValue>() {
                    let (k, v) = pair?;
                    fields.insert(k, lua_to_json(&v, 0)?);
                }
                apply(ctx, Command::SetComponent { id, name, value })?;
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
        // Phase 110 : objets attachés.
        entity.set(
            "attach",
            scope.create_function(
                |_, (id, parent, local): (LuaValue, LuaValue, Option<Table>)| {
                    let id = to_id(&id)?;
                    let mut value = serde_json::json!({ "id": to_id(&parent)?.0 });
                    if let Some(local) = local {
                        value["local"] = lua_to_json(&LuaValue::Table(local), 0)?;
                    }
                    apply(
                        ctx,
                        Command::SetComponent {
                            id,
                            name: se_ecs::PARENT.to_owned(),
                            value,
                        },
                    )?;
                    Ok(())
                },
            )?,
        )?;
        entity.set(
            "detach",
            scope.create_function(|_, id: LuaValue| {
                let mut world = ctx.world.borrow_mut();
                let e = entity_by_id(&mut world, to_id(&id)?).map_err(runtime)?;
                Ok(se_ecs::detach(&mut world, e))
            })?,
        )?;
        entity.set(
            "parent",
            scope.create_function(|_, id: LuaValue| {
                let mut world = ctx.world.borrow_mut();
                let e = entity_by_id(&mut world, to_id(&id)?).map_err(runtime)?;
                let parent = se_ecs::parent_of(&world, e);
                Ok(parent.and_then(|p| id_of(&world, p)).map(|i| i.0))
            })?,
        )?;
        entity.set(
            "children",
            scope.create_function(|_, id: LuaValue| {
                let mut world = ctx.world.borrow_mut();
                let e = entity_by_id(&mut world, to_id(&id)?).map_err(runtime)?;
                let children = se_ecs::children_of(&world, e);
                Ok(children
                    .into_iter()
                    .filter_map(|c| se_ecs::ensure_id(&mut world, c))
                    .map(|i| i.0)
                    .collect::<Vec<_>>())
            })?,
        )?;
        entity.set(
            "part",
            scope.create_function(|_, (id, name): (LuaValue, String)| {
                let mut world = ctx.world.borrow_mut();
                let e = entity_by_id(&mut world, to_id(&id)?).map_err(runtime)?;
                let part = se_command::prefab::part_of(&world, e, &name);
                Ok(part
                    .and_then(|p| se_ecs::ensure_id(&mut world, p))
                    .map(|i| i.0))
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
                        return Err(runtime(ctx.registry.unknown(name).to_string()));
                    }
                }
                let mut out = Vec::new();
                for id in existing_ids(&mut world) {
                    let Ok(e) = entity_by_id(&mut world, id) else {
                        continue;
                    };
                    let all = names
                        .iter()
                        .all(|n| ctx.registry.has(&world, e, n));
                    if all {
                        out.push(id.0);
                    }
                }
                Ok(out)
            })?,
        )?;
        world_t.set(
            "find",
            scope.create_function(|_, name: String| {
                let mut world = ctx.world.borrow_mut();
                Ok(named(&mut world, |n| n == name).first().copied())
            })?,
        )?;
        world_t.set(
            "find_all",
            scope.create_function(|_, name: String| {
                let mut world = ctx.world.borrow_mut();
                Ok(named(&mut world, |n| numbered(n, &name)))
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
        input.set(
            "mouse_position",
            scope.create_function(|_, ()| {
                let world = ctx.world.borrow();
                Ok(world.get_resource::<MousePoint>().and_then(|m| m.0))
            })?,
        )?;
        for (name, kind) in [("pressed", 0_u8), ("just_pressed", 1), ("just_released", 2)] {
            input.set(
                name,
                scope.create_function(move |_, (action, player): (String, Option<u8>)| {
                    let world = ctx.world.borrow();
                    let a = player_actions(&world, &action, player)?;
                    Ok(match kind {
                        0 => a.pressed(&action),
                        1 => a.just_pressed(&action),
                        _ => a.just_released(&action),
                    })
                })?,
            )?;
        }
        input.set(
            "value",
            scope.create_function(|_, (action, player): (String, Option<u8>)| {
                let world = ctx.world.borrow();
                Ok(player_actions(&world, &action, player)?.value(&action))
            })?,
        )?;
        for (name, motion) in [("axis", false), ("motion", true)] {
            input.set(
                name,
                scope.create_function(
                    move |_, (negative, positive, player): (String, String, Option<u8>)| {
                        let world = ctx.world.borrow();
                        let a = player_actions(&world, &negative, player)?;
                        actions(&world, &positive)?;
                        Ok(if motion {
                            a.motion(&positive) - a.motion(&negative)
                        } else {
                            a.value(&positive) - a.value(&negative)
                        })
                    },
                )?,
            )?;
        }
        input.set(
            "context",
            scope.create_function(|_, player: Option<u8>| {
                let world = ctx.world.borrow();
                let a = all_actions(&world)?.player(player.unwrap_or(1));
                Ok(a.map_err(runtime)?.context.clone())
            })?,
        )?;
        input.set(
            "set_context",
            scope.create_function(|_, (name, player): (String, Option<u8>)| {
                let mut world = ctx.world.borrow_mut();
                all_actions_mut(&mut world)?
                    .set_context(player.unwrap_or(1), &name)
                    .map_err(runtime)
            })?,
        )?;
        input.set(
            "players",
            scope.create_function(|_, ()| Ok(all_actions(&ctx.world.borrow())?.player_count()))?,
        )?;
        input.set(
            "set_players",
            scope.create_function(|_, count: u8| {
                if !(1..=MAX_SCRIPT_PLAYERS).contains(&count) {
                    return Err(runtime(format!(
                        "{count} joueur(s) sur un écran : attendu de 1 à {MAX_SCRIPT_PLAYERS}"
                    )));
                }
                all_actions_mut(&mut ctx.world.borrow_mut())?.set_player_count(count);
                Ok(())
            })?,
        )?;
        input.set(
            "device",
            scope.create_function(|_, player: Option<u8>| {
                let world = ctx.world.borrow();
                let a = all_actions(&world)?.player(player.unwrap_or(1));
                let device = a.map_err(runtime)?.device.clone();
                Ok(if device.is_empty() {
                    "none".to_owned()
                } else {
                    device
                })
            })?,
        )?;
        input.set(
            "rumble",
            scope.create_function(
                |_, (strong, weak, seconds, player): (f32, f32, f32, Option<u8>)| {
                    let mut world = ctx.world.borrow_mut();
                    let mut a = all_actions_mut(&mut world)?;
                    let player = player.unwrap_or(1);
                    a.player(player).map_err(runtime)?;
                    a.rumble(RumbleRequest {
                        player,
                        strong,
                        weak,
                        seconds,
                    });
                    Ok(())
                },
            )?,
        )?;
        input.set(
            "capture_mouse",
            scope.create_function(|_, capture: Option<bool>| {
                all_actions_mut(&mut ctx.world.borrow_mut())?.capture_mouse = capture;
                Ok(())
            })?,
        )?;
        input.set(
            "bindings",
            scope.create_function(|_, action: String| {
                let world = ctx.world.borrow();
                let a = actions(&world, &action)?;
                Ok(a.bindings.get(&action).cloned().unwrap_or_default())
            })?,
        )?;
        input.set(
            "rebind",
            scope.create_function(|_, (action, player): (String, Option<u8>)| {
                let mut world = ctx.world.borrow_mut();
                actions(&world, &action)?;
                let mut a = all_actions_mut(&mut world)?;
                let player = player.unwrap_or(1);
                a.player(player).map_err(runtime)?;
                a.rebinding = Some(action.clone());
                a.request(InputRequest::Rebind { action, player });
                Ok(())
            })?,
        )?;
        input.set(
            "rebinding",
            scope.create_function(|_, ()| Ok(all_actions(&ctx.world.borrow())?.rebinding.clone()))?,
        )?;
        for (name, request) in [
            ("cancel_rebind", InputRequest::CancelRebind),
            ("reset_bindings", InputRequest::ResetBindings),
        ] {
            input.set(
                name,
                scope.create_function(move |_, ()| {
                    all_actions_mut(&mut ctx.world.borrow_mut())?.request(request.clone());
                    Ok(())
                })?,
            )?;
        }
        input.set(
            "mouse_sensitivity",
            scope.create_function(|_, ()| Ok(all_actions(&ctx.world.borrow())?.mouse_sensitivity))?,
        )?;
        input.set(
            "set_mouse_sensitivity",
            scope.create_function(|_, value: f32| {
                if !(0.0..=10.0).contains(&value) {
                    return Err(runtime(format!(
                        "sensibilité {value} : attendu de 0 à 10 (degrés par unité de souris, 0.1 par défaut)"
                    )));
                }
                let mut world = ctx.world.borrow_mut();
                let mut a = all_actions_mut(&mut world)?;
                a.mouse_sensitivity = value;
                a.request(InputRequest::MouseSensitivity(value));
                Ok(())
            })?,
        )?;
        input.set(
            "touches",
            scope.create_function(|lua, ()| {
                let list = lua.create_table()?;
                if let Some(a) = ctx.world.borrow().get_resource::<ScriptActions>() {
                    for (id, [x, y]) in &a.touch.fingers {
                        let finger = lua.create_table()?;
                        finger.set("id", *id)?;
                        finger.set("x", *x)?;
                        finger.set("y", *y)?;
                        list.push(finger)?;
                    }
                }
                Ok(list)
            })?,
        )?;
        input.set(
            "has_gyro",
            scope.create_function(|_, ()| {
                let world = ctx.world.borrow();
                Ok(world
                    .get_resource::<ScriptActions>()
                    .is_some_and(|a| a.touch.gyro))
            })?,
        )?;
        input.set(
            "touch_settings",
            scope.create_function(|lua, ()| {
                let settings = ctx
                    .world
                    .borrow()
                    .get_resource::<ScriptActions>()
                    .map(|a| a.touch.settings.clone())
                    .unwrap_or_default();
                json_to_lua(lua, &settings.into())
            })?,
        )?;
        input.set(
            "set_touch_settings",
            scope.create_function(|_, changes: Table| {
                let changes = match lua_to_json(&LuaValue::Table(changes), 0)? {
                    serde_json::Value::Object(map) => map,
                    _ => serde_json::Map::new(),
                };
                let mut world = ctx.world.borrow_mut();
                let mut a = all_actions_mut(&mut world)?;
                // Sans écran tactile (serveur, essai sans fenêtre), rien à régler.
                if a.touch.settings.is_empty() {
                    return Ok(());
                }
                if let Some(name) = changes.keys().find(|k| !a.touch.settings.contains_key(*k)) {
                    return Err(runtime(format!(
                        "réglage tactile « {name} » inconnu ; réglages : {}",
                        a.touch
                            .settings
                            .keys()
                            .map(String::as_str)
                            .collect::<Vec<_>>()
                            .join(", ")
                    )));
                }
                a.request(InputRequest::Touch(changes));
                Ok(())
            })?,
        )?;
        input.set(
            "edit_touch",
            scope.create_function(|_, editing: bool| {
                all_actions_mut(&mut ctx.world.borrow_mut())?
                    .request(InputRequest::EditTouch(editing));
                Ok(())
            })?,
        )?;
        input.set(
            "actions",
            scope.create_function(|_, ()| {
                let world = ctx.world.borrow();
                Ok(world
                    .get_resource::<ScriptActions>()
                    .map(|a| a.known().map(str::to_owned).collect::<Vec<_>>())
                    .unwrap_or_default())
            })?,
        )?;
        input.set_readonly(true);

        let audio = lua.create_table()?;
        audio.set(
            "play",
            scope.create_function(|_, (bus, path): (String, String)| {
                check_bus(ctx, &bus)?;
                check_asset(&path)?;
                if bus == "effects" {
                    make_noise(ctx);
                }
                push_audio(ctx, AudioRequest::Play { bus, path });
                Ok(())
            })?,
        )?;
        audio.set(
            "music",
            scope.create_function(|_, path: String| {
                check_asset(&path)?;
                push_audio(ctx, AudioRequest::Music { path });
                Ok(())
            })?,
        )?;
        audio.set(
            "music_state",
            scope.create_function(|_, (state, hold): (String, Option<f64>)| {
                #[allow(clippy::cast_possible_truncation)]
                let hold_secs = hold.map(|h| h.max(0.0) as f32);
                push_audio(
                    ctx,
                    AudioRequest::MusicState {
                        state,
                        hold_secs,
                        release: false,
                    },
                );
                Ok(())
            })?,
        )?;
        audio.set(
            "release_music_state",
            scope.create_function(|_, state: String| {
                push_audio(
                    ctx,
                    AudioRequest::MusicState {
                        state,
                        hold_secs: None,
                        release: true,
                    },
                );
                Ok(())
            })?,
        )?;
        audio.set(
            "stop_music",
            scope.create_function(|_, ()| {
                push_audio(ctx, AudioRequest::StopMusic);
                Ok(())
            })?,
        )?;
        audio.set(
            "set_volume",
            scope.create_function(|_, (bus, volume): (String, f64)| {
                check_bus(ctx, &bus)?;
                #[allow(clippy::cast_possible_truncation)]
                let volume = volume.clamp(0.0, 1.0) as f32;
                push_audio(ctx, AudioRequest::Volume { bus, volume });
                Ok(())
            })?,
        )?;
        audio.set(
            "volume",
            scope.create_function(|_, bus: String| {
                check_bus(ctx, &bus)?;
                Ok(with_audio(ctx, |a| a.volume(&bus)).unwrap_or(1.0))
            })?,
        )?;
        audio.set(
            "buses",
            scope.create_function(|_, ()| Ok(with_audio(ctx, |a| a.buses().to_vec())))?,
        )?;
        audio.set(
            "set_mix",
            scope.create_function(|_, (mix, fade): (Option<String>, Option<f64>)| {
                if let Some(mix) = &mix {
                    with_audio(ctx, |a| a.check_mix(mix)).map_err(runtime)?;
                }
                #[allow(clippy::cast_possible_truncation)]
                let fade_secs = fade.map(|f| f.clamp(0.0, 60.0) as f32);
                push_audio(ctx, AudioRequest::Mix { mix, fade_secs });
                Ok(())
            })?,
        )?;
        audio.set(
            "mix",
            scope.create_function(|_, ()| Ok(with_audio(ctx, |a| a.mix().map(str::to_owned))))?,
        )?;
        audio.set(
            "set_listening",
            scope.create_function(|_, mode: String| {
                if !AUDIO_LISTENING.contains(&mode.as_str()) {
                    return Err(runtime(format!(
                        "écoute « {mode} » inconnue ; choix : {}",
                        AUDIO_LISTENING.join(", ")
                    )));
                }
                push_audio(ctx, AudioRequest::Listening { mode });
                Ok(())
            })?,
        )?;
        audio.set_readonly(true);

        let i18n = lua.create_table()?;
        i18n.set(
            "t",
            scope.create_function(|_, (key, args): (String, Option<Table>)| {
                let world = ctx.world.borrow();
                let tr = translator(&world)?;
                let mut pairs: Vec<(String, String)> = Vec::new();
                if let Some(args) = args {
                    for pair in args.pairs::<String, LuaValue>() {
                        let (k, v) = pair?;
                        pairs.push((k, display(&v)));
                    }
                }
                let refs: Vec<(&str, &str)> = pairs
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.as_str()))
                    .collect();
                Ok(tr.t_args(&key, &refs))
            })?,
        )?;
        i18n.set(
            "language",
            scope.create_function(|_, ()| {
                let world = ctx.world.borrow();
                Ok(translator(&world)?.language().to_owned())
            })?,
        )?;
        i18n.set(
            "languages",
            scope.create_function(|_, ()| {
                let world = ctx.world.borrow();
                Ok(translator(&world)?.languages())
            })?,
        )?;
        i18n.set(
            "set_language",
            scope.create_function(|_, language: String| {
                let mut world = ctx.world.borrow_mut();
                let mut tr = world
                    .get_resource_mut::<ScriptI18n>()
                    .ok_or_else(|| runtime(NO_I18N))?;
                tr.0.set_language(&language).map_err(runtime)
            })?,
        )?;
        i18n.set_readonly(true);

        let log = lua.create_table()?;
        for (name, level) in [
            ("info", LogLevel::Info),
            ("warn", LogLevel::Warn),
            ("error", LogLevel::Error),
        ] {
            log.set(
                name,
                scope.create_function(move |lua, args: Variadic<LuaValue>| {
                    let text: Vec<String> = args.iter().map(display).collect();
                    let file = ctx.current.borrow().clone();
                    let mut logs = ctx.logs.borrow_mut();
                    crate::print::collect(lua, &mut logs);
                    logs.push(level, &file, None, text.join(" "));
                    Ok(())
                })?,
            )?;
        }
        log.set_readonly(true);

        // Extensions (gameplay, IA…) : une table par espace de noms.
        let extensions = ctx
            .world
            .borrow()
            .get_resource::<crate::ScriptExtensions>()
            .map(|e| e.entries().to_vec())
            .unwrap_or_default();
        let mut namespaces: std::collections::BTreeMap<String, Table> =
            std::collections::BTreeMap::new();
        // `net.on` et `net.off` rejoignent les fonctions ajoutées par `se_script_api`.
        namespaces.insert(
            "net".to_owned(),
            crate::events_api::net_table(lua, scope, ctx)?,
        );
        for ext in extensions {
            let table = match namespaces.get(&ext.namespace) {
                Some(t) => t.clone(),
                None => {
                    let t = lua.create_table()?;
                    namespaces.insert(ext.namespace.clone(), t.clone());
                    t
                }
            };
            let call = ext.call.clone();
            let full = format!("{}.{}", ext.namespace, ext.function);
            let positional = ext.positional.clone();
            table.set(
                ext.function.as_str(),
                scope.create_function(move |lua, args: Variadic<LuaValue>| {
                    let args = match (&positional, args.first()) {
                        (Some(params), _) => {
                            params
                                .check(&args)
                                .map_err(|e| runtime(format!("{full} : {e}")))?;
                            let mut named = serde_json::Map::new();
                            for ((name, _), v) in params.items.iter().zip(args.iter()) {
                                named.insert(name.clone(), lua_to_json(v, 0)?);
                            }
                            serde_json::Value::Object(named)
                        }
                        (None, Some(v)) => lua_to_json(v, 0)?,
                        (None, None) => serde_json::Value::Object(serde_json::Map::new()),
                    };
                    let mut world = ctx.world.borrow_mut();
                    match call(&mut world, ctx.registry, args) {
                        Ok(v) => json_to_lua(lua, &v),
                        Err(e) => Err(runtime(format!("{full} : {e}"))),
                    }
                })?,
            )?;
        }

        api.set_readonly(false);
        for (name, table) in namespaces {
            table.set_readonly(true);
            api.raw_set(name, table)?;
        }
        api.raw_set("entity", entity)?;
        api.raw_set("world", world_t)?;
        api.raw_set("log", log)?;
        api.raw_set("input", input)?;
        api.raw_set("audio", audio)?;
        api.raw_set("i18n", i18n)?;
        api.raw_set("timer", crate::events_api::timer_table(lua, scope, ctx)?)?;
        api.raw_set(
            "message",
            crate::events_api::message_table(lua, scope, ctx)?,
        )?;
        api.raw_set("zone", crate::events_api::zone_table(lua, scope, ctx)?)?;
        api.raw_set("anim", crate::anim_api::anim_table(lua, scope, ctx)?)?;
        crate::compat_api::install(lua, scope, api, ctx)?;
        api.set_readonly(true);
        Ok(f())
    })
}
