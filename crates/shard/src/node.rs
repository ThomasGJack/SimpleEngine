//! [`ShardNode`] : la partie « sharding » d'un serveur de jeu (zone ou instance).
//!
//! À chaque tick, entre la logique et la réplication :
//!
//! ```text
//! net.apply_inputs(world, dt); engine.tick();
//! node.outgoing(&mut net, world, registry);   // transferts aux frontières, fantômes, état
//! node.incoming(&mut net, world, registry);   // transferts reçus, fantômes des voisins
//! net.send(world, registry);                  // réplication vers les clients
//! ```
//!
//! - **Propriété unique** : un joueur / bot appartient à un seul shard. Quand il dépasse la
//!   frontière de sa zone de plus de `handoff_margin` (hystérésis), son état part vers la
//!   zone voisine ([`ShardMessage::Handoff`]) et il devient chez nous un **fantôme**.
//! - **Fantômes** : les entités à moins de `ghost_margin` d'une zone voisine y sont
//!   répliquées (position, couche, sprite) : les joueurs voient au-delà de la frontière, et
//!   l'entité transférée ne disparaît jamais de leur écran (même `NetId` partout).
//! - **Instances** : un shard sans rectangle (donjon…), créé à la demande par
//!   [`ShardNode::create_instance`], fermé quand il est vide.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;
use se_ecs::{ComponentRegistry, SerializedComponents, Transform};
use se_net::{
    BotBrain, ExportedKind, ExportedViewer, Layer, NetId, NetServer, Replicated,
    ReplicationRegistry,
};
use serde::Serialize;

use crate::map::{ClusterMap, is_valid_shard_name};
use crate::weather::WeatherLink;
use crate::{GhostState, ShardError, ShardKind, ShardLink, ShardMessage, ShardStatus};

/// Un fantôme absent de ce nombre de listes successives de son propriétaire disparaît.
const GHOST_MISSES: u8 = 3;
/// Période de publication de l'état (ticks).
const STATUS_TICKS: u64 = 20;
/// Ticks gardés pour les mesures.
const TICK_WINDOW: usize = 20;

/// Marque une entité possédée par un autre shard (copie en lecture seule, mise à jour par
/// son propriétaire).
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub struct Ghost {
    /// Shard propriétaire.
    pub owner: String,
}

#[derive(Debug)]
struct GhostEntry {
    entity: Entity,
    owner: String,
    missed: u8,
}

/// Compteurs d'un shard.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ShardStats {
    /// Transferts reçus.
    pub transfers_in: u64,
    /// Transferts envoyés.
    pub transfers_out: u64,
    /// Dont vrais joueurs envoyés.
    pub players_out: u64,
    /// Transferts reportés (shard voisin pas encore joignable).
    pub blocked: u64,
    /// Fantômes créés.
    pub ghosts_spawned: u64,
    /// Fantômes retirés.
    pub ghosts_removed: u64,
}

/// Demande de création d'instance.
#[derive(Debug, Clone, PartialEq)]
pub struct InstanceRequest {
    /// Nom de l'instance (lettres, chiffres, `_`, `-`).
    pub name: String,
    /// Scène chargée dans l'instance (sinon vide).
    pub scene: Option<PathBuf>,
    /// Numéro unique (plage de `NetId`).
    pub number: u32,
}

/// Instance créée.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct InstanceInfo {
    /// Nom.
    pub name: String,
    /// Adresse UDP.
    pub addr: SocketAddr,
    /// Premier `NetId` de l'instance.
    pub net_id_base: u32,
}

/// Crée et lance un serveur d'instance (fourni par l'hôte du cluster).
pub type InstanceSpawner =
    Arc<dyn Fn(InstanceRequest) -> Result<InstanceInfo, ShardError> + Send + Sync>;

/// Bilan d'un transfert demandé (outil MCP `transfer_player`).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TransferReport {
    /// Identifiant réseau.
    pub net_id: u32,
    /// Nom.
    pub name: String,
    /// Bot ou vrai joueur.
    pub bot: bool,
    /// Shard de départ.
    pub from: String,
    /// Shard d'arrivée.
    pub to: String,
    /// Position d'arrivée.
    pub position: [f32; 2],
}

