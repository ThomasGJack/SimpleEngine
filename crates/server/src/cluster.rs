//! Phase 34 : hôte d'un cluster dans un processus. Chaque zone de la carte `.secluster`
//! est un [`GameServer`] complet (son monde, son port UDP, son fil, son MCP éventuel) ;
//! les shards se parlent par un [`MemoryHub`]. Les instances sont créées à la demande
//! (outil MCP `create_instance`) et s'arrêtent seules quand elles sont vides.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use se_net::{ServerConfig, ServerEvent};
use se_shard::{
    ClusterMap, InstanceInfo, InstanceRequest, InstanceSpawner, MemoryHub, ShardError, ShardNode,
    ZoneDef,
};

use crate::GameServer;

/// Configuration du serveur de la zone `zone` : adresse, point d'apparition et zone des
/// bots tirés de la carte, le reste de `base`.
#[must_use]
pub fn zone_config(base: &ServerConfig, zone: &ZoneDef) -> ServerConfig {
    let mut config = base.clone();
    config.name = format!("{} / {}", base.name, zone.name);
    config.bind = zone.addr.ip();
    config.port = zone.addr.port();
    config.spawn = zone.spawn_point();
    config.bot_area = (zone.max - zone.min) * 0.5;
    config.scene.clone_from(&zone.scene);
    config
}

/// Configuration d'un serveur d'instance (port choisi par le système).
#[must_use]
pub fn instance_config(
    base: &ServerConfig,
    map: &ClusterMap,
    request: &InstanceRequest,
) -> ServerConfig {
    let mut config = base.clone();
    config.name = format!("{} / instance {}", base.name, request.name);
    config.bind = map.instances.bind;
    config.port = 0;
    config.spawn = glam::Vec2::ZERO;
    config.scene.clone_from(&request.scene);
    config
}

/// Crée le serveur de la zone `zone`, branché sur `hub`.
///
/// # Errors
/// Zone inconnue (liste des zones), nom déjà branché, port pris, scène illisible.
pub fn zone_server(
    map: &Arc<ClusterMap>,
    zone: &str,
    base: &ServerConfig,
    hub: &MemoryHub,
) -> Result<GameServer> {
    let index = map.zone_index(zone)?;
    let config = zone_config(base, &map.zones[index]);
    let mut game =
        GameServer::new(&config).with_context(|| format!("serveur de la zone « {zone} »"))?;
    let link = hub.join(zone)?;
    let mut node = ShardNode::zone(Arc::clone(map), Box::new(link))?;
    node.attach(&mut game.net);
    game.shard = Some(node);
    Ok(game)
}

/// Crée un serveur d'instance, branché sur `hub`.
///
/// # Errors
/// Nom déjà pris, port indisponible, scène illisible.
pub fn instance_server(
    map: &Arc<ClusterMap>,
    request: &InstanceRequest,
    base: &ServerConfig,
    hub: &MemoryHub,
) -> Result<GameServer> {
    let config = instance_config(base, map, request);
    let link = hub.join(&request.name)?;
    let mut game = GameServer::new(&config)
        .with_context(|| format!("serveur de l'instance « {} »", request.name))?;
    let mut node = ShardNode::instance(Arc::clone(map), Box::new(link), request.number);
    node.attach(&mut game.net);
    game.shard = Some(node);
    Ok(game)
}

/// Boucle d'un shard sur son fil : réseau, MCP, ticks à pas fixe. S'arrête sur `stop`, au
/// bout de `seconds`, ou quand une instance doit se fermer.
pub fn run_shard(mut game: GameServer, stop: &AtomicBool, seconds: Option<f64>) {
    let name = game
        .shard
        .as_ref()
        .map_or_else(|| "serveur".to_owned(), |s| s.name().to_owned());
    let started = Instant::now();
    let mut report = Instant::now();
    while !stop.load(Ordering::Relaxed) {
        for event in game.poll() {
            match event {
                ServerEvent::PlayerJoined {
                    name: who,
                    net_id,
                    resumed,
                    ..
                } => say!(
                    "[{name}] + {who} (entité {net_id}){}",
                    if resumed {
                        ", arrivé d'un autre shard ou reconnecté"
                    } else {
                        ""
                    }
                ),
                ServerEvent::Rejected { client_id, reason } => {
                    say!(
                        "[{name}] refus du client {client_id} : {}",
                        reason.message()
                    );
                }
                ServerEvent::Disconnected {
                    name: who, reason, ..
                } => say!(
                    "[{name}] - {} : {reason}",
                    who.as_deref()
                        .unwrap_or("client transféré ou sans handshake")
                ),
                // Chat, signalements, admin : traités par `GameServer::poll` (phase 41).
                _ => {}
            }
        }
        if report.elapsed() >= Duration::from_secs(10) {
            if let Some(node) = game.shard.as_ref() {
                let s = node.status(&game.net);
                say!(
                    "[{name}] {} joueurs, {} bots, {} fantômes, tick {:.2} ms (max {:.2}), transferts +{} -{}",
                    s.players,
                    s.bots,
                    s.ghosts,
                    s.tick_ms_avg,
                    s.tick_ms_max,
                    s.transfers_in,
                    s.transfers_out
                );
            }
            report = Instant::now();
        }
        let closing = match game.shard.as_mut() {
            Some(node) => node.should_close(&game.net, &game.engine.world),
            None => false,
        };
        if closing {
            say!("[{name}] instance vide : fermeture");
            break;
        }
        if seconds.is_some_and(|max| started.elapsed().as_secs_f64() >= max) {
            break;
        }
        std::thread::sleep(game.until_next_tick().min(Duration::from_millis(1)));
    }
    game.net.shutdown();
}

