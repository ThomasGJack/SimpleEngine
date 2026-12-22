//! Greffe 5 (phase 90) : portail de mods (se.simplegames.fr).
//!
//! Serveur HTTP (axum) posé sur un dépôt [`se_mods::ModRegistry`] : les archives restent
//! adressées par leur SHA-256 (`/objets/<hash>`), le client du jeu les installe avec
//! `se_mods::portal_install`. Le portail ajoute ce qu'un dossier ne sait pas faire :
//!
//! - **moddeurs** : inscription (jeton), profil, badges calculés, bannissement ;
//! - **publication** : archive `.semod` signée, analyse automatique du code
//!   ([`analysis`]), file de **revue humaine** avant toute mise en ligne ;
//! - **communauté** : commentaires, notes, suivi des bugs, game jams ;
//! - **modération** : signalements (retrait automatique en revue au-delà d'un seuil),
//!   retrait sur plainte, classement par âge, filtre du contenu adulte ;
//! - **argent** : aucune commission ([`COMMISSION_PERCENT`] = 0) ; un mod payant n'est
//!   accepté que si le créateur du jeu l'autorise ([`GamePolicy::paid_mods`]).
//!
//! Toutes les données sont lisibles : `depot/` (dépôt) et `portail.json`.
//! Le portail écoute où on le lance ; en production derrière un proxy HTTPS.

pub mod analysis;

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path as UrlPath, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

use crate::analysis::{Finding, Severity, analyze};
use se_mods::{BrowseSort, ModPackage, ModRegistry};

/// Commission prélevée par SimpleEngine sur les mods payants : aucune.
pub const COMMISSION_PERCENT: u32 = 0;
/// Fichier des données du portail.
pub const PORTAL_FILE: &str = "portail.json";
/// Version de `portail.json`.
pub const PORTAL_VERSION: u32 = 1;
/// Classements par âge acceptés.
pub const AGE_RATINGS: &[u8] = &[3, 7, 12, 16, 18];
/// Taille maximale d'une archive publiée.
pub const MAX_UPLOAD: usize = 256 * 1024 * 1024;

/// Erreur du portail.
#[derive(Debug, thiserror::Error)]
pub enum PortalError {
    /// Démarrage, lecture ou écriture.
    #[error("portail ({path}) : {reason}")]
    Io {
        /// Fichier ou adresse.
        path: String,
        /// Raison.
        reason: String,
    },
}

/// Règles d'un jeu sur le portail.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GamePolicy {
    /// Le créateur autorise les mods payants.
    #[serde(default)]
    pub paid_mods: bool,
}

/// Réglages du portail.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalConfig {
    /// Jeton des modérateurs.
    pub admin_token: String,
    /// Règles par jeu (`[compat] game`).
    #[serde(default)]
    pub games: BTreeMap<String, GamePolicy>,
    /// Signalements distincts qui renvoient un mod en revue.
    #[serde(default = "default_threshold")]
    pub report_threshold: usize,
}

fn default_threshold() -> usize {
    3
}

/// État de modération d'un mod.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModerationStatus {
    /// En attente de revue humaine (invisible).
    EnRevue,
    /// En ligne.
    Approuve,
    /// Retiré (plainte, modération, auteur banni).
    Retire,
}

/// Fiche portail d'un mod (en plus de la fiche du dépôt).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PortalMod {
    /// Moddeur qui l'a publié.
    pub author: String,
    /// État.
    pub status: ModerationStatus,
    /// Raison du dernier changement d'état.
    #[serde(default)]
    pub reason: String,
    /// Âge minimum (3, 7, 12, 16, 18).
    pub age: u8,
    /// Contenu adulte (caché par défaut).
    #[serde(default)]
    pub adult: bool,
    /// Prix en centimes (0 = gratuit).
    #[serde(default)]
    pub price_cents: u32,
    /// Dernière analyse automatique.
    #[serde(default)]
    pub analysis: Vec<Finding>,
    /// Commentaires (auteur, texte).
    #[serde(default)]
    pub comments: Vec<(String, String)>,
    /// Bugs (titre, auteur, ouvert).
    #[serde(default)]
    pub bugs: Vec<Bug>,
    /// Moddeurs qui l'ont signalé, avec la raison.
    #[serde(default)]
    pub reports: BTreeMap<String, String>,
}

