//! Service de publication (axum) : reçoit les jeux, sert leurs pages, garde leurs versions et
//! traite les signalements.
//!
//! Tout est rangé dans des fichiers lisibles :
//! `comptes.json` (empreinte de chaque clé), `jeux/<id>.json`, `objets/<sha256>` (archives et
//! images), `moteurs/<id>/` (moteurs pour navigateur, installés par qui tient le service) et
//! `programmes/<système>/` (jeu à télécharger). Aucune adresse IP n'est écrite.
//!
//! Un auteur n'envoie que des données : la page et le programme viennent toujours du service. Il
//! parle HTTP ; en ligne, il se place derrière un proxy HTTPS.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write as _;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{DefaultBodyLimit, Path as UrlPath, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use se_build::{DistPlatform, Program};
use se_creator::{is_hex, now_unix, random_id, sha256_hex};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::io::AsyncWriteExt as _;
use tokio::sync::oneshot;

use crate::client::VersionInfo;
use crate::engine::{LIGHTER, PAGE_FILES, RUN_FILES};
use crate::error::{read, write};
use crate::page::{PAK_FILE, Page, escape};
use crate::sheet::{MAX_IMAGE, image_kind};
use crate::{
    Engine, MAX_GAME_BYTES, PageSheet, PublishError, Published, Upload, Visibility, qr_svg,
};

/// Limites d'un compte et du service. Celles par défaut valent pour l'essai ; qui tient le
/// service les change dans `service.toml`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    /// Jeux par compte.
    pub games: usize,
    /// Versions gardées par jeu : les plus anciennes s'effacent.
    pub versions: usize,
    /// Octets par jeu.
    pub game_bytes: u64,
    /// Octets par compte.
    pub account_bytes: u64,
    /// Envois par compte et par jour.
    pub daily_uploads: u32,
    /// Comptes ouverts par heure, tous joueurs confondus.
    pub hourly_accounts: u32,
    /// Signalements de personnes différentes qui cachent un jeu jusqu'à sa relecture.
    pub reports_to_hide: usize,
    /// Octets de tous les jeux du service : un compte ne coûte rien à ouvrir, le disque si.
    pub total_bytes: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            games: 20,
            versions: 10,
            game_bytes: MAX_GAME_BYTES,
            account_bytes: 2 * 1024 * 1024 * 1024,
            daily_uploads: 50,
            hourly_accounts: 60,
            reports_to_hide: 3,
            total_bytes: 20 * 1024 * 1024 * 1024,
        }
    }
}

/// Fichier des limites, dans le dossier du service.
const LIMITS_FILE: &str = "service.toml";
/// Signalements gardés par jeu.
const MAX_REPORTS: usize = 100;
/// Signalements reçus par minute, tous jeux confondus.
const MAX_REPORTS_MINUTE: u32 = 60;
/// Motifs d'un signalement.
const REASONS: [&str; 4] = ["contenu", "copie", "tromperie", "autre"];
/// Un fichier envoyé mais jamais publié est effacé après ce délai (s).
const ORPHAN_SECONDS: u64 = 24 * 3600;
/// Durée d'un lien d'essai donné à la relecture (s).
const PREVIEW_SECONDS: u64 = 3600;
/// Systèmes pour lesquels une version à télécharger est proposée, et leur dossier.
const PROGRAMS: [(DistPlatform, &str, &str); 2] = [
    (DistPlatform::Windows, "windows", ".exe"),
    (DistPlatform::Linux, "linux", ""),
];

