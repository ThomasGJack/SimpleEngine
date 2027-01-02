//! Sélection multiple (phase 145) : plusieurs objets choisis, dupliqués, groupés ou supprimés
//! d'un bloc, en une seule annulation.
//!
//! [`EditorState::selected`] reste l'objet principal, celui de l'inspecteur. Les autres ne
//! comptent que tant qu'il n'a pas changé : un clic, une IA ou une scène ouverte qui écrit
//! `selected` revient d'elle-même à une sélection simple.

use std::collections::{BTreeMap, BTreeSet};

use glam::DVec3;
use se_command::{Command, EntityId, IdAllocator, assign_ids};
use se_ecs::{Name, SerializedComponents, Transform, Transform3d};
use serde_json::{Value, json};

use crate::state::{EditorState, Severity};

/// Objets sélectionnés en plus de l'objet principal.
#[derive(Debug, Default)]
pub(crate) struct Others {
    main: Option<EntityId>,
    ids: BTreeSet<EntityId>,
}

impl EditorState {
    /// Tous les objets sélectionnés, le principal en premier.
    #[must_use]
    pub fn selection(&self) -> Vec<EntityId> {
        self.selected
            .into_iter()
            .chain(self.other_selected().iter().copied())
            .collect()
    }

    /// Nombre d'objets sélectionnés.
    #[must_use]
    pub fn selection_len(&self) -> usize {
        usize::from(self.selected.is_some()) + self.other_selected().len()
    }

    /// `id` est sélectionné.
    #[must_use]
    pub fn is_selected(&self, id: EntityId) -> bool {
        self.selected == Some(id) || self.other_selected().contains(&id)
    }

    fn other_selected(&self) -> &BTreeSet<EntityId> {
        static NONE: BTreeSet<EntityId> = BTreeSet::new();
        if self.selected.is_some() && self.others.main == self.selected {
            &self.others.ids
        } else {
            &NONE
        }
    }

    /// Oublie les autres objets si l'objet principal a changé sans passer par [`Self::select`].
    pub(crate) fn settle_selection(&mut self) {
        if self.others.main != self.selected {
            self.select(self.selected);
        }
    }

    /// Remplace la sélection ; le premier objet devient le principal.
    pub fn select(&mut self, ids: impl IntoIterator<Item = EntityId>) {
        let mut ids = ids.into_iter();
        self.selected = ids.next();
        self.others.main = self.selected;
        self.others.ids = ids.filter(|id| Some(*id) != self.selected).collect();
    }

    /// Ajoute des objets à la sélection ; le dernier devient le principal.
    pub fn select_more(&mut self, ids: impl IntoIterator<Item = EntityId>) {
        let mut all: Vec<EntityId> = self.selection();
        all.extend(ids);
        let main = all.last().copied();
        self.select(main.into_iter().chain(all));
    }

    /// Ajoute `id` à la sélection, ou l'en retire (Ctrl + clic).
    pub fn toggle_selected(&mut self, id: EntityId) {
        if self.is_selected(id) {
            let rest: Vec<EntityId> = self.selection().into_iter().filter(|i| *i != id).collect();
            self.select(rest);
        } else {
            self.select_more([id]);
        }
    }

    /// Sélectionne tous les objets de la scène.
    pub fn select_everything(&mut self) {
        let ids: Vec<EntityId> = self.outline().rows().iter().map(|row| row.id).collect();
        self.select(ids);
    }

    /// Parmi `ids`, les objets qui existent et dont aucun parent n'est dans `ids` : les enfants
    /// suivent déjà leur parent.
    pub fn roots_of(&mut self, ids: &[EntityId]) -> Vec<EntityId> {
        let wanted: BTreeSet<EntityId> = ids.iter().copied().collect();
        ids.iter()
            .copied()
            .filter(|id| {
                let Some(mut entity) = self.entity(*id) else {
                    return false;
                };
                while let Some(parent) = se_ecs::parent_of(&self.engine.world, entity) {
                    let id = self.engine.world.get::<EntityId>(parent);
                    if id.is_some_and(|id| wanted.contains(id)) {
                        return false;
                    }
                    entity = parent;
                }
                true
            })
            .collect()
    }