/// Un bug signalé.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bug {
    /// Numéro (1 = premier).
    pub number: usize,
    /// Titre.
    pub title: String,
    /// Qui l'a signalé.
    pub by: String,
    /// Ouvert.
    pub open: bool,
}

/// Moddeur inscrit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Modder {
    /// Nom.
    pub name: String,
    /// SHA-256 du jeton.
    pub token_hash: String,
    /// Banni.
    #[serde(default)]
    pub banned: bool,
}

/// Game jam.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Jam {
    /// Thème.
    pub theme: String,
    /// Mods inscrits.
    #[serde(default)]
    pub mods: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PortalData {
    version: u32,
    #[serde(default)]
    modders: BTreeMap<String, Modder>,
    #[serde(default)]
    mods: BTreeMap<String, PortalMod>,
    #[serde(default)]
    jams: BTreeMap<String, Jam>,
}

struct PortalState {
    root: PathBuf,
    config: PortalConfig,
    registry: ModRegistry,
    data: PortalData,
}

type Shared = Arc<Mutex<PortalState>>;
type Answer = Result<Value, (StatusCode, String)>;

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .fold(String::new(), |mut s, b| {
            use std::fmt::Write as _;
            let _ = write!(s, "{b:02x}");
            s
        })
}

fn bad(msg: impl Into<String>) -> (StatusCode, String) {
    (StatusCode::BAD_REQUEST, msg.into())
}

