//! Routes des images, démos et bugs, et page publique d'une démo.
//!
//! `/demo/<clé>/` est la seule partie du serveur visible sans compte, et seulement avec le lien
//! d'une démo publiée. Elle ne donne que ce que [`Team::demo_page`] et `demo_asset` acceptent.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, Extension, Path as UrlPath, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use hyper::upgrade::OnUpgrade;
use hyper_util::rt::TokioIo;
use serde::de::DeserializeOwned;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Semaphore;

use super::{App, Failure, FileBody, Panel, Peer, Reply, Who, done, page, reply, run};
use crate::TeamError;
use crate::roles::clean_path;
use crate::showcase::{BugChange, DemoChange, MAX_SHOT, NewBug, NewMedia, Served};
use crate::team::Team;

/// Joueurs de démos reliés à la fois, tous projets confondus.
const MAX_TUNNELS: usize = 512;
/// En-tête de la réponse d'un serveur de jeu.
const MAX_HEAD: usize = 8 << 10;

/// Dossier du client navigateur livré à côté du serveur d'équipe.
pub(super) fn web_client() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("web")))
        .unwrap_or_else(|| PathBuf::from("web"))
}

pub(super) fn tunnels() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(MAX_TUNNELS))
}

/// Pour l'équipe, sous `/v1`.
pub(super) fn private() -> Router<App> {
    let shots = DefaultBodyLimit::max(MAX_SHOT + (64 << 10));
    Router::new()
        .route("/projects/{id}/showcase", get(showcase))
        .route("/projects/{id}/media", post(add_media))
        .route("/projects/{id}/media/{n}", get(media).delete(remove_media))
        .route("/projects/{id}/demos", post(prepare_demo))
        .route(
            "/projects/{id}/demos/{n}",
            patch(change_demo).delete(delete_demo),
        )
        .route("/projects/{id}/demos/{n}/publish", post(publish_demo))
        .route("/projects/{id}/demos/{n}/close", post(close_demo))
        .route(
            "/projects/{id}/bugs",
            get(bugs).post(report_bug).layer(shots),
        )
        .route(
            "/projects/{id}/bugs/{n}",
            get(bug).patch(change_bug).delete(delete_bug),
        )
        .route("/projects/{id}/bugs/{n}/image", get(bug_image))
}

/// Pour les testeurs, sans compte.
pub(super) fn public() -> Router<App> {
    let shots = DefaultBodyLimit::max(MAX_SHOT + (64 << 10));
    Router::new()
        .route(
            "/demo.js",
            get(|| {
                page(
                    "text/javascript; charset=utf-8",
                    include_bytes!("../panel/demo.js"),
                )
            }),
        )
        .route(
            "/demo.css",
            get(|| {
                page(
                    "text/css; charset=utf-8",
                    include_bytes!("../panel/demo.css"),
                )
            }),
        )
        .route(
            "/demo/{key}",
            get(|UrlPath(key): UrlPath<String>| async move {
                // Les adresses de la page sont relatives à son dossier.
                let key: String = key.chars().filter(char::is_ascii_alphanumeric).collect();
                Redirect::permanent(&format!("/demo/{key}/"))
            }),
        )
        .route(
            "/demo/{key}/",
            get(|| {
                page(
                    "text/html; charset=utf-8",
                    include_bytes!("../panel/demo.html"),
                )
            }),
        )
        .route("/demo/{key}/fiche", get(demo_page))
        .route("/demo/{key}/jouer", post(play))
        .route("/demo/{key}/partie", get(tunnel))
        .route("/demo/{key}/client/{file}", get(client_file))
        .route("/demo/{key}/assets/{*path}", get(asset))
        .route("/demo/{key}/media/{n}", get(demo_media))
        .route("/demo/{key}/telecharger", get(download))
        .route("/demo/{key}/bug", post(demo_bug).layer(shots))
}

// ----- Équipe --------------------------------------------------------------------------

