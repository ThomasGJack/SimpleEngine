//! Validation de la phase 8 : deux clients sur le même serveur se voient bouger de façon
//! fluide avec 100 ms de latence simulée (dans chaque sens) ; un client avec une mauvaise
//! version de protocole reçoit un message clair.
//!
//! Vrais sockets UDP sur 127.0.0.1, en temps réel.

#![allow(clippy::unwrap_used)]

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use glam::Vec2;
use se_ecs::{ComponentRegistry, Transform};
use se_net::{
    ClientOptions, ClientState, LagSettings, MoveInput, NetClient, NetId, NetServer,
    PROTOCOL_VERSION, ReplicationRegistry, ServerConfig, ServerEvent,
};

const SPEED: f32 = 4.0;

struct Harness {
    server: NetServer,
    world: World,
    registry: ComponentRegistry,
    step: Duration,
    accumulator: Duration,
    last: Instant,
}

impl Harness {
    fn new() -> Self {
        let config = ServerConfig {
            bind: [127, 0, 0, 1].into(),
            port: 0,
            player_speed: SPEED,
            ..ServerConfig::default()
        };
        let server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
        Self {
            server,
            world: World::new(),
            registry: ComponentRegistry::with_base_components(),
            step: Duration::from_millis(50),
            accumulator: Duration::ZERO,
            last: Instant::now(),
        }
    }

    fn addr(&self) -> SocketAddr {
        self.server.local_addr().unwrap()
    }

    /// Une image (~8 ms) : serveur à 20 Hz, clients à chaque image. Renvoie `dt`.
    fn frame(&mut self, clients: &mut [(&mut NetClient, MoveInput)]) -> Duration {
        std::thread::sleep(Duration::from_millis(8));
        let now = Instant::now();
        let dt = now - self.last;
        self.last = now;
        self.server.receive(dt, &mut self.world);
        self.accumulator += dt;
        while self.accumulator >= self.step {
            self.accumulator -= self.step;
            self.server
                .apply_inputs(&mut self.world, self.step.as_secs_f32());
            self.server.send(&mut self.world, &self.registry);
        }
        for (client, input) in clients.iter_mut() {
            client.update(dt, *input);
        }
        dt
    }

    fn server_position(&mut self, net_id: u32) -> Option<Vec2> {
        let mut query = self.world.query::<(&NetId, &Transform)>();
        query
            .iter(&self.world)
            .find(|(id, _)| id.0 == net_id)
            .map(|(_, t)| t.translation)
    }
}

fn lagged(addr: SocketAddr, name: &str) -> NetClient {
    let mut options = ClientOptions::new(addr, name);
    options.lag = LagSettings {
        latency: Duration::from_millis(100),
        jitter: Duration::ZERO,
        loss: 0.0,
    };
    NetClient::connect(options).unwrap()
}

