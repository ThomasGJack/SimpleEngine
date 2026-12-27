//! Serveur du créateur (axum) : reçoit plantages, parties et sauvegardes, rend le tableau de
//! bord. Il tourne chez le créateur ou sur le portail de mods ([`router`]).
//!
//! Tout est rangé dans des fichiers lisibles, un dossier par jeu :
//! `jeux.json` (jetons, hachés), `<jeu>/plantages.json`, `<jeu>/parties.jsonl`,
//! `<jeu>/comptes.json` et `<jeu>/sauvegardes/<compte>/<emplacement>.sesave`.
//! Aucune adresse IP n'est écrite. Les parties sont effacées après [`KEEP_DAYS`] jours, ou selon
//! `<jeu>/regles.json` ([`Rules`]) : conservation, limites d'envoi, copies de sauvegarde. Une
//! personne effacée l'est aussitôt dans `<jeu>/copies/` aussi.
//!
//! Le serveur parle HTTP ; en ligne, il se place derrière un proxy HTTPS.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Write;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path as UrlPath, RawQuery, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::oneshot;

use crate::dashboard::{Period, dashboard};
use crate::error::{read_json, write_json};
use crate::github;
use crate::group::{CrashBook, CrashCard, CrashUpload};
use crate::saves::{MAX_SAVE, Remote, parse};
use crate::{CreatorError, PlaySession, check_game, check_slot, is_hex, now_unix, sha256_hex};

/// Jours de conservation des parties (13 mois).
pub const KEEP_DAYS: u64 = 395;
/// Copies de sauvegarde, dans le dossier du jeu.
const COPIES: &str = "copies";
const CRASHES: &str = "plantages.json";
const SESSIONS: &str = "parties.jsonl";
/// Adresses comptées en même temps, au plus.
const MAX_ADDRESSES: usize = 100_000;
/// Taille d'un rapport ou d'une partie, au plus.
const MAX_UPLOAD: usize = 1024 * 1024;

/// Règles d'un jeu, dans `<jeu>/regles.json`. Un jeu qui n'en a pas garde celles de la phase 164.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Rules {
    /// Jours de conservation des parties, et des fiches si `forget_crashes`.
    pub keep_days: u32,
    /// Les plantages s'effacent aussi après `keep_days`.
    pub forget_crashes: bool,
    /// Octets par envoi.
    pub max_bytes: usize,
    /// Envois par minute depuis une adresse (0 : sans limite).
    pub per_minute: u32,
    /// Envois par jour pour une personne (0 : sans limite).
    pub per_day: u32,
    /// Envois par jour, toutes personnes réunies (0 : sans limite).
    pub total_per_day: u32,
    /// Copies de sauvegarde gardées, une par jour (0 : aucune).
    pub copies: u32,
    /// Dépôt GitHub proposé pour créer une tâche (« compte/dépôt »).
    pub repository: String,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            keep_days: KEEP_DAYS as u32,
            forget_crashes: false,
            max_bytes: MAX_UPLOAD,
            per_minute: 0,
            per_day: 0,
            total_per_day: 0,
            copies: 0,
            repository: String::new(),
        }
    }
}

impl Rules {
    /// Règles de l'éditeur du moteur (phase 226).
    #[must_use]
    pub fn engine() -> Self {
        Self {
            keep_days: crate::ENGINE_KEEP_DAYS,
            forget_crashes: true,
            max_bytes: 128 * 1024,
            per_minute: 30,
            per_day: 60,
            total_per_day: 50_000,
            copies: 7,
            repository: "ThomasGJack/SimpleEngine".to_owned(),
        }
    }
}

/// Envois comptés en mémoire. Les adresses n'en sortent jamais.
#[derive(Default)]
struct Traffic {
    minute: u64,
    addresses: HashMap<IpAddr, u32>,
    day: u64,
    players: HashMap<String, u32>,
    total: u32,
}

impl Traffic {
    /// Compte un envoi, ou dit pourquoi il est refusé.
    fn admit(
        &mut self,
        rules: &Rules,
        now: u64,
        from: Option<IpAddr>,
        player: &str,
    ) -> Result<(), Failure> {
        if self.minute != now / 60 {
            self.minute = now / 60;
            self.addresses.clear();
        }
        if self.day != now / 86_400 {
            self.day = now / 86_400;
            self.players.clear();
            self.total = 0;
        }
        let refuse = |why: &str| Err((StatusCode::TOO_MANY_REQUESTS, why.to_owned()));
        let over = |n: u32, max: u32| max > 0 && n >= max;
        let sent = from.and_then(|a| self.addresses.get(&a)).copied();
        if over(sent.unwrap_or(0), rules.per_minute) || self.addresses.len() >= MAX_ADDRESSES {
            return refuse("trop d'envois, réessayer dans une minute");
        }
        if over(
            self.players.get(player).copied().unwrap_or(0),
            rules.per_day,
        ) || over(self.total, rules.total_per_day)
        {
            return refuse("trop d'envois aujourd'hui, réessayer demain");
        }
        if let Some(from) = from.filter(|_| rules.per_minute > 0) {
            *self.addresses.entry(from).or_default() += 1;
        }
        if rules.per_day > 0 {
            *self.players.entry(player.to_owned()).or_default() += 1;
        }
        self.total = self.total.saturating_add(1);
        Ok(())
    }
}