    /// Supprime la sélection, enfants compris, en une seule annulation.
    pub fn delete_selected(&mut self) {
        let ids = self.selection();
        let roots = self.roots_of(&ids);
        self.select(None);
        let commands = roots.into_iter().map(|id| Command::DeleteEntity { id });
        self.execute_all("supprimer", commands.collect());
    }

    /// Exécute `commands` en une seule annulation. Faux si l'une échoue (rien n'est fait) ou
    /// s'il n'y en a aucune.
    pub fn execute_all(&mut self, label: &str, mut commands: Vec<Command>) -> bool {
        let command = match commands.len() {
            0 => return false,
            1 => commands.remove(0),
            n => Command::Batch {
                label: format!("{label} {n} objets"),
                commands,
            },
        };
        self.execute(command).is_some()
    }

    /// Identifiants libres pour `count` nouveaux objets.
    pub(crate) fn free_ids(&mut self, count: usize) -> Vec<EntityId> {
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let mut alloc = self
            .engine
            .world
            .get_resource::<IdAllocator>()
            .copied()
            .unwrap_or_default();
        (0..count).map(|_| alloc.allocate()).collect()
    }

    /// Duplique la sélection, un mètre à côté (Ctrl+D).
    pub fn duplicate_selected(&mut self) {
        let ids = self.selection();
        if ids.is_empty() {
            self.say(Severity::Warn, "Dupliquer : aucune entité sélectionnée");
            return;
        }
        self.duplicate(&ids, 1, DVec3::X);
    }

    /// Duplique `ids`, avec tout ce qui y est attaché, `copies` fois, chaque copie décalée de
    /// `by` mètres dans le monde par rapport à la précédente. Les copies sont sélectionnées et
    /// renvoyées ; une seule annulation.
    pub fn duplicate(&mut self, ids: &[EntityId], copies: u32, by: DVec3) -> Vec<EntityId> {
        let roots = self.roots_of(ids);
        // Phase 110 : chaque objet et tout ce qui y est attaché, parents d'abord.
        let mut family: Vec<(Option<EntityId>, SerializedComponents, bool)> = Vec::new();
        for root in &roots {
            let Some(root) = self.entity(*root) else {
                continue;
            };
            let children = se_ecs::descendants_of(&self.engine.world, root);
            for (i, entity) in std::iter::once(root).chain(children).enumerate() {
                let world = &self.engine.world;
                match self.engine.registry.serialize_entity(world, entity) {
                    Ok(components) => {
                        let id = world.get::<EntityId>(entity).copied();
                        family.push((id, components, i == 0));
                    }
                    Err(e) => {
                        self.say(Severity::Error, format!("Dupliquer : {e}"));
                        return Vec::new();
                    }
                }
            }
        }
        let new_ids = self.free_ids(family.len() * copies as usize);
        let mut names = self.name_set();
        let mut commands = Vec::with_capacity(new_ids.len());
        let mut created = Vec::new();
        for (copy, ids) in new_ids.chunks(family.len().max(1)).enumerate() {
            let offset = by * (copy + 1) as f64;
            let renamed: BTreeMap<u64, EntityId> = family
                .iter()
                .zip(ids)
                .filter_map(|((old, ..), new)| Some((old.as_ref()?.0, *new)))
                .collect();
            for ((_, components, is_root), id) in family.iter().zip(ids) {
                let mut components = components.clone();
                if *is_root {
                    if let Some(Value::String(name)) = components.get_mut("Name") {
                        *name = names.free(name);
                    }
                    shift(&mut components, offset);
                    created.push(*id);
                } else if let Some(parent) = se_ecs::parent_id(&components) {
                    let parent = renamed.get(&parent).map(|id| id.0);
                    se_ecs::set_parent_id(&mut components, parent);
                }
                commands.push(Command::CreateEntity {
                    id: Some(*id),
                    components,
                    scene_order: None,
                });
            }
        }
        if !self.execute_all("dupliquer", commands) {
            return Vec::new();
        }
        self.select(created.iter().copied());
        created
    }

