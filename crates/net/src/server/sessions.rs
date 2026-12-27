//! Phase 142 : ce qu'un joueur garde d'une connexion à l'autre.
//!
//! - L'état de l'avatar (inventaire, argent, quêtes…) est relevé et rendu par un
//!   [`PlayerStateKeeper`] branché par le jeu ; le réseau n'en connaît pas le contenu.
//! - Une sauvegarde encore en lecture ([`SessionLookup::Later`]) fait patienter le joueur. Il
//!   n'entre jamais avec un inventaire vide parce que la base est coupée.
//! - Un joueur qui revient avant que son ancienne connexion ait expiré reprend sa partie.

use std::time::{Duration, Instant};

use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde_json::Value;

use super::{NetServer, PlayerSession, SessionToken, SlotState, plane_pose};
use crate::protocol::{NoticeKind, ServerMessage};

/// Une connexion silencieuse depuis ce délai cède sa place au même joueur qui revient. Un
/// client en jeu envoie ses entrées à chaque tick.
const SILENT_AFTER: Duration = Duration::from_millis(800);
/// Le joueur est prévenu quand la lecture de sa sauvegarde dure.
const WAIT_NOTICE_AFTER: Duration = Duration::from_secs(2);
/// Attente de l'état d'un joueur transféré : ses paquets et ceux de l'autre serveur suivent
/// des chemins différents, il peut donc arriver le premier.
const TRANSFER_WAIT: Duration = Duration::from_secs(1);
/// Une session absente depuis ce délai quitte la mémoire : la base la rendra.
const FORGET_AFTER: Duration = Duration::from_secs(600);
const FORGET_EVERY: Duration = Duration::from_secs(30);

/// Réponse d'un [`SessionLoader`].
#[derive(Debug, Clone, PartialEq)]
pub enum SessionLookup {
    /// Session retrouvée.
    Found(PlayerSession),
    /// Jeton inconnu : nouveau joueur.
    Unknown,
    /// Pas encore de réponse (lecture en cours, base coupée) : redemander plus tard.
    Later,
}

/// Cherche une session inconnue en mémoire (base de données…) quand un client présente un
/// jeton. Appelé par la boucle du serveur : ne doit jamais attendre. Après
/// [`SessionLookup::Later`], il est rappelé jusqu'à une réponse.
pub type SessionLoader = Box<dyn FnMut(&str) -> SessionLookup>;

/// Relève et rend l'état de jeu d'un avatar (inventaire, argent, quêtes…).
pub trait PlayerStateKeeper {
    /// État à sauvegarder s'il a changé depuis le dernier appel pour cet avatar, sinon
    /// `None`. Appelé à chaque tick, avant l'envoi aux joueurs.
    fn changed(&mut self, world: &mut World, avatar: Entity) -> Option<Value>;
    /// Appelé une fois par tick, après les [`PlayerStateKeeper::changed`] de tous les joueurs.
    fn scanned(&mut self, world: &mut World);
    /// État complet (départ du joueur). L'avatar peut ensuite être oublié.
    fn capture(&mut self, world: &World, avatar: Entity) -> Value;
    /// Rend son état à un avatar qui vient d'apparaître.
    fn restore(&mut self, world: &mut World, avatar: Entity, state: &Value);
}

impl NetServer {
    /// Branche la recherche des sessions absentes de la mémoire (phase 10 : base de
    /// données). Sans elle, un jeton inconnu (serveur redémarré) donne une nouvelle session.
    pub fn set_session_loader(&mut self, loader: SessionLoader) {
        self.session_loader = Some(loader);
    }

    /// Branche la sauvegarde de l'état des avatars, voir [`PlayerStateKeeper`].
    pub fn set_state_keeper(&mut self, keeper: Box<dyn PlayerStateKeeper>) {
        self.keeper = Some(keeper);
    }

    /// Sessions des joueurs dont l'état a changé depuis le dernier appel. À mettre à l'abri
    /// avant [`NetServer::send`] : un joueur ne voit alors jamais un objet qui pourrait
    /// disparaître avec le serveur.
    pub fn changed_sessions(&mut self, world: &mut World) -> Vec<PlayerSession> {
        let Some(mut keeper) = self.keeper.take() else {
            return Vec::new();
        };
        let mut changed = Vec::new();
        for slot in self.clients.values() {
            let SlotState::Playing { net_id, token } = &slot.state else {
                continue;
            };
            let (Some(viewer), Some(session)) =
                (self.viewers.get(net_id), self.sessions.get_mut(token))
            else {
                continue;
            };
            if let Some(state) = keeper.changed(world, viewer.entity) {
                session.state = state;
                if let Some((t, _)) = plane_pose(world, viewer.entity) {
                    session.position = t.translation;
                }
                changed.push(session.export(token));
            }
        }
        keeper.scanned(world);
        self.keeper = Some(keeper);
        changed
    }

    /// Toutes les sessions en mémoire, avec l'avatar des joueurs en jeu et leur position
    /// actuelle : de quoi reprendre la partie sur une autre machine (phase 215).
    #[must_use]
    pub fn all_sessions(&self, world: &World) -> Vec<(PlayerSession, Option<Entity>)> {
        let avatars: std::collections::HashMap<&str, Entity> = self
            .clients
            .values()
            .filter_map(|slot| match &slot.state {
                SlotState::Playing { net_id, token } => {
                    Some((token.as_str(), self.viewers.get(net_id)?.entity))
                }
                _ => None,
            })
            .collect();
        self.sessions
            .iter()
            .map(|(token, session)| {
                let avatar = avatars.get(token.as_str()).copied();
                let mut session = session.export(token);
                if let Some((t, _)) = avatar.and_then(|a| plane_pose(world, a)) {
                    session.position = t.translation;
                }
                (session, avatar)
            })
            .collect()
    }

