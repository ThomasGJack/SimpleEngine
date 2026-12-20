//! Les écrans se dessinent sans fenêtre et leurs boutons renvoient les bonnes actions.
#![allow(clippy::unwrap_used)]

use installer::ui::demo;
use installer::ui::model::{Action, SysToggle};
use installer::ui::paint::{Fonts, Painter};
use installer::ui::screens::{self, Frame, Pointer, Slides};
use installer::ui::{HEIGHT, WIDTH};

fn click(name: &str, x: f32, y: f32) -> Vec<Action> {
    let fonts = Fonts::load().unwrap();
    let slides = Slides::load().unwrap();
    let m = demo::model(name).unwrap();
    let mut p = Painter::new(WIDTH, HEIGHT, 1.0, &fonts).unwrap();
    let mut f = Frame::new(
        &mut p,
        Pointer {
            pos: Some((x, y)),
            clicked: true,
        },
    );
    screens::draw(&mut f, &m, &slides);
    f.actions
}

#[test]
fn every_screen_renders() {
    let fonts = Fonts::load().unwrap();
    let slides = Slides::load().unwrap();
    for name in demo::SCREENS {
        let m = demo::model(name).unwrap();
        let (w, h, rgba) =
            screens::render_rgba(&m, &fonts, &slides, 2.0, Pointer::default()).unwrap();
        assert_eq!((w, h), (1760, 1120), "{name}");
        // Il y a du texte et de l'orange (accent) à l'écran.
        let orange = rgba
            .chunks(4)
            .filter(|p| p[0] > 200 && (120..160).contains(&p[1]) && p[2] < 90)
            .count();
        if name != "confirm" {
            assert!(
                orange > 500,
                "{name} : pas d'accent orange ({orange} pixels)"
            );
        }
        let light = rgba
            .chunks(4)
            .filter(|p| p[0] > 200 && p[1] > 200 && p[2] > 200)
            .count();
        assert!(light > 1000, "{name} : pas de texte clair ({light} pixels)");
    }
    assert!(demo::model("inconnu").is_none());
}

#[test]
fn buttons_send_actions() {
    // Braise : gros bouton Installer au centre.
    assert_eq!(click("braise", 440.0, 350.0), vec![Action::Install]);
    // Braise : fermer.
    assert_eq!(click("braise", WIDTH - 26.0, 20.0), vec![Action::Close]);
    // Options : la boîte modale bloque le bouton Installer derrière elle.
    assert!(!click("options", 440.0, 350.0).contains(&Action::Install));
    assert_eq!(click("options", 650.0, 442.0), vec![Action::ToggleOptions]);
    let sys = click("options", 175.0, 443.0);
    assert_eq!(sys, vec![Action::ToggleSys(SysToggle::Desktop)]);
    // Atelier : Annuler.
    assert_eq!(
        click("atelier", WIDTH - 80.0, HEIGHT - 32.0),
        vec![Action::CancelWork]
    );
    // Hub : Lancer, puis confirmation de désinstallation.
    assert_eq!(click("hub", WIDTH - 90.0, 217.0), vec![Action::Launch]);
    assert_eq!(click("hub", 680.0, 217.0), vec![Action::Repair]);
    assert_eq!(click("hub", 570.0, 217.0), vec![Action::AskUninstall]);
    assert_eq!(
        click("confirm", 590.0, 336.0),
        vec![Action::ConfirmUninstall]
    );
    assert_eq!(click("confirm", 480.0, 336.0), vec![Action::CancelConfirm]);
}

#[test]
fn title_bar_drag_zone() {
    let hits = [installer::ui::paint::R::new(800.0, 6.0, 36.0, 28.0)];
    assert!(screens::is_drag_zone(&hits, (300.0, 20.0)));
    assert!(!screens::is_drag_zone(&hits, (810.0, 20.0)));
    assert!(!screens::is_drag_zone(&hits, (300.0, 60.0)));
}
