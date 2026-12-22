//! Longue partie agitée côté sauvegardes : base coupée par moments, serveur tué et relancé,
//! joueurs qui coupent, partent et reviennent pendant que leur argent change. Chacun retrouve
//! toujours la dernière somme que le serveur lui a donnée.
//!
//! `SE_GRAINE` : graine du hasard ; `SE_AGITATION` : secondes d'agitation (20 par défaut).
#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use se_net::{ClientOptions, LinkSwitch, MoveInput, NetClient, NetId, ServerConfig};
use se_persist::{BatchSaver, MemoryStore, PersistError, PlayerRecord, PlayerStore};
use serde_json::json;
use server::{GameServer, Persistence, ServerSetup};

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

    /// Répond même coupée : une base qui redémarre refuse d'écrire un instant avant.
    fn count(&mut self) -> Result<u64, PersistError> {
        self.inner.count()
    }
}

fn serve(store: &Store, port: u16, journal: &Path) -> GameServer {
    let config = ServerConfig {
        bind: [127, 0, 0, 1].into(),
        port,
        scene: None,
        ..ServerConfig::default()
    };
    let saver = BatchSaver::new(store.clone(), Duration::from_millis(200)).unwrap();
    let setup = ServerSetup {
        persistence: Some(Persistence::new(saver, "memory")),
        journal: Some(journal),
        ..ServerSetup::default()
    };
    GameServer::with_setup(&config, setup).unwrap()
}

struct Seat {
    name: String,
    net: Option<NetClient>,
    link: LinkSwitch,
    token: Option<String>,
    /// Dernière somme donnée par le serveur.
    coins: Option<i64>,
    /// Retour du réseau, ou du joueur parti.
    back: Option<Instant>,
}

impl Seat {
    fn connect(&mut self, port: u16) {
        let mut options = ClientOptions::new(([127, 0, 0, 1], port).into(), &self.name);
        self.link = LinkSwitch::default();
        options.link = Some(self.link.clone());
        options.session_token = self.token.clone();
        self.net = Some(NetClient::connect(options).unwrap());
    }

    fn avatar(&self, game: &mut GameServer) -> Option<Entity> {
        let me = self.net.as_ref()?.player()?;
        let world = &mut game.engine.world;
        let mut query = world.query::<(Entity, &NetId)>();
        let found = query.iter(world).find(|(_, id)| id.0 == me)?.0;
        // Un vieux numéro peut désigner quelqu'un d'autre après un redémarrage.
        let name = world.get::<se_ecs::Name>(found)?;
        (name.0 == self.name).then_some(found)
    }
}

fn coins(game: &GameServer, avatar: Entity) -> Option<i64> {
    let engine = &game.engine;
    let wallet = engine.registry.get(&engine.world, avatar, "Wallet");
    wallet.unwrap()?["coins"].as_i64()
}

fn roll(state: &mut u64, sides: u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state % sides
}

#[test]
fn nobody_loses_money_whatever_breaks() {
    let read = |name: &str, or: u64| {
        std::env::var(name)
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(or)
    };
    let (mut dice, seconds) = (read("SE_GRAINE", 0x5A7E), read("SE_AGITATION", 20));
    let dir = std::env::temp_dir().join(format!("se-sauvegardes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::default();
    let mut game = Some(serve(&store, 0, &dir));
    let port = game.as_ref().unwrap().net.local_addr().unwrap().port();
    let mut seats: Vec<Seat> = (0..4)
        .map(|i| Seat {
            name: format!("joueur {i}"),
            net: None,
            link: LinkSwitch::default(),
            token: None,
            coins: None,
            back: Some(Instant::now()),
        })
        .collect();
    let (mut last, mut next) = (Instant::now(), Instant::now() + Duration::from_secs(2));
    let (mut store_back, mut said) = (None::<Instant>, Vec::<String>::new());
    let end = Instant::now() + Duration::from_secs(seconds);
    let (mut crashes, mut paid) = (0, 0);
    loop {
        let now = Instant::now();
        let running = game.as_mut().unwrap();
        running.poll();
        for seat in &mut seats {
            if seat.back.is_some_and(|t| now >= t) {
                seat.back = None;
                seat.link.set_up(true);
                if seat.net.is_none() {
                    seat.connect(port);
                }
            }
            if let Some(net) = &mut seat.net {
                net.update(now - last, MoveInput::default());
                if let Some(token) = net.session_token() {
                    seat.token = Some(token.to_owned());
                }
            }
            if let (Some(avatar), Some(owed)) = (seat.avatar(running), seat.coins) {
                let has = coins(running, avatar);
                assert_eq!(has, Some(owed), "{} : {}", seat.name, said.join("\n"));
            }
        }
        last = now;
        if store_back.is_some_and(|t| now >= t) {
            store.down.store(false, Ordering::Relaxed);
            store_back = None;
        }
        std::thread::sleep(Duration::from_millis(3));
        if now > end {
            // Tout revient : chacun doit rejouer, avec son argent.
            store.down.store(false, Ordering::Relaxed);
            for seat in &mut seats {
                seat.back.get_or_insert(now);
            }
            if seats.iter().all(|s| s.avatar(running).is_some()) {
                break;
            }
            let who: Vec<_> = seats
                .iter()
                .map(|s| (&s.name, s.net.as_ref().map(|n| n.state().clone())))
                .collect();
            assert!(
                now < end + Duration::from_secs(30),
                "tous ne sont pas revenus : {who:?}\n{}",
                said.join("\n")
            );
            continue;
        }
        if now < next {
            continue;
        }
        // Assez pour que le tick suivant mette l'argent à l'abri.
        next = now + Duration::from_millis(150);
        let i = roll(&mut dice, 4) as usize;
        let wait = Duration::from_millis(100 + roll(&mut dice, 3000));
        let seat = &mut seats[i];
        match roll(&mut dice, 24) {
            0..=13 => {
                if let Some(avatar) = seat.avatar(running) {
                    paid += 1;
                    let engine = &mut running.engine;
                    let mut entity = engine.world.entity_mut(avatar);
                    engine
                        .registry
                        .insert(&mut entity, "Wallet", json!({ "coins": paid }))
                        .unwrap();
                    seat.coins = Some(paid);
                    said.push(format!("{} reçoit {paid}", seat.name));
                }
            }
            14..=16 => {
                seat.link.set_up(false);
                seat.back = Some(now + wait);
                said.push(format!("{} : réseau coupé {wait:?}", seat.name));
            }
            17..=19 => {
                if let Some(mut net) = seat.net.take() {
                    net.disconnect();
                    seat.back = Some(now + wait);
                    said.push(format!("{} part {wait:?}", seat.name));
                }
            }
            20..=22 => {
                store.down.store(true, Ordering::Relaxed);
                store_back = Some(now + wait);
                said.push(format!("base coupée {wait:?}"));
            }
            _ => {
                // Tué net : rien ne part vers la base à la fermeture.
                store.down.store(true, Ordering::Relaxed);
                drop(game.take());
                // Un serveur ne démarre pas sans sa base : elle est revenue.
                store.down.store(false, Ordering::Relaxed);
                game = Some(serve(&store, port, &dir));
                crashes += 1;
                said.push("serveur tué et relancé".to_owned());
            }
        }
    }
    println!("{paid} paiements, {crashes} serveurs tués");
    drop(game);
    std::fs::remove_dir_all(&dir).unwrap();
}
