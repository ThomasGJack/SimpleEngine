//! Phase 34 : transfert de joueurs et de bots d'un shard (serveur de zone ou d'instance) à
//! un autre, sans coupure.
//!
//! - [`NetServer::export_viewer`] retire un joueur / bot de ce serveur et renvoie son état
//!   sérialisable ([`ExportedViewer`]) ; pour un vrai joueur, le message
//!   [`ServerMessage::Transfer`] lui donne l'adresse du nouveau serveur. L'entité reste
//!   dans le monde (l'appelant en fait un « fantôme » piloté par le nouveau propriétaire) :
//!   les autres joueurs de ce serveur ne la voient ni disparaître ni réapparaître.
//! - [`NetServer::import_bot`] / [`NetServer::expect_player`] l'accueillent de l'autre côté,
//!   avec **le même `NetId`** (identifiants uniques dans tout le cluster grâce à
//!   [`NetServer::set_net_id_base`]) : le monde miroir du client reste cohérent.
//! - Un joueur attendu ([`Arrival`]) garde ses entrées non appliquées et le numéro de la
//!   dernière appliquée : quand son client se connecte avec le jeton, le serveur reprend la
//!   suite exacte des entrées, la réconciliation du client ne voit aucun écart.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::{Duration, Instant};

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec2;
use se_ecs::{Name, Sprite, Transform};
use serde::{Deserialize, Serialize};

use super::{
    Bot, NetServer, PlayerSession, ServerEvent, Session, SessionToken, SlotState, Viewer,
    ViewerKind,
};
use crate::NetError;
use crate::bots::BotBrain;
use crate::layer::{DEFAULT_LAYER, Layer};
use crate::movement::{MoveInput, NetId, Player, Replicated};
use crate::protocol::{PROTOCOL_VERSION, ServerMessage};

/// Écart entre les plages de `NetId` de deux shards (shard n° `i` : à partir de
/// `(i + 1) × NET_ID_STRIDE`).
pub const NET_ID_STRIDE: u32 = 1 << 20;
/// Un joueur transféré qui ne se connecte pas dans ce délai est sauvegardé puis retiré.
pub const ARRIVAL_TIMEOUT: Duration = Duration::from_secs(15);
/// Délai laissé au client transféré pour quitter l'ancien serveur avant d'être coupé.
const TRANSFER_GRACE: Duration = Duration::from_secs(5);

/// Ce qui distingue un joueur d'un bot dans un transfert.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExportedKind {
    /// Bot : son cerveau continue la même marche sur le nouveau serveur.
    Bot {
        /// Cerveau (générateur pseudo-aléatoire compris).
        brain: BotBrain,
    },
    /// Vrai joueur.
    Player {
        /// Jeton de session présenté par le client au nouveau serveur.
        session_token: SessionToken,
        /// Indice de couleur (stable).
        color_index: u64,
        /// Numéro de la dernière entrée appliquée.
        last_input: u32,
        /// Entrées reçues mais pas encore appliquées (numéro, entrée).
        inputs: Vec<(u32, MoveInput)>,
        /// État de jeu de l'avatar (inventaire, argent…).
        #[serde(default)]
        state: serde_json::Value,
    },
}

/// État complet d'un joueur / bot transféré (sérialisable : il passe par le lien entre
/// shards).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportedViewer {
    /// Identifiant réseau (conservé d'un shard à l'autre).
    pub net_id: u32,
    /// Nom affiché.
    pub name: String,
    /// Position (m).
    pub position: Vec2,
    /// Rotation (rad).
    pub rotation: f32,
    /// Couche.
    pub layer: u32,
    /// Bot ou joueur.
    pub kind: ExportedKind,
}

/// Joueur transféré attendu sur ce serveur (son client n'est pas encore connecté).
#[derive(Debug, Clone)]
pub struct Arrival {
    net_id: u32,
    entity: Entity,
    name: String,
    color_index: u64,
    last_input: u32,
    inputs: Vec<(u32, MoveInput)>,
    since: Instant,
}

/// Joueur, bot ou joueur attendu possédé par ce serveur (outil de sharding).
#[derive(Debug, Clone, PartialEq)]
pub struct OwnedViewer {
    /// Identifiant réseau.
    pub net_id: u32,
    /// Entité.
    pub entity: Entity,
    /// Position (m).
    pub position: Vec2,
    /// `true` pour un bot.
    pub bot: bool,
    /// `true` pour un joueur transféré dont le client n'est pas encore arrivé.
    pub arriving: bool,
    /// Nom.
    pub name: String,
}

