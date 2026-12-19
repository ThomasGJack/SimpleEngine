//! Validation phase 64 : 10 langues affichables (latin, cyrillique, japonais, chinois),
//! écran Accessibilité utilisable au clavier et à la manette, réglages appliqués et
//! enregistrés, légendes des sons en jeu.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use client::pong::{Pong, PongSettings, Screen};
use glam::Vec2;
use se_audio::AudioEngine;
use se_i18n::{SUPPORTED_LANGUAGES, Translator, engine_locales};
use se_input::PhysicalInput;
use se_input::gilrs::Button;
use se_render::{ColorFilter, IDENTITY_COLOR_MATRIX};
use se_ui::{AccessibilitySettings, Font};

const UI: Vec2 = Vec2::new(1280.0, 720.0);

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}

fn pong(lang: &str) -> Pong {
    let mut p = Pong::new(&assets(), AudioEngine::new_silent().unwrap(), None).unwrap();
    p.set_language(lang).unwrap();
    p
}

fn tap(p: &mut Pong, input: PhysicalInput) {
    p.input.press(input.clone());
    p.input.update();
    p.frame(1.0 / 60.0, UI, None, false);
    p.input.release(&input);
    p.input.update();
    p.frame(1.0 / 60.0, UI, None, false);
}

fn key(p: &mut Pong, name: &str) {
    tap(p, PhysicalInput::Key(name.into()));
}

#[test]
fn every_text_of_the_ten_languages_has_glyphs() {
    let font = Font::default_with_fallbacks(assets()).unwrap();
    assert_eq!(font.font_count(), 2, "Manrope + Noto Sans CJK");
    let manrope = Font::from_file(assets().join("fonts/Manrope.ttf")).unwrap();
    assert!(
        !manrope.missing_glyphs("日本語").is_empty(),
        "le secours est utile"
    );
    let game = Translator::load_dir(assets().join("pong/i18n"), "en").unwrap();
    let mut files: Vec<_> = game
        .languages()
        .iter()
        .filter_map(|l| game.locale(l).cloned())
        .collect();
    files.extend(engine_locales().unwrap());
    let mut checked = 0;
    for file in &files {
        for (key, text) in &file.strings {
            let missing = font.missing_glyphs(text);
            assert!(
                missing.is_empty(),
                "{} « {key} » : caractères sans glyphe {missing:?}",
                file.language
            );
            checked += 1;
        }
        let missing = font.missing_glyphs(&file.name);
        assert!(missing.is_empty(), "{} : {missing:?}", file.name);
    }
    assert!(checked > 600, "{checked}");
    for lang in SUPPORTED_LANGUAGES {
        assert!(font.missing_glyphs(lang.native_name).is_empty());
    }
    // Le texte CJK a bien une largeur (pas de carrés vides de largeur nulle).
    let (w, _) = font.measure("日本語", 30.0);
    assert!(w > 60.0, "{w}");
}

#[test]
fn main_menu_in_japanese_and_chinese() {
    assert_eq!(
        pong("ja").button_labels(),
        ["1 人プレイ", "2 人プレイ", "設定", "終了"]
    );
    assert_eq!(
        pong("zh-CN").button_labels(),
        ["单人", "双人", "设置", "退出"]
    );
    assert_eq!(pong("ru").button_labels()[0], "1 игрок");
}

