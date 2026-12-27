//! Validation de la phase 164, à travers un vrai serveur local : plantages réunis, niveau
//! abandonné, partie reprise sur un autre PC, refus vérifié sur le réseau.

#![cfg(feature = "server")]
#![allow(clippy::unwrap_used)]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use se_creator::server::CreatorServer;
use se_creator::{
    CreatorApi, CreatorConfig, CreatorError, CreatorLink, Keep, SaveFile, SaveMeta, SaveStore,
    SlotSync, now_unix,
};
use se_debug::crash::{CRASH_VERSION, CrashReport, write_report_to};
use serde_json::json;

const LONG: Duration = Duration::from_secs(10);

struct Bench {
    dir: PathBuf,
    server: CreatorServer,
    token: String,
}

impl Bench {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se_createur_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let server =
            CreatorServer::start(&dir.join("serveur"), "127.0.0.1:0".parse().unwrap()).unwrap();
        let token = server.register("coffres").unwrap();
        Self { dir, server, token }
    }

    fn config(&self) -> CreatorConfig {
        CreatorConfig {
            url: self.server.url(),
            game: "coffres".into(),
            cloud_saves: true,
        }
    }

    /// Le jeu, lancé sur le PC `pc`.
    fn game(&self, pc: &str) -> CreatorLink {
        open(&self.config(), &self.dir.join(pc))
    }

    fn creator(&self) -> CreatorApi {
        CreatorApi::new(&self.server.url(), "coffres", Some(&self.token)).unwrap()
    }

    fn player(&self) -> CreatorApi {
        CreatorApi::new(&self.server.url(), "coffres", None).unwrap()
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open(config: &CreatorConfig, pc: &Path) -> CreatorLink {
    CreatorLink::open(config.clone(), pc, &pc.join("crashes"), "1.2")
        .unwrap()
        .unwrap()
}

fn report(n: u32) -> CrashReport {
    CrashReport {
        version: CRASH_VERSION,
        app: "client".into(),
        app_version: "1.2".into(),
        time_unix: now_unix() + 1,
        os: "linux".into(),
        arch: "x86_64".into(),
        thread: "main".into(),
        message: format!("coffre {n} introuvable dans /home/marie/jeu"),
        location: Some("crates/jeu/src/coffre.rs:42:18".into()),
        backtrace: "   0: mon_jeu::ouvrir\n             at /home/marie/jeu/crates/jeu/src/coffre.rs:42:18\n".into(),
        recent_logs: vec!["Marie : mon mot de passe est tournesol".into()],
        scene: Some("/home/marie/jeu/scenes/cave.sescene".into()),
        game: Some("coffres".into()),
        gpu: None,
        steps: Vec::new(),
    }
}

#[test]
fn a_hundred_crashes_from_ten_players_make_one_card() {
    let bench = Bench::new("plantages");
    for pc in 0..10 {
        let pc = format!("pc{pc}");
        let mut game = bench.game(&pc);
        game.answer(true, false).unwrap();
        drop(game);
        let crashes = bench.dir.join(&pc).join("crashes");
        for n in 0..10 {
            write_report_to(&crashes, &report(n)).unwrap();
        }
        // Rapport d'un autre jeu lancé sur le même PC : il ne part pas.
        let mut other = report(0);
        other.game = Some("autre".into());
        write_report_to(&crashes, &other).unwrap();
        // Au lancement suivant, les rapports partent ; au troisième, rien n'est renvoyé.
        for sent in [10, 0] {
            let mut game = bench.game(&pc);
            assert!(game.wait(LONG));
            assert_eq!((game.sent().done, game.sent().last_error), (sent, None));
        }
    }
    let list = bench.creator().crashes().unwrap();
    let cards = list["crashes"].as_array().unwrap();
    assert_eq!(cards.len(), 1, "{list}");
    assert_eq!(cards[0]["count"], 100);
    assert_eq!(cards[0]["players"], 10);
    assert_eq!(cards[0]["line"], "crates/jeu/src/coffre.rs:42");
    // Rien de personnel n'est arrivé. (Un mot de passe sans chiffres : « 1234 » pouvait sortir par
    // hasard dans un identifiant.)
    let full = bench
        .creator()
        .crash(cards[0]["id"].as_str().unwrap())
        .unwrap();
    assert_eq!(full["scenes"]["cave.sescene"], 100);
    let files = std::fs::read_to_string(bench.dir.join("serveur/coffres/plantages.json")).unwrap();
    for private in ["marie", "Marie", "tournesol"] {
        assert!(!files.contains(private), "« {private} » envoyé");
    }
}

#[test]
fn a_player_who_refuses_opens_no_connection_and_writes_nothing() {
    // Faux serveur qui compte les connexions.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        while listener.accept().is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let dir = std::env::temp_dir().join(format!("se_createur_refus_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let config = CreatorConfig {
        url,
        game: "coffres".into(),
        cloud_saves: true,
    };
    let play = |game: &mut CreatorLink| {
        game.start_session().unwrap();
        game.level("cave");
        for _ in 0..200 {
            game.frame(0.016);
        }
        game.script_error("regles.luau:3: nil").unwrap();
        write_report_to(&dir.join("crashes"), &report(1)).unwrap();
        game.finish(LONG).unwrap();
    };
    // Sans réponse, puis après un refus, puis au lancement suivant.
    let mut game = open(&config, &dir);
    assert!(!game.consent().asked);
    play(&mut game);
    game.answer(false, false).unwrap();
    play(&mut game);
    drop(game);
    let mut game = open(&config, &dir);
    assert!(game.consent().asked);
    play(&mut game);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        seen.load(Ordering::SeqCst),
        0,
        "connexion ouverte sans accord"
    );
    assert!(!dir.join("envois").exists());
    // Contre-épreuve : avec l'accord, le même jeu se connecte bien.
    game.answer(true, true).unwrap();
    game.start_session().unwrap();
    game.finish(Duration::from_millis(500)).unwrap();
    assert!(seen.load(Ordering::SeqCst) > 0);
    // Changement d'avis : la file est vidée.
    game.answer(false, false).unwrap();
    assert_eq!(std::fs::read_dir(dir.join("envois")).unwrap().count(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn play_statistics_reach_the_dashboard_and_can_be_erased() {
    let bench = Bench::new("stats");
    for (pc, last) in [("a", "marais"), ("b", "marais"), ("c", "volcan")] {
        let mut game = bench.game(pc);
        game.answer(false, true).unwrap();
        game.set_machine("Carte d'essai", [1280, 720]);
        game.start_session().unwrap();
        game.level("plage");
        game.level_done();
        game.level(last);
        for _ in 0..100 {
            game.frame(1.0 / 60.0);
        }
        // Un plantage n'est pas couvert par cet accord.
        game.script_error("regles.luau:3: nil").unwrap();
        game.finish(LONG).unwrap();
        assert_eq!(game.sent().done, 1, "{:?}", game.sent());
    }
    // `inactif=0` : un joueur sans partie en cours a arrêté.
    let board = bench.creator().dashboard(30, 0).unwrap();
    assert_eq!(board["players"], 3, "{board}");
    assert_eq!(board["worst_level"], "marais");
    assert_eq!(board["levels"][0]["abandoned"], 2);
    assert_eq!(board["open_crashes"], 0);
    let machine = &board["machines"][0];
    assert_eq!(machine["machine"], "Carte d'essai · 1280×720");
    assert!((machine["fps"].as_f64().unwrap() - 60.0).abs() < 0.5);
    // Sans le jeton, personne ne lit les données du jeu.
    let e = bench.player().dashboard(30, 0).unwrap_err();
    assert!(
        matches!(e, CreatorError::Refused { status: 401, .. }),
        "{e}"
    );

    // Droit d'accès et d'effacement.
    let mut game = bench.game("a");
    let player = game.consent().player.clone();
    let mine = bench.player().player_data(&player).unwrap();
    assert_eq!(mine["sessions"].as_array().unwrap().len(), 1);
    game.erase().unwrap();
    assert!(!game.consent().any() && game.consent().former.is_empty());
    assert_eq!(bench.creator().dashboard(30, 0).unwrap()["players"], 2);
    let file = std::fs::read_to_string(bench.dir.join("serveur/coffres/parties.jsonl")).unwrap();
    assert!(!file.contains(&player));
}

fn save(title: &str, level: u32) -> SaveFile {
    SaveFile {
        meta: SaveMeta {
            title: title.into(),
            played: 60.0,
            game_version: "1.2".into(),
            ..SaveMeta::default()
        },
        world: json!({ "version": 2, "entities": [] }),
        data: json!({ "niveau": level }),
        ..SaveFile::default()
    }
}

#[test]
fn a_game_started_on_one_pc_continues_on_another() {
    let bench = Bench::new("sauvegardes");
    let (home, laptop) = (
        SaveStore::new(&bench.dir.join("fixe")),
        SaveStore::new(&bench.dir.join("portable")),
    );
    let api = bench.player();
    home.save("aventure", save("Forêt", 3)).unwrap();
    assert!(matches!(home.sync(&api), Err(CreatorError::NotLinked)));
    home.go_online(&api).unwrap();
    assert_eq!(home.sync(&api).unwrap()["aventure"], SlotSync::Sent);

    // Un code faux ne donne rien ; le bon sert une seule fois.
    assert!(laptop.link_with(&api, "AAAA-AAAA").is_err());
    let code = home.link_code(&api).unwrap();
    laptop.link_with(&api, &code.to_lowercase()).unwrap();
    assert!(
        SaveStore::new(&bench.dir.join("intrus"))
            .link_with(&api, &code)
            .is_err()
    );
    assert_eq!(laptop.sync(&api).unwrap()["aventure"], SlotSync::Received);
    assert_eq!(laptop.load("aventure").unwrap().data["niveau"], 3);

    // Suite sur le portable, reprise sur le fixe.
    laptop.save("aventure", save("Montagne", 4)).unwrap();
    assert_eq!(laptop.sync(&api).unwrap()["aventure"], SlotSync::Sent);
    assert_eq!(home.sync(&api).unwrap()["aventure"], SlotSync::Received);
    assert_eq!(home.sync(&api).unwrap()["aventure"], SlotSync::Same);

    // Les deux jouent sans réseau : rien n'est écrasé, le joueur choisit.
    home.save("aventure", save("Fixe", 5)).unwrap();
    laptop.save("aventure", save("Portable", 6)).unwrap();
    assert_eq!(home.sync(&api).unwrap()["aventure"], SlotSync::Sent);
    let SlotSync::Conflict(c) = &laptop.sync(&api).unwrap()["aventure"] else {
        panic!("conflit attendu");
    };
    assert_eq!(
        (c.local.title.as_str(), c.remote.title.as_str()),
        ("Portable", "Fixe")
    );
    assert_eq!(laptop.load("aventure").unwrap().data["niveau"], 6);
    let copy = laptop
        .resolve(&api, "aventure", Keep::Both)
        .unwrap()
        .unwrap();
    assert_eq!(laptop.load("aventure").unwrap().data["niveau"], 5);
    assert_eq!(laptop.load(&copy).unwrap().data["niveau"], 6);
    laptop.sync(&api).unwrap();
    assert_eq!(home.sync(&api).unwrap()[&copy], SlotSync::Received);

    // « Garder celle de ce PC » remplace la version en ligne.
    home.save("aventure", save("Fixe", 7)).unwrap();
    home.sync(&api).unwrap();
    laptop.save("aventure", save("Portable", 8)).unwrap();
    laptop.resolve(&api, "aventure", Keep::Local).unwrap();
    home.sync(&api).unwrap();
    assert_eq!(home.load("aventure").unwrap().data["niveau"], 8);

    // Un autre compte ne voit rien ; l'effacement laisse les parties du PC.
    let other = SaveStore::new(&bench.dir.join("autre"));
    other.go_online(&api).unwrap();
    assert!(other.sync(&api).unwrap().is_empty());
    home.go_offline(&api, true).unwrap();
    assert!(!home.is_online());
    assert_eq!(home.load("aventure").unwrap().data["niveau"], 8);
    assert!(laptop.sync(&api).is_err());
}

#[test]
fn a_save_deleted_on_one_pc_does_not_come_back_from_another() {
    let bench = Bench::new("effacee");
    let (home, laptop) = (
        SaveStore::new(&bench.dir.join("fixe")),
        SaveStore::new(&bench.dir.join("portable")),
    );
    let api = bench.player();
    for slot in ["ancienne", "rejouee"] {
        home.save(slot, save("Forêt", 3)).unwrap();
    }
    home.go_online(&api).unwrap();
    home.sync(&api).unwrap();
    let code = home.link_code(&api).unwrap();
    laptop.link_with(&api, &code).unwrap();
    laptop.sync(&api).unwrap();

    // Effacées sur le fixe ; le portable avait continué l'une des deux sans réseau.
    laptop.save("rejouee", save("Montagne", 4)).unwrap();
    home.delete("ancienne", Some(&api)).unwrap();
    home.delete("rejouee", Some(&api)).unwrap();
    let done = laptop.sync(&api).unwrap();
    assert_eq!(done["ancienne"], SlotSync::Deleted);
    assert_eq!(done["rejouee"], SlotSync::Sent, "rien de joué n'est perdu");
    assert!(!laptop.is_taken("ancienne"));
    let done = home.sync(&api).unwrap();
    assert!(!done.contains_key("ancienne"));
    assert_eq!(done["rejouee"], SlotSync::Received);

    // Un nouvel emplacement du même nom repart normalement.
    laptop.save("ancienne", save("Désert", 1)).unwrap();
    assert_eq!(laptop.sync(&api).unwrap()["ancienne"], SlotSync::Sent);
    assert_eq!(home.sync(&api).unwrap()["ancienne"], SlotSync::Received);
}

/// Le bouton « Effacer » n'emporte pas la version qu'un autre PC vient d'envoyer, et une partie
/// effacée sans réseau ne revient pas.
#[test]
fn erasing_keeps_newer_saves_and_reaches_the_server_later() {
    let bench = Bench::new("efface-plus-tard");
    let (home, laptop) = (
        SaveStore::new(&bench.dir.join("fixe")),
        SaveStore::new(&bench.dir.join("portable")),
    );
    let api = bench.player();
    for slot in ["a", "b", "c", "d"] {
        home.save(slot, save("Forêt", 3)).unwrap();
    }
    home.go_online(&api).unwrap();
    home.sync(&api).unwrap();
    let code = home.link_code(&api).unwrap();
    laptop.link_with(&api, &code).unwrap();
    laptop.sync(&api).unwrap();
    for slot in ["a", "c"] {
        laptop.save(slot, save("Montagne", 9)).unwrap();
    }
    laptop.sync(&api).unwrap();

    // « a » a avancé sur le portable : rien n'est effacé, ni ici ni en ligne.
    let refused = home.delete("a", Some(&api)).unwrap_err().to_string();
    assert!(refused.contains("plus récente"), "{refused}");
    assert_eq!(home.load("a").unwrap().meta.title, "Forêt");

    // Effacées par un script, sans réseau : « b » disparaît partout, « c », plus récente
    // ailleurs, revient, et « d », recommencée, remplace l'ancienne sans question.
    for slot in ["b", "c", "d"] {
        home.delete(slot, None).unwrap();
    }
    home.save("d", save("Désert", 1)).unwrap();
    let done = home.sync(&api).unwrap();
    assert_eq!(done["a"], SlotSync::Received);
    assert_eq!(done["b"], SlotSync::Deleted);
    assert_eq!(done["c"], SlotSync::Received);
    assert_eq!(done["d"], SlotSync::Sent);
    assert!(!home.is_taken("b"));
    assert_eq!(home.load("c").unwrap().meta.title, "Montagne");
    let done = laptop.sync(&api).unwrap();
    assert_eq!(done["b"], SlotSync::Deleted);
    assert_eq!(laptop.load("d").unwrap().meta.title, "Désert");
    assert!(!home.sync(&api).unwrap().contains_key("b"));
}

#[test]
fn hostile_requests_are_refused_and_data_survives_a_restart() {
    let mut bench = Bench::new("hostile");
    let mut game = bench.game("pc");
    game.answer(true, true).unwrap();
    game.start_session().unwrap();
    game.level("cave");
    game.finish(LONG).unwrap();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let base = format!("{}/v1/jeux", bench.server.url());
    for (path, body) in [
        ("coffres/plantages", "{"),
        ("coffres/plantages", "{\"id\":\"../../x\"}"),
        ("coffres/parties", "[]"),
        ("coffres/comptes/lier", "{}"),
        ("inconnu/parties", "{}"),
        ("..%2F..%2Fetc/parties", "{}"),
    ] {
        let status = agent
            .post(&format!("{base}/{path}"))
            .send(body.as_bytes())
            .unwrap()
            .status()
            .as_u16();
        assert!((400..500).contains(&status), "{path} : {status}");
    }
    // Nom d'emplacement qui sort du dossier.
    let store = SaveStore::new(&bench.dir.join("pc/parties"));
    assert!(store.save("../../x", save("x", 1)).is_err());

    let addr = "127.0.0.1:0".parse().unwrap();
    let root = bench.dir.join("serveur");
    bench.server = CreatorServer::start(&root, addr).unwrap();
    assert_eq!(bench.creator().dashboard(30, 7).unwrap()["players"], 1);
}

/// Serveur minimal : une réponse JSON par chemin, choisie par `answer`.
fn fake_server(answer: impl Fn(&str) -> Vec<u8> + Send + 'static) -> CreatorApi {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            let mut size = 0;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    size = n.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
            }
            reader.read_exact(&mut vec![0; size]).unwrap();
            let body = answer(&request);
            let head = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(&body).unwrap();
        }
    });
    CreatorApi::new(&url, "coffres", None).unwrap()
}

