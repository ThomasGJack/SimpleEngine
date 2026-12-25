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
//! reste (nombres, textes, tableaux de nombres) est remplacé en bloc. Une clé retirée s'écrirait `null`
//! dans un correctif, ce qui est ambigu avec un champ qui vaut `null` : dans ces cas
//! [`merge_diff`] renonce et le serveur renvoie le composant entier (message `Update`).
//!
//! Un tableau d'objets qui garde ou gagne des éléments (enfoncements d'une carrosserie) ne renvoie
//! que ceux qui changent, par leur rang : `{"dents": {"#": {"2": {"depth": 0.4}}}}`.
//!
//! Appliquer deux fois le même correctif donne le même résultat (idempotent) : un client
//! qui reçoit l'apparition et le correctif du même tick reste juste.

use serde_json::{Map, Value};

/// Clé qui annonce des éléments de tableau, par leur rang.
const ITEMS: &str = "#";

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
    if old.keys().any(|k| !new.contains_key(k)) || new.contains_key(ITEMS) {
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
            Some(Value::Array(a)) => {
                let items = value.as_array().and_then(|b| diff_items(a, b));
                out.insert(key.clone(), items.unwrap_or_else(|| value.clone()));
            }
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

/// Éléments changés ou ajoutés d'un tableau d'objets. `None` : à remplacer en bloc.
fn diff_items(old: &[Value], new: &[Value]) -> Option<Value> {
    if old.is_empty() || new.len() < old.len() {
        return None;
    }
    let mut out = Map::new();
    for (i, value) in new.iter().enumerate() {
        let Value::Object(b) = value else {
            return None;
        };
        let change = match old.get(i) {
            Some(previous) if previous == value => continue,
            Some(previous) => diff_objects(previous.as_object()?, b)?,
            None if contains_null(value) || b.contains_key(ITEMS) => return None,
            None => b.clone(),
        };
        out.insert(i.to_string(), Value::Object(change));
    }
    Some(Value::Object(Map::from_iter([(
        ITEMS.to_owned(),
        Value::Object(out),
    )])))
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
    if let (Value::Array(list), Some(Value::Object(items))) = (&mut *target, patch.get(ITEMS)) {
        // Par rang croissant : un élément ajouté se pose au bout.
        let mut items: Vec<(usize, &Value)> = items
            .iter()
            .filter_map(|(i, v)| Some((i.parse().ok()?, v)))
            .collect();
        items.sort_unstable_by_key(|(i, _)| *i);
        for (i, value) in items {
            if let Some(item) = list.get_mut(i) {
                apply_merge_patch(item, value);
            } else if i == list.len() {
                list.push(value.clone());
            }
        }
        return;
    }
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

    #[test]
    fn a_list_of_objects_sends_only_what_changes() {
        let dent = |depth: f64| json!({"at": [0.1, 0.2, 0.3], "depth": depth});
        let base = json!({"dents": [dent(0.1), dent(0.2)], "engine": "none"});
        let one = json!({"dents": [dent(0.1), dent(0.4)], "engine": "none"});
        let more: Vec<Value> = (0..12).map(|i| dent(f64::from(i))).collect();
        let two = json!({"dents": more, "engine": "smoke"});
        let p1 = merge_diff(&base, &one).unwrap();
        assert_eq!(p1, json!({"dents": {"#": {"1": {"depth": 0.4}}}}));
        let p2 = merge_diff(&one, &two).unwrap();
        let mut seq = base.clone();
        for (patch, wanted) in [(&p1, &one), (&p2, &two), (&p2, &two)] {
            apply_merge_patch(&mut seq, patch);
            assert_eq!(&seq, wanted);
        }
        // Retenus ensemble, dans les deux sens : élément par élément puis en bloc, et l'inverse.
        let less = json!({"dents": [dent(9.0)], "engine": "smoke"});
        let p3 = merge_diff(&two, &less).unwrap();
        assert!(p3["dents"].is_array());
        let again = json!({"dents": [dent(9.0), dent(8.0)], "engine": "smoke"});
        let p4 = merge_diff(&less, &again).unwrap();
        let all = [&p2, &p3, &p4]
            .into_iter()
            .fold(p1, |sum, p| compose(&sum, p));
        let mut once = base;
        apply_merge_patch(&mut once, &all);
        assert_eq!(once, again);
        // Un rang impossible ne casse rien.
        apply_merge_patch(
            &mut once,
            &json!({"dents": {"#": {"99999999": {}, "x": {}}}}),
        );
        assert_eq!(once, again);
    }
}