type Failure = (StatusCode, Value);
type Answer = Result<Value, Failure>;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Account {
    created: u64,
    /// Jour du dernier envoi, et envois de ce jour.
    #[serde(default)]
    uploads: (u64, u32),
    /// Fichiers envoyés qu'aucune version ne cite encore.
    #[serde(default)]
    pending: BTreeSet<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Version {
    #[serde(flatten)]
    info: VersionInfo,
    sheet: PageSheet,
    engine: String,
    three_d: bool,
    pak: String,
    image: Option<(String, String)>,
    licences: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Report {
    time: u64,
    reason: String,
    text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Game {
    id: String,
    /// Empreinte de la clé du compte.
    owner: String,
    visibility: Visibility,
    /// Dernière partie du lien.
    key: String,
    live: u32,
    versions: Vec<Version>,
    /// Relu et accepté dans la liste publique.
    #[serde(default)]
    approved: bool,
    /// Caché après des signalements, en attendant une relecture.
    #[serde(default)]
    hidden: bool,
    /// Retiré par la modération, avec la raison.
    #[serde(default)]
    removed: Option<String>,
    #[serde(default)]
    reports: Vec<Report>,
}

impl Game {
    fn live(&self) -> Option<&Version> {
        self.versions.iter().find(|v| v.info.number == self.live)
    }

    fn path(&self) -> String {
        // Un lien privé se reconnaît : il ne se met pas dans une liste par erreur.
        let kind = if self.visibility == Visibility::Private {
            "p"
        } else {
            "j"
        };
        format!("{kind}/{}", self.key)
    }

    fn bytes(&self) -> u64 {
        self.versions.iter().map(|v| v.info.bytes).sum()
    }

    fn state(&self) -> &'static str {
        if self.removed.is_some() {
            "removed"
        } else if self.hidden {
            "hidden"
        } else if self.visibility == Visibility::Public && !self.approved {
            "review"
        } else {
            "online"
        }
    }
}

struct Data {
    root: PathBuf,
    /// Adresse publique du service, sans « / » final.
    address: String,
    limits: Limits,
    accounts: BTreeMap<String, Account>,
    games: BTreeMap<String, Game>,
    engines: HashMap<String, Engine>,
    /// Empreinte de la clé de modération.
    moderator: Option<String>,
    /// Qui a déjà signalé quoi aujourd'hui : empreintes salées, jamais écrites.
    reporters: (u64, String, BTreeSet<String>),
    /// Compteurs : (heure, comptes ouverts), (minute, signalements).
    recent: ((u64, u32), (u64, u32)),
    /// Liens d'essai de la relecture : jeu et heure de fin. Jamais écrits.
    previews: HashMap<String, (String, u64)>,
    /// Octets en cours d'envoi : ils comptent avant d'être rangés.
    arriving: u64,
}

type Shared = Arc<Mutex<Data>>;

fn no(status: StatusCode, message: impl Into<String>) -> Failure {
    (status, json!({ "error": message.into() }))
}

fn bad(message: impl Into<String>) -> Failure {
    no(StatusCode::BAD_REQUEST, message)
}

fn broken(e: impl std::fmt::Display) -> Failure {
    no(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
}

/// Début du lien d'un jeu, tiré de son titre.
fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        let c = match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' | 'í' => 'i',
            'ô' | 'ö' | 'ó' => 'o',
            'ù' | 'û' | 'ü' | 'ú' => 'u',
            'ç' => 'c',
            c => c,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "jeu".to_owned()
    } else {
        out.to_owned()
    }
}

fn new_key(visibility: Visibility, title: &str) -> Result<String, Failure> {
    Ok(match visibility {
        // 128 bits au hasard : le lien ne se devine pas.
        Visibility::Private => random_id(16).map_err(broken)?,
        _ => format!("{}-{}", slug(title), random_id(3).map_err(broken)?),
    })
}

impl Data {
    fn open(root: &Path, address: &str) -> Result<Self, PublishError> {
        let limits_path = root.join(LIMITS_FILE);
        let limits = match std::fs::read_to_string(&limits_path) {
            Ok(text) => toml::from_str(&text).map_err(|e| PublishError::file(&limits_path, e))?,
            Err(_) => Limits::default(),
        };
        let mut games = BTreeMap::new();
        for path in files_of(&root.join("jeux")) {
            if let Some(game) = read::<Game>(&path)? {
                games.insert(game.id.clone(), game);
            }
        }
        let mut data = Self {
            root: root.to_path_buf(),
            address: address.trim_end_matches('/').to_owned(),
            limits,
            accounts: read(&root.join("comptes.json"))?.unwrap_or_default(),
            games,
            engines: HashMap::new(),
            moderator: read(&root.join("moderation.json"))?,
            reporters: (0, String::new(), BTreeSet::new()),
            recent: ((0, 0), (0, 0)),
            previews: HashMap::new(),
            arriving: 0,
        };
        data.find_engines();
        data.sweep();
        Ok(data)
    }

    fn find_engines(&mut self) {
        for dir in files_of(&self.root.join("moteurs")) {
            if let Ok(engine) = Engine::open(&dir) {
                self.engines.insert(engine.id().to_owned(), engine);
            }
        }
    }

    fn object(&self, hash: &str) -> PathBuf {
        self.root.join("objets").join(hash)
    }

    fn save_accounts(&self) -> Result<(), Failure> {
        write(&self.root.join("comptes.json"), &self.accounts).map_err(broken)
    }

    fn save_game(&self, id: &str) -> Result<(), Failure> {
        let path = self.root.join("jeux").join(format!("{id}.json"));
        match self.games.get(id) {
            Some(game) => write(&path, game).map_err(broken),
            None => std::fs::remove_file(&path).map_err(broken),
        }
    }

    fn account(&self, headers: &HeaderMap) -> Result<String, Failure> {
        let hash = bearer(headers).map(|key| sha256_hex(key.as_bytes()));
        hash.filter(|h| self.accounts.contains_key(h))
            .ok_or_else(|| {
                no(
                    StatusCode::UNAUTHORIZED,
                    "clé de compte absente ou inconnue de ce service",
                )
            })
    }

    fn check_moderator(&self, headers: &HeaderMap) -> Result<(), Failure> {
        let hash = bearer(headers).map(|key| sha256_hex(key.as_bytes()));
        if hash.is_some() && hash == self.moderator {
            Ok(())
        } else {
            Err(no(
                StatusCode::UNAUTHORIZED,
                "réservé à la modération du service",
            ))
        }
    }

    /// Jeu `id` du compte `owner`.
    fn owned(&mut self, id: &str, owner: &str) -> Result<&mut Game, Failure> {
        self.games
            .get_mut(id)
            .filter(|g| g.owner == owner)
            .ok_or_else(|| no(StatusCode::NOT_FOUND, "ce jeu n'est pas à ce compte"))
    }

    fn describe(&self, game: &Game) -> Value {
        let published = Published {
            game: game.id.clone(),
            title: game.live().map_or(String::new(), |v| v.sheet.title.clone()),
            link: format!("{}/{}/", self.address, game.path()),
            visibility: game.visibility,
            state: game.state().to_owned(),
            reason: game.removed.clone().unwrap_or_default(),
            live: game.live,
            versions: game.versions.iter().map(|v| v.info.clone()).collect(),
        };
        serde_json::to_value(published).unwrap_or(Value::Null)
    }

    /// Efface les fichiers que plus aucun jeu ne cite. Un envoi en cours a une journée pour
    /// aboutir.
    fn sweep(&self) {
        let used: BTreeSet<&str> = self
            .games
            .values()
            .flat_map(|g| &g.versions)
            .flat_map(|v| {
                [
                    Some(v.pak.as_str()),
                    v.image.as_ref().map(|(hash, _)| hash.as_str()),
                ]
            })
            .flatten()
            .collect();
        for path in files_of(&self.root.join("objets")) {
            let name = path
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned());
            let old = std::fs::metadata(&path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > ORPHAN_SECONDS);
            if old && !used.contains(name.as_str()) {
                let _ = std::fs::remove_file(&path);
            }
        }
    }

    /// Efface les envois restés sans suite de `account`, un compte qui vient d'être fermé.
    fn drop_pending(&self, account: &Account) {
        for hash in &account.pending {
            let published = self.games.values().flat_map(|g| &g.versions).any(|v| {
                v.pak == *hash || v.image.as_ref().is_some_and(|(image, _)| image == hash)
            });
            if !published && !self.accounts.values().any(|a| a.pending.contains(hash)) {
                let _ = std::fs::remove_file(self.object(hash));
            }
        }
    }

    /// Efface tout de suite les fichiers de `versions` que plus aucun jeu ne cite.
    fn forget(&self, versions: &[Version]) {
        let left: Vec<&Version> = self.games.values().flat_map(|g| &g.versions).collect();
        for old in versions {
            if !left.iter().any(|v| v.pak == old.pak) {
                let _ = std::fs::remove_file(self.object(&old.pak));
                for (_, system, _) in PROGRAMS {
                    let _ = std::fs::remove_file(self.archive(&old.pak, system));
                }
            }
            if let Some((hash, _)) = &old.image
                && !left
                    .iter()
                    .any(|v| v.image.as_ref().is_some_and(|(h, _)| h == hash))
            {
                let _ = std::fs::remove_file(self.object(hash));
            }
        }
    }

    /// Version à télécharger déjà préparée.
    fn archive(&self, pak: &str, system: &str) -> PathBuf {
        self.root
            .join("telechargements")
            .join(format!("{pak}-{system}.zip"))
    }

    fn publish(&mut self, owner: &str, upload: Upload) -> Answer {
        upload.sheet.validate().map_err(|e| bad(e.to_string()))?;
        if !self.engines.contains_key(&upload.engine) {
            self.find_engines();
        }
        if !self.engines.contains_key(&upload.engine) {
            return Err(no(
                StatusCode::CONFLICT,
                "ce service n'a pas encore cette version de SimpleEngine : mettre à jour le \
                 service, ou publier avec la même version que lui",
            ));
        }
        let hashes = [Some(&upload.pak), upload.image.as_ref()];
        if hashes.iter().flatten().any(|h| !is_hex(h, 64)) {
            return Err(bad("empreinte de fichier illisible"));
        }
        if upload.licences.len() > 4 * 1024 * 1024 || upload.game_version.chars().count() > 40 {
            return Err(bad("licences ou version trop longues"));
        }
        if let Some(id) = &upload.game
            && self.owned(id, owner)?.removed.is_some()
        {
            return Err(no(
                StatusCode::FORBIDDEN,
                "ce jeu a été retiré par la modération",
            ));
        }
        let removed = self.games.values().filter(|g| g.removed.is_some());
        if removed
            .flat_map(|g| &g.versions)
            .any(|v| v.pak == upload.pak)
        {
            return Err(no(
                StatusCode::FORBIDDEN,
                "ce jeu a été retiré par la modération sous un autre lien",
            ));
        }
        let missing: Vec<&String> = hashes
            .into_iter()
            .flatten()
            .filter(|h| !self.object(h).is_file())
            .collect();
        if !missing.is_empty() {
            return Err((
                StatusCode::CONFLICT,
                json!({ "missing": missing, "error": "fichiers à envoyer d'abord" }),
            ));
        }
        let bytes = std::fs::metadata(self.object(&upload.pak))
            .map_err(broken)?
            .len();
        let used: u64 = self
            .games
            .values()
            .filter(|g| g.owner == owner)
            .map(Game::bytes)
            .sum();
        if bytes > self.limits.game_bytes || used + bytes > self.limits.account_bytes {
            return Err(no(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!(
                    "{} Mo pour ce jeu ({} au plus), {} Mo déjà utilisés sur {} : effacer un jeu \
                     ou l'alléger",
                    bytes.div_ceil(1 << 20),
                    self.limits.game_bytes >> 20,
                    used >> 20,
                    self.limits.account_bytes >> 20
                ),
            ));
        }
        let image = match &upload.image {
            Some(hash) => {
                let data = std::fs::read(self.object(hash)).map_err(broken)?;
                Some((hash.clone(), image_kind(&data).map_err(bad)?.to_owned()))
            }
            None => None,
        };
        let visibility = upload.sheet.visibility;
        let id = match &upload.game {
            Some(id) => id.clone(),
            None => {
                let count = self.games.values().filter(|g| g.owner == owner).count();
                if count >= self.limits.games {
                    return Err(no(
                        StatusCode::FORBIDDEN,
                        format!(
                            "{count} jeux publiés, {} au plus : en effacer un",
                            self.limits.games
                        ),
                    ));
                }
                let id = random_id(8).map_err(broken)?;
                let game = Game {
                    id: id.clone(),
                    owner: owner.to_owned(),
                    visibility,
                    key: new_key(visibility, &upload.sheet.title)?,
                    live: 0,
                    versions: Vec::new(),
                    approved: false,
                    hidden: false,
                    removed: None,
                    reports: Vec::new(),
                };
                self.games.insert(id.clone(), game);
                id
            }
        };
        self.change_visibility(&id, visibility, &upload.sheet.title)?;
        let keep = self.limits.versions.max(1);
        let game = self.games.get_mut(&id).ok_or_else(|| broken("jeu perdu"))?;
        let number = game.versions.last().map_or(1, |v| v.info.number + 1);
        // Une page publique relue ne change pas de contenu sans nouvelle relecture.
        let same = game.live().is_some_and(|v| {
            v.pak == upload.pak
                && v.image == image
                && v.sheet.title == upload.sheet.title
                && v.sheet.description == upload.sheet.description
        });
        game.approved &= same;
        game.versions.push(Version {
            info: VersionInfo {
                number,
                game_version: upload.game_version,
                created: now_unix(),
                bytes,
            },
            sheet: upload.sheet,
            engine: upload.engine,
            three_d: upload.three_d,
            pak: upload.pak,
            image,
            licences: upload.licences,
        });
        game.live = number;
        let old: Vec<Version> = game
            .versions
            .drain(..game.versions.len().saturating_sub(keep))
            .collect();
        self.save_game(&id)?;
        self.forget(&old);
        self.sweep();
        self.games
            .get(&id)
            .map(|game| self.describe(game))
            .ok_or_else(|| broken("jeu perdu"))
    }

    /// Un jeu qui change de visibilité change de lien : un lien privé déjà donné ne mène pas à un
    /// jeu devenu public, et l'inverse non plus.
    fn change_visibility(&mut self, id: &str, to: Visibility, title: &str) -> Result<(), Failure> {
        let Some(game) = self.games.get_mut(id) else {
            return Err(broken("jeu perdu"));
        };
        if game.visibility == to {
            return Ok(());
        }
        let was_private = game.visibility == Visibility::Private;
        if was_private != (to == Visibility::Private) {
            game.key = new_key(to, title)?;
        }
        game.visibility = to;
        game.approved = false;
        Ok(())
    }

    /// Jeu servi à l'adresse `kind`/`key`.
    fn served(&self, kind: &str, key: &str) -> Result<(&Game, &Version), Failure> {
        // Lien d'essai de la relecture : le jeu s'ouvre avant d'être accepté.
        if kind == "r" {
            let open = self.previews.get(key).filter(|(_, end)| *end > now_unix());
            let found = open
                .and_then(|(id, _)| self.games.get(id))
                .and_then(|g| g.live().map(|v| (g, v)));
            return found.ok_or_else(|| {
                no(
                    StatusCode::NOT_FOUND,
                    "Ce lien d'essai est fini. Le rouvrir depuis la page de relecture.",
                )
            });
        }
        let game = self
            .games
            .values()
            .find(|g| g.key == key && g.path().starts_with(&format!("{kind}/")))
            .ok_or_else(|| {
                no(
                    StatusCode::NOT_FOUND,
                    "Ce jeu n'existe pas ou n'existe plus.",
                )
            })?;
        if game.removed.is_some() {
            return Err(no(StatusCode::GONE, "Ce jeu a été retiré."));
        }
        if game.hidden {
            return Err(no(
                StatusCode::GONE,
                "Ce jeu a été signalé. Une personne va le regarder ; il n'est plus servi en \
                 attendant.",
            ));
        }
        if game.state() == "review" {
            return Err(no(
                StatusCode::NOT_FOUND,
                "Ce jeu attend d'être relu avant de devenir public.",
            ));
        }
        let version = game.live().ok_or_else(|| broken("version perdue"))?;
        Ok((game, version))
    }

    /// Lien d'essai du jeu `id`, valable une heure.
    fn preview(&mut self, id: &str) -> Result<String, Failure> {
        let now = now_unix();
        self.previews.retain(|_, (_, end)| *end > now);
        let token = random_id(16).map_err(broken)?;
        let link = format!("{}/r/{token}/", self.address);
        self.previews
            .insert(token, (id.to_owned(), now + PREVIEW_SECONDS));
        Ok(link)
    }

    /// Place prise par les jeux et par les envois commencés.
    fn stored(&self) -> u64 {
        files_of(&self.root.join("objets"))
            .iter()
            .filter_map(|path| std::fs::metadata(path).ok())
            .map(|m| m.len())
            .sum()
    }

    fn has_program(&self) -> bool {
        PROGRAMS
            .iter()
            .any(|(_, system, ext)| self.program(system, ext).is_file())
    }

    fn program(&self, system: &str, ext: &str) -> PathBuf {
        self.root
            .join("programmes")
            .join(system)
            .join(format!("jeu{ext}"))
    }
}

