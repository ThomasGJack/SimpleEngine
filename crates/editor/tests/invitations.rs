//! Validation phase 215 dans l'éditeur : un code de six caractères ouvre la scène à un ami, et
//! « ouvre ma partie à deux amis » par MCP rend le code et la liste des joueurs.
//!
//! Lancer seul : la recherche dans la maison utilise de vrais ports.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use editor::invites::Shared;
use editor::state::EditorState;
use se_command::world_snapshot;
use se_invite::{GuestService, GuestState, RoomKind, Settings, Table};
use serde_json::{Value, json};

fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    ALONE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_invite_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn editor(tag: &str) -> EditorState {
    let dir = folder(tag);
    EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap()
}

fn answer(s: &mut EditorState, name: &str, args: Value) -> Result<String, String> {
    let out = s.run_tool(name, args).map_err(|e| e.to_string())?;
    match out.first() {
        Some(se_mcp::ToolContent::Text(t)) => Ok(t.clone()),
        _ => Ok(String::new()),
    }
}

fn read(s: &mut EditorState, name: &str, args: Value) -> Value {
    let text = answer(s, name, args).unwrap_or_else(|e| panic!("{name} : {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name} : {e}\n{text}"))
}

fn snapshot(s: &mut EditorState) -> String {
    let world = world_snapshot(&mut s.engine.world, &s.engine.registry).unwrap();
    serde_json::to_string(&world).unwrap()
}

/// Édition à deux : l'hôte tourne dans son fil, comme sur un autre ordinateur.
#[test]
fn a_code_opens_the_scene_to_a_friend() {
    let _alone = alone();
    let (say, code) = std::sync::mpsc::channel();
    let (stop, stopped) = std::sync::mpsc::channel::<()>();
    let host = std::thread::spawn(move || {
        let mut s = editor("hote");
        s.create_entity("caisse", [1.0, 2.0]);
        let open = read(
            &mut s,
            "invite_open",
            json!({ "what": "editor", "friends": 1, "name": "Zoé" }),
        );
        say.send(open).unwrap();
        while stopped.try_recv().is_err() {
            s.update(Duration::from_millis(16));
            std::thread::sleep(Duration::from_millis(5));
        }
        let players = read(&mut s, "invite_status", json!({ "what": "editor" }));
        (snapshot(&mut s), players)
    });
    let open = code.recv().unwrap();
    println!("{open:#}");
    let code = open["code"].as_str().unwrap().to_owned();
    assert_eq!(code.len(), 6);
    assert_eq!(open["everywhere"], false, "aucun relais réglé");

    let mut ali = editor("ami");
    let wrong = answer(
        &mut ali,
        "invite_join",
        json!({ "what": "editor", "code": "abc" }),
    );
    let wrong = wrong.unwrap_err();
    assert!(wrong.contains("6 caractères"), "{wrong}");
    let start = Instant::now();
    let joined = read(
        &mut ali,
        "invite_join",
        json!({ "what": "editor", "code": code, "name": "Ali" }),
    );
    println!("entré en {:?} : {joined}", start.elapsed());
    assert_eq!(joined["joined"], true, "{joined}");
    assert!(snapshot(&mut ali).contains("caisse"));

    ali.create_entity("arbre", [3.0, 0.0]);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(1) {
        ali.update(Duration::from_millis(16));
        std::thread::sleep(Duration::from_millis(5));
    }
    stop.send(()).unwrap();
    let (scene, players) = host.join().unwrap();
    assert!(scene.contains("arbre"));
    assert_eq!(scene, snapshot(&mut ali));
    assert_eq!(players["players"][0]["name"], "Ali", "{players}");

    // L'hôte est parti : l'ami garde la scène et peut inviter à son tour.
    let start = Instant::now();
    while ali.collab.is_some() || ali.invite_status(Shared::Editor)["joined"] == true {
        ali.update(Duration::from_millis(16));
        std::thread::sleep(Duration::from_millis(5));
        assert!(start.elapsed() < Duration::from_secs(40), "départ non vu");
    }
    println!("départ vu en {:?}", start.elapsed());
    assert!(snapshot(&mut ali).contains("arbre"));
}

/// « Ouvre ma partie à deux amis. »
#[test]
fn a_running_game_opens_to_two_friends_by_mcp() {
    let _alone = alone();
    let mut s = editor("partie");
    let nothing = answer(&mut s, "invite_open", json!({})).unwrap_err();
    println!("{nothing}");
    let dir = folder("jeu");
    let created = se_starter::create_project("Arène d'essai", &dir, "arene-multijoueur").unwrap();
    // Rien ne part sur internet : le relais du projet est retiré.
    let text = std::fs::read_to_string(&created.file).unwrap();
    let kept = text.lines().filter(|l| !l.starts_with("relay = "));
    std::fs::write(&created.file, kept.collect::<Vec<_>>().join("\n")).unwrap();
    s.open_project(&created.file).unwrap();
    let open = match answer(
        &mut s,
        "invite_open",
        json!({ "friends": 2, "name": "Zoé" }),
    ) {
        Ok(text) => serde_json::from_str::<Value>(&text).unwrap(),
        // `cargo test -p editor` seul ne compile pas les programmes du jeu.
        Err(e) if e.contains("introuvable à côté de l'éditeur") => {
            println!("non essayé : {e}");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    println!("{open:#}");
    let code = open["code"].as_str().unwrap().to_owned();
    assert_eq!(open["players"], json!([]));
    let app = s.project.as_ref().unwrap().settings.executable_name();
    let friends: Vec<GuestService> = ["Ali", "Bo"]
        .into_iter()
        .map(|name| {
            let table = Table {
                kind: RoomKind::Game,
                app: app.clone(),
                name: name.to_owned(),
                hide_address: false,
                can_host: false,
            };
            let settings = Settings {
                table,
                relay: None,
                copy: None,
            };
            GuestService::join(settings, code.parse().unwrap()).unwrap()
        })
        .collect();
    let start = Instant::now();
    while !friends
        .iter()
        .all(|f| matches!(f.status().state, GuestState::Open(_)))
    {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "entrée trop lente"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let status = read(&mut s, "invite_status", json!({}));
    println!("deux amis en {:?} : {status:#}", start.elapsed());
    let players = status["players"].as_array().unwrap().clone();
    assert_eq!(players.len(), 2);

    let guest = players[0]["guest"].clone();
    let missing = json!({ "guest": 99, "accept": false });
    let missing = answer(&mut s, "invite_accept", missing).unwrap_err();
    assert!(
        missing.contains("99") && missing.contains("Ali"),
        "{missing}"
    );
    answer(
        &mut s,
        "invite_accept",
        json!({ "guest": guest, "accept": false }),
    )
    .unwrap();
    let start = Instant::now();
    while read(&mut s, "invite_status", json!({}))["players"]
        .as_array()
        .unwrap()
        .len()
        != 1
    {
        assert!(start.elapsed() < Duration::from_secs(5), "ami toujours là");
        std::thread::sleep(Duration::from_millis(5));
    }
    answer(&mut s, "invite_revoke", json!({ "renew": true })).unwrap();
    let start = Instant::now();
    loop {
        let now = read(&mut s, "invite_status", json!({}))["code"].clone();
        if now.is_string() && now != *code {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "code inchangé");
        std::thread::sleep(Duration::from_millis(5));
    }
    answer(&mut s, "invite_close", json!({})).unwrap();
    assert_eq!(s.invite_status(Shared::Game)["open"], false);
    s.stop_multiplayer();
}