impl NetServer {
    /// Fait commencer les `NetId` de ce serveur à `base` (au moins) : chaque shard d'un
    /// cluster a sa plage ([`NET_ID_STRIDE`]), un identifiant reste unique quand l'entité
    /// change de shard. Un joueur transféré peut alors arriver avant son état, envoyé par
    /// l'autre serveur : il est attendu un instant.
    pub fn set_net_id_base(&mut self, base: u32) {
        self.next_net_id = self.next_net_id.max(base);
        self.in_cluster = true;
    }

    /// Joueurs, bots et joueurs attendus de ce serveur, triés par identifiant.
    #[must_use]
    pub fn owned_viewers(&self, world: &World) -> Vec<OwnedViewer> {
        let position = |entity: Entity| {
            world
                .get::<Transform>(entity)
                .map_or(Vec2::ZERO, |t| t.translation)
        };
        let mut out: Vec<OwnedViewer> = self
            .viewers
            .iter()
            .map(|(net_id, v)| OwnedViewer {
                net_id: *net_id,
                entity: v.entity,
                position: position(v.entity),
                bot: matches!(v.kind, ViewerKind::Bot { .. }),
                arriving: false,
                name: v.name.clone(),
            })
            .collect();
        out.extend(self.arrivals.values().map(|a| OwnedViewer {
            net_id: a.net_id,
            entity: a.entity,
            position: position(a.entity),
            bot: false,
            arriving: true,
            name: a.name.clone(),
        }));
        out.sort_unstable_by_key(|v| v.net_id);
        out
    }

    /// Joueurs transférés attendus (client pas encore connecté).
    #[must_use]
    pub fn arrival_count(&self) -> usize {
        self.arrivals.len()
    }

    /// Ajoute un bot avec ce cerveau, à `position`. Renvoie son identifiant.
    pub fn spawn_bot_with(&mut self, world: &mut World, brain: BotBrain, position: Vec2) -> u32 {
        self.next_bot += 1;
        let name = format!("bot_{:04}", self.next_bot);
        let color = [0.75, 0.75, 0.8, 1.0];
        let (net_id, entity) = self.spawn_avatar(world, &name, position, color, 0);
        world.entity_mut(entity).insert(Bot);
        let ring = self.ring_len();
        self.viewers.insert(
            net_id,
            Viewer::new(
                entity,
                name,
                ViewerKind::Bot { brain },
                ring,
                self.config.client_budget_bytes_per_sec,
            ),
        );
        net_id
    }

