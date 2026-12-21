//! Patchs de données des mods.
//!
//! - **JSON Merge Patch** (RFC 7386), par défaut : le patch ressemble au fichier qu'il
//!   modifie. Une seule extension : les tableaux d'objets qui ont tous un champ `id` sont
//!   fusionnés par `id` (objet trouvé = fusionné, nouveau = ajouté, `{"id": …, "_remove":
//!   true}` = retiré) au lieu d'être remplacés en bloc.
//! - **JSON Patch** (RFC 6902) pour les cas pointus : `add`, `remove`, `replace`, `move`,
//!   `copy`, `test`.
//!
//! Les fichiers TOML passent par le même arbre JSON.

use serde_json::{Map, Value};

/// Applique un JSON Merge Patch (RFC 7386, tableaux d'objets fusionnés par `id`).
pub fn merge_patch(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t), Value::Object(p)) => {
            for (key, pv) in p {
                if pv.is_null() {
                    t.remove(key);
                } else if let Some(tv) = t.get_mut(key) {
                    merge_patch(tv, pv);
                } else {
                    let mut fresh = Value::Null;
                    merge_patch(&mut fresh, pv);
                    t.insert(key.clone(), fresh);
                }
            }
        }
        (Value::Array(t), Value::Array(p)) if is_id_array(t) && is_id_array(p) => {
            for item in p {
                let id = item.get("id").cloned().unwrap_or(Value::Null);
                let remove = item.get("_remove").and_then(Value::as_bool) == Some(true);
                let pos = t.iter().position(|e| e.get("id") == Some(&id));
                match (pos, remove) {
                    (Some(i), true) => {
                        t.remove(i);
                    }
                    (Some(i), false) => merge_patch(&mut t[i], item),
                    (None, true) => {}
                    (None, false) => {
                        let mut fresh = Value::Null;
                        merge_patch(&mut fresh, item);
                        t.push(fresh);
                    }
                }
            }
        }
        (target, Value::Object(p)) => {
            // Cible non objet : remplacée par un objet (sans les `null`).
            let mut obj = Value::Object(Map::new());
            merge_patch(&mut obj, &Value::Object(p.clone()));
            *target = obj;
        }
        (target, patch) => *target = patch.clone(),
    }
}

fn is_id_array(items: &[Value]) -> bool {
    !items.is_empty() && items.iter().all(|e| e.get("id").is_some())
}

/// Découpe un pointeur JSON (`/a/b~1c`) en segments.
fn pointer_tokens(pointer: &str) -> Result<Vec<String>, String> {
    if pointer.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = pointer.strip_prefix('/') else {
        return Err(format!(
            "chemin « {pointer} » : un pointeur JSON commence par « / »"
        ));
    };
    Ok(rest
        .split('/')
        .map(|t| t.replace("~1", "/").replace("~0", "~"))
        .collect())
}

/// Échappe un segment de pointeur JSON.
#[must_use]
pub fn escape_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}

fn parent_mut<'a>(
    root: &'a mut Value,
    tokens: &[String],
    pointer: &str,
) -> Result<&'a mut Value, String> {
    let mut cur = root;
    for t in tokens {
        cur = match cur {
            Value::Object(m) => m
                .get_mut(t)
                .ok_or_else(|| format!("« {pointer} » : clé « {t} » introuvable"))?,
            Value::Array(a) => {
                let i: usize = t
                    .parse()
                    .map_err(|_| format!("« {pointer} » : index « {t} » invalide"))?;
                let len = a.len();
                a.get_mut(i).ok_or_else(|| {
                    format!("« {pointer} » : index {i} hors du tableau ({len} éléments)")
                })?
            }
            _ => {
                return Err(format!(
                    "« {pointer} » : « {t} » n'est ni un objet ni un tableau"
                ));
            }
        };
    }
    Ok(cur)
}

fn get<'a>(root: &'a Value, pointer: &str) -> Result<&'a Value, String> {
    root.pointer(pointer)
        .ok_or_else(|| format!("« {pointer} » introuvable"))
}

