//! Serveur maître : enregistrement, expiration, filtres (registre pur puis vrai HTTP).

#![allow(clippy::unwrap_used)]

use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use se_lobby::{
    MasterClient, MasterServer, Registrar, ServerFilter, ServerInfo, ServerRegistry, UreqHttp,
};

fn info(name: &str, port: u16, players: u32, max: u32, tags: &[&str]) -> ServerInfo {
    ServerInfo {
        name: name.into(),
        port,
        address: None,
        game: "demo".into(),
        players,
        max_players: max,
        queue: 0,
        tags: tags.iter().map(|t| (*t).to_owned()).collect(),
        protocol_version: 5,
        password: false,
        region: "eu".into(),
        whitelist: false,
        mods: 0,
        mods_bytes: 0,
        mods_url: None,
    }
}

fn names(list: &se_lobby::ServerList) -> Vec<&str> {
    list.servers.iter().map(|s| s.info.name.as_str()).collect()
}

#[test]
fn registry_expiry_and_filters() {
    let ip: IpAddr = "203.0.113.7".parse().unwrap();
    let mut reg = ServerRegistry::new(Duration::from_secs(30));
    reg.heartbeat(ip, info("Ville RP", 5000, 120, 128, &["rp", "fr"]), 0)
        .unwrap();
    reg.heartbeat(
        ip,
        info("Survie Hardcore", 5001, 1000, 1000, &["survie"]),
        0,
    )
    .unwrap();
    let mut empty = info("Vide", 5002, 0, 64, &["rp"]);
    empty.password = true;
    empty.region = "na".into();
    reg.heartbeat(ip, empty, 10_000).unwrap();
    let mut old = info("Vieux client", 5003, 3, 10, &[]);
    old.protocol_version = 4;
    reg.heartbeat(ip, old, 10_000).unwrap();
    assert_eq!(reg.len(), 4);

    let all = reg.list(&ServerFilter::default(), 20_000);
    assert_eq!(
        names(&all),
        ["Survie Hardcore", "Ville RP", "Vieux client", "Vide"]
    );
    assert_eq!(all.servers[0].address, "203.0.113.7:5001");

    let f = ServerFilter::from_query("not_full=true&tags=RP&region=eu").unwrap();
    assert_eq!(names(&reg.list(&f, 20_000)), ["Ville RP"]);
    let f = ServerFilter::from_query("free_slots=8&name=ville").unwrap();
    assert_eq!(names(&reg.list(&f, 20_000)), ["Ville RP"]);
    let f = ServerFilter::from_query("password=true").unwrap();
    assert_eq!(names(&reg.list(&f, 20_000)), ["Vide"]);
    let f = ServerFilter::from_query("protocol_version=5&not_empty=true&min_players=100").unwrap();
    assert_eq!(
        names(&reg.list(&f, 20_000)),
        ["Survie Hardcore", "Ville RP"]
    );
    let f = ServerFilter::from_query("max_players=10&limit=1").unwrap();
    let list = reg.list(&f, 20_000);
    assert_eq!((list.matched, list.servers.len()), (2, 1));
    let err = ServerFilter::from_query("joueurs=3").unwrap_err();
    assert!(err.contains("paramètres : name"), "{err}");
    let roundtrip = ServerFilter::from_query(&f.to_query()).unwrap();
    assert_eq!(roundtrip, f);

    // Les deux premiers se taisent : expirés 30 s après leur dernier battement.
    let list = reg.list(&ServerFilter::default(), 30_001);
    assert_eq!(names(&list), ["Vieux client", "Vide"]);
    assert_eq!(list.servers[0].last_seen_ms, 20_001);
    // Un battement rafraîchit l'entrée.
    reg.heartbeat(ip, info("Vide", 5002, 2, 64, &["rp"]), 39_000)
        .unwrap();
    assert_eq!(names(&reg.list(&ServerFilter::default(), 41_000)), ["Vide"]);

    // Adresse explicite d'une autre IP refusée ; même IP acceptée.
    let mut spoof = info("Faux", 6000, 0, 10, &[]);
    spoof.address = Some("198.51.100.1:6000".into());
    let err = reg.heartbeat(ip, spoof.clone(), 41_000).unwrap_err();
    assert!(err.contains("même IP"), "{err}");
    spoof.address = Some("203.0.113.7:6001".into());
    assert_eq!(
        reg.heartbeat(ip, spoof, 41_000).unwrap().address,
        "203.0.113.7:6001"
    );
    let err = reg
        .heartbeat(ip, info("", 6002, 0, 1, &[]), 41_000)
        .unwrap_err();
    assert!(err.contains("nom vide"), "{err}");
}

