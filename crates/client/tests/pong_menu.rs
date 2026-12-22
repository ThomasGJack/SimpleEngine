//! Validation phase 7 : le Pong a un menu principal traduit FR/EN, se joue au clavier et à la
//! manette, et la musique et les effets se règlent séparément. Entrées simulées, audio muet.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::pong::{Pong, Screen};
use glam::Vec2;
use se_audio::{AudioEngine, Bus};
use se_i18n::Translator;
use se_input::PhysicalInput;
use se_input::gilrs::{Axis, Button};

const UI: Vec2 = Vec2::new(1280.0, 720.0);

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn pong(lang: &str) -> Pong {
    let mut p = Pong::new(&assets(), AudioEngine::new_silent().unwrap(), None).unwrap();
    p.set_language(lang).unwrap();
    p
}

fn frame(p: &mut Pong) {
    p.input.update();
    p.frame(1.0 / 60.0, UI, None, false);
}

fn tap(p: &mut Pong, input: PhysicalInput) {
    p.input.press(input.clone());
    frame(p);
    p.input.release(&input);
    frame(p);
}

fn key(p: &mut Pong, name: &str) {
    tap(p, PhysicalInput::Key(name.into()));
}

fn pad(p: &mut Pong, button: Button) {
    tap(p, PhysicalInput::PadButton(button));
}

#[test]
fn translations_are_complete() {
    let tr = Translator::load_dir(assets().join("pong/i18n"), "en").unwrap();
    // Toutes les langues livrées, 100 % traduites, arguments {…} et pluriels complets.
    assert_eq!(tr.languages().len(), se_i18n::SUPPORTED_LANGUAGES.len());
    for lang in se_i18n::SUPPORTED_LANGUAGES {
        assert!(
            tr.languages().contains(&lang.code.to_owned()),
            "{}",
            lang.code
        );
    }
    for cov in tr.coverage() {
        assert!(
            cov.is_complete() && cov.extra.is_empty(),
            "{} : {cov:?}",
            cov.language
        );
    }
}

#[test]
fn main_menu_is_translated() {
    let fr = pong("fr");
    let en = pong("en");
    assert_eq!(fr.screen(), Screen::Main);
    assert_eq!(
        fr.button_labels(),
        ["1 joueur", "2 joueurs", "Options", "Quitter"]
    );
    assert_eq!(
        en.button_labels(),
        ["1 player", "2 players", "Settings", "Quit"]
    );
}

#[test]
fn keyboard_plays_the_game() {
    let mut p = pong("fr");
    // Le focus démarre sur « 1 joueur ».
    assert_eq!(p.focused_label().as_deref(), Some("1 joueur"));
    key(&mut p, "ArrowDown");
    assert_eq!(p.focused_label().as_deref(), Some("2 joueurs"));
    key(&mut p, "ArrowUp");
    key(&mut p, "Enter");
    assert_eq!(p.screen(), Screen::Playing);
    assert!(p.game.vs_cpu);

    // Z (KeyW physique) monte la raquette gauche.
    p.input.press(PhysicalInput::Key("KeyW".into()));
    for _ in 0..20 {
        frame(&mut p);
    }
    p.input.release(&PhysicalInput::Key("KeyW".into()));
    assert!(p.game.left_y > 1.0, "raquette : {}", p.game.left_y);

    // La balle finit par marquer : effets joués sur le bus effets.
    for _ in 0..60 * 20 {
        frame(&mut p);
        if p.game.score != (0, 0) {
            break;
        }
    }
    assert_ne!(p.game.score, (0, 0));
    assert!(p.audio.played_count(Bus::Effects) >= 1);

    key(&mut p, "Escape");
    assert_eq!(p.screen(), Screen::Paused);
    key(&mut p, "Escape");
    assert_eq!(p.screen(), Screen::Playing);
}

#[test]
fn gamepad_navigates_pauses_and_plays() {
    let mut p = pong("en");
    pad(&mut p, Button::DPadDown);
    pad(&mut p, Button::South);
    assert_eq!(p.screen(), Screen::Playing);
    assert!(!p.game.vs_cpu, "2 players");

    // Stick gauche vers le bas : raquette gauche ; stick droit vers le haut : raquette droite.
    p.input.set_axis(Axis::LeftStickY, -1.0);
    p.input.set_axis(Axis::RightStickY, 1.0);
    for _ in 0..20 {
        frame(&mut p);
    }
    p.input.release_all();
    assert!(p.game.left_y < -1.0 && p.game.right_y > 1.0);

    pad(&mut p, Button::Start);
    assert_eq!(p.screen(), Screen::Paused);
    assert_eq!(p.button_labels(), ["Resume", "Settings", "Main menu"]);
    pad(&mut p, Button::East);
    assert_eq!(p.screen(), Screen::Playing);
}

#[test]
fn music_and_effects_are_set_separately() {
    let mut p = pong("fr");
    let ui_before = p.audio.played_count(Bus::Ui);
    // Options (3e bouton), à la manette.
    pad(&mut p, Button::DPadDown);
    pad(&mut p, Button::DPadDown);
    pad(&mut p, Button::South);
    assert!(matches!(p.screen(), Screen::Options { .. }));
    assert!(
        p.audio.played_count(Bus::Ui) > ui_before,
        "sons d'interface"
    );
    assert_eq!(
        p.focused_label().as_deref(),
        Some("Musique : < 70\u{a0}% >")
    );

    let effects = p.audio.volume(Bus::Effects);
    for _ in 0..3 {
        pad(&mut p, Button::DPadLeft);
    }
    assert!((p.audio.volume(Bus::Music) - 0.4).abs() < 1e-4);
    assert_eq!(p.audio.volume(Bus::Effects), effects, "effets inchangés");
    assert_eq!(
        p.focused_label().as_deref(),
        Some("Musique : < 40\u{a0}% >")
    );

    // Effets au clavier, musique inchangée.
    key(&mut p, "ArrowDown");
    key(&mut p, "ArrowLeft");
    assert!((p.audio.volume(Bus::Effects) - 0.9).abs() < 1e-4);
    assert!((p.audio.volume(Bus::Music) - 0.4).abs() < 1e-4);
    assert_eq!(
        p.audio.played_count(Bus::Music),
        1,
        "musique lancée une fois"
    );

    // Langue : passe en anglais, les libellés suivent.
    key(&mut p, "ArrowDown");
    key(&mut p, "ArrowDown");
    key(&mut p, "Enter");
    assert_eq!(p.tr.language(), "en");
    assert_eq!(p.focused_label().as_deref(), Some("Language: English"));
    key(&mut p, "Escape");
    assert_eq!(
        p.button_labels(),
        ["1 player", "2 players", "Settings", "Quit"]
    );
}

#[test]
fn mouse_clicks_buttons() {
    let mut p = pong("fr");
    p.input.update();
    p.frame(0.0, UI, None, false);
    // Clic au centre du dernier bouton (« Quitter »).
    let quit = p.ui.focusables()[3];
    let center = p.ui.rect(quit).unwrap().center();
    p.input.update();
    p.frame(1.0 / 60.0, UI, Some(center), true);
    assert!(p.wants_quit());
}
