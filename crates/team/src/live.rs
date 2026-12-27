//! Scènes modifiées à plusieurs et « Qui fait quoi », côté serveur.
//!
//! Le serveur met les commandes de chacun dans **un seul ordre**, vérifie les droits et les
//! réservations, puis les renvoie à tous. Il ne les exécute pas : une même suite de commandes
//! donne la même scène chez tout le monde. Il garde la scène de départ et la suite dans
//! `projets/<id>/direct/` ; une coupure, chez lui ou chez quelqu'un, ne perd donc rien.
//!
//! Un seul éditeur, le **rédacteur**, enregistre la scène dans l'historique du projet pour tous
//! les autres : deux enregistrements ne se croisent jamais.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::mpsc::{Receiver, Sender, channel};

use crate::roles::Permission;
use crate::store::project_dir;
use crate::team::{Caller, Team};
use crate::work::{
    ASKED_SECONDS, AUTO_SECONDS, Ask, HOLD_MINUTES, Hold, MAX_TEXT, Mirror, Target, Who, overlap,
    touch,
};
use crate::{TeamError, sha256_hex};

type Res<T> = Result<T, TeamError>;

/// Messages en attente pour un éditeur lent ; au-delà il est déconnecté, puis revient.
const QUEUE: usize = 4096;
/// Changements gardés au-delà de la scène de départ : quelqu'un qui revient après une coupure
/// reçoit seulement la suite.
const KEEP: usize = 2000;
/// Au-delà, on demande au rédacteur une scène de départ plus récente.
const LONG: usize = 4000;
const LONG_BYTES: usize = 16 << 20;
/// Le rédacteur enregistre au plus tard après ce temps.
const SAVE_EVERY: u64 = 120;
/// Sans réponse du rédacteur, un autre prend sa place.
const PATIENCE: u64 = 30;
/// Un objet qui vient d'être changé reste un instant à son auteur.
const FRESH: u64 = 5;
const MAX_HOLDS: usize = 200;
const MAX_ROOMS: usize = 64;
/// Une note sans son auteur s'efface après un jour.
const NOTE_SECONDS: u64 = 86_400;
/// Un salon vide et enregistré attend ce temps ceux qu'une coupure a fait sortir.
const LINGER: u64 = 60;
/// Une IA reste affichée après sa dernière action.
const AI_SECONDS: u64 = 600;
const WORK_FILE: &str = "travail.json";
const LIVE_DIR: &str = "direct";

fn invalid<T>(m: impl Into<String>) -> Res<T> {
    Err(TeamError::Invalid(m.into()))
}

fn text(what: &str, given: &str) -> Res<String> {
    let given = given.trim();
    if given.chars().count() > MAX_TEXT || given.chars().any(char::is_control) {
        return invalid(format!(
            "{what} : {MAX_TEXT} caractères au plus, sur une seule ligne"
        ));
    }
    Ok(given.to_owned())
}

/// Demande d'entrée d'un éditeur.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Enter {
    /// Scène ouverte ; vide : seulement « Qui fait quoi ».
    pub scene: String,
    /// Salon quitté par une coupure, pour reprendre.
    pub room: String,
    /// Numéro qu'on y avait.
    pub peer: u32,
    /// Dernier changement reçu.
    pub seq: u64,
}

type Line = Arc<str>;

struct Person {
    caller: Caller,
    who: Who,
    out: Sender<Line>,
    scene: String,
    /// 0 : attend encore la scène.
    peer: u32,
    selected: Option<u64>,
    edits: u64,
    since: u64,
}

impl Person {
    /// `false` : déconnecté, ou trop en retard pour suivre.
    fn send(&self, line: &Line) -> bool {
        self.out.try_send(line.clone()).is_ok()
    }
}

/// Changement accepté, ou refusé (`why`), à sa place dans l'ordre.
struct Entry {
    seq: u64,
    peer: u32,
    command: Line,
    why: Option<String>,
}

impl Entry {
    fn line(&self) -> Line {
        match &self.why {
            None => format!(
                r#"{{"t":"do","seq":{},"peer":{},"command":{}}}"#,
                self.seq, self.peer, self.command
            ),
            Some(why) => json!({ "t": "no", "seq": self.seq, "why": why }).to_string(),
        }
        .into()
    }
}

#[derive(Clone, Serialize, Deserialize)]
struct Member {
    account: String,
    session: String,
    /// Commandes déjà prises en compte : un envoi refait après une coupure ne compte pas double.
    taken: u64,
}

/// Une ligne du fichier d'un salon.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Saved {
    Start {
        room: String,
        path: String,
        seq: u64,
        saved: u64,
        last: u64,
        next_peer: u32,
        peers: BTreeMap<u32, Member>,
        authors: BTreeSet<String>,
        entities: Value,
    },
    Peer {
        n: u32,
        #[serde(flatten)]
        member: Member,
    },
    Do {
        seq: u64,
        peer: u32,
        who: String,
        command: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
    },
    Kept {
        seq: u64,
    },
}

/// Scène ouverte par une ou plusieurs personnes.
#[derive(Default)]
struct Room {
    key: String,
    /// Scène de départ (`[[id, composants], …]`), à la place `base` de l'ordre.
    entities: Option<Line>,
    base: u64,
    seq: u64,
    /// Dernier changement accepté.
    last: u64,
    /// Changement jusqu'où la scène est enregistrée dans le projet.
    saved: u64,
    log: VecDeque<Entry>,
    bytes: usize,
    mirror: Mirror,
    next_peer: u32,
    peers: BTreeMap<u32, Member>,
    /// Auteurs depuis le dernier enregistrement.
    authors: BTreeSet<String>,
    writer: Option<String>,
    /// Premier changement pas encore enregistré.
    since: Option<u64>,
    asked: Option<u64>,
    wants_base: Option<u64>,
    /// À qui on a demandé la scène de départ, et son numéro.
    first: Option<(String, u32)>,
    fresh: HashMap<u64, (Who, u64)>,
    /// Vide depuis cette heure.
    empty: Option<u64>,
    file: Option<std::fs::File>,
}

impl Room {
    fn dirty(&self) -> bool {
        self.last > self.saved
    }

    fn write(&mut self, line: &Saved) {
        // Un disque plein n'arrête pas le travail en cours : il reste chez chacun.
        if let Some(f) = &mut self.file
            && let Ok(mut bytes) = serde_json::to_vec(line)
        {
            bytes.push(b'\n');
            let _ = f.write_all(&bytes);
        }
    }