#[test]
fn two_clients_see_each_other_move_smoothly_with_100ms_latency() {
    let mut h = Harness::new();
    let addr = h.addr();
    let mut a = lagged(addr, "Alice");
    let mut b = lagged(addr, "Bob");
    let still = MoveInput::default();

    // Connexion + handshake, puis attente des positions initiales.
    let start = Instant::now();
    loop {
        h.frame(&mut [(&mut a, still), (&mut b, still)]);
        let ready = [&a, &b].iter().all(|c| {
            c.state() == &ClientState::Connected
                && c.entities().len() == 2
                && c.display_transform(c.player().unwrap()).is_some()
        });
        if ready && start.elapsed() > Duration::from_millis(800) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "connexion trop lente : {:?} / {:?}",
            a.state(),
            b.state()
        );
    }
    let events = h.server.drain_events();
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, ServerEvent::PlayerJoined { .. }))
            .count(),
        2
    );
    let (id_a, id_b) = (a.player().unwrap(), b.player().unwrap());
    assert_ne!(id_a, id_b);
    assert_ne!(a.session_token(), b.session_token());

    // Alice va à droite 1,5 s puis vers le haut 1 s, puis s'arrête ; Bob va à gauche.
    let a_start = a.display_transform(id_a).unwrap().translation;
    let move_start = Instant::now();
    let mut b_view_of_a: Vec<(f32, Duration, Vec2)> = Vec::new();
    let mut a_view_of_b: Vec<(f32, Duration, Vec2)> = Vec::new();
    let mut lag_samples = Vec::new();
    let mut a_moved_at = None;
    while move_start.elapsed() < Duration::from_millis(3200) {
        let t = move_start.elapsed().as_secs_f32();
        let input_a = if t < 1.5 {
            MoveInput::new(1, 0)
        } else if t < 2.5 {
            MoveInput::new(0, 1)
        } else {
            still
        };
        let input_b = if t < 2.5 {
            MoveInput::new(-1, 0)
        } else {
            still
        };
        let dt = h.frame(&mut [(&mut a, input_a), (&mut b, input_b)]);
        let a_self = a.display_transform(id_a).unwrap().translation;
        if a_moved_at.is_none() && (a_self - a_start).length() > 0.01 {
            a_moved_at = Some(move_start.elapsed());
        }
        let seen_a = b.display_transform(id_a).unwrap().translation;
        let seen_b = a.display_transform(id_b).unwrap().translation;
        b_view_of_a.push((t, dt, seen_a));
        a_view_of_b.push((t, dt, seen_b));
        if (0.8..1.4).contains(&t) {
            let truth = h.server_position(id_a).unwrap();
            lag_samples.push((truth - seen_a).length());
        }
    }

    // 1. Prédiction : Alice voit son personnage bouger avant que le serveur ait pu recevoir
    //    l'entrée (100 ms de trajet aller).
    let moved = a_moved_at.expect("Alice n'a jamais bougé");
    assert!(
        moved < Duration::from_millis(90),
        "prédiction trop lente : {moved:?}"
    );

    // 2. Fluidité vue par l'autre client : vitesse affichée jamais aberrante (pas de saut)
    //    et presque aucune image figée pendant le mouvement établi.
    for (name, samples, window) in [
        ("Bob voit Alice", &b_view_of_a, (0.6, 1.4)),
        ("Alice voit Bob", &a_view_of_b, (0.6, 2.3)),
    ] {
        let mut frozen = 0;
        let mut counted = 0;
        let mut max_speed: f32 = 0.0;
        for pair in samples.windows(2) {
            let (t, dt, p1) = pair[1];
            let p0 = pair[0].2;
            let speed = (p1 - p0).length() / dt.as_secs_f32().max(1e-4);
            max_speed = max_speed.max(speed);
            if t > window.0 && t < window.1 {
                counted += 1;
                if (p1 - p0).length() < 1e-4 {
                    frozen += 1;
                }
            }
        }
        assert!(
            max_speed < SPEED * 1.6,
            "{name} : saut détecté, vitesse affichée {max_speed:.2} m/s"
        );
        assert!(counted > 40, "{name} : trop peu d'images ({counted})");
        assert!(
            frozen * 20 <= counted,
            "{name} : {frozen} images figées sur {counted} pendant le mouvement"
        );
        println!(
            "{name} : vitesse max affichée {max_speed:.2} m/s, {frozen}/{counted} images figées"
        );
    }

    // 3. Retard visuel borné : latence (100 ms) + interpolation (100 ms) + un tick.
    let mean_lag = lag_samples.iter().sum::<f32>() / lag_samples.len() as f32;
    let lag_seconds = mean_lag / SPEED;
    println!("retard de Bob sur Alice : {:.0} ms", lag_seconds * 1000.0);
    assert!(
        lag_seconds > 0.1 && lag_seconds < 0.4,
        "retard visuel {lag_seconds:.3} s"
    );

    // 4. Après l'arrêt : la prédiction d'Alice et la vue de Bob rejoignent le serveur.
    let truth = h.server_position(id_a).unwrap();
    let predicted = a.display_transform(id_a).unwrap().translation;
    let seen = b.display_transform(id_a).unwrap().translation;
    assert!(
        (truth - predicted).length() < 0.01,
        "prédiction {predicted} ≠ serveur {truth}"
    );
    assert!(
        (truth - seen).length() < 0.01,
        "vue de Bob {seen} ≠ serveur {truth}"
    );
    let expected = a_start + Vec2::new(SPEED * 1.5, SPEED * 1.0);
    assert!(
        (truth - expected).length() < 0.25,
        "Alice est en {truth}, attendu ≈ {expected}"
    );
    let stats = a.stats();
    println!("prédiction d'Alice : {stats:?}");
    assert!(
        stats.max_correction < 0.05,
        "correction trop forte : {stats:?}"
    );
}

