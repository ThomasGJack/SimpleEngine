//! Un joueur qui revient attend la lecture de sa sauvegarde ; le serveur meurt à ce moment-là.
//! Il doit entrer tout seul dès que le serveur est relancé, comme un joueur déjà en jeu.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use se_net::{
    ClientOptions, ClientState, MoveInput, NetClient, NetServer, ReplicationRegistry, ServerConfig,
    SessionLookup,
};

struct Table {
    server: NetServer,
    world: World,
    registry: ComponentRegistry,
    last: Instant,
}

fn serve(port: u16) -> Table {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port,
        ..ServerConfig::default()
    };
    Table {
        server: NetServer::bind(&config, ReplicationRegistry::base()).unwrap(),
        world: World::new(),
        registry: ComponentRegistry::with_base_components(),
        last: Instant::now(),
    }
}

impl Table {
    fn until(
        &mut self,
        client: &mut NetClient,
        what: &str,
        done: impl Fn(&Self, &NetClient) -> bool,
    ) {
        let start = Instant::now();
        while !done(self, client) {
            std::thread::sleep(Duration::from_millis(20));
            let dt = self.last.elapsed();
            self.last = Instant::now();
            self.server.receive(dt, &mut self.world);
            self.server.send(&mut self.world, &self.registry);
            self.server.flush();
            client.update(dt, MoveInput::default());
            assert!(
                start.elapsed() < Duration::from_secs(40),
                "{what} : {:?}",
                client.state()
            );
        }
    }
}

#[test]
fn a_waiting_player_enters_after_a_server_restart() {
    let mut table = serve(0);
    table
        .server
        .set_session_loader(Box::new(|_| SessionLookup::Later));
    let addr = table.server.local_addr().unwrap();
    let mut options = ClientOptions::new(addr, "Ana");
    options.session_token = Some("jeton-d-ana".to_owned());
    let mut client = NetClient::connect(options).unwrap();
    table.until(&mut client, "attente", |t, _| {
        t.server.restoring_count() == 1
    });
    drop(table);
    let mut table = serve(addr.port());
    table.until(&mut client, "retour", |_, c| {
        c.state() == &ClientState::Connected
    });
}

#[test]
fn a_server_never_reached_fails_at_once() {
    // Adresse où rien n'écoute.
    let port = serve(0).server.local_addr().unwrap().port();
    let mut options = ClientOptions::new(([127, 0, 0, 1], port).into(), "Ana");
    options.session_token = Some("jeton-d-ana".to_owned());
    let mut client = NetClient::connect(options).unwrap();
    let start = Instant::now();
    while matches!(client.state(), ClientState::Connecting) {
        std::thread::sleep(Duration::from_millis(20));
        client.update(Duration::from_millis(20), MoveInput::default());
        assert!(start.elapsed() < Duration::from_secs(40));
    }
    assert!(
        matches!(client.state(), ClientState::Disconnected(_)),
        "{:?}",
        client.state()
    );
}