/// Adresse de l'envoi. Derrière un proxy de la même machine, c'est la dernière qu'il ajoute.
fn sender(parts: &Parts) -> Option<IpAddr> {
    let peer = parts.extensions.get::<ConnectInfo<SocketAddr>>()?.0.ip();
    let given = || {
        let all = parts.headers.get("x-forwarded-for")?.to_str().ok()?;
        all.rsplit(',').next()?.trim().parse().ok()
    };
    if peer.is_loopback() {
        given().or(Some(peer))
    } else {
        Some(peer)
    }
}

/// Durée d'un code de liaison (s).
pub const CODE_SECONDS: u64 = 600;
/// Emplacements par compte.
const MAX_SLOTS: usize = 32;
/// Parties effacées retenues par compte, les plus récentes.
const MAX_DELETED: usize = 128;
/// Octets par compte.
const MAX_ACCOUNT_BYTES: u64 = 128 * 1024 * 1024;
/// Parties gardées par jeu.
const MAX_SESSIONS: usize = 1_000_000;
/// Codes faux acceptés par minute et par jeu : 32^8 codes possibles, une recherche au hasard
/// n'aboutit pas.
const MAX_WRONG_CODES: u32 = 30;
/// Comptes créés par minute et par jeu.
const MAX_NEW_ACCOUNTS: u32 = 120;
/// Lettres d'un code : sans I, L, O, U, 0 ni 1, qui se confondent à la lecture.
const LETTERS: &[u8; 30] = b"ABCDEFGHJKMNPQRSTVWXYZ23456789";

type Failure = (StatusCode, String);
type Answer = Result<Value, Failure>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Account {
    saves: BTreeMap<String, Remote>,
    /// Taille de chaque partie.
    sizes: BTreeMap<String, u64>,
    /// Parties effacées par le joueur, avec le numéro de l'effacement : ses autres PC les
    /// effacent aussi, au lieu de les renvoyer.
    #[serde(default)]
    deleted: BTreeMap<String, u64>,
    /// Dernier numéro donné : une partie effacée puis recréée ne reprend pas un ancien numéro.
    revision: u64,
}

struct Game {
    dir: PathBuf,
    crashes: CrashBook,
    sessions: Vec<PlaySession>,
    /// Place de chaque partie dans `sessions`.
    index: HashMap<String, usize>,
    /// Lignes de `parties.jsonl`, parties remplacées comprises.
    lines: usize,
    /// Comptes de sauvegarde, par empreinte de leur clé.
    accounts: BTreeMap<String, Account>,
    /// Codes de liaison en cours : code, clé du compte, expiration.
    codes: Vec<(String, String, u64)>,
    /// Limites par minute : (minute, codes faux, comptes créés).
    recent: (u64, u32, u32),
    rules: Rules,
    traffic: Traffic,
    /// Jour du dernier ménage.
    tidied: u64,
}