#[derive(Debug)]
struct InstanceLife {
    created: Instant,
    empty_since: Option<Instant>,
    idle_close: Duration,
}

/// Sharding d'un serveur de jeu.
pub struct ShardNode {
    map: Arc<ClusterMap>,
    name: String,
    zone: Option<usize>,
    net_id_base: u32,
    addr: Option<SocketAddr>,
    link: Box<dyn ShardLink>,
    replication: ReplicationRegistry,
    ghosts: HashMap<u32, GhostEntry>,
    sent_ghosts: HashMap<String, HashSet<u32>>,
    peers: BTreeMap<String, (ShardStatus, Instant)>,
    stats: ShardStats,
    tick: u64,
    tick_times: VecDeque<f64>,
    close: Option<Option<String>>,
    instance: Option<InstanceLife>,
    spawner: Option<InstanceSpawner>,
    weather: WeatherLink,
}

impl ShardNode {
    /// Shard de la zone qui porte le nom du lien.
    ///
    /// # Errors
    /// [`ShardError::UnknownShard`] si la carte n'a pas de zone de ce nom.
    pub fn zone(map: Arc<ClusterMap>, link: Box<dyn ShardLink>) -> Result<Self, ShardError> {
        let index = map.zone_index(link.name())?;
        let base = ClusterMap::zone_net_id_base(index);
        Ok(Self::with(map, link, Some(index), base, None))
    }

    /// Shard d'instance n° `number` (nom du lien).
    #[must_use]
    pub fn instance(map: Arc<ClusterMap>, link: Box<dyn ShardLink>, number: u32) -> Self {
        let idle = Duration::from_secs_f32(map.instances.idle_close_secs.max(0.0));
        let base = ClusterMap::instance_net_id_base(number);
        let life = InstanceLife {
            created: Instant::now(),
            empty_since: None,
            idle_close: idle,
        };
        Self::with(map, link, None, base, Some(life))
    }

    fn with(
        map: Arc<ClusterMap>,
        link: Box<dyn ShardLink>,
        zone: Option<usize>,
        net_id_base: u32,
        instance: Option<InstanceLife>,
    ) -> Self {
        Self {
            map,
            name: link.name().to_owned(),
            zone,
            net_id_base,
            addr: None,
            link,
            replication: ReplicationRegistry::base(),
            ghosts: HashMap::new(),
            sent_ghosts: HashMap::new(),
            peers: BTreeMap::new(),
            stats: ShardStats::default(),
            tick: 0,
            tick_times: VecDeque::new(),
            close: None,
            instance,
            spawner: None,
            weather: WeatherLink::default(),
        }
    }

    /// Branche ce shard sur `net` : plage de `NetId` et adresse publiée.
    pub fn attach(&mut self, net: &mut NetServer) {
        net.set_net_id_base(self.net_id_base);
        self.addr = net.local_addr();
    }

    /// Nom du shard.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Zone ou instance.
    #[must_use]
    pub fn kind(&self) -> ShardKind {
        if self.zone.is_some() {
            ShardKind::Zone
        } else {
            ShardKind::Instance
        }
    }

    /// Carte des zones.
    #[must_use]
    pub fn map(&self) -> &ClusterMap {
        &self.map
    }

    /// Indice de la zone (aucun pour une instance).
    #[must_use]
    pub fn zone_index(&self) -> Option<usize> {
        self.zone
    }

    /// Premier `NetId` de ce shard.
    #[must_use]
    pub fn net_id_base(&self) -> u32 {
        self.net_id_base
    }

    /// Adresse UDP publiée.
    #[must_use]
    pub fn addr(&self) -> Option<SocketAddr> {
        self.addr
    }

    /// Compteurs.
    #[must_use]
    pub fn stats(&self) -> ShardStats {
        self.stats
    }

    /// Fantômes reçus des voisins.
    #[must_use]
    pub fn ghost_count(&self) -> usize {
        self.ghosts.len()
    }

    /// Octets envoyés sur le lien entre shards.
    #[must_use]
    pub fn link_bytes(&self) -> u64 {
        self.link.bytes_sent()
    }

