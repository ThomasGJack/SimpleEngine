//! Validation de la phase 88 (Greffe 3) : **200 bots rejoignent un serveur à 10 mods
//! qu'ils n'ont pas, les téléchargent et jouent ; un client avec un mod modifié est refusé
//! avec un message qui le nomme.**
//!
//! Le serveur publie ses 10 mods signés sur son serveur d'assets HTTP ; chaque bot a son
//! propre cache vide, lit `mods.json`, télécharge les archives par hash (vérifiées :
//! SHA-256, empreinte des fichiers, signature), puis se connecte en UDP en annonçant ses
//! mods dans `hello`. Le script serveur d'un des mods tourne côté serveur.
//!
//! `cargo test --release -p server --test mods_multi -- --nocapture`

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use se_mods::{ModManifest, ServerModList};
use se_net::{ClientOptions, ClientState, HelloMod, MoveInput, NetClient, ServerConfig};
use server::GameServer;
use server::mods::install_server_mods;

const BOTS: usize = 200;
const MODS: usize = 10;

/// Résultat d'un bot : numéro, mods annoncés, octets téléchargés.
type BotResult = (usize, Vec<se_mods::ClientMod>, u64);

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_mods_multi_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Dix mods signés : chacun apporte une texture ; le premier a un script serveur.
fn make_mods(root: &Path) {
    let (secret, _public) = se_mods::generate_key().unwrap();
    for i in 0..MODS {
        let id = format!("thomas.mod{i:02}");
        let dir = root.join(&id);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        let mut m = ModManifest::new(&id, &format!("Mod {i}"), "demo");
        if i > 0 {
            m.dependencies
                .insert("thomas.mod00".to_owned(), "^0.1".to_owned());
        }
        if i == 0 {
            m.permissions.requests = vec!["entities".to_owned()];
            std::fs::create_dir_all(dir.join("server")).unwrap();
            std::fs::write(
                dir.join("server/main.luau"),
                "function on_start()\n    entity.create({ Name = \"mod_serveur\" })\nend\n",
            )
            .unwrap();
        }
        std::fs::write(dir.join("mod.toml"), m.to_toml()).unwrap();
        // Contenu distinct par mod (quelques Ko), pour que les archives diffèrent.
        let bytes: Vec<u8> = (0..4096u32)
            .map(|k| ((k * 31 + i as u32 * 7) % 251) as u8)
            .collect();
        std::fs::write(dir.join(format!("assets/texture{i:02}.bin")), bytes).unwrap();
        se_mods::sign_mod(&dir, &secret).unwrap();
    }
}

fn pump(game: &mut GameServer, clients: &mut [NetClient], dt: Duration) {
    game.poll();
    for c in clients.iter_mut() {
        c.update(
            dt,
            MoveInput {
                x: 1,
                ..MoveInput::default()
            },
        );
    }
    std::thread::sleep(dt);
}

fn hello(mods: &[se_mods::ClientMod]) -> Vec<HelloMod> {
    mods.iter()
        .map(|(id, version, hash)| HelloMod {
            id: id.clone(),
            version: version.clone(),
            hash: hash.clone(),
            native: false,
        })
        .collect()
}

