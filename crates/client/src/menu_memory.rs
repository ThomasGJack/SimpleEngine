//! Choix du joueur dans les menus, gardés d'une partie à l'autre : pseudo, voiture, couleur,
//! adresse rejointe et options.
//!
//! Le fichier est dans le dossier du joueur, à côté de ses touches et de son accessibilité (qui
//! ont leurs propres fichiers). Le jeu en solo et la partie en ligne lisent le même : ce qui est
//! choisi d'un côté se retrouve de l'autre.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_race::garage::{CAR_KEY, COLOR_KEY};
use se_race::ui::NAME_KEY;
use se_ui::{FlowEvent, UiFlow, UiValue};
use serde::{Deserialize, Serialize};

/// Fichier des choix, dans le dossier de données du joueur.
pub const USER_MENU_FILE: &str = "menu_user.json";
/// Champ de saisie de l'adresse à rejoindre.
pub const ADDRESS_KEY: &str = "online.address";
/// Début des identifiants des écrans d'options.
const OPTIONS: &str = "options.";
/// Écrans d'options déjà gardés ailleurs ([`crate::accessibility`], [`crate::player_options`]).
const KEPT_ELSEWHERE: [&str; 5] = [
    "options.accessibility.",
    "options.assist.",
    "options.audio.",
    "options.graphics.",
    "options.controls.",
];

#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    version: u32,
    /// Lues une à une : `UiValue` ne reconnaît pas les nombres à précision libre de `serde_json`.
    values: BTreeMap<String, serde_json::Value>,
}

/// Choix gardés et leur fichier.
#[derive(Resource, Debug)]
struct MenuMemory {
    path: PathBuf,
    values: BTreeMap<String, UiValue>,
}

fn kept(key: &str) -> bool {
    [NAME_KEY, ADDRESS_KEY, CAR_KEY, COLOR_KEY].contains(&key)
        || (key.starts_with(OPTIONS) && !KEPT_ELSEWHERE.iter().any(|p| key.starts_with(p)))
}

fn read(path: &Path) -> Result<BTreeMap<String, UiValue>> {
    if !path.is_file() {
        return Ok(BTreeMap::new());
    }
    let text = std::fs::read_to_string(path)?;
    let saved: Saved = serde_json::from_str(&text)?;
    if saved.version != 1 {
        bail!("version {} inconnue (attendu : 1)", saved.version);
    }
    let value = |v: serde_json::Value| match v {
        serde_json::Value::Bool(b) => Some(UiValue::Bool(b)),
        serde_json::Value::Number(n) => n.as_f64().map(UiValue::Number),
        serde_json::Value::String(s) => Some(UiValue::Text(s)),
        _ => None,
    };
    Ok(saved
        .values
        .into_iter()
        .filter_map(|(key, v)| Some((key, value(v)?)))
        .collect())
}

/// Relit les choix de la partie précédente et les donne aux écrans, comme si le joueur venait de
/// les faire ; les suivants seront gardés dans `dir`. Rend une ligne pour la console si le
/// fichier est illisible.
pub fn open(world: &mut World, dir: &Path) -> Option<String> {
    let path = dir.join(USER_MENU_FILE);
    let (mut values, problem) = match read(&path) {
        Ok(values) => (values, None),
        Err(e) => (
            BTreeMap::new(),
            Some(format!(
                "choix du menu ignorés, « {} » : {e:#}",
                path.display()
            )),
        ),
    };
    values.retain(|key, _| kept(key));
    if let Some(mut flow) = world.get_non_send_mut::<UiFlow>() {
        for (key, value) in &values {
            flow.remember(key, value.clone());
        }
        flow.push_events(values.iter().map(|(key, value)| FlowEvent::Changed {
            key: key.clone(),
            value: value.clone(),
        }));
    }
    world.insert_resource(MenuMemory { path, values });
    problem
}

/// Garde les choix que le joueur vient de faire. Rend une ligne pour la console si l'écriture
/// échoue.
pub fn on_events(world: &mut World, events: &[FlowEvent]) -> Option<String> {
    let mut memory = world.get_resource_mut::<MenuMemory>()?;
    let mut changed = false;
    for event in events {
        let (key, value) = match event {
            FlowEvent::Changed { key, value } if kept(key) => (key.as_str(), value.clone()),
            FlowEvent::Action { action, .. } => match se_race::ui::choice_action(action) {
                Some((key, value)) => (key, UiValue::Text(value.to_owned())),
                None => continue,
            },
            _ => continue,
        };
        if memory.values.get(key) != Some(&value) {
            memory.values.insert(key.to_owned(), value);
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    write(&memory)
        .err()
        .map(|e| format!("choix du menu non gardés : {e:#}"))
}

fn write(memory: &MenuMemory) -> Result<()> {
    if let Some(dir) = memory.path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let values = memory
        .values
        .iter()
        .map(|(key, value)| Ok((key.clone(), serde_json::to_value(value)?)))
        .collect::<Result<_>>()?;
    let text = serde_json::to_string_pretty(&Saved { version: 1, values })?;
    se_core::write_atomic(&memory.path, text)
        .with_context(|| format!("« {} »", memory.path.display()))
}

/// Texte gardé ou affiché sous ce nom ; vide si le joueur n'a rien écrit.
#[must_use]
pub fn text(world: &World, key: &str) -> String {
    match world
        .get_non_send::<UiFlow>()
        .and_then(|flow| flow.setting(key))
    {
        Some(UiValue::Text(text)) => text.trim().to_owned(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_come_back_next_time() {
        let dir = std::env::temp_dir().join(format!("se_menu_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets/ui")).unwrap();
        let start = || {
            let mut world = World::new();
            crate::game_ui::load_flow(&mut world, &dir.join("assets"), None);
            assert_eq!(open(&mut world, &dir), None);
            world
        };
        let mut world = start();
        let set = |key: &str, value: UiValue| FlowEvent::Changed {
            key: key.to_owned(),
            value,
        };
        let click = |action: &str| FlowEvent::Action {
            action: action.to_owned(),
            screen: "menu".to_owned(),
            widget: None,
        };
        let events = [
            set(NAME_KEY, UiValue::Text("Léa".into())),
            set("options.camera.shake", UiValue::Number(40.0)),
            set("options.accessibility.text", UiValue::Number(150.0)),
            set("race.laps", UiValue::Text("3 tours".into())),
            click("race.color:#1f5fd0"),
        ];
        assert_eq!(on_events(&mut world, &events), None);

        let mut world = start();
        assert_eq!(text(&world, NAME_KEY), "Léa");
        assert_eq!(text(&world, COLOR_KEY), "#1f5fd0");
        let mut flow = world.get_non_send_mut::<UiFlow>().unwrap();
        assert_eq!(
            flow.stored("options.camera.shake"),
            Some(&UiValue::Number(40.0))
        );
        // Ni les réglages gardés ailleurs, ni ceux d'une seule partie.
        assert_eq!(flow.stored("options.accessibility.text"), None);
        assert_eq!(flow.stored("race.laps"), None);
        // Le jeu les applique comme un choix du joueur.
        assert_eq!(flow.take_events().len(), 3);

        std::fs::write(dir.join(USER_MENU_FILE), "{").unwrap();
        let mut world = World::new();
        assert!(open(&mut world, &dir).is_some_and(|e| e.contains(USER_MENU_FILE)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
