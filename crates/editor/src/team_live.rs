//! Phase 223 : la scène ouverte, partagée en direct avec l'équipe.
//!
//! Dès que la scène d'un projet partagé est à jour, l'éditeur entre dans son **salon** sur le
//! serveur d'équipe : chaque commande y part, et celles des autres arrivent, toutes dans le même
//! ordre pour tout le monde. Hors ligne, on continue : ce qui manque part au retour.
//!
//! Le serveur désigne un seul **rédacteur**, qui enregistre la scène pour tous. Ce qu'un autre a
//! réservé est refusé ici avant même de bouger, avec le nom de qui et pourquoi ; le serveur le
//! refuse aussi, au cas où.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::time::{Duration, Instant};

use se_collab::{CollabSession, PeerInfo, RoomEntity, room_scene};
use se_command::{Command, CommandSource, EntityId, Guard};
use se_ecs::world::World;
use se_team::room::{LiveEvent, LiveLink, Place};
use se_team::sync::{Live, keep_aside, note_live_copy};
use se_team::work::{Hold, SceneView, Target, Who, touch};
use serde_json::{Value, json};

use crate::state::{EditorState, Severity};

/// Attentes entre deux essais de connexion.
const RETRY: [u64; 5] = [1, 2, 5, 10, 20];
/// Un enregistrement qui n'a pas abouti est refait après ce temps.
const SAVE_AGAIN: Duration = Duration::from_secs(5);
/// Un objet changé par un autre lui reste un instant, comme sur le serveur.
const FRESH: Duration = Duration::from_secs(5);
/// Un script en cours d'écriture est signalé aussi souvent.
const HOLD_AGAIN: Duration = Duration::from_secs(45);

/// Message du salon, à sa place dans l'ordre.
pub(crate) enum Order {
    /// Commande acceptée, de cet éditeur ou d'un autre.
    Do(u32, Command),
    /// Notre plus ancienne commande est refusée.
    No(String),
}

/// Ce qu'on partage : projet, serveur, scène (vide : aucune).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Wanted {
    dir: PathBuf,
    project: String,
    server: String,
    scene: String,
}

struct Joined {
    key: String,
    peer: u32,
    seq: u64,
}

/// Ce que la garde de l'historique doit savoir.
#[derive(Default)]
struct Watch {
    me: Option<Who>,
    dir: PathBuf,
    scene: String,
    holds: Vec<Hold>,
    /// Heure du serveur à la réception de la liste.
    now: (u64, Option<Instant>),
    /// Objets que d'autres viennent de changer.
    recent: HashMap<u64, (String, Instant)>,
}

/// Lien en direct avec l'équipe.
#[derive(Default)]
pub struct TeamLive {
    /// La personne préfère n'envoyer que ses scènes enregistrées.
    off: bool,
    wanted: Option<Wanted>,
    link: Option<(LiveLink, String)>,
    /// Scène dont le fichier est à jour : on peut entrer.
    ready: bool,
    /// Sa version affichée est à relire avant d'entrer.
    reload: bool,
    joined: Option<Joined>,
    /// Entré, ou de retour : les commandes peuvent partir.
    flowing: bool,
    /// La scène affichée est plus ancienne que son fichier, reçu de l'équipe entre-temps.
    stale: bool,
    /// Reçu pendant une partie : la scène d'édition attend « Arrêter ».
    held: Option<Value>,
    inbox: Vec<Order>,
    tries: usize,
    retry: Option<Instant>,
    since: Option<Instant>,
    /// Tout le travail du salon n'est pas encore enregistré dans le projet.
    unsaved: bool,
    writer: bool,
    /// Enregistrement demandé par le serveur, et heure du dernier essai.
    save: Option<Option<Instant>>,
    /// Enregistrement en route, jusqu'à ce changement.
    saving: Option<u64>,
    /// Scène quittée en dernier, à enregistrer encore.
    closing: Option<(String, u64)>,
    base: bool,
    /// La personne ou son IA a demandé l'enregistrement.
    asked: bool,
    selected: Option<EntityId>,
    writing: Option<(String, Instant)>,
    asks_told: BTreeSet<(u64, String, u64)>,
    watch: Arc<RwLock<Watch>>,
    /// « Qui fait quoi », tel que le serveur l'a donné en dernier.
    pub board: Option<Value>,
    /// Derniers refus : ce qui a été défait ici, pour les IA.
    pub refused: Vec<String>,
}