fn files_of(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| entries.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    value.strip_prefix("Bearer ").map(str::to_owned)
}

fn with<T>(data: &Shared, work: impl FnOnce(&mut Data) -> T) -> T {
    work(&mut data.lock().unwrap_or_else(PoisonError::into_inner))
}

fn reply(answer: Answer) -> Response {
    let (status, value) = match answer {
        Ok(value) => (StatusCode::OK, value),
        Err(failure) => failure,
    };
    typed(status, "application/json", value.to_string())
}

fn typed(status: StatusCode, kind: &'static str, body: impl Into<Body>) -> Response {
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
    ];
    (status, headers, body.into()).into_response()
}

/// Message lisible par un joueur, à la place d'un jeu.
fn notice(status: StatusCode, message: &str) -> Response {
    let html = format!(
        "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\"><meta name=\"viewport\" \
         content=\"width=device-width\"><meta name=\"robots\" content=\"noindex\"><title>\
         SimpleEngine</title><body style=\"font:18px system-ui;display:grid;place-items:center;\
         min-height:90vh;margin:1rem;background:#111418;color:#e8eaed\"><p>{}</p></body></html>",
        escape(message)
    );
    typed(status, "text/html; charset=utf-8", html)
}

fn refused(failure: &Failure) -> Response {
    notice(
        failure.0,
        failure.1["error"].as_str().unwrap_or("Erreur du service."),
    )
}

