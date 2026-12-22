//! Accessibilité appliquée partout (phase 144).
//!
//! Les réglages vivent dans le monde ([`AccessibilitySettings`]) : valeurs du projet
//! (`assets/accessibility.toml`), puis choix du joueur gardés dans son dossier. L'interface, les
//! textes, le rendu 2D et le rendu 3D les lisent tous au même endroit. L'écran
//! `options.accessibility` livré avec le moteur les change sans une ligne de code.

use std::path::{Path, PathBuf};

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_access::{PlayerAssist, hold_actions, repeat_actions};
use se_color::ColorFilter;
use se_input::{Hand, InputAssist};
use se_script::ScriptActions;
use se_ui::{ACCESSIBILITY_FILE, AccessibilitySettings, FlowEvent, UiFlow, UiValue};

/// Choix du joueur, dans son dossier de données.
pub const USER_ACCESSIBILITY_FILE: &str = "accessibility_user.toml";
/// Début des identifiants de l'écran d'options.
const SCREEN: &str = "options.accessibility.";

/// Début des identifiants de l'écran des commandes adaptées (phase 165).
const ASSIST: &str = "options.assist.";

/// Où garder les choix du joueur (absent : pour cette partie seulement).
#[derive(Resource, Debug, Clone)]
struct UserFile(PathBuf);

/// Lit les réglages : fichier du joueur s'il existe, sinon celui du projet. Renvoie une ligne
/// pour la console si un fichier est invalide (les réglages actuels restent).
pub fn load(world: &mut World, assets: &Path) -> Option<String> {
    let user = world
        .get_resource::<UserFile>()
        .map(|f| f.0.clone())
        .filter(|p| p.exists());
    let path = user.unwrap_or_else(|| assets.join(ACCESSIBILITY_FILE));
    match AccessibilitySettings::load_or_default(&path) {
        Ok(settings) => {
            if world.get_resource::<AccessibilitySettings>() != Some(&settings) {
                world.insert_resource(settings);
            }
            None
        }
        Err(e) => {
            world.get_resource_or_insert_with(AccessibilitySettings::default);
            Some(e.to_string())
        }
    }
}

/// Garde les choix du joueur dans `dir` et relit ceux de la partie précédente.
pub fn set_user_dir(world: &mut World, assets: &Path, dir: &Path) -> Option<String> {
    world.insert_resource(UserFile(dir.join(USER_ACCESSIBILITY_FILE)));
    load(world, assets)
}

/// Réglages actuels (valeurs par défaut si rien n'est chargé).
#[must_use]
pub fn current(world: &World) -> AccessibilitySettings {
    world
        .get_resource::<AccessibilitySettings>()
        .cloned()
        .unwrap_or_default()
}

/// Filtre de couleurs de toute l'image.
#[must_use]
pub fn color_matrix(world: &World) -> se_color::ColorMatrix {
    world
        .get_resource::<AccessibilitySettings>()
        .map_or(se_color::IDENTITY, AccessibilitySettings::color_matrix)
}

const FILTERS: [(&str, ColorFilter); 5] = [
    ("Aucun", ColorFilter::None),
    ("Protanopie", ColorFilter::Protanopia),
    ("Deutéranopie", ColorFilter::Deuteranopia),
    ("Tritanopie", ColorFilter::Tritanopia),
    ("Noir et blanc", ColorFilter::Grayscale),
];

/// Donne les réglages aux écrans : apparence, et valeurs de l'écran d'options.
pub(crate) fn sync(world: &World, flow: &mut UiFlow) {
    sync_assist(world, flow);
    let Some(s) = world.get_resource::<AccessibilitySettings>() else {
        return;
    };
    if flow.accessibility() == s {
        return;
    }
    let filter = FILTERS
        .iter()
        .find(|(_, f)| *f == s.color_filter)
        .map_or("Aucun", |(name, _)| name);
    for (key, value) in [
        (
            "text",
            UiValue::Number(f64::from(s.text_scale * 100.0).round()),
        ),
        ("contrast", UiValue::Bool(s.high_contrast)),
        ("motion", UiValue::Bool(s.reduced_motion)),
        ("subtitles", UiValue::Bool(s.subtitles)),
        ("captions", UiValue::Bool(s.sound_captions)),
        ("subtitle_bg", UiValue::Bool(s.subtitle_background)),
        ("colorblind", UiValue::Text(filter.to_owned())),
    ] {
        flow.remember(&format!("{SCREEN}{key}"), value);
    }
    // Un écran devenu invalide garde son ancienne version ; `scan` signale déjà l'erreur.
    let _ = flow.set_accessibility(s);
}

const HANDS: [(&str, Hand); 3] = [
    ("Les deux mains", Hand::Both),
    ("La main gauche", Hand::Left),
    ("La main droite", Hand::Right),
];

/// Valeurs de l'écran des commandes adaptées.
fn sync_assist(world: &World, flow: &mut UiFlow) {
    let Some(s) = world.get_resource::<PlayerAssist>().map(|a| &a.settings) else {
        return;
    };
    let hand = HANDS
        .iter()
        .find(|(_, h)| *h == s.one_hand)
        .map_or(HANDS[0].0, |(name, _)| name);
    let number = |v: f32, scale: f32| UiValue::Number(f64::from((v * scale).round()));
    for (key, value) in [
        ("one_hand", UiValue::Text(hand.to_owned())),
        ("toggle", UiValue::Bool(!s.toggle.is_empty())),
        ("repeat", UiValue::Bool(!s.auto_repeat.is_empty())),
        ("hold_delay", number(s.hold_delay, 1000.0)),
        ("ignore_repeat", number(s.ignore_repeat, 1000.0)),
        ("aim", number(s.aim_assist, 100.0)),
        ("speed", number(s.game_speed, 100.0)),
    ] {
        let key = format!("{ASSIST}{key}");
        if flow.stored(&key) != Some(&value) {
            flow.remember(&key, value);
        }
    }
}

