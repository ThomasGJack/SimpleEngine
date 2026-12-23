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

/// Pendant une mise à jour, les deux cadres de l'écran étaient vides jusqu'à la fin du
/// téléchargement.
#[test]
fn the_download_screen_says_what_it_does() {
    use installer::install::Progress;
    use installer::ui::model::{RowState, Work};
    const MB: u64 = 1024 * 1024;
    let mut work = Work::download("0.2.1", "SimpleEngine-0.2.1-windows-x64.zip".into());
    assert_eq!(work.rows.len(), 1);
    assert_eq!(work.rows[0].state, RowState::Running);
    assert_eq!(work.log.len(), 2);
    work.downloaded(100 * MB, 200 * MB);
    assert_eq!(
        (work.rows[0].done, work.rows[0].total),
        (100 * MB, 200 * MB)
    );
    assert!(work.log[1].contains("100,0 / 200 Mo"), "{:?}", work.log);

    // Puis l'installation : chaque composant avance de 0 à 100 %, même en plusieurs fichiers.
    let bytes = |component: &str, done_bytes| Progress::Bytes {
        path: "x".into(),
        component: component.into(),
        done_bytes,
        file_done: 1,
        file_size: 1,
    };
    work.apply(
        &Progress::Start {
            total_bytes: 40,
            components: vec!["editor".into(), "client".into()],
            sizes: vec![30, 10],
        },
        &[],
    );
    assert_eq!(work.rows.len(), 2);
    work.apply(&bytes("editor", 15), &[]);
    assert_eq!((work.rows[0].done, work.rows[0].total), (15, 30));
    work.apply(&bytes("client", 40), &[]);
    assert_eq!((work.rows[1].done, work.rows[1].total), (10, 10));
}

#[test]
fn the_hub_offers_missing_shortcuts() {
    assert_eq!(click("hub", 750.0, 163.0), vec![Action::CreateShortcuts]);
}
