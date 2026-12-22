//! Phase 142 : un joueur retrouve son inventaire et son argent, quoi qu'il arrive au réseau
//! ou à la base. Vrais clients UDP, stockage en mémoire que l'on peut couper.

#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use se_net::{ClientOptions, ClientState, LinkSwitch, MoveInput, NetClient, ServerConfig};
use se_persist::{BatchSaver, MemoryStore, PersistError, PlayerRecord, PlayerStore};
use serde_json::{Value, json};
use server::{GameServer, Persistence, ServerSetup};

/// Stockage en mémoire qui répond par une erreur quand `down` est vrai.
#[derive(Clone, Default)]
struct Store {
    inner: MemoryStore,
    down: Arc<AtomicBool>,
}

impl Store {
    fn reach(&self) -> Result<(), PersistError> {
        if self.down.load(Ordering::Relaxed) {
            return Err(PersistError::Connect {
                url: "mémoire".to_owned(),
                reason: "base coupée".to_owned(),
            });
        }
        Ok(())
    }
}

impl PlayerStore for Store {
    fn load(&mut self, token: &str) -> Result<Option<PlayerRecord>, PersistError> {
        self.reach()?;
        self.inner.load(token)
    }

    fn save_batch(&mut self, records: &[PlayerRecord]) -> Result<(), PersistError> {
        self.reach()?;
        self.inner.save_batch(records)
    }

    fn count(&mut self) -> Result<u64, PersistError> {
        self.inner.count()
    }
}

struct Table {
    game: GameServer,
    client: NetClient,
    last: Instant,
}

impl Table {
    fn open(store: &Store) -> Self {
        Self::join(serve(store, None))
    }

    fn join(game: GameServer) -> Self {
        let mut options = ClientOptions::new(game.net.local_addr().unwrap(), "Dana");
        options.link = Some(LinkSwitch::default());
        let client = NetClient::connect(options).unwrap();
        let mut table = Self {
            game,
            client,
            last: Instant::now(),
        };
        table.until("connexion", 10, |t| t.playing());
        table
    }

    fn playing(&self) -> bool {
        self.client.state() == &ClientState::Connected && self.avatar().is_some()
    }

    fn until(&mut self, what: &str, seconds: u64, done: impl Fn(&Self) -> bool) {
        let start = Instant::now();
        while !done(self) {
            std::thread::sleep(Duration::from_millis(5));
            self.game.poll();
            let now = Instant::now();
            self.client.update(now - self.last, MoveInput::default());
            self.last = now;
            assert!(
                start.elapsed() < Duration::from_secs(seconds),
                "{what} : délai dépassé, client {:?}",
                self.client.state()
            );
        }
    }

    fn wait(&mut self, seconds: f64) {
        let end = Instant::now() + Duration::from_secs_f64(seconds);
        self.until("attente", 60, |_| Instant::now() >= end);
    }

    fn avatar(&self) -> Option<Entity> {
        let players = self.game.net.viewers_info();
        assert!(
            players.len() <= 1,
            "un seul avatar par joueur : {players:?}"
        );
        players.first().map(|v| v.entity)
    }

    fn coins(&self) -> Option<i64> {
        let engine = &self.game.engine;
        let wallet = engine
            .registry
            .get(&engine.world, self.avatar()?, "Wallet")
            .unwrap()?;
        wallet["coins"].as_i64()
    }

    fn pay(&mut self, coins: i64) {
        let avatar = self.avatar().unwrap();
        let engine = &mut self.game.engine;
        let value: Value = json!({ "coins": coins });
        let mut entity = engine.world.entity_mut(avatar);
        engine
            .registry
            .insert(&mut entity, "Wallet", value)
            .unwrap();
    }
}

fn serve(store: &Store, restore: Option<&Path>) -> GameServer {
    let mut config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port: 0,
        ..ServerConfig::default()
    };
    config.scene = None;
    let saver = BatchSaver::new(store.clone(), Duration::from_millis(200)).unwrap();
    let setup = ServerSetup {
        persistence: Some(Persistence::new(saver, "memory")),
        restore,
        ..ServerSetup::default()
    };
    GameServer::with_setup(&config, setup).unwrap()
}

