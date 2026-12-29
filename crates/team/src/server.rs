//! Serveur HTTPS : panneau web et interface `/v1`.
//!
//! Il ne décide de rien : chaque demande devient un appel à [`Team`], qui vérifie les droits.
//! Le panneau garde sa session dans un cookie illisible par ses scripts ; l'éditeur envoie la
//! sienne dans `Authorization: Bearer`.

mod showcase;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Extension, Path as UrlPath, Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, oneshot};

use crate::config::TeamConfig;
use crate::live::{Enter, Lines};
use crate::roles::{Permission, Role};
use crate::share::{CHUNK, Commit};
use crate::store::{AiAccess, Member};
use crate::team::{Caller, NEED_CODE, NewProject, SettingsChange, SignIn, SignedIn, Team};
use crate::tls::{ACME_ALPN, Certificates, server_config};
use crate::work::Target;
use crate::{ACTOR_HEADER, API_VERSION, TeamError};

/// Taille maximale d'une demande, hors envoi d'une sauvegarde.
const SMALL_BODY: usize = 256 << 10;
/// Liste des fichiers d'un gros projet.
const BIG_LIST: usize = 64 << 20;

/// Le préfixe `__Host-` interdit au navigateur de l'accepter d'un autre site ou en clair.
const COOKIE: &str = "__Host-se-equipe";
/// En-tête du panneau : un autre site ne peut pas l'envoyer, donc pas agir à la place de
/// quelqu'un.
const PANEL_HEADER: &str = "x-se-panneau";
const MAX_CONNECTIONS: usize = 1024;
const MAX_PER_IP: usize = 64;
/// Taille maximale d'une sauvegarde envoyée au panneau d'installation.
const MAX_RESTORE: u64 = 64 << 30;
/// Posée par le service système quand la mise à jour automatique est installée.
const UPDATER_ENV: &str = "SE_TEAM_MISE_A_JOUR";
const RELEASES: &str = "https://api.github.com/repos/ThomasGJack/SimpleEngine/releases/latest";

#[derive(Clone)]
struct App {
    team: Arc<Team>,
    certs: Arc<Certificates>,
    config: Arc<TeamConfig>,
    /// Les mots de passe coûtent 19 Mio chacun : pas plus de deux à la fois.
    hashing: Arc<Semaphore>,
    /// Client navigateur des démos.
    web_client: Arc<std::path::PathBuf>,
    /// Places des joueurs de démos.
    tunnels: Arc<Semaphore>,
}

type Reply = Result<Response, Failure>;

struct Failure(TeamError);

impl From<TeamError> for Failure {
    fn from(e: TeamError) -> Self {
        Self(e)
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let status = match &self.0 {
            TeamError::Invalid(_) => StatusCode::BAD_REQUEST,
            TeamError::SignedOut(_) => StatusCode::UNAUTHORIZED,
            TeamError::Forbidden(_) => StatusCode::FORBIDDEN,
            TeamError::NotFound(_) => StatusCode::NOT_FOUND,
            TeamError::Conflict(_) => StatusCode::CONFLICT,
            TeamError::TooMany { .. } => StatusCode::TOO_MANY_REQUESTS,
            TeamError::File { .. } => StatusCode::INTERNAL_SERVER_ERROR,
            TeamError::Network(_) | TeamError::WrongServer { .. } => StatusCode::BAD_GATEWAY,
        };
        let mut body = json!({ "error": self.0.to_string() });
        match &self.0 {
            TeamError::SignedOut(m) if m == NEED_CODE => body["need_code"] = json!(true),
            TeamError::TooMany { seconds } => body["seconds"] = json!(seconds),
            TeamError::File { .. } => eprintln!("erreur : {}", self.0),
            _ => {}
        }
        (status, Json(body)).into_response()
    }
}

/// Adresse de la personne connectée.
#[derive(Clone, Copy)]
struct Peer(IpAddr);

/// La demande vient du panneau, où une personne s'est connectée.
#[derive(Clone, Copy)]
struct Panel(bool);

/// Lance `f` hors du réseau : les données sont sur le disque.
async fn run<T: Send + 'static>(
    app: &App,
    f: impl FnOnce(&Team) -> Result<T, TeamError> + Send + 'static,
) -> Result<T, Failure> {
    let team = app.team.clone();
    tokio::task::spawn_blocking(move || f(&team))
        .await
        .map_err(|e| Failure(TeamError::Network(format!("demande interrompue : {e}"))))?
        .map_err(Failure)
}

/// Comme [`run`], pour ce qui calcule une empreinte de mot de passe.
async fn run_hash<T: Send + 'static>(
    app: &App,
    f: impl FnOnce(&Team) -> Result<T, TeamError> + Send + 'static,
) -> Result<T, Failure> {
    let _turn = app
        .hashing
        .acquire()
        .await
        .map_err(|e| Failure(TeamError::Network(e.to_string())))?;
    run(app, f).await
}

/// Jeton de la demande, et `true` s'il vient du cookie du panneau.
fn token_of(headers: &HeaderMap) -> Option<(String, bool)> {
    if let Some(bearer) = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
    {
        return Some((bearer.to_owned(), false));
    }
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
        .map(|t| (t.to_owned(), true))
}

/// Identifie la demande ; tout ce qui passe ici a un [`Caller`].
async fn signed_in(State(app): State<App>, mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    let Some((token, cookie)) = token_of(headers) else {
        return Failure(TeamError::SignedOut("se connecter d'abord".to_owned())).into_response();
    };
    if cookie && request.method() != Method::GET && !headers.contains_key(PANEL_HEADER) {
        return Failure(TeamError::Forbidden(
            "demande refusée : elle ne vient pas du panneau".to_owned(),
        ))
        .into_response();
    }
    let ai = headers.contains_key(ACTOR_HEADER);
    match app.team.caller(&token, ai) {
        Ok(who) => {
            request.extensions_mut().insert(who);
            request.extensions_mut().insert(Panel(cookie));
            next.run(request).await
        }
        Err(e) => Failure(e).into_response(),
    }
}