#[test]
fn wrong_protocol_version_gets_a_clear_message() {
    let mut h = Harness::new();
    let addr = h.addr();
    let mut old = ClientOptions::new(addr, "Ancien");
    old.protocol_version = PROTOCOL_VERSION - 1;
    let mut old = NetClient::connect(old).unwrap();
    let mut new = ClientOptions::new(addr, "Futur");
    new.protocol_version = PROTOCOL_VERSION + 1;
    let mut new = NetClient::connect(new).unwrap();
    let still = MoveInput::default();
    let start = Instant::now();
    while !(matches!(old.state(), ClientState::Rejected(_))
        && matches!(new.state(), ClientState::Rejected(_)))
    {
        h.frame(&mut [(&mut old, still), (&mut new, still)]);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "pas de refus : {:?} / {:?}",
            old.state(),
            new.state()
        );
    }
    let ClientState::Rejected(message) = old.state() else {
        unreachable!()
    };
    println!("ancien client : {message}");
    assert!(
        message.contains("Installe la dernière version"),
        "{message}"
    );
    assert!(
        message.contains(&format!("serveur {PROTOCOL_VERSION}")),
        "{message}"
    );
    let ClientState::Rejected(message) = new.state() else {
        unreachable!()
    };
    assert!(message.contains("pas encore à jour"), "{message}");
    assert_eq!(h.server.player_count(), 0);
    // Le serveur coupe les connexions refusées peu après.
    let start = Instant::now();
    while h.server.connection_count() > 0 {
        h.frame(&mut [(&mut old, still), (&mut new, still)]);
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "connexions refusées non fermées"
        );
    }
}

#[test]
fn prediction_survives_jitter_and_packet_loss() {
    let mut h = Harness::new();
    let addr = h.addr();
    let mut options = ClientOptions::new(addr, "Instable");
    options.lag = LagSettings {
        latency: Duration::from_millis(80),
        jitter: Duration::from_millis(20),
        loss: 0.05,
    };
    let mut a = NetClient::connect(options).unwrap();
    let mut b = lagged(addr, "Témoin");
    let still = MoveInput::default();
    let start = Instant::now();
    while a
        .player()
        .is_none_or(|id| a.display_transform(id).is_none())
        || b.entities().len() < 2
    {
        h.frame(&mut [(&mut a, still), (&mut b, still)]);
        assert!(
            start.elapsed() < Duration::from_secs(15),
            "connexion : {:?}, joueur {:?}, B voit {} entités",
            a.state(),
            a.player(),
            b.entities().len()
        );
    }
    println!(
        "connecté en {:?} ({} tentative(s))",
        start.elapsed(),
        a.connect_attempts()
    );
    let id = a.player().unwrap();
    let begin = Instant::now();
    let mut previous = b.display_transform(id).unwrap().translation;
    let mut max_speed: f32 = 0.0;
    while begin.elapsed() < Duration::from_millis(3000) {
        let input = if begin.elapsed() < Duration::from_secs(2) {
            MoveInput::new(1, 1)
        } else {
            still
        };
        let dt = h.frame(&mut [(&mut a, input), (&mut b, still)]);
        let seen = b.display_transform(id).unwrap().translation;
        max_speed = max_speed.max((seen - previous).length() / dt.as_secs_f32());
        previous = seen;
    }
    let truth = h.server_position(id).unwrap();
    let predicted = a.display_transform(id).unwrap().translation;
    println!(
        "gigue + pertes : {:?}, vitesse max vue {max_speed:.2}",
        a.stats()
    );
    assert!(
        (truth - predicted).length() < 0.02,
        "prédiction {predicted} ≠ serveur {truth}"
    );
    assert!(
        max_speed < SPEED * 2.0,
        "saut vu par le témoin : {max_speed:.2} m/s"
    );
}

