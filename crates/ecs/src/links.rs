//! Entités citées dans le JSON d'un composant : briques pour
//! [`ComponentRegistry::link_entities`](crate::ComponentRegistry::link_entities).
//!
//! Une scène rechargée renumérote ses entités. Un composant qui en cite une autre doit le
//! déclarer, sinon il désigne ensuite un autre objet.

use serde_json::Value;

/// Rend le nouvel identifiant d'une entité ; `None` si elle n'existe plus.
pub type EntityMap<'a> = &'a mut dyn FnMut(u64) -> Option<u64>;

/// Champ facultatif : `null` si l'entité n'existe plus.
pub fn link_id(field: Option<&mut Value>, map: EntityMap<'_>) {
    if let Some(v) = field
        && let Some(id) = v.as_u64()
    {
        *v = map(id).map_or(Value::Null, Value::from);
    }
}

/// Champ obligatoire : 0, qu'aucune entité ne porte, si elle n'existe plus.
pub fn link_id_or_zero(field: Option<&mut Value>, map: EntityMap<'_>) {
    if let Some(v) = field
        && let Some(id) = v.as_u64()
    {
        *v = Value::from(map(id).unwrap_or(0));
    }
}

/// Liste d'identifiants : ceux qui n'existent plus en sortent.
pub fn link_ids(field: Option<&mut Value>, map: EntityMap<'_>) {
    if let Some(list) = field.and_then(Value::as_array_mut) {
        list.retain_mut(|v| match v.as_u64().and_then(&mut *map) {
            Some(id) => {
                *v = Value::from(id);
                true
            }
            None => false,
        });
    }
}

/// Table dont les clés sont des identifiants : les entités qui n'existent plus en sortent.
pub fn link_id_keys(field: Option<&mut Value>, map: EntityMap<'_>) {
    if let Some(table) = field.and_then(Value::as_object_mut) {
        *table = std::mem::take(table)
            .into_iter()
            .filter_map(|(k, v)| Some((map(k.parse().ok()?)?.to_string(), v)))
            .collect();
    }
}

/// Éléments d'une liste d'objets, pour corriger un champ de chacun.
pub fn each(list: Option<&mut Value>) -> impl Iterator<Item = &mut Value> {
    list.and_then(Value::as_array_mut).into_iter().flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_follow_their_entity_or_disappear() {
        let mut v = serde_json::json!({
            "a": 4, "gone": 9, "must": 9, "none": null, "list": [9, 4], "by": { "4": 1, "9": 2 },
            "calls": [{ "who": 4 }]
        });
        let map: EntityMap<'_> = &mut |id| (id == 4).then_some(40);
        link_id(v.get_mut("a"), map);
        link_id(v.get_mut("gone"), map);
        link_id(v.get_mut("none"), map);
        link_id(v.get_mut("absent"), map);
        link_id_or_zero(v.get_mut("must"), map);
        link_ids(v.get_mut("list"), map);
        link_id_keys(v.get_mut("by"), map);
        for call in each(v.get_mut("calls")) {
            link_id(call.get_mut("who"), map);
        }
        assert_eq!(
            v,
            serde_json::json!({
                "a": 40, "gone": null, "must": 0, "none": null, "list": [40], "by": { "40": 1 },
                "calls": [{ "who": 40 }]
            })
        );
    }
}
