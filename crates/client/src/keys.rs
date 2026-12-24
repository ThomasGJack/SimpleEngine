//! Touches clavier → ressource `PressedKeys` lue par les scripts (`input.key_down`).

use std::collections::HashMap;

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_core::PressedKeys;
use winit::event::{ElementState, KeyEvent};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};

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

/// Touche de la rangée des chiffres (`"digit1"`), la même sur AZERTY, où elle écrit `&`.
#[must_use]
pub fn digit_name(key: PhysicalKey) -> Option<String> {
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    Some(format!("{code:?}").to_lowercase()).filter(|name| name.starts_with("digit"))
}

/// Touche du jeu pour `code` : M est suivie d'après ce qu'elle écrit, car l'écran l'annonce par sa
/// lettre et un clavier français la place ailleurs. Les autres gardent leur place, comme ZQSD.
#[must_use]
pub fn game_key(code: KeyCode, logical: &Key) -> KeyCode {
    match logical {
        Key::Character(text) if text.eq_ignore_ascii_case("m") => KeyCode::KeyM,
        _ => code,
    }
}

/// Nom donné à chaque touche enfoncée. Maj relâchée entre-temps, une même touche écrit autre chose
/// (`1` puis `&` sur AZERTY) : c'est ce nom-ci qu'il faut relâcher.
#[derive(Resource, Default)]
struct HeldNames(HashMap<PhysicalKey, String>);

/// Note l'appui ou le relâchement d'une touche du clavier dans le monde.
pub fn apply_event(world: &mut World, event: &KeyEvent) {
    let pressed = event.state == ElementState::Pressed;
    apply(world, event.physical_key, &event.logical_key, pressed);
}

/// Comme [`apply_event`], touche par touche : sa place sur le clavier et ce qu'elle écrit.
pub fn apply(world: &mut World, physical: PhysicalKey, logical: &Key, pressed: bool) {
    let mut held = world.get_resource_or_insert_with(HeldNames::default);
    let before = held.0.remove(&physical);
    if pressed && let Some(name) = key_name(logical) {
        held.0.insert(physical, name);
    }
    if let Some(name) = before {
        set_key(world, name, false);
    }
    apply_key(world, logical, pressed);
    if let Some(name) = digit_name(physical) {
        set_key(world, name, pressed);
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
    world.remove_resource::<HeldNames>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_map_key_is_the_one_that_writes_m() {
        let wrote = |text: &str| Key::Character(text.into());
        // Clavier français : M est à droite du L, et sa place américaine écrit une virgule.
        assert_eq!(game_key(KeyCode::Semicolon, &wrote("m")), KeyCode::KeyM);
        assert_eq!(game_key(KeyCode::Semicolon, &wrote("M")), KeyCode::KeyM);
        assert_eq!(game_key(KeyCode::KeyM, &wrote("m")), KeyCode::KeyM);
        // La marche reste à sa place, quoi que la touche écrive.
        assert_eq!(game_key(KeyCode::KeyW, &wrote("z")), KeyCode::KeyW);
    }

    #[test]
    fn digits_do_not_depend_on_the_layout() {
        let name = |code| digit_name(PhysicalKey::Code(code));
        assert_eq!(name(KeyCode::Digit1).as_deref(), Some("digit1"));
        assert_eq!(name(KeyCode::KeyA), None);
    }

    /// Maj + la touche `1` d'un AZERTY, Maj relâchée la première : rien ne reste enfoncé.
    #[test]
    fn a_key_released_under_another_name_is_not_stuck() {
        let mut world = World::new();
        let one = PhysicalKey::Code(KeyCode::Digit1);
        apply(&mut world, one, &Key::Character("1".into()), true);
        let down = &world.resource::<PressedKeys>().0;
        assert!(down.contains("1") && down.contains("digit1"));
        apply(&mut world, one, &Key::Character("&".into()), false);
        assert!(world.resource::<PressedKeys>().0.is_empty());
    }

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