    /// Réunit `ids` sous un nouvel objet vide placé en leur centre, qui les déplace ensemble.
    /// Le groupe est sélectionné et renvoyé.
    ///
    /// # Errors
    /// Aucun objet placé dans la scène.
    pub fn group(&mut self, ids: &[EntityId], name: &str) -> Result<EntityId, String> {
        let roots = self.roots_of(ids);
        let mut positions = Vec::new();
        let mut flat = true;
        for id in &roots {
            let Some(entity) = self.entity(*id) else {
                continue;
            };
            let world = &self.engine.world;
            if let Some(t) = world.get::<Transform3d>(entity) {
                flat = false;
                positions.push(t.position());
            } else if let Some(t) = world.get::<Transform>(entity) {
                positions.push(t.translation.extend(0.0).as_dvec3());
            }
        }
        if positions.is_empty() {
            return Err("grouper : aucun objet placé dans la scène".to_owned());
        }
        let mut center = positions.iter().sum::<DVec3>() / positions.len() as f64;
        if !flat {
            // Au niveau du plus bas : le groupe se pose comme un seul meuble.
            center.y = positions.iter().fold(f64::MAX, |y, p| y.min(p.y));
        }
        let round = |v: f64| (v * 1000.0).round() / 1000.0;
        let (kind, place) = if flat {
            ("Transform", json!([round(center.x), round(center.y)]))
        } else {
            let place = json!([round(center.x), round(center.y), round(center.z)]);
            ("Transform3d", place)
        };
        let id = self.free_ids(1)[0];
        let name = self.name_set().free(name);
        // Un groupe d'objets déjà attachés au même parent y reste.
        let mut parents = roots.iter().map(|root| {
            let entity = se_command::entity_by_id(&mut self.engine.world, *root).ok()?;
            let parent = se_ecs::parent_of(&self.engine.world, entity)?;
            self.engine.world.get::<EntityId>(parent).copied()
        });
        let first = parents.next().flatten();
        let shared = first.filter(|p| parents.all(|other| other == Some(*p)));
        let mut components = SerializedComponents::new();
        components.insert("Name".to_owned(), json!(name));
        components.insert(kind.to_owned(), json!({ "translation": place }));
        if let Some(parent) = shared {
            components.insert(se_ecs::PARENT.to_owned(), json!({ "id": parent.0 }));
        }
        let mut commands = vec![Command::CreateEntity {
            id: Some(id),
            components,
            scene_order: None,
        }];
        commands.extend(roots.iter().map(|child| Command::SetComponent {
            id: *child,
            name: se_ecs::PARENT.to_owned(),
            value: json!({ "id": id.0 }),
        }));
        if !self.execute_all("grouper", commands) {
            return Err("grouper : voir la console".to_owned());
        }
        self.select([id]);
        Ok(id)
    }

