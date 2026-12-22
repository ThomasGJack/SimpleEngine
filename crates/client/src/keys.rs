//! Touches clavier → ressource `PressedKeys` lue par les scripts (`input.key_down`).

use bevy_ecs::world::World;
use se_core::PressedKeys;
use winit::keyboard::{Key, NamedKey};

/// Nom d'une touche, en minuscules : caractère (`"w"`) ou touche nommée (`"arrowup"`).
#[must_use]
pub fn key_name(key: &Key) -> Option<String> {
    match key {
        Key::Character(c) => Some(c.to_lowercase()),
        Key::Named(NamedKey::Space) => Some("space".to_owned()),
        Key::Named(named) => Some(format!("{named:?}").to_lowercase()),
        _ => None,
    }
}

/// Note l'appui ou le relâchement de `key` dans le monde.
pub fn apply_key(world: &mut World, key: &Key, pressed: bool) {
    if let Some(name) = key_name(key) {
        set_key(world, name, pressed);
    }
}

/// Note l'appui ou le relâchement de la touche `name` (`"w"`, `"arrowup"`).
pub fn set_key(world: &mut World, name: String, pressed: bool) {
    let mut keys = world.get_resource_or_insert_with(PressedKeys::default);
    if pressed {
        keys.0.insert(name);
    } else {
        keys.0.remove(&name);
    }
}

/// Relâche toutes les touches (perte de focus).
pub fn release_all(world: &mut World) {
    if let Some(mut keys) = world.get_resource_mut::<PressedKeys>() {
        keys.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_lowercase() {
        assert_eq!(key_name(&Key::Character("W".into())).as_deref(), Some("w"));
        assert_eq!(
            key_name(&Key::Named(NamedKey::ArrowUp)).as_deref(),
            Some("arrowup")
        );
        assert_eq!(
            key_name(&Key::Named(NamedKey::Space)).as_deref(),
            Some("space")
        );
    }
}
