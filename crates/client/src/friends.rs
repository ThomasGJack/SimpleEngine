//! Jouer entre amis avec un code (phase 215), côté partie : l'hôte ouvre sa partie à ses amis, un
//! ami entre avec le code, et la partie continue chez un autre si l'hôte s'en va.
//!
//! Le serveur de jeu ne change pas : il tourne chez l'hôte, qui le relie à ses amis
//! ([`se_invite::HostService`]). Chez un ami, le jeu se connecte à une adresse de son propre
//! ordinateur, tenue par [`se_invite::GuestService`].
//!
//! | Valeur d'écran | Sens |
//! |---|---|
//! | `invite.code` | code à dire, « ABC DEF » |
//! | `invite.link` | lien complet |
//! | `invite.players` | texte : amis présents |
//! | `invite.status` | texte : ce qui se passe |
//! | `invite.open` | la partie est ouverte aux amis |
//!
//! Actions d'écran : `invite` (ouvre l'écran), `invite.copy`, `invite.renew`, `invite.revoke`,
//! `invite.accept:N`, `invite.dismiss:N`.

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use se_ecs::world::World;
use se_invite::{
    GuestInfo, GuestService, GuestState, Handover, HostEvent, HostService, Invitation, InviteCode,
    InviteError, RelayAddress, RoomKind, Settings, Table,
};
use se_net::NetClient;
use se_ui::{FlowEvent, ScreenDoc, UiFlow, UiValue};
use serde::{Deserialize, Serialize};

use crate::game::GameSource;
use crate::online_menu::{Hosting, LocalServer};

/// Écran de l'invitation, que le jeu peut remplacer par le sien.
pub const INVITE_SCREEN: &str = "inviter";
/// Écran d'accueil d'un jeu entre amis qui n'a pas de menu.
pub const HOME_SCREEN: &str = "entre_amis";
/// Menu de pause d'un jeu en ligne qui n'en a pas.
const PAUSE: &str = include_str!("../screens/pause_en_ligne.seui");
const HOME: &str = include_str!("../screens/entre_amis.seui");
/// Dernier bouton de l'accueil ; celui du serveur du jeu se place juste avant.
const LAST_BUTTON: &str = r#"{
            "type": "button",
            "id": "friends.quit","#;
/// Bouton des jeux qui ont un serveur à eux.
const SERVER_BUTTON: &str = r#"{
            "type": "button",
            "id": "friends.server",
            "text": "Rejoindre le serveur du jeu",
            "action": "server",
            "variant": "secondary",
            "width": 360
          },
          "#;
/// Copie de la partie tenue par le serveur hébergé.
pub const KEPT_FILE: &str = "partie-en-cours.copie";
/// Copie de la partie d'un ami.
const FRIEND_FILE: &str = "partie-d-un-ami.copie";
/// Dernière partie jouée entre amis : revenir avec le même code rend le même personnage.
const SEAT_FILE: &str = "partie-entre-amis.json";
/// Le serveur hébergé écrit sa dernière copie en s'arrêtant.
const SERVER_ENDS: Duration = Duration::from_secs(8);

/// Ce qu'il faut pour ouvrir ou rejoindre une partie.
#[derive(Debug, Clone)]
pub struct FriendsSetup {
    /// Jeu : sans lui, ce joueur ne peut pas reprendre la partie d'un ami.
    pub game: Option<GameSource>,
    /// Nom du joueur.
    pub name: String,
    /// Dossier du joueur.
    pub user_dir: PathBuf,
    /// Programme `server` (absent : cherché à côté du jeu).
    pub server: Option<PathBuf>,
    /// Le joueur ne passe que par le relais.
    pub hide_address: bool,
}

/// Nom court et stable du jeu : un code d'un autre jeu est refusé clairement.
#[must_use]
pub fn app_id(game: Option<&GameSource>) -> String {
    game.map_or_else(
        || "simpleengine".to_owned(),
        |g| g.project.executable_name(),
    )
}

impl FriendsSetup {
    fn relay(&self) -> Result<Option<RelayAddress>, InviteError> {
        let project = self.game.as_ref();
        let multiplayer = project.and_then(|g| g.project.multiplayer.as_ref());
        RelayAddress::choose(multiplayer.and_then(|m| m.relay.as_deref()))
    }

