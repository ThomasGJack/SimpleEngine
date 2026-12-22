//! Phase 164, vue du joueur : la question du premier lancement et l'écran des parties, au
//! clavier comme une IA (`UiFlow::click`), avec un vrai serveur local.

#![allow(clippy::unwrap_used)]

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use client::net_game::{NetOptions, NetSession};
use client::player_data::{self, CONSENT_SCREEN, PlayerScreens, SAVES_SCREEN};
use se_build::ProjectFile;
use se_command::Command;
use se_core::Engine;
use se_creator::CreatorConfig;
use se_creator::server::CreatorServer;
use se_ui::UiFlow;
use serde_json::json;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_joueur_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Le jeu, lancé sur un PC.
struct Pc {
    engine: Engine,
    screens: PlayerScreens,
}

impl Pc {
    fn new(url: &str, dir: &Path) -> Self {
        let mut engine = Engine::new(20.0).unwrap();
        se_script_api::install(&mut engine).unwrap();
        let project = ProjectFile {
            name: "Coffres".into(),
            game_version: "1.0".into(),
            creator: CreatorConfig {
                url: url.into(),
                game: "coffres".into(),
                cloud_saves: true,
            },
            ..ProjectFile::from_toml(
                &std::fs::read_to_string(repo().join("examples/pong/pong.seproj")).unwrap(),
                "pong.seproj",
            )
            .unwrap()
        };
        let (screens, messages) = player_data::open(&mut engine.world, Some(&project), dir, "cave");
        assert!(messages.is_empty(), "{messages:?}");
        let mut pc = Self { engine, screens };
        pc.tick();
        pc
    }

    fn tick(&mut self) {
        let messages = self.screens.headless_ui(
            &mut self.engine.world,
            &self.engine.registry,
            &repo().join("assets"),
        );
        let problem = messages.iter().find(|m| !m.starts_with("UI en jeu"));
        assert!(problem.is_none(), "{messages:?}");
        self.engine.run_ticks(1);
    }

    fn flow(&mut self) -> bevy_ecs::world::Mut<'_, UiFlow> {
        self.engine.world.get_non_send_mut::<UiFlow>().unwrap()
    }

    fn click(&mut self, key: &str) {
        let events = self
            .flow()
            .click(key)
            .unwrap_or_else(|e| panic!("{key} : {e}"));
        drop(events);
        self.tick();
    }

    /// Clique le bouton dont l'action est `action`.
    fn press(&mut self, action: &str) {
        let events = self.flow().run_action(action, None).unwrap();
        self.flow().push_events(events);
        self.tick();
    }

    fn shows(&mut self, text: &str) -> bool {
        let flow = self.flow();
        let doc = flow.doc(SAVES_SCREEN).unwrap();
        serde_json::to_string(doc).unwrap().contains(text)
    }

    fn wait_for(&mut self, text: &str) {
        for _ in 0..500 {
            if self.shows(text) {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
            self.tick();
        }
        let flow = self.flow();
        panic!("« {text} » absent : {:?}", flow.doc(SAVES_SCREEN).unwrap());
    }

    fn play(&mut self) {
        for _ in 0..30 {
            player_data::image_shown(&mut self.engine.world, 0.016);
        }
        player_data::script_error(&mut self.engine.world, "regles.luau:3: nil");
        player_data::close(&mut self.engine.world).unwrap();
    }

    fn stack(&mut self) -> Vec<String> {
        self.flow().stack()
    }
}