    /// Défait les groupes `ids` : leurs objets restent en place, rattachés au parent du groupe
    /// s'il en a un. Un groupe qui porte autre chose qu'un nom et une place est gardé, vide.
    ///
    /// # Errors
    /// Aucun de ces objets n'a d'enfant.
    pub fn ungroup(&mut self, ids: &[EntityId]) -> Result<Vec<EntityId>, String> {
        let mut commands = Vec::new();
        let mut freed = Vec::new();
        for id in ids {
            let Some(entity) = self.entity(*id) else {
                continue;
            };
            let world = &self.engine.world;
            let parent = se_ecs::parent_of(world, entity);
            let parent = parent.and_then(|p| world.get::<EntityId>(p)).copied();
            let children: Vec<EntityId> = se_ecs::children_of(world, entity)
                .into_iter()
                .filter_map(|child| world.get::<EntityId>(child).copied())
                .collect();
            if children.is_empty() {
                continue;
            }
            for child in &children {
                let name = se_ecs::PARENT.to_owned();
                commands.push(match parent {
                    Some(parent) => Command::SetComponent {
                        id: *child,
                        name,
                        value: json!({ "id": parent.0 }),
                    },
                    None => Command::RemoveComponent { id: *child, name },
                });
            }
            freed.extend(children);
            let plain = self
                .engine
                .registry
                .serialize_entity(&self.engine.world, entity)
                .is_ok_and(|c| {
                    c.keys().all(|name| {
                        ["Name", "Transform", "Transform3d", se_ecs::PARENT]
                            .contains(&name.as_str())
                    })
                });
            if plain {
                commands.push(Command::DeleteEntity { id: *id });
            }
        }
        if freed.is_empty() {
            return Err("dégrouper : cet objet ne contient aucun autre objet".to_owned());
        }
        if !self.execute_all("dégrouper", commands) {
            return Err("dégrouper : voir la console".to_owned());
        }
        self.select(freed.iter().copied());
        Ok(freed)
    }

    /// Attache la sélection (si `child` en fait partie) ou `child` seul à `parent` ; `None` :
    /// détache.
    pub fn attach_with_selection(&mut self, child: EntityId, parent: Option<EntityId>) {
        let ids = if self.is_selected(child) {
            self.selection()
        } else {
            vec![child]
        };
        let roots = self.roots_of(&ids);
        let mut commands = Vec::new();
        for id in roots.into_iter().filter(|id| Some(*id) != parent) {
            let name = se_ecs::PARENT.to_owned();
            match parent {
                Some(parent) => commands.push(Command::SetComponent {
                    id,
                    name,
                    value: json!({ "id": parent.0 }),
                }),
                None => {
                    let attached = self
                        .entity(id)
                        .is_some_and(|e| self.engine.world.get::<se_ecs::Parent>(e).is_some());
                    if attached {
                        commands.push(Command::RemoveComponent { id, name });
                    }
                }
            }
        }
        self.execute_all("attacher", commands);
    }

    /// Ajoute `value` (`None` : retire) aux objets sélectionnés qui n'ont pas (ou qui ont) ce
    /// composant, en une seule annulation.
    pub fn component_on_selection(&mut self, name: &str, value: Option<&Value>) {
        let mut commands = Vec::new();
        for id in self.selection() {
            let Some(entity) = self.entity(id) else {
                continue;
            };
            let world = &self.engine.world;
            let has = matches!(self.engine.registry.get(world, entity, name), Ok(Some(_)));
            let name = name.to_owned();
            match value {
                Some(value) if !has => commands.push(Command::SetComponent {
                    id,
                    name,
                    value: value.clone(),
                }),
                None if has => commands.push(Command::RemoveComponent { id, name }),
                _ => {}
            }
        }
        let label = if value.is_some() {
            "ajouter le composant à"
        } else {
            "retirer le composant de"
        };
        self.execute_all(label, commands);
    }

    /// Donne aux autres objets sélectionnés les valeurs que l'inspecteur vient de changer sur
    /// `id` : seuls les champs modifiés sont recopiés, sur ceux qui ont ce composant.
    pub(crate) fn spread_edit(
        &mut self,
        id: EntityId,
        component: &str,
        before: &Value,
        after: &Value,
    ) -> Vec<Command> {
        if self.selected != Some(id) {
            return Vec::new();
        }
        let others: Vec<EntityId> = self.other_selected().iter().copied().collect();
        let mut commands = Vec::new();
        for other in others {
            let Some(entity) = self.entity(other) else {
                continue;
            };
            let world = &self.engine.world;
            let Ok(Some(old)) = self.engine.registry.get(world, entity, component) else {
                continue;
            };
            let mut value = old.clone();
            copy_changes(&mut value, before, after);
            if value != old {
                commands.push(Command::SetComponent {
                    id: other,
                    name: component.to_owned(),
                    value,
                });
            }
        }
        commands
    }

