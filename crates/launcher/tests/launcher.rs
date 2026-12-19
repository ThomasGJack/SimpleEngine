//! Validation phase 62 (launcher) : actualités, navigateur de serveurs, version, Jouer.

#![allow(clippy::unwrap_used)]

use std::time::Duration;

use launcher::{DataSource, LauncherAction, LauncherState, LauncherView, play_command};
use se_community::{
    DirectoryClient, DirectoryOptions, DirectoryServer, NewsFeed, ServerEntry, VersionStatus,
};
use se_ui::{Font, UiInput};

fn font() -> Font {
    Font::from_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/fonts/Manrope.ttf"
    ))
    .unwrap()
}

#[test]
fn launcher_reads_directory_and_plays() {
    let dir = std::env::temp_dir().join(format!("se_launcher_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut feed = NewsFeed::default();
    feed.post("Mise à jour 0.2", "Nouvelle boutique", vec![], 1)
        .unwrap();
    feed.save(&dir.join("news.json")).unwrap();
    std::fs::write(
        dir.join("launcher.json"),
        r#"{"version":1,"latest":"0.2.0","minimum":"0.1.0","notes":"Boutique"}"#,
    )
    .unwrap();
    let directory = DirectoryServer::start(
        "127.0.0.1:0".parse().unwrap(),
        DirectoryOptions {
            ttl: Duration::from_secs(30),
            news_file: Some(dir.join("news.json")),
            launcher_file: Some(dir.join("launcher.json")),
        },
    )
    .unwrap();
    for (name, port, players) in [("Plein", 1, 10), ("Libre", 2, 3)] {
        DirectoryClient::new(&directory.url())
            .register(&ServerEntry {
                name: name.into(),
                address: format!("127.0.0.1:{port}"),
                players,
                max_players: 10,
                version: "0.1.0".into(),
                tags: vec![],
            })
            .unwrap();
    }

    let source = DataSource::Directory(directory.url());
    let mut state = LauncherState::new("0.1.0");
    state.refresh(&source);
    assert!(state.errors.is_empty(), "{:?}", state.errors);
    assert_eq!(state.news[0].title, "Mise à jour 0.2");
    assert_eq!(state.version_status, VersionStatus::UpdateAvailable);
    assert_eq!(state.servers[0].name, "Plein");

    let mut view = LauncherView::new(font());
    let size = LauncherView::ui_size((1280, 720));
    view.build(&state, size).unwrap();
    // Focus par défaut sur « Jouer » : serveur plein → refus lisible.
    let accept = UiInput {
        accept: true,
        ..UiInput::default()
    };
    assert_eq!(view.handle(&mut state, &accept), LauncherAction::None);
    assert!(view.status.contains("plein"), "{}", view.status);

    // Choisir « Libre » à la souris puis Jouer.
    view.build(&state, size).unwrap();
    let ids = view.ui.focusables();
    let libre = view.ui.rect(ids[1]).unwrap();
    let click = UiInput {
        pointer: Some(glam::Vec2::new(
            libre.x + libre.w / 2.0,
            libre.y + libre.h / 2.0,
        )),
        click: true,
        ..UiInput::default()
    };
    view.handle(&mut state, &click);
    assert_eq!(state.selected_server().unwrap().name, "Libre");
    view.build(&state, size).unwrap();
    let play = view.ui.focusables()[2];
    view.ui.set_focus(Some(play));
    assert_eq!(view.handle(&mut state, &accept), LauncherAction::Play);
    let cmd = play_command(
        std::path::Path::new("client"),
        state.selected_server().unwrap(),
        "Ana",
    );
    let args: Vec<_> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["--connect", "127.0.0.1:2", "--name", "Ana"]);

    // Version trop ancienne : Jouer refusé.
    let mut old = LauncherState::new("0.0.9");
    old.refresh(&source);
    assert!(
        old.can_play()
            .unwrap_err()
            .contains("Mets à jour via Steam")
    );

    // Annuaire injoignable : erreur lisible, pas de plantage.
    drop(directory);
    let mut offline = LauncherState::new("0.1.0");
    offline.refresh(&source);
    assert!(
        offline.errors.iter().any(|e| e.contains("injoignable")),
        "{:?}",
        offline.errors
    );
    std::fs::remove_dir_all(&dir).ok();
}
