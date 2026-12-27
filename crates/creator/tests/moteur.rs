//! Validation de la phase 226, à travers un vrai serveur local : accord écouté sur le réseau,
//! rapport piégé, regroupement, effacement jusque dans les copies, limites d'envoi.

#![cfg(feature = "server")]
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use se_creator::server::{CreatorServer, Rules, register_game, set_rules};
use se_creator::{
    CreatorApi, CreatorError, CreatorLink, ENGINE_GAME, ENGINE_KEEP_DAYS, ENGINE_REPORTS_URL,
    engine_config, now_unix,
};
use se_debug::crash::{CRASH_VERSION, CrashReport, write_report_to};
use serde_json::Value;

const LONG: Duration = Duration::from_secs(10);

/// Ce que la personne a de privé, semé partout dans les rapports.
const PRIVATE: [&str; 14] = [
    "Zoé",
    "zoe",
    "Durand",
    "PC-DE-ZOE",
    "Château Hanté",
    "chateau-hante",
    "boss_final",
    "tournesol",
    "sk-ant",
    "ghp_",
    "exemple.fr",
    "82.64.12.7",
    "9f86d081884c7d659a2feaa0c55ad015",
    "Users",
];

fn names() -> Vec<String> {
    ["zoe", "PC-DE-ZOE", "Château Hanté", "chateau-hante"]
        .map(str::to_owned)
        .to_vec()
}

fn report(message: &str, gpu: &str) -> CrashReport {
    CrashReport {
        version: CRASH_VERSION,
        app: "editor".into(),
        app_version: "0.3.0".into(),
        time_unix: now_unix() + 1,
        os: "windows".into(),
        arch: "x86_64".into(),
        thread: "main".into(),
        message: message.into(),
        location: Some(r"C:\Users\Zoé Durand\SimpleEngine\crates\editor\src\shot.rs:42:18".into()),
        backtrace: "   0: editor::shot::take\n             at C:\\Users\\Zoé Durand\\SimpleEngine\\crates\\editor\\src\\shot.rs:42:18\n   1: outil::zoe::lance\n             at D:\\Jeux de Zoé\\chateau-hante\\outil.rs:3:1\n".into(),
        recent_logs: vec!["Info : Zoé a dit que son mot de passe est tournesol".into()],
        scene: Some(r"C:\Users\Zoé Durand\chateau-hante\assets\boss_final.sescene".into()),
        game: None,
        gpu: Some(gpu.into()),
        steps: vec!["4 s avant : scène ouverte".into()],
    }
}

/// Message piégé ; `n` change d'un plantage à l'autre.
fn trapped(n: u32) -> String {
    format!(
        "entité « Zoé {n} » du projet Château Hanté illisible dans C:\\Users\\Zoé Durand\\Mes Jeux\\boss_final.sescene : jeton ghp_a1b2c3d4e5f6 pour zoe@exemple.fr depuis 82.64.12.7 sur PC-DE-ZOE\nclé sk-ant-api03-abcd\n9f86d081884c7d659a2feaa0c55ad015 dans boss_final.luau, mot de passe : tournesol"
    )
}

struct Bench {
    dir: PathBuf,
    server: CreatorServer,
    token: String,
}

impl Bench {
    fn new(name: &str, rules: &Rules) -> Self {
        let dir = std::env::temp_dir().join(format!("se_moteur_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let root = dir.join("serveur");
        let token = register_game(&root, ENGINE_GAME).unwrap();
        set_rules(&root, ENGINE_GAME, rules).unwrap();
        let server = CreatorServer::start(&root, "127.0.0.1:0".parse().unwrap()).unwrap();
        Self { dir, server, token }
    }

    /// L'éditeur de la personne `pc`.
    fn editor(&self, pc: &str) -> CreatorLink {
        open(&self.server.url(), &self.dir.join(pc))
    }

    fn crash(&self, pc: &str, report: &CrashReport) {
        write_report_to(&self.dir.join(pc).join("crashes"), report).unwrap();
    }

    fn team(&self) -> CreatorApi {
        CreatorApi::new(&self.server.url(), ENGINE_GAME, Some(&self.token)).unwrap()
    }

    /// Tout ce que le serveur a écrit, copies comprises.
    fn files(&self) -> String {
        fn read(dir: &Path, out: &mut String) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                if entry.path().is_dir() {
                    read(&entry.path(), out);
                } else {
                    out.push_str(&std::fs::read_to_string(entry.path()).unwrap());
                }
            }
        }
        let mut out = String::new();
        read(&self.dir.join("serveur").join(ENGINE_GAME), &mut out);
        out
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn open(url: &str, pc: &Path) -> CreatorLink {
    CreatorLink::open_engine(engine_config(url), pc, &pc.join("crashes"), names()).unwrap()
}

fn unlimited() -> Rules {
    Rules {
        per_minute: 0,
        per_day: 0,
        ..Rules::engine()
    }
}

/// Serveur qui note chaque octet reçu.
fn listen() -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let heard = Arc::new(Mutex::new(Vec::new()));
    let ears = heard.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            ears.lock().unwrap().push(String::new());
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let (mut head, mut size) = (String::new(), 0);
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap() == 0 || line.trim().is_empty() {
                    break;
                }
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    size = n.trim().parse().unwrap();
                }
                head.push_str(&line);
            }
            let mut body = vec![0; size];
            reader.read_exact(&mut body).unwrap();
            head.push_str(&String::from_utf8(body).unwrap());
            *ears.lock().unwrap().last_mut().unwrap() = head;
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\n{}");
        }
    });
    (url, heard)
}

