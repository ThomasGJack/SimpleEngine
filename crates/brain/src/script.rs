//! API Luau : `brain.decide(entity)` lit la dernière décision du cerveau d'une entité
//! (lecture seule : le cerveau décide côté moteur, à pas fixe).
//!
//! ```lua
//! local d = brain.decide(self)
//! if d.choices.humeur == "fuite" then ... end
//! ```

use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::{EntityId, entity_by_id, existing_ids};
use se_ecs::ComponentRegistry;
use se_script::ScriptExtensions;
use serde_json::{Value, json};

use crate::component::{Brain, BrainOutput};
use crate::library::BrainLibrary;

fn arg_entity(args: &Value) -> Result<EntityId, String> {
    let id = match args {
        Value::Number(n) => n.as_u64(),
        Value::Object(m) => m.get("entity").and_then(Value::as_u64),
        _ => None,
    };
    id.filter(|i| *i >= 1).map(EntityId).ok_or_else(|| {
        "brain.decide(entité) : identifiant d'entité attendu (nombre ≥ 1, ou {entity = n})"
            .to_owned()
    })
}

/// Dernière décision de l'entité (JSON : `brain`, `choices`, `values`, `tick`, `decisions`).
///
/// # Errors
/// Entité introuvable ou sans cerveau.
pub fn decide_json(world: &mut World, args: &Value) -> Result<Value, String> {
    let id = arg_entity(args)?;
    let entity = entity_by_id(world, id).map_err(|_| {
        let ids: Vec<String> = existing_ids(world)
            .iter()
            .take(20)
            .map(|i| i.0.to_string())
            .collect();
        format!(
            "entité {id} introuvable ; IDs existants : {}",
            ids.join(", ")
        )
    })?;
    let e = world.entity(entity);
    let Some(brain) = e.get::<Brain>() else {
        return Err(format!(
            "entité {id} sans cerveau : ajoutez un composant Brain (outil MCP brain_attach)"
        ));
    };
    let out = e.get::<BrainOutput>().cloned().unwrap_or_default();
    Ok(json!({
        "brain": brain.brain,
        "choices": out.choices,
        "values": out.values,
        "tick": out.tick,
        "decisions": brain.decisions,
    }))
}

/// Phase 69 : relit depuis le disque les cerveaux chargés dont le chemin commence par
/// `prefix` (`{prefix = "mini-vie/"}`, défaut : tous). Appelé par le `on_start()` d'une
/// ressource, il rend `restart <ressource>` capable de remplacer un cerveau à chaud :
/// les PNJ gardent leur état (ECS), seul le réseau change. Les variantes de
/// l'apprentissage en partie repartent du nouveau cerveau gelé.
///
/// # Errors
/// Aucune : les cerveaux illisibles sont listés dans `errors` (l'ancien est oublié).
pub fn reload_json(world: &mut World, args: &Value) -> Result<Value, String> {
    let prefix = args
        .get("prefix")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let Some(mut lib) = world.get_resource_mut::<BrainLibrary>() else {
        return Ok(json!({ "reloaded": [], "errors": [] }));
    };
    let paths: Vec<String> = lib
        .paths()
        .chain(lib.failures().keys().map(String::as_str))
        .filter(|p| p.starts_with(prefix) && !p.contains('#'))
        .map(str::to_owned)
        .collect();
    let (mut reloaded, mut errors) = (Vec::new(), Vec::new());
    for p in paths {
        match lib.reload(&p) {
            Ok(b) => reloaded.push(json!({ "path": p, "sha256": b.spec.weights_sha256 })),
            Err(e) => errors.push(e.to_string()),
        }
    }
    Ok(json!({ "reloaded": reloaded, "errors": errors }))
}

/// Ajoute `brain.decide` et `brain.reload` à l'API Luau.
pub fn install_script_api(world: &mut World) {
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    let call =
        Arc::new(|world: &mut World, _: &ComponentRegistry, args: Value| decide_json(world, &args));
    // « brain » n'est pas réservé et « decide » est un identifiant valide.
    let _ = ext.add("brain", "decide", call);
    let reload =
        Arc::new(|world: &mut World, _: &ComponentRegistry, args: Value| reload_json(world, &args));
    let _ = ext.add("brain", "reload", reload);
    world.insert_resource(ext);
}