/// Le joueur enregistre pendant qu'une version plus récente arrive : sa partie reste, et le
/// choix lui est donné.
#[test]
fn a_save_made_during_a_download_is_not_overwritten() {
    let dir = std::env::temp_dir().join(format!("se_createur_course_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = SaveStore::new(&dir.join("pc"));
    let other = SaveStore::new(&dir.join("autre"));
    other.save("aventure", save("En ligne", 9)).unwrap();
    let online = std::fs::read(dir.join("autre/aventure.sesave")).unwrap();
    let remote = json!({ "saves": { "aventure": {
        "revision": 1,
        "hash": se_creator::sha256_hex(&online),
        "meta": save("En ligne", 9).meta,
    } } });
    let player = store.clone();
    let api = fake_server(move |request| {
        if request.contains("/comptes/lier") {
            json!({ "account": "a".repeat(64) })
                .to_string()
                .into_bytes()
        } else if request.contains("/sauvegardes/aventure") {
            player.save("aventure", save("À l'instant", 4)).unwrap();
            online.clone()
        } else {
            remote.to_string().into_bytes()
        }
    });
    store.link_with(&api, "AAAA-AAAA").unwrap();
    let SlotSync::Conflict(c) = &store.sync(&api).unwrap()["aventure"] else {
        panic!("conflit attendu");
    };
    assert_eq!(c.remote.title, "En ligne");
    assert_eq!(store.load("aventure").unwrap().data["niveau"], 4);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Une partie abîmée sur ce PC n'empêche pas les autres d'être sauvées en ligne.
#[test]
fn a_damaged_save_does_not_block_the_others() {
    let bench = Bench::new("abimee");
    let store = SaveStore::new(&bench.dir.join("pc"));
    let api = bench.player();
    store.save("a-abimee", save("Abîmée", 1)).unwrap();
    store
        .save("bonne", save(&"très long ".repeat(500), 2))
        .unwrap();
    std::fs::write(bench.dir.join("pc/a-abimee.sesave"), "{ \"vers").unwrap();
    store.go_online(&api).unwrap();
    let done = store.sync(&api).unwrap();
    assert!(
        matches!(&done["a-abimee"], SlotSync::Failed { reason } if reason.contains("illisible")),
        "{done:?}"
    );
    assert_eq!(done["bonne"], SlotSync::Sent);
    let (_, meta) = store.list().remove(0);
    assert_eq!(meta.title.chars().count(), 200);
}

/// Le même envoi répété ne remplit pas le disque, et l'effacement d'un compte laisse les codes
/// des autres joueurs.
#[test]
fn one_player_cannot_disturb_the_server_of_the_others() {
    let bench = Bench::new("voisins");
    let session = se_creator::PlaySession {
        version: se_creator::SESSION_VERSION,
        id: "1".repeat(32),
        player: "2".repeat(32),
        ..se_creator::PlaySession::default()
    };
    let api = bench.player();
    for _ in 0..1100 {
        api.send_session(&session).unwrap();
    }
    let file = std::fs::read_to_string(bench.dir.join("serveur/coffres/parties.jsonl")).unwrap();
    assert!(
        file.lines().count() < 200,
        "{} lignes",
        file.lines().count()
    );

    let stores = ["a", "b", "c"].map(|pc| SaveStore::new(&bench.dir.join(pc)));
    stores[0].go_online(&api).unwrap();
    stores[1].go_online(&api).unwrap();
    let code = stores[0].link_code(&api).unwrap();
    stores[1].go_offline(&api, true).unwrap();
    stores[2].link_with(&api, &code).unwrap();
}

/// Une partie abîmée est reprise en ligne et s'efface ; celle d'une version plus récente du jeu
/// garde sa place.
#[test]
fn a_damaged_save_comes_back_from_the_server_and_can_be_erased() {
    let bench = Bench::new("reprise");
    let pc = bench.dir.join("pc");
    let store = SaveStore::new(&pc);
    let api = bench.player();
    store.save("aventure", save("Forêt", 3)).unwrap();
    store.go_online(&api).unwrap();
    store.sync(&api).unwrap();
    std::fs::write(pc.join("aventure.sesave"), "{ \"vers").unwrap();
    assert_eq!(store.sync(&api).unwrap()["aventure"], SlotSync::Received);
    assert_eq!(store.load("aventure").unwrap().data["niveau"], 3);
    assert_eq!(
        std::fs::read_to_string(pc.join("aventure.sesave.abime")).unwrap(),
        "{ \"vers"
    );

    let newer = r#"{ "version": 99, "nouveau": true }"#;
    std::fs::write(pc.join("aventure.sesave"), newer).unwrap();
    assert!(!matches!(
        store.sync(&api).map(|mut s| s.remove("aventure")),
        Ok(Some(SlotSync::Received))
    ));
    assert_eq!(
        std::fs::read_to_string(pc.join("aventure.sesave")).unwrap(),
        newer
    );
    assert!(store.list().is_empty() && store.is_taken("aventure"));
    store.delete("aventure", Some(&api)).unwrap();
    assert!(!store.is_taken("aventure"));
    assert!(store.sync(&api).unwrap().is_empty());
    let e = store.delete("aventure", None).unwrap_err().to_string();
    assert!(e.contains("introuvable"), "{e}");
}

/// Un fichier de compte occupé ou abîmé ne fait pas perdre la clé des parties en ligne.
#[test]
fn an_unreadable_account_file_is_not_replaced() {
    let bench = Bench::new("cle");
    let pc = bench.dir.join("pc");
    let store = SaveStore::new(&pc);
    let api = bench.player();
    // Un dossier du même nom : illisible sur tous les systèmes.
    std::fs::create_dir_all(pc.join("synchro.json")).unwrap();
    let e = store.go_online(&api).unwrap_err().to_string();
    assert!(e.contains("synchro.json"), "{e}");
    std::fs::remove_dir(pc.join("synchro.json")).unwrap();

    std::fs::write(pc.join("synchro.json"), "{ \"account\": \"cle").unwrap();
    store.go_online(&api).unwrap();
    assert!(store.is_online());
    assert_eq!(
        std::fs::read_to_string(pc.join("synchro.json.abime")).unwrap(),
        "{ \"account\": \"cle"
    );
}