/// Lit d'avance le corps d'une petite demande. Une demande refusée sans lire son corps fait
/// fermer la connexion, et la suivante, envoyée dessus au même moment, serait perdue. Pour un
/// gros envoi, la réponse annonce cette fermeture, et part une fois l'envoi lu.
async fn whole_body(request: Request, next: Next) -> Response {
    let length = request
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse::<usize>().ok());
    let (parts, body) = request.into_parts();
    let empty =
        length.is_none_or(|n| n == 0) && !parts.headers.contains_key(header::TRANSFER_ENCODING);
    if empty {
        return next.run(Request::from_parts(parts, body)).await;
    }
    if length.is_some_and(|n| n <= SMALL_BODY) {
        let read = axum::body::to_bytes(body, SMALL_BODY);
        return match tokio::time::timeout(Duration::from_secs(30), read).await {
            Ok(Ok(bytes)) => next.run(Request::from_parts(parts, bytes.into())).await,
            _ => (StatusCode::REQUEST_TIMEOUT, [(header::CONNECTION, "close")]).into_response(),
        };
    }
    // Qui attend le feu vert (« Expect ») n'envoie rien : lire serait le lui donner.
    let waits = parts.headers.contains_key(header::EXPECT);
    let body = SharedBody(Arc::new(Mutex::new(body)));
    let shared = Body::new(body.clone());
    let mut response = next.run(Request::from_parts(parts, shared)).await;
    if !response.status().is_success() {
        if !waits {
            drain(body).await;
        }
        response
            .headers_mut()
            .insert(header::CONNECTION, HeaderValue::from_static("close"));
    }
    response
}

/// Corps d'une demande, encore lisible après la réponse.
#[derive(Clone)]
struct SharedBody(Arc<Mutex<Body>>);

impl axum::body::HttpBody for SharedBody {
    type Data = axum::body::Bytes;
    type Error = axum::Error;

