//! Phase 37 : entrée sur le serveur — mot de passe, comptes, liste blanche, file
//! d'attente. Sous-module de `server` (accès aux champs privés de [`NetServer`]).
//!
//! Ordre d'un `hello` accepté par le protocole :
//! 1. mot de passe (`[lobby] password`) ;
//! 2. preuve de compte → vérification sur le fil de l'`Authenticator` (état
//!    `Authenticating`, résultat lu au `receive` suivant) ;
//! 3. liste blanche, compte déjà connecté ;
//! 4. place libre et file vide → en jeu ; sinon file d'attente (message `queued` avec la
//!    position, renvoyé à chaque changement) ; file pleine → refus `server_full`.
//!
//! Dès qu'une place se libère (départ, bot retiré, `set_max_slots`), le premier de la
//! file entre (prioritaires d'abord, puis ordre d'arrivée). Les « bots de file »
//! ([`NetServer::join_bots`]) suivent exactement le même chemin que les vrais clients :
//! c'est ce qui permet de valider 1200 arrivées pour 1000 places.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use bevy_ecs::world::World;
use se_lobby::{
    AccountId, AccountProof, Accounts, Authenticator, JoinQueue, LobbyError, Whitelist,
    WhitelistCheck,
};
use subtle::ConstantTimeEq as _;

use super::{NetServer, SessionToken, SlotState};
use crate::NetError;
use crate::ServerConfig;
use crate::protocol::{RejectReason, ServerMessage};

/// Délai maximal de vérification d'un compte.
const AUTH_TIMEOUT: Duration = Duration::from_secs(20);
/// Entrées gardées dans le journal des admissions.
const MAX_ADMISSIONS: usize = 100_000;

/// Membre de la file d'attente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum QueueMember {
    /// Vraie connexion (identifiant `renet2`).
    Remote(u64),
    /// Bot de file (numéro d'arrivée parmi les bots de file).
    Bot(u64),
}

/// Ligne de la file (outil MCP `list_queue`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct QueueRow {
    /// Position (1 = prochain).
    pub position: usize,
    /// Nom.
    pub name: String,
    /// Connexion (`None` pour un bot).
    pub client_id: Option<u64>,
    /// Compte vérifié.
    pub account: Option<String>,
    /// Prioritaire.
    pub priority: bool,
    /// Numéro d'arrivée.
    pub ticket: u64,
    /// Ticks passés dans la file.
    pub waited_ticks: u32,
}

/// Une entrée en jeu (journal, ordre vérifiable).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Admission {
    /// Numéro d'arrivée.
    pub ticket: u64,
    /// Nom.
    pub name: String,
    /// Connexion (`None` pour un bot).
    pub client_id: Option<u64>,
    /// Entité contrôlée.
    pub net_id: u32,
    /// Tick réseau de l'entrée.
    pub tick: u32,
    /// Ticks passés en file (0 = entrée directe).
    pub waited_ticks: u32,
    /// Passé par la file.
    pub queued: bool,
}

/// Résultat de [`NetServer::join_bots`].
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct JoinReport {
    /// Bots entrés tout de suite (identifiants d'entité).
    pub admitted: Vec<u32>,
    /// Bots placés en file.
    pub queued: usize,
    /// Bots refusés (file pleine).
    pub refused: usize,
}

/// Événement du lobby (journal du binaire serveur).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LobbyEvent {
    /// Arrivée en file.
    Queued {
        /// Nom.
        name: String,
        /// Connexion (`None` pour un bot).
        client_id: Option<u64>,
        /// Position à l'arrivée.
        position: usize,
    },
    /// Sortie de file vers le jeu.
    Admitted {
        /// Nom.
        name: String,
        /// Connexion (`None` pour un bot).
        client_id: Option<u64>,
        /// Ticks d'attente.
        waited_ticks: u32,
    },
    /// Compte vérifié.
    Authenticated {
        /// Connexion.
        client_id: u64,
        /// Compte.
        account: String,
    },
}

/// État du lobby d'un serveur.
pub(super) struct LobbyState {
    pub(super) queue: JoinQueue<QueueMember>,
    max_slots: usize,
    whitelist: Whitelist,
    authenticator: Option<Authenticator>,
    admitted_bots: BTreeSet<u32>,
    next_join_bot: u64,
    admissions: Vec<Admission>,
    events: Vec<LobbyEvent>,
}

