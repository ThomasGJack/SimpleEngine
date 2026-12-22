//! Validation phase 58 (collaboration) : deux éditeurs invités et l'hôte modifient la même
//! scène en même temps (créations, déplacements des mêmes entités, suppressions, annulations).
//! Tous les mondes finissent identiques, et chaque éditeur a créé dans sa plage d'IDs.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use se_collab::{CollabEvent, CollabSession, ID_RANGE, PeerKind};
use se_command::{Command, CommandHistory, CommandSource, EntityId, world_snapshot};
use se_core::Engine;
use serde_json::json;

struct Editor {
    engine: Engine,
    history: CommandHistory,
    session: CollabSession,
    events: Vec<CollabEvent>,
}

impl Editor {
    fn edit(&mut self, f: impl FnOnce(&mut Engine, &mut CommandHistory)) {
        self.session.before_local(&mut self.engine.world);
        f(&mut self.engine, &mut self.history);
        self.session
            .after_local(&mut self.engine.world, &mut self.history);
    }

    fn exec(&mut self, command: Command) -> Option<EntityId> {
        let mut out = None;
        self.edit(|engine, history| {
            out = history
                .execute(
                    &mut engine.world,
                    &engine.registry,
                    CommandSource::Editor,
                    command,
                )
                .ok()
                .and_then(|o| o.entity);
        });
        out
    }

    fn pump(&mut self) {
        let events = self
            .session
            .pump(&mut self.engine.world, &self.engine.registry);
        self.events.extend(events);
    }

    fn snapshot(&mut self) -> String {
        let s = world_snapshot(&mut self.engine.world, &self.engine.registry).unwrap();
        serde_json::to_string(&s).unwrap()
    }
}

fn set_x(id: EntityId, x: f64) -> Command {
    Command::SetComponent {
        id,
        name: "Transform".into(),
        value: json!({"translation": [x, 0.0]}),
    }
}

fn create(name: &str, x: f64) -> Command {
    Command::CreateEntity {
        id: None,
        components: [
            ("Name".to_owned(), json!(name)),
            ("Transform".to_owned(), json!({"translation": [x, 0.0]})),
        ]
        .into_iter()
        .collect(),
        scene_order: None,
    }
}

fn settle(editors: &mut [&mut Editor]) {
    // Plusieurs tours : les messages traversent l'hôte puis reviennent. On
    // attend que toutes les scènes soient identiques (au moins 400 ms, au plus
    // 10 s) : une fenêtre fixe échoue quand la machine est chargée (CI, tests
    // en parallèle).
    let start = Instant::now();
    let min = start + Duration::from_millis(400);
    let max = start + Duration::from_secs(10);
    loop {
        for e in editors.iter_mut() {
            e.pump();
        }
        std::thread::sleep(Duration::from_millis(5));
        let now = Instant::now();
        if now >= max {
            return;
        }
        if now >= min {
            let snaps: Vec<String> = editors.iter_mut().map(|e| e.snapshot()).collect();
            if snaps.windows(2).all(|w| w[0] == w[1]) {
                return;
            }
        }
    }
}