struct WorldView<'a>(RefCell<&'a mut World>);

impl WorldView<'_> {
    fn read<T>(&self, id: u64, f: impl Fn(&mut World, se_ecs::entity::Entity) -> T) -> Option<T> {
        let mut world = self.0.borrow_mut();
        let entity = se_ecs::find_entity(&mut world, EntityId(id))?;
        Some(f(&mut world, entity))
    }
}

impl SceneView for WorldView<'_> {
    fn parent(&self, id: u64) -> Option<u64> {
        self.read(id, |w, e| {
            let up = se_ecs::parent_of(w, e)?;
            w.get::<EntityId>(up).map(|i| i.0)
        })?
    }

    fn children(&self, id: u64) -> Vec<u64> {
        self.read(id, |w, e| {
            se_ecs::children_of(w, e)
                .into_iter()
                .filter_map(|c| w.get::<EntityId>(c).map(|i| i.0))
                .collect()
        })
        .unwrap_or_default()
    }

    fn place(&self, id: u64) -> Option<[f64; 2]> {
        self.read(id, |w, e| {
            if let Some(t) = w.get::<se_ecs::Transform3d>(e) {
                let p = t.translation;
                return Some([f64::from(p.x), f64::from(p.z)]);
            }
            let p = w.get::<se_ecs::Transform>(e)?.translation;
            Some([f64::from(p.x), f64::from(p.y)])
        })?
    }
}

/// Fichiers écrits ou déplacés par une commande.
fn files<'a>(command: &'a Command, out: &mut Vec<&'a str>) {
    match command {
        Command::WriteFile { path, .. } => out.push(path),
        Command::MoveFile { from, to } => out.extend([from.as_str(), to.as_str()]),
        Command::Batch { commands, .. } => commands.iter().for_each(|c| files(c, out)),
        _ => {}
    }
}

impl Watch {
    fn time(&self) -> u64 {
        self.now.0 + self.now.1.map_or(0, |t| t.elapsed().as_secs())
    }

    /// Refuse ce qui est réservé par quelqu'un d'autre.
    fn check(
        &self,
        world: &mut World,
        source: &CommandSource,
        command: &Command,
    ) -> Result<(), String> {
        let Some(me) = &self.me else { return Ok(()) };
        if !matches!(source, CommandSource::Editor | CommandSource::Mcp { .. }) {
            return Ok(());
        }
        let who = Who {
            ai: source.is_ai(),
            ..me.clone()
        };
        let now = self.time();
        let mut holds = self
            .holds
            .iter()
            .filter(|h| !who.may_touch(&h.who) && h.until() > now)
            .peekable();
        let recent = self.recent.values().any(|(_, t)| t.elapsed() < FRESH);
        if holds.peek().is_none() && !recent {
            return Ok(());
        }
        let mut written = Vec::new();
        files(command, &mut written);
        let written: Vec<String> = written
            .into_iter()
            .filter_map(|p| shared_path(&self.dir, Path::new(p)))
            .collect();
        let view = WorldView(RefCell::new(world));
        let touched = if self.scene.is_empty() || !written.is_empty() {
            None
        } else {
            let json = serde_json::to_value(command).map_err(|e| e.to_string())?;
            Some(touch(&view, &json))
        };
        for hold in holds {
            let hit = written.iter().any(|p| hold.target.covers(p))
                || touched
                    .as_ref()
                    .is_some_and(|t| t.hits(&self.scene, &hold.target));
            if hit {
                return Err(hold.refusal(now));
            }
        }
        let busy = touched.iter().flat_map(|t| &t.own).find_map(|id| {
            let (name, at) = self.recent.get(id)?;
            (at.elapsed() < FRESH).then(|| {
                let object = view
                    .read(*id, |w, e| w.get::<se_ecs::Name>(e).map(|n| n.0.clone()))
                    .flatten()
                    .map_or_else(|| format!("n° {id}"), |n| format!("« {n} »"));
                format!(
                    "l'objet {object} est en train d'être modifié par {name} : réessayer dans \
                     quelques secondes"
                )
            })
        });
        busy.map_or(Ok(()), Err)
    }
}