#[test]
fn without_consent_or_after_withdrawal_the_network_stays_silent() {
    let (url, heard) = listen();
    let dir = std::env::temp_dir().join(format!("se_moteur_silence_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let work = |link: &mut CreatorLink| {
        link.start_session().unwrap();
        link.tool("scene");
        for _ in 0..100 {
            link.frame(0.016);
        }
        // Arrivé avant l'accord : il ne partira jamais, même après un oui.
        let mut early = report("boum", "Carte");
        early.time_unix -= 60;
        write_report_to(&dir.join("crashes"), &early).unwrap();
        let _ = link.preview();
        link.finish(LONG).unwrap();
    };
    let count = || {
        std::thread::sleep(Duration::from_millis(100));
        heard.lock().unwrap().len()
    };
    // Avant toute réponse, après un refus, au lancement suivant.
    let mut link = open(&url, &dir);
    assert!(!link.consent().asked);
    work(&mut link);
    link.answer(false, false).unwrap();
    work(&mut link);
    work(&mut open(&url, &dir));
    assert_eq!(count(), 0, "connexion ouverte sans accord");
    assert!(!dir.join("envois").exists());

    // Contre-épreuve : un seul des deux accords n'envoie que sa part, au mot près de l'aperçu.
    let mut link = open(&url, &dir);
    link.answer(true, false).unwrap();
    write_report_to(&dir.join("crashes"), &report(&trapped(1), "Carte")).unwrap();
    let shown = link.preview();
    assert!(!shown.example);
    assert_eq!(shown.crashes.len(), 1);
    drop(link);
    let mut link = open(&url, &dir);
    work(&mut link);
    assert_eq!(count(), 1);
    let sent = heard.lock().unwrap()[0].clone();
    let body: Value = serde_json::from_str(&sent[sent.find("{\"").unwrap()..]).unwrap();
    assert_eq!(body, shown.crashes[0]);
    for private in PRIVATE {
        assert!(!sent.contains(private), "« {private} » envoyé : {sent}");
    }

    // Retrait : plus rien ne part, pas même au lancement suivant.
    link.answer(false, false).unwrap();
    work(&mut link);
    work(&mut open(&url, &dir));
    assert_eq!(count(), 1, "envoi après le retrait");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn crashes_arrive_clean_and_make_four_groups() {
    let bench = Bench::new("groupes", &unlimited());
    for pc in 0..10 {
        let name = format!("pc{pc}");
        bench.editor(&name).answer(true, false).unwrap();
        for n in 0..10 {
            let gpu = if pc < 3 { "Radeon" } else { "GeForce" };
            bench.crash(&name, &report(&trapped(pc * 10 + n), gpu));
        }
        // Le plantage d'un jeu ou d'un serveur lancé par le moteur n'est pas pour l'équipe.
        let mut game = report("jeu", "Radeon");
        game.game = Some("chateau-hante".into());
        bench.crash(&name, &game);
        if pc == 0 {
            for other in ["division par zéro", "mémoire épuisée", "carte perdue"] {
                bench.crash(&name, &report(other, "Radeon"));
            }
        }
        let mut link = bench.editor(&name);
        assert!(link.wait(LONG));
        assert_eq!(link.sent().last_error, None);
        assert_eq!(link.sent().done, if pc == 0 { 13 } else { 10 });
    }
    let list = bench.team().crashes().unwrap();
    let cards = list["crashes"].as_array().unwrap();
    assert_eq!(cards.len(), 4, "{list:#}");
    assert_eq!(cards[0]["count"], 100);
    assert_eq!(cards[0]["players"], 10);
    assert_eq!(cards[0]["line"], "crates/editor/src/shot.rs:42");
    assert_eq!(cards[0]["gpus"]["Radeon"], 30);
    assert_eq!(cards[0]["gpus"]["GeForce"], 70);
    assert_eq!(cards[0]["versions"]["0.3.0"], 100);
    let id = cards[0]["id"].as_str().unwrap();
    let full = bench.team().crash(id).unwrap();
    assert_eq!(full["steps"][0], "4 s avant : scène ouverte");
    assert!(
        full["backtrace"]
            .as_str()
            .unwrap()
            .contains("editor::shot::take")
    );

    let files = bench.files();
    let issue = bench.team().issue(id, false).unwrap();
    let issue_url = issue["url"].as_str().unwrap();
    assert!(issue_url.starts_with("https://github.com/ThomasGJack/SimpleEngine/issues/new?"));
    assert!(issue_url.len() < 8000);
    for private in PRIVATE {
        assert!(!files.contains(private), "« {private} » sur le serveur");
        assert!(!issue_url.contains(private), "« {private} » dans la tâche");
    }
    // Une seule tâche par fiche : la seconde demande retrouve la première.
    let again = bench.team().issue(id, false).unwrap();
    assert_eq!(again["known"], true);
    assert!(again["url"].as_str().unwrap().contains("fiche-"));
}

#[test]
fn erasing_reaches_the_copies_and_old_data_leaves_by_itself() {
    let bench = Bench::new("effacer", &unlimited());
    let mut players = Vec::new();
    for pc in ["a", "b"] {
        let mut link = bench.editor(pc);
        link.answer(true, true).unwrap();
        bench.crash(pc, &report("boum", "Carte"));
        let mut link = bench.editor(pc);
        link.set_machine("Carte d'essai", [1920, 1080]);
        link.start_session().unwrap();
        link.tool("capture_view");
        link.tool("capture_view");
        link.finish(LONG).unwrap();
        assert_eq!(link.sent().done, 2, "{:?}", link.sent());
        players.push(link.consent().player.clone());
    }
    let board = bench.team().dashboard(30, 7).unwrap();
    assert_eq!(board["tools"][0]["name"], "capture_view");
    assert_eq!(
        (&board["tools"][0]["uses"], &board["tools"][0]["players"]),
        (&4.into(), &2.into())
    );

    // La copie du jour est refaite au redémarrage, avec les deux personnes dedans.
    let copies = bench.dir.join("serveur").join(ENGINE_GAME).join("copies");
    std::fs::remove_dir_all(&copies).unwrap();
    let root = bench.dir.join("serveur");
    let server = CreatorServer::start(&root, "127.0.0.1:0".parse().unwrap()).unwrap();
    let team = CreatorApi::new(&server.url(), ENGINE_GAME, Some(&bench.token)).unwrap();
    team.crashes().unwrap();
    let copied = std::fs::read_dir(&copies)
        .unwrap()
        .flatten()
        .next()
        .unwrap();
    for file in ["plantages.json", "parties.jsonl"] {
        let text = std::fs::read_to_string(copied.path().join(file)).unwrap();
        assert!(players.iter().all(|p| text.contains(p)), "{file}");
    }

    let mut link = open(&server.url(), &bench.dir.join("a"));
    link.ask_erase();
    let start = std::time::Instant::now();
    while link.is_erasing() && start.elapsed() < LONG {
        std::thread::sleep(Duration::from_millis(5));
        link.frame(0.016);
    }
    assert_eq!(link.sent().last_error, None);
    assert!(!link.consent().erase_requested);
    assert!(!link.consent().any() && link.consent().former.is_empty());
    let files = bench.files();
    assert!(
        !files.contains(&players[0]),
        "données restées sur le serveur"
    );
    assert!(
        files.contains(&players[1]),
        "l'autre personne a perdu ses données"
    );
    drop(server);

    // Conservation : une partie et une fiche trop vieilles partent seules.
    let old = now_unix() - u64::from(ENGINE_KEEP_DAYS + 2) * 86_400;
    let dir = root.join(ENGINE_GAME);
    for file in ["plantages.json", "parties.jsonl"] {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        // Chaque date de ces jours-ci devient ancienne.
        let mut aged = String::new();
        let mut rest = text.as_str();
        while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
            let end = rest[at..]
                .find(|c: char| !c.is_ascii_digit())
                .map_or(rest.len(), |e| at + e);
            aged.push_str(&rest[..at]);
            let number = &rest[at..end];
            let recent = number
                .parse::<u64>()
                .is_ok_and(|n| n.abs_diff(now_unix()) < 7200);
            aged.push_str(&if recent {
                old.to_string()
            } else {
                number.to_owned()
            });
            rest = &rest[end..];
        }
        aged.push_str(rest);
        assert_ne!(aged, text, "{file}");
        std::fs::write(dir.join(file), aged).unwrap();
    }
    let ancient = copies.join((old / 86_400).to_string());
    std::fs::create_dir_all(&ancient).unwrap();
    let server = CreatorServer::start(&root, "127.0.0.1:0".parse().unwrap()).unwrap();
    let team = CreatorApi::new(&server.url(), ENGINE_GAME, Some(&bench.token)).unwrap();
    assert_eq!(team.crashes().unwrap()["crashes"], serde_json::json!([]));
    assert_eq!(team.dashboard(365, 7).unwrap()["players"], 0);
    assert!(!ancient.exists(), "copie trop vieille gardée");
}

/// Sans serveur : l'aperçu marche, un oui est refusé, une demande d'effacement attend.
#[test]
fn without_a_server_nothing_can_be_accepted() {
    let dir = std::env::temp_dir().join(format!("se_moteur_absent_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut link = open("", &dir);
    assert!(!link.has_server());
    assert!(link.answer(true, true).is_err());
    assert!(!link.consent().any());
    let shown = link.preview();
    assert!(shown.example && shown.crashes[0]["backtrace"].is_string());

    // Serveur éteint : l'effacement se redemande tout seul au lancement suivant.
    let closed = "http://127.0.0.1:9";
    let mut link = open(closed, &dir);
    link.answer(true, true).unwrap();
    link.ask_erase();
    let start = std::time::Instant::now();
    while link.is_erasing() && start.elapsed() < LONG {
        std::thread::sleep(Duration::from_millis(5));
        link.frame(0.016);
    }
    assert!(link.sent().last_error.is_some());
    assert!(!link.consent().any() && link.consent().erase_requested);
    assert!(open(closed, &dir).is_erasing());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_flood_is_refused_and_waits_for_the_next_launch() {
    let bench = Bench::new(
        "limites",
        &Rules {
            per_minute: 5,
            ..Rules::engine()
        },
    );
    bench.editor("pc").answer(true, false).unwrap();
    for n in 0..8 {
        bench.crash("pc", &report(&trapped(n), "Carte"));
    }
    let mut link = bench.editor("pc");
    assert!(link.wait(LONG));
    // À cheval sur deux minutes, tout peut passer.
    let sent = link.sent();
    assert!(sent.done == 5 && sent.last_error.unwrap().contains("429") || sent.done == 8);

    let big = vec![b'x'; 2 * 1024 * 1024];
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .into();
    let url = format!("{}/v1/jeux/{ENGINE_GAME}/plantages", bench.server.url());
    let status = agent.post(&url).send(&big[..]).map(|r| r.status().as_u16());
    // Le serveur peut couper avant d'avoir tout lu.
    assert!(status.is_err() || status.is_ok_and(|s| s == 413));
    // La page de l'équipe s'ouvre, mais ne dit rien sans jeton.
    let page = agent
        .get(format!("{}/equipe", bench.server.url()))
        .call()
        .unwrap();
    assert_eq!(page.status(), 200);
    let anyone = CreatorApi::new(&bench.server.url(), ENGINE_GAME, None).unwrap();
    assert!(matches!(
        anyone.crashes(),
        Err(CreatorError::Refused { status: 401, .. })
    ));
}

/// Le serveur du projet, à travers Internet : un rapport piégé part propre, arrive, puis s'efface.
/// Sans le jeton de l'équipe, le serveur ne rend que l'empreinte et le nombre des plantages : le
/// contenu reçu, lui, est vérifié octet par octet par les essais locaux.
#[test]
#[ignore = "envoie un rapport d'essai au vrai serveur, puis l'efface"]
fn the_project_server_receives_a_clean_report_and_erases_it() {
    let dir = std::env::temp_dir().join(format!("se_moteur_reel_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let team = CreatorApi::new(ENGINE_REPORTS_URL, ENGINE_GAME, None).unwrap();
    let mut link = open(ENGINE_REPORTS_URL, &dir);
    link.answer(true, false).unwrap();
    write_report_to(&dir.join("crashes"), &report(&trapped(1), "Carte d'essai")).unwrap();
    let shown = link.preview();
    drop(link);
    let mut link = open(ENGINE_REPORTS_URL, &dir);
    assert!(link.wait(LONG));
    let sent = link.sent();
    let player = link.consent().player.clone();
    // La lecture d'abord, l'effacement dans tous les cas, les vérifications ensuite.
    let kept = team.player_data(&player);
    link.ask_erase();
    let start = std::time::Instant::now();
    while link.is_erasing() && start.elapsed() < LONG {
        std::thread::sleep(Duration::from_millis(20));
        link.frame(0.016);
    }
    let after = team.player_data(&player);
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!((sent.done, sent.last_error), (1, None));
    assert_eq!(shown.crashes.len(), 1);
    let text = shown.crashes[0].to_string();
    for private in PRIVATE {
        assert!(!text.contains(private), "« {private} » envoyé : {text}");
    }
    let count = |data: &Value| data["crashes"].as_object().map(|c| c.len());
    let (kept, after) = (kept.unwrap(), after.unwrap());
    assert_eq!(count(&kept), Some(1), "{kept}");
    assert_eq!(count(&after), Some(0), "{after}");
}
