//! Phase 107 : un client modifié envoie n'importe quoi à un vrai serveur (messages JSON aux
//! valeurs absurdes, octets au hasard, entrées et voix abîmées) : le serveur tient, sa mémoire
//! ne grossit pas, et un joueur normal continue de jouer.
//!
//! Tirages fixes : un échec se rejoue à l'identique.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::time::{Duration, Instant};

use glam::Vec2;
use se_admin::SanctionKind;
use se_net::protocol::{InputFrame, KIND_VOICE_UP};
use se_net::{ClientOptions, ClientState, MoveInput, NetClient, ServerConfig};
use se_voice::UpFrame;
use serde_json::{Value, json};
use server::{GameServer, ServerSetup};

/// Générateur minuscule (xorshift), suffisant pour des tirages reproductibles.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn pick<T: Clone>(&mut self, items: &[T]) -> T {
        items[(self.next() % items.len() as u64) as usize].clone()
    }

    fn bytes(&mut self, max: u64) -> Vec<u8> {
        (0..self.next() % max).map(|_| self.next() as u8).collect()
    }
}

/// Remplace au hasard des nombres et des textes de `value`.
fn corrupt(value: &mut Value, rng: &mut Rng) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|v| corrupt(v, rng)),
        Value::Object(map) => map.values_mut().for_each(|v| corrupt(v, rng)),
        _ if rng.next().is_multiple_of(3) => {
            *value = rng.pick(&[
                json!(0),
                json!(-1),
                json!(1e30),
                json!(-3e38),
                json!(1e300),
                json!(u32::MAX),
                json!(u64::MAX),
                json!(i64::MIN),
                json!(null),
                json!(""),
                json!("/"),
                json!("/w Ana é\u{0}\n"),
                json!("x".repeat(3000)),
                json!([]),
                json!({}),
            ]);
        }
        _ => {}
    }
}

fn reliable(rng: &mut Rng) -> Vec<u8> {
    let pose = json!({ "position": [0.1, 0.2, 0.3], "orientation": [0.0, 0.0, 0.0, 1.0] });
    let target = rng.next() % 40;
    let mut message = rng.pick(&[
        json!({ "fire": { "seq": 1, "aim": [1.0, 0.0], "render_tick": 1.0 } }),
        json!({ "chat": { "text": "bonjour" } }),
        json!({ "chat": { "text": "/g salut" } }),
        json!({ "report": { "target": "Ana", "reason": "triche" } }),
        json!({ "admin": { "token": "faux", "command": "kick Ana" } }),
        json!({ "extension": { "kind": "xr_use", "payload": { "seq": 1 } } }),
        json!({ "extension": { "kind": "city_buy", "payload": { "slot": 1 } } }),
        json!({ "extension": { "kind": "inconnu", "payload": [1, 2] } }),
        json!({ "extension": { "kind": "action", "payload": {
            "seq": 1, "action": { "door": { "target": target, "open": true } } } } }),
        json!({ "extension": { "kind": "action", "payload": {
            "seq": 2, "action": { "take": { "target": target } } } } }),
        json!({ "extension": { "kind": "action", "payload": {
            "seq": 3, "action": { "grab": { "target": target } } } } }),
        json!({ "extension": { "kind": "action", "payload": { "seq": 4, "action": { "drop": {} } } } }),
        json!({ "extension": { "kind": "script", "payload": {
            "name": "acheter", "event": "acheter", "data": { "prix": -1 } } } }),
        json!({ "extension": { "kind": "race_respawn", "payload": {} } }),
        json!({ "extension": { "kind": "xr_rig", "payload": {
            "tick": 5, "head": pose, "hands": [pose, pose], "grip": [1.0, 0.0],
            "teleport": [1.0, 0.0, 1.0] } } }),
    ]);
    if !rng.next().is_multiple_of(4) {
        corrupt(&mut message, rng);
    }
    let mut bytes = message.to_string().into_bytes();
    if rng.next().is_multiple_of(8) {
        let cut = rng.next() as usize % bytes.len();
        bytes.truncate(cut);
        bytes.extend(rng.bytes(20));
    }
    bytes
}

fn unreliable(rng: &mut Rng) -> Vec<u8> {
    match rng.next() % 3 {
        0 => {
            let mut bytes = vec![KIND_VOICE_UP];
            bytes.extend(rng.bytes(400));
            bytes
        }
        1 => {
            let first_seq = rng.pick(&[0, 1, 500, u32::MAX - 1, u32::MAX]);
            let inputs = (0..rng.next() % 8)
                .map(|_| MoveInput {
                    horn: false,
                    x: rng.next() as i8,
                    y: rng.next() as i8,
                    buttons: rng.next() as u8,
                    turn: rng.next() as i8,
                })
                .collect();
            InputFrame { first_seq, inputs }.encode()
        }
        _ => rng.bytes(200),
    }
}

struct Match {
    game: GameServer,
    last: Instant,
}

impl Match {
    fn new(three_d: bool) -> Self {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        let config = ServerConfig {
            port: 0,
            scene: three_d.then(|| assets.join("scenes/village3d.sescene")),
            player_model: three_d.then(|| "models/personnage.glb".to_owned()),
            ..ServerConfig::default()
        };
        Self {
            game: GameServer::with_setup(&config, ServerSetup::default()).unwrap(),
            last: Instant::now(),
        }
    }