    /// Branche la création d'instances (hôte du cluster).
    pub fn set_spawner(&mut self, spawner: InstanceSpawner) {
        self.spawner = Some(spawner);
    }

    /// Note la durée d'un tick (mesures publiées).
    pub fn record_tick(&mut self, duration: Duration) {
        self.tick_times.push_back(duration.as_secs_f64() * 1000.0);
        while self.tick_times.len() > TICK_WINDOW {
            self.tick_times.pop_front();
        }
    }

    /// État de ce shard.
    #[must_use]
    pub fn status(&self, net: &NetServer) -> ShardStatus {
        let n = self.tick_times.len().max(1) as f64;
        ShardStatus {
            name: self.name.clone(),
            kind: self.kind(),
            addr: self.addr,
            players: net.player_count() + net.arrival_count(),
            bots: net.bot_count(),
            ghosts: self.ghosts.len(),
            tick: self.tick,
            tick_ms_avg: self.tick_times.iter().sum::<f64>() / n,
            tick_ms_max: self.tick_times.iter().copied().fold(0.0, f64::max),
            transfers_in: self.stats.transfers_in,
            transfers_out: self.stats.transfers_out,
        }
    }

    /// État de tout le cluster vu d'ici : ce shard puis les autres (dernier état reçu, avec
    /// son âge en secondes).
    #[must_use]
    pub fn cluster_status(&self, net: &NetServer) -> Vec<(ShardStatus, f64)> {
        let peers = self.link.peers();
        let mut out = vec![(self.status(net), 0.0)];
        out.extend(
            self.peers
                .iter()
                .filter(|(name, _)| peers.contains(name))
                .map(|(_, (s, at))| (s.clone(), at.elapsed().as_secs_f64())),
        );
        out
    }

    fn known_shards(&self) -> String {
        let mut names = vec![self.name.clone()];
        names.extend(self.link.peers());
        names.join(", ")
    }

    /// Adresse UDP du shard `name` (état publié, sinon carte).
    fn addr_of(&self, name: &str) -> Option<SocketAddr> {
        if let Some((status, _)) = self.peers.get(name)
            && let Some(addr) = status.addr
        {
            return Some(addr);
        }
        self.map
            .zones
            .iter()
            .find(|z| z.name == name)
            .map(|z| z.addr)
            .filter(|a| a.port() != 0)
    }

    fn reachable(&self, name: &str) -> bool {
        self.link.peers().iter().any(|p| p == name)
    }

    /// Transferts aux frontières, fantômes pour les voisins, état. À appeler après la
    /// logique du tick.
    pub fn outgoing(
        &mut self,
        net: &mut NetServer,
        world: &mut World,
        registry: &ComponentRegistry,
    ) {
        self.tick += 1;
        let peers: HashSet<String> = self.link.peers().into_iter().collect();
        // Instance en fermeture : tout le monde repart vers la zone demandée.
        if let Some(Some(return_to)) = self.close.clone() {
            let spawn = self
                .map
                .zone_index(&return_to)
                .map(|i| self.map.zones[i].spawn_point())
                .unwrap_or_default();
            for v in net.owned_viewers(world) {
                if v.arriving || !peers.contains(&return_to) {
                    continue;
                }
                let spread = Vec2::new((v.net_id % 7) as f32, (v.net_id / 7 % 7) as f32);
                if let Err(e) = self.handoff(
                    net,
                    world,
                    registry,
                    v.net_id,
                    &return_to,
                    Some(spawn + spread),
                    false,
                ) {
                    eprintln!("shard {} : {e}", self.name);
                }
            }
        }
        if let Some(zone) = self.zone {
            for v in net.owned_viewers(world) {
                if v.arriving {
                    continue;
                }
                let Some(target) = self.map.next_owner(zone, v.position) else {
                    continue;
                };
                let to = self.map.zones[target].name.clone();
                let needs_addr = !v.bot && self.addr_of(&to).is_none();
                if !peers.contains(&to) || needs_addr {
                    self.stats.blocked += 1;
                    continue;
                }
                if let Err(e) = self.handoff(net, world, registry, v.net_id, &to, None, true) {
                    eprintln!("shard {} : {e}", self.name);
                }
            }
            self.send_ghosts(net, world, registry, zone, &peers);
            self.send_weather(net, world, zone, &peers);
        }
        if self.tick % STATUS_TICKS == 1 {
            let status = ShardMessage::Status(self.status(net));
            for peer in &peers {
                let _ = self.link.send(peer, &status);
            }
        }
    }