impl std::fmt::Debug for LobbyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LobbyState")
            .field("queue", &self.queue.len())
            .field("max_slots", &self.max_slots)
            .finish_non_exhaustive()
    }
}

impl LobbyState {
    pub(super) fn new(config: &ServerConfig) -> Result<Self, LobbyError> {
        let whitelist = match &config.lobby.whitelist {
            Some(path) => Whitelist::load(path)?,
            None => Whitelist::default(),
        };
        let authenticator = if config.lobby.accounts.is_empty() {
            None
        } else {
            Some(Authenticator::start(se_lobby::build_accounts(
                &config.lobby.accounts,
            )?)?)
        };
        Ok(Self {
            queue: JoinQueue::new(config.lobby.queue_size),
            max_slots: config.slots,
            whitelist,
            authenticator,
            admitted_bots: BTreeSet::new(),
            next_join_bot: 0,
            admissions: Vec::new(),
            events: Vec::new(),
        })
    }
}

fn queue_name(member: QueueMember, name: &str) -> String {
    match member {
        QueueMember::Remote(_) => name.to_owned(),
        QueueMember::Bot(index) => format!("join_bot_{index:04}"),
    }
}

impl NetServer {
    /// Remplace les fournisseurs de comptes (ex. `SteamworksProvider`, faux fournisseur de
    /// test). Une liste vide désactive les comptes.
    ///
    /// # Errors
    /// [`NetError::Config`] si le fil de vérification ne démarre pas.
    pub fn set_accounts(&mut self, accounts: Accounts) -> Result<(), NetError> {
        self.lobby.authenticator = if accounts.names().is_empty() {
            None
        } else {
            Some(
                Authenticator::start(accounts).map_err(|e| NetError::Config {
                    path: "[lobby]".into(),
                    reason: e.to_string(),
                })?,
            )
        };
        Ok(())
    }

