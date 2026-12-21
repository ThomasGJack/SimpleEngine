//! Phase 38 : la session du navigateur (même code que dans la page) joue contre un vrai
//! serveur, à côté d'un client PC. Ici la session passe par une socket UDP ; dans le
//! navigateur, la même session passe par WebTransport ou WebSocket (test `browser.mjs`).

#![allow(clippy::unwrap_used)]

use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use bevy_ecs::world::World;
use renet2_netcode::{ClientAuthentication, NativeSocket, NetcodeClientTransport};
use se_ecs::ComponentRegistry;
use se_net::{
    ClientOptions, ClientState, MoveInput, NETCODE_PROTOCOL_ID, NetClient, NetServer,
    ReplicationRegistry, ServerConfig,
};
use se_web::{SessionState, WebSession};

fn now() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

struct Web {
    session: WebSession,
    transport: NetcodeClientTransport,
}

impl Web {
    fn connect(server: SocketAddr, name: &str) -> Self {
        let socket = NativeSocket::new(UdpSocket::bind("127.0.0.1:0").unwrap()).unwrap();
        let auth = ClientAuthentication::Unsecure {
            socket_id: 0,
            server_addr: server,
            client_id: 0xC0FFEE,
            user_data: None,
            protocol_id: NETCODE_PROTOCOL_ID,
        };
        Self {
            session: WebSession::new(name, false),
            transport: NetcodeClientTransport::new(now(), auth, socket).unwrap(),
        }
    }

    fn update(&mut self, dt: Duration, input: MoveInput) {
        self.transport.update(dt, &mut self.session.client).unwrap();
        self.session.update(dt, input);
        self.transport
            .send_packets(&mut self.session.client)
            .unwrap();
    }
}

#[test]
fn browser_session_and_pc_player_see_each_other() {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    let mut server = NetServer::bind(&config, ReplicationRegistry::base()).unwrap();
    let addr = server.local_addr().unwrap();
    let mut world = World::new();
    let registry = ComponentRegistry::with_base_components();
    let mut pc = NetClient::connect(ClientOptions::new(addr, "PC")).unwrap();
    let mut web = Web::connect(addr, "Navigateur");

    let step = Duration::from_millis(50);
    let mut acc = Duration::ZERO;
    let mut last = Instant::now();
    let start = Instant::now();
    let mut moved_from = None;
    loop {
        std::thread::sleep(Duration::from_millis(8));
        let t = Instant::now();
        let dt = t - last;
        last = t;
        server.receive(dt, &mut world);
        acc += dt;
        while acc >= step {
            acc -= step;
            server.apply_inputs(&mut world, step.as_secs_f32());
            server.send(&mut world, &registry);
        }
        // Le joueur navigateur va à droite après la connexion.
        let ready =
            web.session.state() == &SessionState::Connected && web.session.view().len() == 2;
        let input = if ready {
            MoveInput {
                x: 1,
                y: 0,
                buttons: 0,
            }
        } else {
            MoveInput::default()
        };
        web.update(dt, input);
        pc.update(dt, MoveInput::default());

        let web_id = web.session.player();
        if let (true, Some(id)) = (ready, web_id)
            && moved_from.is_none()
        {
            moved_from = pc.display_transform(id).map(|t| t.translation.x);
        }
        let pc_sees_web_move = match (moved_from, web_id) {
            (Some(x0), Some(id)) => pc
                .display_transform(id)
                .is_some_and(|t| t.translation.x > x0 + 1.0),
            _ => false,
        };
        if pc_sees_web_move {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "trop lent : navigateur {:?}, PC {:?}, statut {}",
            web.session.state(),
            pc.state(),
            serde_json::to_string(&web.session.status()).unwrap()
        );
    }
    assert_eq!(pc.state(), &ClientState::Connected);
    // Le navigateur voit le joueur PC, et lui-même (prédit).
    let status = web.session.status();
    let pc_id = pc.player().unwrap();
    assert!(status.entities.iter().any(|e| e.net_id == pc_id && !e.own));
    assert!(status.entities.iter().any(|e| e.own && e.position[0] > 0.5));
    assert!(pc.entities().contains_key(&web.session.player().unwrap()));
    // Ce que le navigateur dessine : les deux joueurs avec le sprite répliqué du serveur,
    // aux poses affichées (le sien prédit), en 2D.
    let scene = web.session.scene();
    assert!(!scene.is_3d);
    assert_eq!(scene.entities.len(), 2);
    for e in &scene.entities {
        let sprite = e.sprite.as_ref().expect("sprite répliqué");
        assert_eq!(sprite.image, se_net::ServerConfig::default().player_sprite);
    }
    let own = scene.own().unwrap();
    assert!(
        (own.transform.translation.x - status.entities.iter().find(|e| e.own).unwrap().position[0])
            .abs()
            < 1e-4
    );
}