fn add(root: &mut Value, pointer: &str, value: Value) -> Result<(), String> {
    let tokens = pointer_tokens(pointer)?;
    let Some((last, parents)) = tokens.split_last() else {
        *root = value;
        return Ok(());
    };
    match parent_mut(root, parents, pointer)? {
        Value::Object(m) => {
            m.insert(last.clone(), value);
            Ok(())
        }
        Value::Array(a) => {
            if last == "-" {
                a.push(value);
                return Ok(());
            }
            let i: usize = last
                .parse()
                .map_err(|_| format!("« {pointer} » : index « {last} » invalide"))?;
            if i > a.len() {
                return Err(format!("« {pointer} » : index {i} > {} éléments", a.len()));
            }
            a.insert(i, value);
            Ok(())
        }
        _ => Err(format!(
            "« {pointer} » : le parent n'est ni un objet ni un tableau"
        )),
    }
}

fn remove(root: &mut Value, pointer: &str) -> Result<Value, String> {
    let tokens = pointer_tokens(pointer)?;
    let Some((last, parents)) = tokens.split_last() else {
        return Err("impossible de retirer la racine".to_owned());
    };
    match parent_mut(root, parents, pointer)? {
        Value::Object(m) => m
            .shift_remove(last)
            .ok_or_else(|| format!("« {pointer} » introuvable")),
        Value::Array(a) => {
            let i: usize = last
                .parse()
                .map_err(|_| format!("« {pointer} » : index « {last} » invalide"))?;
            if i >= a.len() {
                return Err(format!("« {pointer} » : index {i} hors du tableau"));
            }
            Ok(a.remove(i))
        }
        _ => Err(format!(
            "« {pointer} » : le parent n'est ni un objet ni un tableau"
        )),
    }
}

/// Applique un JSON Patch (RFC 6902) : tableau d'opérations.
///
/// # Errors
/// Opération inconnue, chemin introuvable ou `test` qui échoue (le message nomme
/// l'opération et son index).
pub fn json_patch(target: &mut Value, ops: &Value) -> Result<(), String> {
    let Some(list) = ops.as_array() else {
        return Err("un JSON Patch est un tableau d'opérations".to_owned());
    };
    for (i, op) in list.iter().enumerate() {
        let name = op.get("op").and_then(Value::as_str).unwrap_or("");
        let path = op.get("path").and_then(Value::as_str).unwrap_or("");
        let from = op.get("from").and_then(Value::as_str);
        let value = op.get("value").cloned();
        let need_value = || value.clone().ok_or_else(|| "« value » manquant".to_owned());
        let need_from = || from.ok_or_else(|| "« from » manquant".to_owned());
        let result = match name {
            "add" => need_value().and_then(|v| add(target, path, v)),
            "remove" => remove(target, path).map(|_| ()),
            "replace" => need_value().and_then(|v| {
                remove(target, path)?;
                add(target, path, v)
            }),
            "move" => need_from().and_then(|f| {
                let v = remove(target, f)?;
                add(target, path, v)
            }),
            "copy" => need_from().and_then(|f| {
                let v = get(target, f)?.clone();
                add(target, path, v)
            }),
            "test" => need_value().and_then(|v| {
                if get(target, path)? == &v {
                    Ok(())
                } else {
                    Err(format!("test « {path} » : valeur différente"))
                }
            }),
            other => Err(format!(
                "opération « {other} » inconnue ; opérations : add, remove, replace, move, copy, test"
            )),
        };
        result.map_err(|e| format!("opération {i} ({name}) : {e}"))?;
    }
    Ok(())
}

/// Pointeurs des valeurs qui diffèrent entre `before` et `after` (au plus profond commun).
#[must_use]
pub fn diff_paths(before: &Value, after: &Value) -> Vec<String> {
    let mut out = Vec::new();
    diff_into(before, after, String::new(), &mut out);
    out
}