    /// Récrit le fichier du salon à partir de la scène de départ.
    fn rewrite(&mut self, root: &Path, path: &str) -> Res<()> {
        let Some(entities) = &self.entities else {
            return Ok(());
        };
        let file = room_file(root, path);
        let err = |e: std::io::Error| TeamError::file(&file, e);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(err)?;
        }
        let start = Saved::Start {
            room: self.key.clone(),
            path: path.to_owned(),
            seq: self.base,
            saved: self.saved,
            last: self.last,
            next_peer: self.next_peer,
            peers: self.peers.clone(),
            authors: self.authors.clone(),
            entities: Value::Null,
        };
        // Le contenu est déjà du JSON : inutile de le relire pour l'écrire.
        let start = serde_json::to_string(&start).map_err(|e| TeamError::file(&file, e))?;
        let mut whole = start.replacen(
            r#""entities":null"#,
            &format!(r#""entities":{entities}"#),
            1,
        );
        whole.push('\n');
        for e in self.log.iter().filter(|e| e.seq > self.base) {
            let line = Saved::Do {
                seq: e.seq,
                peer: e.peer,
                who: String::new(),
                command: Value::Null,
                why: e.why.clone(),
            };
            let line = serde_json::to_string(&line).map_err(|e| TeamError::file(&file, e))?;
            whole += &line.replacen(
                r#""command":null"#,
                &format!(r#""command":{}"#, e.command),
                1,
            );
            whole.push('\n');
        }
        se_core::write_atomic(&file, whole.as_bytes()).map_err(|e| TeamError::file(&file, e))?;
        self.file = Some(
            std::fs::OpenOptions::new()
                .append(true)
                .open(&file)
                .map_err(err)?,
        );
        Ok(())
    }

    /// Relit un salon laissé par un arrêt du serveur. Une dernière ligne coupée est ignorée.
    fn read(file: &Path) -> Option<(String, Self)> {
        let whole = std::fs::read(file).ok()?;
        let mut lines = whole.split(|b| *b == b'\n');
        let Ok(Saved::Start {
            room: key,
            path,
            seq,
            saved,
            last,
            next_peer,
            peers,
            authors,
            entities,
        }) = serde_json::from_slice(lines.next()?)
        else {
            return None;
        };
        let mut room = Self {
            key,
            base: seq,
            seq,
            last,
            saved,
            next_peer,
            peers,
            authors,
            mirror: mirror(&entities).ok()?,
            entities: Some(entities.to_string().into()),
            ..Self::default()
        };
        for line in lines.filter(|l| !l.is_empty()) {
            match serde_json::from_slice(line) {
                Ok(Saved::Peer { n, member }) => {
                    room.next_peer = room.next_peer.max(n + 1);
                    room.peers.insert(n, member);
                }
                Ok(Saved::Do {
                    seq,
                    peer,
                    who,
                    command,
                    why,
                }) => {
                    // Déjà compté dans la première ligne quand le fichier a été récrit.
                    if !who.is_empty()
                        && let Some(m) = room.peers.get_mut(&peer)
                    {
                        m.taken += 1;
                    }
                    room.push(seq, peer, &command, why, &who);
                }
                Ok(Saved::Kept { seq }) => room.kept(seq),
                Ok(Saved::Start { .. }) | Err(_) => break,
            }
        }
        room.since = room.dirty().then_some(0);
        Some((path, room))
    }

    fn push(&mut self, seq: u64, peer: u32, command: &Value, why: Option<String>, who: &str) {
        self.seq = seq;
        if why.is_none() {
            self.last = seq;
            self.mirror.apply(command);
            if !who.is_empty() {
                self.authors.insert(who.to_owned());
            }
        }
        let command: Line = command.to_string().into();
        self.bytes += command.len();
        self.log.push_back(Entry {
            seq,
            peer,
            command,
            why,
        });
    }

    fn kept(&mut self, seq: u64) {
        self.saved = self.saved.max(seq.min(self.seq));
        self.asked = None;
        if !self.dirty() {
            self.authors.clear();
        }
    }

    /// Oublie ce que la scène de départ contient déjà, sauf la fin.
    fn trim(&mut self) {
        while self.log.len() > KEEP && self.log.front().is_some_and(|e| e.seq <= self.base) {
            if let Some(e) = self.log.pop_front() {
                self.bytes -= e.command.len();
            }
        }
    }
}

fn mirror(entities: &Value) -> Result<Mirror, String> {
    let list = entities.as_array().ok_or("la scène doit être une liste")?;
    let mut m = Mirror::default();
    for e in list {
        let (Some(id), Some(components)) = (e[0].as_u64(), e[1].as_object()) else {
            return Err("chaque objet s'écrit [numéro, composants]".to_owned());
        };
        if m.contains(id) {
            return Err(format!("deux objets portent le numéro {id}"));
        }
        m.insert(id, components);
    }
    Ok(m)
}

fn room_file(root: &Path, path: &str) -> PathBuf {
    let name = sha256_hex(path.as_bytes());
    root.join(LIVE_DIR).join(format!("{}.jsonl", &name[..32]))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Note {
    who: Who,
    text: String,
    at: u64,
}

/// Contenu de `travail.json`.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Board {
    next: u64,
    holds: Vec<Hold>,
    notes: Vec<Note>,
}

/// Ce qui se passe en ce moment dans un projet.
#[derive(Default)]
pub(crate) struct Hall {
    people: BTreeMap<String, Person>,
    rooms: BTreeMap<String, Room>,
    board: Board,
    /// Dernière action de chaque IA.
    acting: BTreeMap<String, (Who, u64)>,
    /// `travail.json` est à récrire.
    changed: bool,
    checked: u64,
}

impl Hall {
    fn load(dir: &Path, now: u64) -> Self {
        let mut hall = Self::default();
        if let Ok(bytes) = std::fs::read(dir.join(WORK_FILE)) {
            // Un fichier abîmé fait perdre des réservations, pas de travail.
            hall.board = serde_json::from_slice(&bytes).unwrap_or_default();
        }
        for entry in std::fs::read_dir(dir.join(LIVE_DIR))
            .into_iter()
            .flatten()
            .flatten()
        {
            if let Some((path, mut room)) = Room::read(&entry.path()) {
                if room_file(dir, &path) != entry.path() {
                    let _ = std::fs::remove_file(entry.path());
                    continue;
                }
                // Ceux qui étaient là vont revenir ; sinon la première seconde le ferme.
                room.empty = Some(now);
                let _ = room.rewrite(dir, &path);
                hall.rooms.insert(path, room);
            } else if entry.path().extension().is_some_and(|e| e == "jsonl") {
                // Illisible : mis de côté au lieu d'être remplacé par le prochain salon.
                let _ = std::fs::rename(entry.path(), entry.path().with_extension("illisible"));
            }
        }
        let rooms = &hall.rooms;
        hall.board
            .holds
            .retain(|h| h.target.objects.is_empty() || rooms.contains_key(&h.target.path));
        hall
    }

    /// Ferme un salon. Les numéros d'objets changent à la prochaine ouverture de la scène : ce
    /// qui était réservé par numéro n'a plus de sens.
    fn close_room(&mut self, dir: &Path, scene: &str) {
        if self.rooms.remove(scene).is_some() {
            let _ = std::fs::remove_file(room_file(dir, scene));
            let before = self.board.holds.len();
            self.board
                .holds
                .retain(|h| h.target.path != scene || h.target.objects.is_empty());
            self.changed |= self.board.holds.len() != before;
        }
    }

    /// `true` si une scène est partagée en ce moment : des gens dedans, ou du travail pas encore
    /// enregistré.
    fn in_use(&self, scene: &str) -> bool {
        self.rooms.get(scene).is_some_and(|r| {
            r.entities.is_some() && (r.dirty() || self.in_room(scene).next().is_some())
        })
    }