#[test]
fn accessibility_screen_by_keyboard_and_gamepad() {
    let mut p = pong("fr");
    // Menu → Options (3e bouton) → Accessibilité (5e ligne).
    key(&mut p, "ArrowDown");
    key(&mut p, "ArrowDown");
    key(&mut p, "Enter");
    assert!(matches!(p.screen(), Screen::Options { .. }));
    assert!(p.button_labels().contains(&"Accessibilité".to_owned()));
    for _ in 0..4 {
        key(&mut p, "ArrowDown");
    }
    assert_eq!(p.focused_label().as_deref(), Some("Accessibilité"));
    key(&mut p, "Enter");
    assert_eq!(p.screen(), Screen::Accessibility { from_pause: false });
    assert_eq!(p.button_labels().len(), 8);
    assert_eq!(
        p.focused_label().as_deref(),
        Some("Taille du texte : < 100\u{a0}% >")
    );

    // Texte agrandi à la manette (droite × 2).
    tap(&mut p, PhysicalInput::PadButton(Button::DPadRight));
    tap(&mut p, PhysicalInput::PadButton(Button::DPadRight));
    assert!((p.settings.accessibility.text_scale - 1.5).abs() < 1e-6);
    assert!((p.ui.text_scale() - 1.5).abs() < 1e-6, "UI agrandie");
    assert_eq!(
        p.focused_label().as_deref(),
        Some("Taille du texte : < 150\u{a0}% >")
    );

    // Contraste élevé (valider), filtre deutéranopie (droite × 2).
    key(&mut p, "ArrowDown");
    key(&mut p, "Enter");
    assert!(p.settings.accessibility.high_contrast && p.ui.high_contrast());
    key(&mut p, "ArrowDown");
    key(&mut p, "ArrowRight");
    key(&mut p, "ArrowRight");
    assert_eq!(
        p.settings.accessibility.color_filter,
        ColorFilter::Deuteranopia
    );
    assert_eq!(
        p.focused_label().as_deref(),
        Some("Filtre de couleur : < Deutéranopie (vert) >")
    );
    assert_ne!(p.color_matrix(), IDENTITY_COLOR_MATRIX);
    // Légendes des sons (6e ligne).
    key(&mut p, "ArrowDown");
    key(&mut p, "ArrowDown");
    key(&mut p, "ArrowDown");
    key(&mut p, "Enter");
    assert!(p.settings.accessibility.sound_captions);

    // Retour : Échap → Options, bouton B → menu principal.
    key(&mut p, "Escape");
    assert!(matches!(p.screen(), Screen::Options { .. }));
    tap(&mut p, PhysicalInput::PadButton(Button::East));
    assert_eq!(p.screen(), Screen::Main);
}

#[test]
fn sound_captions_appear_in_game() {
    let mut p = pong("en");
    p.set_accessibility(AccessibilitySettings {
        sound_captions: true,
        ..AccessibilitySettings::default()
    })
    .unwrap();
    key(&mut p, "Enter");
    assert_eq!(p.screen(), Screen::Playing);
    // La balle finit par toucher un mur ou marquer : une légende s'affiche.
    for _ in 0..240 {
        p.input.update();
        p.frame(1.0 / 60.0, UI, None, false);
        if !p.subtitles.visible(&p.settings.accessibility).is_empty() {
            break;
        }
    }
    let lines = p.subtitles.visible(&p.settings.accessibility);
    assert!(!lines.is_empty(), "aucune légende en 4 s de jeu");
    let texts: Vec<String> =
        p.ui.draw_list()
            .into_iter()
            .filter_map(|c| match c {
                se_ui::DrawCmd::Text { text, .. } => Some(text),
                _ => None,
            })
            .collect();
    assert!(
        texts.iter().any(|t| t.starts_with('[') && t.ends_with(']')),
        "{texts:?}"
    );
    // Hors bornes : refusé avec un message clair.
    let err = p
        .set_accessibility(AccessibilitySettings {
            text_scale: 4.0,
            ..AccessibilitySettings::default()
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("text_scale"), "{err}");
}

#[test]
fn settings_are_saved_with_accessibility() {
    let dir = std::env::temp_dir().join(format!("se_a11y_{}", std::process::id()));
    let path = dir.join("settings.toml");
    let mut p = Pong::new(
        &assets(),
        AudioEngine::new_silent().unwrap(),
        Some(path.clone()),
    )
    .unwrap();
    p.set_language("de").unwrap();
    // Options → Accessibilité → mouvement réduit (7e ligne), validé.
    key(&mut p, "ArrowDown");
    key(&mut p, "ArrowDown");
    key(&mut p, "Enter");
    for _ in 0..4 {
        key(&mut p, "ArrowDown");
    }
    key(&mut p, "Enter");
    for _ in 0..6 {
        key(&mut p, "ArrowDown");
    }
    assert_eq!(
        p.focused_label().as_deref(),
        Some("Reduzierte Bewegung: Aus")
    );
    key(&mut p, "Enter");
    let saved = PongSettings::load_or_default(&path);
    assert!(saved.accessibility.reduced_motion);
    assert_eq!(saved.language, "de");
    // Ancien fichier sans section accessibilité : valeurs par défaut.
    std::fs::write(
        &path,
        "version = 1\nlanguage = \"fr\"\n[audio]\nversion = 1\nmusic = 0.5\neffects = 1.0\nui = 1.0\n",
    )
    .unwrap();
    let old = PongSettings::load_or_default(&path);
    assert_eq!(old.language, "fr");
    assert_eq!(old.accessibility, AccessibilitySettings::default());
    std::fs::remove_dir_all(dir).unwrap();
}