    fn poll_frame(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        let mut body = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Pin::new(&mut *body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        let body = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        body.is_end_stream()
    }

    fn size_hint(&self) -> hyper::body::SizeHint {
        let body = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        body.size_hint()
    }
}

/// Lit et jette la suite d'un envoi refusé : fermer pendant que l'auteur envoie encore couperait la
/// connexion avant qu'il ait lu pourquoi (Windows). 64 Mo ou 10 s au plus.
async fn drain(mut body: SharedBody) {
    use axum::body::HttpBody;
    let mut left = BIG_LIST;
    let read = async {
        while let Some(Ok(frame)) =
            std::future::poll_fn(|cx| Pin::new(&mut body).poll_frame(cx)).await
        {
            left = left.saturating_sub(frame.data_ref().map_or(0, |d| d.len()));
            if left == 0 {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs(10), read).await;
}

/// En-têtes de sécurité de toutes les réponses.
async fn harden(State(app): State<App>, request: Request, next: Next) -> Response {
    let api = request.uri().path().starts_with("/v1/");
    let demo = request.uri().path().starts_with("/demo/");
    let mut response = next.run(request).await;
    let h = response.headers_mut();
    let mut set = |name: header::HeaderName, value: &'static str| {
        h.insert(name, HeaderValue::from_static(value));
    };
    set(
        header::CONTENT_SECURITY_POLICY,
        if demo {
            // Le jeu est du WebAssembly ; la capture d'un bug est montrée avant l'envoi.
            "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'; \
             font-src 'self'; img-src 'self' data: blob:; media-src 'self' blob:; \
             connect-src 'self'; form-action 'none'; base-uri 'none'; frame-ancestors 'none'"
        } else {
            "default-src 'none'; script-src 'self'; style-src 'self'; font-src 'self'; \
             img-src 'self' data:; media-src 'self'; connect-src 'self'; form-action 'self'; \
             base-uri 'none'; frame-ancestors 'none'"
        },
    );
    if demo {
        // Un lien de démo se donne, il ne se trouve pas dans un moteur de recherche.
        set(header::HeaderName::from_static("x-robots-tag"), "noindex");
    }
    set(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    set(header::REFERRER_POLICY, "no-referrer");
    if !h.contains_key(header::CACHE_CONTROL) {
        let keep = if api { "no-store" } else { "no-cache" };
        h.insert(header::CACHE_CONTROL, HeaderValue::from_static(keep));
    }
    // Seulement avec un certificat public : sinon le navigateur interdirait l'accès.
    if app.certs.has_public() {
        h.insert(
            header::STRICT_TRANSPORT_SECURITY,
            HeaderValue::from_static("max-age=2592000"),
        );
    }
    response
}

fn done() -> Reply {
    Ok(Json(json!({ "ok": true })).into_response())
}

fn reply(v: Value) -> Reply {
    Ok(Json(v).into_response())
}

/// Réponse d'une connexion : cookie pour le panneau, jeton pour l'éditeur.
fn session_reply(headers: &HeaderMap, s: &SignedIn) -> Reply {
    if !headers.contains_key(PANEL_HEADER) {
        return reply(json!({ "token": s.token, "name": s.name }));
    }
    let cookie = format!(
        "{COOKIE}={}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=2592000",
        s.token
    );
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(json!({ "name": s.name })),
    )
        .into_response())
}

fn router(app: App) -> Router {
    let private = Router::new()
        .route("/me", get(me))
        .route("/me/password", post(password))
        .route("/me/ai", post(ai_access))
        .route("/me/totp", post(totp_begin))
        .route("/me/totp/confirm", post(totp_confirm))
        .route("/me/totp/remove", post(totp_remove))
        .route("/session", delete(sign_out))
        .route("/accounts", get(accounts).post(create_account))
        .route(
            "/accounts/{account}",
            axum::routing::patch(set_account).delete(delete_account),
        )
        .route("/accounts/{account}/invitation", post(invite_again))
        .route("/roles", get(roles).post(create_role))
        .route("/roles/{id}", put(put_role).delete(delete_role))
        .route("/projects", get(projects).post(create_project))
        .route(
            "/projects/{id}",
            get(project).patch(update_project).delete(delete_project),
        )
        .route("/projects/{id}/can", get(can))
        .route("/projects/{id}/journal", get(project_journal))
        .route("/projects/{id}/state", get(project_state))
        .route("/projects/{id}/files", get(project_files))
        .route(
            "/projects/{id}/versions",
            get(versions)
                .post(commit)
                .layer(DefaultBodyLimit::max(BIG_LIST)),
        )
        .route("/projects/{id}/versions/{n}/label", post(name_version))
        .route("/projects/{id}/restore", post(restore_version))
        .route("/projects/{id}/live", get(live))
        .route(
            "/projects/{id}/live/scene",
            post(live_scene).layer(DefaultBodyLimit::max(BIG_LIST)),
        )
        .route(
            "/projects/{id}/live/edit",
            post(live_edit).layer(DefaultBodyLimit::max(BIG_LIST)),
        )
        .route("/projects/{id}/live/select", post(live_select))
        .route("/projects/{id}/live/save", post(live_save))
        .route("/projects/{id}/live/leave", post(live_leave))
        .route("/projects/{id}/work", get(work))
        .route("/projects/{id}/work/hold", post(work_hold))
        .route("/projects/{id}/work/free", post(work_free))
        .route("/projects/{id}/work/ask", post(work_ask))
        .route("/projects/{id}/work/answer", post(work_answer))
        .route("/projects/{id}/work/note", post(work_note))
        .route("/projects/{id}/trials", get(trials).post(start_trial))
        .route("/projects/{id}/trials/{n}", get(trial).delete(stop_trial))
        .route("/projects/{id}/trials/{n}/restart", post(restart_trial))
        .merge(showcase::private())
        .route("/projects/{id}/objects/{hash}", get(object))
        .route("/projects/{id}/objects", post(objects))
        .route(
            "/projects/{id}/uploads",
            post(uploads).layer(DefaultBodyLimit::max(BIG_LIST)),
        )
        .route(
            "/projects/{id}/uploads/{key}",
            put(receive).layer(DefaultBodyLimit::max(CHUNK)),
        )
        .route(
            "/projects/{id}/lot",
            post(receive_lot).layer(DefaultBodyLimit::max(CHUNK + (64 << 10))),
        )
        .route("/projects/{id}/archive", post(archive))
        .route(
            "/projects/{id}/check",
            post(check_names).layer(DefaultBodyLimit::max(BIG_LIST)),
        )
        .route(
            "/projects/{id}/members/{account}",
            put(set_member).delete(remove_member),
        )
        .route("/journal", get(journal))
        .route("/server", get(server_info).patch(settings))
        .route("/server/release", get(latest_release))
        .route("/server/update", post(update))
        .route("/backups", get(backups).post(make_backup))
        .route("/backups/{name}", get(download_backup))
        .route("/backups/{name}/restore", post(restore))
        .layer(axum::middleware::from_fn_with_state(app.clone(), signed_in));
    let public = Router::new()
        .route("/info", get(info))
        .route("/setup/check", post(setup_check))
        .route("/setup", post(setup))
        .route(
            "/setup/restore",
            post(setup_restore).layer(DefaultBodyLimit::disable()),
        )
        .route("/session", post(sign_in))
        .route("/invitation/check", post(invitation))
        .route("/invitation", post(accept_invitation));
    let v1 = public.merge(private).fallback(|| async {
        Failure(TeamError::NotFound(
            "adresse inconnue de cette version du serveur".to_owned(),
        ))
    });
    Router::new()
        .route(
            "/",
            get(|| {
                page(
                    "text/html; charset=utf-8",
                    include_bytes!("panel/index.html"),
                )
            }),
        )
        .route(
            "/panneau.css",
            get(|| {
                page(
                    "text/css; charset=utf-8",
                    include_bytes!("panel/panneau.css"),
                )
            }),
        )
        .route(
            "/panneau.js",
            get(|| {
                page(
                    "text/javascript; charset=utf-8",
                    include_bytes!("panel/panneau.js"),
                )
            }),
        )
        .route(
            "/fichiers.js",
            get(|| {
                page(
                    "text/javascript; charset=utf-8",
                    include_bytes!("panel/fichiers.js"),
                )
            }),
        )
        .route(
            "/travail.js",
            get(|| {
                page(
                    "text/javascript; charset=utf-8",
                    include_bytes!("panel/travail.js"),
                )
            }),
        )
        .route(
            "/essais.js",
            get(|| {
                page(
                    "text/javascript; charset=utf-8",
                    include_bytes!("panel/essais.js"),
                )
            }),
        )
        .route(
            "/vitrine.js",
            get(|| {
                page(
                    "text/javascript; charset=utf-8",
                    include_bytes!("panel/vitrine.js"),
                )
            }),
        )
        .merge(showcase::public())
        .route(
            "/manrope.ttf",
            get(|| {
                page(
                    "font/ttf",
                    include_bytes!("../../../assets/fonts/Manrope.ttf"),
                )
            }),
        )
        .nest("/v1", v1)
        .layer(DefaultBodyLimit::max(SMALL_BODY))
        .layer(axum::middleware::from_fn(whole_body))
        .layer(axum::middleware::from_fn_with_state(app.clone(), harden))
        .with_state(app)
}

async fn page(kind: &'static str, body: &'static [u8]) -> Response {
    ([(header::CONTENT_TYPE, kind)], body).into_response()
}

// ----- Sans être connecté --------------------------------------------------------------

async fn info(State(app): State<App>) -> Reply {
    reply(json!({
        "api": API_VERSION,
        "needs_setup": app.team.needs_setup(),
        "fingerprint": app.certs.fingerprint,
    }))
}

#[derive(Deserialize)]
struct Setup {
    /// Code affiché par la commande d'installation.
    code: String,
    team: String,
    name: String,
    password: String,
    #[serde(default)]
    device: String,
}

async fn setup_check(
    State(app): State<App>,
    Extension(Peer(ip)): Extension<Peer>,
    Json(s): Json<OneCode>,
) -> Reply {
    run(&app, move |t| t.check_setup_code(&s.code, ip)).await?;
    done()
}

async fn setup(
    State(app): State<App>,
    Extension(Peer(ip)): Extension<Peer>,
    headers: HeaderMap,
    Json(s): Json<Setup>,
) -> Reply {
    let sign = SignIn {
        name: s.name,
        password: s.password,
        device: s.device,
        ..SignIn::default()
    };
    let s = run_hash(&app, move |t| t.setup(&s.code, &s.team, &sign, ip)).await?;
    session_reply(&headers, &s)
}

/// Serveur neuf : reprend une sauvegarde envoyée par le navigateur.
async fn setup_restore(
    State(app): State<App>,
    Extension(Peer(ip)): Extension<Peer>,
    headers: HeaderMap,
    body: Body,
) -> Reply {
    use axum::body::HttpBody;
    let code = headers
        .get("x-se-code")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    run(&app, move |t| t.check_setup_code(&code, ip)).await?;
    let path = app.team.root().join("envoi.zip.tmp");
    let file_error = |e: std::io::Error| Failure(TeamError::file(&path, e));
    let mut file = tokio::fs::File::create(&path).await.map_err(file_error)?;
    let mut total = 0u64;
    let mut body = std::pin::pin!(body);
    while let Some(frame) = std::future::poll_fn(|cx| body.as_mut().poll_frame(cx)).await {
        let frame = frame.map_err(|e| Failure(TeamError::Network(e.to_string())))?;
        if let Ok(data) = frame.into_data() {
            total += data.len() as u64;
            if total > MAX_RESTORE {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(Failure(TeamError::Invalid("fichier trop gros".to_owned())));
            }
            file.write_all(&data).await.map_err(file_error)?;
        }
    }
    file.flush().await.map_err(file_error)?;
    drop(file);
    let from = path.clone();
    let out = run(&app, move |t| {
        if !t.needs_setup() {
            return Err(TeamError::Forbidden(
                "ce serveur est déjà installé".to_owned(),
            ));
        }
        t.restore_archive(&from)
    })
    .await;
    let _ = tokio::fs::remove_file(&path).await;
    let info = out.map_err(|Failure(e)| match e {
        // Le fichier vient de la personne : c'est à elle qu'il faut le dire.
        TeamError::File { message, .. } => Failure(TeamError::Invalid(message)),
        e => Failure(e),
    })?;
    reply(json!({ "team": info.team, "accounts": info.accounts, "projects": info.projects.len() }))
}

async fn sign_in(
    State(app): State<App>,
    Extension(Peer(ip)): Extension<Peer>,
    headers: HeaderMap,
    Json(s): Json<SignIn>,
) -> Reply {
    let s = run_hash(&app, move |t| t.sign_in(&s, ip)).await?;
    session_reply(&headers, &s)
}

#[derive(Deserialize)]
struct OneCode {
    code: String,
}

async fn invitation(State(app): State<App>, Json(c): Json<OneCode>) -> Reply {
    let (name, team) = run(&app, move |t| t.invitation(&c.code)).await?;
    reply(json!({ "name": name, "team": team }))
}

#[derive(Deserialize)]
struct Accept {
    code: String,
    password: String,
    #[serde(default)]
    device: String,
}

async fn accept_invitation(
    State(app): State<App>,
    headers: HeaderMap,
    Json(a): Json<Accept>,
) -> Reply {
    let s = run_hash(&app, move |t| {
        t.accept_invitation(&a.code, &a.password, &a.device)
    })
    .await?;
    session_reply(&headers, &s)
}

// ----- Mon compte ----------------------------------------------------------------------

type Who = Extension<Caller>;

async fn me(State(app): State<App>, Extension(who): Who) -> Reply {
    reply(run(&app, move |t| t.me(&who)).await?)
}

#[derive(Deserialize)]
struct NewPassword {
    old: String,
    new: String,
}

async fn password(
    State(app): State<App>,
    Extension(who): Who,
    Extension(Peer(ip)): Extension<Peer>,
    Json(p): Json<NewPassword>,
) -> Reply {
    run_hash(&app, move |t| t.change_password(&who, &p.old, &p.new, ip)).await?;
    done()
}

#[derive(Deserialize)]
struct Ai {
    ai: AiAccess,
}

async fn ai_access(State(app): State<App>, Extension(who): Who, Json(a): Json<Ai>) -> Reply {
    run(&app, move |t| t.set_ai_access(&who, a.ai)).await?;
    done()
}

async fn totp_begin(State(app): State<App>, Extension(who): Who) -> Reply {
    let (secret, url) = run(&app, move |t| t.begin_totp(&who)).await?;
    reply(json!({ "secret": secret, "url": url, "qr": qr(&url) }))
}

/// Code QR, une chaîne de `0` et de `1` par ligne : le panneau le dessine.
fn qr(text: &str) -> Vec<String> {
    let Ok(code) = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium) else {
        return Vec::new();
    };
    (0..code.size())
        .map(|y| {
            (0..code.size())
                .map(|x| if code.get_module(x, y) { '1' } else { '0' })
                .collect()
        })
        .collect()
}

