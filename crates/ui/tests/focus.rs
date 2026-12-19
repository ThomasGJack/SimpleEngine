//! Mise en page taffy, navigation au clavier/manette et souris.

#![allow(clippy::unwrap_used)]

use glam::Vec2;
use se_ui::{ButtonStyle, DrawCmd, Font, PanelStyle, TextStyle, Ui, UiInput};

fn font() -> Font {
    Font::from_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/Manrope.ttf"
    ))
    .unwrap()
}

fn press(ui: &mut Ui, f: impl FnOnce(&mut UiInput)) -> se_ui::UiResponse {
    let mut input = UiInput::default();
    f(&mut input);
    ui.handle_input(&input)
}

#[test]
fn column_is_centered_and_navigable() {
    let mut ui = Ui::new(font());
    let root = ui.root();
    let title = ui.text(root, "Pong", TextStyle::new(64.0));
    let a = ui.button(root, "Jouer", ButtonStyle::default());
    let b = ui.button(root, "Options", ButtonStyle::default());
    let c = ui.button(root, "Quitter", ButtonStyle::default());
    ui.layout(1280.0, 720.0).unwrap();

    let ra = ui.rect(a).unwrap();
    assert!((ra.center().x - 640.0).abs() < 1.0, "centré : {ra:?}");
    assert!(ra.w >= 360.0);
    assert!(ui.rect(title).unwrap().y < ra.y);
    assert!(ui.rect(b).unwrap().y > ra.y);

    // Premier appui : focus sur le premier bouton.
    assert!(press(&mut ui, |i| i.down = true).focus_changed);
    assert_eq!(ui.focus(), Some(a));
    press(&mut ui, |i| i.down = true);
    press(&mut ui, |i| i.down = true);
    assert_eq!(ui.focus(), Some(c));
    press(&mut ui, |i| i.down = true);
    assert_eq!(ui.focus(), Some(a), "retour en haut");
    press(&mut ui, |i| i.up = true);
    assert_eq!(ui.focus(), Some(c), "retour en bas");

    // Gauche/droite sans voisin : réglage de valeur.
    assert_eq!(press(&mut ui, |i| i.right = true).adjust, 1);
    assert_eq!(press(&mut ui, |i| i.left = true).adjust, -1);
    assert_eq!(press(&mut ui, |i| i.accept = true).activated, Some(c));
}

#[test]
fn row_navigation_and_mouse() {
    let mut ui = Ui::new(font());
    let row = ui.panel(ui.root(), PanelStyle::row(20.0));
    let style = ButtonStyle {
        min_width: 100.0,
        ..ButtonStyle::default()
    };
    let left = ui.button(row, "A", style);
    let right = ui.button(row, "B", style);
    ui.layout(1280.0, 720.0).unwrap();
    ui.set_focus(Some(left));
    press(&mut ui, |i| i.right = true);
    assert_eq!(ui.focus(), Some(right));

    let center = ui.rect(left).unwrap().center();
    let r = press(&mut ui, |i| {
        i.pointer = Some(center);
        i.click = true;
    });
    assert_eq!(r.activated, Some(left));
    assert_eq!(ui.focus(), Some(left));
    // Écran 2× plus grand que la résolution virtuelle.
    let p = ui.screen_to_ui(Vec2::new(2560.0, 1440.0), Vec2::new(2560.0, 1440.0));
    assert_eq!(p, Vec2::new(1280.0, 720.0));
}

#[test]
fn set_text_relayouts_and_draws_focus() {
    let mut ui = Ui::new(font());
    let b = ui.button(
        ui.root(),
        "Play",
        ButtonStyle {
            min_width: 0.0,
            ..ButtonStyle::default()
        },
    );
    ui.layout(1280.0, 720.0).unwrap();
    let w1 = ui.rect(b).unwrap().w;
    ui.set_text(b, "Paramètres audio avancés").unwrap();
    ui.layout(1280.0, 720.0).unwrap();
    assert!(ui.rect(b).unwrap().w > w1 * 2.0);

    ui.set_focus(Some(b));
    let focus_bg = ButtonStyle::default().focus_background;
    assert!(
        ui.draw_list()
            .iter()
            .any(|c| matches!(c, DrawCmd::Rect { color, .. } if *color == focus_bg))
    );
}

#[test]
fn rasterized_text_has_ink_and_accents() {
    let f = font();
    let img = f.rasterize("Échap à côté", 32.0).unwrap();
    let (w, _) = f.measure("Échap à côté", 32.0);
    assert!(img.width() as f32 >= w);
    let ink = img.rgba().chunks(4).filter(|p| p[3] > 128).count();
    assert!(ink > 200, "pixels encrés : {ink}");
    assert!(
        Font::from_file("absent.ttf")
            .unwrap_err()
            .to_string()
            .contains("absent.ttf")
    );
}
