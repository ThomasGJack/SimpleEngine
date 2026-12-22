//! Un inconnu ou un éditeur modifié parle directement à l'hôte : il n'écrit aucun fichier,
//! ne remplit pas la mémoire et n'empêche pas l'hôte de travailler.

#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use se_collab::{CollabEvent, CollabSession, PROTOCOL_VERSION, PeerKind};
use se_core::Engine;
use serde_json::{Value, json};

struct Host {
    engine: Engine,
    session: CollabSession,
    events: Vec<CollabEvent>,
}

impl Host {
    fn new() -> Self {
        Self {
            engine: Engine::new(20.0).unwrap(),
            session: CollabSession::host("127.0.0.1:0", "jeton", "hôte", PeerKind::Human).unwrap(),
            events: Vec::new(),
        }
    }

    fn connect(&self) -> TcpStream {
        let stream = TcpStream::connect(self.session.addr()).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_millis(20)))
            .unwrap();
        stream
    }

    /// Fait tourner l'hôte jusqu'à ce que `done` soit vrai (10 s au plus).
    fn pump_until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < Duration::from_secs(10), "{what}");
            let events = self
                .session
                .pump(&mut self.engine.world, &self.engine.registry);
            self.events.extend(events);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn admit(&mut self) -> TcpStream {
        let mut stream = self.connect();
        say(&mut stream, &hello("jeton", "Zoé"));
        self.pump_until("invité non admis", |h| h.session.peers().len() == 2);
        stream
    }
}

fn hello(token: &str, name: &str) -> Value {
    json!({"type": "hello", "protocol": PROTOCOL_VERSION, "token": token, "name": name, "kind": "human"})
}

fn say(stream: &mut TcpStream, msg: &Value) {
    stream.write_all(format!("{msg}\n").as_bytes()).unwrap();
}

/// L'hôte a coupé la connexion.
fn closed(stream: &mut TcpStream) -> bool {
    let mut buffer = [0; 4096];
    loop {
        match stream.read(&mut buffer) {
            Ok(0) => return true,
            Ok(_) => {}
            Err(e) => return !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut),
        }
    }
}

#[test]
fn a_modified_editor_cannot_write_files_on_the_host() {
    let mut host = Host::new();
    let mut guest = host.admit();
    let target = std::env::temp_dir().join(format!("se_collab_intrus_{}", std::process::id()));
    let write = json!({"type": "write_file", "path": target, "contents": {"text": "pirate"}});
    let create = json!({"type": "create_entity", "id": 1_u64 << 41, "components": {"Name": "ok"}});
    say(
        &mut guest,
        &json!({"type": "commands", "commands": [
            write,
            {"type": "batch", "label": "lot", "commands": [write, create]},
        ]}),
    );
    host.pump_until("lot non reçu", |h| {
        h.events
            .iter()
            .any(|e| matches!(e, CollabEvent::Applied { kind: "batch", .. }))
    });
    assert!(!target.exists(), "fichier écrit chez l'hôte");
    assert!(
        host.events
            .iter()
            .any(|e| matches!(e, CollabEvent::Error(m) if m.contains("écriture de fichier")))
    );
}

#[test]
fn a_modified_host_cannot_write_files_on_a_guest() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let target = std::env::temp_dir().join(format!("se_collab_hote_{}", std::process::id()));
    let write = json!({"type": "write_file", "path": target, "contents": {"text": "pirate"}});
    let host = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(stream.try_clone().unwrap())
            .read_line(&mut line)
            .unwrap();
        say(
            &mut stream,
            &json!({"type": "welcome", "peer": 1, "snapshot": [], "peers": []}),
        );
        say(
            &mut stream,
            &json!({"type": "apply", "origin": 0, "command": write}),
        );
        stream
    });
    let mut engine = Engine::new(20.0).unwrap();
    let mut guest = CollabSession::join(&addr, "jeton", "Zoé", PeerKind::Human).unwrap();
    let _stream = host.join().unwrap();
    let start = Instant::now();
    loop {
        let events = guest.pump(&mut engine.world, &engine.registry);
        if events
            .iter()
            .any(|e| matches!(e, CollabEvent::Error(m) if m.contains("écriture de fichier")))
        {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "refus non vu");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!target.exists(), "fichier écrit chez l'invité");
}

#[test]
fn strangers_are_cut_off() {
    let mut host = Host::new();
    // Une ligne sans fin, avant tout jeton.
    let mut endless = host.connect();
    endless
        .set_write_timeout(Some(Duration::from_millis(20)))
        .unwrap();
    let block = vec![b'a'; 32 << 10];
    host.pump_until("ligne sans fin", |_| {
        matches!(endless.write(&block), Err(e) if !matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut))
    });
    // Mauvais jeton, puis un nom à rallonge avec des retours à la ligne.
    let mut wrong = host.connect();
    say(&mut wrong, &hello("jetom", "Max"));
    host.pump_until("mauvais jeton accepté", |_| closed(&mut wrong));
    assert_eq!(host.session.peers().len(), 1);
    let mut long = host.connect();
    say(&mut long, &hello("jeton", &"é\n".repeat(5_000)));
    host.pump_until("invité non admis", |h| h.session.peers().len() == 2);
    assert_eq!(host.session.peers()[1].name, "é".repeat(40));
    // Beaucoup de connexions muettes : les places sont comptées, puis libérées.
    let mut silent: Vec<_> = (0..80).map(|_| host.connect()).collect();
    host.pump_until("connexions muettes gardées", |_| {
        silent.retain_mut(|s| !closed(s));
        silent.is_empty()
    });
    host.admit_after_flood();
}

impl Host {
    fn admit_after_flood(&mut self) {
        let mut stream = self.connect();
        say(&mut stream, &hello("jeton", "Léa"));
        self.pump_until("place non libérée", |h| {
            h.session.peers().iter().any(|p| p.name == "Léa")
        });
    }
}