#[test]
fn three_editors_converge_on_the_same_scene() {
    // Hôte : une scène de 5 entités.
    let mut host_engine = Engine::new(20.0).unwrap();
    let mut host_history = CommandHistory::default();
    for i in 0..5 {
        host_history
            .execute(
                &mut host_engine.world,
                &host_engine.registry,
                CommandSource::Editor,
                create(&format!("arbre{i}"), f64::from(i)),
            )
            .unwrap();
    }
    host_history.clear();
    let session = CollabSession::host("127.0.0.1:0", "secret", "Thomas", PeerKind::Human).unwrap();
    let addr = session.addr().to_string();
    let mut host = Editor {
        engine: host_engine,
        history: host_history,
        session,
        events: Vec::new(),
    };

    // Mauvais jeton : refusé avec une raison lisible.
    let refused = std::thread::scope(|s| {
        let h = s.spawn(|| CollabSession::join(&addr, "faux", "intrus", PeerKind::Human));
        let end = Instant::now() + Duration::from_secs(5);
        while !h.is_finished() && Instant::now() < end {
            host.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        h.join().unwrap()
    });
    assert!(refused.err().unwrap().to_string().contains("jeton"));

    let join = |name: &str, kind: PeerKind, host: &mut Editor| -> Editor {
        let session = std::thread::scope(|s| {
            let h = s.spawn(|| CollabSession::join(&addr, "secret", name, kind));
            while !h.is_finished() {
                host.pump();
                std::thread::sleep(Duration::from_millis(5));
            }
            h.join().unwrap().unwrap()
        });
        let mut e = Editor {
            engine: Engine::new(20.0).unwrap(),
            history: CommandHistory::default(),
            session,
            events: Vec::new(),
        };
        e.pump();
        e
    };
    let mut alice = join("Alice", PeerKind::Human, &mut host);
    let mut claude = join("Claude", PeerKind::Ai, &mut host);
    assert_eq!(alice.events[0], CollabEvent::Synced { entities: 5 });
    settle(&mut [&mut host, &mut alice, &mut claude]);
    assert_eq!(host.session.peers().len(), 3);
    assert_eq!(alice.session.peers().len(), 3);
    assert_eq!(claude.session.peers()[2].kind, PeerKind::Ai);
    let first = host.snapshot();
    assert_eq!(alice.snapshot(), first);
    assert_eq!(claude.snapshot(), first);

    // Rafales simultanées, sans attendre les autres entre deux modifications.
    for round in 0..20u32 {
        let r = f64::from(round);
        // Tous déplacent la même entité 1 (conflit : l'ordre de l'hôte décide).
        host.exec(set_x(EntityId(1), 100.0 + r));
        alice.exec(set_x(EntityId(1), 200.0 + r));
        claude.exec(set_x(EntityId(1), 300.0 + r));
        // Créations dans chaque plage.
        host.exec(create(&format!("h{round}"), r));
        let a = alice.exec(create(&format!("a{round}"), r)).unwrap();
        let c = claude.exec(create(&format!("c{round}"), r)).unwrap();
        assert!(a.0 > ID_RANGE && a.0 < 2 * ID_RANGE, "{a:?}");
        assert!(c.0 > 2 * ID_RANGE && c.0 < 3 * ID_RANGE, "{c:?}");
        // Alice déplace la création de Claude dès qu'elle la voit.
        if round % 3 == 0 {
            alice.pump();
            alice.exec(set_x(c, -r));
        }
        // Annulations.
        if round % 4 == 1 {
            alice.edit(|engine, history| {
                let _ = history.undo(&mut engine.world, &engine.registry, CommandSource::Editor);
            });
        }
        // Claude supprime une entité qu'Alice modifie en même temps (refus possible).
        if round == 7 {
            claude.exec(Command::DeleteEntity { id: EntityId(2) });
            alice.exec(set_x(EntityId(2), 42.0));
        }
        for e in [&mut host, &mut alice, &mut claude] {
            e.pump();
        }
    }
    settle(&mut [&mut host, &mut alice, &mut claude]);

    let reference = host.snapshot();
    assert_eq!(alice.snapshot(), reference, "Alice diverge");
    assert_eq!(claude.snapshot(), reference, "Claude diverge");
    let ids: Vec<u64> = world_snapshot(&mut host.engine.world, &host.engine.registry)
        .unwrap()
        .keys()
        .map(|id| id.0)
        .collect();
    assert!(!ids.contains(&2), "entité 2 supprimée partout");
    assert!(ids.len() > 50, "{} entités", ids.len());
    // L'hôte compte les modifications de chacun.
    let edits: Vec<u64> = host.session.peers().iter().map(|p| p.edits).collect();
    assert!(edits.iter().all(|n| *n >= 20), "{edits:?}");

    // Présence : la sélection d'Alice est vue par Claude.
    alice.session.set_selected(Some(EntityId(3)));
    settle(&mut [&mut host, &mut alice, &mut claude]);
    let seen = claude
        .session
        .peers()
        .iter()
        .find(|p| p.name == "Alice")
        .unwrap();
    assert_eq!(seen.selected, Some(EntityId(3)));

    // Départ : l'hôte le voit.
    drop(claude);
    settle(&mut [&mut host, &mut alice]);
    assert_eq!(host.session.peers().len(), 2);
    assert!(
        host.events
            .iter()
            .any(|e| matches!(e, CollabEvent::PeerLeft(p) if p.name == "Claude"))
    );
}

/// Un hôte (entités 1 à 3) et une invitée, Alice, déjà synchronisés.
fn host_and_alice() -> (Editor, Editor) {
    let session = CollabSession::host("127.0.0.1:0", "secret", "Thomas", PeerKind::Human).unwrap();
    let addr = session.addr().to_string();
    let mut host = Editor {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        session,
        events: Vec::new(),
    };
    for i in 0..3 {
        host.exec(create(&format!("arbre{i}"), f64::from(i)));
    }
    let session = std::thread::scope(|s| {
        let h = s.spawn(|| CollabSession::join(&addr, "secret", "Alice", PeerKind::Human));
        while !h.is_finished() {
            host.pump();
            std::thread::sleep(Duration::from_millis(5));
        }
        h.join().unwrap().unwrap()
    });
    let mut alice = Editor {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        session,
        events: Vec::new(),
    };
    settle(&mut [&mut host, &mut alice]);
    assert_eq!(alice.snapshot(), host.snapshot());
    // Active l'enregistrement des commandes locales.
    alice.edit(|_, _| {});
    host.events.clear();
    alice.events.clear();
    (host, alice)
}

/// Traite les messages d'un seul éditeur jusqu'à voir l'évènement attendu.
fn pump_until(editor: &mut Editor, what: &str, seen: impl Fn(&CollabEvent) -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !editor.events.iter().any(&seen) {
        assert!(Instant::now() < end, "{what} : {:?}", editor.events);
        editor.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Une création partie juste avant de recevoir un refus de l'hôte n'est pas perdue, même si
/// l'invitée continue de modifier la scène avant que l'hôte ne la relaie.
#[test]
fn a_refusal_does_not_lose_commands_still_in_flight() {
    let (mut host, mut alice) = host_and_alice();
    host.exec(Command::DeleteEntity { id: EntityId(2) });
    alice.exec(set_x(EntityId(2), 42.0));
    pump_until(&mut host, "refus chez l'hôte", |e| {
        matches!(e, CollabEvent::Rejected { .. })
    });
    let in_flight = alice.exec(create("en route", 8.0)).unwrap();
    pump_until(&mut alice, "scène de l'hôte reçue", |e| {
        matches!(e, CollabEvent::Resynced { .. })
    });
    alice.exec(create("ensuite", 9.0)).unwrap();
    settle(&mut [&mut host, &mut alice]);

    let reference = host.snapshot();
    assert!(reference.contains("en route") && reference.contains("ensuite"));
    assert_eq!(alice.snapshot(), reference, "création {in_flight:?} perdue");
}

/// Rejouer une de nos commandes dans l'ordre de l'hôte ne doit pas effacer la suivante.
#[test]
fn replaying_an_own_command_keeps_the_later_one() {
    let (mut host, mut alice) = host_and_alice();
    alice.exec(set_x(EntityId(1), 10.0));
    host.exec(set_x(EntityId(1), 50.0));
    pump_until(&mut alice, "commande de l'hôte reçue", |e| {
        matches!(e, CollabEvent::Applied { origin: 0, .. })
    });
    alice.exec(set_x(EntityId(1), 20.0));
    settle(&mut [&mut host, &mut alice]);

    let reference = host.snapshot();
    assert!(reference.contains("[20.0,0.0]"), "{reference}");
    assert_eq!(alice.snapshot(), reference);
}

/// Une commande d'Alice est refusée pendant que ses suivantes sont en route : les créations
/// qu'elle fait juste après le refus existent partout, et une création annulée nulle part.
#[test]
fn edits_in_flight_survive_a_refusal() {
    let mut host = Editor {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        session: CollabSession::host("127.0.0.1:0", "s", "Hôte", PeerKind::Human).unwrap(),
        events: Vec::new(),
    };
    host.exec(create("arbre", 0.0));
    let addr = host.session.addr().to_string();
    let session = std::thread::scope(|s| {
        let h = s.spawn(|| CollabSession::join(&addr, "s", "Alice", PeerKind::Human));
        while !h.is_finished() {
            host.pump();
            std::thread::sleep(Duration::from_millis(1));
        }
        h.join().unwrap().unwrap()
    });
    let mut alice = Editor {
        engine: Engine::new(20.0).unwrap(),
        history: CommandHistory::default(),
        session,
        events: Vec::new(),
    };
    alice.pump();
    for round in 0..12_u32 {
        let target = host.exec(create("éphémère", 0.0)).unwrap();
        settle(&mut [&mut host, &mut alice]);
        // Croisement : l'hôte supprime ce qu'Alice déplace, puis Alice continue.
        host.exec(Command::DeleteEntity { id: target });
        alice.exec(set_x(target, 1.0));
        alice.exec(create(&format!("avant{round}"), 1.0));
        host.pump();
        std::thread::sleep(Duration::from_micros(u64::from(round) * 50));
        alice.pump();
        alice.exec(create(&format!("après{round}"), 2.0));
        if round % 2 == 0 {
            alice.edit(|engine, history| {
                let _ = history.undo(&mut engine.world, &engine.registry, CommandSource::Editor);
            });
        }
        host.exec(set_x(EntityId(1), f64::from(round)));
        settle(&mut [&mut host, &mut alice]);
        assert_eq!(alice.snapshot(), host.snapshot(), "tour {round}");
        let scene = host.snapshot();
        assert!(scene.contains(&format!("avant{round}\"")), "tour {round}");
        assert_eq!(
            scene.contains(&format!("après{round}\"")),
            round % 2 == 1,
            "tour {round}"
        );
    }
    assert!(
        alice
            .events
            .iter()
            .any(|e| matches!(e, CollabEvent::Resynced { .. }))
    );
}