fn io(e: &CreatorError) -> Failure {
    (StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

fn bad(msg: impl Into<String>) -> Failure {
    (StatusCode::BAD_REQUEST, msg.into())
}

impl Game {
    fn open(dir: &Path) -> Result<Self, CreatorError> {
        let path = dir.join(SESSIONS);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(CreatorError::file(&path, e)),
        };
        let mut game = Self {
            dir: dir.to_path_buf(),
            crashes: read_json(&dir.join(CRASHES))?.unwrap_or_default(),
            sessions: Vec::new(),
            index: HashMap::new(),
            lines: 0,
            accounts: read_json(&dir.join("comptes.json"))?.unwrap_or_default(),
            codes: Vec::new(),
            recent: (0, 0, 0),
            rules: read_json(&dir.join("regles.json"))?.unwrap_or_default(),
            traffic: Traffic::default(),
            tidied: 0,
        };
        let oldest = game.oldest(now_unix());
        // Une ligne coupée par un arrêt brutal est ignorée.
        for s in text
            .lines()
            .filter_map(|l| serde_json::from_str::<PlaySession>(l).ok())
            .filter(|s| s.started >= oldest)
        {
            game.put(s);
        }
        if !text.is_empty() {
            game.rewrite_sessions()?;
        }
        Ok(game)
    }

    /// Date avant laquelle rien n'est gardé.
    fn oldest(&self, now: u64) -> u64 {
        now.saturating_sub(u64::from(self.rules.keep_days) * 86_400)
    }

    /// Une fois par jour : efface ce qui est trop vieux, puis fait la copie du jour.
    fn tidy(&mut self, now: u64) -> Result<(), CreatorError> {
        let day = now / 86_400;
        if self.tidied == day {
            return Ok(());
        }
        let oldest = self.oldest(now);
        let before = self.sessions.len();
        self.sessions.retain(|s| s.started >= oldest);
        if self.sessions.len() != before {
            self.reindex();
            self.rewrite_sessions()?;
        }
        if self.rules.forget_crashes && self.crashes.forget_before(oldest) {
            write_json(&self.dir.join(CRASHES), &self.crashes)?;
        }
        self.copy(day)?;
        self.tidied = day;
        Ok(())
    }

    /// Copie du jour ; les plus vieilles que `rules.copies` jours s'effacent.
    fn copy(&self, day: u64) -> Result<(), CreatorError> {
        let root = self.dir.join(COPIES);
        for (dir, date) in self.copies() {
            if date + u64::from(self.rules.copies) <= day {
                std::fs::remove_dir_all(&dir).map_err(|e| CreatorError::file(&dir, e))?;
            }
        }
        let dir = root.join(day.to_string());
        if self.rules.copies == 0 || dir.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(&dir).map_err(|e| CreatorError::file(&dir, e))?;
        for name in [CRASHES, SESSIONS] {
            let from = self.dir.join(name);
            if from.exists() {
                std::fs::copy(&from, dir.join(name)).map_err(|e| CreatorError::file(&from, e))?;
            }
        }
        Ok(())
    }

    /// Dossiers de copie et leur jour.
    fn copies(&self) -> Vec<(PathBuf, u64)> {
        std::fs::read_dir(self.dir.join(COPIES))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| Some((e.path(), e.file_name().to_str()?.parse().ok()?)))
            .collect()
    }

    /// Efface une personne de toutes les copies.
    fn erase_from_copies(&self, player: &str) -> Result<(), CreatorError> {
        for (dir, _) in self.copies() {
            let path = dir.join(CRASHES);
            if let Some(mut book) = read_json::<CrashBook>(&path)?
                && book.erase(player) > 0
            {
                write_json(&path, &book)?;
            }
            let path = dir.join(SESSIONS);
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let kept: String = text
                .split_inclusive('\n')
                .filter(|l| !l.contains(player))
                .collect();
            if kept.len() != text.len() {
                se_core::write_atomic(&path, kept).map_err(|e| CreatorError::file(&path, e))?;
            }
        }
        Ok(())
    }

    /// Accepte ou refuse un envoi, selon les règles du jeu.
    fn admit(&mut self, parts: &Parts, player: &str, size: usize) -> Result<(), Failure> {
        if size > self.rules.max_bytes {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("{size} octets, {} au plus", self.rules.max_bytes),
            ));
        }
        self.traffic
            .admit(&self.rules, now_unix(), sender(parts), player)
    }

    fn reindex(&mut self) {
        self.index = self
            .sessions
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.clone(), i))
            .collect();
    }

    fn put(&mut self, session: PlaySession) {
        if let Some(at) = self.index.get(&session.id) {
            self.sessions[*at] = session;
        } else {
            self.index.insert(session.id.clone(), self.sessions.len());
            self.sessions.push(session);
        }
    }

    fn rewrite_sessions(&mut self) -> Result<(), CreatorError> {
        let path = self.dir.join(SESSIONS);
        let text: String = self
            .sessions
            .iter()
            .filter_map(|s| serde_json::to_string(s).ok())
            .fold(String::new(), |mut t, line| {
                t.push_str(&line);
                t.push('\n');
                t
            });
        std::fs::create_dir_all(&self.dir).map_err(|e| CreatorError::file(&self.dir, e))?;
        se_core::write_atomic(&path, text).map_err(|e| CreatorError::file(&path, e))?;
        self.lines = self.sessions.len();
        Ok(())
    }

    fn append_session(&self, session: &PlaySession) -> Result<(), CreatorError> {
        let path = self.dir.join(SESSIONS);
        let line = serde_json::to_string(session).map_err(|e| CreatorError::file(&path, e))?;
        std::fs::create_dir_all(&self.dir).map_err(|e| CreatorError::file(&self.dir, e))?;
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()))
            .map_err(|e| CreatorError::file(&path, e))
    }

    fn save_crashes(&self) -> Result<(), Failure> {
        write_json(&self.dir.join(CRASHES), &self.crashes).map_err(|e| io(&e))
    }

    fn save_accounts(&self) -> Result<(), Failure> {
        write_json(&self.dir.join("comptes.json"), &self.accounts).map_err(|e| io(&e))
    }

    /// Compte donné par sa clé : son empreinte.
    fn account(&self, headers: &HeaderMap) -> Result<String, Failure> {
        let key = bearer(headers).ok_or((
            StatusCode::UNAUTHORIZED,
            "clé du compte de sauvegarde manquante".to_owned(),
        ))?;
        let hash = sha256_hex(key.as_bytes());
        if self.accounts.contains_key(&hash) {
            Ok(hash)
        } else {
            Err((
                StatusCode::UNAUTHORIZED,
                "compte de sauvegarde inconnu ou effacé".to_owned(),
            ))
        }
    }

    fn save_dir(&self, account: &str) -> PathBuf {
        self.dir.join("sauvegardes").join(account)
    }

    /// Compteurs de la minute en cours.
    fn minute(&mut self) -> &mut (u64, u32, u32) {
        let minute = now_unix() / 60;
        if self.recent.0 != minute {
            self.recent = (minute, 0, 0);
        }
        &mut self.recent
    }
}

