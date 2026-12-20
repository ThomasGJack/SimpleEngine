//! Validation phase 58 (édition à plusieurs dans l'éditeur) : un éditeur héberge, un humain
//! et une IA (par les outils MCP de leur éditeur) rejoignent et modifient la même scène en
//! même temps. Les trois scènes finissent identiques, la présence est visible.
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;
use std::time::{Duration, Instant};

use editor::state::EditorState;
use se_command::{EntityId, world_snapshot};
use serde_json::{Value, json};

fn editor(tag: &str) -> (EditorState, PathBuf) {
    let dir = std::env::temp_dir().join(format!("se_collab_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    (
        EditorState::new(dir.join("assets"), dir.join("mcp.toml")).unwrap(),
        dir,
    )
}

fn tool(s: &mut EditorState, name: &str, args: Value) -> String {
    let out = s
        .run_tool(name, args)
        .unwrap_or_else(|e| panic!("{name} : {e}"));
    match out.first() {
        Some(se_mcp::ToolContent::Text(t)) => t.clone(),
        _ => String::new(),
    }
}

/// Fait tourner les éditeurs invités jusqu'à ce que `until` soit vrai (10 s au plus).
fn frames(
    what: &str,
    editors: &mut [&mut EditorState],
    mut until: impl FnMut(&mut [&mut EditorState]) -> bool,
) {
    let start = Instant::now();
    loop {
        for e in editors.iter_mut() {
            e.update(Duration::from_millis(16));
        }
        if until(editors) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "délai dépassé : {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn peers(s: &EditorState) -> usize {
    s.collab_status()["peers"].as_array().map_or(0, Vec::len)
}

/// L'hôte tourne dans son propre fil (comme un autre éditeur sur une autre machine) : il
/// fait ses images en continu et exécute les actions qu'on lui envoie.
type Job = Box<dyn FnOnce(&mut EditorState) + Send>;

struct Host {
    jobs: std::sync::mpsc::Sender<Job>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Host {
    fn start() -> Self {
        let (jobs, rx) = std::sync::mpsc::channel::<Job>();
        let thread = std::thread::spawn(move || {
            let (mut s, dir) = editor("hote");
            loop {
                match rx.recv_timeout(Duration::from_millis(5)) {
                    Ok(job) => job(&mut s),
                    Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                }
                s.update(Duration::from_millis(16));
            }
            let _ = std::fs::remove_dir_all(dir);
        });
        Self {
            jobs,
            thread: Some(thread),
        }
    }

    fn run<R: Send + 'static>(&self, f: impl FnOnce(&mut EditorState) -> R + Send + 'static) -> R {
        let (tx, rx) = std::sync::mpsc::channel();
        self.jobs
            .send(Box::new(move |s| {
                let _ = tx.send(f(s));
            }))
            .unwrap();
        rx.recv().unwrap()
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let (tx, _) = std::sync::mpsc::channel();
        self.jobs = tx;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn snapshot(s: &mut EditorState) -> String {
    serde_json::to_string(&world_snapshot(&mut s.engine.world, &s.engine.registry).unwrap())
        .unwrap()
}

fn entity_id(text: &str) -> EntityId {
    let digits: String = text
        .split(|c: char| !c.is_ascii_digit())
        .find(|p| !p.is_empty())
        .unwrap()
        .to_owned();
    EntityId(digits.parse().unwrap())
}

#[test]
fn two_editors_and_an_ai_edit_the_same_scene() {
    let host = Host::start();
    let caisse = host.run(|s| {
        s.create_entity("caisse", [0.0, 0.0]);
        s.selected.unwrap()
    });
    // L'hôte ouvre la session par l'outil MCP de son éditeur.
    let status: Value = serde_json::from_str(
        &host.run(|s| tool(s, "collab_host", json!({ "port": 0, "name": "Thomas" }))),
    )
    .unwrap();
    let address = status["address"].as_str().unwrap().to_owned();
    let token = status["token"].as_str().unwrap().to_owned();

    // Un humain rejoint par la fonction de la fenêtre Collaboration, une IA par MCP.
    let (mut alice, d2) = editor("alice");
    alice
        .collab_join(&address, &token, "Alice", se_collab::PeerKind::Human)
        .unwrap();
    let (mut ia, d3) = editor("ia");
    // L'IA avait déjà une scène ouverte : elle est remplacée par celle de l'hôte, et ses
    // créations partent quand même dans sa propre plage d'IDs.
    ia.create_entity("brouillon", [0.0, 0.0]);
    ia.create_entity("brouillon2", [1.0, 0.0]);
    tool(
        &mut ia,
        "collab_join",
        json!({ "address": address, "token": token, "name": "Claude", "kind": "ai" }),
    );
    // Mauvais jeton : refus lisible.
    let (mut intrus, d4) = editor("intrus");
    let err = intrus
        .collab_join(&address, "faux", "X", se_collab::PeerKind::Human)
        .unwrap_err();
    assert!(err.contains("jeton"), "{err}");

    frames(
        "trois éditeurs connectés",
        &mut [&mut alice, &mut ia],
        |e| e.iter().all(|s| peers(s) == 3),
    );
    let reference = host.run(snapshot);
    assert_eq!(snapshot(&mut alice), reference, "scène de l'hôte reçue");

    // Modifications simultanées : Alice déplace la caisse, l'IA crée une entité et
    // renomme la caisse, l'hôte crée un rocher.
    alice.selected = Some(caisse);
    tool(
        &mut alice,
        "set_component",
        json!({ "id": caisse.0, "name": "Transform", "value": { "translation": [5.0, 1.0] } }),
    );
    let created = tool(
        &mut ia,
        "create_entity",
        json!({ "components": { "Name": "arbre_ia", "Transform": { "translation": [2.0, 2.0] } } }),
    );
    let arbre = entity_id(&created);
    assert!(
        arbre.0 > se_collab::ID_RANGE,
        "l'IA crée dans sa plage d'IDs : {arbre}"
    );
    tool(
        &mut ia,
        "set_component",
        json!({ "id": caisse.0, "name": "Name", "value": "caisse_ia" }),
    );
    host.run(|s| s.create_entity("rocher", [-3.0, 0.0]));

    let mut last = String::new();
    frames("scènes identiques", &mut [&mut alice, &mut ia], |e| {
        let reference = host.run(snapshot);
        let same = reference.contains("arbre_ia")
            && reference.contains("caisse_ia")
            && reference.contains("rocher")
            && reference.contains('5')
            && e.iter_mut().all(|s| snapshot(s) == reference);
        last = reference;
        same
    });
    assert!(last.contains("arbre_ia"));

    // Présence : l'hôte voit qu'Alice a sélectionné la caisse.
    let watchers = host.run(move |s| s.collab_watchers(caisse));
    assert_eq!(watchers, vec!["Alice".to_owned()]);

    // Annulation chez l'IA : seule sa dernière modification (le nom) est annulée.
    ia.undo();
    frames("annulation propagée", &mut [&mut alice, &mut ia], |e| {
        let reference = host.run(snapshot);
        !reference.contains("caisse_ia")
            && reference.contains("arbre_ia")
            && e.iter_mut().all(|s| snapshot(s) == reference)
    });

    // Départ : l'IA quitte, les autres le voient.
    assert_eq!(
        tool(&mut ia, "collab_leave", json!({})),
        "session de collaboration quittée"
    );
    frames("départ de l'IA", &mut [&mut alice], |e| peers(e[0]) == 2);
    assert_eq!(host.run(|s| peers(s)), 2);
    drop(host);
    for d in [d2, d3, d4] {
        let _ = std::fs::remove_dir_all(d);
    }
}
