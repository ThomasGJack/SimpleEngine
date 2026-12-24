//! Les écrans se dessinent sans fenêtre et leurs boutons renvoient les bonnes actions.
#![allow(clippy::unwrap_used)]

use installer::ui::demo;
use installer::ui::fx::Fx;
use installer::ui::model::{Action, Fetch, Model, Screen, SysToggle, UpdateStatus};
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

#[test]
fn the_home_page_opens_the_engine_whatever_the_network_says() {
    for name in ["accueil", "hors-ligne"] {
        assert_eq!(click(name, 200.0, 320.0), vec![Action::Launch], "{name}");
    }
    // Une nouvelle version : la prendre, ou ouvrir l'ancienne.
    assert_eq!(
        click("nouvelle-version", 150.0, 398.0),
        vec![Action::Update("0.2.0".into())]
    );
    assert_eq!(
        click("nouvelle-version", 300.0, 398.0),
        vec![Action::Launch]
    );
    assert!(matches!(
        click("accueil", 700.0, 130.0)[..],
        [Action::OpenProject(_)]
    ));
    assert_eq!(click("accueil", 700.0, 452.0), vec![Action::ShowProjects]);
    assert_eq!(click("accueil", 800.0, 536.0), vec![Action::ShowHub]);
    // L'éditeur démarre : plus rien à cliquer deux fois.
    assert!(click("ouverture", 200.0, 320.0).is_empty());
}

#[test]
fn an_installed_engine_starts_on_the_home_page() {
    let m = demo::model("accueil").unwrap();
    let mut state = m.state.clone().unwrap();
    let start = |s| Model::new(None, m.root.clone(), s);
    let first = start(Some(state.clone()));
    assert_eq!(first.screen, Screen::Home);
    assert_eq!(first.update_status(), UpdateStatus::Checking);
    assert_eq!(start(None).screen, Screen::Hub);
    // Toutes les versions retirées : rien à ouvrir, donc la liste des versions.
    state.versions.clear();
    assert_eq!(start(Some(state)).screen, Screen::Hub);

    let mut m = first;
    m.releases = Fetch::Ready(demo::releases());
    assert!(matches!(m.update_status(), UpdateStatus::Available(r) if r.version() == "0.2.0"));
    m.releases = Fetch::Ready(Vec::new());
    assert_eq!(m.update_status(), UpdateStatus::UpToDate);
    m.releases = Fetch::Failed("hors ligne".into());
    assert_eq!(m.update_status(), UpdateStatus::Unknown);
}

/// Dessine `seconds` d'un écran et rend la dernière image.
fn play(fx: &mut Fx, m: &mut Model, from: f32, seconds: f32, pointer: Pointer) -> Vec<u8> {
    let fonts = Fonts::load().unwrap();
    let slides = Slides::load().unwrap();
    for i in 1..=(seconds * 30.0) as usize {
        m.time = from + i as f32 / 30.0;
        screens::animate(fx, m, &fonts, &slides, 1.0, pointer).unwrap();
    }
    fx.shown().unwrap().data().to_vec()
}

#[test]
fn animations_end_in_place_and_can_be_cut() {
    let mut m = demo::model("accueil").unwrap();
    let mut fx = Fx::moving();
    let early = play(&mut fx, &mut m, 0.0, 0.2, Pointer::default());
    assert!(fx.busy());
    let late = play(&mut fx, &mut m, 0.2, 3.5, Pointer::default());
    assert!(early != late, "l'arrivée de la page est animée");
    assert!(!fx.busy(), "seules les braises continuent");

    // Un clic pendant l'arrivée compte déjà.
    let fonts = Fonts::load().unwrap();
    let slides = Slides::load().unwrap();
    let press = Pointer {
        pos: Some((200.0, 320.0)),
        clicked: true,
    };
    let mut fresh = Fx::moving();
    m.time = 0.0;
    let (actions, _) = screens::animate(&mut fresh, &m, &fonts, &slides, 1.0, press).unwrap();
    assert_eq!(actions, vec![Action::Launch]);

    // Animations coupées : l'image ne bouge plus et vaut celle d'une capture.
    if let Some(s) = &mut m.state {
        s.animations = false;
    }
    let a = play(&mut fx, &mut m, 4.0, 0.1, Pointer::default());
    let b = play(&mut fx, &mut m, 5.0, 1.0, Pointer::default());
    assert!(a == b, "animations coupées");
}