    fn join(&mut self, name: &str) -> NetClient {
        let port = self.game.net.local_addr().unwrap().port();
        let mut options = ClientOptions::new(([127, 0, 0, 1], port).into(), name);
        options.reconnect_for = Duration::ZERO;
        let mut client = NetClient::connect(options).unwrap();
        let end = Instant::now() + Duration::from_secs(10);
        while client.state() != &ClientState::Connected && Instant::now() < end {
            self.advance(&mut [&mut client], MoveInput::default());
        }
        assert_eq!(client.state(), &ClientState::Connected, "« {name} » entre");
        client
    }

    fn advance(&mut self, clients: &mut [&mut NetClient], input: MoveInput) {
        self.game.poll();
        let now = Instant::now();
        for client in clients {
            client.update(now - self.last, input);
        }
        self.last = now;
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn play(three_d: bool, seed: u64) {
    let mut rng = Rng(seed);
    let mut game = Match::new(three_d);
    let mut honest = game.join("Ana");
    let mut hostile = game.join("Pirate\n[admin]\u{202e}");
    for round in 0..1500 {
        // L'anti-triche finit par l'expulser : il revient sous un autre nom.
        if hostile.state() != &ClientState::Connected {
            hostile = game.join(&format!("Pirate {round}"));
        }
        for _ in 0..4 {
            hostile.send_raw(true, reliable(&mut rng));
            hostile.send_raw(false, unreliable(&mut rng));
        }
        let input = MoveInput {
            x: 1,
            ..MoveInput::default()
        };
        game.advance(&mut [&mut honest, &mut hostile], input);
    }
    assert_eq!(honest.state(), &ClientState::Connected);
    // Messages dont aucun module ne veut : oubliés.
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        game.advance(&mut [&mut honest], MoveInput::default());
    }
    assert!(game.game.net.drain_extensions().is_empty());
    let stats = game.game.net.viewer_stats(&game.game.engine.world);
    assert!(stats.iter().all(|v| !v.name.contains('\n')));
    let ana = stats.iter().find(|v| v.name == "Ana").unwrap();
    assert!(
        ana.position.is_finite() && ana.position != Vec2::ZERO,
        "Ana a marché normalement : {:?}",
        ana.position
    );
}

/// Un joueur modifié qui parle, tire et signale sans arrêt : ses voisins ne reçoivent rien de
/// plus qu'avec un joueur ordinaire.
#[test]
fn a_flood_does_not_reach_the_other_players() {
    let mut game = Match::new(false);
    let mut ana = game.join("Ana");
    let mut pirate = game.join("Pirate");
    let voice = |seq: u16| {
        let frame = UpFrame {
            seq,
            flags: 0,
            audio: vec![0; 40],
        };
        [vec![KIND_VOICE_UP], frame.encode()].concat()
    };
    let shot = json!({ "fire": {
        "seq": 1, "aim": [1.0, 1.0], "aim_height": null, "render_tick": -1e6 } })
    .to_string();
    let report = json!({ "report": { "target": "Ana", "reason": "x\n[admin] y" } }).to_string();
    let flood = |game: &mut Match, ana: &mut NetClient, pirate: &mut NetClient| {
        let start = Instant::now();
        let (mut heard, mut shots, mut seq) = (0, 0, 0u16);
        while start.elapsed() < Duration::from_secs(3) {
            for _ in 0..10 {
                seq = seq.wrapping_add(1);
                pirate.send_raw(false, voice(seq));
            }
            pirate.send_raw(true, shot.clone().into_bytes());
            pirate.send_raw(true, report.clone().into_bytes());
            game.advance(&mut [ana, pirate], MoveInput::default());
            heard += ana.drain_voice().len();
            shots += ana.drain_combat_events().len();
        }
        (heard, shots, start.elapsed().as_secs_f64())
    };
    let (heard, shots, seconds) = flood(&mut game, &mut ana, &mut pirate);
    assert!(heard > 50, "la voix passe : {heard} trames");
    let most = seconds * 60.0 + 30.0;
    assert!((heard as f64) < most, "{heard} trames en {seconds:.1} s");
    assert_eq!(shots, 0, "les tirs refusés ne regardent que le tireur");
    assert_eq!(game.game.admin.counters.reports, 5);
    assert_eq!(ana.state(), &ClientState::Connected);

    // Réduit au silence par un administrateur : son micro aussi.
    let mut sanctions = server::admin::lock(&game.game.admin.sanctions);
    sanctions
        .add(
            SanctionKind::Mute,
            "Pirate",
            None,
            "trop de bruit",
            "test",
            se_admin::now_unix(),
            None,
        )
        .unwrap();
    drop(sanctions);
    ana.drain_voice();
    game.advance(&mut [&mut ana, &mut pirate], MoveInput::default());
    if pirate.state() != &ClientState::Connected {
        pirate = game.join("Pirate");
    }
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        game.advance(&mut [&mut ana, &mut pirate], MoveInput::default());
    }
    ana.drain_voice();
    let (heard, _, _) = flood(&mut game, &mut ana, &mut pirate);
    assert_eq!(heard, 0, "un joueur muet ne parle pas non plus");
}

#[test]
fn hostile_client_on_a_2d_server() {
    play(false, 0x5E_0001);
}

#[test]
fn hostile_client_on_a_3d_server() {
    play(true, 0x5E_0002);
}
