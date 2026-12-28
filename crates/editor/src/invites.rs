//! Inviter par un code depuis l'éditeur (phase 215) : ouvrir l'essai en cours à des amis, ou
//! modifier la même scène à deux ([`crate::collab`]), sans adresse, ni port, ni jeton.
//!
//! La fenêtre « Collaboration » et les outils MCP `invite_open`, `invite_status`,
//! `invite_accept`, `invite_revoke`, `invite_close` et `invite_join` appellent les mêmes fonctions.

use std::time::{Duration, Instant};

use se_collab::PeerKind;
use se_invite::{
    GuestPipe, GuestService, GuestState, HostEvent, HostPipe, HostService, Invitation, InviteError,
    RelayAddress, RoomKind, Settings, Table,
};
use serde_json::{Map, Value, json};

use crate::state::{EditorState, Severity};

/// Les codes de l'éditeur n'ouvrent que l'éditeur.
const EDITOR_APP: &str = "simpleengine-editeur";
/// Un outil MCP attend la réponse au plus ce temps.
const WAIT: Duration = Duration::from_secs(8);
/// Amis au plus dans une partie d'essai.
const MOST: u16 = 32;

/// Ce qu'ouvre un code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shared {
    /// La partie d'essai en cours.
    Game,
    /// La scène, à modifier ensemble.
    Editor,
}

impl Shared {
    /// Nom donné aux outils MCP.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Game => "game",
            Self::Editor => "editor",
        }
    }
}

struct Joining {
    name: String,
    kind: PeerKind,
}

/// Invitations de l'éditeur : au plus une partie et une scène ouvertes.
#[derive(Default)]
pub struct Invites {
    game: Option<HostService>,
    editor: Option<(HostService, HostPipe)>,
    joined: Option<(GuestService, GuestPipe)>,
    /// Entrée demandée, l'hôte n'a pas encore répondu.
    joining: Option<Joining>,
}

impl Invites {
    fn host(&self, what: Shared) -> Option<&HostService> {
        match what {
            Shared::Game => self.game.as_ref(),
            Shared::Editor => self.editor.as_ref().map(|(host, _)| host),
        }
    }

    /// Un ami est attendu : son entrée est demandée.
    #[must_use]
    pub fn is_joining(&self) -> bool {
        self.joining.is_some()
    }
}

impl EditorState {
    fn invite_settings(&self, what: Shared, name: &str) -> Result<Settings, String> {
        let project = self.project.as_ref();
        let multiplayer = project.and_then(|p| p.settings.multiplayer.as_ref());
        let relay = RelayAddress::choose(multiplayer.and_then(|m| m.relay.as_deref()))
            .map_err(|e| e.to_string())?;
        let copy = match what {
            Shared::Game => self.local_match.as_ref().map(|m| m.kept.clone()),
            Shared::Editor => None,
        };
        Ok(Settings {
            table: Table {
                kind: match what {
                    Shared::Game => RoomKind::Game,
                    Shared::Editor => RoomKind::Editor,
                },
                app: match (what, project) {
                    (Shared::Game, Some(p)) => p.settings.executable_name(),
                    _ => EDITOR_APP.to_owned(),
                },
                name: name.to_owned(),
                hide_address: false,
                can_host: false,
            },
            relay,
            copy,
        })
    }