impl PortalState {
    fn save(&self) -> Result<(), (StatusCode, String)> {
        let path = self.root.join(PORTAL_FILE);
        std::fs::write(
            &path,
            serde_json::to_string_pretty(&self.data).unwrap_or_default(),
        )
        .map_err(|e| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("{}: {e}", path.display()),
            )
        })
    }

    fn modder(&self, headers: &HeaderMap) -> Result<String, (StatusCode, String)> {
        let token = bearer(headers).ok_or((
            StatusCode::UNAUTHORIZED,
            "jeton manquant : en-tête Authorization: Bearer <jeton> (POST /v1/moddeurs pour s'inscrire)".to_owned(),
        ))?;
        let hash = sha256_hex(token.as_bytes());
        let m = self
            .data
            .modders
            .values()
            .find(|m| m.token_hash == hash)
            .ok_or((StatusCode::UNAUTHORIZED, "jeton inconnu".to_owned()))?;
        if m.banned {
            return Err((
                StatusCode::FORBIDDEN,
                format!("le moddeur « {} » est banni du portail", m.name),
            ));
        }
        Ok(m.name.clone())
    }

    fn admin(&self, headers: &HeaderMap) -> Result<(), (StatusCode, String)> {
        if bearer(headers).as_deref() == Some(self.config.admin_token.as_str()) {
            Ok(())
        } else {
            Err((
                StatusCode::FORBIDDEN,
                "réservé aux modérateurs (jeton d'administration)".to_owned(),
            ))
        }
    }

    fn portal_mod(&mut self, id: &str) -> Result<&mut PortalMod, (StatusCode, String)> {
        let known = self
            .data
            .mods
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        self.data.mods.get_mut(id).ok_or((
            StatusCode::NOT_FOUND,
            format!("mod « {id} » inconnu du portail ; mods : {known}"),
        ))
    }

    fn badges(&self, name: &str) -> Vec<&'static str> {
        let mine: Vec<&String> = self
            .data
            .mods
            .iter()
            .filter(|(_, m)| m.author == name && m.status == ModerationStatus::Approuve)
            .map(|(id, _)| id)
            .collect();
        let downloads: u64 = mine
            .iter()
            .filter_map(|id| self.registry.get(id).ok())
            .map(|m| m.downloads)
            .sum();
        let mut out = Vec::new();
        if !mine.is_empty() {
            out.push("premier_mod");
        }
        if mine.len() >= 5 {
            out.push("prolifique");
        }
        if downloads >= 100 {
            out.push("populaire");
        }
        if self
            .data
            .jams
            .values()
            .any(|j| j.mods.iter().any(|m| mine.contains(&m)))
        {
            out.push("jam");
        }
        out
    }

    fn card(&self, id: &str) -> Option<Value> {
        let r = self.registry.get(id).ok()?;
        let p = self.data.mods.get(id)?;
        Some(json!({
            "id": r.id,
            "name": r.name,
            "description": r.description,
            "authors": r.authors,
            "author": p.author,
            "tags": r.tags,
            "license": r.license,
            "game": r.game,
            "key": r.key,
            "versions": r.versions,
            "screenshots": r.screenshots,
            "downloads": r.downloads,
            "rating": r.rating(),
            "featured": r.featured,
            "native": r.native,
            "status": p.status,
            "age": p.age,
            "adult": p.adult,
            "price_cents": p.price_cents,
            "commission_percent": COMMISSION_PERCENT,
            "comments": p.comments,
            "bugs": p.bugs,
        }))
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

fn query(raw: Option<&str>) -> BTreeMap<String, String> {
    raw.unwrap_or_default()
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (k.to_owned(), decode(v)))
        .collect()
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(hex, 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn reply(answer: Answer) -> Response {
    match answer {
        Ok(v) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/json")],
            v.to_string(),
        )
            .into_response(),
        Err((status, message)) => (
            status,
            [(header::CONTENT_TYPE, "application/json")],
            json!({ "error": message }).to_string(),
        )
            .into_response(),
    }
}

fn with<T>(state: &Shared, f: impl FnOnce(&mut PortalState) -> T) -> T {
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    f(&mut guard)
}

fn body_json(body: &str) -> Result<Value, (StatusCode, String)> {
    serde_json::from_str(body).map_err(|e| bad(format!("JSON illisible : {e}")))
}

fn field<'a>(v: &'a Value, key: &str) -> Result<&'a str, (StatusCode, String)> {
    v.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| bad(format!("champ « {key} » manquant")))
}

async fn register(State(s): State<Shared>, body: String) -> Response {
    reply(with(&s, |st| {
        let v = body_json(&body)?;
        let name = field(&v, "name")?.to_owned();
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(bad("nom : lettres, chiffres, - et _ seulement"));
        }
        if st.data.modders.contains_key(&name) {
            return Err((
                StatusCode::CONFLICT,
                format!("le nom « {name} » est déjà pris"),
            ));
        }
        let mut seed = [0u8; 24];
        getrandom::getrandom(&mut seed)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let token = sha256_hex(&seed);
        st.data.modders.insert(
            name.clone(),
            Modder {
                name: name.clone(),
                token_hash: sha256_hex(token.as_bytes()),
                banned: false,
            },
        );
        st.save()?;
        Ok(json!({ "name": name, "token": token }))
    }))
}

async fn modder_profile(State(s): State<Shared>, UrlPath(name): UrlPath<String>) -> Response {
    reply(with(&s, |st| {
        let m = st
            .data
            .modders
            .get(&name)
            .ok_or((StatusCode::NOT_FOUND, format!("moddeur « {name} » inconnu")))?;
        let mods: Vec<&String> = st
            .data
            .mods
            .iter()
            .filter(|(_, p)| p.author == name && p.status == ModerationStatus::Approuve)
            .map(|(id, _)| id)
            .collect();
        Ok(json!({ "name": m.name, "banned": m.banned, "mods": mods, "badges": st.badges(&name) }))
    }))
}