/// Fil d'un shard (nom, poignée).
type ShardThread = (String, JoinHandle<()>);

/// Hôte d'un cluster : zones et instances d'un processus, chacune sur son fil.
#[derive(Clone)]
pub struct ClusterHost {
    /// Lien commun des shards.
    pub hub: MemoryHub,
    /// Carte des zones.
    pub map: Arc<ClusterMap>,
    base: ServerConfig,
    stop: Arc<AtomicBool>,
    threads: Arc<Mutex<Vec<ShardThread>>>,
}

impl ClusterHost {
    /// Hôte vide pour `map` ; `base` donne les réglages communs (fréquence, sprite…).
    #[must_use]
    pub fn new(map: ClusterMap, base: ServerConfig) -> Self {
        Self {
            hub: MemoryHub::new(),
            map: Arc::new(map),
            base,
            stop: Arc::new(AtomicBool::new(false)),
            threads: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Crée le serveur de la zone `zone` (avec la création d'instances branchée).
    ///
    /// # Errors
    /// Comme [`zone_server`].
    pub fn zone(&self, zone: &str) -> Result<GameServer> {
        let mut game = zone_server(&self.map, zone, &self.base, &self.hub)?;
        if let Some(node) = game.shard.as_mut() {
            node.set_spawner(self.spawner());
        }
        Ok(game)
    }

    /// Création d'instances : serveur neuf construit et lancé sur son propre fil (un
    /// [`GameServer`] ne change pas de fil : scripts Luau, chargeur de sessions…).
    #[must_use]
    pub fn spawner(&self) -> InstanceSpawner {
        let host = self.clone();
        Arc::new(move |request: InstanceRequest| {
            let name = request.name.clone();
            let builder_host = host.clone();
            host.launch_with(&name, None, move || {
                instance_server(
                    &builder_host.map,
                    &request,
                    &builder_host.base,
                    &builder_host.hub,
                )
            })
            .map_err(|e| ShardError::Instance(format!("{e:#}")))
        })
    }

    /// Construit un serveur avec `build` **sur un nouveau fil** puis l'y fait tourner
    /// (voir [`run_shard`]). Attend la fin de la construction et renvoie son adresse.
    ///
    /// # Errors
    /// Erreur de `build`, ou adresse UDP inconnue.
    pub fn launch_with<F>(&self, name: &str, seconds: Option<f64>, build: F) -> Result<InstanceInfo>
    where
        F: FnOnce() -> Result<GameServer> + Send + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel::<Result<InstanceInfo, String>>();
        let stop = Arc::clone(&self.stop);
        let shard_name = name.to_owned();
        let handle = std::thread::spawn(move || {
            let game = match build() {
                Ok(game) => game,
                Err(e) => {
                    let _ = tx.send(Err(format!("{e:#}")));
                    return;
                }
            };
            let Some(addr) = game.net.local_addr() else {
                let _ = tx.send(Err("adresse UDP inconnue".to_owned()));
                return;
            };
            let net_id_base = game.shard.as_ref().map_or(0, ShardNode::net_id_base);
            let _ = tx.send(Ok(InstanceInfo {
                name: shard_name,
                addr,
                net_id_base,
            }));
            run_shard(game, &stop, seconds);
        });
        if let Ok(mut threads) = self.threads.lock() {
            threads.push((name.to_owned(), handle));
        }
        match rx.recv() {
            Ok(Ok(info)) => Ok(info),
            Ok(Err(e)) => anyhow::bail!("shard « {name} » : {e}"),
            Err(_) => anyhow::bail!("shard « {name} » : le fil s'est arrêté pendant le démarrage"),
        }
    }

    /// Arrête tous les shards et attend leurs fils.
    pub fn shutdown(&self) {
        self.stop.store(true, Ordering::Relaxed);
        self.join();
    }

    /// Attend la fin de tous les fils (y compris les instances lancées entre-temps).
    pub fn join(&self) {
        loop {
            let next = self.threads.lock().ok().and_then(|mut t| t.pop());
            let Some((name, handle)) = next else {
                break;
            };
            if handle.join().is_err() {
                eprintln!("le shard « {name} » s'est arrêté sur une erreur");
            }
        }
    }
}

/// Mode `server --cluster F.secluster` : toutes les zones dans ce processus, chacune sur son
/// fil. `bots` voyageurs répartis entre les zones ; `make_mcp(i)` démarre le MCP de la zone
/// n° `i` (appelé sur le fil de la zone).
///
/// # Errors
/// Carte illisible, port pris, MCP impossible.
pub fn run_cluster<M>(
    map_path: &Path,
    base: &ServerConfig,
    bots: usize,
    seconds: Option<f64>,
    make_mcp: M,
) -> Result<()>
where
    M: Fn(usize) -> Result<Option<crate::ServerMcp>> + Send + Sync + 'static,
{
    let map = ClusterMap::load(map_path)?;
    let host = ClusterHost::new(map, base.clone());
    let make_mcp = Arc::new(make_mcp);
    let zones = host.map.zones.len();
    for (index, zone) in host.map.zones.iter().enumerate() {
        let share = bots / zones + usize::from(index < bots % zones);
        let (builder, make_mcp, zone_name) =
            (host.clone(), Arc::clone(&make_mcp), zone.name.clone());
        let info = host.launch_with(&zone.name, seconds, move || {
            let mut game = builder.zone(&zone_name)?;
            game.mcp = make_mcp(index)?;
            se_shard::spawn_travelers(
                &mut game.net,
                &mut game.engine.world,
                &builder.map,
                index,
                share,
                1,
            );
            Ok(game)
        })?;
        say!(
            "zone « {} » [{:?} → {:?}] sur UDP {}, {share} bots",
            zone.name,
            zone.min,
            zone.max,
            info.addr
        );
    }
    host.join();
    Ok(())
}

/// Cluster dont toutes les zones tournent **sur le fil appelant, en pas synchronisés** :
/// à chaque [`Self::step`], chaque zone simule son tick (transferts envoyés), puis chaque
/// zone reçoit les messages des autres et réplique. Après un pas, chaque joueur / bot
/// appartient à exactement une zone. Sert aux tests de validation, aux captures et aux
/// simulations déterministes pilotées par une IA.
pub struct LockstepCluster {
    /// Hôte (carte, lien).
    pub host: ClusterHost,
    /// Serveurs des zones, dans l'ordre de la carte.
    pub zones: Vec<GameServer>,
}

impl LockstepCluster {
    /// Crée un serveur par zone de `map` (ports de la carte, 0 = choisi par le système).
    ///
    /// # Errors
    /// Port pris, scène illisible.
    pub fn new(map: ClusterMap, base: &ServerConfig) -> Result<Self> {
        let host = ClusterHost::new(map, base.clone());
        let zones = host
            .map
            .zones
            .iter()
            .map(|z| host.zone(&z.name))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { host, zones })
    }

    /// Ajoute `per_zone` bots voyageurs dans chaque zone.
    pub fn spawn_travelers(&mut self, per_zone: usize, seed: u64) {
        for (index, game) in self.zones.iter_mut().enumerate() {
            se_shard::spawn_travelers(
                &mut game.net,
                &mut game.engine.world,
                &self.host.map,
                index,
                per_zone,
                seed,
            );
        }
    }

    /// Un pas synchronisé ; renvoie la durée de travail de chaque zone (simulation +
    /// réplication, comme si chacune avait son processeur).
    pub fn step(&mut self) -> Vec<Duration> {
        let mut work = Vec::with_capacity(self.zones.len());
        for game in &mut self.zones {
            let begin = Instant::now();
            game.tick_simulate();
            work.push(begin.elapsed());
        }
        for (game, spent) in self.zones.iter_mut().zip(&mut work) {
            let begin = Instant::now();
            game.tick_replicate();
            *spent += begin.elapsed();
        }
        work
    }

    /// Joueurs et bots possédés par chaque zone (fantômes exclus) : `(zone, viewer)`.
    #[must_use]
    pub fn owned(&self) -> Vec<(usize, se_net::OwnedViewer)> {
        self.zones
            .iter()
            .enumerate()
            .flat_map(|(i, g)| {
                g.net
                    .owned_viewers(&g.engine.world)
                    .into_iter()
                    .map(move |v| (i, v))
            })
            .collect()
    }
}