    /// Page web où le jeu se joue, pour le lien.
    fn page(&self) -> Option<&str> {
        self.game
            .as_ref()?
            .project
            .multiplayer
            .as_ref()?
            .page
            .as_deref()
    }

    fn settings(&self, copy: Option<PathBuf>, can_host: bool) -> Result<Settings, InviteError> {
        Ok(Settings {
            table: Table {
                kind: RoomKind::Game,
                app: app_id(self.game.as_ref()),
                name: self.name.clone(),
                hide_address: self.hide_address,
                can_host,
            },
            relay: self.relay()?,
            copy,
        })
    }

    /// Réglages du serveur de ce jeu, si ce joueur peut héberger : un ordinateur, avec le
    /// programme du serveur.
    fn hosting(&self) -> Option<Hosting> {
        if crate::warmup::like_a_phone() {
            return None;
        }
        let game = self.game.as_ref()?;
        Hosting::of(game, self.server.as_deref(), &self.user_dir).ok()
    }

    /// Vérifie un code avant d'ouvrir la partie.
    ///
    /// # Errors
    /// Code mal écrit ou inconnu, personne ne répond.
    pub fn check(&self, typed: &str) -> Result<Invitation, InviteError> {
        let invitation: Invitation = typed.parse()?;
        let service = GuestService::join(self.settings(None, false)?, invitation)?;
        service.wait_found(Duration::from_secs(8))?;
        Ok(invitation)
    }
}

/// Place de ce joueur dans une partie.
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct LastSeat {
    version: u32,
    code: InviteCode,
    token: String,
}

/// Partie qu'un ami reprend : son serveur démarre.
struct TakingOver {
    handover: Handover,
    server: Receiver<Result<LocalServer, String>>,
}

/// Amis de la partie en cours.
pub struct Friends {
    setup: FriendsSetup,
    host: Option<HostService>,
    guest: Option<GuestService>,
    /// Numéro de la partie de l'hôte rejoint : il change quand un autre la reprend.
    epoch: Option<u32>,
    taking: Option<TakingOver>,
    /// Serveur lancé pour reprendre la partie d'un ami.
    server: Option<LocalServer>,
    /// La partie est chez ce joueur ; l'entrée standard tient son serveur.
    leash: bool,
    game: SocketAddr,
    problem: Option<InviteError>,
    said: String,
    page: Option<serde_json::Value>,
    seat: Option<LastSeat>,
    /// Lignes pour la console.
    pub messages: Vec<String>,
}

impl std::fmt::Debug for Friends {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Friends")
            .field("host", &self.host.is_some())
            .field("guest", &self.guest.is_some())
            .finish_non_exhaustive()
    }
}

impl Friends {
    /// Partie jouée au serveur `game`. `hosted` : son serveur est tenu par l'entrée standard.
    #[must_use]
    pub fn new(setup: FriendsSetup, game: SocketAddr, hosted: bool) -> Self {
        Self {
            setup,
            host: None,
            guest: None,
            epoch: None,
            taking: None,
            server: None,
            leash: hosted,
            game,
            problem: None,
            said: String::new(),
            page: None,
            seat: None,
            messages: Vec::new(),
        }
    }

    /// Rejoint la partie de `invitation`. Le jeu se connecte ensuite à [`Self::address`].
    ///
    /// # Errors
    /// Relais mal réglé, prise réseau refusée.
    pub fn join(setup: FriendsSetup, invitation: Invitation) -> Result<Self, InviteError> {
        let can_host = setup.hosting().is_some();
        let copy = can_host.then(|| setup.user_dir.join(FRIEND_FILE));
        if let Some(copy) = &copy {
            // Celle d'une autre partie.
            let _ = std::fs::remove_file(copy);
            let _ = std::fs::create_dir_all(&setup.user_dir);
        }
        let guest = GuestService::join(setup.settings(copy, can_host)?, invitation)?;
        let mut friends = Self::new(setup, guest.address(), false);
        friends.seat = std::fs::read(friends.setup.user_dir.join(SEAT_FILE))
            .ok()
            .and_then(|text| serde_json::from_slice::<LastSeat>(&text).ok())
            .filter(|seat| seat.version == 1 && seat.code == invitation.code);
        friends.guest = Some(guest);
        Ok(friends)
    }

