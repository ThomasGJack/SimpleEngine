//! Phase 58 : édition à plusieurs dans l'éditeur (humains + IA).
//!
//! Héberger, rejoindre, quitter : mêmes fonctions pour la fenêtre « Collaboration » et pour
//! les outils MCP `collab_host`, `collab_join`, `collab_status`, `collab_leave`. Toutes les
//! commandes de l'éditeur et de l'IA (par le MCP de cet éditeur) passent dans
//! l'historique, d'où [`se_collab::CollabSession`] les envoie aux autres.

use std::path::Path;

use se_collab::{CollabEvent, CollabSession, DEFAULT_COLLAB_PORT, PeerKind};
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use serde_json::{Value, json};

use crate::state::{EditorState, Severity};
use crate::team_live::Order;

/// Les pièces, plantes et parcelles posées par un autre arrivent sans leur apparence : elle se
/// calcule ici, comme chez celui qui les a posées.
fn show_buildings(
    events: &mut Vec<CollabEvent>,
    world: &mut World,
    registry: &mut ComponentRegistry,
    assets: &Path,
) {
    let changed = events.iter().any(|e| {
        matches!(
            e,
            CollabEvent::Applied { .. } | CollabEvent::Synced { .. } | CollabEvent::Resynced { .. }
        )
    });
    if changed && let Err(e) = se_mcp::show_buildings(world, registry, assets) {
        events.push(CollabEvent::Error(format!(
            "constructions non affichées : {e}"
        )));
    }
}

impl EditorState {
    /// Héberge une session sur `port` (0 = port libre). `lan` : écoute sur le réseau local
    /// (sinon 127.0.0.1 seulement). Renvoie l'adresse et le jeton à donner aux invités.
    ///
    /// # Errors
    /// Session déjà ouverte, port pris.
    pub fn collab_host(&mut self, port: u16, lan: bool, name: &str) -> Result<String, String> {
        self.collab_free()?;
        // Les invités reçoivent la scène, pas la partie en cours.
        self.stop();
        let ip = if lan { "0.0.0.0" } else { "127.0.0.1" };
        let token = se_mcp::generate_token();
        let session = CollabSession::host(&format!("{ip}:{port}"), &token, name, PeerKind::Human)
            .map_err(|e| e.to_string())?;
        let addr = session.addr();
        self.history.set_record_applied(true);
        self.collab = Some(session);
        self.collab_token = Some(token.clone());
        let msg = format!("collaboration : session hébergée sur {addr}, jeton {token}");
        self.say(Severity::Info, msg.clone());
        Ok(msg)
    }

    /// Rejoint la session de `address` avec `token`. La scène de l'hôte remplace la scène
    /// ouverte ; l'historique local est vidé.
    ///
    /// # Errors
    /// Session déjà ouverte, hôte injoignable, jeton refusé.
    pub fn collab_join(
        &mut self,
        address: &str,
        token: &str,
        name: &str,
        kind: PeerKind,
    ) -> Result<String, String> {
        self.collab_free()?;
        // La scène de l'hôte va remplacer celle-ci : ses modifications restent récupérables.
        self.stop();
        if self.has_unsaved_changes() {
            self.autosave_now();
        }
        let session = CollabSession::join(address, token, name, kind).map_err(|e| e.to_string())?;
        let me = session.peer_id();
        self.history.set_record_applied(true);
        self.collab = Some(session);
        self.collab_token = Some(token.to_owned());
        self.collab_frame();
        let msg = format!("collaboration : session {address} rejointe (éditeur n° {me})");
        self.say(Severity::Info, msg.clone());
        Ok(msg)
    }

    fn collab_free(&self) -> Result<(), String> {
        match &self.collab {
            None => Ok(()),
            Some(c) if c.is_room() => Err(
                "cette scène est déjà partagée en direct par le serveur d'équipe : rien à \
                 héberger ni à rejoindre"
                    .into(),
            ),
            Some(_) => {
                Err("une session de collaboration est déjà ouverte (collab_leave d'abord)".into())
            }
        }
    }

    /// Quitte la session. Renvoie `false` s'il n'y en avait pas ; une scène partagée par le
    /// serveur d'équipe n'en est pas une.
    pub fn collab_leave(&mut self) -> bool {
        if self.collab.as_ref().is_some_and(CollabSession::is_room) {
            return false;
        }
        let had = self.collab.take().is_some();
        self.collab_token = None;
        self.history.set_record_applied(false);
        if had {
            self.say(Severity::Info, "collaboration : session quittée");
        }
        had
    }