fn diff_into(before: &Value, after: &Value, path: String, out: &mut Vec<String>) {
    match (before, after) {
        (Value::Object(a), Value::Object(b)) => {
            for (k, va) in a {
                let p = format!("{path}/{}", escape_token(k));
                match b.get(k) {
                    Some(vb) => diff_into(va, vb, p, out),
                    None => out.push(p),
                }
            }
            for k in b.keys().filter(|k| !a.contains_key(*k)) {
                out.push(format!("{path}/{}", escape_token(k)));
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            for i in 0..a.len().max(b.len()) {
                let p = format!("{path}/{i}");
                match (a.get(i), b.get(i)) {
                    (Some(x), Some(y)) => diff_into(x, y, p, out),
                    _ => out.push(p),
                }
            }
        }
        (a, b) if a == b => {}
        _ => out.push(path),
    }
}

/// `true` si l'un des pointeurs est un préfixe de l'autre (mêmes clés touchées).
#[must_use]
pub fn overlaps(a: &str, b: &str) -> bool {
    let prefix = |x: &str, y: &str| y == x || y.starts_with(&format!("{x}/"));
    prefix(a, b) || prefix(b, a)
}

/// Convertit un document TOML en JSON (même arbre pour les patchs).
///
/// # Errors
/// TOML invalide.
pub fn toml_to_json(text: &str) -> Result<Value, String> {
    let value: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    serde_json::to_value(value).map_err(|e| e.to_string())
}

/// Convertit un arbre JSON en TOML.
///
/// # Errors
/// Arbre impossible à écrire en TOML (`null`, racine non objet).
pub fn json_to_toml(value: &Value) -> Result<String, String> {
    let value: toml::Value = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
    toml::to_string_pretty(&value).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use serde_json::json;

    use super::*;

    #[test]
    fn rfc7386_examples() {
        let mut t = json!({"a": "b", "c": {"d": "e", "f": "g"}});
        merge_patch(&mut t, &json!({"a": "z", "c": {"f": null}}));
        assert_eq!(t, json!({"a": "z", "c": {"d": "e"}}));
        let mut t = json!({"a": [1, 2]});
        merge_patch(&mut t, &json!({"a": [3]}));
        assert_eq!(t, json!({"a": [3]}));
        let mut t = json!(["a"]);
        merge_patch(&mut t, &json!({"a": "b", "c": null}));
        assert_eq!(t, json!({"a": "b"}));
    }

    #[test]
    fn arrays_merged_by_id() {
        let mut t = json!({"cars": [{"id": "taxi", "speed": 30}, {"id": "bus", "speed": 20}]});
        merge_patch(
            &mut t,
            &json!({"cars": [{"id": "taxi", "speed": 45}, {"id": "bus", "_remove": true}, {"id": "f1", "speed": 90}]}),
        );
        assert_eq!(
            t,
            json!({"cars": [{"id": "taxi", "speed": 45}, {"id": "f1", "speed": 90}]})
        );
    }

    #[test]
    fn rfc6902_ops_and_diff() {
        let mut t = json!({"foo": ["bar", "baz"], "x": 1});
        let before = t.clone();
        json_patch(
            &mut t,
            &json!([
                {"op": "add", "path": "/foo/1", "value": "qux"},
                {"op": "test", "path": "/x", "value": 1},
                {"op": "copy", "from": "/x", "path": "/y"},
                {"op": "move", "from": "/y", "path": "/z"},
                {"op": "replace", "path": "/x", "value": 2},
                {"op": "add", "path": "/foo/-", "value": "end"}
            ]),
        )
        .unwrap();
        assert_eq!(
            t,
            json!({"foo": ["bar", "qux", "baz", "end"], "x": 2, "z": 1})
        );
        let d = diff_paths(&before, &t);
        assert!(
            d.contains(&"/x".to_owned()) && d.contains(&"/z".to_owned()),
            "{d:?}"
        );
        let e = json_patch(&mut t, &json!([{"op": "test", "path": "/x", "value": 5}])).unwrap_err();
        assert!(e.contains("opération 0"), "{e}");
        assert!(overlaps("/a", "/a/b") && !overlaps("/a", "/ab"));
    }

    #[test]
    fn toml_round_trip() {
        let v = toml_to_json("a = 1\n[b]\nc = \"d\"\n").unwrap();
        let mut v2 = v.clone();
        merge_patch(&mut v2, &json!({"b": {"c": "e"}}));
        assert!(json_to_toml(&v2).unwrap().contains("c = \"e\""));
    }
}