    /// Jeton du personnage que ce joueur avait dans cette partie.
    #[must_use]
    pub fn known_token(&self) -> Option<String> {
        self.seat.as_ref().map(|seat| seat.token.clone())
    }

    /// Note la place de ce joueur, pour un retour avec le même code.
    fn remember_seat(&mut self, net: &NetClient) {
        let (Some(token), Some(invitation)) = (net.session_token(), self.invitation()) else {
            return;
        };
        let seat = LastSeat {
            version: 1,
            code: invitation.code,
            token: token.to_owned(),
        };
        if self.seat.as_ref() == Some(&seat) {
            return;
        }
        let written = std::fs::create_dir_all(&self.setup.user_dir)
            .map_err(|e| e.to_string())
            .and_then(|()| serde_json::to_string(&seat).map_err(|e| e.to_string()))
            .and_then(|text| {
                se_core::write_atomic(self.setup.user_dir.join(SEAT_FILE), text)
                    .map_err(|e| e.to_string())
            });
        if let Err(e) = written {
            self.messages
                .push(format!("place dans la partie non gardée : {e}"));
        }
        self.seat = Some(seat);
    }

    /// Tient le serveur de la partie, au lieu de l'entrée standard.
    pub fn own_server(&mut self, server: LocalServer) {
        self.server = Some(server);
    }

    /// Adresse à laquelle se connecte le jeu.
    #[must_use]
    pub fn address(&self) -> SocketAddr {
        self.game
    }

    /// Ce joueur peut inviter : la partie est chez lui, ou il est entré par un code.
    #[must_use]
    pub fn can_invite(&self) -> bool {
        self.game.ip().is_loopback()
    }

    /// Ouvre la partie de ce joueur à ses amis.
    ///
    /// # Errors
    /// Partie d'un serveur distant, relais mal réglé, prise réseau refusée.
    pub fn open(&mut self) -> Result<(), InviteError> {
        if self.host.is_some() || self.guest.is_some() {
            return Ok(());
        }
        if !self.can_invite() {
            return Err(InviteError::System {
                what: "Inviter".to_owned(),
                reason: "cette partie est sur un serveur : vos amis la rejoignent à son adresse"
                    .to_owned(),
            });
        }
        self.open_host(None)
    }

    fn open_host(&mut self, resume: Option<Handover>) -> Result<(), InviteError> {
        let copy = self.setup.user_dir.join(KEPT_FILE);
        let keeps = self.leash || self.server.is_some();
        let settings = self.setup.settings(keeps.then_some(copy), true)?;
        self.host = Some(HostService::open(settings, MAX_FRIENDS, self.game, resume)?);
        self.problem = None;
        Ok(())
    }

    /// Code et lien de la partie, quand ils sont prêts.
    #[must_use]
    pub fn invitation(&self) -> Option<Invitation> {
        match (&self.host, &self.guest) {
            (Some(host), _) => host.status().invitation,
            (None, Some(guest)) => Some(guest.status().invitation),
            _ => None,
        }
    }

    /// Lien complet de la partie.
    #[must_use]
    pub fn link(&self) -> Option<String> {
        Some(self.invitation()?.link(self.setup.page()))
    }

    /// Amis chez l'hôte (vide chez un ami).
    #[must_use]
    pub fn guests(&self) -> Vec<GuestInfo> {
        self.host
            .as_ref()
            .map_or_else(Vec::new, |h| h.status().guests)
    }

    /// Ami qui reprendrait la partie si ce joueur s'en allait.
    #[must_use]
    pub fn heir(&self) -> Option<u32> {
        self.host.as_ref()?.status().heir
    }

    /// Ce joueur tient la partie.
    #[must_use]
    pub fn is_host(&self) -> bool {
        self.host.is_some()
    }

    /// L'entrée a échoué, ou la partie est finie.
    #[must_use]
    pub fn failure(&self) -> Option<String> {
        match self.guest.as_ref()?.status().state {
            GuestState::Failed(e) => Some(e.to_string()),
            _ => None,
        }
    }

