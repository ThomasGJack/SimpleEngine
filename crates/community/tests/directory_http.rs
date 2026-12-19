//! Validation phase 62 (annuaire) : un serveur s'enregistre par battements sur un vrai
//! annuaire HTTP, le navigateur le voit, puis il disparaît à l'arrêt.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use se_community::{
    DirectoryClient, DirectoryOptions, DirectoryServer, Heartbeat, LauncherManifest, NewsFeed,
    ServerEntry, VersionStatus,
};

#[test]
fn heartbeat_register_list_unregister() {
    let dir = std::env::temp_dir().join(format!("se_dir_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let news = dir.join("news.json");
    let mut feed = NewsFeed::default();
    feed.post("Bienvenue", "Ouverture du serveur", vec![], 1)
        .unwrap();
    feed.save(&news).unwrap();
    let launcher = dir.join("launcher.json");
    std::fs::write(
        &launcher,
        r#"{"version":1,"game":"Demo","latest":"0.2.0","minimum":"0.1.0"}"#,
    )
    .unwrap();

    let server = DirectoryServer::start(
        "127.0.0.1:0".parse().unwrap(),
        DirectoryOptions {
            ttl: Duration::from_secs(2),
            news_file: Some(news),
            launcher_file: Some(launcher),
        },
    )
    .unwrap();
    let client = DirectoryClient::new(&server.url());
    assert!(client.servers().unwrap().servers.is_empty());

    let mut players = 0;
    let beat = Heartbeat::start(
        DirectoryClient::new(&server.url()),
        Duration::from_millis(100),
        Box::new(move || {
            players += 1;
            ServerEntry {
                name: "Serveur FR".into(),
                address: "127.0.0.1:7777".into(),
                players,
                max_players: 1000,
                version: "0.1.0".into(),
                tags: vec!["rp".into()],
            }
        }),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let list = client.servers().unwrap().servers;
        if list.first().is_some_and(|e| e.players >= 2) {
            assert_eq!(list[0].name, "Serveur FR");
            break;
        }
        assert!(Instant::now() < deadline, "battements non reçus : {list:?}");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(beat.last_error().is_none());
    drop(beat); // retire l'entrée
    assert!(client.servers().unwrap().servers.is_empty());

    // Entrée refusée : message lisible.
    let err = client
        .register(&ServerEntry {
            name: String::new(),
            address: "1.2.3.4:5".into(),
            players: 0,
            max_players: 0,
            version: String::new(),
            tags: vec![],
        })
        .unwrap_err()
        .to_string();
    assert!(err.contains("nom de serveur"), "{err}");

    assert_eq!(client.news().unwrap().items[0].title, "Bienvenue");
    let manifest: LauncherManifest = client.launcher_manifest().unwrap();
    assert_eq!(manifest.check("0.1.5"), VersionStatus::UpdateAvailable);
    std::fs::remove_dir_all(&dir).ok();
}