    /// Retire le joueur / bot `net_id` de ce serveur et renvoie son entité et son état.
    ///
    /// Pour un vrai joueur, `transfer_to` est l'adresse UDP du nouveau serveur : le client
    /// reçoit [`ServerMessage::Transfer`] et s'y connecte seul. L'entité n'est **pas**
    /// supprimée (marqueurs `Player` / `Bot` retirés) : à l'appelant d'en faire un fantôme ou
    /// de la supprimer.
    ///
    /// # Errors
    /// [`NetError::Handoff`] si `net_id` n'est ni un joueur ni un bot de ce serveur (la liste
    /// des identifiants existants est donnée), ou si l'adresse manque pour un vrai joueur.
    pub fn export_viewer(
        &mut self,
        world: &mut World,
        net_id: u32,
        transfer_to: Option<SocketAddr>,
    ) -> Result<(Entity, ExportedViewer), NetError> {
        let Some(viewer) = self.viewers.get(&net_id) else {
            let mut known: Vec<u32> = self.viewers.keys().copied().take(20).collect();
            known.sort_unstable();
            return Err(NetError::Handoff(format!(
                "aucun joueur ni bot n° {net_id} sur ce serveur ; identifiants existants (20 premiers) : {known:?}"
            )));
        };
        let entity = viewer.entity;
        let last_input = viewer.last_applied;
        let inputs: Vec<(u32, MoveInput)> = viewer.inputs.iter().map(|(s, i)| (*s, *i)).collect();
        let (brain, remote) = match &viewer.kind {
            ViewerKind::Bot { brain } => (Some(brain.clone()), None),
            ViewerKind::Remote { client_id } => (None, Some(*client_id)),
        };
        let kind = match (brain, remote) {
            (Some(brain), _) => ExportedKind::Bot { brain },
            (None, client_id) => {
                let client_id = client_id.unwrap_or_default();
                let Some(addr) = transfer_to else {
                    return Err(NetError::Handoff(format!(
                        "le joueur {net_id} est un vrai client : il faut l'adresse UDP du serveur de destination"
                    )));
                };
                let token = match self.clients.get(&client_id).map(|s| &s.state) {
                    Some(SlotState::Playing { token, .. }) => token.clone(),
                    _ => {
                        return Err(NetError::Handoff(format!(
                            "le joueur {net_id} n'a pas terminé sa connexion"
                        )));
                    }
                };
                let session = self.sessions.remove(&token);
                let state = self.capture_state(world, entity).unwrap_or_default();
                let color_index = session.as_ref().map_or(0, |s| s.color_index);
                self.send_reliable(
                    client_id,
                    &ServerMessage::Transfer {
                        addr,
                        session_token: token.clone(),
                    },
                );
                if let Some(slot) = self.clients.get_mut(&client_id) {
                    slot.state = SlotState::Transferred {
                        at: Instant::now() + TRANSFER_GRACE,
                    };
                }
                ExportedKind::Player {
                    session_token: token,
                    color_index,
                    last_input,
                    inputs,
                    state,
                }
            }
        };
        let Some(viewer) = self.viewers.remove(&net_id) else {
            return Err(NetError::Handoff(format!("joueur {net_id} disparu")));
        };
        let transform = world
            .get::<Transform>(viewer.entity)
            .copied()
            .unwrap_or_default();
        let layer = world
            .get::<Layer>(viewer.entity)
            .map_or(DEFAULT_LAYER, |l| l.0);
        if let Ok(mut entity) = world.get_entity_mut(viewer.entity) {
            entity.remove::<(Player, Bot)>();
        }
        Ok((
            viewer.entity,
            ExportedViewer {
                net_id,
                name: viewer.name,
                position: transform.translation,
                rotation: transform.rotation,
                layer,
                kind,
            },
        ))
    }

    /// Prépare `entity` (fantôme promu ou entité neuve) pour un joueur / bot transféré :
    /// `NetId`, `Replicated`, `Transform`, `Layer`, nom et sprite s'il n'en a pas.
    fn adopt_entity(&self, world: &mut World, entity: Entity, state: &ExportedViewer) {
        let has_sprite = world.get::<Sprite>(entity).is_some();
        let sprite = Sprite::new(self.config.player_sprite.clone());
        let Ok(mut e) = world.get_entity_mut(entity) else {
            return;
        };
        let mut transform = e.get::<Transform>().copied().unwrap_or_default();
        transform.translation = state.position;
        transform.rotation = state.rotation;
        e.insert((
            transform,
            NetId(state.net_id),
            Replicated,
            Name::new(&state.name),
        ));
        if !has_sprite {
            e.insert(sprite);
        }
        if state.layer == DEFAULT_LAYER {
            e.remove::<Layer>();
        } else {
            e.insert(Layer(state.layer));
        }
    }

    /// Accueille un bot transféré dans `entity` (voir [`Self::export_viewer`]).
    ///
    /// # Errors
    /// [`NetError::Handoff`] si l'état n'est pas celui d'un bot.
    pub fn import_bot(
        &mut self,
        world: &mut World,
        entity: Entity,
        state: ExportedViewer,
    ) -> Result<u32, NetError> {
        let ExportedKind::Bot { brain } = state.kind.clone() else {
            return Err(NetError::Handoff(format!(
                "{} ({}) est un joueur : utiliser expect_player",
                state.name, state.net_id
            )));
        };
        self.adopt_entity(world, entity, &state);
        if let Ok(mut e) = world.get_entity_mut(entity) {
            e.insert((
                Bot,
                Player {
                    client_id: 0,
                    name: state.name.clone(),
                },
            ));
        }
        let ring = self.ring_len();
        self.viewers.insert(
            state.net_id,
            Viewer::new(
                entity,
                state.name,
                ViewerKind::Bot { brain },
                ring,
                self.config.client_budget_bytes_per_sec,
            ),
        );
        Ok(state.net_id)
    }

