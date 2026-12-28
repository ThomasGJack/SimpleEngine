//! API Luau `material` (phase 152) : matériaux réels.
//!
//! ```lua
//! material.apply({entity = self, material = "chêne"})
//! local fiche = material.info("acier")
//! local contact = material.contact({a = "caoutchouc", b = "béton", surface = "wet"})
//! ```

use std::path::Path;
use std::sync::Arc;

use se_command::{EntityId, MatterLibrary, MatterRequest, matter_command};
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_matter::{Surface, describe_element, describe_material};
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::spec::{ApiFunction, ApiSpec, api};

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

fn contact(world: &mut World, _: &ComponentRegistry, args: &Value) -> Result<Value, String> {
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

fn info(world: &mut World, _: &ComponentRegistry, args: &Value) -> Result<Value, String> {
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let material = library
        .material(text(args, "material")?)
        .map_err(|e| e.to_string())?;
    Ok(describe_material(&library, material))
}

fn element(world: &mut World, _: &ComponentRegistry, args: &Value) -> Result<Value, String> {
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let element = library
        .element(text(args, "element")?)
        .map_err(|e| e.to_string())?;
    Ok(describe_element(&library, element))
}

fn list(world: &mut World, _: &ComponentRegistry, args: &Value) -> Result<Value, String> {
    let library = MatterLibrary::of(world).map_err(|e| e.to_string())?;
    let query = text(args, "query").unwrap_or_default();
    let family = args.get("family").and_then(Value::as_str);
    let ids: Vec<&str> = library
        .search(query, family)
        .iter()
        .map(|m| m.id.as_str())
        .collect();
    Ok(json!(ids))
}

const APPLY: ApiSpec = api(
    "material",
    "apply",
    &[(
        "args",
        "{entity: EntityId, material: string, finish: string?, wet: boolean?}",
    )],
    "{material: string, finish: string, physics: any, assumptions: {string}}",
    "Donne une matière réelle à une entité : poids, frottement, rebond, son et aspect.",
    "local pose = material.apply({ entity = self, material = \"chêne\", finish = \"raboté\" })\nlog.info(pose.material, pose.physics.density.value, \"kg/m3\")",
);

const INFO: ApiSpec = api(
    "material",
    "info",
    &[("args", "{material: string}")],
    "any",
    "Fiche d'un matériau : grandeurs avec unité, marge et source, et propriétés inconnues.",
    "local fiche = material.info({ material = \"acier\" })\nlog.info(fiche.name_fr, fiche.properties.density.value, fiche.properties.density.unit)",
);

const CONTACT: ApiSpec = api(
    "material",
    "contact",
    &[(
        "args",
        "{a: string, b: string, surface: (\"dry\" | \"wet\" | \"lubricated\")?}",
    )],
    "{static_friction: any, kinetic_friction: any, restitution: any}",
    "Frottement et rebond entre deux matériaux, à sec, mouillés ou lubrifiés.",
    "local pneu = material.contact({ a = \"caoutchouc\", b = \"béton\", surface = \"wet\" })\nlog.info(\"adhérence\", pneu.static_friction.value)",
);

const ELEMENT: ApiSpec = api(
    "material",
    "element",
    &[("args", "{element: string}")],
    "any",
    "Fiche d'un élément du tableau périodique, par symbole, nom ou numéro.",
    "local fer = material.element({ element = \"fer\" })\nlog.info(fer.symbol, fer.number)",
);

const LIST: ApiSpec = api(
    "material",
    "list",
    &[("args", "{query: string?, family: string?}")],
    "{string}",
    "Identifiants des matériaux dont le nom contient query, le plus proche d'abord.",
    "for _, id in material.list({ query = \"chêne\" }) do\n    log.info(id)\nend",
);

/// Charge les matériaux du projet et ajoute `material.apply`, `material.info`,
/// `material.contact`, `material.element` et `material.list` à l'API Luau, plus `liquid.*`
/// (phase 153), `destruction.*` (phase 119) `wind.*` (phase 158)
/// et `clothes.*` (phase 189).
///
/// # Errors
/// Fichier `.semat` du projet invalide : les matériaux du moteur restent disponibles et
/// l'API est installée quand même.
pub fn install_matter(world: &mut World, assets: &Path) -> Result<(), String> {
    let loaded = MatterLibrary::load(world, assets).map_err(|e| e.to_string());
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    type Call = fn(&mut World, &ComponentRegistry, &Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 5] = [
        (&APPLY, apply),
        (&INFO, info),
        (&CONTACT, contact),
        (&ELEMENT, element),
        (&LIST, list),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(
            ApiFunction::from(spec),
            Arc::new(move |world, registry, args| f(world, registry, &args)),
        );
    }
    crate::liquid::install(&mut ext);
    crate::gas::install(&mut ext);
    crate::heat::install(&mut ext);
    crate::electric::install(&mut ext);
    crate::destruction::install(&mut ext);
    crate::soil::install(&mut ext);
    crate::detail::install(&mut ext);
    crate::structure::install(&mut ext);
    crate::wind::install(&mut ext);
    crate::wear::install(&mut ext);
    crate::clothes::install(&mut ext);
    crate::space::install(&mut ext);
    world.insert_resource(ext);
    loaded
}