/// Les actions du jeu qu'un écran d'options peut faire basculer ou répéter.
fn action_names(world: &World) -> Vec<String> {
    world
        .get_resource::<ScriptActions>()
        .map(|a| a.known().map(str::to_owned).collect())
        .unwrap_or_default()
}

fn change_assist(world: &World, s: &mut InputAssist, key: &str, value: &UiValue) {
    let on = |on: bool, find: fn(&[String]) -> Vec<String>| {
        if on {
            find(&action_names(world))
        } else {
            Vec::new()
        }
    };
    match (key, value) {
        ("one_hand", UiValue::Text(name)) => {
            if let Some((_, hand)) = HANDS.iter().find(|(n, _)| n == name) {
                s.one_hand = *hand;
            }
        }
        ("toggle", UiValue::Bool(v)) => s.toggle = on(*v, hold_actions),
        ("repeat", UiValue::Bool(v)) => s.auto_repeat = on(*v, repeat_actions),
        ("hold_delay", UiValue::Number(v)) => s.hold_delay = (*v as f32 / 1000.0).clamp(0.0, 2.0),
        ("ignore_repeat", UiValue::Number(v)) => {
            s.ignore_repeat = (*v as f32 / 1000.0).clamp(0.0, 2.0);
        }
        ("aim", UiValue::Number(v)) => s.aim_assist = (*v as f32 / 100.0).clamp(0.0, 1.0),
        ("speed", UiValue::Number(v)) => s.game_speed = (*v as f32 / 100.0).clamp(0.3, 1.0),
        _ => {}
    }
}

fn change(s: &mut AccessibilitySettings, key: &str, value: &UiValue) -> bool {
    match (key, value) {
        ("text", UiValue::Number(v)) => {
            s.text_scale = (*v as f32 / 100.0).clamp(0.75, 2.0);
        }
        ("contrast", UiValue::Bool(v)) => s.high_contrast = *v,
        ("motion", UiValue::Bool(v)) => s.reduced_motion = *v,
        ("subtitles", UiValue::Bool(v)) => s.subtitles = *v,
        ("captions", UiValue::Bool(v)) => s.sound_captions = *v,
        ("subtitle_bg", UiValue::Bool(v)) => s.subtitle_background = *v,
        ("colorblind", UiValue::Text(name)) => {
            let Some((_, filter)) = FILTERS.iter().find(|(n, _)| n == name) else {
                return false;
            };
            s.color_filter = *filter;
        }
        _ => return false,
    }
    true
}

/// Choix faits par le joueur dans l'écran d'options : appliqués tout de suite et gardés.
/// Renvoie une ligne pour la console si l'enregistrement échoue.
pub fn on_events(world: &mut World, events: &[FlowEvent]) -> Option<String> {
    let mut assist = world
        .get_resource::<PlayerAssist>()
        .cloned()
        .unwrap_or_default();
    let before = assist.settings.clone();
    for event in events {
        if let FlowEvent::Changed { key, value } = event
            && let Some(name) = key.strip_prefix(ASSIST)
        {
            change_assist(world, &mut assist.settings, name, value);
        }
    }
    let reset = |screen: &str| {
        events.iter().any(|e| {
            matches!(e, FlowEvent::Action { action, screen: s, .. }
                if action == "defaults" && format!("{s}.") == screen)
        })
    };
    if reset(ASSIST) {
        assist.settings = InputAssist::default();
    }
    if assist.settings != before {
        // Gardé par `GameIo` avec les touches du joueur.
        world.insert_resource(assist);
    }
    let mut settings = current(world);
    let mut changed = false;
    for event in events {
        if let FlowEvent::Changed { key, value } = event
            && let Some(name) = key.strip_prefix(SCREEN)
        {
            changed |= change(&mut settings, name, value);
        }
    }
    if reset(SCREEN) {
        settings = AccessibilitySettings::default();
        changed = true;
    }
    if !changed || settings == current(world) {
        return None;
    }
    let saved = world
        .get_resource::<UserFile>()
        .map(|f| settings.save(&f.0));
    world.insert_resource(settings);
    saved.and_then(Result::err).map(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_are_applied_and_kept() {
        let dir = std::env::temp_dir().join(format!("se_acces_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut world = World::new();
        assert_eq!(set_user_dir(&mut world, &dir, &dir.join("joueur")), None);
        let set = |key: &str, value| FlowEvent::Changed {
            key: format!("{SCREEN}{key}"),
            value,
        };
        let events = [
            set("text", UiValue::Number(150.0)),
            set("colorblind", UiValue::Text("Tritanopie".into())),
            set("motion", UiValue::Bool(true)),
        ];
        assert_eq!(on_events(&mut world, &events), None);
        assert_ne!(color_matrix(&world), se_color::IDENTITY);
        // Partie suivante.
        let mut again = World::new();
        set_user_dir(&mut again, &dir, &dir.join("joueur"));
        assert_eq!(current(&again), current(&world));
        assert_eq!(current(&again).text_scale, 1.5);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
