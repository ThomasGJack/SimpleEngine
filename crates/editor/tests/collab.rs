//! Validation phase 58 (édition à plusieurs dans l'éditeur) : un éditeur héberge, un humain
//! et une IA (par les outils MCP de leur éditeur) rejoignent et modifient la même scène en
//! même temps. Les trois scènes finissent identiques, la présence est visible.
#![allow(clippy::unwrap_used)]

#[path = "commun/hasard.rs"]
mod hasard;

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
        Self::named("hote")
    }

    fn named(tag: &'static str) -> Self {
        let (jobs, rx) = std::sync::mpsc::channel::<Job>();
        let thread = std::thread::spawn(move || {
            let (mut s, dir) = editor(tag);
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

/// Essayer le jeu pendant que les autres modifient la scène : à l'arrêt, leur travail est là,
/// la partie n'a rien laissé chez eux, et la scène de l'hôte est à enregistrer.
#[test]
fn playing_never_loses_the_work_of_the_others() {
    let host = Host::start();
    let caisse = host.run(|s| {
        s.create_entity("caisse", [0.0, 0.0]);
        s.save_scene();
        assert!(!s.has_unsaved_changes());
        s.selected.unwrap()
    });
    let status: Value = serde_json::from_str(
        &host.run(|s| tool(s, "collab_host", json!({ "port": 0, "name": "Thomas" }))),
    )
    .unwrap();
    let address = status["address"].as_str().unwrap().to_owned();
    let token = status["token"].as_str().unwrap().to_owned();
    let (mut alice, dir) = editor("alice_joue");
    alice
        .collab_join(&address, &token, "Alice", se_collab::PeerKind::Human)
        .unwrap();
    frames("connectés", &mut [&mut alice], |e| peers(e[0]) == 2);

    let place = move |s: &mut EditorState, x: f32| {
        tool(
            s,
            "set_component",
            json!({ "id": caisse.0, "name": "Transform", "value": { "translation": [x, 1.0] } }),
        );
    };
    let same = |what: &str, alice: &mut EditorState, text: &str| {
        frames(what, &mut [alice], |e| {
            let reference = host.run(snapshot);
            reference.contains(text) && snapshot(e[0]) == reference
        });
    };
    // Chacun joue pendant que l'autre travaille.
    host.run(|s| s.play());
    place(&mut alice, 7.0);
    alice.create_entity("arbre", [2.0, 2.0]);
    host.run(move |s| place(s, -50.0));
    for _ in 0..40 {
        alice.update(Duration::from_millis(16));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        snapshot(&mut alice).contains("[7.0,1.0]"),
        "la partie de l'hôte ne change rien chez Alice"
    );
    assert!(!host.run(snapshot).contains("arbre"), "l'hôte joue encore");
    host.run(|s| s.stop());
    same("arrêt de l'hôte", &mut alice, "arbre");
    assert!(snapshot(&mut alice).contains("[7.0,1.0]"));
    assert!(host.run(|s| s.has_unsaved_changes()));

    alice.play();
    host.run(move |s| place(s, 3.0));
    host.run(|s| s.create_entity("rocher", [0.0, 0.0]));
    alice.create_entity("éphémère", [0.0, 0.0]);
    for _ in 0..40 {
        alice.update(Duration::from_millis(16));
        std::thread::sleep(Duration::from_millis(5));
    }
    alice.stop();
    same("arrêt d'Alice", &mut alice, "rocher");
    assert!(!snapshot(&mut alice).contains("éphémère"));
    // Et le travail reprend.
    alice.create_entity("banc", [0.0, 0.0]);
    same("après la partie", &mut alice, "banc");
    drop(host);
    let _ = std::fs::remove_dir_all(dir);
}

/// Trois éditeurs modifient, annulent, jouent et arrêtent au hasard en même temps : quand tout
/// se calme, ils ont la même scène.
/// Une sauvegarde automatique remplace toute la scène sans passer par les commandes : jamais
/// pendant une session. Ouvrir une autre scène quitte la session et laisse la leur aux autres.
#[test]
fn a_shared_scene_is_never_swapped_behind_the_others() {
    let editors = pair(0);
    editors[1].run(|s| {
        s.autosave_now();
        tool(
            s,
            "create_entity",
            json!({ "components": { "Name": "après" } }),
        );
        let before = snapshot(s);
        let refused = s.run_tool("restore_autosave", json!({})).unwrap_err();
        assert!(refused.contains("collab_leave"), "{refused}");
        assert_eq!(snapshot(s), before);
    });
    assert_eq!(difference(&editors), Vec::<String>::new());
    let shared = editors[0].run(snapshot);
    editors[1].run(|s| {
        assert!(s.collab_leave());
        tool(s, "restore_autosave", json!({}));
        assert!(!snapshot(s).contains("après"));
    });
    assert_eq!(editors[0].run(snapshot), shared);
    editors[0].run(|s| {
        s.new_scene();
        assert!(!s.collab_leave(), "la session s'arrête avec la scène");
    });
}

#[test]
fn random_edits_of_three_editors_end_the_same() {
    for seed in hasard::seeds(8) {
        let host = Host::named("trio_hote");
        let (address, token) = host.run(move |s| {
            let mut rng = hasard::Rng(seed * 77 + 5);
            for _ in 0..6 {
                hasard::edit(s, &mut rng);
            }
            s.collab_host(0, false, "hôte").unwrap();
            let status = s.collab_status();
            let text = |k: &str| status[k].as_str().unwrap().to_owned();
            (text("address"), text("token"))
        });
        let editors = [host, Host::named("trio_alice"), Host::named("trio_ia")];
        for guest in &editors[1..] {
            let (address, token) = (address.clone(), token.clone());
            guest
                .run(move |s| s.collab_join(&address, &token, "x", se_collab::PeerKind::Human))
                .unwrap();
        }
        let mut rngs = [1, 2, 3].map(|k| hasard::Rng(seed * 1000 + k));
        for _ in 0..80 {
            for (editor, rng) in editors.iter().zip(&mut rngs) {
                let action = rng.below(20);
                let mut own = hasard::Rng(rng.below(1 << 30) as u64 + 1);
                editor.run(move |s| match action {
                    0 | 1 => s.undo(),
                    2 => s.redo(),
                    3 => s.play(),
                    4 | 5 => s.stop(),
                    _ => {
                        hasard::edit(s, &mut own);
                    }
                });
            }
        }
        for editor in &editors {
            editor.run(|s| s.stop());
        }
        let start = Instant::now();
        loop {
            let shots: Vec<Value> = editors.iter().map(|e| e.run(hasard::shot)).collect();
            // La place d'un enfant est recalculée depuis son parent : un arrondi près.
            let same = |a: &Value, b: &Value| {
                let mut found = Vec::new();
                hasard::gaps_beyond(a, b, 1e-4, "", &mut found);
                found.is_empty()
            };
            if same(&shots[0], &shots[1]) && same(&shots[0], &shots[2]) {
                // Encore la même après un instant : rien n'était en route.
                std::thread::sleep(Duration::from_millis(60));
                if editors
                    .iter()
                    .all(|e| same(&e.run(hasard::shot), &shots[0]))
                {
                    break;
                }
            }
            if start.elapsed() > Duration::from_secs(5) {
                for k in 1..3 {
                    let mut found = Vec::new();
                    hasard::gaps(&shots[0], &shots[k], "", &mut found);
                    println!("éditeur {k} : {}", found.join("\n"));
                    // L'objet fautif et ses parents, chez l'hôte puis chez l'invité.
                    let mut id = found
                        .first()
                        .and_then(|g| g.split('/').nth(1)?.split(' ').next())
                        .map(str::to_owned);
                    while let Some(at) = id {
                        println!("  {at}\n    {}\n    {}", shots[0][&at], shots[k][&at]);
                        id = shots[0][&at]["Parent"]["id"]
                            .as_u64()
                            .map(|n| n.to_string());
                    }
                }
                panic!("graine {seed} : scènes différentes");
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// Outils qui changent de scène ou de projet : la session s'arrête avec eux.
const LEAVES: &[&str] = &[
    "collab_leave",
    "create_project",
    "create_scene",
    "load_scene",
    "new_scene",
    "open_example",
    "open_project",
    "tutorial_start",
];

/// Une hôte et une invitée qui partagent une petite scène.
fn pair(part: usize) -> [Host; 2] {
    const NAMES: [[&str; 2]; 4] = [
        ["outils_hote1", "outils_ia1"],
        ["outils_hote2", "outils_ia2"],
        ["outils_hote3", "outils_ia3"],
        ["outils_hote4", "outils_ia4"],
    ];
    let host = Host::named(NAMES[part][0]);
    let (address, token) = host.run(|s| {
        for k in 1..=4 {
            let place = json!({ "translation": [f64::from(k), 1.0, 0.0] });
            let mut parts = json!({ "Name": "essai", "Transform3d": place,
                "Model3d": { "model": "@cube" } });
            if k == 4 {
                parts["Parent"] = json!({ "id": 1 });
            }
            tool(s, "create_entity", json!({ "components": parts }));
        }
        s.collab_host(0, false, "hôte").unwrap();
        let status = s.collab_status();
        let text = |k: &str| status[k].as_str().unwrap().to_owned();
        (text("address"), text("token"))
    });
    let guest = Host::named(NAMES[part][1]);
    guest
        .run(move |s| s.collab_join(&address, &token, "ia", se_collab::PeerKind::Ai))
        .unwrap();
    [host, guest]
}

/// Écarts entre les deux scènes une fois le calme revenu.
fn difference(pair: &[Host; 2]) -> Vec<String> {
    let start = Instant::now();
    let mut calm = 0;
    loop {
        let shots = [pair[0].run(hasard::shot), pair[1].run(hasard::shot)];
        let mut found = Vec::new();
        hasard::gaps_beyond(&shots[0], &shots[1], 1e-4, "", &mut found);
        calm = if found.is_empty() { calm + 1 } else { 0 };
        if calm == 3 || start.elapsed() > Duration::from_secs(2) {
            return found;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Chaque outil de l'IA, appelé dans une scène partagée puis annulé, laisse la même scène à
/// tout le monde. `SE_OUTIL=<nom>` limite à un outil.
fn reach(part: usize) {
    let only = std::env::var("SE_OUTIL").ok();
    let mut editors = pair(part);
    let tools = editors[0].run(|s| se_mcp::all_tools(&s.engine.world));
    let mut problems = Vec::new();
    for tool in tools.into_iter().skip(part).step_by(4) {
        let name = tool.name;
        if hasard::SKIPPED.contains(&name)
            || LEAVES.contains(&name)
            || tool.permission == se_mcp::Permission::Read
            || only.as_ref().is_some_and(|o| o != name)
        {
            continue;
        }
        let start = Instant::now();
        for seed in hasard::seeds(6) {
            if only.is_none() && start.elapsed().as_secs_f32() > 0.5 {
                break;
            }
            // L'hôte et l'invitée essaient chacune leur tour.
            let who = usize::try_from(seed % 2).unwrap();
            let schema = tool.schema.clone();
            let (changed, steps, args) = editors[who].run(move |s| {
                let mut rng = hasard::Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
                let ids: Vec<u64> = se_command::existing_ids(&mut s.engine.world)
                    .iter()
                    .map(|id| id.0)
                    .collect();
                let args = hasard::arguments(&schema, &ids, &mut rng);
                let (before, steps) = (hasard::shot(s), s.history.undo_len());
                let _ = s.run_tool(name, args.clone());
                s.stop();
                let steps = s.history.undo_len().saturating_sub(steps);
                (hasard::shot(s) != before, steps, args)
            });
            if !changed {
                continue;
            }
            let mut gaps = difference(&editors);
            let mut when = "après l'appel";
            if gaps.is_empty() {
                editors[who].run(move |s| (0..steps).for_each(|_| s.undo()));
                gaps = difference(&editors);
                when = "après l'annulation";
            }
            if !gaps.is_empty() {
                let gaps = gaps.join("\n    ").chars().take(600).collect::<String>();
                let args = args.to_string().chars().take(300).collect::<String>();
                problems.push(format!("{name} {when}, graine {seed}, {args}\n    {gaps}"));
                editors = pair(part);
                break;
            }
        }
    }
    assert!(
        problems.is_empty(),
        "{} outil(s)\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn every_tool_reaches_the_other_editor_1() {
    reach(0);
}

#[test]
fn every_tool_reaches_the_other_editor_2() {
    reach(1);
}

#[test]
fn every_tool_reaches_the_other_editor_3() {
    reach(2);
}

#[test]
fn every_tool_reaches_the_other_editor_4() {
    reach(3);
}