// ── Auteurs ─────────────────────────────────────────────────────────────────────────────

async fn open_account(State(s): State<Shared>) -> Response {
    reply(with(&s, |d| {
        let hour = now_unix() / 3600;
        if d.recent.0.0 != hour {
            d.recent.0 = (hour, 0);
        }
        if d.recent.0.1 >= d.limits.hourly_accounts {
            return Err(no(
                StatusCode::TOO_MANY_REQUESTS,
                "trop de comptes ouverts en ce moment, réessayer dans une heure",
            ));
        }
        d.recent.0.1 += 1;
        let key = random_id(32).map_err(broken)?;
        let account = Account {
            created: now_unix(),
            uploads: (0, 0),
            pending: BTreeSet::new(),
        };
        d.accounts.insert(sha256_hex(key.as_bytes()), account);
        d.save_accounts()?;
        Ok(json!({ "key": key }))
    }))
}

async fn close_account(State(s): State<Shared>, headers: HeaderMap) -> Response {
    reply(with(&s, |d| {
        let owner = d.account(&headers)?;
        let ids: Vec<String> = d
            .games
            .values()
            .filter(|g| g.owner == owner)
            .map(|g| g.id.clone())
            .collect();
        for id in &ids {
            if let Some(game) = d.games.remove(id) {
                d.save_game(id)?;
                d.forget(&game.versions);
            }
        }
        if let Some(account) = d.accounts.remove(&owner) {
            d.drop_pending(&account);
        }
        d.save_accounts()?;
        Ok(json!({ "erased": ids.len() }))
    }))
}

async fn put_object(
    State(s): State<Shared>,
    UrlPath(hash): UrlPath<String>,
    headers: HeaderMap,
    mut body: Body,
) -> Response {
    let ready = with(&s, |d| {
        let owner = d.account(&headers)?;
        if !is_hex(&hash, 64) {
            return Err(bad("empreinte de fichier illisible"));
        }
        let most = d.limits.game_bytes.max(MAX_IMAGE as u64);
        let announced: Option<u64> = headers
            .get(header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok()?.parse().ok());
        if announced.is_some_and(|size| size > most) {
            return Err(too_big(most));
        }
        let (today, daily) = (now_unix() / 86_400, d.limits.daily_uploads);
        if let Some(account) = d.accounts.get_mut(&owner) {
            if account.uploads.0 != today {
                account.uploads = (today, 0);
            }
            if account.uploads.1 >= daily {
                return Err(no(
                    StatusCode::TOO_MANY_REQUESTS,
                    format!("{daily} fichiers envoyés aujourd'hui, le maximum : réessayer demain"),
                ));
            }
            account.uploads.1 += 1;
            account.pending.insert(hash.clone());
        }
        d.save_accounts()?;
        let part = format!("{hash}.{}.part", random_id(4).map_err(broken)?);
        // La taille annoncée borne l'envoi : la place est gardée dès le début.
        let limit = announced.unwrap_or(most);
        if d.stored() + d.arriving + limit > d.limits.total_bytes {
            return Err(no(
                StatusCode::INSUFFICIENT_STORAGE,
                "le service est plein pour le moment : réessayer plus tard, ou exporter la page \
                 chez un autre hébergeur",
            ));
        }
        d.arriving += limit;
        let place = Arriving(s.clone(), limit);
        Ok((d.object(&part), d.object(&hash), place))
    });
    let (part, path, place) = match ready {
        Ok(ready) => ready,
        Err(failure) => {
            // Qui attend le feu vert (« Expect ») n'envoie rien : lire serait le lui donner.
            if !headers.contains_key(header::EXPECT) {
                drain(&mut body).await;
            }
            return reply(Err(failure));
        }
    };
    let received = receive(&mut body, &part, &hash, place.1).await;
    let result = received.and_then(|()| std::fs::rename(&part, &path).map_err(broken));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
        drain(&mut body).await;
    }
    reply(result.map(|()| json!({ "stored": hash })))
}

fn too_big(limit: u64) -> Failure {
    no(
        StatusCode::PAYLOAD_TOO_LARGE,
        format!("fichier de plus de {} Mo", limit >> 20),
    )
}