async fn totp_confirm(
    State(app): State<App>,
    Extension(who): Who,
    Json(c): Json<OneCode>,
) -> Reply {
    let codes = run(&app, move |t| t.confirm_totp(&who, &c.code)).await?;
    reply(json!({ "recovery": codes }))
}

#[derive(Deserialize)]
struct Password {
    password: String,
}

async fn totp_remove(
    State(app): State<App>,
    Extension(who): Who,
    Extension(Peer(ip)): Extension<Peer>,
    Json(p): Json<Password>,
) -> Reply {
    run_hash(&app, move |t| t.remove_totp(&who, &p.password, ip)).await?;
    done()
}

#[derive(Deserialize)]
struct Device {
    id: Option<String>,
}

async fn sign_out(State(app): State<App>, Extension(who): Who, Query(d): Query<Device>) -> Reply {
    let mine = d.id.as_ref().is_none_or(|id| *id == who.session);
    run(&app, move |t| t.sign_out(&who, d.id.as_deref())).await?;
    if !mine {
        return done();
    }
    let gone = format!("{COOKIE}=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0");
    Ok(([(header::SET_COOKIE, gone)], Json(json!({ "ok": true }))).into_response())
}

// ----- Comptes et rôles ----------------------------------------------------------------

/// Lien à envoyer à la personne. Le code est après le `#` : le navigateur ne l'envoie à aucun
/// serveur et il n'apparaît dans aucun journal.
fn invitation_link(app: &App, code: &str) -> Value {
    json!({
        "code": code,
        "link": format!(
            "{}/#invitation={code}&empreinte={}",
            app.config.url(),
            app.certs.fingerprint
        ),
        "hours": crate::INVITATION_SECONDS / 3600,
    })
}

async fn accounts(State(app): State<App>, Extension(who): Who) -> Reply {
    reply(run(&app, move |t| t.accounts(&who)).await?)
}

#[derive(Deserialize)]
struct NewAccount {
    name: String,
    #[serde(default)]
    admin: bool,
}

async fn create_account(
    State(app): State<App>,
    Extension(who): Who,
    Json(n): Json<NewAccount>,
) -> Reply {
    let code = run(&app, move |t| t.create_account(&who, &n.name, n.admin)).await?;
    reply(invitation_link(&app, &code))
}

#[derive(Deserialize)]
struct AccountChange {
    admin: Option<bool>,
    disabled: Option<bool>,
}

async fn set_account(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(account): UrlPath<String>,
    Json(c): Json<AccountChange>,
) -> Reply {
    run(&app, move |t| {
        t.set_account(&who, &account, c.admin, c.disabled)
    })
    .await?;
    done()
}

async fn delete_account(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(account): UrlPath<String>,
) -> Reply {
    run(&app, move |t| t.delete_account(&who, &account)).await?;
    done()
}

#[derive(Deserialize)]
struct Again {
    #[serde(default)]
    drop_totp: bool,
}

