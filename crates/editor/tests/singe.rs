//! Clics, touches et textes au hasard dans l'éditeur entier : rien ne plante, chaque image se
//! dessine, et tout annuler puis tout rétablir redonne la même scène.
//!
//! `SE_CHASSE_GRAINE=<n>` rejoue une suite, `SE_CHASSE_SUITES=<n>` en essaie davantage,
//! `SE_SINGE_GESTES=<n>` les allonge. En cas d'échec, les derniers gestes sont affichés.

#![allow(clippy::unwrap_used)]

#[path = "commun/hasard.rs"]
mod hasard;

use std::sync::{Arc, Mutex};

use editor::headless::HeadlessEditor;
use editor::state::{EditorState, PlayMode, Severity};
use egui::accesskit::Role;
use egui::{Key, Modifiers, PointerButton, pos2};
use hasard::{Rng, gaps_beyond, seeds, shot};

/// Ce qui sort de l'éditeur (processus, réseau, longue compilation) n'est pas cliqué.
const OUTSIDE: [&str; 22] = [
    "build",
    "déploy",
    "publi",
    "envoy",
    "héberg",
    "rejoin",
    "connec",
    "install",
    "télécharg",
    "serveur",
    "client",
    "multijoueur",
    "marche pas",
    "aide",
    "de zéro",
    "entraîn",
    "apprend",
    "en ligne",
    "exporter",
    "tester à",
    "joueurs",
    "mcp",
];

fn outside(label: &str) -> bool {
    let label = label.to_lowercase();
    OUTSIDE.iter().any(|w| label.contains(w))
}

const TEXTS: [&str; 9] = [
    "",
    "caisse",
    "-1",
    "0",
    "1e30",
    "NaN",
    "é ü 日本",
    "../..",
    "{\"a\": 1}",
];

const KEYS: [(Key, Modifiers); 18] = [
    (Key::Z, Modifiers::COMMAND),
    (Key::Y, Modifiers::COMMAND),
    (Key::D, Modifiers::COMMAND),
    (Key::A, Modifiers::COMMAND),
    (Key::S, Modifiers::COMMAND),
    (Key::C, Modifiers::COMMAND),
    (Key::V, Modifiers::COMMAND),
    (Key::Delete, Modifiers::NONE),
    (Key::Escape, Modifiers::NONE),
    (Key::Enter, Modifiers::NONE),
    (Key::F5, Modifiers::NONE),
    (Key::F, Modifiers::NONE),
    (Key::W, Modifiers::NONE),
    (Key::E, Modifiers::NONE),
    (Key::R, Modifiers::NONE),
    (Key::Tab, Modifiers::NONE),
    (Key::ArrowDown, Modifiers::NONE),
    (Key::P, Modifiers::COMMAND),
];

fn gesture(editor: &mut HeadlessEditor, rng: &mut Rng) -> Result<String, String> {
    let any = |rng: &mut Rng| {
        let (x, y) = (rng.below(1280), rng.below(800));
        pos2(x as f32, y as f32)
    };
    match rng.below(20) {
        0..=11 => {
            let choices: Vec<_> = editor
                .widgets()
                .iter()
                .filter(|w| w.enabled && w.role != Role::Label && !outside(&w.label))
                .cloned()
                .collect();
            if choices.is_empty() {
                editor.key(Key::Escape, Modifiers::NONE)?;
                return Ok("rien à cliquer".to_owned());
            }
            let w = &choices[rng.below(choices.len())];
            let what = format!("clic {:?} « {:.40} »", w.role, w.label);
            editor.click_at(w.rect.center(), PointerButton::Primary, 1)?;
            if matches!(w.role, Role::TextInput | Role::SpinButton) {
                let text = TEXTS[rng.below(TEXTS.len())];
                editor.key(Key::A, Modifiers::COMMAND)?;
                editor.type_text(text)?;
                editor.key(Key::Enter, Modifiers::NONE)?;
                return Ok(format!("{what} puis « {text} »"));
            }
            Ok(what)
        }
        12..=14 => {
            let (key, modifiers) = KEYS[rng.below(KEYS.len())];
            editor.key(key, modifiers)?;
            Ok(format!("touche {key:?} {modifiers:?}"))
        }
        15 | 16 => {
            let (a, b) = (any(rng), any(rng));
            editor.drag(a, b, 4)?;
            Ok(format!("glisser {a:?} à {b:?}"))
        }
        17 => {
            let at = any(rng);
            editor.click_at(at, PointerButton::Secondary, 1)?;
            Ok(format!("clic droit {at:?}"))
        }
        18 => {
            let at = any(rng);
            editor.scroll(at, rng.coord() as f32 * 20.0)?;
            Ok(format!("molette {at:?}"))
        }
        _ => {
            editor.frames(5)?;
            Ok("attendre".to_owned())
        }
    }
}

