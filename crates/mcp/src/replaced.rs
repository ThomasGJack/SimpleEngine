//! Phase 157 : outils MCP et arguments dépassés, encore acceptés pendant leur période
//! d'annonce. L'appel part vers le nouvel outil et la réponse finit par la nouvelle écriture.

use se_compat::{Kind, Replacements, Version};
use serde_json::{Map, Value};

/// Un appel traduit vers l'écriture actuelle.
#[derive(Debug, PartialEq)]
pub(crate) struct ModernCall {
    /// Outil à appeler.
    pub tool: String,
    /// Arguments, renommés si besoin.
    pub args: Map<String, Value>,
    /// Ce que l'IA doit écrire la prochaine fois.
    pub warnings: Vec<String>,
}

/// Traduit un appel. `Err` : outil retiré, avec la nouvelle écriture.
pub(crate) fn modernize(
    table: &Replacements,
    engine: Version,
    tool: &str,
    mut args: Map<String, Value>,
    exists: impl Fn(&str) -> bool,
) -> Result<ModernCall, String> {
    let mut warnings = Vec::new();
    let mut name = tool.to_owned();
    // Un outil remplacé deux fois suit les deux entrées ; la borne évite une boucle.
    for _ in 0..8 {
        if exists(&name) {
            break;
        }
        let Some(entry) = table.find(Kind::Mcp, &name) else {
            break;
        };
        if !entry.served_by(engine) {
            return Err(entry.message(engine));
        }
        warnings.push(entry.message(engine));
        for (old, new) in &entry.params {
            rename(&mut args, old, new);
        }
        name.clone_from(&entry.new);
    }
    for entry in table.of(Kind::Mcp) {
        let (Some((on, old)), Some((_, new))) =
            (entry.old.split_once('.'), entry.new.split_once('.'))
        else {
            continue;
        };
        if on != name || !args.contains_key(old) {
            continue;
        }
        if !entry.served_by(engine) {
            return Err(entry.message(engine));
        }
        rename(&mut args, old, new);
        warnings.push(entry.message(engine));
    }
    Ok(ModernCall {
        tool: name,
        args,
        warnings,
    })
}

/// Renomme un argument ; le nouveau nom gagne si les deux sont donnés.
fn rename(args: &mut Map<String, Value>, old: &str, new: &str) {
    if let Some(value) = args.remove(old) {
        args.entry(new.to_owned()).or_insert(value);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const TABLE: &str = r#"
[[replaced]]
kind = "mcp"
old = "spawn"
new = "create_entity"
since = "0.3.0"
removed_in = "0.5.0"
params = { what = "components" }
[[replaced]]
kind = "mcp"
old = "step.count"
new = "step.ticks"
since = "0.3.0"
removed_in = "0.5.0"
"#;

    fn call(tool: &str, args: Value, engine: Version) -> Result<ModernCall, String> {
        let table = Replacements::from_toml(TABLE, "t").unwrap();
        let Value::Object(args) = args else { panic!() };
        modernize(&table, engine, tool, args, |n| {
            n == "create_entity" || n == "step"
        })
    }

    #[test]
    fn old_tools_and_arguments_are_translated() {
        let v = Version::new(0, 4, 0);
        let out = call("spawn", json!({ "what": { "Name": "a" } }), v).unwrap();
        assert_eq!(out.tool, "create_entity");
        assert_eq!(
            Value::Object(out.args),
            json!({ "components": { "Name": "a" } })
        );
        assert!(out.warnings[0].contains("écrire : create_entity"));

        let out = call("step", json!({ "count": 3 }), v).unwrap();
        assert_eq!(Value::Object(out.args), json!({ "ticks": 3 }));
        assert_eq!(out.warnings.len(), 1);

        let out = call("step", json!({ "ticks": 3 }), v).unwrap();
        assert!(out.warnings.is_empty());
        assert_eq!(call("inconnu", json!({}), v).unwrap().tool, "inconnu");
    }

    #[test]
    fn removed_tools_say_what_to_call() {
        let err = call("spawn", json!({}), Version::new(0, 5, 0)).unwrap_err();
        assert!(
            err.contains("n'existe plus") && err.contains("create_entity"),
            "{err}"
        );
    }
}