    /// Ce qui se passe, en une phrase ; vide si tout va bien et que rien n'est ouvert.
    #[must_use]
    pub fn status(&self) -> String {
        if self.taking.is_some() {
            return "Votre ami est parti : la partie reprend chez vous…".to_owned();
        }
        if let Some(e) = &self.problem {
            return e.to_string();
        }
        if let Some(guest) = &self.guest {
            let status = guest.status();
            let host = if status.host.is_empty() {
                "votre ami"
            } else {
                &status.host
            };
            return match status.state {
                GuestState::Searching if status.found => format!("Connexion à {host}…"),
                GuestState::Searching => "Recherche de la partie…".to_owned(),
                GuestState::Asking => format!("{host} doit accepter votre demande…"),
                GuestState::Open(_) => format!("Partie de {host}"),
                GuestState::Paused => {
                    format!("{host} est parti. La partie attend son retour.")
                }
                GuestState::TakeOver(_) => "La partie reprend chez vous…".to_owned(),
                GuestState::Failed(e) => e.to_string(),
            };
        }
        let Some(host) = &self.host else {
            return String::new();
        };
        let status = host.status();
        if status.replaced {
            return "Un ami a repris la partie pendant la coupure. Le code y mène toujours."
                .to_owned();
        }
        match (&status.invitation, &status.problem) {
            (_, Some(e)) => e.to_string(),
            (None, _) => "Préparation du code…".to_owned(),
            (Some(_), _) if !status.online => {
                "Sans internet : le code marche dans cette maison, sur le même réseau.".to_owned()
            }
            (Some(_), _) => "Donnez ce code à vos amis. Il marche quelques heures.".to_owned(),
        }
    }

    /// Suit la partie : pause, reprise par un ami, nouvel hôte.
    pub fn step(&mut self, net: &mut NetClient) {
        while let Some(event) = self.host.as_ref().and_then(HostService::event) {
            match event {
                HostEvent::Joined { name, .. } => {
                    self.messages.push(format!("{name} rejoint la partie"));
                }
                HostEvent::Asking { name, .. } => {
                    self.messages.push(format!("{name} demande à entrer"));
                }
                _ => {}
            }
        }
        self.follow_server(net);
        self.remember_seat(net);
        let Some(guest) = &self.guest else {
            return;
        };
        match guest.status().state {
            GuestState::Open(epoch) => {
                let moved = self
                    .epoch
                    .replace(epoch)
                    .is_some_and(|before| before != epoch);
                if moved || net.is_held() {
                    net.resume_at(guest.address());
                }
            }
            GuestState::Paused if self.epoch.is_some() && !net.is_held() => {
                net.hold("l'hôte est parti");
            }
            GuestState::TakeOver(handover) if self.taking.is_none() => {
                net.hold("la partie reprend chez vous");
                self.take_over(handover);
            }
            GuestState::Failed(e) if !net.is_held() => net.hold(e.to_string()),
            _ => {}
        }
    }

    /// Lance ici le serveur de la partie, à partir de la copie tenue.
    fn take_over(&mut self, handover: Handover) {
        let Some(mut hosting) = self.setup.hosting() else {
            return;
        };
        hosting.take_over = Some(self.setup.user_dir.join(FRIEND_FILE));
        hosting.save_dir = self.setup.user_dir.join("partie-d-un-ami");
        // Les réglages de l'ami ont pu prendre le port du jeu : n'importe lequel convient.
        hosting.any_port = true;
        let (send, server) = channel();
        let started = std::thread::Builder::new()
            .name("reprise de la partie".to_owned())
            .spawn(move || drop(send.send(hosting.start())));
        if let Err(e) = started {
            self.messages.push(format!("reprise impossible : {e}"));
        }
        self.taking = Some(TakingOver { handover, server });
    }