#[test]
fn two_hundred_bots_download_ten_mods_and_a_modified_one_is_refused() {
    let root = temp("serveur");
    let mods_dir = root.join("mods");
    make_mods(&mods_dir);
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        slots: BOTS + 8,
        ..ServerConfig::default()
    };
    let mut game = GameServer::new(&config).unwrap();
    let lines = install_server_mods(
        &mut game,
        &mods_dir,
        &root.join("travail"),
        "127.0.0.1:0".parse().unwrap(),
        vec!["entities".to_owned()],
        Vec::new(),
    )
    .unwrap();
    for l in &lines {
        println!("{l}");
    }
    let host = game.mods.as_ref().unwrap();
    assert_eq!(host.mods.list.mods.len(), MODS);
    assert_eq!(
        host.mods.list.mods[0].id, "thomas.mod00",
        "ordre des dépendances"
    );
    let url = host.url.clone();
    let addr = game.net.local_addr().unwrap();
    // Le navigateur de serveurs voit un serveur moddé.
    let info = server::lobby::server_info(&game);
    assert_eq!(info.mods, MODS as u32);
    assert_eq!(info.label(), "moddé");
    assert!(info.mods_bytes > 0);

    // 200 bots au cache vide lisent la liste et téléchargent les mods (16 à la fois).
    let began = Instant::now();
    let caches = temp("bots");
    let next = Arc::new(Mutex::new(0usize));
    let results: Arc<Mutex<Vec<BotResult>>> = Arc::default();
    let workers: Vec<_> = (0..16)
        .map(|_| {
            let (next, results, url, caches) = (
                Arc::clone(&next),
                Arc::clone(&results),
                url.clone(),
                caches.clone(),
            );
            std::thread::spawn(move || {
                loop {
                    let i = {
                        let mut n = next.lock().unwrap();
                        let i = *n;
                        *n += 1;
                        i
                    };
                    if i >= BOTS {
                        break;
                    }
                    let list: ServerModList = se_mods::fetch_mod_list(&url).unwrap();
                    let got = se_mods::download_mods(
                        &url,
                        &list,
                        &caches.join(format!("bot{i:03}")),
                        true,
                    )
                    .unwrap_or_else(|e| panic!("bot {i} : {e}"));
                    results
                        .lock()
                        .unwrap()
                        .push((i, got.hello_mods(), got.downloaded_bytes));
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
    let mut results = Arc::try_unwrap(results).unwrap().into_inner().unwrap();
    results.sort_by_key(|r| r.0);
    assert_eq!(results.len(), BOTS);
    let total: u64 = results.iter().map(|r| r.2).sum();
    assert!(results.iter().all(|r| r.1.len() == MODS && r.2 > 0));
    println!(
        "{BOTS} bots ont téléchargé {MODS} mods chacun ({} Ko au total) en {:.1} s",
        total / 1024,
        began.elapsed().as_secs_f64()
    );

    // Un bot qui rejoue le téléchargement réutilise son cache.
    let list = se_mods::fetch_mod_list(&url).unwrap();
    let again = se_mods::download_mods(&url, &list, &caches.join("bot000"), true).unwrap();
    assert_eq!(again.reused, MODS);
    assert_eq!(again.downloaded_bytes, 0);

    // Les 200 bots se connectent en annonçant leurs mods, puis jouent.
    let dt = Duration::from_millis(5);
    // Par vagues de 10, pour que le test tienne aussi en debug sur une petite machine.
    let mut clients: Vec<NetClient> = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(240);
    for wave in results.chunks(10) {
        for (i, mods, _) in wave {
            let mut options = ClientOptions::new(addr, format!("bot_{i:03}"));
            options.reconnect_for = Duration::ZERO;
            options.mods = hello(mods);
            clients.push(NetClient::connect(options).unwrap());
        }
        while clients.iter().any(|c| c.state() != &ClientState::Connected) {
            pump(&mut game, &mut clients, dt);
            let entered = clients
                .iter()
                .filter(|c| c.state() == &ClientState::Connected)
                .count();
            let stuck: Vec<String> = clients
                .iter()
                .filter(|c| {
                    matches!(
                        c.state(),
                        ClientState::Rejected(_) | ClientState::Disconnected(_)
                    )
                })
                .map(|c| format!("{:?}", c.state()))
                .take(3)
                .collect();
            assert!(stuck.is_empty(), "{entered}/{BOTS} bots entrés ; {stuck:?}");
            assert!(
                Instant::now() < deadline,
                "{entered}/{BOTS} bots entrés à l'échéance"
            );
        }
    }
    for _ in 0..40 {
        pump(&mut game, &mut clients, dt);
    }
    assert_eq!(game.net.player_count(), BOTS);
    println!("{BOTS} bots en jeu sur le serveur moddé");

    // Le script serveur du premier mod a tourné.
    let mut q = game.engine.world.query::<&se_ecs::Name>();
    assert!(q.iter(&game.engine.world).any(|n| n.0 == "mod_serveur"));

    // Un client qui a modifié un mod (texture retouchée) est refusé, le message le nomme.
    let tampered = root.join("triche");
    let source = mods_dir.join("thomas.mod03");
    copy_dir(&source, &tampered);
    std::fs::write(tampered.join("assets/texture03.bin"), b"retouche").unwrap();
    let mut mods = results[0].1.clone();
    let slot = mods.iter_mut().find(|m| m.0 == "thomas.mod03").unwrap();
    slot.2 = se_mods::files_hash(&tampered).unwrap();
    let mut options = ClientOptions::new(addr, "tricheur");
    options.reconnect_for = Duration::ZERO;
    options.mods = hello(&mods);
    let mut cheat = vec![NetClient::connect(options).unwrap()];
    let deadline = Instant::now() + Duration::from_secs(10);
    let message = loop {
        pump(&mut game, &mut cheat, dt);
        if let ClientState::Rejected(m) = cheat[0].state() {
            break m.clone();
        }
        assert!(
            Instant::now() < deadline,
            "le client modifié n'est pas refusé"
        );
    };
    println!("client modifié : {message}");
    assert!(message.contains("thomas.mod03"), "{message}");
    assert!(message.contains("modifié"), "{message}");

    // Kill switch : le mod 5 est coupé, un nouveau client qui l'a est refusé.
    let host = game.mods.as_ref().unwrap();
    host.kill(None, "thomas.mod05", "faille signalée");
    let mut options = ClientOptions::new(addr, "retardataire");
    options.reconnect_for = Duration::ZERO;
    options.mods = hello(&results[1].1);
    let mut late = vec![NetClient::connect(options).unwrap()];
    let deadline = Instant::now() + Duration::from_secs(10);
    let message = loop {
        pump(&mut game, &mut late, dt);
        if let ClientState::Rejected(m) = late[0].state() {
            break m.clone();
        }
        assert!(Instant::now() < deadline, "le mod coupé n'est pas refusé");
    };
    assert!(message.contains("thomas.mod05"), "{message}");

    // Mise à jour d'un mod : annonce de niveau 3 aux joueurs.
    let changes = [("thomas.mod02".to_owned(), "0.2.0".to_owned())]
        .into_iter()
        .collect();
    assert_eq!(
        server::mods::announce_mods_update(&mut game, 30.0, &changes),
        BOTS
    );
    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_dir_all(&caches);
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}