#[test]
fn random_gestures_never_break_the_editor() {
    let gestures = std::env::var("SE_SINGE_GESTES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(40);
    let panics = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = Arc::clone(&panics);
    std::panic::set_hook(Box::new(move |info| {
        eprintln!("{info}\n{}", std::backtrace::Backtrace::capture());
        if let Ok(mut list) = seen.lock() {
            list.push(info.to_string());
        }
    }));
    let mut problems = Vec::new();
    for seed in seeds(2) {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let dir = std::env::temp_dir().join(format!("se_singe_{}_{seed}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
        state.recent_file = dir.join("projets.json");
        state.projects_dir = dir.clone();
        let template = ["plateforme-2d", "collecte-3d"][rng.below(2)];
        // Sans carte graphique, un projet 3D est dix fois plus lent à essayer.
        let chosen = std::env::var("SE_SINGE_MODELE");
        let template = chosen.as_deref().unwrap_or(template);
        state.create_project("Singe", &dir, template).unwrap();
        let mut editor = Box::new(HeadlessEditor::new(state, (1280, 800)).unwrap());
        editor.ui.welcome.set_parent(&dir);
        editor.ui.welcome.open = false;
        // Sans carte graphique, dessiner la scène prend presque tout le temps.
        editor.set_render_scale(0.05);
        editor.frames(3).unwrap();
        let mut trail = Vec::new();
        for _ in 0..gestures {
            let before = editor.state.console.len();
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                gesture(&mut editor, &mut rng)
            }));
            let failed = match done {
                Ok(Ok(what)) => {
                    let errors = editor.state.console.iter().skip(before);
                    let errors: Vec<_> = errors
                        .filter(|l| l.severity == Severity::Error)
                        .map(|l| l.text.clone())
                        .collect();
                    trail.push(format!("{what} {}", errors.join(" / ")));
                    None
                }
                Ok(Err(e)) => Some(e),
                Err(_) => Some("plantage".to_owned()),
            };
            let list = std::mem::take(&mut *panics.lock().unwrap());
            if failed.is_some() || !list.is_empty() {
                let last = trail.len().saturating_sub(12);
                let scene = dir.with_extension("json");
                std::fs::write(&scene, shot(&mut editor.state).to_string()).unwrap();
                problems.push(format!(
                    "graine {seed}, geste {}, scène {} : {} {}\n    {}",
                    trail.len(),
                    scene.display(),
                    failed.unwrap_or_default(),
                    list.join("\n"),
                    trail[last..].join("\n    ")
                ));
                break;
            }
        }
        if std::env::var_os("SE_SINGE_GESTES").is_some() {
            println!("graine {seed}, {template}\n    {}", trail.join("\n    "));
        }
        if panics.lock().unwrap().is_empty() {
            let state = &mut editor.state;
            if state.mode() != PlayMode::Edit {
                state.stop();
            }
            let end = shot(state);
            let steps = state.history.undo_len();
            while state.history.undo_len() > 0 {
                let left = state.history.undo_len();
                state.undo();
                if state.history.undo_len() >= left {
                    problems.push(format!("graine {seed} : annulation bloquée à {left}"));
                    break;
                }
            }
            for _ in 0..steps {
                state.redo();
            }
            let mut found = Vec::new();
            gaps_beyond(&end, &shot(state), 1e-3, "", &mut found);
            if !found.is_empty() {
                problems.push(format!(
                    "graine {seed}, annuler puis rétablir : {}\n    {}",
                    found.join("\n"),
                    trail.join("\n    ")
                ));
            }
        }
        panics.lock().unwrap().clear();
        drop(editor);
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = std::panic::take_hook();
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}