    /// Phase 159 : le même ciel dans toutes les zones du monde.
    fn send_weather(
        &mut self,
        net: &NetServer,
        world: &mut World,
        zone: usize,
        peers: &HashSet<String>,
    ) {
        let zones = &self.map.zones;
        let zones: HashSet<String> = zones
            .iter()
            .map(|z| z.name.clone())
            .filter(|name| *name != self.name && peers.contains(name))
            .collect();
        let step = (1.0 / net.config().tick_rate.max(1.0)) as f32;
        if let Some((weather, to)) = self.weather.publish(world, zone, &zones, step) {
            let message = ShardMessage::Weather(Box::new(weather));
            for name in &to {
                if let Err(e) = self.link.send(name, &message) {
                    eprintln!("shard {} : {e}", self.name);
                }
            }
        }
    }

    fn send_ghosts(
        &mut self,
        net: &NetServer,
        world: &World,
        registry: &ComponentRegistry,
        zone: usize,
        peers: &HashSet<String>,
    ) {
        let mut batches: BTreeMap<usize, Vec<GhostState>> = BTreeMap::new();
        for v in net.owned_viewers(world) {
            for target in self.map.ghost_targets(zone, v.position) {
                let to = &self.map.zones[target].name;
                let fresh = !self
                    .sent_ghosts
                    .get(to)
                    .is_some_and(|s| s.contains(&v.net_id));
                let rotation = world.get::<Transform>(v.entity).map_or(0.0, |t| t.rotation);
                let layer = world.get::<Layer>(v.entity).map_or(0, |l| l.0);
                batches.entry(target).or_default().push(GhostState {
                    net_id: v.net_id,
                    position: v.position,
                    rotation,
                    layer,
                    components: fresh
                        .then(|| self.replication.serialize(world, registry, v.entity, false)),
                });
            }
        }
        for (target, zone_def) in self.map.zones.iter().enumerate() {
            if target == zone || !peers.contains(&zone_def.name) {
                continue;
            }
            let ghosts = batches.remove(&target).unwrap_or_default();
            self.sent_ghosts.insert(
                zone_def.name.clone(),
                ghosts.iter().map(|g| g.net_id).collect(),
            );
            let message = ShardMessage::Ghosts {
                tick: self.tick,
                ghosts,
            };
            if let Err(e) = self.link.send(&zone_def.name, &message) {
                eprintln!("shard {} : {e}", self.name);
            }
        }
    }

    /// Envoie le joueur / bot `net_id` au shard `to`. `keep_ghost` : l'entité reste ici en
    /// fantôme (frontière) ; sinon elle disparaît (instance, téléportation).
    #[allow(clippy::too_many_arguments)]
    fn handoff(
        &mut self,
        net: &mut NetServer,
        world: &mut World,
        registry: &ComponentRegistry,
        net_id: u32,
        to: &str,
        position: Option<Vec2>,
        keep_ghost: bool,
    ) -> Result<ExportedViewer, ShardError> {
        let addr = self.addr_of(to);
        let (entity, mut state) = net.export_viewer(world, net_id, addr)?;
        if let Some(p) = position {
            state.position = p;
        }
        let components: SerializedComponents =
            self.replication.serialize(world, registry, entity, false);
        if keep_ghost {
            world.entity_mut(entity).insert(Ghost {
                owner: to.to_owned(),
            });
            self.ghosts.insert(
                net_id,
                GhostEntry {
                    entity,
                    owner: to.to_owned(),
                    missed: 0,
                },
            );
        } else {
            world.despawn(entity);
        }
        if matches!(state.kind, ExportedKind::Player { .. }) {
            self.stats.players_out += 1;
        }
        self.stats.transfers_out += 1;
        self.link.send(
            to,
            &ShardMessage::Handoff {
                viewer: state.clone(),
                components,
            },
        )?;
        Ok(state)
    }