type Project = UrlPath<String>;
type Item = UrlPath<(String, u64)>;

async fn showcase(State(app): State<App>, Extension(who): Who, UrlPath(id): Project) -> Reply {
    let mut v = run(&app, move |t| t.project_showcase(&who, &id)).await?;
    let base = app.config.url();
    for d in v["demos"].as_array_mut().into_iter().flatten() {
        if let Some(key) = d["key"].as_str() {
            d["link"] = json!(format!("{base}/demo/{key}/"));
        }
    }
    v["web_client"] = json!(app.web_client.join("se_web_bg.wasm").is_file());
    reply(v)
}

async fn add_media(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): Project,
    Json(new): Json<NewMedia>,
) -> Reply {
    let n = run(&app, move |t| t.add_media(&who, &id, &new)).await?;
    reply(json!({ "id": n }))
}

async fn remove_media(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): Item,
) -> Reply {
    run(&app, move |t| t.remove_media(&who, &id, n)).await?;
    done()
}

async fn media(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): Item,
    headers: HeaderMap,
) -> Reply {
    let file = run(&app, move |t| t.media_file(&who, &id, n)).await?;
    send(file, &headers).await
}

async fn prepare_demo(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): Project,
    Json(new): Json<DemoChange>,
) -> Reply {
    let n = run(&app, move |t| t.prepare_demo(&who, &id, &new)).await?;
    reply(json!({ "id": n }))
}

async fn change_demo(
    State(app): State<App>,
    Extension(who): Who,
    Extension(Panel(panel)): Extension<Panel>,
    UrlPath((id, n)): Item,
    Json(change): Json<DemoChange>,
) -> Reply {
    run(&app, move |t| t.change_demo(&who, &id, n, panel, &change)).await?;
    done()
}

async fn publish_demo(
    State(app): State<App>,
    Extension(who): Who,
    Extension(Panel(panel)): Extension<Panel>,
    UrlPath((id, n)): Item,
) -> Reply {
    let web = app.web_client.join("se_web_bg.wasm").is_file();
    let key = run(&app, move |t| t.publish_demo(&who, &id, n, panel, web)).await?;
    reply(json!({ "link": format!("{}/demo/{key}/", app.config.url()) }))
}

async fn close_demo(State(app): State<App>, Extension(who): Who, UrlPath((id, n)): Item) -> Reply {
    run(&app, move |t| t.close_demo(&who, &id, n)).await?;
    done()
}

async fn delete_demo(State(app): State<App>, Extension(who): Who, UrlPath((id, n)): Item) -> Reply {
    run(&app, move |t| t.delete_demo(&who, &id, n)).await?;
    done()
}

async fn bugs(State(app): State<App>, Extension(who): Who, UrlPath(id): Project) -> Reply {
    reply(run(&app, move |t| t.bugs(&who, &id)).await?)
}

async fn bug(State(app): State<App>, Extension(who): Who, UrlPath((id, n)): Item) -> Reply {
    reply(run(&app, move |t| t.bug(&who, &id, n)).await?)
}

/// Un signalement : une ligne JSON, puis la capture s'il y en a une.
fn split<T: DeserializeOwned>(body: &Bytes) -> Result<(T, Bytes), TeamError> {
    let end = body.iter().position(|b| *b == b'\n').unwrap_or(body.len());
    let new = serde_json::from_slice(&body[..end])
        .map_err(|e| TeamError::Invalid(format!("signalement illisible : {e}")))?;
    Ok((new, body.slice((end + 1).min(body.len())..)))
}

async fn report_bug(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath(id): Project,
    body: Bytes,
) -> Reply {
    let (new, shot) = split::<NewBug>(&body)?;
    let n = run(&app, move |t| t.report_bug(&who, &id, &new, &shot)).await?;
    reply(json!({ "id": n }))
}

async fn change_bug(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): Item,
    Json(change): Json<BugChange>,
) -> Reply {
    run(&app, move |t| t.change_bug(&who, &id, n, &change)).await?;
    done()
}