    /// Attend le client d'un joueur transféré : son avatar (`entity`) est en place tout de
    /// suite, immobile jusqu'à l'arrivée du client avec son jeton.
    ///
    /// # Errors
    /// [`NetError::Handoff`] si l'état n'est pas celui d'un joueur.
    pub fn expect_player(
        &mut self,
        world: &mut World,
        entity: Entity,
        state: ExportedViewer,
    ) -> Result<u32, NetError> {
        let ExportedKind::Player {
            session_token,
            color_index,
            last_input,
            inputs,
            state: kept,
        } = state.kind.clone()
        else {
            return Err(NetError::Handoff(format!(
                "{} ({}) est un bot : utiliser import_bot",
                state.name, state.net_id
            )));
        };
        self.adopt_entity(world, entity, &state);
        if let Ok(mut e) = world.get_entity_mut(entity) {
            e.insert(Player {
                client_id: 0,
                name: state.name.clone(),
            });
        }
        self.restore_state(world, entity, &kept);
        self.next_color = self.next_color.max(color_index + 1);
        self.arrivals.insert(
            session_token,
            Arrival {
                net_id: state.net_id,
                entity,
                name: state.name,
                color_index,
                last_input,
                inputs,
                since: Instant::now(),
            },
        );
        Ok(state.net_id)
    }

    /// Le client d'un joueur attendu se présente avec son jeton : il reprend son avatar.
    pub(super) fn accept_arrival(
        &mut self,
        client_id: u64,
        token: SessionToken,
        world: &mut World,
    ) {
        let Some(arrival) = self.arrivals.remove(&token) else {
            return;
        };
        let position = world
            .get::<Transform>(arrival.entity)
            .map_or(Vec2::ZERO, |t| t.translation);
        let state = self
            .capture_state(world, arrival.entity)
            .unwrap_or_default();
        self.sessions.insert(
            token.clone(),
            Session {
                name: arrival.name.clone(),
                position,
                color_index: arrival.color_index,
                connected: true,
                left: Instant::now(),
                state,
            },
        );
        if let Some(mut player) = world.get_mut::<Player>(arrival.entity) {
            player.client_id = client_id;
        }
        let ring = self.ring_len();
        let mut viewer = Viewer::new(
            arrival.entity,
            arrival.name.clone(),
            ViewerKind::Remote { client_id },
            ring,
            self.config.client_budget_bytes_per_sec,
        );
        viewer.last_applied = arrival.last_input;
        viewer.inputs = arrival.inputs.into_iter().collect();
        self.viewers.insert(arrival.net_id, viewer);
        if let Some(slot) = self.clients.get_mut(&client_id) {
            slot.state = SlotState::Playing {
                net_id: arrival.net_id,
                token: token.clone(),
            };
        }
        let welcome = ServerMessage::Welcome {
            protocol_version: PROTOCOL_VERSION,
            client_id,
            player: arrival.net_id,
            session_token: token,
            tick_rate: self.config.tick_rate,
            player_speed: self.config.player_speed,
            resumed: true,
            walk_clip: self.config.is_3d().then(|| self.config.walk_clip.clone()),
            idle_clip: self.config.is_3d().then(|| self.config.idle_clip.clone()),
            character: self.walker.as_ref().map(|w| w.config()),
            smoothing: Some(self.config.smoothing),
        };
        self.send_reliable(client_id, &welcome);
        self.events.push(ServerEvent::PlayerJoined {
            client_id,
            name: arrival.name,
            net_id: arrival.net_id,
            resumed: true,
        });
    }

    /// Joueurs attendus depuis trop longtemps : sauvegardés (départ) puis retirés.
    pub(super) fn expire_arrivals(&mut self, world: &mut World) {
        if self.arrivals.is_empty() {
            return;
        }
        let expired: Vec<SessionToken> = self
            .arrivals
            .iter()
            .filter(|(_, a)| a.since.elapsed() > ARRIVAL_TIMEOUT)
            .map(|(t, _)| t.clone())
            .collect();
        let mut gone: HashMap<SessionToken, Arrival> = HashMap::new();
        for token in expired {
            if let Some(a) = self.arrivals.remove(&token) {
                gone.insert(token, a);
            }
        }
        for (token, a) in gone {
            let position = world
                .get::<Transform>(a.entity)
                .map_or(Vec2::ZERO, |t| t.translation);
            let state = self.capture_state(world, a.entity).unwrap_or_default();
            self.departed.push(PlayerSession {
                token,
                name: a.name,
                position,
                color_index: a.color_index,
                state,
            });
            world.despawn(a.entity);
        }
    }
}
