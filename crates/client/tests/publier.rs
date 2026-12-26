//! Validation phase 214 par MCP, avec le vrai programme du jeu : « publie mon jeu en lien privé »
//! prépare tout, attend le oui, puis rend le lien ; un jeu cassé est arrêté avant l'envoi.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use se_command::CommandHistory;
use se_core::Engine;
use se_mcp::{McpLog, McpRequest, PublishDesk, RunState, ToolContent, ToolContext, handle_request};
use se_publish::{Desk, PageSheet};
use serde_json::{Value, json};

struct Session {
    dir: PathBuf,
    project: PathBuf,
    engine: Engine,
    history: CommandHistory,
    run: RunState,
    log: McpLog,
}

impl Drop for Session {
    fn drop(&mut self) {
        // Le service d'essai s'arrête avant que son dossier parte.
        self.engine.world.remove_resource::<PublishDesk>();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(from, to).unwrap();
}

impl Session {
    /// Un projet 2D, et une installation avec le vrai jeu et un faux moteur pour navigateur.
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se_publier_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runtime = dir.join("moteur/bin/runtime");
        let player = format!("client{}", std::env::consts::EXE_SUFFIX);
        copy(
            Path::new(env!("CARGO_BIN_EXE_client")),
            &runtime.join(player),
        );
        let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../page/web");
        for entry in std::fs::read_dir(web).unwrap().flatten() {
            copy(
                &entry.path(),
                &runtime.join("navigateur").join(entry.file_name()),
            );
        }
        for name in ["se_page.js", "se_page.wasm.gz"] {
            std::fs::write(runtime.join("navigateur").join(name), name).unwrap();
        }
        let created = se_starter::create_project("Mon Jeu", &dir, "plateforme-2d").unwrap();
        let mut engine = Engine::new(20.0).unwrap();
        let desk = Desk::new(&dir.join("utilisateur"), &dir.join("moteur"));
        engine.world.insert_resource(PublishDesk(desk));
        Self {
            dir,
            project: created.file,
            engine,
            history: CommandHistory::default(),
            run: RunState::default(),
            log: McpLog::default(),
        }
    }

    fn call(&mut self, tool: &str, args: Value) -> Result<Value, String> {
        let (request, rx) = McpRequest::new("ia", tool, args);
        let assets = self.project.with_file_name("assets");
        let mut ctx = ToolContext {
            engine: &mut self.engine,
            history: &mut self.history,
            run: &mut self.run,
            log: &mut self.log,
            assets_root: &assets,
            screenshot: None,
            asset_server: None,
        };
        handle_request(&mut ctx, request);
        rx.blocking_recv().unwrap().map(|content| {
            let answer = content.into_iter().find_map(|c| match c {
                ToolContent::Json(value) => Some(value),
                ToolContent::Text(text) => serde_json::from_str(&text).ok(),
                ToolContent::Png(_) => None,
            });
            answer.unwrap()
        })
    }

