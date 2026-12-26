//! Objets prêts à poser dans l'éditeur : faire un prefab de la sélection, régler un objet posé,
//! le reporter dans son prefab ou l'y ramener. Mêmes commandes que les outils MCP `prefab_*`.

use std::collections::BTreeMap;

use se_command::prefab::{
    Difference, MANY_ROOTS, Parts, apply_instance, capture, change_prefab, data_settings,
    detach_commands, differences, instance_parts, instance_root, instances_of, link_commands,
    prefab_from_object, prefab_of, prefab_parts, revert_instance, setting_command, setting_value,
};
use se_command::{Command, EntityId, assign_ids};
use se_core::{PrefabSetting, load_prefab, prefab_settings};
use se_ecs::entity::Entity;
use serde_json::Value;

use crate::state::{EditorState, PlayMode};

/// Ce que l'Inspecteur montre d'un objet posé.
#[derive(Debug, Clone)]
pub struct PlacedPrefab {
    /// Objet posé (la partie sélectionnée peut être dedans).
    pub root: EntityId,
    /// Prefab d'où il vient.
    pub path: String,
    /// Rôle de l'objet, en une phrase.
    pub description: String,
    /// Autres objets de la scène posés depuis le même prefab.
    pub others: usize,
    /// Réglages et leur valeur sur cet objet.
    pub settings: Vec<(String, PrefabSetting, Option<Value>)>,
    /// Ce qui le distingue de son prefab, réglages mis à part.
    pub changes: Vec<Difference>,
}

impl EditorState {
    /// L'objet posé auquel `id` appartient ; `None` s'il ne vient pas d'un prefab.
    ///
    /// # Errors
    /// Prefab disparu ou illisible.
    pub fn placed_prefab(&mut self, id: EntityId) -> Result<Option<PlacedPrefab>, String> {
        let Some(entity) = self.entity(id) else {
            return Ok(None);
        };
        let Some(root) = instance_root(&self.engine.world, entity) else {
            return Ok(None);
        };
        let path = prefab_of(&self.engine.world, root)?;
        let others = instances_of(&mut self.engine.world, &path).len() - 1;
        let world = &self.engine.world;
        let registry = &self.engine.registry;
        let file = load_prefab(&self.assets_root, &path).map_err(|e| e.to_string())?;
        let known = prefab_settings(&self.assets_root, &file).map_err(|e| e.to_string())?;
        let model = prefab_parts(&self.assets_root, registry, &path, None)?.ok_or(MANY_ROOTS)?;
        let mine = capture(world, registry, &instance_parts(world, root).0)?;
        let is_setting = |d: &Difference| {
            known
                .values()
                .any(|s| s.entity.as_deref().unwrap_or(&model.root) == d.part && s.field == d.field)
        };
        let changes = differences(&model, &mine)
            .into_iter()
            .filter(|d| !is_setting(d))
            .collect();
        Ok(Some(PlacedPrefab {
            root: world.get::<EntityId>(root).copied().unwrap_or(id),
            path,
            description: file.description,
            others,
            settings: known
                .into_iter()
                .map(|(name, s)| {
                    let value = setting_value(&mine, &s).cloned();
                    (name, s, value)
                })
                .collect(),
            changes,
        }))
    }

    /// Fait un prefab de `ids` et lie l'objet à ce prefab ; plusieurs objets sont d'abord
    /// groupés. Renvoie son chemin.
    ///
    /// # Errors
    /// Partie en cours, aucun objet, ou objet impossible à écrire.
    pub fn make_prefab(&mut self, ids: &[EntityId]) -> Result<String, String> {
        self.not_playing()?;
        assign_ids(&mut self.engine.world, &self.engine.registry);
        let id = match self.roots_of(ids).as_slice() {
            [] => return Err("choisis d'abord un objet de la scène".to_owned()),
            [one] => *one,
            several => self.group(several, "objet")?,
        };
        let entity = self.entity(id).ok_or("objet introuvable")?;
        let (mut file, links) =
            prefab_from_object(&self.engine.world, &self.engine.registry, entity)?;
        let parts = Parts {
            root: file
                .entities
                .first()
                .map(|e| e.name.clone())
                .unwrap_or_default(),
            parts: file
                .entities
                .iter()
                .map(|e| (e.name.clone(), e.components.clone()))
                .collect(),
        };
        let every: Vec<String> = parts.parts.keys().cloned().collect();
        data_settings(&mut file, &parts, &every);
        let stem = self
            .name_of(id)
            .and_then(|n| crate::scenes::file_stem(&n))
            .unwrap_or_else(|| "objet".to_owned());
        let path = (1..)
            .map(|n| match n {
                1 => format!("prefabs/{stem}.seprefab"),
                n => format!("prefabs/{stem}-{n}.seprefab"),
            })
            .find(|p| !self.assets_root.join(p).exists())
            .ok_or("aucun nom de fichier libre")?;
        let change = change_prefab(
            &self.assets_root,
            &mut self.engine.world,
            &self.engine.registry,
            &path,
            &file,
        )?;
        let mut commands = change.commands;
        commands.extend(link_commands(&path, &links));
        self.run_prefab(format!("créer le prefab « {path} »"), commands)?;
        Ok(path)
    }