struct ServerState {
    root: PathBuf,
    /// Empreinte du jeton de chaque jeu.
    tokens: BTreeMap<String, String>,
    games: HashMap<String, Game>,
}

type Shared = Arc<Mutex<ServerState>>;

impl ServerState {
    fn open(root: &Path) -> Result<Self, CreatorError> {
        Ok(Self {
            root: root.to_path_buf(),
            tokens: read_json(&root.join("jeux.json"))?.unwrap_or_default(),
            games: HashMap::new(),
        })
    }

    /// Inscrit un jeu et renvoie son jeton ; un jeu connu reçoit un nouveau jeton.
    fn register(&mut self, game: &str) -> Result<String, CreatorError> {
        check_game(game)?;
        let token = crate::random_id(32)?;
        self.tokens
            .insert(game.to_owned(), sha256_hex(token.as_bytes()));
        write_json(&self.root.join("jeux.json"), &self.tokens)?;
        Ok(token)
    }

    fn game(&mut self, name: &str) -> Result<&mut Game, Failure> {
        if !self.tokens.contains_key(name) {
            // La liste des jeux n'est pas donnée : le serveur peut en héberger de privés.
            return Err((
                StatusCode::NOT_FOUND,
                format!("jeu « {name} » non inscrit sur ce serveur"),
            ));
        }
        if !self.games.contains_key(name) {
            let game = Game::open(&self.root.join(name)).map_err(|e| io(&e))?;
            self.games.insert(name.to_owned(), game);
        }
        let game = self
            .games
            .get_mut(name)
            .ok_or((StatusCode::INTERNAL_SERVER_ERROR, "jeu perdu".to_owned()))?;
        game.tidy(now_unix()).map_err(|e| io(&e))?;
        Ok(game)
    }

    /// Jeu lu par son créateur.
    fn owned(&mut self, name: &str, headers: &HeaderMap) -> Result<&mut Game, Failure> {
        let given = bearer(headers).map(|t| sha256_hex(t.as_bytes()));
        if given.is_none() || given.as_ref() != self.tokens.get(name) {
            return Err((
                StatusCode::UNAUTHORIZED,
                "réservé au créateur du jeu : jeton manquant ou faux".to_owned(),
            ));
        }
        self.game(name)
    }
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::to_owned)
}

fn reply(answer: Answer) -> Response {
    let (status, value) = match answer {
        Ok(v) => (StatusCode::OK, v),
        Err((status, message)) => (status, json!({ "error": message })),
    };
    (
        status,
        [(header::CONTENT_TYPE, "application/json")],
        value.to_string(),
    )
        .into_response()
}

fn with<T>(state: &Shared, f: impl FnOnce(&mut ServerState) -> T) -> T {
    f(&mut state.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Nombre `key` d'une requête `a=1&b=2`.
fn number(raw: Option<&str>, key: &str) -> Option<u64> {
    raw?.split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == key)
        .and_then(|(_, v)| v.parse().ok())
}

async fn add_crash(
    State(s): State<Shared>,
    parts: Parts,
    UrlPath(game): UrlPath<String>,
    body: Bytes,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        let mut crash: CrashUpload =
            serde_json::from_slice(&body).map_err(|e| bad(format!("rapport illisible : {e}")))?;
        crash.check().map_err(bad)?;
        g.admit(&parts, &crash.player, body.len())?;
        crash.time = crash.time.min(now_unix());
        let id = g.crashes.add(&crash);
        g.save_crashes()?;
        Ok(json!({ "card": id }))
    }))
}

