//! Comprend les demandes presque justes : une entité désignée par son nom au lieu de son
//! numéro, ou un paramètre appelé par un mot voisin. Un débutant (ou son IA) n'a pas à
//! recommencer pour si peu.

use bevy_ecs::world::World;
use se_command::EntityId;
use se_ecs::Name;
use serde_json::{Map, Value};

/// Mots voisins : (reçu, attendu).
const SYNONYMS: &[(&str, &str)] = &[
    ("id", "key"),
    ("widget", "key"),
    ("code", "source"),
    ("content", "source"),
    ("query", "search"),
];

/// Corrige `args` sur place, d'après le schéma de l'outil `tool`.
///
/// # Errors
/// Le nom donné à la place d'un numéro ne désigne aucune entité, ou en désigne plusieurs.
pub fn understand(
    world: &mut World,
    tool: &str,
    args: &mut Map<String, Value>,
) -> Result<(), String> {
    let known = crate::bounds::schema_of(tool)
        .or_else(|| {
            let app = world.get_resource::<crate::AppTools>()?;
            app.0.iter().find(|d| d.name == tool).map(|d| &d.schema)
        })
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object)
        .cloned();
    let Some(known) = known else {
        return Ok(());
    };
    let component = tool
        .ends_with("_component")
        .then_some(("component", "name"));
    for (said, meant) in SYNONYMS.iter().copied().chain(component) {
        if known.contains_key(meant)
            && !known.contains_key(said)
            && !args.contains_key(meant)
            && let Some(value) = args.remove(said)
        {
            args.insert(meant.to_owned(), value);
        }
    }
    // « action » pour une liste « actions » : une seule valeur est une liste d'un élément.
    let single: Vec<(String, String)> = args
        .iter()
        .filter(|(said, value)| !known.contains_key(*said) && !value.is_array())
        .map(|(said, _)| (said.clone(), format!("{said}s")))
        .filter(|(_, meant)| {
            !args.contains_key(meant)
                && known
                    .get(meant)
                    .and_then(|p| p.get("type"))
                    .and_then(Value::as_str)
                    == Some("array")
        })
        .collect();
    for (said, meant) in single {
        if let Some(value) = args.remove(&said) {
            args.insert(meant, Value::Array(vec![value]));
        }
    }
    let named: Vec<(String, String)> = ["id", "parent"]
        .into_iter()
        .filter(|key| {
            known
                .get(*key)
                .and_then(|p| p.get("type"))
                .and_then(Value::as_str)
                == Some("integer")
        })
        .filter_map(|key| Some((key.to_owned(), args.get(key)?.as_str()?.trim().to_owned())))
        .collect();
    for (key, name) in named {
        let id = match name.parse::<u64>() {
            Ok(id) => id,
            Err(_) => id_of(world, &name)?,
        };
        args.insert(key, id.into());
    }
    Ok(())
}

/// Numéro de l'entité qui porte ce nom, sans tenir compte des majuscules.
fn id_of(world: &mut World, name: &str) -> Result<u64, String> {
    let wanted = name.to_lowercase();
    let mut found = Vec::new();
    let mut names = Vec::new();
    for (id, other) in world.query::<(&EntityId, &Name)>().iter(world) {
        if other.0.to_lowercase() == wanted {
            found.push(id.0);
        }
        names.push(other.0.clone());
    }
    found.sort_unstable();
    match found.as_slice() {
        [id] => Ok(*id),
        [] => {
            names.sort_unstable();
            names.dedup();
            let total = names.len();
            names.truncate(20);
            let more = if total > names.len() { "…" } else { "" };
            Err(format!(
                "aucune entité nommée « {name} » ; noms existants : {}{more}",
                names.join(", ")
            ))
        }
        several => Err(format!(
            "{} entités s'appellent « {name} » ; donnez le numéro voulu : {}",
            several.len(),
            several
                .iter()
                .take(20)
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}