    /// Ouvre à `friends` amis la partie d'essai (lancée au besoin) ou la scène, avec un code.
    ///
    /// # Errors
    /// Jeu sans partie en ligne, session d'un autre, prise réseau refusée.
    pub fn invite_open(&mut self, what: Shared, friends: u16, name: &str) -> Result<(), String> {
        if self.invites.host(what).is_some() {
            return Ok(());
        }
        let friends = friends.clamp(1, MOST);
        match what {
            Shared::Game => {
                if !self.multiplayer_running() {
                    self.play_multiplayer(1)?;
                }
                let port = self.local_match.as_ref().ok_or("partie non lancée")?.port;
                let settings = self.invite_settings(what, name)?;
                let host =
                    HostService::open(settings, friends, ([127, 0, 0, 1], port).into(), None)
                        .map_err(|e| e.to_string())?;
                self.invites.game = Some(host);
            }
            Shared::Editor => {
                if self.collab.is_none() {
                    self.collab_host(0, false, name)?;
                }
                let session = self.collab.as_ref().filter(|s| s.is_host()).ok_or(
                    "cette scène est celle d'un autre : c'est à son hôte d'inviter (ou collab_leave)",
                )?;
                let address = ([127, 0, 0, 1], session.addr().port()).into();
                let token = self.collab_token.clone().unwrap_or_default();
                let pipe = HostPipe::open(address, &token).map_err(|e| e.to_string())?;
                let settings = self.invite_settings(what, name)?;
                let host = HostService::open(settings, friends, pipe.address(), None)
                    .map_err(|e| e.to_string())?;
                self.invites.editor = Some((host, pipe));
            }
        }
        Ok(())
    }

    /// Demande à entrer avec un code ou un lien : une scène à modifier ensemble, ou une partie
    /// du jeu ouvert, dans une fenêtre de jeu. La scène de l'hôte remplacera celle-ci.
    ///
    /// # Errors
    /// Code mal écrit, session déjà ouverte.
    pub fn invite_join(
        &mut self,
        what: Shared,
        typed: &str,
        name: &str,
        kind: PeerKind,
    ) -> Result<(), String> {
        let invitation: Invitation = typed.parse().map_err(|e: InviteError| e.to_string())?;
        if what == Shared::Game {
            return self.join_game(&invitation, name);
        }
        if self.collab.is_some() {
            return Err(
                "une session de collaboration est déjà ouverte (collab_leave d'abord)".into(),
            );
        }
        let settings = self.invite_settings(Shared::Editor, name)?;
        let guest = GuestService::join(settings, invitation).map_err(|e| e.to_string())?;
        let pipe = GuestPipe::open(guest.address()).map_err(|e| e.to_string())?;
        self.invites.joined = Some((guest, pipe));
        self.invites.joining = Some(Joining {
            name: name.to_owned(),
            kind,
        });
        self.say(Severity::Info, "invitation : recherche de la scène…");
        Ok(())
    }

    /// Ferme l'entrée et retire les amis.
    pub fn invite_close(&mut self, what: Shared) -> bool {
        match what {
            Shared::Game => self.invites.game.take().map(HostService::close).is_some(),
            Shared::Editor => match self.invites.editor.take() {
                Some((host, pipe)) => {
                    // Le tuyau dit d'abord aux amis que c'est fini.
                    drop(pipe);
                    host.close();
                    true
                }
                None => false,
            },
        }
    }

    /// Laisse entrer un ami qui attend, ou retire un ami.
    ///
    /// # Errors
    /// Rien d'ouvert, ami inconnu.
    pub fn invite_answer(&mut self, what: Shared, guest: u32, accept: bool) -> Result<(), String> {
        let host = self.opened(what)?;
        let guests = host.status().guests;
        if !guests.iter().any(|g| g.guest == guest) {
            let known: Vec<String> = guests
                .iter()
                .map(|g| format!("{} ({})", g.guest, g.name))
                .collect();
            return Err(format!(
                "ami {guest} introuvable, amis : {}",
                if known.is_empty() {
                    "aucun".to_owned()
                } else {
                    known.join(", ")
                }
            ));
        }
        if accept {
            host.accept(guest);
        } else {
            host.dismiss(guest);
        }
        Ok(())
    }

    /// Change le code (`renew`) ou ferme l'entrée ; les amis présents restent.
    ///
    /// # Errors
    /// Rien d'ouvert.
    pub fn invite_revoke(&mut self, what: Shared, renew: bool) -> Result<(), String> {
        let host = self.opened(what)?;
        if renew {
            host.renew();
        } else {
            host.revoke();
        }
        Ok(())
    }