async fn delete_bug(State(app): State<App>, Extension(who): Who, UrlPath((id, n)): Item) -> Reply {
    run(&app, move |t| t.delete_bug(&who, &id, n)).await?;
    done()
}

async fn bug_image(
    State(app): State<App>,
    Extension(who): Who,
    UrlPath((id, n)): Item,
    headers: HeaderMap,
) -> Reply {
    let file = run(&app, move |t| t.bug_image(&who, &id, n)).await?;
    send(file, &headers).await
}

// ----- Testeurs ------------------------------------------------------------------------

type Key = UrlPath<String>;

async fn demo_page(State(app): State<App>, UrlPath(key): Key) -> Reply {
    let mut v = run(&app, move |t| t.demo_page(&key)).await?;
    v["engine"] = json!(env!("CARGO_PKG_VERSION"));
    reply(v)
}

async fn play(State(app): State<App>, UrlPath(key): Key) -> Reply {
    reply(run(&app, move |t| t.play_demo(&key)).await?)
}

async fn demo_bug(
    State(app): State<App>,
    Extension(Peer(ip)): Extension<Peer>,
    UrlPath(key): Key,
    body: Bytes,
) -> Reply {
    let (new, shot) = split::<NewBug>(&body)?;
    let n = run(&app, move |t| t.report_demo_bug(&key, ip, &new, &shot)).await?;
    reply(json!({ "id": n }))
}

async fn demo_media(State(app): State<App>, UrlPath((key, n)): Item, headers: HeaderMap) -> Reply {
    let file = run(&app, move |t| t.demo_media(&key, n)).await?;
    send(file, &headers).await
}