async fn add_session(
    State(s): State<Shared>,
    parts: Parts,
    UrlPath(game): UrlPath<String>,
    body: Bytes,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        let mut session: PlaySession =
            serde_json::from_slice(&body).map_err(|e| bad(format!("partie illisible : {e}")))?;
        session.check().map_err(bad)?;
        g.admit(&parts, &session.player, body.len())?;
        session.started = session.started.min(now_unix());
        if let Some(at) = g.index.get(&session.id) {
            if g.sessions[*at].player != session.player {
                return Err(bad("numéro de partie déjà pris"));
            }
        } else if g.sessions.len() >= MAX_SESSIONS {
            return Err((
                StatusCode::INSUFFICIENT_STORAGE,
                format!("{MAX_SESSIONS} parties déjà gardées pour ce jeu"),
            ));
        }
        g.append_session(&session).map_err(|e| io(&e))?;
        g.put(session);
        g.lines += 1;
        // Une partie renvoyée ajoute une ligne : sans ce ménage, le même envoi répété
        // remplirait le disque.
        if g.lines > 1000 + 2 * g.sessions.len() {
            g.rewrite_sessions().map_err(|e| io(&e))?;
        }
        Ok(json!({}))
    }))
}

fn card_json(c: &CrashCard, full: bool) -> Value {
    let mut v = json!({
        "id": c.id,
        "message": c.message,
        "line": c.line,
        "function": c.function,
        "count": c.count,
        "players": c.players(),
        "first": c.first,
        "last": c.last,
        "versions": c.versions,
        "fixed": c.fixed,
        "gpus": c.gpus,
        "issue": c.issue,
    });
    if full {
        v["systems"] = json!(c.systems);
        v["scenes"] = json!(c.scenes);
        v["backtrace"] = json!(c.backtrace);
        v["steps"] = json!(c.steps);
    }
    v
}

async fn crashes(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath(game): UrlPath<String>,
) -> Response {
    reply(with(&s, |st| {
        let g = st.owned(&game, &headers)?;
        let cards: Vec<Value> = g
            .crashes
            .cards()
            .into_iter()
            .map(|c| card_json(c, false))
            .collect();
        Ok(json!({ "crashes": cards }))
    }))
}

fn unknown_card(g: &Game, id: &str) -> Failure {
    let known: Vec<&str> = g
        .crashes
        .cards()
        .iter()
        .take(20)
        .map(|c| c.id.as_str())
        .collect();
    (
        StatusCode::NOT_FOUND,
        format!("fiche « {id} » inconnue ; fiches : {}", known.join(", ")),
    )
}

async fn crash(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((game, id)): UrlPath<(String, String)>,
) -> Response {
    reply(with(&s, |st| {
        let g = st.owned(&game, &headers)?;
        g.crashes
            .card(&id)
            .map(|c| card_json(c, true))
            .ok_or_else(|| unknown_card(g, &id))
    }))
}

async fn set_fixed(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((game, id)): UrlPath<(String, String)>,
    body: String,
) -> Response {
    reply(with(&s, |st| {
        let g = st.owned(&game, &headers)?;
        let fixed = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["fixed"].as_bool())
            .ok_or_else(|| bad("champ « fixed » (vrai ou faux) manquant"))?;
        if !g.crashes.set_fixed(&id, fixed) {
            return Err(unknown_card(g, &id));
        }
        g.save_crashes()?;
        Ok(json!({ "id": id, "fixed": fixed }))
    }))
}

/// Adresse GitHub qui ouvre une tâche déjà remplie : la personne de l'équipe n'a plus qu'à
/// valider, avec son propre compte. Le serveur n'a aucune clé GitHub.
async fn make_issue(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((game, id)): UrlPath<(String, String)>,
    body: String,
) -> Response {
    // `again` : la première a été fermée sans être envoyée.
    let again = serde_json::from_str::<Value>(&body).is_ok_and(|v| v["again"] == true);
    reply(with(&s, |st| {
        let g = st.owned(&game, &headers)?;
        let repository = g.rules.repository.clone();
        if repository.is_empty() {
            return Err(bad(
                "aucun dépôt GitHub : remplir « repository » dans regles.json",
            ));
        }
        let card = g.crashes.card(&id).ok_or_else(|| unknown_card(g, &id))?;
        let known = card.issue && !again;
        let url = if known {
            github::search(&repository, card)
        } else {
            github::new_issue(&repository, card)
        };
        g.crashes.set_issue(&id);
        g.save_crashes()?;
        Ok(json!({ "url": url, "known": known }))
    }))
}

/// Page de l'équipe : fiches, tri par version et par carte graphique.
async fn team_page() -> Response {
    (
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8"),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            ),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        include_str!("equipe.html"),
    )
        .into_response()
}

async fn board(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath(game): UrlPath<String>,
    RawQuery(raw): RawQuery,
) -> Response {
    reply(with(&s, |st| {
        let g = st.owned(&game, &headers)?;
        let of = |key, default: u32, max: u64| {
            number(raw.as_deref(), key)
                .map_or(default, |n| u32::try_from(n.min(max)).unwrap_or(default))
        };
        let usual = Period::default();
        let period = Period {
            days: of("jours", usual.days, KEEP_DAYS).max(1),
            inactive_days: of("inactif", usual.inactive_days, KEEP_DAYS),
        };
        let mut v = serde_json::to_value(dashboard(&g.sessions, now_unix(), period))
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let open: Vec<_> = g.crashes.cards().into_iter().filter(|c| !c.fixed).collect();
        v["open_crashes"] = json!(open.len());
        v["worst_crash"] = open.first().map_or(Value::Null, |c| card_json(c, false));
        Ok(v)
    }))
}