    /// Fournisseurs de comptes actifs.
    #[must_use]
    pub fn account_providers(&self) -> Vec<&'static str> {
        self.lobby
            .authenticator
            .as_ref()
            .map(|a| a.providers().to_vec())
            .unwrap_or_default()
    }

    /// Places de jeu actuelles.
    #[must_use]
    pub fn max_slots(&self) -> usize {
        self.lobby.max_slots
    }

    /// Places occupées (vrais joueurs + bots de file en jeu ; les bots de charge de
    /// `spawn_bots` ne comptent pas).
    #[must_use]
    pub fn occupied_slots(&self) -> usize {
        self.player_count()
            + self.restoring_count()
            + self
                .lobby
                .admitted_bots
                .iter()
                .filter(|id| self.viewers.contains_key(id))
                .count()
    }

    /// Change le nombre de places ; la file avance tout de suite si des places s'ouvrent
    /// (au prochain [`NetServer::receive`]). Les joueurs en trop ne sont pas expulsés.
    pub fn set_max_slots(&mut self, slots: usize) {
        self.lobby.max_slots = slots;
        self.transport
            .set_max_clients(slots + self.lobby.queue.capacity());
    }

    /// Places en file d'attente.
    #[must_use]
    pub fn queue_capacity(&self) -> usize {
        self.lobby.queue.capacity()
    }

    /// Personnes en file.
    #[must_use]
    pub fn queue_len(&self) -> usize {
        self.lobby.queue.len()
    }

    /// File dans l'ordre d'entrée.
    #[must_use]
    pub fn queue_rows(&self) -> Vec<QueueRow> {
        self.lobby
            .queue
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let (name, client_id, account) = match e.key {
                    QueueMember::Remote(id) => {
                        let slot = self.clients.get(&id);
                        let name = match slot.map(|s| &s.state) {
                            Some(SlotState::Queued { name, .. }) => name.clone(),
                            _ => format!("client {id}"),
                        };
                        let account =
                            slot.and_then(|s| s.account.as_ref().map(ToString::to_string));
                        (name, Some(id), account)
                    }
                    QueueMember::Bot(_) => (queue_name(e.key, ""), None, None),
                };
                QueueRow {
                    position: i + 1,
                    name,
                    client_id,
                    account,
                    priority: e.priority,
                    ticket: e.ticket,
                    waited_ticks: self.tick.saturating_sub(e.since_tick),
                }
            })
            .collect()
    }

    /// Entrées en jeu, dans l'ordre (les 100 000 dernières).
    #[must_use]
    pub fn admissions(&self) -> &[Admission] {
        &self.lobby.admissions
    }

    /// Événements du lobby depuis le dernier appel.
    pub fn drain_lobby_events(&mut self) -> Vec<LobbyEvent> {
        std::mem::take(&mut self.lobby.events)
    }

    /// Liste blanche.
    #[must_use]
    pub fn whitelist(&self) -> &Whitelist {
        &self.lobby.whitelist
    }

    /// Ajoute un compte à la liste blanche (et l'active), puis enregistre le fichier.
    /// Renvoie `false` s'il y était déjà.
    ///
    /// # Errors
    /// Identifiant invalide, fichier non inscriptible.
    pub fn whitelist_add(&mut self, account: &str) -> Result<bool, LobbyError> {
        let id = AccountId::parse(account)?;
        let added = self.lobby.whitelist.add(id);
        self.lobby.whitelist.save()?;
        Ok(added)
    }

    /// Retire un compte de la liste blanche et enregistre le fichier. Les joueurs déjà en
    /// jeu restent connectés. Renvoie `false` s'il n'y était pas.
    ///
    /// # Errors
    /// Identifiant invalide, fichier non inscriptible.
    pub fn whitelist_remove(&mut self, account: &str) -> Result<bool, LobbyError> {
        let id = AccountId::parse(account)?;
        let removed = self.lobby.whitelist.remove(&id);
        self.lobby.whitelist.save()?;
        Ok(removed)
    }

    /// Active ou désactive la liste blanche (fichier enregistré).
    ///
    /// # Errors
    /// Fichier non inscriptible.
    pub fn set_whitelist_enabled(&mut self, enabled: bool) -> Result<(), LobbyError> {
        self.lobby.whitelist.enabled = enabled;
        self.lobby.whitelist.save()
    }

    /// Fait arriver `count` bots par l'entrée normale : place libre → en jeu tout de suite,
    /// sinon file d'attente (puis entrée dans l'ordre), file pleine → refusé. Sert à valider
    /// la file avec des milliers d'arrivées sans milliers de sockets.
    pub fn join_bots(&mut self, world: &mut World, count: usize) -> JoinReport {
        let mut report = JoinReport::default();
        for _ in 0..count {
            self.lobby.next_join_bot += 1;
            let member = QueueMember::Bot(self.lobby.next_join_bot);
            if self.lobby.queue.is_empty() && self.occupied_slots() < self.lobby.max_slots {
                let ticket = self.lobby.queue.take_ticket();
                let net_id = self.admit_bot(world, member, ticket, 0, false);
                report.admitted.push(net_id);
                continue;
            }
            match self.lobby.queue.push(member, false, self.tick) {
                Some(position) => {
                    report.queued += 1;
                    self.lobby.events.push(LobbyEvent::Queued {
                        name: queue_name(member, ""),
                        client_id: None,
                        position,
                    });
                }
                None => report.refused += 1,
            }
        }
        report
    }

    fn admit_bot(
        &mut self,
        world: &mut World,
        member: QueueMember,
        ticket: u64,
        waited_ticks: u32,
        queued: bool,
    ) -> u32 {
        let name = queue_name(member, "");
        let ids = self.spawn_bots(world, 1);
        let net_id = ids.first().copied().unwrap_or(0);
        if let Some(viewer) = self.viewers.get_mut(&net_id) {
            viewer.name.clone_from(&name);
            world
                .entity_mut(viewer.entity)
                .insert(se_ecs::Name::new(&name));
        }
        self.lobby.admitted_bots.insert(net_id);
        self.record_admission(Admission {
            ticket,
            name,
            client_id: None,
            net_id,
            tick: self.tick,
            waited_ticks,
            queued,
        });
        net_id
    }

    fn record_admission(&mut self, admission: Admission) {
        if admission.queued {
            self.lobby.events.push(LobbyEvent::Admitted {
                name: admission.name.clone(),
                client_id: admission.client_id,
                waited_ticks: admission.waited_ticks,
            });
        }
        if self.lobby.admissions.len() >= MAX_ADMISSIONS {
            self.lobby.admissions.remove(0);
        }
        self.lobby.admissions.push(admission);
    }

    /// Un joueur admis pendant la lecture de sa sauvegarde vient d'entrer en jeu.
    pub(super) fn complete_admission(&mut self, client_id: u64, net_id: u32) {
        let admission = self
            .lobby
            .admissions
            .iter_mut()
            .rev()
            .find(|a| a.client_id == Some(client_id));
        if let Some(admission) = admission {
            admission.net_id = net_id;
        }
    }

    /// `hello` valide reçu (version déjà vérifiée).
    pub(super) fn on_hello(
        &mut self,
        client_id: u64,
        name: String,
        token: Option<SessionToken>,
        proof: Option<AccountProof>,
        password: Option<String>,
        world: &mut World,
    ) {
        if let Some(expected) = self.config.lobby.password.as_ref()
            // Temps constant : la durée du refus ne renseigne pas sur le mot de passe.
            && !bool::from(
                password
                    .as_deref()
                    .unwrap_or_default()
                    .as_bytes()
                    .ct_eq(expected.as_bytes()),
            )
        {
            self.reject(client_id, RejectReason::WrongPassword);
            return;
        }
        if let (Some(proof), Some(auth)) = (proof, self.lobby.authenticator.as_ref()) {
            auth.submit(client_id, proof);
            if let Some(slot) = self.clients.get_mut(&client_id) {
                slot.state = SlotState::Authenticating {
                    since: Instant::now(),
                    name,
                    token,
                };
            }
            return;
        }
        self.admit_or_queue(client_id, name, token, world);
    }

    fn admit_or_queue(
        &mut self,
        client_id: u64,
        name: String,
        token: Option<SessionToken>,
        world: &mut World,
    ) {
        let account = self.clients.get(&client_id).and_then(|s| s.account.clone());
        match self.lobby.whitelist.check(account.as_ref()) {
            WhitelistCheck::Allowed => {}
            WhitelistCheck::AccountRequired => {
                self.reject(client_id, RejectReason::NotWhitelisted { account: None });
                return;
            }
            WhitelistCheck::NotListed(a) => {
                self.reject(
                    client_id,
                    RejectReason::NotWhitelisted {
                        account: Some(a.to_string()),
                    },
                );
                return;
            }
        }
        self.release_silent(client_id, token.as_deref(), world);
        if let Some(a) = &account {
            let duplicate = self.clients.iter().any(|(id, s)| {
                *id != client_id
                    && s.account.as_ref() == Some(a)
                    && matches!(
                        s.state,
                        SlotState::Playing { .. }
                            | SlotState::Queued { .. }
                            | SlotState::Restoring { .. }
                    )
            });
            if duplicate {
                self.reject(
                    client_id,
                    RejectReason::AuthFailed {
                        detail: format!("le compte {a} est déjà connecté sur ce serveur"),
                    },
                );
                return;
            }
        }
        if self.lobby.queue.is_empty() && self.occupied_slots() < self.lobby.max_slots {
            let ticket = self.lobby.queue.take_ticket();
            self.admit_remote(client_id, name, token, ticket, 0, false, world);
            return;
        }
        let priority = self.config.lobby.is_priority(account.as_ref());
        let member = QueueMember::Remote(client_id);
        match self.lobby.queue.push(member, priority, self.tick) {
            Some(position) => {
                if let Some(slot) = self.clients.get_mut(&client_id) {
                    slot.state = SlotState::Queued {
                        name: name.clone(),
                        token,
                        sent: 0,
                    };
                }
                self.lobby.events.push(LobbyEvent::Queued {
                    name,
                    client_id: Some(client_id),
                    position,
                });
                self.send_queue_positions();
            }
            None => {
                let reason = RejectReason::ServerFull {
                    slots: u32::try_from(self.lobby.max_slots).unwrap_or(u32::MAX),
                    queue: u32::try_from(self.lobby.queue.capacity()).unwrap_or(u32::MAX),
                };
                self.reject(client_id, reason);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn admit_remote(
        &mut self,
        client_id: u64,
        name: String,
        token: Option<SessionToken>,
        ticket: u64,
        waited_ticks: u32,
        queued: bool,
        world: &mut World,
    ) {
        self.accept(client_id, name.clone(), token, world);
        let net_id = match self.clients.get(&client_id).map(|s| &s.state) {
            Some(SlotState::Playing { net_id, .. }) => *net_id,
            _ => 0,
        };
        self.record_admission(Admission {
            ticket,
            name,
            client_id: Some(client_id),
            net_id,
            tick: self.tick,
            waited_ticks,
            queued,
        });
    }

    /// Envoie leur position aux connexions en file dont la position a changé.
    fn send_queue_positions(&mut self) {
        let total = u32::try_from(self.lobby.queue.len()).unwrap_or(u32::MAX);
        let slots = u32::try_from(self.lobby.max_slots).unwrap_or(u32::MAX);
        let members: Vec<(u64, u32)> = self
            .lobby
            .queue
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e.key {
                QueueMember::Remote(id) => Some((id, u32::try_from(i + 1).unwrap_or(u32::MAX))),
                QueueMember::Bot(_) => None,
            })
            .collect();
        for (client_id, position) in members {
            let changed = match self.clients.get_mut(&client_id).map(|s| &mut s.state) {
                Some(SlotState::Queued { sent, .. }) if *sent != position => {
                    *sent = position;
                    true
                }
                _ => false,
            };
            if changed {
                self.send_reliable(
                    client_id,
                    &ServerMessage::Queued {
                        position,
                        total,
                        slots,
                    },
                );
            }
        }
    }

    /// Fait entrer la file tant qu'il y a des places, puis prévient ceux qui ont avancé.
    fn pump_queue(&mut self, world: &mut World) {
        let viewers = &self.viewers;
        self.lobby
            .admitted_bots
            .retain(|id| viewers.contains_key(id));
        let mut moved = false;
        while self.occupied_slots() < self.lobby.max_slots {
            let Some(entry) = self.lobby.queue.pop() else {
                break;
            };
            moved = true;
            let waited = self.tick.saturating_sub(entry.since_tick);
            match entry.key {
                QueueMember::Bot(_) => {
                    self.admit_bot(world, entry.key, entry.ticket, waited, true);
                }
                QueueMember::Remote(client_id) => {
                    let state = match self.clients.get(&client_id).map(|s| &s.state) {
                        Some(SlotState::Queued { name, token, .. }) => {
                            Some((name.clone(), token.clone()))
                        }
                        _ => None,
                    };
                    if let Some((name, token)) = state {
                        self.admit_remote(
                            client_id,
                            name,
                            token,
                            entry.ticket,
                            waited,
                            true,
                            world,
                        );
                    }
                }
            }
        }
        if moved {
            self.send_queue_positions();
        }
    }

    /// Résultats des vérifications de comptes, délais dépassés, avancée de la file.
    pub(super) fn lobby_update(&mut self, world: &mut World) {
        let outcomes = self
            .lobby
            .authenticator
            .as_ref()
            .map(Authenticator::poll)
            .unwrap_or_default();
        for (request, outcome) in outcomes {
            let client_id = request;
            let state = match self.clients.get(&client_id).map(|s| &s.state) {
                Some(SlotState::Authenticating { name, token, .. }) => {
                    Some((name.clone(), token.clone()))
                }
                _ => None,
            };
            let Some((name, token)) = state else {
                continue; // parti entre-temps
            };
            match outcome {
                Ok(account) => {
                    self.lobby.events.push(LobbyEvent::Authenticated {
                        client_id,
                        account: account.id.to_string(),
                    });
                    if let Some(slot) = self.clients.get_mut(&client_id) {
                        slot.account = Some(account.id);
                    }
                    let name = if name.trim().is_empty() {
                        account.display_name
                    } else {
                        name
                    };
                    self.admit_or_queue(client_id, name, token, world);
                }
                Err(detail) => self.reject(client_id, RejectReason::AuthFailed { detail }),
            }
        }
        let now = Instant::now();
        let late: Vec<u64> = self
            .clients
            .iter()
            .filter(|(_, s)| {
                matches!(s.state, SlotState::Authenticating { since, .. } if now - since > AUTH_TIMEOUT)
            })
            .map(|(id, _)| *id)
            .collect();
        for client_id in late {
            self.reject(
                client_id,
                RejectReason::AuthFailed {
                    detail: format!(
                        "pas de réponse du fournisseur de compte en {} s",
                        AUTH_TIMEOUT.as_secs()
                    ),
                },
            );
        }
        self.pump_queue(world);
    }
}