async fn invite_again(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(account): UrlPath<String>,
    Json(a): Json<Again>,
) -> Reply {
    let code = run(&app, move |t| t.invite_again(&who, &account, a.drop_totp)).await?;
    reply(invitation_link(&app, &code))
}

async fn roles(State(app): State<App>, Extension(who): Who) -> Reply {
    reply(run(&app, move |t| t.roles(&who)).await?)
}

async fn create_role(State(app): State<App>, Extension(who): Who, Json(r): Json<Role>) -> Reply {
    let id = run(&app, move |t| t.put_role(&who, None, r)).await?;
    reply(json!({ "id": id }))
}

async fn put_role(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(r): Json<Role>,
) -> Reply {
    let id = run(&app, move |t| t.put_role(&who, Some(&id), r)).await?;
    reply(json!({ "id": id }))
}

async fn delete_role(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
) -> Reply {
    run(&app, move |t| t.delete_role(&who, &id)).await?;
    done()
}

// ----- Projets -------------------------------------------------------------------------

async fn projects(State(app): State<App>, Extension(who): Who) -> Reply {
    reply(run(&app, move |t| t.projects(&who)).await?)
}

async fn create_project(
    State(app): State<App>,
    Extension(who): Who,
    Json(n): Json<NewProject>,
) -> Reply {
    let id = run(&app, move |t| t.create_project(&who, &n)).await?;
    reply(json!({ "id": id }))
}

async fn project(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
) -> Reply {
    reply(run(&app, move |t| t.project(&who, &id)).await?)
}

async fn update_project(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(n): Json<NewProject>,
) -> Reply {
    run(&app, move |t| t.update_project(&who, &id, &n)).await?;
    done()
}

#[derive(Deserialize)]
struct Confirm {
    name: String,
}

async fn delete_project(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(c): Json<Confirm>,
) -> Reply {
    run(&app, move |t| t.delete_project(&who, &id, &c.name)).await?;
    done()
}

#[derive(Deserialize)]
struct Can {
    permission: Permission,
    path: Option<String>,
}

/// Réponse du serveur à « ai-je le droit ? », avec la raison d'un refus.
async fn can(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Query(c): Query<Can>,
) -> Reply {
    run(&app, move |t| match c.path {
        Some(path) if c.permission == Permission::Edit => t.require_edit(&who, &id, &path),
        _ => t.require(&who, &id, c.permission).map(|_| ()),
    })
    .await?;
    done()
}

async fn set_member(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, account)): UrlPath<(String, String)>,
    Json(m): Json<Member>,
) -> Reply {
    run(&app, move |t| t.set_member(&who, &id, &account, m)).await?;
    done()
}

async fn remove_member(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, account)): UrlPath<(String, String)>,
) -> Reply {
    run(&app, move |t| t.remove_member(&who, &id, &account)).await?;
    done()
}

async fn project_journal(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
) -> Reply {
    reply(run(&app, move |t| t.journal(&who, Some(&id), 200)).await?)
}

async fn journal(State(app): State<App>, Extension(who): Who) -> Reply {
    reply(run(&app, move |t| t.journal(&who, None, 500)).await?)
}

// ----- Fichiers d'un projet ------------------------------------------------------------

async fn project_state(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
) -> Reply {
    reply(run(&app, move |t| t.project_state(&who, &id)).await?)
}

#[derive(Deserialize)]
struct FilesAt {
    version: Option<u64>,
    since: Option<u64>,
    #[serde(default)]
    seal: String,
}

async fn project_files(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Query(q): Query<FilesAt>,
) -> Reply {
    reply(
        run(&app, move |t| {
            t.project_files(&who, &id, q.version, q.since.map(|n| (n, q.seal)))
        })
        .await?,
    )
}

#[derive(Deserialize)]
struct Which {
    before: Option<u64>,
    path: Option<String>,
    limit: Option<usize>,
}

async fn versions(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Query(q): Query<Which>,
) -> Reply {
    let list = run(&app, move |t| {
        t.project_versions(
            &who,
            &id,
            q.before,
            q.path.as_deref(),
            q.limit.unwrap_or(50),
        )
    });
    reply(list.await?)
}

async fn commit(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(c): Json<Commit>,
) -> Reply {
    reply(run(&app, move |t| t.commit(&who, &id, &c)).await?)
}

#[derive(Deserialize)]
struct Label {
    label: String,
}

async fn name_version(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): UrlPath<(String, u64)>,
    Json(l): Json<Label>,
) -> Reply {
    run(&app, move |t| t.name_version(&who, &id, n, &l.label)).await?;
    done()
}

#[derive(Deserialize)]
struct Back {
    version: u64,
    #[serde(default)]
    paths: Vec<String>,
}

async fn restore_version(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<Back>,
) -> Reply {
    reply(
        run(&app, move |t| {
            t.restore_version(&who, &id, b.version, &b.paths)
        })
        .await?,
    )
}

// ----- En direct -----------------------------------------------------------------------

/// Connexion ouverte : chaque ligne est un message JSON.
async fn live(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Query(ask): Query<Enter>,
) -> Reply {
    let project = id.clone();
    let (link, lines) = run(&app, move |t| t.enter(&who, &id, &ask)).await?;
    let body = Lines {
        team: app.team.clone(),
        project,
        link,
        lines,
    };
    Ok((
        [(header::CONTENT_TYPE, "application/x-ndjson")],
        Body::new(body),
    )
        .into_response())
}

impl axum::body::HttpBody for Lines {
    type Data = axum::body::Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        self.get_mut().lines.poll_recv(cx).map(|line| {
            line.map(|l| {
                let bytes = format!("{l}\n").into_bytes();
                Ok(hyper::body::Frame::data(bytes.into()))
            })
        })
    }
}

#[derive(Deserialize)]
struct LiveScene {
    link: String,
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    unsaved: bool,
    #[serde(default)]
    file: String,
    entities: Value,
}

async fn live_scene(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<LiveScene>,
) -> Reply {
    run(&app, move |t| {
        let at = (b.seq, b.unsaved);
        t.live_scene(&who, &id, &b.link, at, &b.file, &b.entities)
    })
    .await?;
    done()
}

#[derive(Deserialize)]
struct LiveEdit {
    link: String,
    first: u64,
    items: Vec<Value>,
}

async fn live_edit(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<LiveEdit>,
) -> Reply {
    run(&app, move |t| {
        t.live_edit(&who, &id, &b.link, b.first, &b.items)
    })
    .await?;
    done()
}

#[derive(Deserialize)]
struct LiveLink {
    link: String,
    #[serde(default)]
    selected: Option<u64>,
}