fn check_player(player: &str) -> Result<(), Failure> {
    if is_hex(player, 32) {
        Ok(())
    } else {
        Err(bad("numéro de joueur : 32 chiffres hexadécimaux attendus"))
    }
}

async fn player_data(
    State(s): State<Shared>,
    UrlPath((game, player)): UrlPath<(String, String)>,
) -> Response {
    reply(with(&s, |st| {
        check_player(&player)?;
        let g = st.game(&game)?;
        let sessions: Vec<&PlaySession> =
            g.sessions.iter().filter(|p| p.player == player).collect();
        Ok(json!({ "sessions": sessions, "crashes": g.crashes.of_player(&player) }))
    }))
}

async fn erase_player(
    State(s): State<Shared>,
    UrlPath((game, player)): UrlPath<(String, String)>,
) -> Response {
    reply(with(&s, |st| {
        check_player(&player)?;
        let g = st.game(&game)?;
        let crashes = g.crashes.erase(&player);
        let before = g.sessions.len();
        g.sessions.retain(|p| p.player != player);
        let sessions = before - g.sessions.len();
        g.reindex();
        g.save_crashes()?;
        // Réécrit même sans rien retirer : une ligne remplacée peut rester dans le fichier.
        g.rewrite_sessions().map_err(|e| io(&e))?;
        g.erase_from_copies(&player).map_err(|e| io(&e))?;
        Ok(json!({ "sessions": sessions, "crashes": crashes }))
    }))
}

async fn new_account(State(s): State<Shared>, UrlPath(game): UrlPath<String>) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        let created = &mut g.minute().2;
        if *created >= MAX_NEW_ACCOUNTS {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                "trop de comptes créés, réessayer dans une minute".to_owned(),
            ));
        }
        *created += 1;
        let key = crate::random_id(32).map_err(|e| io(&e))?;
        g.accounts
            .insert(sha256_hex(key.as_bytes()), Account::default());
        g.save_accounts()?;
        Ok(json!({ "account": key }))
    }))
}

fn new_code() -> Result<String, Failure> {
    let mut code = String::new();
    while code.len() < 9 {
        let mut byte = [0u8; 1];
        getrandom::getrandom(&mut byte)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        // 240 = 8 × 30 : chaque lettre a la même chance.
        if byte[0] < 240 {
            if code.len() == 4 {
                code.push('-');
            }
            code.push(char::from(LETTERS[usize::from(byte[0]) % LETTERS.len()]));
        }
    }
    Ok(code)
}

fn clean_code(code: &str) -> String {
    code.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_uppercase())
        .collect()
}

async fn make_code(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath(game): UrlPath<String>,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        g.account(&headers)?;
        let key = bearer(&headers).unwrap_or_default();
        let code = new_code()?;
        let now = now_unix();
        // Un seul code à la fois par compte.
        g.codes.retain(|(_, k, end)| *k != key && *end > now);
        g.codes.push((clean_code(&code), key, now + CODE_SECONDS));
        Ok(json!({ "code": code, "seconds": CODE_SECONDS }))
    }))
}

async fn use_code(
    State(s): State<Shared>,
    UrlPath(game): UrlPath<String>,
    body: String,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        if g.minute().1 >= MAX_WRONG_CODES {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                "trop de codes faux, réessayer dans une minute".to_owned(),
            ));
        }
        let given = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|v| v["code"].as_str().map(clean_code))
            .ok_or_else(|| bad("champ « code » manquant"))?;
        let now = now_unix();
        g.codes.retain(|(_, _, end)| *end > now);
        let Some(at) = g.codes.iter().position(|(code, _, _)| *code == given) else {
            g.minute().1 += 1;
            return Err((
                StatusCode::FORBIDDEN,
                "code faux, déjà utilisé ou expiré : en demander un nouveau sur l'autre PC"
                    .to_owned(),
            ));
        };
        let (_, key, _) = g.codes.swap_remove(at);
        Ok(json!({ "account": key }))
    }))
}

async fn erase_account(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath(game): UrlPath<String>,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        let account = g.account(&headers)?;
        let dir = g.save_dir(&account);
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| io(&CreatorError::file(&dir, e)))?;
        }
        g.accounts.remove(&account);
        let key = bearer(&headers).unwrap_or_default();
        g.codes.retain(|(_, k, _)| *k != key);
        g.save_accounts()?;
        Ok(json!({}))
    }))
}