    pub(crate) fn name_set(&mut self) -> Names {
        let mut query = self.engine.world.query::<&Name>();
        let names = query.iter(&self.engine.world).map(|n| n.0.clone());
        Names(names.collect())
    }
}

/// Noms déjà pris dans la scène.
pub(crate) struct Names(BTreeSet<String>);

impl Names {
    /// Nom libre dérivé de `name`, et désormais pris : « chaise », « chaise 2 », « chaise 3 ».
    pub(crate) fn free(&mut self, name: &str) -> String {
        let stem = match name.rsplit_once(' ') {
            Some((stem, n)) if !stem.is_empty() && n.parse::<u32>().is_ok() => stem,
            _ => name,
        };
        let free = std::iter::once(name.to_owned())
            .chain((2_u32..).map(|n| format!("{stem} {n}")))
            .find(|n| !self.0.contains(n))
            .unwrap_or_default();
        self.0.insert(free.clone());
        free
    }
}

/// Décale la place d'un objet sérialisé.
fn shift(components: &mut SerializedComponents, by: DVec3) {
    for name in ["Transform", "Transform3d"] {
        let place = components.get_mut(name);
        if let Some(Value::Array(axes)) = place.and_then(|t| t.get_mut("translation")) {
            for (axis, by) in axes.iter_mut().zip(by.to_array()) {
                if by != 0.0
                    && let Some(v) = axis.as_f64()
                {
                    *axis = json!(((v + by) * 1e5).round() / 1e5);
                }
            }
        }
    }
    // Attaché : sa place dans le parent est recalculée depuis sa place dans le monde.
    if let Some(Value::Object(parent)) = components.get_mut(se_ecs::PARENT) {
        parent.remove("local");
    }
}

/// Recopie dans `target` les valeurs qui diffèrent entre `before` et `after`.
pub(crate) fn copy_changes(target: &mut Value, before: &Value, after: &Value) {
    match (target, before, after) {
        (Value::Object(target), Value::Object(before), Value::Object(after)) => {
            for (key, new) in after {
                match (target.get_mut(key), before.get(key)) {
                    (_, Some(old)) if old == new => {}
                    (Some(slot), Some(old)) => copy_changes(slot, old, new),
                    _ => {
                        target.insert(key.clone(), new.clone());
                    }
                }
            }
            for key in before.keys().filter(|key| !after.contains_key(*key)) {
                target.remove(key);
            }
        }
        (Value::Array(target), Value::Array(before), Value::Array(after))
            if target.len() == after.len() && before.len() == after.len() =>
        {
            for ((slot, old), new) in target.iter_mut().zip(before).zip(after) {
                if old != new {
                    copy_changes(slot, old, new);
                }
            }
        }
        (target, _, after) => *target = after.clone(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn only_the_changed_fields_are_copied() {
        let before = json!({ "a": [1, 2, 3], "b": { "c": 1 }, "gone": 0 });
        let after = json!({ "a": [1, 9, 3], "b": { "c": 1 }, "new": true });
        let mut target = json!({ "a": [7, 7, 7], "b": { "c": 5 }, "gone": 4 });
        copy_changes(&mut target, &before, &after);
        assert_eq!(
            target,
            json!({ "a": [7, 9, 7], "b": { "c": 5 }, "new": true })
        );
    }

    #[test]
    fn copies_get_the_next_free_number() {
        let mut names = Names(["chaise".to_owned(), "chaise 3".to_owned()].into());
        assert_eq!(names.free("chaise"), "chaise 2");
        assert_eq!(names.free("chaise 3"), "chaise 4");
        assert_eq!(names.free("table"), "table");
    }
}