    fn follow_server(&mut self, net: &mut NetClient) {
        let answer = match &self.taking {
            Some(taking) => match taking.server.try_recv() {
                Ok(answer) => answer,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => Err("serveur non lancé".to_owned()),
            },
            None => return,
        };
        let Some(taking) = self.taking.take() else {
            return;
        };
        match answer {
            Ok(server) => {
                self.game = SocketAddr::from(([127, 0, 0, 1], server.port));
                self.server = Some(server);
                // Cet ami devient l'hôte : les autres le retrouvent par le même code.
                self.guest = None;
                if let Err(e) = self.open_host(Some(taking.handover)) {
                    self.messages
                        .push(format!("partie rouverte sans invités : {e}"));
                    self.problem = Some(e);
                }
                net.resume_at(self.game);
                self.messages
                    .push("la partie continue chez vous".to_owned());
            }
            Err(e) => {
                self.messages.push(format!("reprise impossible : {e}"));
                // Un autre ami, ou l'hôte à son retour, peut encore la reprendre.
                self.setup.game = None;
            }
        }
    }

    /// Ce joueur quitte. Hôte : son serveur écrit sa dernière copie, et un ami continue.
    pub fn leave(&mut self) {
        let host = self.host.take();
        if let Some(host) = &host {
            host.freeze();
        }
        if let Some(server) = &mut self.server {
            server.stop(SERVER_ENDS);
        }
        if std::mem::take(&mut self.leash) {
            crate::online_menu::release_server();
        }
        if let Some(host) = host {
            host.leave();
        }
        self.guest = None;
    }

    /// Panne nette, pour les essais : ni serveur, ni mot aux amis.
    pub fn vanish(&mut self) {
        if let Some(host) = self.host.take() {
            host.vanish();
        }
        if let Some(server) = &mut self.server {
            server.kill();
        }
    }

    /// Répond aux actions d'écran, et tient les écrans à jour.
    pub fn screens(&mut self, world: &mut World, events: &[FlowEvent]) {
        for event in events {
            if let FlowEvent::Action { action, .. } = event {
                self.act(world, action);
            }
        }
        self.show(world);
    }

    /// Fait l'action d'écran `action`. `false` : elle n'est pas d'ici.
    pub fn act(&mut self, world: &mut World, action: &str) -> bool {
        let number = |text: &str| text.parse::<u32>().ok();
        match action {
            "invite" => {
                if let Err(e) = self.open() {
                    self.problem = Some(e);
                }
                self.show(world);
                if let Some(mut flow) = world.get_non_send_mut::<UiFlow>()
                    && flow.current() != Some(INVITE_SCREEN)
                    && let Err(e) = flow.open(INVITE_SCREEN)
                {
                    self.messages.push(e.to_string());
                }
            }
            "invite.copy" => {
                self.said = match self.link().map(|link| copy_text(&link)) {
                    Some(Ok(())) => "Lien copié : collez-le dans un message.".to_owned(),
                    Some(Err(e)) => format!("Copie impossible : {e}"),
                    None => String::new(),
                };
            }
            "invite.renew" => {
                if let Some(host) = &self.host {
                    host.renew();
                    self.said = "Nouveau code : l'ancien ne marche plus.".to_owned();
                }
            }
            "invite.revoke" => {
                if let Some(host) = &self.host {
                    host.revoke();
                    self.said = "Plus personne ne peut entrer avec un code.".to_owned();
                }
            }
            _ => match action.split_once(':') {
                Some(("invite.accept", guest)) => {
                    if let (Some(host), Some(guest)) = (&self.host, number(guest)) {
                        host.accept(guest);
                    }
                }
                Some(("invite.dismiss", guest)) => {
                    if let (Some(host), Some(guest)) = (&self.host, number(guest)) {
                        host.dismiss(guest);
                    }
                }
                _ => return false,
            },
        }
        true
    }