async fn live_select(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<LiveLink>,
) -> Reply {
    run(&app, move |t| t.live_select(&who, &id, &b.link, b.selected)).await?;
    done()
}

async fn live_save(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<LiveLink>,
) -> Reply {
    run(&app, move |t| t.live_save(&who, &id, &b.link)).await?;
    done()
}

async fn live_leave(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<LiveLink>,
) -> Reply {
    run(&app, move |t| t.live_leave(&who, &id, &b.link)).await?;
    done()
}

async fn work(State(app): State<App>, Extension(who): Who, UrlPath(id): UrlPath<String>) -> Reply {
    reply(run(&app, move |t| t.work(&who, &id)).await?)
}

#[derive(Deserialize)]
struct WorkHold {
    target: Target,
    #[serde(default)]
    note: String,
    #[serde(default)]
    auto: bool,
}

async fn work_hold(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<WorkHold>,
) -> Reply {
    reply(run(&app, move |t| t.hold(&who, &id, &b.target, &b.note, b.auto)).await?)
}

#[derive(Deserialize)]
struct WorkOn {
    /// Numéro de la réservation.
    #[serde(default)]
    id: Option<u64>,
    #[serde(default)]
    text: String,
}

impl WorkOn {
    fn id(&self) -> Result<u64, TeamError> {
        self.id
            .ok_or_else(|| TeamError::Invalid("donner le numéro de la réservation (id)".into()))
    }
}

async fn work_free(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<WorkOn>,
) -> Reply {
    reply(run(&app, move |t| t.free(&who, &id, b.id)).await?)
}

async fn work_ask(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<WorkOn>,
) -> Reply {
    reply(run(&app, move |t| t.ask_place(&who, &id, b.id()?, &b.text)).await?)
}

async fn work_answer(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<WorkOn>,
) -> Reply {
    run(&app, move |t| t.answer_ask(&who, &id, b.id()?, &b.text)).await?;
    done()
}

async fn work_note(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(b): Json<WorkOn>,
) -> Reply {
    run(&app, move |t| t.work_note(&who, &id, &b.text)).await?;
    done()
}

#[derive(Deserialize)]
struct Start {
    #[serde(default)]
    offset: u64,
}

async fn object(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, hash)): UrlPath<(String, String)>,
    Query(from): Query<Start>,
) -> Reply {
    let (file, left) = run(&app, move |t| {
        let (path, size) = t.object(&who, &id, &hash)?;
        let offset = from.offset.min(size);
        Ok((crate::repo::open_at(&path, offset)?, size - offset))
    })
    .await?;
    let file = tokio::fs::File::from_std(file);
    Ok((
        [
            // Jamais affiché par le navigateur : un fichier du projet n'est pas une page.
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_LENGTH, left.to_string()),
            (header::CONTENT_DISPOSITION, "attachment".to_owned()),
        ],
        Body::new(FileBody { file, left }),
    )
        .into_response())
}

#[derive(Deserialize)]
struct Names {
    names: Vec<String>,
}

async fn objects(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(n): Json<Names>,
) -> Reply {
    let lot = run(&app, move |t| t.objects(&who, &id, &n.names)).await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], lot).into_response())
}

async fn check_names(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(n): Json<Names>,
) -> Reply {
    reply(run(&app, move |t| t.check_names(&who, &id, &n.names)).await?)
}

async fn uploads(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(n): Json<Names>,
) -> Reply {
    reply(run(&app, move |t| t.uploads(&who, &id, &n.names)).await?)
}

async fn receive(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, key)): UrlPath<(String, String)>,
    Query(piece): Query<crate::repo::Piece>,
    bytes: axum::body::Bytes,
) -> Reply {
    reply(run(&app, move |t| t.receive(&who, &id, &key, piece, &bytes)).await?)
}

async fn receive_lot(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    bytes: axum::body::Bytes,
) -> Reply {
    reply(run(&app, move |t| t.receive_lot(&who, &id, &bytes)).await?)
}

#[derive(Deserialize)]
struct Sent {
    hash: String,
}

async fn archive(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(s): Json<Sent>,
) -> Reply {
    reply(run(&app, move |t| t.unpack_archive(&who, &id, &s.hash)).await?)
}

// ----- Serveurs de test ----------------------------------------------------------------

async fn trials(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
) -> Reply {
    reply(run(&app, move |t| t.trials(&who, &id)).await?)
}

#[derive(Deserialize)]
struct Try {
    /// Absente : l'état actuel.
    version: Option<u64>,
}

async fn start_trial(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): UrlPath<String>,
    Json(what): Json<Try>,
) -> Reply {
    let n = run(&app, move |t| t.start_trial(&who, &id, what.version)).await?;
    reply(json!({ "id": n }))
}

async fn trial(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): UrlPath<(String, u64)>,
) -> Reply {
    reply(run(&app, move |t| t.trial(&who, &id, n)).await?)
}

async fn restart_trial(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): UrlPath<(String, u64)>,
) -> Reply {
    run(&app, move |t| t.restart_trial(&who, &id, n)).await?;
    done()
}

async fn stop_trial(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): UrlPath<(String, u64)>,
) -> Reply {
    run(&app, move |t| t.stop_trial(&who, &id, n)).await?;
    done()
}

// ----- Serveur -------------------------------------------------------------------------

async fn server_info(State(app): State<App>, Extension(who): Who) -> Reply {
    let settings = run(&app, move |t| t.settings(&who)).await?;
    reply(json!({
        "settings": settings,
        "version": env!("CARGO_PKG_VERSION"),
        "address": app.config.url(),
        "fingerprint": app.certs.fingerprint,
        "public_certificate": app.certs.has_public(),
        "behind_proxy": app.config.behind_proxy,
        "can_have_public_certificate": app.config.can_have_public_certificate(),
        "updater": std::env::var_os(UPDATER_ENV).is_some(),
        "now": app.team.now(),
    }))
}

async fn settings(
    State(app): State<App>,
    Extension(who): Who,
    Json(c): Json<SettingsChange>,
) -> Reply {
    run(&app, move |t| t.change_settings(&who, &c)).await?;
    done()
}

/// Dernière version publiée du moteur.
async fn latest_release(State(app): State<App>, Extension(who): Who) -> Reply {
    let found = run(&app, move |t| {
        t.settings(&who)?;
        let net = |e: ureq::Error| {
            TeamError::Network(format!("GitHub ne répond pas ({e}) : réessayer plus tard"))
        };
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .into();
        let v: Value = agent
            .get(RELEASES)
            .header("User-Agent", "se_team")
            .call()
            .map_err(net)?
            .body_mut()
            .read_json()
            .map_err(net)?;
        Ok(v["tag_name"]
            .as_str()
            .unwrap_or_default()
            .trim_start_matches('v')
            .to_owned())
    })
    .await?;
    let newer = comparable(&found) > comparable(env!("CARGO_PKG_VERSION"));
    reply(json!({ "latest": found, "newer": newer }))
}