    /// État de la session (outil `collab_status`, fenêtre Collaboration).
    #[must_use]
    pub fn collab_status(&self) -> Value {
        match self.collab.as_ref().filter(|c| !c.is_room()) {
            None => json!({ "active": false }),
            Some(s) => json!({
                "active": true,
                "host": s.is_host(),
                "address": s.addr().to_string(),
                "token": if s.is_host() { self.collab_token.clone() } else { None },
                "me": s.peer_id(),
                "connected": s.connected(),
                "peers": s.peers(),
            }),
        }
    }

    /// Une image de collaboration (appelée au début de [`EditorState::update`]).
    pub(crate) fn collab_frame(&mut self) {
        let Some(mut session) = self.collab.take() else {
            return;
        };
        let orders = self.team.live.take_orders();
        let deliver = |session: &mut CollabSession,
                       world: &mut World,
                       registry: &ComponentRegistry| {
            let mut events = Vec::new();
            for order in orders {
                events.extend(match order {
                    Order::Do(who, command) => session.room_apply(world, registry, who, command),
                    Order::No(why) => session.room_refuse(world, registry, why),
                });
            }
            events.extend(session.pump(world, registry));
            events
        };
        // Partie en cours : les autres continuent sur la scène partagée, que Stop remettra.
        let events = if let Some(snapshot) = &mut self.snapshot
            && let Some(shared) = &mut snapshot.shared
        {
            session.after_play(&self.engine.world, &mut self.history);
            let mut events = deliver(&mut session, shared, &self.engine.registry);
            show_buildings(
                &mut events,
                shared,
                &mut self.engine.registry,
                &self.assets_root,
            );
            events
        } else {
            let world = &mut self.engine.world;
            session.after_local(world, &mut self.history);
            let mut events = deliver(&mut session, world, &self.engine.registry);
            show_buildings(
                &mut events,
                world,
                &mut self.engine.registry,
                &self.assets_root,
            );
            events
        };
        session.set_selected(self.selected);
        session.before_local(&mut self.engine.world);
        let names: Vec<(u32, String)> = session
            .peers()
            .iter()
            .map(|p| (p.id, p.name.clone()))
            .collect();
        let connected = session.connected();
        let room = session.is_room();
        self.collab = Some(session);
        let name_of = |id: u32| {
            names
                .iter()
                .find(|(i, _)| *i == id)
                .map_or_else(|| format!("éditeur {id}"), |(_, n)| n.clone())
        };
        for event in events {
            match event {
                CollabEvent::PeerJoined(p) => {
                    self.say(
                        Severity::Info,
                        format!("collaboration : {} a rejoint", p.name),
                    );
                }
                CollabEvent::PeerLeft(p) => {
                    self.say(
                        Severity::Info,
                        format!("collaboration : {} est parti", p.name),
                    );
                }
                CollabEvent::Synced { entities } if room => self.live_opened(entities),
                CollabEvent::Undone { reason, serial, ai } => {
                    self.history.forget(serial);
                    if let Some(snapshot) = &mut self.snapshot {
                        snapshot.history.forget(serial);
                    }
                    self.changed_by_a_peer();
                    let whose = if ai { "de l'IA " } else { "" };
                    let text = format!("modification {whose}défaite : {reason}");
                    self.team.live.note_refusal(text.clone());
                    self.say(Severity::Warn, text);
                }
                CollabEvent::Synced { entities } => {
                    self.detach_from_file();
                    self.say(
                        Severity::Info,
                        format!("collaboration : scène de l'hôte reçue ({entities} entités)"),
                    );
                }
                CollabEvent::Resynced { reason } => {
                    self.history.clear();
                    if let Some(snapshot) = &mut self.snapshot {
                        snapshot.history.clear();
                    }
                    self.say(
                        Severity::Warn,
                        format!("collaboration : modification refusée par l'hôte ({reason}) ; scène rechargée"),
                    );
                }
                CollabEvent::Rejected { peer, reason } => self.say(
                    Severity::Warn,
                    format!(
                        "collaboration : modification de {} refusée : {reason}",
                        name_of(peer)
                    ),
                ),
                CollabEvent::Applied { .. } => self.changed_by_a_peer(),
                CollabEvent::Disconnected(why) | CollabEvent::Error(why) => {
                    self.say(Severity::Warn, format!("collaboration : {why}"));
                }
            }
        }
        if !connected {
            self.collab_leave();
        }
    }

    /// Noms des autres éditeurs qui ont sélectionné `id` (présence, hiérarchie).
    #[must_use]
    pub fn collab_watchers(&self, id: se_command::EntityId) -> Vec<String> {
        self.collab.as_ref().map_or_else(Vec::new, |s| {
            s.peers()
                .iter()
                .filter(|p| p.id != s.peer_id() && p.selected == Some(id))
                .map(|p| p.name.clone())
                .collect()
        })
    }
}

/// Port proposé par défaut dans la fenêtre Collaboration.
pub const DEFAULT_PORT: u16 = DEFAULT_COLLAB_PORT;