/// Chemin de `path` dans le projet `dir`, écrit comme sur le serveur.
pub(crate) fn shared_path(dir: &Path, path: &Path) -> Option<String> {
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_owned());
    // Un fichier pas encore créé : son dossier existe peut-être.
    let full = match (path.canonicalize(), path.parent(), path.file_name()) {
        (Ok(p), _, _) => p,
        (_, Some(up), Some(name)) => real(up).join(name),
        _ => path.to_owned(),
    };
    let rel = full.strip_prefix(real(dir)).ok()?.to_str()?;
    Some(rel.replace('\\', "/"))
}

fn holds_of(board: &Value) -> Vec<Hold> {
    let read = |h: &Value| {
        Some(Hold {
            id: h["id"].as_u64()?,
            target: serde_json::from_value::<Target>(h["target"].clone()).ok()?,
            name: h["name"].as_str().unwrap_or_default().to_owned(),
            who: serde_json::from_value(h["holder"].clone()).ok()?,
            note: h["note"].as_str().unwrap_or_default().to_owned(),
            since: h["since"].as_u64()?,
            active: h["until"].as_u64()?,
            idle: 0,
            auto: h["auto"].as_bool().unwrap_or_default(),
            asks: Vec::new(),
            answer: String::new(),
        })
    };
    board["holds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(read)
        .collect()
}

impl TeamLive {
    /// Scène modifiée à plusieurs en ce moment, même pendant une courte coupure.
    #[must_use]
    pub fn scene(&self) -> Option<&str> {
        let w = self.wanted.as_ref()?;
        self.joined.as_ref().map(|_| w.scene.as_str())
    }

    /// La scène ouverte se partage en direct.
    #[must_use]
    pub fn enabled(&self) -> bool {
        !self.off
    }

    /// Le serveur d'équipe répond en ce moment.
    #[must_use]
    pub fn online(&self) -> bool {
        self.link.is_some() && self.tries == 0
    }

    /// La scène affichée correspond (`false`) ou non à son fichier reçu de l'équipe.
    pub(crate) fn set_stale(&mut self, stale: bool) {
        self.stale = stale;
        if stale {
            self.ready = false;
        }
    }

    /// Le serveur garde déjà tout ce qui se fait ici.
    pub(crate) fn safe(&self) -> bool {
        self.flowing
    }

    /// Tout le travail du salon est enregistré dans le projet.
    #[must_use]
    pub fn all_saved(&self) -> bool {
        !self.unsaved
    }

    pub(crate) fn take_orders(&mut self) -> Vec<Order> {
        std::mem::take(&mut self.inbox)
    }

    pub(crate) fn note_refusal(&mut self, why: String) {
        self.refused.push(why);
        if self.refused.len() > 10 {
            self.refused.remove(0);
        }
    }

    /// État pour `team_status` et `team_work`.
    #[must_use]
    pub fn json(&self) -> Value {
        json!({
            "scene": self.scene(), "online": self.online(),
            "saved_for_the_team": !self.unsaved, "this_editor_saves": self.writer,
            "last_refusals": self.refused,
        })
    }

    fn watch(&self, change: impl FnOnce(&mut Watch)) {
        change(&mut self.watch.write().unwrap_or_else(PoisonError::into_inner));
    }

    fn later(&mut self) {
        let wait = RETRY[self.tries.min(RETRY.len() - 1)];
        self.tries += 1;
        self.retry = Some(Instant::now() + Duration::from_secs(wait));
    }

    /// Demande faite au serveur par la personne ; un refus revient dans la console.
    ///
    /// # Errors
    /// Pas connecté en ce moment.
    pub fn post(&self, path: &'static str, body: Value) -> Result<(), String> {
        match &self.link {
            Some((link, _)) => {
                link.post(path, body);
                Ok(())
            }
            None => Err("pas de liaison avec le serveur d'équipe en ce moment".to_owned()),
        }
    }

    /// Ce que l'échange de fichiers doit savoir de la scène en direct.
    pub(crate) fn for_sync(&self) -> Vec<(String, Live)> {
        let mut out = Vec::new();
        if let Some(w) = self.wanted.as_ref().filter(|w| !w.scene.is_empty()) {
            let live = match (&self.joined, self.saving) {
                (Some(_), Some(seq)) => Live::Writer(seq),
                (Some(_), None) => Live::Follow,
                (None, _) => Live::Enter,
            };
            out.push((w.scene.clone(), live));
        }
        if let Some((path, seq)) = &self.closing {
            out.push((path.clone(), Live::Writer(*seq)));
        }
        out
    }
}

impl EditorState {
    /// Projet et scène à partager en ce moment.
    fn live_wanted(&mut self) -> Option<Wanted> {
        let server = self.team.saved()?.address.to_string();
        let dir = self.team_dir().ok()?;
        let link = self
            .team
            .files
            .linked(&dir)
            .filter(|l| l.server == server)?;
        // Une session de collaboration directe, ou une sauvegarde de plantage à reprendre,
        // passe avant.
        let busy = self.collab.as_ref().is_some_and(|c| !c.is_room());
        let path = self
            .scene_path
            .clone()
            .filter(|_| !busy && !self.team.live.off && self.autosave_offer.is_none());
        let known =
            self.team.live.wanted.as_ref().filter(|w| {
                w.dir == dir && path.as_deref().is_some_and(|p| p == dir.join(&w.scene))
            });
        let scene = match (known, path) {
            (Some(w), _) => w.scene.clone(),
            (None, Some(p)) => shared_path(&dir, &p)
                .filter(|p| p.ends_with(".sescene"))
                .unwrap_or_default(),
            (None, None) => String::new(),
        };
        Some(Wanted {
            dir,
            project: link.project,
            server,
            scene,
        })
    }

    /// Partage ou non la scène ouverte en direct, jusqu'à la fermeture de l'éditeur.
    pub fn live_enable(&mut self, on: bool) {
        if !on {
            self.live_leave();
        }
        self.team.live.off = !on;
    }

    /// Lit ce qui arrive du serveur. À appeler avant les commandes de l'image.
    pub(crate) fn live_receive(&mut self) {
        let wanted = self.live_wanted();
        if wanted != self.team.live.wanted {
            // La scène affichée a déjà changé : ne rien enregistrer de l'ancienne.
            self.live_drop();
            self.team.live.wanted = wanted;
            let (dir, scene) = self
                .team
                .live
                .wanted
                .as_ref()
                .map(|w| (w.dir.clone(), w.scene.clone()))
                .unwrap_or_default();
            self.team.live.watch(|w| {
                *w = Watch {
                    dir,
                    scene,
                    me: w.me.take(),
                    ..Watch::default()
                };
            });
            self.team.live.since = Some(Instant::now());
            self.team.files.soon();
        }
        if self.team.live.wanted.is_none() {
            if self.team.live.board.take().is_some() {
                self.history.set_guard(None);
            }
            return;
        }
        self.live_connect();
        while self.team.live.held.is_none() {
            let Some(event) = self.team.live.link.as_mut().and_then(|(l, _)| l.poll()) else {
                break;
            };
            match event {
                LiveEvent::Message(m) => self.live_message(m),
                LiveEvent::Refused(why) => self.say(Severity::Warn, format!("équipe : {why}")),
                LiveEvent::Lost(why) => self.live_lost(&why),
            }
        }
        if !self.snapshot_taken()
            && let Some(m) = self.team.live.held.take()
        {
            self.live_message(m);
        }
    }

    fn live_connect(&mut self) {
        let live = &self.team.live;
        let Some(w) = live.wanted.clone() else { return };
        let scene = if w.scene.is_empty() || live.ready {
            w.scene.as_str()
        } else {
            ""
        };
        let open = live.link.as_ref().map(|(_, s)| s.as_str());
        if open == Some(scene) || live.retry.is_some_and(|t| t > Instant::now()) {
            return;
        }
        // La scène suit d'habitude dans la seconde : une seule connexion suffit.
        let soon = live
            .since
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        if scene != w.scene && soon {
            return;
        }
        let Some(access) = self.team.access(false) else {
            return;
        };
        let live = &mut self.team.live;
        let back = live
            .joined
            .as_ref()
            .filter(|_| !scene.is_empty())
            .map(|j| (j.key.clone(), j.peer, j.seq));
        let place = Place {
            scene: scene.to_owned(),
            back,
        };
        live.selected = None;
        match LiveLink::open(move || access.client(), &w.project, &place) {
            Ok(link) => live.link = Some((link, place.scene)),
            Err(e) => {
                live.later();
                self.say(Severity::Warn, format!("équipe : {e}"));
            }
        }
        let watch = Arc::clone(&self.team.live.watch);
        self.history
            .set_guard(Some(Guard::new(move |world, source, command| {
                watch
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .check(world, source, command)
            })));
    }

    fn live_lost(&mut self, why: &str) {
        let live = &mut self.team.live;
        let first = live.tries == 0;
        live.link = None;
        live.flowing = false;
        live.writer = false;
        live.held = None;
        live.later();
        if live.joined.is_none() {
            // Pas encore entré : la scène a pu changer entre-temps.
            live.ready = false;
            self.team.files.soon();
        } else if first {
            self.say(
                Severity::Info,
                format!(
                    "liaison coupée avec l'équipe ({why}) : tu continues, tout partira à son retour"
                ),
            );
        }
        self.team.lost_connection();
    }

    /// Quitte le salon sans rien enregistrer.
    fn live_drop(&mut self) {
        let live = &mut self.team.live;
        let joined = live.joined.take().is_some();
        (live.link, live.held, live.save, live.saving) = (None, None, None, None);
        (live.ready, live.reload, live.writer) = (false, false, false);
        live.flowing = false;
        (live.unsaved, live.base, live.asked) = (false, false, false);
        (live.tries, live.retry) = (0, None);
        live.inbox.clear();
        if joined {
            if self.collab.take().is_some_and(|c| !c.settled()) {
                self.mark_unsaved();
            }
            self.history.set_record_applied(false);
        }
    }

    /// Sort du salon avant que la scène affichée soit remplacée. Ce qui a été fait est déjà chez
    /// les autres ; le dernier sorti l'enregistre.
    pub(crate) fn live_leave(&mut self) {
        if self.team.live.joined.is_none() {
            return;
        }
        self.collab_frame();
        self.live_send();
        let peers = self.collab.as_ref().map_or(0, |c| c.peers().len());
        let live = &self.team.live;
        let sent = live.flowing && self.collab.as_ref().is_some_and(CollabSession::settled);
        let last = live.writer && peers <= 1 && live.unsaved;
        if sent && live.unsaved && self.live_write() && last {
            let live = &mut self.team.live;
            if let (Some(w), Some(j)) = (&live.wanted, &live.joined) {
                live.closing = Some((w.scene.clone(), j.seq));
            }
        }
        self.live_drop();
        self.team.live.wanted = None;
        self.team.files.soon();
    }

    /// Écrit la scène partagée dans son fichier. `false` si c'est impossible (message affiché).
    fn live_write(&mut self) -> bool {
        let Some(w) = self.team.live.wanted.clone() else {
            return false;
        };
        let sent =
            self.team.live.flowing && self.collab.as_ref().is_some_and(CollabSession::settled);
        let path = w.dir.join(&w.scene);
        let written = self
            .with_shared_world(se_core::scene_to_string)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                se_core::write_atomic(&path, &text).map_err(|e| e.to_string())?;
                if sent {
                    let hash = se_team::sha256_hex(text.as_bytes());
                    note_live_copy(&w.dir, &w.scene, &hash).map_err(|e| e.to_string())?;
                }
                Ok(())
            });
        match written {
            Ok(()) => true,
            Err(e) => {
                self.say(
                    Severity::Error,
                    format!("scène partagée non enregistrée : {e}"),
                );
                false
            }
        }
    }

    /// Ctrl+S ou `save_scene` : la scène vient d'être écrite ici ; le rédacteur l'enregistre pour
    /// l'équipe.
    pub(crate) fn live_ask_save(&mut self) {
        let settled = self.collab.as_ref().is_some_and(CollabSession::settled);
        let live = &mut self.team.live;
        let (Some(w), Some(_), Some((link, _))) = (&live.wanted, &live.joined, &live.link) else {
            return;
        };
        if settled && let Ok(bytes) = std::fs::read(w.dir.join(&w.scene)) {
            // Sans cette note, une version plus récente ferait croire à un conflit.
            let _ = note_live_copy(&w.dir, &w.scene, &se_team::sha256_hex(&bytes));
        }
        if live.unsaved || !settled {
            live.asked = true;
            link.save();
        }
    }

    #[allow(clippy::too_many_lines)]
    fn live_message(&mut self, m: Value) {
        let kind = m["t"].as_str().unwrap_or_default().to_owned();
        let (seq, peer) = (
            m["seq"].as_u64().unwrap_or_default(),
            m["peer"]
                .as_u64()
                .and_then(|p| u32::try_from(p).ok())
                .unwrap_or_default(),
        );
        let unsaved = m["unsaved"].as_bool().unwrap_or_default();
        match kind.as_str() {
            "hello" => {
                self.team.live.tries = 0;
                self.team.live.retry = None;
                let me = serde_json::from_value(m["me"].clone()).ok();
                self.team.live.watch(|w| w.me = me);
            }
            "empty" | "scene" if self.snapshot_taken() => self.team.live.held = Some(m),
            "empty" if self.team.live.joined.is_some() => {
                // Le salon a fermé pendant la coupure : revenir par le fichier.
                self.live_drop();
                self.team.files.soon();
            }
            "empty" => self.live_give_scene(&m, peer),
            "scene" => self.live_take_scene(m, peer, seq, unsaved),
            "resume" => {
                if let Some(session) = &mut self.collab {
                    session.resumed(m["taken"].as_u64().unwrap_or_default());
                }
                self.team.live.unsaved = unsaved;
                self.team.live.flowing = true;
                self.say(Severity::Info, "liaison retrouvée avec l'équipe");
            }
            "do" => {
                let live = &mut self.team.live;
                let Some(joined) = &mut live.joined else {
                    return;
                };
                joined.seq = seq;
                live.unsaved = true;
                if joined.peer != peer {
                    self.live_note_change(peer, &m["command"]);
                }
                match serde_json::from_value(m["command"].clone()) {
                    Ok(c) => self.team.live.inbox.push(Order::Do(peer, c)),
                    Err(e) => {
                        // Une autre version du moteur : continuer donnerait une autre scène.
                        self.say(
                            Severity::Error,
                            format!("changement d'un collègue incompris : {e}"),
                        );
                    }
                }
            }
            "no" => {
                let why = m["why"].as_str().unwrap_or("refusé").to_owned();
                if let Some(j) = &mut self.team.live.joined {
                    j.seq = seq;
                }
                self.team.live.inbox.push(Order::No(why));
            }
            "peers" => {
                if let Some(session) = &mut self.collab
                    && let Ok(peers) = serde_json::from_value::<Vec<PeerInfo>>(m["peers"].clone())
                {
                    session.room_peers(peers);
                }
            }
            "board" => self.live_board(&m["board"]),
            "version" => {
                let have = self.team.files.last.as_ref().map_or(0, |o| o.version);
                if m["n"].as_u64().is_some_and(|n| n > have) {
                    self.team.files.soon();
                }
            }
            "writer" => {
                self.team.live.writer = m["you"].as_bool().unwrap_or_default();
                if !self.team.live.writer {
                    self.team.live.save = None;
                }
            }
            "save" => self.team.live.save = Some(None),
            "base" => self.team.live.base = true,
            "saved" => {
                let live = &mut self.team.live;
                live.unsaved = unsaved;
                live.save = None;
                if !unsaved && std::mem::take(&mut live.asked) {
                    self.say(Severity::Info, "scène enregistrée pour toute l'équipe");
                }
                let settled = self.collab.as_ref().is_some_and(CollabSession::settled);
                if !unsaved && settled && self.team.live.inbox.is_empty() {
                    self.mark_file_current();
                }
            }
            "reset" => {
                self.say(
                    Severity::Warn,
                    "l'équipe est revenue à une ancienne version de cette scène : elle est \
                     rechargée",
                );
                self.live_drop();
                self.mark_file_current();
                self.team.live.reload = true;
                self.team.files.soon();
            }
            _ => {}
        }
    }

    /// Premier dans cette scène : la sienne devient celle du salon.
    fn live_give_scene(&mut self, m: &Value, peer: u32) {
        let Some(w) = self.team.live.wanted.clone() else {
            return;
        };
        let session = match CollabSession::room(peer, None) {
            Ok(s) => s,
            Err(e) => return self.say(Severity::Error, format!("équipe : {e}")),
        };
        let file = std::fs::read(w.dir.join(&w.scene))
            .map(|b| se_team::sha256_hex(&b))
            .unwrap_or_default();
        let unsaved = self.has_unsaved_changes();
        se_ecs::assign_ids(&mut self.engine.world, &self.engine.registry);
        let scene = room_scene(&mut self.engine.world, &self.engine.registry);
        let entities = serde_json::to_value(scene).unwrap_or_default();
        self.live_join(session, m, peer, 1, unsaved);
        if let Some((link, _)) = &self.team.live.link {
            link.scene(0, unsaved, &file, entities);
        }
    }

    /// D'autres y sont déjà : leur scène remplace celle d'ici.
    fn live_take_scene(&mut self, mut m: Value, peer: u32, seq: u64, unsaved: bool) {
        let entities = serde_json::from_value::<Vec<RoomEntity>>(m["entities"].take());
        let session = entities
            .map_err(|e| e.to_string())
            .and_then(|e| CollabSession::room(peer, Some(e)).map_err(|e| e.to_string()));
        let session = match session {
            Ok(s) => s,
            Err(e) => return self.say(Severity::Error, format!("scène de l'équipe : {e}")),
        };
        let lost = match self.collab.as_ref().filter(|c| c.is_room()) {
            Some(before) => !before.settled(),
            None => self.has_unsaved_changes(),
        };
        if lost && let Some(w) = self.team.live.wanted.clone() {
            let me = self.team.saved().map(|s| s.name.clone());
            let text = se_core::scene_to_string(&mut self.engine.world, &self.engine.registry);
            let kept = text.map_err(|e| e.to_string()).and_then(|t| {
                keep_aside(&w.dir, &me.unwrap_or_default(), &w.scene, t.as_bytes())
                    .map_err(|e| e.to_string())
            });
            match kept {
                Ok(copy) => self.say(
                    Severity::Warn,
                    format!(
                        "l'équipe travaille déjà dans cette scène : la sienne est à l'écran, la \
                         tienne est gardée dans « {copy} »"
                    ),
                ),
                Err(e) => {
                    // Rien n'est remplacé tant que la version d'ici n'est pas à l'abri.
                    self.say(Severity::Error, format!("ta version de la scène : {e}"));
                    return self.live_lost("version d'ici non gardée");
                }
            }
        }
        self.live_join(session, &m, peer, seq, unsaved);
    }

    fn live_join(&mut self, session: CollabSession, m: &Value, peer: u32, seq: u64, unsaved: bool) {
        self.history.set_record_applied(true);
        self.history.take_applied();
        self.collab = Some(session);
        let live = &mut self.team.live;
        live.joined = Some(Joined {
            key: m["room"].as_str().unwrap_or_default().to_owned(),
            peer,
            seq,
        });
        live.unsaved = unsaved;
        live.flowing = true;
        live.inbox.clear();
    }

    /// Retient quels objets un autre vient de changer.
    fn live_note_change(&mut self, peer: u32, command: &Value) {
        let name = self
            .collab
            .as_ref()
            .and_then(|c| c.peers().iter().find(|p| p.id == peer))
            .map_or_else(|| "quelqu'un d'autre".to_owned(), |p| p.name.clone());
        let own = touch(&WorldView(RefCell::new(&mut self.engine.world)), command).own;
        self.team.live.watch(|w| {
            if w.me.as_ref().is_some_and(|me| me.name == name) {
                return;
            }
            w.recent.retain(|_, (_, t)| t.elapsed() < FRESH);
            w.recent.extend(
                own.into_iter()
                    .map(|id| (id, (name.clone(), Instant::now()))),
            );
        });
    }

    fn live_board(&mut self, board: &Value) {
        let holds = holds_of(board);
        let now = board["now"].as_u64().unwrap_or_default();
        self.team.live.watch(|w| {
            w.holds = holds;
            w.now = (now, Some(Instant::now()));
        });
        let mut news = Vec::new();
        let mine = |h: &&Value| h["mine"] == true;
        for h in board["holds"].as_array().into_iter().flatten().filter(mine) {
            for a in h["asks"].as_array().into_iter().flatten() {
                let who = a["who"].as_str().unwrap_or_default().to_owned();
                let key = (
                    h["id"].as_u64().unwrap_or_default(),
                    who.clone(),
                    a["at"].as_u64().unwrap_or_default(),
                );
                if self.team.live.asks_told.insert(key) {
                    let ai = if a["ai"] == true { "l'IA de " } else { "" };
                    news.push(format!(
                        "{ai}{who} demande la place : {}. {}",
                        h["what"].as_str().unwrap_or_default(),
                        a["text"].as_str().unwrap_or_default()
                    ));
                }
            }
        }
        for text in news {
            self.say(Severity::Warn, text);
        }
        self.team.live.board = Some(board.clone());
    }

    /// Envoie ce qui a été fait ici, et enregistre quand c'est à cet éditeur de le faire. À
    /// appeler après [`Self::collab_frame`].
    pub(crate) fn live_send(&mut self) {
        let writing = self
            .team
            .files
            .editing
            .clone()
            .and_then(|p| shared_path(&self.team.live.wanted.as_ref()?.dir, &p));
        let selected = self.selected;
        let live = &mut self.team.live;
        let Some((link, _)) = &live.link else { return };
        match writing {
            Some(path) => {
                let told = live
                    .writing
                    .as_ref()
                    .is_some_and(|(p, t)| *p == path && t.elapsed() < HOLD_AGAIN);
                if !told {
                    link.post(
                        "work/hold",
                        json!({ "target": { "path": path }, "auto": true }),
                    );
                    live.writing = Some((path, Instant::now()));
                }
            }
            None => live.writing = None,
        }
        if !live.flowing {
            return;
        }
        let Some(session) = self.collab.as_mut().filter(|c| c.is_room()) else {
            return;
        };
        if let Some(unsent) = session.take_unsent() {
            let items = unsent
                .items
                .iter()
                .map(|(ai, c)| json!({ "ai": ai, "command": c }))
                .collect();
            link.edit(unsent.first, items);
        }
        if live.selected != selected {
            live.selected = selected;
            link.select(selected.map(|id| id.0));
        }
        if session.settled() {
            self.live_keep();
        }
    }

    /// Tout est dans l'ordre du serveur : l'instant de donner ou d'enregistrer la scène.
    fn live_keep(&mut self) {
        let Some(seq) = self.team.live.joined.as_ref().map(|j| j.seq) else {
            return;
        };
        if std::mem::take(&mut self.team.live.base) {
            let scene = self.with_shared_world(room_scene);
            if let Some((link, _)) = &self.team.live.link {
                link.scene(
                    seq,
                    false,
                    "",
                    serde_json::to_value(scene).unwrap_or_default(),
                );
            }
        }
        let live = &self.team.live;
        let due = live
            .save
            .is_some_and(|tried| tried.is_none_or(|t| t.elapsed() > SAVE_AGAIN));
        // Un échange en cours pourrait lire le fichier avant, et le dire à jour après.
        if !due || live.saving.is_some() || self.team.files.progress().is_some() {
            return;
        }
        self.team.live.save = Some(Some(Instant::now()));
        if !self.live_write() {
            return;
        }
        self.mark_file_current();
        self.team.live.saving = Some(seq);
        if let Err(e) = self.team_sync("", false, false, None) {
            self.team.live.saving = None;
            self.say(Severity::Warn, format!("équipe : {e}"));
        }
    }

    /// Un échange de fichiers est fini. `entered` : scène dans laquelle on veut entrer, si elle
    /// est à jour ici.
    /// `again` : le réseau a manqué, tout est à refaire.
    pub(crate) fn live_synced(&mut self, again: bool, entered: Option<&str>) {
        let live = &mut self.team.live;
        live.saving = None;
        if !again {
            live.closing = None;
        }
        let here = live.wanted.as_ref().map(|w| w.scene.as_str());
        if live.joined.is_some() || live.stale || entered.is_none() || entered != here {
            return;
        }
        live.ready = true;
        if std::mem::take(&mut live.reload)
            && let Some(path) = self.scene_path.clone()
        {
            self.open_scene(&path);
        }
    }
}