    /// Transferts reçus (d'abord), fantômes des voisins, états, demandes de fermeture. À
    /// appeler juste avant la réplication.
    pub fn incoming(
        &mut self,
        net: &mut NetServer,
        world: &mut World,
        registry: &ComponentRegistry,
    ) {
        let messages = self.link.receive();
        if messages.is_empty() {
            return;
        }
        let mut owned: HashSet<u32> = net.owned_viewers(world).iter().map(|v| v.net_id).collect();
        for (from, message) in messages {
            match message {
                ShardMessage::Handoff { viewer, components } => {
                    if let Err(e) =
                        self.accept_handoff(net, world, registry, viewer, components, &mut owned)
                    {
                        eprintln!("shard {} : transfert de « {from} » refusé : {e}", self.name);
                    }
                }
                ShardMessage::Ghosts { ghosts, .. } => {
                    self.apply_ghosts(world, registry, &from, ghosts, &owned);
                }
                ShardMessage::Status(status) => {
                    self.peers
                        .insert(status.name.clone(), (status, Instant::now()));
                }
                ShardMessage::Weather(weather) => {
                    if self.zone.is_some()
                        && let Some(ours) = self.weather.receive(world, *weather)
                    {
                        let _ = self
                            .link
                            .send(&from, &ShardMessage::Weather(Box::new(ours)));
                    }
                }
                ShardMessage::Close { return_to } => {
                    if self.instance.is_some() {
                        self.close = Some(return_to);
                    }
                }
            }
        }
    }

    fn accept_handoff(
        &mut self,
        net: &mut NetServer,
        world: &mut World,
        registry: &ComponentRegistry,
        viewer: ExportedViewer,
        components: SerializedComponents,
        owned: &mut HashSet<u32>,
    ) -> Result<(), ShardError> {
        let net_id = viewer.net_id;
        if owned.contains(&net_id) {
            return Err(ShardError::Transfer(format!(
                "{} ({net_id}) est déjà possédé par ce shard",
                viewer.name
            )));
        }
        let entity = match self.ghosts.remove(&net_id) {
            Some(ghost) if world.get_entity(ghost.entity).is_ok() => {
                world.entity_mut(ghost.entity).remove::<Ghost>();
                ghost.entity
            }
            _ => world.spawn_empty().id(),
        };
        if let Ok(mut e) = world.get_entity_mut(entity) {
            for (name, value) in components {
                let _ = registry.insert(&mut e, &name, value);
            }
        }
        match viewer.kind {
            ExportedKind::Bot { .. } => net.import_bot(world, entity, viewer)?,
            ExportedKind::Player { .. } => net.expect_player(world, entity, viewer)?,
        };
        owned.insert(net_id);
        self.stats.transfers_in += 1;
        Ok(())
    }

    fn apply_ghosts(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        from: &str,
        ghosts: Vec<GhostState>,
        owned: &HashSet<u32>,
    ) {
        let mut seen = HashSet::with_capacity(ghosts.len());
        for g in ghosts {
            if owned.contains(&g.net_id) {
                continue; // déjà à nous (transfert croisé)
            }
            seen.insert(g.net_id);
            let entity = match self.ghosts.get_mut(&g.net_id) {
                Some(entry) if world.get_entity(entry.entity).is_ok() => {
                    entry.owner = from.to_owned();
                    entry.missed = 0;
                    entry.entity
                }
                _ => {
                    let entity = world
                        .spawn((
                            Transform::from_xy(g.position.x, g.position.y),
                            Replicated,
                            NetId(g.net_id),
                            Ghost {
                                owner: from.to_owned(),
                            },
                        ))
                        .id();
                    self.ghosts.insert(
                        g.net_id,
                        GhostEntry {
                            entity,
                            owner: from.to_owned(),
                            missed: 0,
                        },
                    );
                    self.stats.ghosts_spawned += 1;
                    entity
                }
            };
            let Ok(mut e) = world.get_entity_mut(entity) else {
                continue;
            };
            if let Some(components) = g.components {
                for (name, value) in components {
                    let _ = registry.insert(&mut e, &name, value);
                }
            }
            let mut transform = e.get::<Transform>().copied().unwrap_or_default();
            transform.translation = g.position;
            transform.rotation = g.rotation;
            e.insert((
                transform,
                Ghost {
                    owner: from.to_owned(),
                },
            ));
            if g.layer == 0 {
                e.remove::<Layer>();
            } else {
                e.insert(Layer(g.layer));
            }
        }
        let mut gone = Vec::new();
        for (net_id, entry) in &mut self.ghosts {
            if entry.owner == from && !seen.contains(net_id) {
                entry.missed += 1;
                if entry.missed >= GHOST_MISSES {
                    gone.push(*net_id);
                }
            }
        }
        for net_id in gone {
            if let Some(entry) = self.ghosts.remove(&net_id) {
                world.despawn(entry.entity);
                self.stats.ghosts_removed += 1;
            }
        }
    }