#[test]
fn the_question_comes_first_and_no_means_no_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(AtomicUsize::new(0));
    let count = seen.clone();
    std::thread::spawn(move || {
        while listener.accept().is_ok() {
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    let dir = folder("refus");
    // Écran fermé sans répondre : la question reviendra, et rien ne part.
    let mut pc = Pc::new(&url, &dir);
    assert_eq!(pc.stack(), [CONSENT_SCREEN]);
    pc.play();
    // Les cases sont décochées : valider sans rien cocher vaut un refus.
    let mut pc = Pc::new(&url, &dir);
    assert_eq!(pc.stack(), [CONSENT_SCREEN]);
    pc.click("creator.consent.answer:send");
    assert!(pc.stack().is_empty());
    pc.play();
    // Case cochée puis « Ne rien envoyer » : c'est un refus aussi.
    let mut pc = Pc::new(&url, &folder("refus2"));
    pc.click("creator.consent.crashes");
    pc.click("creator.consent.answer:none");
    pc.play();
    // La question n'est pas reposée.
    let mut pc = Pc::new(&url, &dir);
    assert!(pc.engine.world.get_non_send::<UiFlow>().is_none());
    pc.play();
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(seen.load(Ordering::SeqCst), 0);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(folder("refus2"));
}

#[test]
fn what_the_player_ticked_is_sent_and_nothing_else() {
    let dir = folder("accord");
    let server =
        CreatorServer::start(&dir.join("serveur"), "127.0.0.1:0".parse().unwrap()).unwrap();
    let token = server.register("coffres").unwrap();
    let api = se_creator::CreatorApi::new(&server.url(), "coffres", Some(&token)).unwrap();
    let mut pc = Pc::new(&server.url(), &dir.join("pc"));
    pc.click("creator.consent.stats");
    pc.click("creator.consent.answer:send");
    pc.play();
    let board = api.dashboard(30, 0).unwrap();
    assert_eq!(board["sessions"], 1, "{board}");
    assert_eq!(board["levels"][0]["name"], "cave");
    assert_eq!(board["open_crashes"], 0);
    // Changer d'avis efface aussi ce qui est sur le serveur.
    let mut pc = Pc::new(&server.url(), &dir.join("pc"));
    player_data_open_privacy(&mut pc);
    pc.click("creator.consent.erase");
    assert_eq!(api.dashboard(30, 0).unwrap()["sessions"], 0);
    let _ = std::fs::remove_dir_all(&dir);
}

fn player_data_open_privacy(pc: &mut Pc) {
    let (ok, messages) =
        client::game_ui::insert_flow(&mut pc.engine.world, &repo().join("assets"), None);
    assert!(ok, "{messages:?}");
    pc.press("privacy");
    assert_eq!(pc.stack(), [CONSENT_SCREEN]);
}

#[test]
fn a_game_saved_on_one_pc_is_resumed_on_the_other_from_the_screens() {
    let dir = folder("parties");
    let server =
        CreatorServer::start(&dir.join("serveur"), "127.0.0.1:0".parse().unwrap()).unwrap();
    server.register("coffres").unwrap();
    let start = |name: &str| {
        let mut pc = Pc::new(&server.url(), &dir.join(name));
        pc.click("creator.consent.answer:none");
        pc
    };
    let mut home = start("fixe");
    Command::CreateEntity {
        id: None,
        scene_order: None,
        components: [("Name".to_owned(), json!("Trésor"))].into_iter().collect(),
    }
    .apply(&mut home.engine.world, &home.engine.registry)
    .unwrap();
    home.press("saves");
    home.press("creator.save");
    home.wait_for("Partie « cave » enregistrée.");
    home.press("creator.cloud:on");
    home.wait_for("Parties à jour en ligne.");
    home.press("creator.code");
    home.wait_for("creator.saves.code");
    let doc = serde_json::to_value(home.flow().doc(SAVES_SCREEN).unwrap()).unwrap();
    let code = find_text(&doc, "creator.saves.code").unwrap();

    let mut laptop = start("portable");
    laptop.press("saves");
    laptop.press("creator.type:open");
    for letter in code.chars().filter(|c| *c != '-') {
        laptop.press(&format!("creator.type:{letter}"));
    }
    laptop.wait_for("creator.load:partie-1");
    laptop.press("creator.load:partie-1");
    assert!(laptop.stack().is_empty());
    let mut names = laptop.engine.world.query::<&se_ecs::Name>();
    assert!(names.iter(&laptop.engine.world).any(|n| n.0 == "Trésor"));
    // Effacer demande une confirmation.
    laptop.press("saves");
    laptop.wait_for("creator.load:partie-1");
    laptop.press("creator.delete:partie-1");
    assert!(laptop.shows("Oui, effacer"));
    laptop.press("creator.keep");
    assert!(laptop.shows("creator.load:partie-1"));
    // Une partie d'une version plus récente du jeu n'est ni écrasée, ni dite « à jour ».
    let newer = dir.join("fixe/saves/partie-2.sesave");
    std::fs::write(&newer, r#"{ "version": 99 }"#).unwrap();
    home.press("saves");
    home.wait_for("Partie « partie-2 » non envoyée");
    home.press("creator.save");
    home.wait_for("creator.load:partie-3");
    assert_eq!(
        std::fs::read_to_string(&newer).unwrap(),
        r#"{ "version": 99 }"#
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const HERO: &str = r#"
function on_start(self: EntityId)
    message.on("save_loaded", "reprise")
    log.info("debut")
    if not save.load("auto") then
        entity.set(self, "Transform", { translation = { 5, 0 } })
        save.write("auto", "Forêt", { pieces = 40 })
    end
end
function reprise(self: EntityId, data: { pieces: number })
    log.info("reprise", data.pieces, entity.get(self, "Transform").translation[1])
end
"#;

/// Une partie reprise au démarrage du script ne relance pas la reprise en boucle, y compris au
/// lancement suivant du jeu.
#[test]
fn a_script_saves_and_resumes_at_the_next_launch() {
    let dir = folder("luau");
    std::fs::write(dir.join("heros.luau"), HERO).unwrap();
    let launch = || {
        let mut engine = Engine::new(20.0).unwrap();
        se_script::register_script_component(&mut engine.registry).unwrap();
        se_script_api::install(&mut engine).unwrap();
        let host = se_script::ScriptHost::new(&dir, engine.registry.clone()).unwrap();
        engine.world.insert_non_send(host);
        engine.add_fixed_systems(se_script::run_scripts);
        player_data::open(&mut engine.world, None, &dir.join("pc"), "foret");
        Command::CreateEntity {
            id: None,
            scene_order: None,
            components: [
                ("Name".to_owned(), json!("Héros")),
                ("Transform".to_owned(), json!({ "translation": [0, 0] })),
                ("Script".to_owned(), json!({ "path": "heros.luau" })),
            ]
            .into_iter()
            .collect(),
        }
        .apply(&mut engine.world, &engine.registry)
        .unwrap();
        engine.run_ticks(40);
        let host = engine
            .world
            .get_non_send::<se_script::ScriptHost>()
            .unwrap();
        host.logs
            .entries()
            .map(|l| l.message.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(launch(), ["debut"]);
    assert_eq!(launch(), ["debut", "reprise 40 5"]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Partie en ligne : même accord qu'en solo, sans parties enregistrées sur ce PC.
#[test]
fn joining_an_online_game_asks_first_too() {
    let dir = folder("en_ligne");
    let server =
        CreatorServer::start(&dir.join("serveur"), "127.0.0.1:0".parse().unwrap()).unwrap();
    let token = server.register("coffres").unwrap();
    let api = se_creator::CreatorApi::new(&server.url(), "coffres", Some(&token)).unwrap();
    let project = dir.join("jeu.seproj");
    let text = std::fs::read_to_string(repo().join("examples/pong/pong.seproj")).unwrap();
    std::fs::write(
        &project,
        format!(
            "{text}\n[creator]\nurl = \"{}\"\ngame = \"coffres\"\n",
            server.url()
        ),
    )
    .unwrap();
    // Personne n'écoute à cette adresse : seul compte ce qui part vers le créateur.
    let session = |extra: &[&str]| {
        let args = ["--connect", "127.0.0.1:9", "--project"]
            .into_iter()
            .chain([project.to_str().unwrap()])
            .chain(["--resource-cache", dir.to_str().unwrap()])
            .chain(extra.iter().copied())
            .map(str::to_owned);
        NetSession::new(NetOptions::parse(args).unwrap()).unwrap()
    };
    // Un robot n'est pas un joueur : rien n'est demandé.
    assert!(!session(&["--bot", "carre"]).open_player(&dir.join("robot")));

    let mut game = session(&[]);
    assert!(game.open_player(&dir.join("pc")));
    let world = &mut game.engine.world;
    let (ok, messages) = client::game_ui::insert_flow(world, &repo().join("assets"), None);
    assert!(ok, "{messages:?}");
    game.player.as_ref().unwrap().ask(world).unwrap();
    let events = {
        let mut flow = world.get_non_send_mut::<UiFlow>().unwrap();
        assert_eq!(flow.stack(), [CONSENT_SCREEN]);
        flow.click("creator.consent.stats").unwrap();
        flow.click("creator.consent.answer:send").unwrap()
    };
    game.follow_player(&events);
    let world = &mut game.engine.world;
    player_data::image_shown(world, 0.016);
    let player = world
        .get_resource::<se_script_api::creator::PlayerData>()
        .unwrap();
    assert!(player.saves().unwrap_err().contains("pas de dossier"));
    player_data::close(world).unwrap();
    let board = api.dashboard(30, 0).unwrap();
    assert_eq!(board["sessions"], 1, "{board}");
    assert_eq!(board["levels"][0]["name"], player_data::ONLINE_LEVEL);
    // La réponse vaut pour la partie suivante, en ligne comme en solo.
    assert!(!session(&[]).open_player(&dir.join("pc")));
    let _ = std::fs::remove_dir_all(&dir);
}

fn find_text(value: &serde_json::Value, id: &str) -> Option<String> {
    if value["id"] == id {
        return value["text"].as_str().map(str::to_owned);
    }
    match value {
        serde_json::Value::Array(a) => a.iter().find_map(|v| find_text(v, id)),
        serde_json::Value::Object(o) => o.values().find_map(|v| find_text(v, id)),
        _ => None,
    }
}