    fn opened(&self, what: Shared) -> Result<&HostService, String> {
        self.invites.host(what).ok_or_else(|| {
            format!(
                "rien n'est ouvert aux amis pour « {} » : invite_open d'abord",
                what.name()
            )
        })
    }

    /// Code, lien et amis (outil `invite_status`, fenêtre Collaboration).
    #[must_use]
    pub fn invite_status(&self, what: Shared) -> Value {
        let Some(host) = self.invites.host(what) else {
            let joined = self
                .invites
                .joined
                .as_ref()
                .filter(|_| what == Shared::Editor);
            return match joined {
                Some((guest, _)) => {
                    let status = guest.status();
                    json!({
                        "what": what.name(), "open": false,
                        "joined": self.invites.joining.is_none(),
                        "host": status.host, "direct": status.direct, "ping_ms": status.ping_ms,
                    })
                }
                None => json!({ "what": what.name(), "open": false }),
            };
        };
        let status = host.status();
        let page = self
            .project
            .as_ref()
            .and_then(|p| p.settings.multiplayer.as_ref())
            .and_then(|m| m.page.as_deref())
            .filter(|_| what == Shared::Game);
        json!({
            "what": what.name(),
            "open": true,
            "code": status.invitation.map(|i| i.code.to_string()),
            "spoken": status.invitation.map(|i| i.code.spoken()),
            "link": status.invitation.map(|i| i.link(page)),
            "everywhere": status.online,
            "players": status.guests.iter().map(|g| json!({
                "guest": g.guest, "name": g.name, "waits": g.asking, "direct": g.direct,
                "ping_ms": g.ping_ms,
            })).collect::<Vec<_>>(),
            "problem": status.problem.map(|e| e.to_string()),
        })
    }

