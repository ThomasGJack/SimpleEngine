//! **Delta par champ** des composants répliqués (phase 100), au format *JSON Merge Patch*
//! (RFC 7386).
//!
//! Avant la phase 100, un composant modifié repartait en entier (`Update`) : changer la
//! santé d'un PNJ renvoyait aussi son maximum, son nom de modèle, etc. Désormais le serveur
//! calcule l'écart champ par champ entre la dernière valeur envoyée et la nouvelle :
//!
//! ```text
//! avant  {"current": 100.0, "max": 100.0, "regen": 0.5}
//! après  {"current":  75.0, "max": 100.0, "regen": 0.5}
//! patch  {"current":  75.0}
//! ```
//!
//! Règles (celles de la RFC) : un objet est comparé clé par clé, récursivement ; tout le
//! reste (nombres, textes, tableaux) est remplacé en bloc. Une clé retirée s'écrirait `null`
//! dans un correctif, ce qui est ambigu avec un champ qui vaut `null` : dans ces cas
//! [`merge_diff`] renonce et le serveur renvoie le composant entier (message `Update`).
//!
//! Appliquer deux fois le même correctif donne le même résultat (idempotent) : un client
//! qui reçoit l'apparition et le correctif du même tick reste juste.

use serde_json::{Map, Value};

/// Correctif qui transforme `old` en `new`, ou `None` si un correctif n'est pas sûr (clé
/// retirée, `null` dans la nouvelle valeur, ou types différents à la racine).
///
/// Renvoie `Some(Value::Object(vide))` si les deux valeurs sont égales.
#[must_use]
pub fn merge_diff(old: &Value, new: &Value) -> Option<Value> {
    let (Value::Object(old), Value::Object(new)) = (old, new) else {
        return None;
    };
    diff_objects(old, new).map(Value::Object)
}

fn diff_objects(old: &Map<String, Value>, new: &Map<String, Value>) -> Option<Map<String, Value>> {
    if old.keys().any(|k| !new.contains_key(k)) {
        return None; // clé retirée : il faudrait un `null`
    }
    let mut out = Map::new();
    for (key, value) in new {
        if value.is_null() {
            return None;
        }
        match old.get(key) {
            Some(previous) if previous == value => {}
            Some(Value::Object(a)) => match value {
                Value::Object(b) => {
                    out.insert(key.clone(), Value::Object(diff_objects(a, b)?));
                }
                _ => {
                    out.insert(key.clone(), value.clone());
                }
            },
            _ => {
                if contains_null(value) {
                    return None;
                }
                out.insert(key.clone(), value.clone());
            }
        }
    }
    Some(out)
}

fn contains_null(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Object(map) => map.values().any(contains_null),
        // Dans un tableau, `null` est une valeur ordinaire (remplacée en bloc).
        _ => false,
    }
}

/// Applique un correctif *JSON Merge Patch* à `target` (RFC 7386, section 2).
pub fn apply_merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(map) = target else {
        return;
    };
    for (key, value) in patch {
        if value.is_null() {
            map.remove(key);
        } else {
            apply_merge_patch(map.entry(key.clone()).or_insert(Value::Null), value);
        }
    }
}

/// Compose deux correctifs successifs en un seul (`first` puis `second`), pour regrouper
/// les mises à jour d'une entité retenues plusieurs ticks.
#[must_use]
pub fn compose(first: &Value, second: &Value) -> Value {
    let mut out = first.clone();
    apply_merge_patch(&mut out, second);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_changed_fields_travel() {
        let old = json!({"current": 100.0, "max": 100.0, "regen": 0.5, "tags": [1, 2]});
        let new = json!({"current": 75.0, "max": 100.0, "regen": 0.5, "tags": [1, 2, 3]});
        let patch = merge_diff(&old, &new).unwrap();
        assert_eq!(patch, json!({"current": 75.0, "tags": [1, 2, 3]}));
        let mut applied = old.clone();
        apply_merge_patch(&mut applied, &patch);
        assert_eq!(applied, new);
        // Idempotent : le client qui a déjà la nouvelle valeur ne bouge pas.
        apply_merge_patch(&mut applied, &patch);
        assert_eq!(applied, new);
    }

    #[test]
    fn nested_objects_are_diffed() {
        let old = json!({"pose": {"pos": [0, 0, 0], "speed": 1.0}, "name": "a"});
        let new = json!({"pose": {"pos": [0, 0, 0], "speed": 2.0}, "name": "a"});
        assert_eq!(
            merge_diff(&old, &new).unwrap(),
            json!({"pose": {"speed": 2.0}})
        );
        assert_eq!(merge_diff(&old, &old).unwrap(), json!({}));
    }

    #[test]
    fn unsafe_cases_fall_back_to_full_component() {
        // Clé retirée, `null` ajouté, racine non objet : pas de correctif.
        assert!(merge_diff(&json!({"a": 1, "b": 2}), &json!({"a": 1})).is_none());
        assert!(merge_diff(&json!({"a": 1}), &json!({"a": null})).is_none());
        assert!(merge_diff(&json!({"a": 1}), &json!({"a": 1, "b": {"c": null}})).is_none());
        assert!(merge_diff(&json!(3.0), &json!(4.0)).is_none());
        // `null` dans un tableau : valeur ordinaire.
        let p = merge_diff(&json!({"a": [1]}), &json!({"a": [null]})).unwrap();
        assert_eq!(p, json!({"a": [null]}));
    }

    #[test]
    fn composed_patches_equal_sequential_application() {
        let base = json!({"a": 1, "b": {"c": 1, "d": 1}, "e": 1});
        let p1 = json!({"a": 2, "b": {"c": 2}});
        let p2 = json!({"b": {"d": 3}, "e": 3});
        let mut seq = base.clone();
        apply_merge_patch(&mut seq, &p1);
        apply_merge_patch(&mut seq, &p2);
        let mut once = base.clone();
        apply_merge_patch(&mut once, &compose(&p1, &p2));
        assert_eq!(seq, once);
    }
}