/// `1.2.3` en nombres comparables ; une version d'essai (`1.2.3-x`) passe avant la finale.
fn comparable(v: &str) -> (Vec<u64>, bool) {
    let (numbers, pre) = v.split_once('-').map_or((v, false), |(n, _)| (n, true));
    (
        numbers.split('.').map(|n| n.parse().unwrap_or(0)).collect(),
        !pre,
    )
}

async fn update(State(app): State<App>, Extension(who): Who) -> Reply {
    if std::env::var_os(UPDATER_ENV).is_none() {
        return Err(Failure(TeamError::Invalid(
            "mise à jour depuis le panneau indisponible sur cette installation : relancer la \
             commande d'installation sur le serveur"
                .to_owned(),
        )));
    }
    run(&app, move |t| t.request_update(&who)).await?;
    done()
}

async fn backups(State(app): State<App>, Extension(who): Who) -> Reply {
    reply(run(&app, move |t| t.backups(&who)).await?)
}

async fn make_backup(State(app): State<App>, Extension(who): Who) -> Reply {
    let info = run(&app, move |t| t.make_backup(&who)).await?;
    reply(json!({ "backup": info }))
}

async fn download_backup(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(name): UrlPath<String>,
) -> Reply {
    let shown = name.trim_end_matches(".zip").to_owned();
    let path = run(&app, move |t| t.backup_file(&who, &name)).await?;
    // Écrite pendant l'envoi : une sauvegarde complète peut dépasser la place du disque.
    let (send, receive) = tokio::sync::mpsc::channel(4);
    let team = app.team.clone();
    tokio::task::spawn_blocking(move || {
        let out = std::io::BufWriter::with_capacity(256 << 10, Pipe(send.clone()));
        if let Err(e) = team.write_full_backup(&path, out) {
            eprintln!("sauvegarde non envoyée en entier : {e}");
            // La coupure se voit : sans elle, le navigateur croirait le fichier complet.
            let _ = send.blocking_send(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
    });
    Ok((
        [
            (header::CONTENT_TYPE, "application/zip".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{shown}-complete.zip\""),
            ),
        ],
        Body::new(PipeBody(receive)),
    )
        .into_response())
}

type Part = std::io::Result<axum::body::Bytes>;

/// Écriture bloquante vers une réponse en cours d'envoi.
struct Pipe(tokio::sync::mpsc::Sender<Part>);

impl std::io::Write for Pipe {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let piece = Ok(axum::body::Bytes::copy_from_slice(bytes));
        self.0
            .blocking_send(piece)
            .map_err(|_| std::io::Error::from(std::io::ErrorKind::BrokenPipe))?;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

struct PipeBody(tokio::sync::mpsc::Receiver<Part>);

impl axum::body::HttpBody for PipeBody {
    type Data = axum::body::Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        self.get_mut()
            .0
            .poll_recv(cx)
            .map(|piece| piece.map(|p| p.map(hyper::body::Frame::data)))
    }
}

/// Fichier envoyé par morceaux, sans le charger en mémoire.
struct FileBody {
    file: tokio::fs::File,
    left: u64,
}

impl axum::body::HttpBody for FileBody {
    type Data = axum::body::Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Result<hyper::body::Frame<Self::Data>, Self::Error>>> {
        use std::task::Poll;
        use tokio::io::{AsyncRead, ReadBuf};
        let this = self.get_mut();
        if this.left == 0 {
            return Poll::Ready(None);
        }
        let mut bytes = vec![0; 64 << 10];
        let mut buffer = ReadBuf::new(&mut bytes);
        match std::pin::Pin::new(&mut this.file).poll_read(cx, &mut buffer) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(e)) => Poll::Ready(Some(Err(e))),
            Poll::Ready(Ok(())) => {
                let n = buffer.filled().len();
                if n == 0 {
                    return Poll::Ready(Some(Err(std::io::ErrorKind::UnexpectedEof.into())));
                }
                this.left = this.left.saturating_sub(n as u64);
                bytes.truncate(n);
                Poll::Ready(Some(Ok(hyper::body::Frame::data(bytes.into()))))
            }
        }
    }
}

#[derive(Deserialize)]
struct RestoreWhat {
    project: Option<String>,
}

async fn restore(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(name): UrlPath<String>,
    Json(r): Json<RestoreWhat>,
) -> Reply {
    run(&app, move |t| t.restore(&who, &name, r.project.as_deref())).await?;
    done()
}

// ----- Connexions ----------------------------------------------------------------------

