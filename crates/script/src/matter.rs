//! API Luau `material` (phase 152) : matériaux réels.
//!
//! ```lua
//! material.apply({entity = self, material = "chêne"})
//! local fiche = material.info("acier")
//! local contact = material.contact({a = "caoutchouc", b = "béton", surface = "wet"})
//! ```

use std::path::Path;
use std::sync::Arc;

use bevy_ecs::world::World;
use se_command::{EntityId, MatterLibrary, MatterRequest, matter_command};
use se_ecs::ComponentRegistry;
use se_matter::{Surface, describe_element, describe_material};
use serde_json::{Value, json};

use crate::ScriptExtensions;

fn text<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.as_str()
        .or_else(|| args.get(key).and_then(Value::as_str))
        .ok_or_else(|| format!("« {key} » manquant (texte attendu)"))
}

fn apply(world: &mut World, registry: &ComponentRegistry, args: &Value) -> Result<Value, String> {
    let id = args
        .get("entity")
        .and_then(Value::as_u64)
        .map(EntityId)
        .ok_or("« entity » manquant (identifiant d'entité attendu)")?;
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let request = MatterRequest {
        material: text(args, "material")?,
        finish: args.get("finish").and_then(Value::as_str),
        wet: args.get("wet").and_then(Value::as_bool).unwrap_or(false),
    };
    let (command, plan) =
        matter_command(world, registry, &library, id, request).map_err(|e| e.to_string())?;
    command
        .apply_forward(world, registry)
        .map_err(|e| e.to_string())?;
    Ok(
        json!({ "material": plan.material, "finish": plan.finish, "physics": plan.physics,
               "assumptions": plan.assumptions }),
    )
}

fn contact(world: &World, args: &Value) -> Result<Value, String> {
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let find = |key: &str| {
        library
            .material(text(args, key)?)
            .map_err(|e| e.to_string())
    };
    let surface = match args.get("surface") {
        None => Surface::Dry,
        Some(v) => v
            .as_str()
            .and_then(Surface::parse)
            .ok_or("« surface » : dry, wet ou lubricated")?,
    };
    Ok(json!(library.contact(find("a")?, find("b")?, surface)))
}

/// Charge les matériaux du projet et ajoute `material.apply`, `material.info`,
/// `material.contact`, `material.element` et `material.list` à l'API Luau, plus `liquid.*`
/// (phase 153).
///
/// # Errors
/// Fichier `.semat` du projet invalide : les matériaux du moteur restent disponibles et
/// l'API est installée quand même.
pub fn install_matter(world: &mut World, assets: &Path) -> Result<(), String> {
    let loaded = MatterLibrary::load(world, assets).map_err(|e| e.to_string());
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    // « material » n'est pas réservé et les noms sont des identifiants valides.
    let _ = ext.add(
        "material",
        "apply",
        Arc::new(|w, r, args| apply(w, r, &args)),
    );
    let _ = ext.add(
        "material",
        "contact",
        Arc::new(|w, _, args| contact(w, &args)),
    );
    let info = |world: &mut World, _: &ComponentRegistry, args: Value| {
        let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
        let material = library
            .material(text(&args, "material")?)
            .map_err(|e| e.to_string())?;
        Ok(describe_material(&library, material))
    };
    let _ = ext.add("material", "info", Arc::new(info));
    let element = |world: &mut World, _: &ComponentRegistry, args: Value| {
        let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
        let element = library
            .element(text(&args, "element")?)
            .map_err(|e| e.to_string())?;
        Ok(describe_element(&library, element))
    };
    let _ = ext.add("material", "element", Arc::new(element));
    let list = |world: &mut World, _: &ComponentRegistry, args: Value| {
        let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
        let query = text(&args, "query").unwrap_or_default();
        let family = args.get("family").and_then(Value::as_str);
        let ids: Vec<&str> = library
            .search(query, family)
            .iter()
            .map(|m| m.id.as_str())
            .collect();
        Ok(json!(ids))
    };
    let _ = ext.add("material", "list", Arc::new(list));
    crate::liquid::install(&mut ext);
    world.insert_resource(ext);
    loaded
}