async fn publish(
    State(s): State<Shared>,
    headers: HeaderMap,
    RawQuery(raw): RawQuery,
    body: Bytes,
) -> Response {
    reply(with(&s, |st| {
        let author = st.modder(&headers)?;
        if body.len() > MAX_UPLOAD {
            return Err(bad(format!(
                "archive trop grosse (max {MAX_UPLOAD} octets)"
            )));
        }
        let q = query(raw.as_deref());
        let age: u8 = q.get("age").and_then(|a| a.parse().ok()).unwrap_or(3);
        if !AGE_RATINGS.contains(&age) {
            return Err(bad(format!(
                "âge {age} invalide ; valeurs : {AGE_RATINGS:?}"
            )));
        }
        let adult = q.get("adult").is_some_and(|a| a == "1" || a == "true");
        let price_cents: u32 = q
            .get("price_cents")
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        let incoming = st.root.join("entrant");
        std::fs::create_dir_all(&incoming)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let file = incoming.join(format!("{}.semod", sha256_hex(&body)));
        std::fs::write(&file, &body)
            .map_err(|e| (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let cache = st.root.join("cache");
        let pkg = ModPackage::open(&file, &cache).map_err(|e| bad(e.to_string()))?;
        let id = pkg.id().to_owned();
        if let Some(existing) = st.data.mods.get(&id)
            && existing.author != author
        {
            return Err((
                StatusCode::FORBIDDEN,
                format!("le mod « {id} » appartient à « {} »", existing.author),
            ));
        }
        if price_cents > 0 {
            let game = &pkg.manifest.compat.game;
            let allowed = st.config.games.get(game).is_some_and(|g| g.paid_mods);
            if !allowed {
                return Err((
                    StatusCode::FORBIDDEN,
                    format!(
                        "mod payant refusé : le créateur du jeu « {game} » n'autorise pas les mods payants"
                    ),
                ));
            }
        }
        let findings = analyze(&pkg);
        if let Some(f) = findings.iter().find(|f| f.severity == Severity::Bloquant) {
            return Err(bad(format!(
                "publication refusée par l'analyse : {} ({})",
                f.message, f.file
            )));
        }
        let changelog = q.get("changelog").cloned().unwrap_or_default();
        let version = st
            .registry
            .publish(&file, &cache, &changelog)
            .map_err(|e| bad(e.to_string()))?;
        let _ = std::fs::remove_file(&file);
        let entry = st.data.mods.entry(id.clone()).or_insert_with(|| PortalMod {
            author: author.clone(),
            status: ModerationStatus::EnRevue,
            reason: String::new(),
            age,
            adult,
            price_cents,
            analysis: Vec::new(),
            comments: Vec::new(),
            bugs: Vec::new(),
            reports: BTreeMap::new(),
        });
        entry.status = ModerationStatus::EnRevue;
        entry.reason = "nouvelle version en revue humaine".to_owned();
        entry.age = if adult { 18 } else { age };
        entry.adult = adult;
        entry.price_cents = price_cents;
        entry.analysis.clone_from(&findings);
        st.save()?;
        Ok(json!({
            "id": id,
            "version": version.version,
            "status": ModerationStatus::EnRevue,
            "analysis": findings,
            "commission_percent": COMMISSION_PERCENT,
        }))
    }))
}

async fn moderation_queue(State(s): State<Shared>, headers: HeaderMap) -> Response {
    reply(with(&s, |st| {
        st.admin(&headers)?;
        let queue: Vec<Value> = st
            .data
            .mods
            .iter()
            .filter(|(_, p)| p.status == ModerationStatus::EnRevue)
            .map(|(id, p)| json!({ "id": id, "author": p.author, "reason": p.reason, "analysis": p.analysis, "reports": p.reports }))
            .collect();
        Ok(json!({ "queue": queue }))
    }))
}

async fn moderate(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
    body: String,
) -> Response {
    reply(with(&s, |st| {
        st.admin(&headers)?;
        let v = body_json(&body)?;
        let action = field(&v, "action")?.to_owned();
        let reason = v
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let author = st.portal_mod(&id)?.author.clone();
        match action.as_str() {
            "approve" => {
                let p = st.portal_mod(&id)?;
                p.status = ModerationStatus::Approuve;
                p.reports.clear();
                p.reason = reason;
            }
            "remove" => {
                let p = st.portal_mod(&id)?;
                p.status = ModerationStatus::Retire;
                p.reason = reason;
            }
            "ban_author" => {
                if let Some(m) = st.data.modders.get_mut(&author) {
                    m.banned = true;
                }
                for p in st.data.mods.values_mut().filter(|p| p.author == author) {
                    p.status = ModerationStatus::Retire;
                    p.reason = format!("auteur banni : {reason}");
                }
            }
            "feature" => {
                st.registry
                    .set_featured(&id, true)
                    .map_err(|e| bad(e.to_string()))?;
            }
            other => {
                return Err(bad(format!(
                    "action « {other} » inconnue ; actions : approve, remove, ban_author, feature"
                )));
            }
        }
        st.save()?;
        Ok(json!({ "id": id, "action": action, "status": st.data.mods.get(&id).map(|p| p.status) }))
    }))
}

async fn list(State(s): State<Shared>, RawQuery(raw): RawQuery) -> Response {
    reply(with(&s, |st| {
        let q = query(raw.as_deref());
        let tags: Vec<String> = q
            .get("tags")
            .map(|t| {
                t.split(',')
                    .filter(|x| !x.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let sort = match q.get("sort").map(String::as_str) {
            Some("rating") => BrowseSort::Rating,
            Some("name") => BrowseSort::Name,
            _ => BrowseSort::Trending,
        };
        let adult = q.get("adult").is_some_and(|a| a == "1");
        let max_age: u8 = q.get("max_age").and_then(|a| a.parse().ok()).unwrap_or(18);
        let found: Vec<Value> = st
            .registry
            .search(
                q.get("q").map_or("", String::as_str),
                &tags,
                q.get("game").map_or("", String::as_str),
                sort,
            )
            .into_iter()
            .filter(|m| {
                st.data.mods.get(&m.id).is_some_and(|p| {
                    p.status == ModerationStatus::Approuve
                        && (adult || !p.adult)
                        && p.age <= max_age
                })
            })
            .filter_map(|m| st.card(&m.id))
            .collect();
        Ok(json!({ "mods": found }))
    }))
}

async fn mod_card(State(s): State<Shared>, UrlPath(id): UrlPath<String>) -> Response {
    reply(with(&s, |st| {
        st.card(&id)
            .ok_or((StatusCode::NOT_FOUND, format!("mod « {id} » inconnu")))
    }))
}

async fn object(State(s): State<Shared>, UrlPath(hash): UrlPath<String>) -> Response {
    let found = with(&s, |st| {
        let hash = hash.trim_end_matches(".semod").to_owned();
        let approved: BTreeSet<&String> = st
            .data
            .mods
            .iter()
            .filter(|(_, p)| p.status == ModerationStatus::Approuve)
            .map(|(id, _)| id)
            .collect();
        let (id, version) = st
            .registry
            .mods()
            .iter()
            .filter(|m| approved.contains(&m.id) && !m.native)
            .find_map(|m| {
                m.versions
                    .iter()
                    .find(|v| v.archive == hash)
                    .map(|v| (m.id.clone(), v.clone()))
            })?;
        let bytes = std::fs::read(st.registry.archive_path(&version)).ok()?;
        let _ = st.registry.count_download(&id);
        Some(bytes)
    });
    match found {
        Some(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "application/octet-stream")],
            bytes,
        )
            .into_response(),
        None => reply(Err((
            StatusCode::NOT_FOUND,
            "archive inconnue, en revue, retirée ou native (installation à la main)".to_owned(),
        ))),
    }
}

async fn community(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((id, what)): UrlPath<(String, String)>,
    body: String,
) -> Response {
    reply(with(&s, |st| {
        let who = st.modder(&headers)?;
        let v = body_json(&body)?;
        let threshold = st.config.report_threshold;
        let answer = match what.as_str() {
            "commentaires" => {
                let text = field(&v, "text")?.to_owned();
                let p = st.portal_mod(&id)?;
                p.comments.push((who, text));
                json!({ "comments": p.comments.len() })
            }
            "notes" => {
                let stars = v.get("stars").and_then(Value::as_u64).unwrap_or(0);
                let stars = u8::try_from(stars).unwrap_or(0);
                st.portal_mod(&id)?;
                let r = st
                    .registry
                    .rate(&id, stars)
                    .map_err(|e| bad(e.to_string()))?;
                json!({ "rating": r })
            }
            "bugs" => {
                let title = field(&v, "title")?.to_owned();
                let p = st.portal_mod(&id)?;
                let number = p.bugs.len() + 1;
                p.bugs.push(Bug {
                    number,
                    title,
                    by: who,
                    open: true,
                });
                json!({ "bug": number })
            }
            "signalements" => {
                let reason = field(&v, "reason")?.to_owned();
                let p = st.portal_mod(&id)?;
                p.reports.insert(who, reason);
                if p.reports.len() >= threshold && p.status == ModerationStatus::Approuve {
                    p.status = ModerationStatus::EnRevue;
                    p.reason = format!(
                        "{} signalements : retiré en attendant la revue",
                        p.reports.len()
                    );
                }
                json!({ "reports": p.reports.len(), "status": p.status })
            }
            other => {
                return Err((
                    StatusCode::NOT_FOUND,
                    format!("« {other} » inconnu ; commentaires, notes, bugs, signalements"),
                ));
            }
        };
        st.save()?;
        Ok(answer)
    }))
}

async fn close_bug(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath((id, number)): UrlPath<(String, usize)>,
) -> Response {
    reply(with(&s, |st| {
        let who = st
            .modder(&headers)
            .or_else(|e| st.admin(&headers).map(|()| String::new()).map_err(|_| e))?;
        let p = st.portal_mod(&id)?;
        if !who.is_empty() && p.author != who {
            return Err((
                StatusCode::FORBIDDEN,
                "seul l'auteur du mod ferme ses bugs".to_owned(),
            ));
        }
        let bug = p
            .bugs
            .iter_mut()
            .find(|b| b.number == number)
            .ok_or((StatusCode::NOT_FOUND, format!("bug {number} inconnu")))?;
        bug.open = false;
        st.save()?;
        Ok(json!({ "bug": number, "open": false }))
    }))
}

async fn jams(State(s): State<Shared>) -> Response {
    reply(with(&s, |st| Ok(json!({ "jams": st.data.jams }))))
}

async fn create_jam(State(s): State<Shared>, headers: HeaderMap, body: String) -> Response {
    reply(with(&s, |st| {
        st.admin(&headers)?;
        let v = body_json(&body)?;
        let name = field(&v, "name")?.to_owned();
        let theme = field(&v, "theme")?.to_owned();
        st.data.jams.insert(
            name.clone(),
            Jam {
                theme,
                mods: Vec::new(),
            },
        );
        st.save()?;
        Ok(json!({ "jam": name }))
    }))
}

async fn join_jam(
    State(s): State<Shared>,
    headers: HeaderMap,
    UrlPath(name): UrlPath<String>,
    body: String,
) -> Response {
    reply(with(&s, |st| {
        let who = st.modder(&headers)?;
        let v = body_json(&body)?;
        let id = field(&v, "id")?.to_owned();
        if st.portal_mod(&id)?.author != who {
            return Err((StatusCode::FORBIDDEN, format!("« {id} » n'est pas à vous")));
        }
        let jam = st
            .data
            .jams
            .get_mut(&name)
            .ok_or((StatusCode::NOT_FOUND, format!("jam « {name} » inconnue")))?;
        if !jam.mods.contains(&id) {
            jam.mods.push(id);
        }
        let n = jam.mods.len();
        st.save()?;
        Ok(json!({ "jam": name, "mods": n }))
    }))
}

/// Portail en marche (fil + runtime `tokio` privés).
pub struct PortalServer {
    addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

/// Dossier, dans celui du portail, qui y ajoute les outils pour les créateurs (plantages,
/// statistiques, parties en ligne) ; `se_creator --root <portail>/createurs --add <jeu>` le crée
/// et inscrit un jeu.
pub const CREATORS_DIR: &str = "createurs";

impl PortalServer {
    /// Ouvre le portail rangé dans `root` (`depot/` + `portail.json`) et écoute sur `bind`.
    ///
    /// # Errors
    /// Données illisibles, adresse prise.
    pub fn start(root: &Path, config: PortalConfig, bind: SocketAddr) -> Result<Self, PortalError> {
        let err = |path: &str, e: &dyn std::fmt::Display| PortalError::Io {
            path: path.to_owned(),
            reason: e.to_string(),
        };
        let registry = ModRegistry::open(&root.join("depot")).map_err(|e| err("depot", &e))?;
        let data_path = root.join(PORTAL_FILE);
        let data = if data_path.is_file() {
            let text = std::fs::read_to_string(&data_path).map_err(|e| err(PORTAL_FILE, &e))?;
            serde_json::from_str(&text).map_err(|e| err(PORTAL_FILE, &e))?
        } else {
            PortalData {
                version: PORTAL_VERSION,
                ..PortalData::default()
            }
        };
        std::fs::create_dir_all(root).map_err(|e| err(&root.display().to_string(), &e))?;
        let state: Shared = Arc::new(Mutex::new(PortalState {
            root: root.to_path_buf(),
            config,
            registry,
            data,
        }));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("se_portal")
            .enable_all()
            .build()
            .map_err(|e| err("tokio", &e))?;
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind(bind))
            .map_err(|e| err(&bind.to_string(), &e))?;
        let addr = listener
            .local_addr()
            .map_err(|e| err(&bind.to_string(), &e))?;
        let app = Router::new()
            .route("/v1/moddeurs", post(register))
            .route("/v1/moddeurs/{name}", get(modder_profile))
            .route("/v1/publier", post(publish))
            .route("/v1/moderation", get(moderation_queue))
            .route("/v1/moderation/{id}", post(moderate))
            .route("/v1/mods", get(list))
            .route("/v1/mods/{id}", get(mod_card))
            .route("/v1/mods/{id}/{what}", post(community))
            .route("/v1/mods/{id}/bugs/{number}/fermer", post(close_bug))
            .route("/v1/jams", get(jams).post(create_jam))
            .route("/v1/jams/{name}/mods", post(join_jam))
            .route("/objets/{hash}", get(object))
            .layer(axum::extract::DefaultBodyLimit::max(MAX_UPLOAD))
            .with_state(state);
        // Outils pour les créateurs : seulement si l'hébergeur a créé leur dossier.
        let creators = root.join(CREATORS_DIR);
        let app = if creators.is_dir() {
            let routes =
                se_creator::server::router(&creators).map_err(|e| err(CREATORS_DIR, &e))?;
            app.merge(routes)
        } else {
            app
        };
        let (shutdown, stop) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("se_portal".into())
            .spawn(move || {
                runtime.block_on(async move {
                    let _ = axum::serve(listener, app)
                        .with_graceful_shutdown(async {
                            let _ = stop.await;
                        })
                        .await;
                });
            })
            .map_err(|e| err("fil", &e))?;
        Ok(Self {
            addr,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Adresse réelle.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// URL de base (`http://…`).
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Arrête le portail.
    pub fn stop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for PortalServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn query_values_are_decoded() {
        assert_eq!(decode("nouvelle+version%20%C3%A9"), "nouvelle version é");
    }
}