/// Serveur d'équipe démarré.
pub struct TeamServer {
    addr: SocketAddr,
    fingerprint: String,
    team: Arc<Team>,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl TeamServer {
    /// Démarre le serveur sur ses propres fils.
    ///
    /// # Errors
    /// Port pris ou interdit, certificat illisible.
    pub fn start(team: Arc<Team>, mut config: TeamConfig) -> Result<Self, TeamError> {
        let certs = Arc::new(Certificates::load(team.root(), &config)?);
        let tls = server_config(certs.clone())?;
        team.trials.configure(&config);
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("se-equipe")
            .build()
            .map_err(|e| TeamError::Network(e.to_string()))?;
        let listener = runtime
            .block_on(TcpListener::bind((config.bind, config.port)))
            .map_err(|e| {
                TeamError::Network(format!(
                    "port {}:{} indisponible ({e}) : changer `port` dans equipe.toml",
                    config.bind, config.port
                ))
            })?;
        let addr = listener
            .local_addr()
            .map_err(|e| TeamError::Network(e.to_string()))?;
        // Port 0 : le système en a choisi un, les liens doivent le porter.
        config.port = addr.port();
        let app = App {
            team: team.clone(),
            certs: certs.clone(),
            config: Arc::new(config.clone()),
            hashing: Arc::new(Semaphore::new(2)),
            web_client: Arc::new((config.web_client.clone()).unwrap_or_else(showcase::web_client)),
            tunnels: showcase::tunnels(),
        };
        let fingerprint = certs.fingerprint.clone();
        let (stop, stopped) = oneshot::channel::<()>();
        let root = team.root().to_path_buf();
        let daily = team.clone();
        let thread = std::thread::Builder::new()
            .name("se-equipe".into())
            .spawn(move || {
                runtime.block_on(async move {
                    if config.can_have_public_certificate() {
                        tokio::spawn(crate::acme::keep_public_certificate(
                            config.clone(),
                            root,
                            certs,
                        ));
                    }
                    tokio::spawn(live_ticks(daily.clone()));
                    tokio::spawn(daily_backups(daily));
                    tokio::select! {
                        () = accept(listener, tls, router(app), config.url(), config.behind_proxy) => {}
                        _ = stopped => {}
                    }
                });
                // Laisse finir une écriture en cours, pas une connexion ouverte.
                runtime.shutdown_timeout(Duration::from_secs(5));
            })
            .map_err(|e| TeamError::Network(e.to_string()))?;
        Ok(Self {
            addr,
            fingerprint,
            team,
            stop: Some(stop),
            thread: Some(thread),
        })
    }

    /// Adresse d'écoute.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// Empreinte SHA-256 du certificat du serveur.
    #[must_use]
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Données servies.
    #[must_use]
    pub fn team(&self) -> &Arc<Team> {
        &self.team
    }

    /// Arrête le serveur.
    pub fn stop(&mut self) {
        self.team.trials.close();
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for TeamServer {
    fn drop(&mut self) {
        self.stop();
    }
}

async fn live_ticks(team: Arc<Team>) {
    loop {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let t = team.clone();
        let _ = tokio::task::spawn_blocking(move || {
            t.live_tick();
            t.trial_tick();
        })
        .await;
    }
}

async fn daily_backups(team: Arc<Team>) {
    loop {
        let t = team.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if !t.daily_backup_due() {
                return;
            }
            let done = t
                .backup_now("quotidienne")
                .and_then(|b| t.copy_to_s3(&b))
                .and_then(|_| t.clean_objects());
            if let Err(e) = done {
                t.note(None, None, format!("sauvegarde quotidienne ratée : {e}"));
                eprintln!("sauvegarde quotidienne ratée : {e}");
            }
        })
        .await;
        tokio::time::sleep(Duration::from_secs(300)).await;
    }
}

type Counts = Arc<Mutex<HashMap<IpAddr, usize>>>;

/// Place d'une connexion, rendue quand elle se ferme.
struct Seat {
    counts: Counts,
    ip: IpAddr,
}

impl Seat {
    fn take(counts: &Counts, ip: IpAddr, most: usize) -> Option<Self> {
        let mut all = counts.lock().unwrap_or_else(PoisonError::into_inner);
        let total: usize = all.values().sum();
        let mine = all.entry(ip).or_default();
        if total >= MAX_CONNECTIONS || *mine >= most {
            if *mine == 0 {
                all.remove(&ip);
            }
            return None;
        }
        *mine += 1;
        Some(Self {
            counts: counts.clone(),
            ip,
        })
    }
}

impl Drop for Seat {
    fn drop(&mut self) {
        let mut all = self.counts.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = all.get_mut(&self.ip) {
            *n -= 1;
            if *n == 0 {
                all.remove(&self.ip);
            }
        }
    }
}

/// Remplace l'adresse du serveur web par celle qu'il donne. La dernière de la liste est la
/// sienne ; les autres viennent de la personne, qui peut les inventer.
async fn forwarded(mut request: axum::extract::Request) -> axum::extract::Request {
    let given = request
        .headers()
        .get_all("x-forwarded-for")
        .iter()
        .next_back();
    let ip = given
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit(',').next()?.trim().parse::<IpAddr>().ok());
    if let Some(ip) = ip {
        request.extensions_mut().insert(Peer(ip.to_canonical()));
    }
    request
}

async fn accept(
    listener: TcpListener,
    tls: Arc<rustls::ServerConfig>,
    router: Router,
    url: String,
    behind_proxy: bool,
) {
    let acceptor = tokio_rustls::TlsAcceptor::from(tls);
    let counts = Counts::default();
    loop {
        let (stream, peer) = match listener.accept().await {
            Ok(c) => c,
            Err(_) => {
                // Plus de descripteurs : laisser des connexions se fermer.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let ip = peer.ip().to_canonical();
        // Derrière un serveur web, toutes les connexions viennent de lui : c'est lui qui limite
        // chaque personne.
        let proxy = behind_proxy && ip.is_loopback();
        let most = if proxy { MAX_CONNECTIONS } else { MAX_PER_IP };
        let Some(seat) = Seat::take(&counts, ip, most) else {
            continue;
        };
        let (acceptor, mut router, url) = (acceptor.clone(), router.clone(), url.clone());
        if proxy {
            router = router.layer(axum::middleware::map_request(forwarded));
        }
        tokio::spawn(async move {
            let _seat = seat;
            let _ = stream.set_nodelay(true);
            connection(stream, ip, acceptor, router, &url).await;
        });
    }
}

async fn connection(
    mut stream: TcpStream,
    ip: IpAddr,
    acceptor: tokio_rustls::TlsAcceptor,
    router: Router,
    url: &str,
) {
    let hello = Duration::from_secs(10);
    let mut first = [0u8; 1];
    match tokio::time::timeout(hello, stream.peek(&mut first)).await {
        // 0x16 : début d'une connexion chiffrée.
        Ok(Ok(1)) if first[0] == 0x16 => {}
        Ok(Ok(1)) => {
            // Adresse tapée sans « https » : renvoyer vers la bonne.
            let mut ignored = [0u8; 2048];
            let _ = tokio::time::timeout(hello, stream.read(&mut ignored)).await;
            let answer = format!(
                "HTTP/1.1 308 Permanent Redirect\r\nLocation: {url}/\r\nContent-Length: 0\r\n\
                 Connection: close\r\n\r\n"
            );
            let _ = stream.write_all(answer.as_bytes()).await;
            let _ = stream.shutdown().await;
            return;
        }
        _ => return,
    }
    let Ok(Ok(mut stream)) = tokio::time::timeout(hello, acceptor.accept(stream)).await else {
        return;
    };
    if stream.get_ref().1.alpn_protocol() == Some(ACME_ALPN) {
        let _ = stream.shutdown().await;
        return;
    }
    let service = TowerToHyperService::new(router.layer(Extension(Peer(ip))));
    let _ = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(Duration::from_secs(30))
        .max_buf_size(64 << 10)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_comparees() {
        let v = comparable;
        assert!(v("0.3.0") > v("0.2.12"));
        assert!(v("0.3.0") > v("0.3.0-essai.1"));
        assert!(v("0.3.0") == v("0.3.0"));
    }
}