async fn list_saves(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath(game): UrlPath<String>,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        let account = g.account(&headers)?;
        let account = g.accounts.get(&account);
        Ok(json!({
            "saves": account.map(|a| &a.saves),
            "deleted": account.map(|a| &a.deleted),
        }))
    }))
}

async fn read_save(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((game, slot)): UrlPath<(String, String)>,
) -> Response {
    let found = with(&s, |st| {
        let g = st.game(&game)?;
        let account = g.account(&headers)?;
        check_slot(&slot).map_err(|e| bad(e.to_string()))?;
        let path = g.save_dir(&account).join(format!("{slot}.sesave"));
        std::fs::read(&path).map_err(|_| {
            (
                StatusCode::NOT_FOUND,
                format!("partie « {slot} » absente de ce compte"),
            )
        })
    });
    match found {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            bytes,
        )
            .into_response(),
        Err(e) => reply(Err(e)),
    }
}

async fn write_save(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((game, slot)): UrlPath<(String, String)>,
    RawQuery(raw): RawQuery,
    body: Bytes,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        let account = g.account(&headers)?;
        check_slot(&slot).map_err(|e| bad(e.to_string()))?;
        let base = number(raw.as_deref(), "base").ok_or_else(|| bad("« base » manquant"))?;
        if body.len() > MAX_SAVE {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("partie trop grosse : {MAX_SAVE} octets au plus"),
            ));
        }
        let mut save = parse(&body).map_err(|e| bad(format!("partie illisible : {e}")))?;
        save.meta.shorten();
        let dir = g.save_dir(&account);
        let Some(a) = g.accounts.get_mut(&account) else {
            return Err((StatusCode::UNAUTHORIZED, "compte effacé".to_owned()));
        };
        let current = a.saves.get(&slot).map_or(0, |r| r.revision);
        if current != base {
            return Err((
                StatusCode::CONFLICT,
                format!("une autre version est en ligne ({current}, attendue : {base})"),
            ));
        }
        let size = body.len() as u64;
        let used: u64 = a
            .sizes
            .iter()
            .filter(|(k, _)| **k != slot)
            .map(|(_, n)| n)
            .sum();
        if used + size > MAX_ACCOUNT_BYTES || (current == 0 && a.saves.len() >= MAX_SLOTS) {
            return Err((
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("compte plein : {MAX_SLOTS} parties et {MAX_ACCOUNT_BYTES} octets au plus"),
            ));
        }
        std::fs::create_dir_all(&dir).map_err(|e| io(&CreatorError::file(&dir, e)))?;
        let path = dir.join(format!("{slot}.sesave"));
        se_core::write_atomic(&path, &body).map_err(|e| io(&CreatorError::file(&path, e)))?;
        a.revision += 1;
        let revision = a.revision;
        a.saves.insert(
            slot.clone(),
            Remote {
                revision,
                hash: sha256_hex(&body),
                meta: save.meta,
            },
        );
        a.deleted.remove(&slot);
        a.sizes.insert(slot, size);
        g.save_accounts()?;
        Ok(json!({ "revision": revision }))
    }))
}

async fn delete_save(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((game, slot)): UrlPath<(String, String)>,
    RawQuery(raw): RawQuery,
) -> Response {
    reply(with(&s, |st| {
        let g = st.game(&game)?;
        let account = g.account(&headers)?;
        check_slot(&slot).map_err(|e| bad(e.to_string()))?;
        // Le joueur efface la version qu'il voit, pas celle qu'un autre PC vient d'envoyer. Un
        // ancien jeu ne dit pas laquelle.
        let current = g.accounts.get(&account).and_then(|a| a.saves.get(&slot));
        if let (Some(base), Some(current)) = (number(raw.as_deref(), "base"), current)
            && current.revision != base
        {
            return Err((
                StatusCode::CONFLICT,
                format!(
                    "une autre version est en ligne ({}, attendue : {base})",
                    current.revision
                ),
            ));
        }
        let _ = std::fs::remove_file(g.save_dir(&account).join(format!("{slot}.sesave")));
        if let Some(a) = g.accounts.get_mut(&account) {
            a.sizes.remove(&slot);
            if a.saves.remove(&slot).is_some() {
                a.revision += 1;
                a.deleted.insert(slot, a.revision);
            }
            while a.deleted.len() > MAX_DELETED {
                let oldest = a.deleted.iter().min_by_key(|(_, revision)| **revision);
                let Some(oldest) = oldest.map(|(slot, _)| slot.clone()) else {
                    break;
                };
                a.deleted.remove(&oldest);
            }
        }
        g.save_accounts()?;
        Ok(json!({}))
    }))
}