    /// Envoie tout de suite le joueur / bot `net_id` vers le shard `to` (zone ou instance),
    /// à `position` (défaut : sa position s'il reste dans la zone visée, sinon le point
    /// d'apparition de la zone, ou l'origine d'une instance).
    ///
    /// # Errors
    /// Shard inconnu (liste des shards), joueur absent de ce shard (identifiants existants),
    /// adresse du shard pas encore connue.
    pub fn transfer(
        &mut self,
        net: &mut NetServer,
        world: &mut World,
        registry: &ComponentRegistry,
        net_id: u32,
        to: &str,
        position: Option<Vec2>,
    ) -> Result<TransferReport, ShardError> {
        if to == self.name {
            return Err(ShardError::Transfer(format!(
                "{net_id} est déjà sur « {to} » ; shards : {}",
                self.known_shards()
            )));
        }
        if !self.reachable(to) {
            return Err(ShardError::UnknownShard {
                name: to.to_owned(),
                known: self.known_shards(),
            });
        }
        let owned = net.owned_viewers(world);
        let Some(current) = owned.iter().find(|v| v.net_id == net_id && !v.arriving) else {
            let ids: Vec<u32> = owned.iter().take(20).map(|v| v.net_id).collect();
            return Err(ShardError::Transfer(format!(
                "aucun joueur ni bot n° {net_id} sur le shard « {} » ; identifiants présents (20 premiers) : {ids:?}",
                self.name
            )));
        };
        let target = match self.map.zone_index(to) {
            Ok(i) => {
                let zone = &self.map.zones[i];
                position.unwrap_or_else(|| {
                    if zone.rect().contains(current.position) {
                        current.position
                    } else {
                        zone.spawn_point()
                    }
                })
            }
            Err(_) => position.unwrap_or(Vec2::ZERO),
        };
        if !current.bot && self.addr_of(to).is_none() {
            return Err(ShardError::Transfer(format!(
                "adresse UDP du shard « {to} » pas encore connue ; réessayer dans une seconde"
            )));
        }
        let (name, bot) = (current.name.clone(), current.bot);
        self.handoff(net, world, registry, net_id, to, Some(target), false)?;
        Ok(TransferReport {
            net_id,
            name,
            bot,
            from: self.name.clone(),
            to: to.to_owned(),
            position: [target.x, target.y],
        })
    }

    /// Crée une instance (shard dédié) nommée `name`, avec `scene` si donnée.
    ///
    /// # Errors
    /// Nom invalide ou déjà pris, trop d'instances, pas d'hôte capable d'en créer.
    pub fn create_instance(
        &mut self,
        name: &str,
        scene: Option<PathBuf>,
    ) -> Result<InstanceInfo, ShardError> {
        if !is_valid_shard_name(name) {
            return Err(ShardError::Instance(format!(
                "nom « {name} » invalide : lettres, chiffres, _ et - seulement (48 au plus)"
            )));
        }
        if name == self.name || self.reachable(name) {
            return Err(ShardError::Instance(format!(
                "le nom « {name} » est déjà pris ; shards : {}",
                self.known_shards()
            )));
        }
        let open = self
            .link
            .peers()
            .iter()
            .filter(|p| self.map.zone_index(p).is_err())
            .count();
        if open >= self.map.instances.max {
            return Err(ShardError::Instance(format!(
                "{open} instances ouvertes : {} au plus (instances.max du .secluster) ; en fermer une avec close_instance",
                self.map.instances.max
            )));
        }
        let Some(spawner) = self.spawner.clone() else {
            return Err(ShardError::Instance(
                "ce serveur ne peut pas créer d'instance : lancer le serveur en mode cluster (--cluster F.secluster)"
                    .to_owned(),
            ));
        };
        let request = InstanceRequest {
            name: name.to_owned(),
            scene,
            number: self.link.next_instance_number(),
        };
        let info = spawner(request)?;
        // Adresse connue tout de suite : on peut y envoyer des joueurs sans attendre son état.
        self.peers.insert(
            info.name.clone(),
            (
                ShardStatus {
                    name: info.name.clone(),
                    kind: ShardKind::Instance,
                    addr: Some(info.addr),
                    players: 0,
                    bots: 0,
                    ghosts: 0,
                    tick: 0,
                    tick_ms_avg: 0.0,
                    tick_ms_max: 0.0,
                    transfers_in: 0,
                    transfers_out: 0,
                },
                Instant::now(),
            ),
        );
        Ok(info)
    }