    /// Change un réglage de l'objet posé `root`.
    ///
    /// # Errors
    /// Réglage inconnu ou hors limites.
    pub fn set_prefab_setting(
        &mut self,
        root: EntityId,
        name: &str,
        value: &Value,
    ) -> Result<(), String> {
        let (entity, path) = self.linked(root)?;
        let file = load_prefab(&self.assets_root, &path).map_err(|e| e.to_string())?;
        let known: BTreeMap<String, PrefabSetting> =
            prefab_settings(&self.assets_root, &file).map_err(|e| e.to_string())?;
        let command = setting_command(
            &self.engine.world,
            &self.engine.registry,
            entity,
            &known,
            name,
            value,
        )?;
        self.run_prefab(format!("régler « {name} »"), vec![command])
    }

    /// Reporte l'objet posé `root` dans son prefab : les autres objets suivent. Renvoie combien
    /// d'objets ont changé, dans toutes les scènes du projet.
    ///
    /// # Errors
    /// Partie en cours, prefab illisible.
    pub fn apply_to_prefab(&mut self, root: EntityId) -> Result<usize, String> {
        self.not_playing()?;
        let (entity, path) = self.linked(root)?;
        let (change, left) = apply_instance(
            &self.assets_root,
            &mut self.engine.world,
            &self.engine.registry,
            entity,
            false,
        )?;
        let count = change.open + change.scenes.iter().map(|(_, n)| n).sum::<usize>();
        self.run_prefab(format!("mettre à jour « {path} »"), change.commands)?;
        if left.is_empty() {
            Ok(count)
        } else {
            Err(format!(
                "prefab mis à jour, sauf ce qui vient d'un autre prefab : {}",
                left.join(", ")
            ))
        }
    }

    /// Rend l'objet posé `root` identique à son prefab ; il garde sa place et ses réglages.
    ///
    /// # Errors
    /// Prefab illisible.
    pub fn revert_to_prefab(&mut self, root: EntityId) -> Result<(), String> {
        let (entity, path) = self.linked(root)?;
        let commands = revert_instance(
            &self.assets_root,
            &self.engine.world,
            &self.engine.registry,
            entity,
            false,
        )?;
        self.run_prefab(format!("revenir à « {path} »"), commands)
    }

    /// Coupe le lien entre l'objet posé `root` et son prefab.
    ///
    /// # Errors
    /// Objet sans prefab.
    pub fn detach_from_prefab(&mut self, root: EntityId) -> Result<(), String> {
        let (entity, _) = self.linked(root)?;
        let commands = detach_commands(&self.engine.world, entity);
        self.run_prefab("détacher du prefab".to_owned(), commands)
    }

    fn linked(&mut self, root: EntityId) -> Result<(Entity, String), String> {
        let entity = self.entity(root).ok_or("objet introuvable")?;
        Ok((entity, prefab_of(&self.engine.world, entity)?))
    }

    /// Stop remettrait les objets de la scène, mais pas le fichier du prefab.
    fn not_playing(&self) -> Result<(), String> {
        if self.mode() == PlayMode::Edit {
            Ok(())
        } else {
            Err("arrête d'abord la partie".to_owned())
        }
    }

    fn run_prefab(&mut self, label: String, commands: Vec<Command>) -> Result<(), String> {
        if commands.is_empty() {
            return Ok(());
        }
        let batch = Command::Batch { label, commands };
        let done = self.execute(batch).is_some();
        done.then_some(())
            .ok_or_else(|| "refusé : voir les messages".to_owned())
    }
}