/// Lit et jette la suite d'un envoi refusé : fermer pendant que l'auteur envoie encore couperait la
/// connexion avant qu'il ait lu pourquoi (Windows). 64 Mo ou 10 s au plus.
async fn drain(body: &mut Body) {
    let mut left = 64 * 1024 * 1024_usize;
    let read = async {
        while let Some(Ok(data)) = next_data(body).await {
            left = left.saturating_sub(data.len());
            if left == 0 {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(10), read).await;
}

/// Morceau suivant d'un envoi.
async fn next_data(body: &mut Body) -> Option<Result<Bytes, axum::Error>> {
    loop {
        match std::future::poll_fn(|cx| Pin::new(&mut *body).poll_frame(cx)).await? {
            Ok(frame) => {
                if let Ok(data) = frame.into_data() {
                    return Some(Ok(data));
                }
            }
            Err(e) => return Some(Err(e)),
        }
    }
}

/// Place gardée pour un envoi, rendue à la fin, même si l'auteur coupe.
struct Arriving(Shared, u64);

impl Drop for Arriving {
    fn drop(&mut self) {
        with(&self.0, |d| d.arriving = d.arriving.saturating_sub(self.1));
    }
}

/// Écrit un envoi au fil de l'eau : sa taille et son empreinte sont vérifiées en route.
async fn receive(body: &mut Body, part: &Path, hash: &str, limit: u64) -> Result<(), Failure> {
    use sha2::Digest as _;
    if let Some(dir) = part.parent() {
        std::fs::create_dir_all(dir).map_err(broken)?;
    }
    let mut file = tokio::fs::File::create(part).await.map_err(broken)?;
    let (mut size, mut digest) = (0, sha2::Sha256::new());
    while let Some(data) = next_data(body).await {
        let data = data.map_err(|e| bad(format!("envoi coupé : {e}")))?;
        size += data.len() as u64;
        if size > limit {
            return Err(too_big(limit));
        }
        digest.update(&data);
        file.write_all(&data).await.map_err(broken)?;
    }
    file.flush().await.map_err(broken)?;
    let found = digest
        .finalize()
        .iter()
        .fold(String::new(), |mut text, byte| {
            use std::fmt::Write as _;
            let _ = write!(text, "{byte:02x}");
            text
        });
    if found == hash {
        Ok(())
    } else {
        Err(bad("fichier abîmé pendant l'envoi"))
    }
}

async fn publish(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> Response {
    reply(with(&s, |d| {
        let owner = d.account(&headers)?;
        let upload: Upload =
            serde_json::from_slice(&body).map_err(|e| bad(format!("demande illisible : {e}")))?;
        let used = [Some(upload.pak.clone()), upload.image.clone()];
        let published = d.publish(&owner, upload)?;
        if let Some(account) = d.accounts.get_mut(&owner) {
            account
                .pending
                .retain(|hash| !used.iter().flatten().any(|u| u == hash));
            d.save_accounts()?;
        }
        Ok(published)
    }))
}

async fn my_games(State(s): State<Shared>, headers: HeaderMap) -> Response {
    reply(with(&s, |d| {
        let owner = d.account(&headers)?;
        let mine = d.games.values().filter(|g| g.owner == owner);
        Ok(json!({ "games": mine.map(|g| d.describe(g)).collect::<Vec<_>>() }))
    }))
}

async fn roll_back(
    State(s): State<Shared>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    reply(with(&s, |d| {
        let owner = d.account(&headers)?;
        let body: Value = serde_json::from_slice(&body).map_err(|e| bad(e.to_string()))?;
        let game = d.owned(&id, &owner)?;
        let known: Vec<String> = game
            .versions
            .iter()
            .map(|v| v.info.number.to_string())
            .collect();
        let found = game
            .versions
            .iter()
            .map(|v| v.info.number)
            .find(|n| body["version"].as_u64() == Some(u64::from(*n)));
        let Some(number) = found else {
            return Err(no(
                StatusCode::NOT_FOUND,
                format!(
                    "version introuvable ; versions gardées : {}",
                    known.join(", ")
                ),
            ));
        };
        if game.live != number {
            game.live = number;
            game.approved = false;
        }
        d.save_game(&id)?;
        d.games
            .get(&id)
            .map(|g| d.describe(g))
            .ok_or_else(|| broken("jeu perdu"))
    }))
}

async fn visibility(
    State(s): State<Shared>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    #[derive(Deserialize)]
    struct Wanted {
        visibility: Visibility,
    }
    reply(with(&s, |d| {
        let owner = d.account(&headers)?;
        let wanted: Wanted = serde_json::from_slice(&body).map_err(|e| bad(e.to_string()))?;
        let title = d
            .owned(&id, &owner)?
            .live()
            .map_or(String::new(), |v| v.sheet.title.clone());
        d.change_visibility(&id, wanted.visibility, &title)?;
        d.save_game(&id)?;
        d.games
            .get(&id)
            .map(|g| d.describe(g))
            .ok_or_else(|| broken("jeu perdu"))
    }))
}

async fn delete(
    State(s): State<Shared>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    reply(with(&s, |d| {
        let owner = d.account(&headers)?;
        d.owned(&id, &owner)?;
        if let Some(game) = d.games.remove(&id) {
            d.save_game(&id)?;
            d.forget(&game.versions);
        }
        Ok(json!({ "erased": id }))
    }))
}

// ── Modération ──────────────────────────────────────────────────────────────────────────

async fn moderation(State(s): State<Shared>, headers: HeaderMap) -> Response {
    reply(with(&s, |d| {
        d.check_moderator(&headers)?;
        let waiting: Vec<String> = d
            .games
            .values()
            .filter(|g| g.hidden || g.state() == "review" || !g.reports.is_empty())
            .map(|g| g.id.clone())
            .collect();
        let mut games = Vec::new();
        for id in waiting {
            let preview = d.preview(&id)?;
            if let Some(game) = d.games.get(&id) {
                let mut value = d.describe(game);
                value["reports"] = json!(game.reports);
                value["description"] = json!(game.live().map(|v| &v.sheet.description));
                value["preview"] = json!(preview);
                games.push(value);
            }
        }
        Ok(json!({ "games": games }))
    }))
}

async fn moderate(
    State(s): State<Shared>,
    UrlPath(id): UrlPath<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    #[derive(Deserialize)]
    struct Decision {
        action: String,
        #[serde(default)]
        reason: String,
        /// Version essayée : une autre, envoyée entre-temps, n'est pas acceptée à sa place.
        version: Option<u32>,
    }
    reply(with(&s, |d| {
        d.check_moderator(&headers)?;
        let decision: Decision = serde_json::from_slice(&body).map_err(|e| bad(e.to_string()))?;
        // Le numéro du jeu, ou la fin de son lien.
        let game = d
            .games
            .values_mut()
            .find(|g| g.id == id || g.key == id)
            .ok_or_else(|| no(StatusCode::NOT_FOUND, format!("jeu « {id} » introuvable")))?;
        let id = game.id.clone();
        match decision.action.as_str() {
            "approve" if decision.version.is_some_and(|v| v != game.live) => {
                return Err(no(
                    StatusCode::CONFLICT,
                    "l'auteur a changé de version depuis : recharger la page et l'essayer",
                ));
            }
            "approve" => {
                game.approved = true;
                game.hidden = false;
                game.removed = None;
                game.reports.clear();
            }
            "remove" if decision.reason.trim().is_empty() => {
                return Err(bad("un retrait dit pourquoi : « reason »"));
            }
            "remove" => game.removed = Some(decision.reason.trim().to_owned()),
            other => {
                return Err(bad(format!(
                    "action « {other} » inconnue ; actions : approve, remove"
                )));
            }
        }
        d.save_game(&id)?;
        d.games
            .get(&id)
            .map(|g| d.describe(g))
            .ok_or_else(|| broken("jeu perdu"))
    }))
}

async fn report(
    State(s): State<Shared>,
    UrlPath((kind, key)): UrlPath<(String, String)>,
    axum::extract::ConnectInfo(from): axum::extract::ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    #[derive(Deserialize)]
    struct Told {
        reason: String,
        #[serde(default)]
        text: String,
    }
    // Derrière un proxy de cette machine, l'adresse du joueur est la dernière qu'il ajoute.
    let who = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .filter(|_| from.ip().is_loopback())
        .and_then(|v| v.rsplit(',').next())
        .map_or_else(|| from.ip().to_string(), |v| v.trim().to_owned());
    reply(with(&s, |d| {
        let told: Told = serde_json::from_slice(&body).map_err(|e| bad(e.to_string()))?;
        if !REASONS.contains(&told.reason.as_str()) || told.text.chars().count() > 1000 {
            return Err(bad(format!(
                "motif inconnu ou texte trop long ; motifs : {}",
                REASONS.join(", ")
            )));
        }
        let id = d.served(&kind, &key)?.0.id.clone();
        let (minute, day) = (now_unix() / 60, now_unix() / 86_400);
        if d.recent.1.0 != minute {
            d.recent.1 = (minute, 0);
        }
        d.recent.1.1 += 1;
        if d.recent.1.1 > MAX_REPORTS_MINUTE {
            return Err(no(
                StatusCode::TOO_MANY_REQUESTS,
                "réessayer dans une minute",
            ));
        }
        if d.reporters.0 != day {
            d.reporters = (day, random_id(16).map_err(broken)?, BTreeSet::new());
        }
        let mark = sha256_hex(format!("{}{who}{id}", d.reporters.1).as_bytes());
        // Une personne compte une fois par jour ; elle reçoit la même réponse.
        if !d.reporters.2.insert(mark) {
            return Ok(json!({ "received": true }));
        }
        let limit = d.limits.reports_to_hide.max(1);
        if let Some(game) = d.games.get_mut(&id) {
            if game.reports.len() < MAX_REPORTS {
                game.reports.push(Report {
                    time: now_unix(),
                    reason: told.reason,
                    text: told.text,
                });
            }
            game.hidden |= game.reports.len() >= limit;
        }
        d.save_game(&id)?;
        Ok(json!({ "received": true }))
    }))
}

// ── Joueurs ─────────────────────────────────────────────────────────────────────────────

/// Ce que contient une réponse, préparé sous le verrou puis envoyé sans lui.
enum Content {
    Text(&'static str, String),
    File(&'static str, PathBuf),
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript",
        "css" => "text/css",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" => "image/jpeg",
        "txt" => "text/plain; charset=utf-8",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn page_file(d: &Data, kind: &str, key: &str, name: &str) -> Result<Content, Failure> {
    let (game, version) = d.served(kind, key)?;
    let address = format!("{}/{}/", d.address, game.path());
    let engine = d
        .engines
        .get(&version.engine)
        .ok_or_else(|| broken("moteur de ce jeu absent du service"))?;
    let engine_url = format!("../../moteurs/{}/", version.engine);
    // Le retrait d'un jeu et la relecture portent sur le service : lui seul reçoit les
    // signalements.
    let page = Page {
        engine,
        sheet: &PageSheet {
            visibility: game.visibility,
            ..version.sheet.clone()
        },
        game: &game.id,
        version: &version.info.game_version,
        pak_bytes: version.info.bytes,
        three_d: version.three_d,
        image: version.image.as_ref().map(|(_, ext)| ext.as_str()),
        engine_url: &engine_url,
        address: Some(&address),
        report: (kind != "r").then_some("./signaler"),
        download: (version.sheet.download && d.has_program()).then_some("./telecharger"),
    };
    let text = |text: Result<String, PublishError>| {
        text.map(|t| Content::Text(content_type(name), t))
            .map_err(broken)
    };
    let image = version
        .image
        .as_ref()
        .filter(|(_, ext)| name == format!("image.{ext}"));
    match name {
        "" | "index.html" => page
            .index()
            .map(|t| Content::Text(content_type("a.html"), t))
            .map_err(broken),
        "cadre.html" => text(page.frame()),
        "jeu.json" => text(page.info()),
        "qr.svg" => text(Ok(qr_svg(&address))),
        se_build::LICENCES_FILE => text(Ok(version.licences.clone())),
        PAK_FILE => Ok(Content::File(content_type(name), d.object(&version.pak))),
        _ if PAGE_FILES.contains(&name) => {
            Ok(Content::File(content_type(name), engine.dir().join(name)))
        }
        _ => match image {
            Some((hash, _)) => Ok(Content::File(content_type(name), d.object(hash))),
            None => Err(no(StatusCode::NOT_FOUND, "Fichier introuvable.")),
        },
    }
}

/// Envoie un contenu ; rien ne repart si le navigateur l'a déjà.
async fn send(content: Content, headers: &HeaderMap, cache: &'static str) -> Response {
    let (kind, tag, body) = match content {
        Content::Text(kind, text) => {
            let tag = sha256_hex(text.as_bytes());
            (kind, tag, Ok(text))
        }
        Content::File(kind, path) => {
            let Ok(info) = tokio::fs::metadata(&path).await else {
                return notice(StatusCode::NOT_FOUND, "Fichier introuvable.");
            };
            let modified = info
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |t| t.as_nanos());
            let name = format!("{} {} {modified}", path.display(), info.len());
            (kind, sha256_hex(name.as_bytes()), Err((path, info.len())))
        }
    };
    let tag = format!("\"{}\"", &tag[..32]);
    let known = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains(&tag));
    let mut response = if known {
        StatusCode::NOT_MODIFIED.into_response()
    } else {
        match body {
            Ok(text) => typed(StatusCode::OK, kind, text),
            Err((path, size)) => {
                let Ok(file) = tokio::fs::File::open(&path).await else {
                    return notice(StatusCode::NOT_FOUND, "Fichier introuvable.");
                };
                let stream = tokio_util::io::ReaderStream::with_capacity(file, 1 << 16);
                let mut response = typed(StatusCode::OK, kind, Body::from_stream(stream));
                response
                    .headers_mut()
                    .insert(header::CONTENT_LENGTH, HeaderValue::from(size));
                response
            }
        }
    };
    let out = response.headers_mut();
    out.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if let Ok(tag) = HeaderValue::from_str(&tag) {
        out.insert(header::ETAG, tag);
    }
    response
}

async fn serve(
    State(s): State<Shared>,
    UrlPath((kind, key, name)): UrlPath<(String, String, String)>,
    headers: HeaderMap,
) -> Response {
    if name == "telecharger" {
        return download(&s, &kind, &key, &headers).await;
    }
    match with(&s, |d| page_file(d, &kind, &key, &name)) {
        Ok(content) => send(content, &headers, "no-cache").await,
        Err(failure) => refused(&failure),
    }
}

async fn serve_page(
    State(s): State<Shared>,
    UrlPath((kind, key)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    match with(&s, |d| page_file(d, &kind, &key, "")) {
        Ok(content) => send(content, &headers, "no-cache").await,
        Err(failure) => refused(&failure),
    }
}

/// Un lien recopié sans son « / » final mène quand même au jeu.
async fn add_slash(UrlPath((kind, key)): UrlPath<(String, String)>) -> Response {
    // Les deux morceaux viennent de l'adresse : seuls les caractères d'un lien sont repris.
    let plain = |t: &str| t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !plain(&kind) || !plain(&key) {
        return notice(StatusCode::NOT_FOUND, "Page introuvable.");
    }
    axum::response::Redirect::permanent(&format!("/{kind}/{key}/")).into_response()
}

/// Le navigateur dit qu'il décompresse le brotli.
fn reads_brotli(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::ACCEPT_ENCODING)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .any(|one| {
            let mut parts = one.split(';').map(str::trim);
            parts.next() == Some("br") && !parts.any(|q| matches!(q, "q=0" | "q=0.0"))
        })
}

async fn engine_file(
    State(s): State<Shared>,
    UrlPath((id, name)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    let known = RUN_FILES.iter().any(|(file, _)| *file == name);
    let dir = with(&s, |d| d.engines.get(&id).map(|e| e.dir().to_path_buf()));
    match dir.filter(|_| known) {
        // Un moteur est nommé par son contenu : il ne change jamais.
        Some(dir) => {
            let light = dir.join(LIGHTER.1);
            let two = name == LIGHTER.0 && light.is_file();
            let brotli = two && reads_brotli(&headers);
            let path = if brotli { light } else { dir.join(&name) };
            let content = Content::File(content_type(&name), path);
            let mut answer = send(content, &headers, "public, max-age=31536000, immutable").await;
            if two {
                let vary = HeaderValue::from_static("accept-encoding");
                answer.headers_mut().insert(header::VARY, vary);
            }
            if brotli {
                let kind = HeaderValue::from_static("br");
                answer.headers_mut().insert(header::CONTENT_ENCODING, kind);
            }
            answer
        }
        None => notice(StatusCode::NOT_FOUND, "Fichier introuvable."),
    }
}

/// Jeu à télécharger pour l'ordinateur du joueur : le programme vient du service, jamais de
/// l'auteur.
async fn download(s: &Shared, kind: &str, key: &str, headers: &HeaderMap) -> Response {
    let agent = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let linux = agent.contains("Linux") && !agent.contains("Android");
    let job = with(s, |d| {
        let (_, version) = d.served(kind, key)?;
        if !version.sheet.download {
            return Err(no(
                StatusCode::NOT_FOUND,
                "Ce jeu se joue seulement dans sa page.",
            ));
        }
        let mut systems = PROGRAMS;
        if linux {
            systems.reverse();
        }
        let (platform, system, ext) = systems
            .into_iter()
            .find(|(_, system, ext)| d.program(system, ext).is_file())
            .ok_or_else(|| no(StatusCode::NOT_FOUND, "Pas de version à télécharger."))?;
        let name = slug(&version.sheet.title);
        Ok(Bundle {
            zip: d.archive(&version.pak, system),
            program: d.program(system, ext),
            program_name: format!("{name}{ext}"),
            pak: d.object(&version.pak),
            licences: version.licences.clone(),
            platform,
            name,
        })
    });
    let job = match job {
        Ok(job) => job,
        Err(failure) => return refused(&failure),
    };
    let name = job.name.clone();
    let made = tokio::task::spawn_blocking(move || job.make().map(|()| job.zip)).await;
    match made {
        Ok(Ok(zip)) => {
            let mut response =
                send(Content::File("application/zip", zip), headers, "no-cache").await;
            if let Ok(value) =
                HeaderValue::from_str(&format!("attachment; filename=\"{name}.zip\""))
            {
                response
                    .headers_mut()
                    .insert(header::CONTENT_DISPOSITION, value);
            }
            response
        }
        Ok(Err(e)) => refused(&broken(e)),
        Err(e) => refused(&broken(e)),
    }
}

struct Bundle {
    zip: PathBuf,
    program: PathBuf,
    program_name: String,
    pak: PathBuf,
    licences: String,
    platform: DistPlatform,
    name: String,
}

impl Bundle {
    fn make(&self) -> Result<(), PublishError> {
        if self.zip.is_file() {
            return Ok(());
        }
        let program = Program::Game {
            platform: self.platform,
            steam: false,
        };
        let licences = format!(
            "{}\n{}",
            self.licences,
            se_build::third_party_text(program)?
        );
        if let Some(dir) = self.zip.parent() {
            std::fs::create_dir_all(dir).map_err(|e| PublishError::file(dir, e))?;
        }
        let part = self.zip.with_extension(format!("{}.part", random_id(4)?));
        let written = self.write_zip(&part, &licences);
        let done = written.and_then(|()| {
            std::fs::rename(&part, &self.zip).map_err(|e| PublishError::file(&self.zip, e))
        });
        if done.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        done
    }

    fn write_zip(&self, part: &Path, licences: &str) -> Result<(), PublishError> {
        let fail = |e: &dyn std::fmt::Display| PublishError::file(part, e);
        let file = std::fs::File::create(part).map_err(|e| fail(&e))?;
        let mut zip = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        let files = [
            // Le programme se compresse, pas l'archive du jeu, qui l'est déjà.
            (
                &self.program,
                &self.program_name,
                options.unix_permissions(0o755),
            ),
            (
                &self.pak,
                &se_build::DIST_PAK_NAME.to_owned(),
                options.compression_method(zip::CompressionMethod::Stored),
            ),
        ];
        for (from, name, options) in files {
            zip.start_file(format!("{}/{name}", self.name), options)
                .map_err(|e| fail(&e))?;
            let mut from_file =
                std::fs::File::open(from).map_err(|e| PublishError::file(from, e))?;
            std::io::copy(&mut from_file, &mut zip).map_err(|e| fail(&e))?;
        }
        zip.start_file(
            format!("{}/{}", self.name, se_build::LICENCES_FILE),
            options,
        )
        .map_err(|e| fail(&e))?;
        zip.write_all(licences.as_bytes()).map_err(|e| fail(&e))?;
        zip.finish().map(|_| ()).map_err(|e| fail(&e))
    }
}

/// Jeux publics relus.
async fn list(State(s): State<Shared>) -> Response {
    reply(with(&s, |d| {
        let open = d
            .games
            .values()
            .filter(|g| g.visibility == Visibility::Public && g.state() == "online");
        let games: Vec<Value> = open
            .filter_map(|g| g.live().map(|v| (g, v)))
            .map(|(g, v)| {
                let link = format!("{}/{}/", d.address, g.path());
                json!({
                    "title": v.sheet.title,
                    "description": v.sheet.description,
                    "age": v.sheet.age,
                    "image": v.image.as_ref().map(|(_, ext)| format!("{link}image.{ext}")),
                    "link": link,
                })
            })
            .collect();
        Ok(json!({ "games": games }))
    }))
}

/// Page du service, sans rien d'un autre site ; ses scripts et styles sont dans la page.
fn own_page(html: String) -> Response {
    let mut response = typed(StatusCode::OK, "text/html; charset=utf-8", html);
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; \
             img-src data:; connect-src 'self'; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'none'",
        ),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

/// Jeux publics relus, pour une personne.
async fn home(State(s): State<Shared>) -> Response {
    let games = with(&s, |d| {
        d.games
            .values()
            .filter(|g| g.visibility == Visibility::Public && g.state() == "online")
            .filter_map(|g| g.live().map(|v| (g, v)))
            .map(|(g, v)| {
                format!(
                    "<article><h2><a href=\"/{}/\">{}</a></h2><p>{}</p></article>",
                    escape(&g.path()),
                    escape(&v.sheet.title),
                    escape(&v.sheet.description)
                )
            })
            .collect::<String>()
    });
    let games = if games.is_empty() {
        "<p class=\"doux\">Aucun jeu public pour l'instant.</p>".to_owned()
    } else {
        games
    };
    own_page(include_str!("../pages/accueil.html").replace("{{JEUX}}", &games))
}

fn routes(data: Shared) -> Router {
    Router::new()
        .route("/", get(home))
        .route(
            "/regles",
            get(|| async { own_page(include_str!("../pages/regles.html").to_owned()) }),
        )
        .route(
            "/relecture",
            get(|| async { own_page(include_str!("../pages/relecture.html").to_owned()) }),
        )
        .route("/v1/comptes", post(open_account).delete(close_account))
        .route(
            "/v1/objets/{hash}",
            put(put_object).layer(DefaultBodyLimit::disable()),
        )
        .route("/v1/jeux", get(my_games).post(publish))
        .route("/v1/jeux/{id}", axum::routing::delete(delete))
        .route("/v1/jeux/{id}/version", post(roll_back))
        .route("/v1/jeux/{id}/visibilite", post(visibility))
        .route("/v1/moderation", get(moderation))
        .route("/v1/moderation/{id}", post(moderate))
        .route("/v1/public", get(list))
        .route("/moteurs/{id}/{name}", get(engine_file))
        .route("/{kind}/{key}", get(add_slash))
        .route("/{kind}/{key}/", get(serve_page))
        .route("/{kind}/{key}/signaler", post(report))
        .route("/{kind}/{key}/{name}", get(serve))
        .layer(DefaultBodyLimit::max(8 * 1024 * 1024))
        .with_state(data)
}

/// Service en marche ; il s'arrête quand il est lâché.
pub struct PublishServer {
    addr: SocketAddr,
    data: Shared,
    shutdown: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl PublishServer {
    /// Ouvre le service rangé dans `root` et écoute sur `bind`. `address` : adresse publique
    /// écrite dans les liens ; absente, celle de `bind`.
    ///
    /// # Errors
    /// Données illisibles ou adresse déjà prise.
    pub fn start(
        root: &Path,
        bind: SocketAddr,
        address: Option<&str>,
    ) -> Result<Self, PublishError> {
        let fail = |e: &dyn std::fmt::Display| PublishError::Service {
            url: bind.to_string(),
            reason: e.to_string(),
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("se_publish")
            .enable_all()
            .build()
            .map_err(|e| fail(&e))?;
        let listener = runtime
            .block_on(tokio::net::TcpListener::bind(bind))
            .map_err(|e| fail(&e))?;
        let addr = listener.local_addr().map_err(|e| fail(&e))?;
        let address = address.map_or_else(|| format!("http://{addr}"), str::to_owned);
        let data = Arc::new(Mutex::new(Data::open(root, &address)?));
        let app = routes(data.clone()).into_make_service_with_connect_info::<SocketAddr>();
        let (shutdown, stop) = oneshot::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("se_publish".into())
            .spawn(move || {
                runtime.block_on(async move {
                    tokio::select! {
                        _ = async { axum::serve(listener, app).await } => {}
                        _ = stop => {}
                    }
                });
            })
            .map_err(|e| fail(&e))?;
        Ok(Self {
            addr,
            data,
            shutdown: Some(shutdown),
            thread: Some(thread),
        })
    }

    /// Ajoute un moteur pour navigateur et, s'il est donné, le jeu à télécharger pour ce
    /// système.
    ///
    /// # Errors
    /// Copie impossible.
    pub fn install(&self, engine: &Engine, program: Option<&Path>) -> Result<(), PublishError> {
        let root = with(&self.data, |d| d.root.clone());
        install(&root, engine, program)?;
        with(&self.data, Data::find_engines);
        Ok(())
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

impl Drop for PublishServer {
    fn drop(&mut self) {
        if let Some(stop) = self.shutdown.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Range `engine` et `program` dans le service `root`.
///
/// # Errors
/// Copie impossible.
pub fn install(root: &Path, engine: &Engine, program: Option<&Path>) -> Result<(), PublishError> {
    let copy = |from: &Path, to: &Path| {
        let dir = to.parent().unwrap_or(root);
        std::fs::create_dir_all(dir).map_err(|e| PublishError::file(dir, e))?;
        std::fs::copy(from, to)
            .map(|_| ())
            .map_err(|e| PublishError::file(to, e))
    };
    let dir = root.join("moteurs").join(engine.id());
    if Engine::open(&dir).is_err() {
        for from in files_of(engine.dir()) {
            if let Some(name) = from.file_name().filter(|_| from.is_file()) {
                copy(&from, &dir.join(name))?;
            }
        }
    }
    let here = if cfg!(windows) {
        &PROGRAMS[0]
    } else {
        &PROGRAMS[1]
    };
    if let Some(program) = program {
        let to = root
            .join("programmes")
            .join(here.1)
            .join(format!("jeu{}", here.2));
        copy(program, &to)?;
    }
    Ok(())
}

/// Donne une nouvelle clé de modération au service `root`. Elle n'est montrée qu'une fois.
///
/// # Errors
/// Disque plein.
pub fn new_moderator(root: &Path) -> Result<String, PublishError> {
    let key = random_id(32)?;
    write(&root.join("moderation.json"), &sha256_hex(key.as_bytes()))?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_reads_like_the_title() {
        assert_eq!(slug("Été à la Forêt !"), "ete-a-la-foret");
        assert_eq!(slug("日本"), "jeu");
        assert!(slug(&"long titre ".repeat(20)).len() <= 40);
    }
}