#[test]
fn a_short_network_cut_gives_back_the_same_player() {
    let mut table = Table::open(&Store::default());
    let token = table.client.session_token().unwrap().to_owned();
    table.pay(120);
    table.wait(0.3);
    // Le client redémarre pendant que le serveur le croit encore là.
    let mut options = ClientOptions::new(table.game.net.local_addr().unwrap(), "Dana");
    options.session_token = Some(token.clone());
    table.client = NetClient::connect(options).unwrap();
    table.until("retour", 15, |t| {
        t.client.state() == &ClientState::Connected && t.coins() == Some(120)
    });
    assert_eq!(table.client.session_token(), Some(token.as_str()));
}

#[test]
fn a_new_server_gives_back_what_players_had() {
    let store = Store::default();
    let mut table = Table::open(&store);
    let token = table.client.session_token().unwrap().to_owned();
    table.pay(75);
    table.wait(1.0);
    assert_eq!(
        store.inner.snapshot()[0].data["state"]["Wallet"]["coins"],
        75
    );
    // Serveur arrêté net : rien n'est sauvegardé à la fermeture.
    store.down.store(true, Ordering::Relaxed);
    table.game = serve(&store, None);
    let mut options = ClientOptions::new(table.game.net.local_addr().unwrap(), "Dana");
    options.session_token = Some(token.clone());
    table.client = NetClient::connect(options).unwrap();
    // La base est coupée : le joueur attend sa sauvegarde, il n'entre pas les poches vides.
    table.wait(3.0);
    assert!(table.avatar().is_none());
    assert_eq!(table.game.net.restoring_count(), 1);
    store.down.store(false, Ordering::Relaxed);
    table.until("retour de la base", 15, Table::playing);
    assert_eq!(table.coins(), Some(75));
    assert_eq!(table.client.session_token(), Some(token.as_str()));
}

#[test]
fn an_ai_sets_what_players_keep() {
    common::with_ai(|ai| {
        let list = ai.call("player_save", json!({}));
        assert_eq!(
            list["settings"]["keep"],
            json!(["Inventory", "Wallet", "Skills", "QuestLog"])
        );
        let set = ai.call("player_save", json!({ "keep": ["Wallet"] }));
        assert_eq!(set["settings"]["keep"], json!(["Wallet"]));
        let error = ai.call_error("player_save", json!({ "keep": ["Porte-monnaie"] }));
        assert!(error.contains("Wallet"), "{error}");
        let error = ai.call_error("player_save", json!({ "player": "Dana" }));
        assert!(error.contains("introuvable"), "{error}");
        let undone = ai.call("player_save", set["previous"].clone());
        assert_eq!(undone["settings"], list["settings"]);
    });
}

/// Maison vendue à un joueur, dans le monde du serveur.
fn owner(table: &mut Table) -> Option<u64> {
    let world = &mut table.game.engine.world;
    let mut query = world.query::<&se_gameplay::Estate>();
    query.single(world).unwrap().owner
}

fn number(table: &Table) -> u64 {
    let avatar = table.avatar().unwrap();
    table
        .game
        .engine
        .world
        .get::<se_command::EntityId>(avatar)
        .unwrap()
        .0
}

/// Le joueur quitte le jeu, puis revient avec son jeton.
fn leave_and_return(table: &mut Table, token: &str) {
    table.client.disconnect();
    let mut options = ClientOptions::new(table.game.net.local_addr().unwrap(), "Dana");
    options.session_token = Some(token.to_owned());
    table.wait(0.5);
    assert!(table.avatar().is_none(), "parti");
    table.client = NetClient::connect(options).unwrap();
    table.until("retour", 15, Table::playing);
    table.wait(0.2);
}

#[test]
fn a_player_still_owns_his_house_after_leaving_and_after_a_restart() {
    let store = Store::default();
    let dir = std::env::temp_dir().join(format!("se_maison_{}", std::process::id()));
    let mut table = Table::open(&store);
    let token = table.client.session_token().unwrap().to_owned();
    table.wait(0.2);
    let dana = number(&table);
    let house: se_gameplay::Estate =
        serde_json::from_value(json!({ "name": "Villa", "price": 1000, "owner": dana })).unwrap();
    table.game.engine.world.spawn(house);
    leave_and_return(&mut table, &token);
    assert_eq!(number(&table), dana);

    // Deux redémarrages de suite avec le monde sauvegardé.
    for _ in 0..2 {
        table.wait(0.5);
        let game = std::mem::replace(&mut table.game, serve(&store, None));
        game.shutdown_for_update("redémarrage", &dir).unwrap();
        table.game = serve(&store, Some(&dir));
        leave_and_return(&mut table, &token);
        assert_eq!(owner(&mut table), Some(dana));
        assert_eq!(number(&table), dana);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