async fn download(State(app): State<App>, UrlPath(key): Key, headers: HeaderMap) -> Reply {
    let (file, name) = run(&app, move |t| t.demo_download(&key)).await?;
    let mut response = send(file, &headers).await?;
    // Les accents d'un nom de fichier passent par la forme encodée de la norme.
    let encoded: String = name
        .bytes()
        .map(|b| match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'_' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect();
    let value = format!("attachment; filename*=UTF-8''{encoded}");
    if let Ok(value) = HeaderValue::from_str(&value) {
        response
            .headers_mut()
            .insert(header::CONTENT_DISPOSITION, value);
    }
    Ok(response)
}

async fn asset(
    State(app): State<App>,
    UrlPath((key, path)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Reply {
    let wanted = path.clone();
    match run(&app, move |t| t.demo_asset(&key, &wanted)).await {
        Ok(file) => send(file, &headers).await,
        Err(Failure(TeamError::NotFound(why))) => {
            // Polices du moteur, que le projet n'a pas forcément.
            let font = clean_path(&path).filter(|p| *p == path && p.ends_with(".ttf"));
            let font = font.map(|p| app.web_client.join("assets").join(p));
            let Some(font) = font else {
                return Err(Failure(TeamError::NotFound(why)));
            };
            let bytes = tokio::fs::read(font).await;
            let bytes = bytes.map_err(|_| Failure(TeamError::NotFound(why)))?;
            Ok(([(header::CONTENT_TYPE, "font/ttf")], bytes).into_response())
        }
        Err(e) => Err(e),
    }
}

/// Client navigateur : le même pour toutes les démos.
async fn client_file(
    State(app): State<App>,
    UrlPath((key, file)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Reply {
    run(&app, move |t| t.demo_page(&key).map(|_| ())).await?;
    let kind = match file.as_str() {
        "se_web.js" => "text/javascript; charset=utf-8",
        "se_web_bg.wasm" => "application/wasm",
        "LICENCES.txt" => "text/plain; charset=utf-8",
        _ => {
            return Err(Failure(TeamError::NotFound(format!(
                "fichier « {file} » inconnu du client navigateur"
            ))));
        }
    };
    let small = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("gzip"));
    let path = app.web_client.join(&file);
    let packed = path.with_file_name(format!("{file}.gz"));
    let (path, packed) = if small && packed.is_file() {
        (packed, true)
    } else {
        (path, false)
    };
    let missing = |e| Failure(TeamError::file(&path, e));
    let opened = tokio::fs::File::open(&path).await.map_err(missing)?;
    let left = opened.metadata().await.map_err(missing)?.len();
    let mut response = (
        [
            (header::CONTENT_TYPE, kind.to_owned()),
            (header::CONTENT_LENGTH, left.to_string()),
            // L'adresse porte la version du moteur : un nouveau client a une autre adresse.
            (
                header::CACHE_CONTROL,
                "private, max-age=31536000, immutable".to_owned(),
            ),
            (header::VARY, "accept-encoding".to_owned()),
        ],
        Body::new(FileBody { file: opened, left }),
    )
        .into_response();
    if packed {
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    Ok(response)
}

/// Morceau demandé par `Range` : premier octet et longueur. Une vidéo ne se lit pas sans, sur
/// iPhone.
fn range(headers: &HeaderMap, size: u64) -> Option<(u64, u64)> {
    let text = headers.get(header::RANGE)?.to_str().ok()?;
    let (from, to) = text.strip_prefix("bytes=")?.split_once('-')?;
    let last = size.checked_sub(1)?;
    let (from, to) = match (from.parse::<u64>().ok(), to.parse::<u64>().ok()) {
        (Some(from), to) => (from, to.unwrap_or(last).min(last)),
        (None, Some(n)) if n > 0 => (size.saturating_sub(n), last),
        _ => return None,
    };
    (from <= to).then(|| (from, to + 1 - from))
}

async fn send(file: Served, headers: &HeaderMap) -> Reply {
    let (path, size, kind) = match file {
        Served::Text(text) => {
            return Ok(([(header::CONTENT_TYPE, "application/json")], text).into_response());
        }
        Served::File(path, size, kind) => (path, size, kind),
    };
    // Rangé sous son empreinte : le nom dit le contenu.
    let tag = format!(
        "\"{}\"",
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    let same = |v: &HeaderValue| v.as_bytes() == tag.as_bytes();
    if headers.get(header::IF_NONE_MATCH).is_some_and(same) {
        return Ok((StatusCode::NOT_MODIFIED, [(header::ETAG, tag)]).into_response());
    }
    let part = range(headers, size);
    let (from, left) = part.unwrap_or((0, size));
    let mut file = open(&path).await?;
    if from > 0 {
        let sought = file.seek(std::io::SeekFrom::Start(from)).await;
        sought.map_err(|e| Failure(TeamError::file(&path, e)))?;
    }
    let mut response = (
        [
            (header::CONTENT_TYPE, kind),
            (header::CONTENT_LENGTH, left.to_string()),
            (header::ACCEPT_RANGES, "bytes".to_owned()),
            (header::CACHE_CONTROL, "private, no-cache".to_owned()),
            (header::ETAG, tag),
        ],
        Body::new(FileBody { file, left }),
    )
        .into_response();
    if part.is_some() {
        *response.status_mut() = StatusCode::PARTIAL_CONTENT;
        let shown = format!("bytes {from}-{}/{size}", from + left - 1);
        if let Ok(value) = HeaderValue::from_str(&shown) {
            response.headers_mut().insert(header::CONTENT_RANGE, value);
        }
    }
    Ok(response)
}

async fn open(path: &Path) -> Result<tokio::fs::File, Failure> {
    tokio::fs::File::open(path)
        .await
        .map_err(|e| Failure(TeamError::file(path, e)))
}

/// Partie en cours : relie la page au serveur de jeu, qui n'écoute que cette machine. Une seule
/// adresse et un seul port à ouvrir, chiffrés comme le panneau.
async fn tunnel(State(app): State<App>, UrlPath(key): Key, mut request: Request) -> Reply {
    let port = run(&app, move |t: &Team| t.demo_port(&key)).await?;
    let refuse = |why: &str| Failure(TeamError::Invalid(why.to_owned()));
    let secret = (request.headers())
        .get(header::SEC_WEBSOCKET_KEY)
        .and_then(|v| v.to_str().ok())
        .filter(|v| v.len() < 64)
        .ok_or_else(|| refuse("adresse réservée au jeu : ouvrir la page de la démo"))?
        .to_owned();
    let query = request.uri().query().unwrap_or_default().to_owned();
    let upgrade = (request.extensions_mut())
        .remove::<OnUpgrade>()
        .ok_or_else(|| refuse("connexion de jeu attendue"))?;
    let seat = (app.tunnels.clone().try_acquire_owned())
        .map_err(|_| Failure(TeamError::Conflict("trop de joueurs en ce moment".into())))?;
    let ask = format!(
        "GET /?{query} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\n\
         Connection: Upgrade\r\nSec-WebSocket-Key: {secret}\r\nSec-WebSocket-Version: 13\r\n\r\n"
    );
    let greeting = tokio::time::timeout(Duration::from_secs(10), greet(port, &ask));
    let broken = |e: String| Failure(TeamError::Network(format!("jeu injoignable : {e}")));
    let (mut game, accept, early) = greeting
        .await
        .map_err(|_| broken("pas de réponse".to_owned()))?
        .map_err(|e| broken(e.to_string()))?;
    tokio::spawn(async move {
        let _seat = seat;
        let Ok(player) = upgrade.await else { return };
        let mut player = TokioIo::new(player);
        if player.write_all(&early).await.is_ok() {
            let _ = tokio::io::copy_bidirectional(&mut player, &mut game).await;
        }
    });
    Ok((
        StatusCode::SWITCHING_PROTOCOLS,
        [
            (header::UPGRADE, "websocket".to_owned()),
            (header::CONNECTION, "Upgrade".to_owned()),
            (header::SEC_WEBSOCKET_ACCEPT, accept),
        ],
    )
        .into_response())
}

/// Ouvre la connexion au jeu ; rend sa clé d'acceptation et ce qu'il a déjà envoyé.
async fn greet(port: u16, ask: &str) -> std::io::Result<(TcpStream, String, Vec<u8>)> {
    let bad = |why: &str| std::io::Error::other(why.to_owned());
    let mut game = TcpStream::connect(("127.0.0.1", port)).await?;
    game.set_nodelay(true)?;
    game.write_all(ask.as_bytes()).await?;
    let mut head = Vec::with_capacity(512);
    let end = loop {
        if let Some(i) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        if head.len() > MAX_HEAD || game.read_buf(&mut head).await? == 0 {
            return Err(bad("réponse incomplète"));
        }
    };
    let early = head.split_off(end + 4);
    let head = String::from_utf8_lossy(&head);
    let mut lines = head.lines();
    if !lines.next().is_some_and(|l| l.contains(" 101 ")) {
        return Err(bad("entrée refusée"));
    }
    let accept = lines.find_map(|l| {
        let (name, value) = l.split_once(':')?;
        name.eq_ignore_ascii_case("sec-websocket-accept")
            .then(|| value.trim().to_owned())
    });
    Ok((game, accept.ok_or_else(|| bad("réponse inconnue"))?, early))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges() {
        let ask = |v: &'static str| {
            let mut h = HeaderMap::new();
            h.insert(header::RANGE, HeaderValue::from_static(v));
            range(&h, 100)
        };
        assert_eq!(ask("bytes=0-"), Some((0, 100)));
        assert_eq!(ask("bytes=10-19"), Some((10, 10)));
        assert_eq!(ask("bytes=90-500"), Some((90, 10)));
        assert_eq!(ask("bytes=-5"), Some((95, 5)));
        for bad in ["bytes=200-", "bytes=9-3", "lignes=1-2", "bytes=a-b"] {
            assert_eq!(ask(bad), None, "{bad}");
        }
    }
}