/// Un serveur débordé (4 ticks par seconde au lieu de 20) prend du retard sur les commandes. Le
/// joueur attend, au lieu d'en perdre et de sauter en arrière à chaque réponse.
#[test]
fn an_overloaded_server_never_throws_the_player_back() {
    let mut h = Harness::new();
    let mut a = lagged(h.addr(), "Patient");
    let start = Instant::now();
    while a
        .player()
        .is_none_or(|id| a.display_transform(id).is_none())
    {
        h.frame(&mut [(&mut a, MoveInput::default())]);
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", a.state());
    }
    let right = MoveInput::new(1, 0);
    let tick = std::mem::replace(&mut h.step, Duration::from_millis(250));
    let mut most = 0;
    let begin = Instant::now();
    while begin.elapsed() < Duration::from_secs(8) {
        // Le tick dure plus longtemps, pas le pas de temps du jeu.
        std::thread::sleep(Duration::from_millis(8));
        let now = Instant::now();
        let dt = now - h.last;
        h.last = now;
        h.server.receive(dt, &mut h.world);
        h.accumulator += dt;
        if h.accumulator >= h.step {
            h.accumulator = Duration::ZERO;
            h.server.apply_inputs(&mut h.world, tick.as_secs_f32());
            h.server.send(&mut h.world, &h.registry);
        }
        a.update(dt, right);
        most = most.max(a.stats().pending_inputs);
    }
    let stats = a.stats();
    assert_eq!(a.state(), &ClientState::Connected);
    assert!(
        most >= 64,
        "le serveur devait être débordé : {most} en attente"
    );
    assert!(stats.max_correction < 0.05, "{stats:?}");
}

/// Deux joueurs du même nom restent distincts : l'anti-triche et les sanctions désignent un
/// joueur par son nom.
#[test]
fn players_with_the_same_name_get_distinct_names() {
    let mut h = Harness::new();
    let addr = h.addr();
    let still = MoveInput::default();
    let mut clients: Vec<NetClient> = ["Ana", "ana", "Ana"]
        .iter()
        .map(|name| NetClient::connect(ClientOptions::new(addr, *name)).unwrap())
        .collect();
    let mut names = Vec::new();
    let start = Instant::now();
    while names.len() < 3 {
        assert!(start.elapsed() < Duration::from_secs(10), "{names:?}");
        let mut frame: Vec<_> = clients.iter_mut().map(|c| (c, still)).collect();
        h.frame(&mut frame);
        for event in h.server.drain_events() {
            if let ServerEvent::PlayerJoined { name, .. } = event {
                names.push(name.to_lowercase());
            }
        }
    }
    names.sort();
    assert_eq!(names, ["ana", "ana (2)", "ana (3)"]);
}

#[test]
fn a_frozen_frame_is_not_a_silent_server() {
    let mut h = Harness::new();
    let addr = h.addr();
    let mut a = NetClient::connect(ClientOptions::new(addr, "Alice")).unwrap();
    let still = MoveInput::default();
    let start = Instant::now();
    while a.state() != &ClientState::Connected {
        h.frame(&mut [(&mut a, still)]);
        assert!(start.elapsed() < Duration::from_secs(5), "{:?}", a.state());
    }

    // Le jeu se fige 3,5 s (chargement) pendant que le serveur continue.
    let frozen = Instant::now();
    while frozen.elapsed() < Duration::from_millis(3500) {
        h.frame(&mut []);
    }
    a.update(frozen.elapsed(), still);
    assert_eq!(a.state(), &ClientState::Connected);
    for _ in 0..30 {
        h.frame(&mut [(&mut a, still)]);
        assert_eq!(a.state(), &ClientState::Connected);
    }

    // Un serveur vraiment muet est toujours remarqué en 3 s environ.
    let mute = Instant::now();
    let mut last = mute;
    while a.state() == &ClientState::Connected {
        std::thread::sleep(Duration::from_millis(8));
        let now = Instant::now();
        a.update(now - last, still);
        last = now;
        assert!(mute.elapsed() < Duration::from_secs(5), "silence ignoré");
    }
    assert!(mute.elapsed() > Duration::from_millis(2500));
}

/// Un serveur gardé pour cet ordinateur ne donne aucune adresse aux autres ; ouvert à tous, il ne
/// donne jamais la boucle locale, qui désigne chaque joueur lui-même.
#[test]
fn the_address_to_share_is_never_this_computer_only() {
    let open_to = |bind: [u8; 4]| {
        let config = ServerConfig {
            bind: bind.into(),
            port: 0,
            ..ServerConfig::default()
        };
        NetServer::bind(&config, ReplicationRegistry::base()).unwrap()
    };
    assert_eq!(open_to([127, 0, 0, 1]).lan_addr(), None);
    let server = open_to([0, 0, 0, 0]);
    if let Some(shared) = server.lan_addr() {
        assert!(!shared.ip().is_loopback() && !shared.ip().is_unspecified());
        assert_eq!(shared.port(), server.local_addr().unwrap().port());
    }
}
