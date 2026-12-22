//! Bornes numériques des arguments : chaque outil annonce dans son schéma des `minimum` et
//! `maximum` ; elles sont vérifiées ici, avant l'appel, pour tous les outils à la fois. Sans
//! cela, `"npcs": 4000000000` épuiserait la mémoire malgré un maximum annoncé de 5000.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::{Map, Value};

/// Vérifie les nombres de `args` contre les bornes du schéma JSON `schema` d'un outil, listes
/// et objets imbriqués compris. Les types sont vérifiés par l'outil lui-même.
///
/// # Errors
/// Nom de l'argument, valeur reçue et plage acceptée.
pub fn check_bounds(schema: &Value, args: &Map<String, Value>) -> Result<(), String> {
    let Some(properties) = schema.get("properties").and_then(Value::as_object) else {
        return Ok(());
    };
    for (name, value) in args {
        if let Some(schema) = properties.get(name) {
            check(schema, value, name)?;
        }
    }
    Ok(())
}

fn check(schema: &Value, value: &Value, path: &str) -> Result<(), String> {
    match value {
        Value::Number(number) => {
            let v = number.as_f64().unwrap_or(f64::INFINITY);
            let bound = |key: &str| schema.get(key).and_then(Value::as_f64);
            let (min, max) = (bound("minimum"), bound("maximum"));
            let (above, below) = (bound("exclusiveMinimum"), bound("exclusiveMaximum"));
            // Les nombres du moteur sont des `f32` : au-delà, ils deviendraient infinis.
            let ok = v.abs() <= f64::from(f32::MAX)
                && min.is_none_or(|m| v >= m)
                && max.is_none_or(|m| v <= m)
                && above.is_none_or(|m| v > m)
                && below.is_none_or(|m| v < m);
            if ok {
                return Ok(());
            }
            let mut range = Vec::new();
            if let (Some(min), Some(max)) = (min, max) {
                range.push(format!("{min} à {max}"));
            } else {
                range.extend(min.map(|m| format!("minimum {m}")));
                range.extend(max.map(|m| format!("maximum {m}")));
            }
            range.extend(above.map(|m| format!("plus de {m}")));
            range.extend(below.map(|m| format!("moins de {m}")));
            let range = if range.is_empty() {
                "nombre trop grand".to_owned()
            } else {
                range.join(", ")
            };
            Err(format!(
                "argument « {path} » = {number} hors limites ({range})"
            ))
        }
        Value::Array(items) => match schema.get("items") {
            Some(schema) => items
                .iter()
                .enumerate()
                .try_for_each(|(i, item)| check(schema, item, &format!("{path}[{i}]"))),
            None => Ok(()),
        },
        Value::Object(map) => match schema.get("properties").and_then(Value::as_object) {
            Some(properties) => map.iter().try_for_each(|(name, item)| {
                properties.get(name).map_or(Ok(()), |schema| {
                    check(schema, item, &format!("{path}.{name}"))
                })
            }),
            None => Ok(()),
        },
        _ => Ok(()),
    }
}

/// [`check_bounds`] pour un outil de `se_mcp`, d'après son nom.
pub(crate) fn check_tool(tool: &str, args: &Map<String, Value>) -> Result<(), String> {
    schema_of(tool).map_or(Ok(()), |schema| check_bounds(schema, args))
}

/// Schéma d'un outil du moteur.
pub(crate) fn schema_of(tool: &str) -> Option<&'static Value> {
    static SCHEMAS: OnceLock<HashMap<&'static str, Value>> = OnceLock::new();
    let schemas = SCHEMAS.get_or_init(|| {
        crate::tool_defs()
            .into_iter()
            .map(|def| (def.name, def.schema))
            .collect()
    });
    schemas.get(tool)
}

/// Prévient d'un paramètre que l'outil ne connaît pas : sans cela, une faute de frappe est
/// ignorée et l'outil fait autre chose que ce qui est demandé.
#[must_use]
pub fn unknown_args(tool: &str, schema: &Value, args: &Map<String, Value>) -> Option<String> {
    let known = schema.get("properties")?.as_object()?;
    let unknown: Vec<String> = args
        .keys()
        .filter(|k| !known.contains_key(*k))
        .map(|k| format!("« {k} »"))
        .collect();
    if unknown.is_empty() {
        return None;
    }
    let known: Vec<&str> = known.keys().map(String::as_str).collect();
    Some(format!(
        "Paramètre inconnu de {tool}, ignoré : {}. Paramètres acceptés : {}",
        unknown.join(", "),
        if known.is_empty() {
            "aucun".to_owned()
        } else {
            known.join(", ")
        }
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn numbers_outside_the_schema_are_refused() {
        let schema = json!({ "properties": {
            "n": { "type": "integer", "minimum": 1, "maximum": 5000 },
            "budget": { "type": "number", "exclusiveMinimum": 0 },
            "center": { "type": "array", "items": { "type": "number" } },
            "zone": { "type": "object", "properties": { "size": { "maximum": 10 } } },
        }});
        let check = |args: Value| check_bounds(&schema, args.as_object().unwrap());
        assert!(check(json!({ "n": 5000, "budget": 0.1, "center": [1, -2] })).is_ok());
        assert!(check(json!({ "n": null, "inconnu": 1e300, "zone": { "size": 10 } })).is_ok());
        let err = check(json!({ "n": 4_000_000_000_u32 })).unwrap_err();
        assert!(err.contains("« n »") && err.contains("1 à 5000"), "{err}");
        assert!(check(json!({ "budget": 0 })).is_err());
        let err = check(json!({ "center": [0, 1e300] })).unwrap_err();
        assert!(err.contains("center[1]"), "{err}");
        assert!(check(json!({ "zone": { "size": 11 } })).is_err());
    }
}