    /// Attend le code, ou l'entrée dans la scène d'un ami, pour qu'un outil MCP les rende.
    ///
    /// # Errors
    /// Code inconnu, hôte qui ne répond pas ou qui refuse.
    pub(crate) fn invite_wait(&mut self, what: Shared) -> Result<Value, String> {
        let start = Instant::now();
        while start.elapsed() < WAIT {
            let ready = match self.invites.host(what) {
                Some(host) => {
                    let status = host.status();
                    status.invitation.is_some() || status.problem.is_some()
                }
                None => match self.invites_frame() {
                    Err(e) => return Err(e),
                    Ok(()) => self.invites.joining.is_none(),
                },
            };
            if ready {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(self.invite_status(what))
    }

    /// Une image : amis qui arrivent, entrée dans la scène d'un ami, fin de ce qui était ouvert.
    ///
    /// # Errors
    /// L'entrée demandée a échoué.
    pub(crate) fn invites_frame(&mut self) -> Result<(), String> {
        if self.invites.game.is_some() && !self.multiplayer_running() {
            self.invite_close(Shared::Game);
        }
        let hosts = self.collab.as_ref().is_some_and(|s| s.is_host());
        if self.invites.editor.is_some() && !hosts {
            self.invite_close(Shared::Editor);
        }
        let mut lines = Vec::new();
        for what in [Shared::Game, Shared::Editor] {
            let Some(host) = self.invites.host(what) else {
                continue;
            };
            while let Some(event) = host.event() {
                match event {
                    HostEvent::Invitation(i) => {
                        lines.push(format!("code à donner : {}", i.code.spaced()));
                    }
                    HostEvent::Asking { name, .. } => {
                        lines.push(format!("{name} demande à entrer (fenêtre Collaboration)"));
                    }
                    HostEvent::Joined { name, .. } => lines.push(format!("{name} est entré")),
                    HostEvent::Failed(e) => lines.push(e.to_string()),
                    HostEvent::Left { .. } | HostEvent::Replaced => {}
                }
            }
        }
        for line in lines {
            self.say(Severity::Info, format!("invitation : {line}"));
        }
        self.enter()
    }

    /// Entre dans la scène de l'ami dès que son éditeur a répondu.
    fn enter(&mut self) -> Result<(), String> {
        let Some((guest, pipe)) = &self.invites.joined else {
            return Ok(());
        };
        if self.invites.joining.is_none() {
            let gone = matches!(
                guest.status().state,
                GuestState::Paused | GuestState::Failed(_)
            );
            if gone || self.collab.is_none() {
                self.invites.joined = None;
            }
            return Ok(());
        }
        if let GuestState::Failed(e) = guest.status().state {
            self.invites.joined = None;
            self.invites.joining = None;
            let line = format!("invitation : {e}");
            self.say(Severity::Error, line.clone());
            return Err(line);
        }
        if let Some((address, token)) = pipe.session()
            && let Some(joining) = self.invites.joining.take()
        {
            let address = address.to_string();
            let entered = self.collab_join(&address, &token, &joining.name, joining.kind);
            if let Err(e) = entered {
                self.invites.joined = None;
                self.say(Severity::Error, e.clone());
                return Err(e);
            }
        }
        Ok(())
    }
}

fn asked(args: &Map<String, Value>) -> Result<Shared, String> {
    match args.get("what").and_then(Value::as_str) {
        None | Some("game") => Ok(Shared::Game),
        Some("editor") => Ok(Shared::Editor),
        Some(other) => Err(format!("« what » invalide : {other} (game ou editor)")),
    }
}

impl EditorState {
    /// Outils MCP `invite_*`.
    pub(crate) fn invite_tool(
        &mut self,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Result<String, String> {
        let what = asked(args)?;
        let flag = |key: &str| args.get(key).and_then(Value::as_bool);
        let name = args.get("name").and_then(Value::as_str);
        match tool {
            "invite_open" => {
                let friends = args.get("friends").and_then(Value::as_u64).unwrap_or(2);
                let friends = u16::try_from(friends).unwrap_or(MOST);
                self.invite_open(what, friends, name.unwrap_or("hôte"))?;
                return self.invite_wait(what).map(|v| v.to_string());
            }
            "invite_accept" => {
                let guest = args.get("guest").and_then(Value::as_u64);
                let guest = guest
                    .and_then(|g| u32::try_from(g).ok())
                    .ok_or("argument « guest » requis (numéro donné par invite_status)")?;
                let accept = flag("accept").ok_or("argument « accept » requis (true ou false)")?;
                self.invite_answer(what, guest, accept)?;
                return Ok(if accept {
                    "ami accepté"
                } else {
                    "ami retiré"
                }
                .to_owned());
            }
            "invite_revoke" => {
                let renew = flag("renew") == Some(true);
                self.invite_revoke(what, renew)?;
                return Ok(if renew {
                    "nouveau code demandé : invite_status le donne"
                } else {
                    "plus personne n'entre avec un code"
                }
                .to_owned());
            }
            "invite_close" => {
                self.opened(what)?;
                self.invite_close(what);
                return Ok("invitation fermée".to_owned());
            }
            "invite_join" => {
                let code = args.get("code").and_then(Value::as_str);
                let code = code.ok_or("argument « code » requis")?;
                let kind = match args.get("kind").and_then(Value::as_str) {
                    Some("ai") => PeerKind::Ai,
                    _ => PeerKind::Human,
                };
                self.invite_join(what, code, name.unwrap_or("invité"), kind)?;
                if what == Shared::Game {
                    return Ok("fenêtre de jeu ouverte : elle rejoint la partie".to_owned());
                }
                return self.invite_wait(what).map(|v| v.to_string());
            }
            _ => {}
        }
        Ok(self.invite_status(what).to_string())
    }
}