/// Réessaie `check` toutes les 50 ms jusqu'à ce qu'il renvoie une valeur, au plus `limit`.
fn wait_for<T>(limit: Duration, mut check: impl FnMut() -> Option<T>) -> T {
    let start = std::time::Instant::now();
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(start.elapsed() < limit, "attente dépassée ({limit:?})");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn master_over_http_with_registrar_and_expiry() {
    let master =
        MasterServer::start("127.0.0.1:0".parse().unwrap(), Duration::from_secs(3)).unwrap();
    let http = Arc::new(UreqHttp::new(Duration::from_secs(5)));
    let client = MasterClient::new(master.url(), http.clone());

    let ack = client
        .heartbeat(&info("Ville RP", 5000, 10, 64, &["rp"]))
        .unwrap();
    assert_eq!(ack.address, "127.0.0.1:5000");
    client
        .heartbeat(&info("Survie", 5001, 64, 64, &["survie"]))
        .unwrap();
    let mut registrar = Registrar::start(
        client.clone(),
        info("Life", 5002, 3, 32, &["life", "rp"]),
        Duration::from_millis(200),
    )
    .unwrap();

    // Attente active plutôt qu'un délai fixe : sur un runner chargé, le premier battement du
    // registrar a mis plus de 300 ms (vu sur le PC fixe pendant une CI complète).
    let all = wait_for(Duration::from_secs(2), || {
        let all = client.list(&ServerFilter::default()).unwrap();
        (names(&all).len() == 3).then_some(all)
    });
    assert_eq!(names(&all), ["Survie", "Ville RP", "Life"]);
    let rp = client
        .list(&ServerFilter {
            tags: vec!["rp".into()],
            free_slots: Some(1),
            ..ServerFilter::default()
        })
        .unwrap();
    assert_eq!(names(&rp), ["Ville RP", "Life"]);
    let status = registrar.status();
    assert!(status.registered, "{status:?}");
    assert_eq!(status.address.as_deref(), Some("127.0.0.1:5002"));
    registrar.update(|i| i.players = 30);

    // Mauvais filtre : le serveur maître explique quels paramètres existent.
    let body = http_get(&format!("{}/v1/servers?joueurs=1", master.url()));
    assert!(body.contains("paramètre « joueurs » inconnu"), "{body}");

    // Les deux serveurs sans battement expirent après 3 s ; le registrar tient « Life ».
    let alive = wait_for(Duration::from_secs(8), || {
        let alive = client.list(&ServerFilter::default()).unwrap();
        (names(&alive) == ["Life"] && alive.servers[0].info.players == 30).then_some(alive)
    });
    assert_eq!(names(&alive), ["Life"]);
    assert_eq!(alive.servers[0].info.players, 30);
    assert!(registrar.status().heartbeats_ok >= 5);

    // Arrêt propre : retiré de la liste tout de suite.
    registrar.stop();
    assert_eq!(client.list(&ServerFilter::default()).unwrap().total, 0);
    println!(
        "serveur maître {} : enregistrement, filtres, expiration et retrait vérifiés",
        master.url()
    );
}

fn http_get(url: &str) -> String {
    use se_lobby::HttpClient;
    let r = UreqHttp::default().get(url, &[]).unwrap();
    assert_eq!(r.status, 400);
    r.body
}

#[test]
fn unreachable_master_is_explained() {
    let client = MasterClient::new(
        "http://127.0.0.1:9",
        Arc::new(UreqHttp::new(Duration::from_secs(2))),
    );
    let err = client
        .list(&ServerFilter::default())
        .unwrap_err()
        .to_string();
    assert!(
        err.starts_with("serveur maître http://127.0.0.1:9"),
        "{err}"
    );
    let https = MasterClient::new("https://exemple.test", Arc::new(UreqHttp::default()));
    let err = https
        .list(&ServerFilter::default())
        .unwrap_err()
        .to_string();
    if !cfg!(feature = "https") {
        assert!(err.contains("feature `https`"), "{err}");
    }
}