    /// Écrit l'invitation dans les écrans.
    pub fn show(&mut self, world: &mut World) {
        let invitation = self.invitation();
        let code = invitation.map(|i| i.code.spaced()).unwrap_or_default();
        let link = self.link().unwrap_or_default();
        let guests = self.guests();
        let players = match guests.iter().filter(|g| !g.asking).count() {
            0 => String::new(),
            _ => guests
                .iter()
                .filter(|g| !g.asking)
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        };
        let status = if self.said.is_empty() {
            self.status()
        } else {
            self.said.clone()
        };
        let Some(mut flow) = world.get_non_send_mut::<UiFlow>() else {
            return;
        };
        let texts = [
            ("invite.code", &code),
            ("invite.link", &link),
            ("invite.players", &players),
            ("invite.status", &status),
        ];
        for (key, text) in texts {
            let value = UiValue::Text(text.clone());
            if flow.stored(key) != Some(&value) {
                flow.remember(key, value);
            }
        }
        let open = UiValue::Bool(self.host.is_some() || self.guest.is_some());
        if flow.stored("invite.open") != Some(&open) {
            flow.remember("invite.open", open);
        }
        let own = flow
            .doc(INVITE_SCREEN)
            .is_ok_and(|_| self.page.is_none() && flow.path_of(INVITE_SCREEN).is_file());
        if own {
            return;
        }
        let page = invite_page(
            &code,
            &link,
            &status,
            &guests,
            self.host.is_some(),
            self.heir(),
        );
        if self.page.as_ref() == Some(&page) {
            return;
        }
        let shown = serde_json::from_value::<ScreenDoc>(page.clone())
            .map_err(|e| e.to_string())
            .and_then(|doc| flow.insert(doc).map_err(|e| e.to_string()));
        if let Err(e) = shown {
            self.messages.push(format!("écran de l'invitation : {e}"));
        }
        self.page = Some(page);
    }
}

/// Amis au plus : au-delà, un vrai serveur convient mieux.
const MAX_FRIENDS: u16 = 32;

/// Ajoute au jeu en ligne qui n'en a pas un menu de pause, avec « Inviter des amis ».
pub fn add_pause(world: &mut World) -> Vec<String> {
    let Some(mut flow) = world.get_non_send_mut::<UiFlow>() else {
        return Vec::new();
    };
    if flow.main_menu().is_some() {
        return Vec::new();
    }
    let added = ScreenDoc::parse(PAUSE, "écran du moteur").and_then(|doc| flow.insert(doc));
    added.err().map(|e| e.to_string()).into_iter().collect()
}

/// Ajoute l'écran « Jouer entre amis » avant la partie, sauf si le jeu a le sien ; `first` : le
/// jeu s'ouvre dessus ; `server` : le jeu a un serveur à lui, que l'écran propose de rejoindre.
pub fn add_home(world: &mut World, first: bool, server: bool) -> Vec<String> {
    let Some(mut flow) = world.get_non_send_mut::<UiFlow>() else {
        return Vec::new();
    };
    let first = first && flow.stack().is_empty();
    let mut done = Ok(());
    if flow.doc(HOME_SCREEN).is_err() {
        // Ouvert depuis le menu du jeu, il y revient au lieu de quitter.
        let text = if first {
            HOME.to_owned()
        } else {
            HOME.replace("\"action\": \"quit\"", "\"action\": \"back\"")
                .replace("\"Quitter\"", "\"Retour\"")
        };
        let text = if server {
            text.replacen(LAST_BUTTON, &format!("{SERVER_BUTTON}{LAST_BUTTON}"), 1)
        } else {
            text
        };
        done = ScreenDoc::parse(&text, "écran du moteur").and_then(|doc| flow.insert(doc));
    }
    if first {
        done = done.and_then(|()| flow.open(HOME_SCREEN));
    }
    done.err().map(|e| e.to_string()).into_iter().collect()
}

/// Met `text` dans le presse-papiers, avec l'outil du système.
fn copy_text(text: &str) -> Result<(), String> {
    let tools: &[(&str, &[&str])] = if cfg!(windows) {
        &[("clip.exe", &[])]
    } else if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else {
        &[("wl-copy", &[]), ("xclip", &["-selection", "clipboard"])]
    };
    for (tool, args) in tools {
        let child = std::process::Command::new(tool)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            let written = child
                .stdin
                .take()
                .is_some_and(|mut stdin| stdin.write_all(text.as_bytes()).is_ok());
            if written && child.wait().is_ok_and(|s| s.success()) {
                return Ok(());
            }
        }
    }
    Err("dicter le code ou montrer le QR code".to_owned())
}