    /// Reprend les sessions d'un autre serveur : chaque joueur retrouve la sienne avec son
    /// jeton. Une session déjà connue ici n'est pas remplacée.
    pub fn import_sessions(&mut self, sessions: Vec<PlayerSession>) {
        for stored in sessions {
            self.next_color = self.next_color.max(stored.color_index.saturating_add(1));
            self.sessions.entry(stored.token).or_insert(super::Session {
                name: stored.name,
                position: stored.position,
                color_index: stored.color_index,
                connected: false,
                left: Instant::now(),
                state: stored.state,
            });
        }
    }

    /// Relève l'état d'un avatar qui va disparaître.
    pub(super) fn capture_state(&mut self, world: &World, avatar: Entity) -> Option<Value> {
        self.keeper.as_mut().map(|k| k.capture(world, avatar))
    }

    pub(super) fn restore_state(&mut self, world: &mut World, avatar: Entity, state: &Value) {
        if let Some(keeper) = self.keeper.as_mut()
            && !state.is_null()
        {
            keeper.restore(world, avatar, state);
        }
    }

    /// Ferme l'ancienne connexion de ce joueur si elle ne donne plus signe de vie : câble
    /// débranché, jeu tué… Il reprend alors sa partie sans attendre qu'elle expire (15 s), et
    /// sans recevoir une session neuve à l'inventaire vide.
    pub(super) fn release_silent(&mut self, newcomer: u64, token: Option<&str>, world: &mut World) {
        let account = self.clients.get(&newcomer).and_then(|s| s.account.clone());
        let holder = self.clients.iter().find_map(|(id, slot)| {
            let same = match &slot.state {
                SlotState::Playing { token: held, .. } => token == Some(held.as_str()),
                _ => false,
            };
            let same = same || (account.is_some() && slot.account == account);
            (*id != newcomer && same && slot.heard.elapsed() >= SILENT_AFTER).then_some(*id)
        });
        if let Some(id) = holder {
            self.on_disconnect(id, "reprise par une nouvelle connexion", world);
            self.server.disconnect(id);
        }
    }

    /// `true` si ce joueur au jeton inconnu vient peut-être d'un autre shard, dont le message
    /// n'est pas encore là. L'accueillir tout de suite le renverrait au point d'arrivée, les
    /// poches vides.
    pub(super) fn may_be_in_transfer(&self, client_id: u64, token: Option<&str>) -> bool {
        let Some(token) = token.filter(|_| self.in_cluster) else {
            return false;
        };
        let waited = match self.clients.get(&client_id).map(|s| &s.state) {
            Some(SlotState::Restoring { since, .. }) => since.elapsed(),
            _ => Duration::ZERO,
        };
        waited < TRANSFER_WAIT
            && !self.arrivals.contains_key(token)
            && !self.sessions.contains_key(token)
    }

    /// Fait patienter un joueur dont la sauvegarde n'a pas encore été lue.
    pub(super) fn wait_for_save(
        &mut self,
        client_id: u64,
        name: String,
        token: Option<SessionToken>,
    ) {
        if let Some(slot) = self.clients.get_mut(&client_id)
            && !matches!(slot.state, SlotState::Restoring { .. })
        {
            slot.state = SlotState::Restoring {
                since: Instant::now(),
                told: false,
                name,
                token,
            };
        }
    }

    /// Joueurs dont la sauvegarde est en cours de lecture.
    #[must_use]
    pub fn restoring_count(&self) -> usize {
        self.clients
            .values()
            .filter(|s| matches!(s.state, SlotState::Restoring { .. }))
            .count()
    }

    /// Redemande les sauvegardes attendues, et oublie les sessions que la base garde.
    pub(super) fn sessions_update(&mut self, world: &mut World) {
        let waiting: Vec<(u64, String, Option<SessionToken>, bool)> = self
            .clients
            .iter()
            .filter_map(|(id, slot)| match &slot.state {
                SlotState::Restoring {
                    since,
                    told,
                    name,
                    token,
                } => Some((
                    *id,
                    name.clone(),
                    token.clone(),
                    !told && since.elapsed() >= WAIT_NOTICE_AFTER,
                )),
                _ => None,
            })
            .collect();
        for (client_id, name, token, tell) in waiting {
            if tell {
                if let Some(slot) = self.clients.get_mut(&client_id)
                    && let SlotState::Restoring { told, .. } = &mut slot.state
                {
                    *told = true;
                }
                self.send_reliable(
                    client_id,
                    &ServerMessage::Notice {
                        kind: NoticeKind::Info,
                        message: "Lecture de ta sauvegarde en cours, tu entres dès qu'elle est \
                                  prête."
                            .to_owned(),
                    },
                );
            }
            self.accept(client_id, name, token, world);
            if let Some(SlotState::Playing { net_id, .. }) =
                self.clients.get(&client_id).map(|s| &s.state)
            {
                let net_id = *net_id;
                self.complete_admission(client_id, net_id);
            }
        }
        if self.session_loader.is_some() && self.forgotten.elapsed() >= FORGET_EVERY {
            self.forgotten = Instant::now();
            self.sessions
                .retain(|_, s| s.connected || s.left.elapsed() < FORGET_AFTER);
        }
    }
}