    /// Attend la fin de l'étape `step`.
    fn after(&mut self, step: &str) -> Value {
        let end = Instant::now() + Duration::from_secs(120);
        loop {
            let status = self.call("publish_status", json!({})).unwrap();
            if status["step"] != step {
                return status;
            }
            assert!(Instant::now() < end, "toujours « {step} »");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn prepare(&mut self) -> Value {
        self.call("publish_prepare", json!({ "visibility": "private" }))
            .unwrap();
        self.after("checking")
    }
}

fn blockers(status: &Value) -> Vec<(String, String)> {
    let issues = status["plan"]["check"]["issues"].as_array().unwrap().iter();
    issues
        .filter(|i| i["blocking"] == true)
        .map(|i| (i["rule"].as_str().unwrap().to_owned(), i.to_string()))
        .collect()
}

#[test]
fn an_ai_prepares_everything_and_waits_for_the_yes() {
    let mut s = Session::new("oui");
    let page = s
        .call(
            "publish_page",
            json!({ "description": "Attrape les pièces." }),
        )
        .unwrap();
    assert_eq!(
        (page["title"].as_str(), page["age"].as_u64()),
        (Some("Mon Jeu"), Some(3))
    );
    assert!(page["keys"].to_string().contains("Sauter"), "{page}");

    let status = s.prepare();
    assert_eq!(status["step"], "waiting", "{status}");
    assert_eq!(
        (&status["ready"], &status["plan"]["check"]["started"]),
        (&json!(true), &json!(true)),
        "{status}"
    );
    let request = json!({ "request": status["plan"]["id"] });

    // Sans oui, rien ne part. Dans l'éditeur, même « confirm » ne remplace pas la personne.
    let e = s.call("publish_game", request.clone()).unwrap_err();
    assert!(
        e.contains("confirmation requise") && e.contains("Mon Jeu"),
        "{e}"
    );
    let yes = json!({ "request": status["plan"]["id"], "confirm": true });
    let desk = s.engine.world.resource::<PublishDesk>().0.clone();
    assert!(PageSheet::open(&s.project).unwrap().published.is_none());

    let e = s
        .call(
            "publish_game",
            json!({ "request": "autre", "confirm": true }),
        )
        .unwrap_err();
    assert!(e.contains("préparé de nouveau"), "{e}");
    s.call("publish_game", yes).unwrap();
    let status = s.after("sending");
    assert_eq!(status["step"], "done", "{status}");
    let link = status["game"]["link"].as_str().unwrap().to_owned();
    assert!(
        link.starts_with("http://127.0.0.1:") && link.contains("/p/"),
        "{link}"
    );

    // Republier garde le lien.
    let status = s.prepare();
    assert_eq!(status["plan"]["update"], true);
    s.call(
        "publish_game",
        json!({ "request": status["plan"]["id"], "confirm": true }),
    )
    .unwrap();
    let status = s.after("sending");
    assert_eq!(
        (status["game"]["link"].as_str(), &status["game"]["live"]),
        (Some(link.as_str()), &json!(2))
    );

    let e = s
        .call("publish_version", json!({ "version": 1 }))
        .unwrap_err();
    assert!(e.contains("confirmation requise"), "{e}");
    let back = s
        .call("publish_version", json!({ "version": 1, "confirm": true }))
        .unwrap();
    assert_eq!(back["live"], 1);

    // Une fenêtre est ouverte : la réponse n'appartient plus qu'à elle.
    desk.ask_in_window();
    let status = s.prepare();
    let yes = json!({ "request": status["plan"]["id"], "confirm": true });
    let e = s.call("publish_game", yes).unwrap_err();
    assert!(e.contains("rien n'est parti"), "{e}");
    let e = s
        .call(
            "publish_visibility",
            json!({ "visibility": "public", "confirm": true }),
        )
        .unwrap_err();
    assert!(e.contains("rien n'a changé"), "{e}");

    s.call("publish_remove", json!({ "confirm": true }))
        .unwrap();
    assert!(PageSheet::open(&s.project).unwrap().published.is_none());
}

#[test]
fn a_broken_game_is_stopped_with_its_cause() {
    let mut s = Session::new("casse");
    let assets = s.project.with_file_name("assets");
    // Un script qui plante au premier instant.
    let script = assets.join("scripts/heros.luau");
    let good = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, format!("error(\"aïe\")\n{good}")).unwrap();
    let status = s.prepare();
    let found = blockers(&status);
    assert!(
        found.iter().any(|(rule, text)| rule == "script"
            && text.contains("heros.luau")
            && text.contains("aïe")),
        "{status}"
    );
    let yes = json!({ "request": status["plan"]["id"], "confirm": true });
    let e = s.call("publish_game", yes).unwrap_err();
    assert!(e.contains("le jeu ne part pas") && e.contains("aïe"), "{e}");
    std::fs::write(&script, good).unwrap();

    // Une image effacée.
    let name = "plateforme.png";
    std::fs::remove_file(assets.join("images").join(name)).unwrap();
    let status = s.prepare();
    let found = blockers(&status);
    assert!(
        found
            .iter()
            .any(|(rule, text)| rule == "file" && text.contains(name)),
        "{name} : {status}"
    );

    // Plus de scène de départ.
    let project = std::fs::read_to_string(&s.project).unwrap();
    std::fs::write(&s.project, project.replace(".sescene", "-perdue.sescene")).unwrap();
    let status = s.prepare();
    assert!(
        blockers(&status).iter().any(|(rule, _)| rule == "scene"),
        "{status}"
    );
    assert_eq!(status["ready"], false);
}