/// Écran de l'invitation : code, lien en QR code, amis présents ou qui demandent à entrer.
fn invite_page(
    code: &str,
    link: &str,
    status: &str,
    guests: &[GuestInfo],
    host: bool,
    heir: Option<u32>,
) -> serde_json::Value {
    use serde_json::json;
    const WIDTH: u32 = 360;
    let text = |text: &str, size: u32, color: &str| json!({"type": "text", "text": text, "size": size, "color": color, "wrap": true, "width": WIDTH});
    let button = |id: &str, label: &str, action: &str, variant: &str, width: u32| json!({"type": "button", "id": id, "text": label, "action": action, "variant": variant, "width": width});
    let mut column = vec![
        json!({"type": "text", "text": "Inviter des amis", "size": 28}),
        text(status, 15, "text_muted"),
    ];
    if !code.is_empty() {
        column.push(json!({"type": "text", "text": code, "id": "invite.code", "size": 58, "color": "accent"}));
        column.push(button(
            "invite.copy",
            "Copier le lien",
            "invite.copy",
            "primary",
            WIDTH,
        ));
    }
    for g in guests {
        let mut detail = match (g.asking, g.direct) {
            (true, _) => "demande à entrer".to_owned(),
            (_, true) => "connexion directe".to_owned(),
            (_, false) => "par le relais".to_owned(),
        };
        if heir == Some(g.guest) {
            detail.push_str(", reprend la partie si vous partez");
        }
        column.push(text(&format!("{} : {detail}", g.name), 16, "text"));
        let mut row = Vec::new();
        if g.asking {
            let action = format!("invite.accept:{}", g.guest);
            row.push(button(&action, "Accepter", &action, "primary", 150));
        }
        if host {
            let label = if g.asking { "Refuser" } else { "Retirer" };
            let action = format!("invite.dismiss:{}", g.guest);
            row.push(button(&action, label, &action, "ghost", 150));
        }
        column.push(json!({"type": "panel", "direction": "row", "gap": 8, "children": row}));
    }
    if host {
        column.push(
            json!({"type": "panel", "direction": "row", "gap": 10, "children": [
                button("invite.renew", "Changer le code", "invite.renew", "secondary", 175),
                button("invite.revoke", "Fermer l'entrée", "invite.revoke", "secondary", 175),
            ]}),
        );
        column.push(text(
            "La partie tourne sur cet ordinateur : son hôte pourrait tricher. Un jeu de \
             compétition garde un vrai serveur.",
            12,
            "text_muted",
        ));
    }
    column.push(button("invite.back", "Retour", "back", "ghost", WIDTH));
    let mut body = vec![json!({"type": "panel", "gap": 12, "children": column})];
    if let Some(qr) = (!link.is_empty()).then(|| qr_panel(link)).flatten() {
        body.push(qr);
    }
    json!({
        "version": 1, "name": INVITE_SCREEN, "overlay": true, "focus": "invite.back",
        "root": {
            "type": "panel", "align": "center", "justify": "center", "background": "scrim@0.6",
            "children": [{
                "type": "panel", "direction": "row", "align": "center", "gap": 28,
                "background": "panel", "radius": 16, "border": "border", "padding": 28,
                "children": body,
            }],
        },
    })
}

/// QR code en bandes noires sur fond blanc, avec sa marge.
fn qr_panel(link: &str) -> Option<serde_json::Value> {
    use serde_json::json;
    const CELL: usize = 6;
    let modules = se_invite::qr(link).ok()?;
    let side = (modules.len() + 8) * CELL;
    let mut bars = Vec::new();
    for (y, row) in modules.iter().enumerate() {
        let mut x = 0;
        while x < row.len() {
            let length = row[x..].iter().take_while(|m| **m == row[x]).count();
            if row[x] {
                bars.push(json!({
                    "type": "panel", "absolute": true, "background": "#000000",
                    "left": (x + 4) * CELL, "top": (y + 4) * CELL,
                    "width": length * CELL, "height": CELL,
                }));
            }
            x += length;
        }
    }
    Some(json!({
        "type": "panel", "width": side, "height": side, "background": "#ffffff",
        "alt": "QR code du lien d'invitation", "children": bars,
    }))
}

/// Dossier du joueur pour ce jeu.
#[must_use]
pub fn user_dir(game: Option<&GameSource>) -> PathBuf {
    se_platform::paths::user_data_dir(&app_id(game))
}