    fn store(&mut self, dir: &Path) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.board) {
            let _ = se_core::write_atomic(dir.join(WORK_FILE), &bytes);
        }
    }

    /// Réservation d'un autre qui empêche `who` de toucher à ce que `hit` reconnaît.
    fn blocking(&self, who: &Who, hit: impl Fn(&Hold) -> bool) -> Option<&Hold> {
        self.board
            .holds
            .iter()
            .find(|h| !who.may_touch(&h.who) && hit(h))
    }

    fn in_room<'a>(&'a self, scene: &'a str) -> impl Iterator<Item = (&'a String, &'a Person)> {
        self.people
            .iter()
            .filter(move |(_, p)| p.scene == scene && p.peer != 0)
    }

    /// Envoie à chaque personne d'un salon ce que `line` prépare ; ceux qui ne suivent plus
    /// sont déconnectés.
    fn tell(&mut self, scene: &str, line: impl Fn(&str, &Person) -> Option<Line>) {
        self.people.retain(|link, p| {
            p.scene != scene || p.peer == 0 || line(link, p).is_none_or(|l| p.send(&l))
        });
    }

    fn roster(&mut self, scene: &str) {
        let peers: Vec<Value> = self
            .in_room(scene)
            .map(|(_, p)| {
                json!({ "id": p.peer, "name": p.who.name, "kind": "human",
                        "selected": p.selected, "edits": p.edits })
            })
            .collect();
        let line: Line = json!({ "t": "peers", "peers": peers }).to_string().into();
        self.tell(scene, |_, _| Some(line.clone()));
    }

    fn board_json(&self, viewer: &Who, minutes: u64, now: u64) -> Value {
        let mut people: BTreeMap<(String, bool), Value> = BTreeMap::new();
        let mut add = |who: &Who, key: &str, value: Value| {
            let p = people
                .entry((who.session.clone(), who.ai))
                .or_insert_with(|| {
                    json!({ "who": who.name, "ai": who.ai, "online": false, "note": "",
                            "mine": who.session == viewer.session })
                });
            p[key] = value;
        };
        for p in self.people.values() {
            add(&p.who, "online", json!(true));
            if !p.scene.is_empty() {
                add(&p.who, "scene", json!(p.scene));
            }
        }
        for (who, seen) in self.acting.values() {
            add(who, "seen", json!(seen));
            if let Some(p) = self.people.values().find(|p| p.who.session == who.session) {
                add(who, "online", json!(true));
                if !p.scene.is_empty() {
                    add(who, "scene", json!(p.scene));
                }
            }
        }
        for n in &self.board.notes {
            add(&n.who, "note", json!(n.text));
            add(&n.who, "note_at", json!(n.at));
        }
        let holds: Vec<Value> = self
            .board
            .holds
            .iter()
            .map(|h| {
                json!({
                    "id": h.id, "what": h.label(), "name": h.name, "target": h.target,
                    "who": h.who.name, "ai": h.who.ai, "note": h.note, "since": h.since,
                    "until": h.until(), "auto": h.auto, "answer": h.answer,
                    "mine": h.who.account == viewer.account && h.who.session == viewer.session,
                    "open_to_me": viewer.may_touch(&h.who), "holder": h.who,
                    "asks": h.asks.iter().map(|a| json!({
                        "who": a.who.name, "ai": a.who.ai, "text": a.text, "at": a.at,
                        "mine": a.who.session == viewer.session,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        let rooms: Vec<Value> = self
            .rooms
            .iter()
            .filter(|(path, _)| self.in_use(path))
            .map(|(path, r)| {
                json!({ "path": path, "unsaved": r.dirty(),
                        "people": self.in_room(path).map(|(_, p)| &p.who.name).collect::<Vec<_>>() })
            })
            .collect();
        json!({
            "people": people.into_values().collect::<Vec<_>>(),
            "holds": holds, "scenes": rooms, "hold_minutes": minutes, "now": now,
        })
    }

    fn tell_board(&mut self, minutes: u64, now: u64) {
        let lines: BTreeMap<String, Line> = self
            .people
            .iter()
            .map(|(link, p)| {
                let line = json!({ "t": "board", "board": self.board_json(&p.who, minutes, now) });
                (link.clone(), line.to_string().into())
            })
            .collect();
        self.people
            .retain(|link, p| lines.get(link).is_none_or(|l| p.send(l)));
    }

    fn release_old(&mut self, now: u64) -> bool {
        let before = self.board.holds.len();
        self.board.holds.retain(|h| h.until() > now);
        let mut any = self.board.holds.len() != before;
        let online: BTreeSet<&str> = self
            .people
            .values()
            .map(|p| p.who.session.as_str())
            .collect();
        let notes = self.board.notes.len();
        self.board
            .notes
            .retain(|n| online.contains(n.who.session.as_str()) || n.at + NOTE_SECONDS > now);
        any |= self.board.notes.len() != notes;
        self.changed |= any;
        let acting = self.acting.len();
        self.acting.retain(|_, (_, seen)| *seen + AI_SECONDS > now);
        any || self.acting.len() != acting
    }

    /// Activité de `who` dans ce que `hit` reconnaît : ses réservations y durent.
    fn active(&mut self, who: &Who, now: u64, hit: impl Fn(&Target) -> bool) {
        for h in &mut self.board.holds {
            if h.active != now && who.may_touch(&h.who) && hit(&h.target) {
                h.active = now;
            }
        }
    }

    fn acted(&mut self, who: &Who, now: u64) {
        if who.ai {
            self.acting.insert(who.session.clone(), (who.clone(), now));
        }
    }
}

impl Team {
    fn halls(&self) -> MutexGuard<'_, BTreeMap<String, Hall>> {
        self.halls.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn hall<'a>(&self, halls: &'a mut BTreeMap<String, Hall>, id: &str) -> &'a mut Hall {
        halls
            .entry(id.to_owned())
            .or_insert_with(|| Hall::load(&project_dir(&self.root, id), self.now()))
    }

    pub(crate) fn close_hall(&self, id: &str) {
        self.halls().remove(id);
    }

    /// Oublie tout ce qui est en cours, après la restauration d'une sauvegarde.
    pub(crate) fn close_halls(&self) {
        self.halls().clear();
    }

    fn who(&self, caller: &Caller) -> Who {
        let inner = self.lock();
        Who {
            account: caller.account.clone(),
            name: inner
                .data
                .accounts
                .get(&caller.account)
                .map_or_else(|| caller.account.clone(), |a| a.name.clone()),
            ai: caller.ai,
            session: caller.session.clone(),
        }
    }

    fn hold_minutes(&self, id: &str) -> u64 {
        self.lock()
            .data
            .projects
            .get(id)
            .map_or(HOLD_MINUTES, |p| p.hold_minutes)
    }

    // ----- Entrer, sortir --------------------------------------------------------------

    /// Fait entrer un éditeur. Renvoie sa clé et ce que le serveur lui dira, ligne par ligne.
    ///
    /// # Errors
    /// Projet non partagé avec ce compte, scène mal nommée, trop de scènes ouvertes.
    pub fn enter(&self, caller: &Caller, id: &str, ask: &Enter) -> Res<(String, Receiver<Line>)> {
        self.require(caller, id, Permission::View)?;
        let scene = ask.scene.as_str();
        if !scene.is_empty() {
            Target::file(scene).check().map_err(TeamError::Invalid)?;
            if !scene.ends_with(".sescene") {
                return invalid(format!("« {scene} » n'est pas une scène (.sescene)"));
            }
        }
        let can_edit = !scene.is_empty() && self.require_edit(caller, id, scene).is_ok();
        let who = self.who(&Caller {
            ai: false,
            ..caller.clone()
        });
        let (minutes, now) = (self.hold_minutes(id), self.now());
        let link = crate::secret::random_token()?;
        let (out, lines) = channel(QUEUE);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        let person = Person {
            caller: caller.clone(),
            who: who.clone(),
            out,
            scene: scene.to_owned(),
            peer: 0,
            selected: None,
            edits: 0,
            since: now,
        };
        person.send(
            &json!({ "t": "hello", "link": link, "me": who })
                .to_string()
                .into(),
        );
        hall.people.insert(link.clone(), person);
        if !scene.is_empty() {
            if !hall.rooms.contains_key(scene) {
                if hall.rooms.len() >= MAX_ROOMS {
                    hall.people.remove(&link);
                    return invalid(format!("{MAX_ROOMS} scènes ouvertes en direct au plus"));
                }
                if !can_edit {
                    // Un lecteur seul regarde le fichier : rien à partager en direct.
                    hall.people.entry(link.clone()).and_modify(|p| {
                        p.send(&json!({ "t": "alone" }).to_string().into());
                    });
                } else {
                    hall.rooms.insert(
                        scene.to_owned(),
                        Room {
                            key: crate::secret::random_token()?[..16].to_owned(),
                            next_peer: 1,
                            ..Room::default()
                        },
                    );
                }
            }
            self.admit(hall, id, &link, ask);
        }
        hall.tell_board(minutes, now);
        Ok((link, lines))
    }

    /// Donne la scène à une personne qui l'attend, ou la lui demande si elle est la première.
    fn admit(&self, hall: &mut Hall, id: &str, link: &str, ask: &Enter) {
        let Some(person) = hall.people.get(link) else {
            return;
        };
        let scene = person.scene.clone();
        let (account, session) = (person.who.account.clone(), person.who.session.clone());
        let Some(room) = hall.rooms.get_mut(&scene) else {
            return;
        };
        room.empty = None;
        let Some(entities) = room.entities.clone() else {
            let waiting = room
                .first
                .as_ref()
                .is_some_and(|(f, _)| f != link && hall.people.contains_key(f));
            if !waiting && self.require_edit(&person.caller, id, &scene).is_ok() {
                let peer = room.next_peer;
                room.next_peer += 1;
                let member = Member {
                    account,
                    session,
                    taken: 0,
                };
                room.peers.insert(peer, member);
                room.first = Some((link.to_owned(), peer));
                let line = json!({ "t": "empty", "room": room.key, "peer": peer });
                person.send(&line.to_string().into());
            }
            return;
        };
        let known = room
            .peers
            .get(&ask.peer)
            .filter(|m| m.account == account && m.session == session)
            .map(|m| m.taken);
        let oldest = room.log.front().map_or(room.seq + 1, |e| e.seq);
        let resume =
            known.filter(|_| ask.room == room.key && ask.seq <= room.seq && oldest <= ask.seq + 1);
        let mut lines: Vec<Line> = Vec::new();
        let peer = if let Some(taken) = resume {
            lines.push(
                json!({ "t": "resume", "taken": taken, "unsaved": room.dirty() })
                    .to_string()
                    .into(),
            );
            ask.peer
        } else {
            let peer = room.next_peer;
            room.next_peer += 1;
            let member = Member {
                account,
                session,
                taken: 0,
            };
            room.peers.insert(peer, member.clone());
            room.write(&Saved::Peer { n: peer, member });
            lines.push(
                format!(
                    r#"{{"t":"scene","room":"{}","peer":{peer},"seq":{},"unsaved":{},"entities":{entities}}}"#,
                    room.key,
                    room.base,
                    room.dirty()
                )
                .into(),
            );
            peer
        };
        let from = if resume.is_some() { ask.seq } else { room.base };
        lines.extend(
            room.log
                .iter()
                .filter(|e| e.seq > from && (e.why.is_none() || e.peer == peer && resume.is_some()))
                .map(Entry::line),
        );
        // L'ancienne connexion du même éditeur, pas encore vue comme coupée.
        hall.people
            .retain(|l, p| l == link || p.scene != scene || p.peer != peer);
        // Une longue suite tient en un seul message : la file garde sa place pour le direct.
        let whole: Line = lines.join("\n").into();
        let sent = hall.people.get_mut(link).is_some_and(|p| {
            p.peer = peer;
            p.send(&whole)
        });
        if !sent {
            hall.people.remove(link);
        }
        self.choose_writer(hall, id, &scene);
        hall.roster(&scene);
    }

    /// Le plus ancien éditeur du salon qui peut modifier la scène l'enregistre pour tous.
    fn choose_writer(&self, hall: &mut Hall, id: &str, scene: &str) {
        let Some(room) = hall.rooms.get(scene) else {
            return;
        };
        let still = room
            .writer
            .as_ref()
            .is_some_and(|w| hall.people.get(w).is_some_and(|p| p.scene == scene));
        if still {
            return;
        }
        let mut all: Vec<(&String, &Person)> = hall.in_room(scene).collect();
        all.sort_by_key(|(_, p)| p.since);
        let next = all
            .into_iter()
            .find(|(_, p)| self.require_edit(&p.caller, id, scene).is_ok())
            .map(|(link, _)| link.clone());
        if let Some(room) = hall.rooms.get_mut(scene) {
            room.writer.clone_from(&next);
            room.asked = None;
        }
        hall.tell(scene, |link, _| {
            let yes = next.as_deref() == Some(link);
            Some(json!({ "t": "writer", "you": yes }).to_string().into())
        });
    }

    /// Un éditeur annonce qu'il sort.
    ///
    /// # Errors
    /// Connexion perdue, ou d'un autre.
    pub fn live_leave(&self, caller: &Caller, id: &str, link: &str) -> Res<()> {
        {
            let mut halls = self.halls();
            Self::present(self.hall(&mut halls, id), caller, link)?;
        }
        self.leave(id, link);
        Ok(())
    }

    /// Un éditeur est parti.
    pub fn leave(&self, id: &str, link: &str) {
        let (minutes, now) = (self.hold_minutes(id), self.now());
        let mut halls = self.halls();
        let Some(hall) = halls.get_mut(id) else {
            return;
        };
        let scene = hall.people.remove(link).map(|p| p.scene);
        self.tidy(hall, id, scene.as_deref().unwrap_or_default());
        hall.tell_board(minutes, now);
    }

    /// Remet un salon d'aplomb après un départ.
    fn tidy(&self, hall: &mut Hall, id: &str, scene: &str) {
        let Some(room) = hall.rooms.get(scene) else {
            return;
        };
        if room.entities.is_none() {
            let next = hall
                .people
                .iter()
                .filter(|(_, p)| p.scene == scene)
                .min_by_key(|(_, p)| p.since)
                .map(|(l, _)| l.clone());
            match next {
                Some(link) => self.admit(hall, id, &link, &Enter::default()),
                None => {
                    hall.rooms.remove(scene);
                }
            }
            return;
        }
        if hall.in_room(scene).next().is_none() {
            if let Some(room) = hall.rooms.get_mut(scene) {
                room.writer = None;
                room.empty.get_or_insert(self.now());
            }
            return;
        }
        self.choose_writer(hall, id, scene);
        hall.roster(scene);
    }

    fn present<'a>(hall: &'a mut Hall, caller: &Caller, link: &str) -> Res<&'a mut Person> {
        hall.people
            .get_mut(link)
            .filter(|p| p.who.account == caller.account && p.who.session == caller.session)
            .ok_or_else(|| TeamError::Conflict("connexion en direct perdue : revenir".to_owned()))
    }

    // ----- Scène en direct -------------------------------------------------------------

    /// Scène de départ d'un salon : de la première personne entrée, ou plus tard du rédacteur
    /// pour raccourcir la suite. `file` : fichier de la scène d'où elle vient (première entrée),
    /// pour ne pas repartir d'une version dépassée.
    ///
    /// # Errors
    /// Pas demandée à cette personne, scène illisible.
    pub fn live_scene(
        &self,
        caller: &Caller,
        id: &str,
        link: &str,
        (seq, unsaved): (u64, bool),
        file: &str,
        entities: &Value,
    ) -> Res<()> {
        // Tenu jusqu'au bout : personne n'enregistre cette scène pendant ce temps.
        let mut repos = self.repos();
        let (minutes, now) = (self.hold_minutes(id), self.now());
        let fresh = mirror(entities).map_err(TeamError::Invalid)?;
        let dir = project_dir(&self.root, id);
        let name = self.who(caller).label();
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        let person = Self::present(hall, caller, link)?;
        let scene = person.scene.clone();
        self.require_edit(caller, id, &scene)?;
        let Some(room) = hall.rooms.get_mut(&scene) else {
            return Err(TeamError::Conflict("cette scène n'est plus ouverte".into()));
        };
        let now_there = self.file_hash(&mut repos, id, &scene)?;
        if room.entities.is_none() && now_there.is_some_and(|h| h != file) {
            return Err(TeamError::Conflict(
                "la scène a changé sur le serveur : la recevoir d'abord".to_owned(),
            ));
        }
        let text: Line = entities.to_string().into();
        if room.entities.is_none() {
            let Some((_, peer)) = room.first.take_if(|(l, _)| l == link) else {
                return Err(TeamError::Conflict(
                    "quelqu'un d'autre donne déjà cette scène".to_owned(),
                ));
            };
            room.entities = Some(text);
            room.mirror = fresh;
            (room.base, room.seq, room.last) = (1, 1, 1);
            room.saved = u64::from(!unsaved);
            if unsaved {
                room.authors.insert(name);
            }
            room.since = unsaved.then_some(now);
            room.rewrite(&dir, &scene)?;
            if let Some(p) = hall.people.get_mut(link) {
                p.peer = peer;
            }
            self.choose_writer(hall, id, &scene);
            hall.roster(&scene);
            let waiting: Vec<String> = hall
                .people
                .iter()
                .filter(|(_, p)| p.scene == scene && p.peer == 0)
                .map(|(l, _)| l.clone())
                .collect();
            for l in waiting {
                self.admit(hall, id, &l, &Enter::default());
            }
            hall.tell_board(minutes, now);
            return Ok(());
        }
        if room.writer.as_deref() != Some(link) || seq < room.base || seq > room.seq {
            return Err(TeamError::Conflict(
                "scène de départ refusée : elle n'a pas été demandée".to_owned(),
            ));
        }
        room.wants_base = None;
        (room.entities, room.base) = (Some(text), seq);
        room.trim();
        room.rewrite(&dir, &scene)
    }

    /// Prend les commandes d'un éditeur, dans l'ordre. `first` : place de la première dans tout
    /// ce qu'il a envoyé. Chaque élément : `{ "ai": bool, "command": … }`.
    ///
    /// # Errors
    /// Connexion perdue, ou commandes manquantes. Une commande refusée n'est pas une erreur :
    /// son auteur l'apprend à sa place dans l'ordre.
    pub fn live_edit(
        &self,
        caller: &Caller,
        id: &str,
        link: &str,
        first: u64,
        items: &[Value],
    ) -> Res<()> {
        let now = self.now();
        let me = self.who(caller);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        let person = Self::present(hall, caller, link)?;
        let (scene, peer) = (person.scene.clone(), person.peer);
        let taken = |hall: &Hall| {
            let room = hall.rooms.get(&scene)?;
            Some(room.peers.get(&peer)?.taken)
        };
        let Some(have) = taken(hall).filter(|have| first <= *have) else {
            return Err(TeamError::Conflict("suite perdue : revenir".to_owned()));
        };
        let right = |ai: bool| {
            let caller = Caller {
                ai,
                ..caller.clone()
            };
            self.require_edit(&caller, id, &scene)
                .err()
                .map(|e| e.to_string())
        };
        let rights = [right(false), right(true)];
        let skip = usize::try_from(have - first).unwrap_or(usize::MAX);
        for item in items.iter().skip(skip) {
            let ai = item["ai"].as_bool().unwrap_or(true);
            let who = Who { ai, ..me.clone() };
            let command = &item["command"];
            let why = match &rights[usize::from(ai)] {
                Some(why) => Some(why.clone()),
                None => hall.refuse_edit(&who, &scene, command, now),
            };
            hall.acted(&who, now);
            let Some(room) = hall.rooms.get_mut(&scene) else {
                break;
            };
            if let Some(m) = room.peers.get_mut(&peer) {
                m.taken += 1;
            }
            let seq = room.seq + 1;
            let label = who.label();
            if why.is_none() {
                room.since.get_or_insert(now);
            }
            room.write(&Saved::Do {
                seq,
                peer,
                who: label.clone(),
                command: command.clone(),
                why: why.clone(),
            });
            let refused = why.is_some();
            room.push(seq, peer, command, why, &label);
            let Some(line) = room.log.back().map(Entry::line) else {
                break;
            };
            if let Some(p) = hall.people.get_mut(link) {
                p.edits += u64::from(!refused);
            }
            hall.tell(&scene, |_, p| {
                (!refused || p.peer == peer).then(|| line.clone())
            });
        }
        Ok(())
    }

    /// Objet sélectionné par un éditeur, montré aux autres.
    ///
    /// # Errors
    /// Connexion perdue.
    pub fn live_select(
        &self,
        caller: &Caller,
        id: &str,
        link: &str,
        selected: Option<u64>,
    ) -> Res<()> {
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        let person = Self::present(hall, caller, link)?;
        person.selected = selected;
        let scene = person.scene.clone();
        hall.roster(&scene);
        Ok(())
    }

    /// Demande au rédacteur d'enregistrer la scène maintenant.
    ///
    /// # Errors
    /// Connexion perdue, ou pas le droit de modifier.
    pub fn live_save(&self, caller: &Caller, id: &str, link: &str) -> Res<()> {
        let now = self.now();
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        let scene = Self::present(hall, caller, link)?.scene.clone();
        self.require_edit(caller, id, &scene)?;
        hall.ask_save(&scene, now);
        Ok(())
    }

    // ----- Fichiers --------------------------------------------------------------------

    /// Raison de refuser un changement du fichier `path`. `live` : scènes que l'auteur dit
    /// enregistrer pour tous.
    pub(crate) fn live_refusal(
        &self,
        caller: &Caller,
        id: &str,
        path: &str,
        live: &BTreeMap<String, u64>,
    ) -> Option<String> {
        let now = self.now();
        let who = self.who(caller);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.release_old(now);
        if hall.in_use(path)
            && let Some(room) = hall.rooms.get(path)
        {
            let said = live.get(path);
            let allowed = match room.writer.as_ref().and_then(|w| hall.people.get(w)) {
                Some(writer) => said.is_some() && writer.who.session == caller.session,
                // Le dernier est sorti, puis enregistre ce qu'il a laissé.
                None => said.is_some_and(|seq| *seq >= room.last),
            };
            return (!allowed).then(|| room_reason(hall, path));
        }
        if live.contains_key(path) {
            return Some("cette scène n'est plus ouverte en direct".to_owned());
        }
        // Vide et enregistré : le fichier va changer, le salon ne vaut plus rien.
        hall.close_room(&project_dir(&self.root, id), path);
        hall.blocking(&who, |h| h.target.covers(path))
            .map(|h| h.refusal(now))
    }

    /// Raison de refuser un retour en arrière du fichier `path` : il effacerait un travail en
    /// cours.
    pub(crate) fn restore_refusal(&self, caller: &Caller, id: &str, path: &str) -> Option<String> {
        let (now, who) = (self.now(), self.who(caller));
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.release_old(now);
        if hall.rooms.get(path).is_some_and(Room::dirty) {
            return Some(format!(
                "« {path} » a des changements faits en direct, pas encore enregistrés : \
                 l'enregistrer d'abord dans l'éditeur"
            ));
        }
        hall.blocking(&who, |h| h.target.covers(path))
            .map(|h| h.refusal(now))
    }

    /// Fichiers que `caller` ne peut pas changer en ce moment, et pourquoi. Un chemin qui finit
    /// par `/` couvre tout un dossier. Puis les scènes ouvertes en direct.
    pub(crate) fn live_closed(
        &self,
        caller: &Caller,
        id: &str,
    ) -> (BTreeMap<String, String>, BTreeSet<String>) {
        let now = self.now();
        let who = self.who(caller);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.release_old(now);
        let mut out: BTreeMap<String, String> = hall
            .board
            .holds
            .iter()
            .filter(|h| !who.may_touch(&h.who))
            .map(|h| (h.target.path.clone(), h.refusal(now)))
            .collect();
        let open: BTreeSet<String> = hall
            .rooms
            .keys()
            .filter(|path| hall.in_use(path))
            .cloned()
            .collect();
        for path in &open {
            out.insert(path.clone(), room_reason(hall, path));
        }
        (out, open)
    }

    /// Phrase d'une version qui enregistre une scène en direct : qui l'a changée.
    pub(crate) fn live_message(&self, id: &str, live: &BTreeMap<String, u64>) -> String {
        let halls = self.halls();
        let authors: BTreeSet<&str> = halls
            .get(id)
            .into_iter()
            .flat_map(|h| live.keys().filter_map(|p| h.rooms.get(p)))
            .flat_map(|r| r.authors.iter().map(String::as_str))
            .collect();
        if authors.is_empty() {
            return String::new();
        }
        let mut text = format!(
            "Modifié en direct par {}",
            authors.into_iter().collect::<Vec<_>>().join(", ")
        );
        if text.chars().count() > MAX_TEXT {
            text = text.chars().take(MAX_TEXT - 1).chain(['…']).collect();
        }
        text
    }

    /// Une version vient d'être ajoutée : prévient tout le monde, et garde un moment les
    /// fichiers changés à leur auteur. `paths` : chaque fichier, et s'il existe encore. `reset` : la version vient d'un retour en arrière.
    pub(crate) fn live_committed(
        &self,
        caller: &Caller,
        id: &str,
        version: u64,
        paths: &[(String, bool)],
        live: &BTreeMap<String, u64>,
        reset: bool,
    ) {
        let (now, who, minutes) = (self.now(), self.who(caller), self.hold_minutes(id));
        let dir = project_dir(&self.root, id);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.acted(&who, now);
        for (path, exists) in paths {
            hall.active(&who, now, |t| t.covers(path));
            if let Some(room) = hall.rooms.get_mut(path) {
                if reset {
                    hall.close_room(&dir, path);
                    let line: Line = json!({ "t": "reset" }).to_string().into();
                    hall.people.retain(|_, p| {
                        if p.scene == *path {
                            p.send(&line);
                        }
                        p.scene != *path
                    });
                } else if let Some(seq) = live.get(path) {
                    room.kept(*seq);
                    room.since = room.dirty().then_some(now);
                    let seq = room.saved;
                    let line = json!({ "t": "saved", "seq": seq, "unsaved": room.dirty() });
                    room.write(&Saved::Kept { seq });
                    let line: Line = line.to_string().into();
                    hall.tell(path, |_, _| Some(line.clone()));
                }
                continue;
            }
            // Un premier envoi n'occupe pas tout le projet, ni un retour en arrière.
            let quiet = reset
                || !exists
                || version == 1
                || paths.len() > 20
                || path.ends_with(".sescene")
                || path.starts_with(crate::sync::CONFLICTS_DIR);
            let mine = |h: &Hold| who.may_touch(&h.who) && h.target.covers(path);
            if !quiet && !hall.board.holds.iter().any(mine) && hall.board.holds.len() < MAX_HOLDS {
                hall.add_hold(
                    Target::file(path),
                    &who,
                    String::new(),
                    now,
                    AUTO_SECONDS,
                    true,
                );
            }
        }
        let line: Line = json!({ "t": "version", "n": version }).to_string().into();
        hall.people.retain(|_, p| p.send(&line));
        hall.store(&dir);
        hall.tell_board(minutes, now);
    }

    // ----- Qui fait quoi ---------------------------------------------------------------

    /// Qui est là, avec sa note, et ce qui est réservé.
    ///
    /// # Errors
    /// Projet non partagé avec ce compte.
    pub fn work(&self, caller: &Caller, id: &str) -> Res<Value> {
        self.require(caller, id, Permission::View)?;
        let (who, minutes) = (self.who(caller), self.hold_minutes(id));
        let now = self.now();
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.release_old(now);
        Ok(hall.board_json(&who, minutes, now))
    }

    /// Réserve une partie du projet. Reprendre sa propre réservation la prolonge. `auto` : prise
    /// par l'éditeur pour un fichier en cours de modification.
    ///
    /// # Errors
    /// Pas le droit de modifier, ou [`TeamError::Conflict`] : déjà réservé, avec le nom de qui.
    pub fn hold(
        &self,
        caller: &Caller,
        id: &str,
        target: &Target,
        note: &str,
        auto: bool,
    ) -> Res<Value> {
        target.check().map_err(TeamError::Invalid)?;
        if target.path.ends_with('/') {
            self.require(caller, id, Permission::Edit)?;
        } else {
            self.require_edit(caller, id, &target.path)?;
        }
        let note = text("note", note)?;
        let (now, who, minutes) = (self.now(), self.who(caller), self.hold_minutes(id));
        let dir = project_dir(&self.root, id);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.release_old(now);
        hall.acted(&who, now);
        let mirror = hall
            .in_use(&target.path)
            .then(|| hall.rooms.get(&target.path).map(|r| &r.mirror))
            .flatten();
        if mirror.is_none() && !target.objects.is_empty() {
            return invalid(format!(
                "des objets se réservent dans une scène ouverte en direct : ouvrir {} dans \
                 l'éditeur connecté, ou réserver toute la scène",
                target.path
            ));
        }
        if let Some(m) = mirror
            && let Some(lost) = target.objects.iter().find(|o| !m.contains(**o))
        {
            return Err(TeamError::NotFound(format!(
                "objet n° {lost} introuvable dans {}",
                target.path
            )));
        }
        if let Some(h) = hall.blocking(&who, |h| overlap(&h.target, target, mirror)) {
            return Err(TeamError::Conflict(h.refusal(now)));
        }
        let covered = |h: &Hold| {
            who.may_touch(&h.who)
                && who.ai == h.who.ai
                && (h.target == *target
                    || auto && h.target.covers(&target.path) && !h.target.partial())
        };
        let full = hall.board.holds.len() >= MAX_HOLDS;
        let kept = match hall.board.holds.iter_mut().find(|h| covered(h)) {
            Some(h) => {
                h.active = now;
                if !auto {
                    (h.auto, h.idle) = (false, minutes * 60);
                    if !note.is_empty() {
                        h.note = note;
                    }
                }
                h.id
            }
            None if full => {
                return invalid(format!(
                    "{MAX_HOLDS} réservations au plus dans un projet : réserver un dossier ou une \
                     zone"
                ));
            }
            None => {
                let idle = if auto { AUTO_SECONDS } else { minutes * 60 };
                hall.add_hold(target.clone(), &who, note, now, idle, auto)
            }
        };
        hall.changed = true;
        hall.store(&dir);
        hall.tell_board(minutes, now);
        let hold = hall.board.holds.iter().find(|h| h.id == kept);
        Ok(json!({
            "id": kept, "what": hold.map(Hold::label),
            "until": hold.map(Hold::until), "minutes": minutes,
        }))
    }

    /// Libère une réservation, ou toutes les siennes (`hold` absent).
    ///
    /// # Errors
    /// Réservation inconnue, ou celle d'un autre sans la permission de la libérer.
    pub fn free(&self, caller: &Caller, id: &str, hold: Option<u64>) -> Res<Value> {
        let now = self.now();
        self.require(caller, id, Permission::View)?;
        let force = self.require(caller, id, Permission::FreeLocks).is_ok();
        let (who, minutes) = (self.who(caller), self.hold_minutes(id));
        let dir = project_dir(&self.root, id);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        let freed = match hold {
            None => {
                let before = hall.board.holds.len();
                hall.board
                    .holds
                    .retain(|h| h.who.session != who.session || h.who.ai != who.ai);
                before - hall.board.holds.len()
            }
            Some(n) => {
                let Some(at) = hall.board.holds.iter().position(|h| h.id == n) else {
                    return Err(TeamError::NotFound(format!(
                        "réservation n° {n} inconnue : déjà libérée ?"
                    )));
                };
                let h = &hall.board.holds[at];
                if !who.may_touch(&h.who) && !force {
                    return Err(TeamError::Forbidden(format!(
                        "seul {}, ou un compte qui a le droit de libérer la réservation d'un \
                         autre, peut le faire",
                        h.who.label()
                    )));
                }
                let h = hall.board.holds.remove(at);
                if h.who.account != who.account {
                    let what = format!("réservation de {} libérée : {}", h.who.label(), h.label());
                    self.note(Some(caller), Some(id), what);
                }
                1
            }
        };
        hall.changed = true;
        hall.store(&dir);
        hall.tell_board(minutes, now);
        Ok(json!({ "freed": freed }))
    }

    /// Demande la place à celui qui l'occupe. Sans réponse ni activité de sa part, elle se
    /// libère après cinq minutes.
    ///
    /// # Errors
    /// Pas le droit de modifier, réservation inconnue ou déjà à soi.
    pub fn ask_place(&self, caller: &Caller, id: &str, hold: u64, message: &str) -> Res<Value> {
        self.require(caller, id, Permission::Edit)?;
        let message = text("message", message)?;
        let (now, who, minutes) = (self.now(), self.who(caller), self.hold_minutes(id));
        let dir = project_dir(&self.root, id);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.acted(&who, now);
        let Some(h) = hall.board.holds.iter_mut().find(|h| h.id == hold) else {
            return Err(TeamError::NotFound(format!(
                "réservation n° {hold} inconnue : la place est peut-être déjà libre"
            )));
        };
        if who.may_touch(&h.who) {
            return invalid("cette place est déjà à vous");
        }
        let same = |a: &Ask| a.who.session == who.session && a.who.ai == who.ai;
        let full = h.asks.len() >= 20;
        match h.asks.iter_mut().find(|a| same(a)) {
            // Redemander ne repousse pas l'heure à laquelle la place se libère.
            Some(a) => a.text = message,
            None if full => return invalid("vingt demandes attendent déjà"),
            None => h.asks.push(Ask {
                who,
                text: message,
                at: now,
            }),
        }
        let said = json!({
            "asked": h.who.label(), "answer": h.answer, "free_at_latest": h.until(),
            "wait_seconds": h.until().saturating_sub(now), "after_silence": ASKED_SECONDS,
        });
        hall.changed = true;
        hall.store(&dir);
        hall.tell_board(minutes, now);
        Ok(said)
    }

    /// Répond à ceux qui demandent une place qu'on garde encore.
    ///
    /// # Errors
    /// Réservation inconnue ou d'un autre.
    pub fn answer_ask(&self, caller: &Caller, id: &str, hold: u64, message: &str) -> Res<()> {
        self.require(caller, id, Permission::Edit)?;
        let message = text("réponse", message)?;
        let (now, who, minutes) = (self.now(), self.who(caller), self.hold_minutes(id));
        let dir = project_dir(&self.root, id);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        let Some(h) = hall
            .board
            .holds
            .iter_mut()
            .find(|h| h.id == hold && who.may_touch(&h.who))
        else {
            return Err(TeamError::NotFound(format!(
                "aucune réservation n° {hold} à votre nom"
            )));
        };
        (h.answer, h.active) = (message, now);
        hall.changed = true;
        hall.store(&dir);
        hall.tell_board(minutes, now);
        Ok(())
    }

    /// Note de « Qui fait quoi » : ce que l'auteur est en train de faire. Vide : l'efface.
    ///
    /// # Errors
    /// Pas le droit de modifier, note trop longue.
    pub fn work_note(&self, caller: &Caller, id: &str, message: &str) -> Res<()> {
        self.require(caller, id, Permission::Edit)?;
        let message = text("note", message)?;
        let (now, who, minutes) = (self.now(), self.who(caller), self.hold_minutes(id));
        let dir = project_dir(&self.root, id);
        let mut halls = self.halls();
        let hall = self.hall(&mut halls, id);
        hall.acted(&who, now);
        hall.board
            .notes
            .retain(|n| n.who.session != who.session || n.who.ai != who.ai);
        if !message.is_empty() {
            hall.board.notes.push(Note {
                who,
                text: message,
                at: now,
            });
        }
        hall.changed = true;
        hall.store(&dir);
        hall.tell_board(minutes, now);
        Ok(())
    }

    /// Travail de chaque seconde : réservations oubliées, enregistrements, droits retirés.
    pub fn live_tick(&self) {
        let now = self.now();
        let ids: Vec<String> = self.halls().keys().cloned().collect();
        for id in ids {
            let minutes = self.hold_minutes(&id);
            let dir = project_dir(&self.root, &id);
            let mut halls = self.halls();
            let Some(hall) = halls.get_mut(&id) else {
                continue;
            };
            let mut told = hall.release_old(now);
            if hall.checked + 10 <= now {
                hall.checked = now;
                let beat: Line = r#"{"t":"beat"}"#.into();
                let before = hall.people.len();
                hall.people.retain(|_, p| {
                    self.require(&p.caller, &id, Permission::View).is_ok()
                        && self.session_open(&p.caller)
                        && p.send(&beat)
                });
                told |= hall.people.len() != before;
            }
            let scenes: Vec<String> = hall.rooms.keys().cloned().collect();
            for scene in scenes {
                self.tidy_if_needed(hall, &id, &scene);
                let over = |r: &Room| !r.dirty() && r.empty.is_some_and(|t| t + LINGER <= now);
                if hall.rooms.get(&scene).is_some_and(over) {
                    hall.close_room(&dir, &scene);
                    told = true;
                }
                let Some(room) = hall.rooms.get_mut(&scene) else {
                    continue;
                };
                room.fresh.retain(|_, (_, at)| *at + FRESH > now);
                if room.log.len() > LONG && room.bytes > 0 || room.bytes > LONG_BYTES {
                    let base = room.base;
                    let useful = room.log.iter().filter(|e| e.seq > base).count() > KEEP
                        || room.bytes > LONG_BYTES;
                    if useful && room.wants_base.is_none_or(|t| t + PATIENCE <= now) {
                        room.wants_base = Some(now);
                        let writer = room.writer.clone();
                        hall.tell(&scene, |link, _| {
                            (writer.as_deref() == Some(link)).then(|| r#"{"t":"base"}"#.into())
                        });
                    }
                }
                let Some(room) = hall.rooms.get_mut(&scene) else {
                    continue;
                };
                match room.asked {
                    Some(asked) if asked + PATIENCE <= now && room.dirty() => {
                        // Le rédacteur ne répond pas : au suivant.
                        let silent = room.writer.take();
                        if let Some(p) = silent.and_then(|w| hall.people.get_mut(&w)) {
                            p.since = now;
                        }
                        self.choose_writer(hall, &id, &scene);
                        hall.ask_save(&scene, now);
                    }
                    None if room.since.is_some_and(|s| s + SAVE_EVERY <= now) => {
                        hall.ask_save(&scene, now);
                    }
                    _ => {}
                }
            }
            hall.store(&dir);
            if told {
                hall.tell_board(minutes, now);
            }
        }
    }

    fn tidy_if_needed(&self, hall: &mut Hall, id: &str, scene: &str) {
        let Some(room) = hall.rooms.get(scene) else {
            return;
        };
        let gone = |l: Option<&String>| l.is_some_and(|l| !hall.people.contains_key(l));
        if gone(room.writer.as_ref()) || gone(room.first.as_ref().map(|(l, _)| l)) {
            self.tidy(hall, id, scene);
        }
    }

    fn session_open(&self, caller: &Caller) -> bool {
        let inner = self.lock();
        inner
            .sessions
            .values()
            .any(|s| s.id == caller.session && s.account == caller.account)
    }
}

fn room_reason(hall: &Hall, path: &str) -> String {
    let names: BTreeSet<&str> = hall
        .in_room(path)
        .map(|(_, p)| p.who.name.as_str())
        .collect();
    if names.is_empty() {
        return "cette scène a des changements faits en direct, pas encore enregistrés : l'ouvrir \
                dans l'éditeur connecté"
            .to_owned();
    }
    format!(
        "scène ouverte en direct par {} : l'ouvrir dans l'éditeur connecté pour y travailler \
         ensemble",
        names.into_iter().collect::<Vec<_>>().join(", ")
    )
}

impl Hall {
    fn add_hold(
        &mut self,
        target: Target,
        who: &Who,
        note: String,
        now: u64,
        idle: u64,
        auto: bool,
    ) -> u64 {
        let mut names = target.objects.iter();
        let name = match (names.next(), names.next(), self.rooms.get(&target.path)) {
            (Some(id), None, Some(room)) => room.mirror.name(*id).to_owned(),
            _ => String::new(),
        };
        self.board.next += 1;
        self.board.holds.push(Hold {
            id: self.board.next,
            target,
            name,
            who: who.clone(),
            note,
            since: now,
            active: now,
            idle,
            auto,
            asks: Vec::new(),
            answer: String::new(),
        });
        self.changed = true;
        self.board.next
    }

    fn ask_save(&mut self, scene: &str, now: u64) {
        let Some(room) = self.rooms.get_mut(scene) else {
            return;
        };
        if !room.dirty() {
            return;
        }
        room.asked = Some(now);
        let writer = room.writer.clone();
        self.tell(scene, |link, _| {
            (writer.as_deref() == Some(link)).then(|| r#"{"t":"save"}"#.into())
        });
    }

    /// Raison de refuser une commande de scène ; sinon note qui vient de toucher à quoi.
    fn refuse_edit(&mut self, who: &Who, scene: &str, command: &Value, now: u64) -> Option<String> {
        let room = self.rooms.get(scene)?;
        let touched = touch(&room.mirror, command);
        if touched.refused {
            return Some(
                "une scène partagée n'accepte que des changements d'objets, pas de fichiers"
                    .to_owned(),
            );
        }
        if let Some(h) = self.blocking(who, |h| h.until() > now && touched.hits(scene, &h.target)) {
            return Some(h.refusal(now));
        }
        let recent = touched.own.iter().find_map(|id| {
            let (other, at) = room.fresh.get(id)?;
            (at + FRESH > now && !who.may_touch(other)).then(|| {
                format!(
                    "l'objet n° {id} est en train d'être modifié par {} : réessayer dans quelques \
                     secondes",
                    other.label()
                )
            })
        });
        if recent.is_some() {
            return recent;
        }
        self.active(who, now, |t| touched.hits(scene, t));
        if let Some(room) = self.rooms.get_mut(scene) {
            for id in touched.own {
                room.fresh.insert(id, (who.clone(), now));
            }
        }
        None
    }
}

/// Corps d'une connexion en direct ; la fermer fait sortir la personne.
pub(crate) struct Lines {
    pub(crate) team: Arc<Team>,
    pub(crate) project: String,
    pub(crate) link: String,
    pub(crate) lines: Receiver<Line>,
}

impl Drop for Lines {
    fn drop(&mut self) {
        let (team, project) = (self.team.clone(), std::mem::take(&mut self.project));
        let link = std::mem::take(&mut self.link);
        // Pas sur un fil du réseau : les fichiers du salon sont sur le disque.
        let leave = move || team.leave(&project, &link);
        match tokio::runtime::Handle::try_current() {
            Ok(h) => {
                h.spawn_blocking(leave);
            }
            Err(_) => leave(),
        }
    }
}