    /// Demande la fermeture de l'instance `name` ; ses occupants partent vers `return_to`.
    ///
    /// # Errors
    /// Instance inconnue (liste), zone `return_to` inconnue, instance occupée sans
    /// `return_to`.
    pub fn close_instance(
        &mut self,
        name: &str,
        return_to: Option<&str>,
    ) -> Result<(), ShardError> {
        if self.map.zone_index(name).is_ok() || name == self.name || !self.reachable(name) {
            let instances: Vec<String> = self
                .link
                .peers()
                .into_iter()
                .filter(|p| self.map.zone_index(p).is_err())
                .collect();
            return Err(ShardError::Instance(format!(
                "« {name} » n'est pas une instance ouverte ; instances : [{}]",
                instances.join(", ")
            )));
        }
        if let Some(zone) = return_to {
            self.map.zone_index(zone)?;
        }
        let occupants = self.peers.get(name).map_or(0, |(s, _)| s.players + s.bots);
        if occupants > 0 && return_to.is_none() {
            return Err(ShardError::Instance(format!(
                "l'instance « {name} » a encore {occupants} occupant(s) ; passer return_to = une zone ({}) pour les y renvoyer",
                self.map.zone_names()
            )));
        }
        self.link.send(
            name,
            &ShardMessage::Close {
                return_to: return_to.map(str::to_owned),
            },
        )
    }

    /// Instance : `true` quand elle doit s'arrêter (fermeture demandée et vide, ou vide
    /// depuis `idle_close_secs`). Toujours `false` pour une zone.
    pub fn should_close(&mut self, net: &NetServer, world: &World) -> bool {
        let empty = net.owned_viewers(world).is_empty();
        let closing = self.close.is_some();
        let Some(life) = self.instance.as_mut() else {
            return false;
        };
        if !empty {
            life.empty_since = None;
            return false;
        }
        if closing {
            return true;
        }
        let since = *life.empty_since.get_or_insert(life.created);
        since.elapsed() >= life.idle_close
    }
}

/// Ajoute `count` bots voyageurs dans la zone `zone` : ils apparaissent dans son rectangle
/// et vont de point en point dans **tout** le monde (ils traversent les frontières).
/// Renvoie leurs identifiants.
pub fn spawn_travelers(
    net: &mut NetServer,
    world: &mut World,
    map: &ClusterMap,
    zone: usize,
    count: usize,
    seed: u64,
) -> Vec<u32> {
    let Some(def) = map.zones.get(zone) else {
        return Vec::new();
    };
    let bounds = map.bounds();
    let rect = def.rect();
    (0..count)
        .map(|k| {
            let bot_seed = seed
                .wrapping_mul(1_000_003)
                .wrapping_add((zone as u64) << 32)
                .wrapping_add(k as u64 + 1);
            // Position de départ tirée dans la zone par un second cerveau (même générateur).
            let mut placer = BotBrain::new(bot_seed ^ 0xA5A5, rect.min, rect.max);
            let position = rect.clamp(placer.random_position());
            let brain = BotBrain::traveler(bot_seed, bounds.min, bounds.max);
            net.spawn_bot_with(world, brain, position)
        })
        .collect()
}