fn routes(state: Shared) -> Router {
    Router::new()
        .route("/equipe", get(team_page))
        .route(
            "/v1/jeux/{game}/plantages",
            post(add_crash)
                .get(crashes)
                .layer(DefaultBodyLimit::max(MAX_UPLOAD)),
        )
        .route("/v1/jeux/{game}/plantages/{id}/tache", post(make_issue))
        .route("/v1/jeux/{game}/plantages/{id}", get(crash).post(set_fixed))
        .route(
            "/v1/jeux/{game}/parties",
            post(add_session).layer(DefaultBodyLimit::max(MAX_UPLOAD)),
        )
        .route("/v1/jeux/{game}/tableau", get(board))
        .route(
            "/v1/jeux/{game}/joueurs/{player}",
            get(player_data).delete(erase_player),
        )
        .route(
            "/v1/jeux/{game}/comptes",
            post(new_account).delete(erase_account),
        )
        .route("/v1/jeux/{game}/comptes/code", post(make_code))
        .route("/v1/jeux/{game}/comptes/lier", post(use_code))
        .route("/v1/jeux/{game}/sauvegardes", get(list_saves))
        .route(
            "/v1/jeux/{game}/sauvegardes/{slot}",
            put(write_save).get(read_save).delete(delete_save),
        )
        .layer(DefaultBodyLimit::max(MAX_SAVE + 1024))
        .with_state(state)
}

/// Routes à ajouter à un autre serveur (portail de mods). Les données vont dans `root` ; les
/// jeux s'inscrivent avec [`register_game`].
///
/// # Errors
/// `jeux.json` illisible.
pub fn router(root: &Path) -> Result<Router, CreatorError> {
    Ok(routes(Arc::new(Mutex::new(ServerState::open(root)?))))
}

/// Inscrit un jeu dans `root` et renvoie le jeton de son créateur. Refaire l'inscription donne
/// un nouveau jeton ; un serveur déjà ouvert doit être relancé.
///
/// # Errors
/// Nom refusé ou dossier impossible à écrire.
pub fn register_game(root: &Path, game: &str) -> Result<String, CreatorError> {
    ServerState::open(root)?.register(game)
}

/// Écrit les règles de `game` (conservation, limites, copies). Un serveur déjà ouvert doit être
/// relancé.
///
/// # Errors
/// Nom refusé ou dossier impossible à écrire.
pub fn set_rules(root: &Path, game: &str, rules: &Rules) -> Result<(), CreatorError> {
    check_game(game)?;
    write_json(&root.join(game).join("regles.json"), rules)
}

/// Jeux inscrits dans `root`.
///
/// # Errors
/// `jeux.json` illisible.
pub fn games(root: &Path) -> Result<HashSet<String>, CreatorError> {
    Ok(ServerState::open(root)?.tokens.into_keys().collect())
}

/// Serveur en marche ; il s'arrête quand la valeur est détruite.
pub struct CreatorServer {
    addr: SocketAddr,
    state: Shared,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl CreatorServer {
    /// Ouvre le serveur rangé dans `root` et écoute sur `bind`.
    ///
    /// # Errors
    /// Données illisibles ou adresse déjà prise.
    pub fn start(root: &Path, bind: SocketAddr) -> Result<Self, CreatorError> {
        let fail = |e: &dyn std::fmt::Display| CreatorError::Server(e.to_string());
        let state = Arc::new(Mutex::new(ServerState::open(root)?));
        let app = routes(state.clone());
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("se_creator")
            .enable_all()
            .build()
            .map_err(|e| fail(&e))?;
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind(bind))
            .map_err(|e| fail(&format!("{bind} : {e}")))?;
        let addr = listener.local_addr().map_err(|e| fail(&e))?;
        let (shutdown, stop) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("se_creator".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let serve = axum::serve(
                        listener,
                        app.into_make_service_with_connect_info::<SocketAddr>(),
                    );
                    tokio::select! {
                        _ = serve => {}
                        _ = stop => {}
                    }
                });
            })
            .map_err(|e| fail(&e))?;
        Ok(Self {
            addr,
            state,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Inscrit un jeu et renvoie son jeton, sans relancer le serveur.
    ///
    /// # Errors
    /// Nom refusé ou dossier impossible à écrire.
    pub fn register(&self, game: &str) -> Result<String, CreatorError> {
        with(&self.state, |st| st.register(game))
    }

    /// `true` si `token` est celui du créateur de `game`.
    #[must_use]
    pub fn accepts(&self, game: &str, token: &str) -> bool {
        with(&self.state, |st| {
            st.tokens.get(game) == Some(&sha256_hex(token.as_bytes()))
        })
    }

    /// Adresse réelle.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// `http://…`.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }
}

impl Drop for CreatorServer {
    fn drop(&mut self) {
        if let Some(stop) = self.shutdown.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_easy_to_read_and_type() {
        let code = new_code().unwrap();
        assert_eq!((code.len(), code.as_bytes()[4]), (9, b'-'));
        assert_eq!(clean_code(&code.to_lowercase().replace('-', " ")).len(), 8);
        assert_eq!(number(Some("base=12&x=3"), "x"), Some(3));
    }
}
