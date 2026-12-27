//! Partie navigateur (wasm32) : transport, rendu WebGPU, clavier, boucle d'images.
//!
//! La page passe le serveur dans son adresse :
//! `index.html?wt=https://IP:PORT&wt_socket=N&cert=HEX&ws=ws://IP:PORT&ws_socket=M&name=Léa`
//! (le serveur l'affiche au démarrage, voir `NetServer::web_access`). WebTransport est pris
//! s'il est disponible, sinon WebSocket. L'état est publié dans `window.__toile` (JSON) pour
//! les tests et la console. `&backend=webgl` force WebGL2 (sinon WebGPU d'abord),
//! `&assets=URL` change le dossier des images et modèles (`assets/` à côté de la page).
//!
//! Partie d'un ami : `?code=8E9EC9#SECRET` (voir [`crate::friends`]).
//!
//! Serveur en mode sécurisé : `wt_token=HEX&cert=HEX` (WebTransport) ou `ws_token=HEX`
//! (WebSocket), jeton émis pour ce joueur par l'outil d'admin `admin_connect_token` ; le
//! jeton porte l'adresse du serveur, `wt` / `ws` ne sont alors plus utiles.

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::Duration;

use renet2_netcode::{
    ClientAuthentication, ConnectToken, NetcodeClientTransport, ServerCertHash,
    WebServerDestination, WebSocketClient, WebSocketClientConfig, WebTransportClient,
    WebTransportClientConfig, webtransport_is_available,
};
use se_invite::peer::GuestState;
use se_net::{
    BUTTON_WALK_CROUCH, BUTTON_WALK_JUMP, BUTTON_WALK_SPRINT, MoveInput, NETCODE_PROTOCOL_ID,
};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use crate::SessionState;
use crate::bench::Bench;
use crate::canvas::Renderer;
use crate::friends::Friends;
use crate::loading::{LoadingPage, Now};
use crate::log;
use crate::retry::Retry;
use crate::screens::Screens;
use crate::session::WebSession;
use crate::sound::Sounds;

fn now() -> Duration {
    Duration::from_secs_f64(js_sys::Date::now() / 1000.0)
}

/// Point d'entrée appelé par `se_web.js` au chargement de la page.
#[wasm_bindgen(start)]
pub fn start() {
    // Une panique Rust s'affiche dans la console et dans `__toile` (sinon la page se fige
    // sans rien dire).
    std::panic::set_hook(Box::new(|info| {
        let text = format!("panique : {info}");
        log(&format!("Toile : {text}"));
        set_hud(&format!("Erreur : {text}"));
        publish(&serde_json::json!({ "state": "error", "reason": text }).to_string());
    }));
    wasm_bindgen_futures::spawn_local(async {
        if let Err(e) = run().await {
            let text = e.as_string().unwrap_or_else(|| format!("{e:?}"));
            log(&format!("Toile : {text}"));
            set_hud(&format!("Erreur : {text}"));
            publish(&serde_json::json!({ "state": "error", "reason": text }).to_string());
        }
    });
}

fn param(params: &web_sys::UrlSearchParams, name: &str) -> Option<String> {
    params.get(name).filter(|v| !v.is_empty())
}

fn set_hud(text: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("hud"))
    {
        el.set_text_content(Some(text));
    }
}

/// Messages du serveur au joueur, au-dessus du jeu (`<div id="messages">`, une ligne chacun).
fn set_messages(text: &str) {
    if let Some(el) = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.get_element_by_id("messages"))
        && el.text_content().as_deref() != Some(text)
    {
        el.set_text_content(Some(text));
    }
}

/// Ligne de saisie du chat (`<input id="chat">`).
fn chat_line() -> Option<web_sys::HtmlInputElement> {
    let document = web_sys::window()?.document()?;
    document.get_element_by_id("chat")?.dyn_into().ok()
}

/// Entrée envoie la ligne, Échap l'abandonne ; pendant la saisie, aucune touche ne va au jeu.
fn listen_chat(gestures: &Rc<RefCell<Gestures>>) -> Result<(), JsValue> {
    let Some(line) = chat_line() else {
        return Ok(());
    };
    let (gestures, field) = (gestures.clone(), line.clone());
    let closure =
        Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
            e.stop_propagation();
            // Entrée choisit aussi un mot dans la liste d'un clavier japonais ou chinois.
            let send = e.key() == "Enter" && !e.is_composing();
            if send {
                gestures.borrow_mut().chat.push(field.value());
            }
            if send || e.key() == "Escape" {
                field.set_value("");
                let _ = field.blur();
            }
        });
    line.add_event_listener_with_callback("keydown", closure.as_ref().unchecked_ref())?;
    closure.forget();
    Ok(())
}

/// Mémoire de l'onglet : elle survit à un rechargement, sans être partagée entre deux onglets
/// (deux joueurs du même ordinateur ne se volent pas leur partie).
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.session_storage().ok()?
}

/// Mémoire du navigateur pour ce site : réglages du joueur, gardés d'une partie à l'autre.
pub(crate) fn settings() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}

/// Place des réglages du joueur dans [`settings`].
const SETTINGS_KEY: &str = "se-reglages";

/// Glissement (px) d'un doigt à partir duquel le joueur avance.
const TOUCH_DEAD_ZONE: f32 = 18.0;

/// Geste de la souris ou d'un doigt.
struct Pointer {
    kind: &'static str,
    id: i32,
    /// Place dans la page (px CSS).
    at: glam::Vec2,
    touch: bool,
}

/// Ce que le joueur a fait depuis la dernière image.
#[derive(Default)]
struct Gestures {
    /// Touches pressées : place sur le clavier, texte.
    pressed: Vec<(String, String)>,
    pointers: Vec<Pointer>,
    /// Lignes de chat à envoyer.
    chat: Vec<String>,
    /// La page a perdu le clavier et les doigts.
    released: bool,
    /// Un menu est ouvert : la page ne garde aucune touche pour elle.
    menu: bool,
}

/// Doigts posés : le premier glisse pour marcher, un second doigt fait sauter.
#[derive(Default)]
struct Touch {
    walk: Option<(i32, glam::Vec2)>,
    drag: glam::Vec2,
    jump: Option<i32>,
}

impl Touch {
    fn event(&mut self, kind: &str, id: i32, at: glam::Vec2) {
        match (kind, self.walk) {
            ("pointerdown", None) => {
                (self.walk, self.drag) = (Some((id, at)), glam::Vec2::ZERO);
            }
            ("pointerdown", Some(_)) => self.jump = Some(id),
            ("pointermove", Some((finger, from))) if finger == id => self.drag = at - from,
            ("pointerup" | "pointercancel", walk) => {
                if walk.is_some_and(|(finger, _)| finger == id) {
                    (self.walk, self.drag) = (None, glam::Vec2::ZERO);
                }
                if self.jump == Some(id) {
                    self.jump = None;
                }
            }
            _ => {}
        }
    }

    /// Direction (Y vers le haut), dans l'une des huit directions du clavier.
    fn direction(&self) -> (i8, i8) {
        if self.drag.length() < TOUCH_DEAD_ZONE {
            return (0, 0);
        }
        let d = self.drag.normalize();
        // Moitié d'un quart de tour entre deux directions.
        let axis = |v: f32| if v.abs() < 0.383 { 0 } else { v.signum() as i8 };
        (axis(d.x), -axis(d.y))
    }
}

fn publish(json: &str) {
    if let Some(window) = web_sys::window() {
        let _ = js_sys::Reflect::set(&window, &"__toile".into(), &JsValue::from_str(json));
    }
}

fn hex_bytes(hex: &str) -> Option<Vec<u8>> {
    (0..hex.len())
        .step_by(2)
        .map(|i| {
            hex.get(i..i + 2)
                .and_then(|b| u8::from_str_radix(b, 16).ok())
        })
        .collect()
}

fn hex_hash(hex: &str) -> Option<ServerCertHash> {
    ServerCertHash::try_from(hex_bytes(hex)?).ok()
}

/// Ouvre WebTransport si possible, sinon WebSocket, et le transport `netcode` par-dessus.
/// `attempt` : 0 au départ ; les tentatives impaires prennent l'autre transport s'il existe.
/// Renvoie le transport, l'adresse `netcode` du serveur et le nom du transport.
fn open_transport(
    params: &web_sys::UrlSearchParams,
    attempt: u32,
    friends: Option<&mut Friends>,
) -> Result<(NetcodeClientTransport, std::net::SocketAddr, &'static str), JsValue> {
    if let Some(friends) = friends {
        return friends.transport(now());
    }
    let socket_of =
        |key: &str| -> u8 { param(params, key).and_then(|v| v.parse().ok()).unwrap_or(0) };
    let auth = |socket_id: u8, server_addr: std::net::SocketAddr| ClientAuthentication::Unsecure {
        socket_id,
        server_addr,
        client_id: (js_sys::Math::random() * 9.0e15) as u64 + 1,
        user_data: None,
        protocol_id: NETCODE_PROTOCOL_ID,
    };
    let fail = |e: renet2_netcode::NetcodeError| JsValue::from_str(&format!("transport : {e:?}"));
    // Mode sécurisé : le jeton désigne la socket et l'adresse du serveur.
    for (key, via) in [("wt_token", "WebTransport"), ("ws_token", "WebSocket")] {
        let Some(hex) = param(params, key) else {
            continue;
        };
        let bytes = hex_bytes(&hex).ok_or_else(|| format!("{key} : hexadécimal invalide"))?;
        let token = ConnectToken::read(&mut bytes.as_slice())
            .map_err(|e| format!("{key} : jeton illisible ({e:?}) ; en redemander un"))?;
        let addr = token
            .server_addresses
            .iter()
            .flatten()
            .next()
            .copied()
            .ok_or_else(|| format!("{key} : le jeton ne contient aucune adresse"))?;
        let auth = ClientAuthentication::Secure {
            connect_token: token,
        };
        let transport = if via == "WebTransport" {
            if !webtransport_is_available() {
                return Err("ce navigateur n'a pas WebTransport : demander un jeton « websocket » (ws_token)".into());
            }
            let hashes: Vec<ServerCertHash> = param(params, "cert")
                .and_then(|h| hex_hash(&h))
                .into_iter()
                .collect();
            let config =
                WebTransportClientConfig::new_with_certs(WebServerDestination::from(addr), hashes);
            NetcodeClientTransport::new(now(), auth, WebTransportClient::new(config))
                .map_err(fail)?
        } else {
            let server_url = url::Url::parse(&format!("ws://{addr}"))
                .map_err(|e| format!("adresse WebSocket {addr} : {e}"))?;
            let client = WebSocketClient::new(WebSocketClientConfig { server_url })
                .map_err(|e| format!("WebSocket : {e}"))?;
            NetcodeClientTransport::new(now(), auth, client).map_err(fail)?
        };
        return Ok((transport, addr, via));
    }
    let other = attempt % 2 == 1 && param(params, "ws").is_some();
    if let Some(url) = param(params, "wt")
        && webtransport_is_available()
        && !other
    {
        let url =
            url::Url::parse(&url).map_err(|e| format!("adresse WebTransport « {url} » : {e}"))?;
        let destination = WebServerDestination::from(url);
        let hashes: Vec<ServerCertHash> = param(params, "cert")
            .and_then(|h| hex_hash(&h))
            .into_iter()
            .collect();
        let config = WebTransportClientConfig::new_with_certs(destination, hashes);
        let client = WebTransportClient::new(config);
        let addr = client.server_address();
        let transport =
            NetcodeClientTransport::new(now(), auth(socket_of("wt_socket"), addr), client)
                .map_err(fail)?;
        return Ok((transport, addr, "WebTransport"));
    }
    if let Some(url) = param(params, "ws") {
        let server_url =
            url::Url::parse(&url).map_err(|e| format!("adresse WebSocket « {url} » : {e}"))?;
        let client = WebSocketClient::new(WebSocketClientConfig { server_url })
            .map_err(|e| format!("WebSocket : {e}"))?;
        let addr = client.server_address();
        let transport =
            NetcodeClientTransport::new(now(), auth(socket_of("ws_socket"), addr), client)
                .map_err(fail)?;
        return Ok((transport, addr, "WebSocket"));
    }
    Err("ce jeu se joue en ligne et la page ne connaît pas son serveur. Joueur : ouvrir le lien donné par le créateur du jeu. Créateur : ajouter à l'adresse ?ws=ws://IP:PORT, affiché par le serveur au démarrage".into())
}

/// Sans image depuis ce délai (ms), le minuteur de secours fait tourner le réseau.
const KEEP_ALIVE_AFTER_MS: f64 = 150.0;
/// Période du minuteur de secours (ms) ; le navigateur la ralentit à 1 s dans un onglet caché.
const KEEP_ALIVE_EVERY_MS: i32 = 50;

/// Rappel `requestAnimationFrame`.
type FrameCallback = Closure<dyn FnMut(f64)>;

/// Connexion de remplacement, essayée pendant que la dernière image reste à l'écran.
struct Attempt {
    session: WebSession,
    transport: NetcodeClientTransport,
    via: &'static str,
}

struct App {
    session: WebSession,
    transport: NetcodeClientTransport,
    /// Réglages de la page, pour rouvrir la connexion.
    params: web_sys::UrlSearchParams,
    /// Partie rejointe par un code.
    friends: Option<Friends>,
    retry: Retry,
    attempt: Option<Attempt>,
    renderer: Renderer,
    keys: Rc<RefCell<HashSet<String>>>,
    touch: Touch,
    gestures: Rc<RefCell<Gestures>>,
    screens: Screens,
    loading: Option<LoadingPage>,
    /// Le joueur a choisi « Quitter ».
    quit: bool,
    sounds: Rc<RefCell<Sounds>>,
    /// Place du jeton de la partie dans la mémoire de l'onglet.
    token_key: String,
    /// Mesure de fluidité demandée (`&bench=SECONDES`).
    bench: Option<Bench>,
    /// Affiche l'état technique (`&debug=1`).
    debug: bool,
    last: f64,
    via: &'static str,
    frames: u32,
    /// Temps passé dans la partie (s).
    played: f32,
    shown_text: String,
}

/// Une étape du réseau et de la partie.
fn drive(
    session: &mut WebSession,
    transport: &mut NetcodeClientTransport,
    dt: Duration,
    input: MoveInput,
) {
    if let Err(e) = transport.update(dt, &mut session.client) {
        session.lost(format!("{e:?}"));
    }
    session.update(dt, input);
    if transport.is_disconnected() {
        // La raison du canal (renet) d'abord : c'est elle qui dit pourquoi le client
        // a fermé la connexion (mémoire d'un canal pleine, message invalide…).
        let reason = match (
            session.client.disconnect_reason(),
            transport.disconnect_reason(),
        ) {
            (Some(r), _) => format!("{r:?}"),
            (None, Some(r)) => format!("{r:?}"),
            (None, None) => "connexion fermée".to_owned(),
        };
        session.lost(reason);
    }
    if let Err(e) = transport.send_packets(&mut session.client) {
        session.lost(format!("{e:?}"));
    }
}

impl App {
    fn input(&self) -> MoveInput {
        if self.screens.takes_input() {
            return MoveInput::default();
        }
        let keys = self.keys.borrow();
        let held = |codes: &[&str]| codes.iter().any(|c| keys.contains(*c));
        let x = i8::from(held(&["ArrowRight", "KeyD"])) - i8::from(held(&["ArrowLeft", "KeyA"]));
        let y = i8::from(held(&["ArrowUp", "KeyW"])) - i8::from(held(&["ArrowDown", "KeyS"]));
        let mut buttons = 0;
        if held(&["Space"]) {
            buttons |= BUTTON_WALK_JUMP;
        }
        if held(&["ControlLeft", "KeyC"]) {
            buttons |= BUTTON_WALK_CROUCH;
        }
        if held(&["ShiftLeft", "ShiftRight"]) {
            buttons |= BUTTON_WALK_SPRINT;
        }
        let touch = &self.touch;
        if touch.jump.is_some() {
            buttons |= BUTTON_WALK_JUMP;
        }
        let (tx, ty) = touch.direction();
        MoveInput::new((x + tx).clamp(-1, 1), (y + ty).clamp(-1, 1)).with_buttons(buttons)
    }

    /// Réseau et partie, sans dessin : appelé à chaque image, et par le minuteur de secours
    /// quand l'onglet ne dessine plus (onglet caché, image très lente). Renvoie le pas écoulé.
    fn step(&mut self, time: f64) -> Duration {
        let dt = Duration::from_secs_f64(((time - self.last) / 1000.0).clamp(0.0, 0.25));
        self.last = time;
        let input = self.input();
        if let Some(friends) = &mut self.friends {
            friends.turn(now());
            if friends.has_moved() {
                self.session.lost("l'hôte est parti");
            }
        }
        drive(&mut self.session, &mut self.transport, dt, input);
        if !self.quit {
            self.reconnect(time, dt);
        }
        if let Some(friends) = &mut self.friends {
            friends.turn(now());
        }
        dt
    }

    /// Connexion coupée : en ouvre une autre avec le jeton de la partie, sans rien demander au
    /// joueur, et la prend dès qu'elle montre son personnage.
    fn reconnect(&mut self, now: f64, dt: Duration) {
        if !matches!(self.session.state(), SessionState::Disconnected(_)) {
            self.retry.done();
            self.attempt = None;
            return;
        }
        if let Some(mut attempt) = self.attempt.take() {
            let (session, transport) = (&mut attempt.session, &mut attempt.transport);
            drive(session, transport, dt, MoveInput::default());
            match session.state() {
                SessionState::Disconnected(reason) => {
                    log(&format!("Toile : reconnexion ({}) : {reason}", attempt.via));
                    self.retry.failed(now);
                }
                // Un refus s'affiche tel quel (serveur plein, version…).
                SessionState::Rejected(_) => self.take(attempt),
                SessionState::Connected if session.scene().own().is_some() => self.take(attempt),
                state => {
                    // En file d'attente ou à l'accueil : le serveur est là.
                    if *state == SessionState::Connected || session.client.is_connected() {
                        self.retry.answered(now);
                    }
                    self.attempt = Some(attempt);
                }
            }
            if !matches!(self.session.state(), SessionState::Disconnected(_)) {
                return;
            }
        }
        if let Some(number) = self.retry.due(now) {
            match open_transport(&self.params, number, self.friends.as_mut()) {
                Ok((transport, _, via)) => {
                    self.attempt = Some(Attempt {
                        session: self.session.again(via == "WebSocket"),
                        transport,
                        via,
                    });
                }
                Err(e) => {
                    log(&format!("Toile : reconnexion : {e:?}"));
                    self.retry.failed(now);
                }
            }
        }
    }

    fn take(&mut self, attempt: Attempt) {
        log(&format!("Toile : reconnecté par {}", attempt.via));
        self.session = attempt.session;
        self.transport = attempt.transport;
        self.via = attempt.via;
        self.retry.done();
    }

    fn frame(&mut self, time: f64) {
        self.play_gestures();
        let dt = self.step(time);
        self.renderer.request_files(self.session.wanted_files());
        self.renderer.request_files(self.screens.wanted());
        for (path, content) in self.renderer.take_files() {
            if self.screens.give(&path, &content) {
                continue;
            }
            if let Err(e) = &content {
                log(&format!("Toile : {e}"));
            }
            self.session.give_file(&path, content);
        }
        let scene = self.session.scene();
        self.play_screens(dt.as_secs_f32());
        self.play_loading(&scene, dt.as_secs_f64());
        let screens = self.screens.flow().filter(|_| !self.covered());
        self.renderer.draw(&scene, dt.as_secs_f32(), screens);
        self.frames += 1;
        self.sounds.borrow_mut().update(&scene.sounds());
        if self.frames % 10 == 1 {
            let status = self.session.status();
            let mut json = serde_json::to_value(&status).unwrap_or_default();
            json["transport"] = self.via.into();
            json["backend"] = self.renderer.backend.clone().into();
            json["render"] = serde_json::to_value(&self.renderer.report).unwrap_or_default();
            json["frames"] = self.frames.into();
            json["view"] = serde_json::to_value(self.renderer.view).unwrap_or_default();
            json["place"] = (scene.own())
                .map(|e| match e.transform3d {
                    Some(t) => serde_json::json!(t.position()),
                    None => serde_json::json!(e.transform.translation),
                })
                .unwrap_or_default();
            json["widgets"] = serde_json::json!(self.screens.widgets());
            json["screens"] = self
                .screens
                .flow()
                .map(|f| f.stack())
                .unwrap_or_default()
                .into();
            json["sounds"] = self.sounds.borrow().playing().into();
            json["notes"] = self.session.notes().map(|n| n.text.clone()).collect();
            if let Some(loading) = &self.loading {
                json["loading"] = loading.snapshot();
            }
            publish(&json.to_string());
            if let (Some(token), Some(storage)) = (self.session.token(), storage()) {
                let _ = storage.set_item(&self.token_key, token);
            }
        }
        self.show_text(scene.entities.len(), dt.as_secs_f32());
        self.measure(time, scene.own().is_some() && !self.covered());
    }

    /// Le jeu est caché par son écran de chargement.
    fn covered(&self) -> bool {
        self.loading.as_ref().is_some_and(LoadingPage::covers)
    }

    /// Écran de chargement : avancement, échecs et réponses du joueur.
    fn play_loading(&mut self, scene: &crate::session::WebScene, seconds: f64) {
        let Some(loading) = &mut self.loading else {
            return;
        };
        let now = Now {
            state: self.session.state(),
            world: (scene.own().is_some(), !scene.entities.is_empty()),
            files: self.renderer.files(),
            size: self.renderer.size(),
        };
        let answer = loading.frame(&mut self.renderer.cover, &now, seconds);
        for message in loading.messages.drain(..) {
            log(&format!("Toile : {message}"));
        }
        if std::mem::take(&mut loading.real_light) {
            self.renderer.post = self.renderer.post.for_real_light();
        }
        if answer == Some(se_loading::Answer::Retry) {
            // Fichiers absents redemandés ; serveur muet : nouvel essai tout de suite.
            self.renderer.retry_failed();
            if !matches!(self.session.state(), SessionState::Connected) {
                self.attempt = None;
                self.retry.done();
                if let SessionState::Rejected(_) = self.session.state() {
                    self.session.lost("nouvel essai".to_owned());
                }
            }
        }
        if !loading.covers() && self.renderer.cover.is_none() {
            self.loading = None;
        }
    }

    /// Touches et gestes depuis la dernière image : d'abord pour les écrans, sinon pour le jeu.
    fn play_gestures(&mut self) {
        let (pressed, pointers, chat, released) = {
            let mut gestures = self.gestures.borrow_mut();
            (
                std::mem::take(&mut gestures.pressed),
                std::mem::take(&mut gestures.pointers),
                std::mem::take(&mut gestures.chat),
                std::mem::take(&mut gestures.released),
            )
        };
        if released {
            self.touch = Touch::default();
        }
        for line in chat {
            self.session.send_chat(&line);
        }
        if let Some(loading) = self.loading.as_mut().filter(|l| l.covers()) {
            pressed.iter().for_each(|(code, _)| loading.key(code));
            let (page, size) = (self.renderer.page_size(), self.renderer.size());
            for p in pointers {
                loading.pointer(p.at / page, p.kind == "pointerdown", size);
            }
            self.keys.borrow_mut().clear();
            return;
        }
        for (code, key) in pressed {
            if self.screens.key(&code, &key) {
                // Une touche prise par un menu ne fait pas avancer le joueur quand il se ferme.
                self.keys.borrow_mut().remove(&code);
            } else if code == "Enter" {
                // Comme sur PC : Entrée ouvre le chat.
                if let Some(line) = chat_line() {
                    let _ = line.focus();
                }
            }
        }
        for pointer in pointers {
            let down = pointer.kind == "pointerdown";
            let taken = self
                .screens
                .pointer(pointer.at / self.renderer.page_size(), down);
            // Un doigt déjà posé sur le jeu se lève aussi pour lui.
            if pointer.touch && !(taken && down) {
                self.touch.event(pointer.kind, pointer.id, pointer.at);
            }
        }
        if self.screens.takes_input() {
            self.touch = Touch::default();
        }
    }

    /// Écrans du jeu : ordres du serveur, valeurs liées, boutons du joueur.
    fn play_screens(&mut self, dt: f32) {
        for order in self.session.take_screen_orders() {
            self.screens.order(order);
        }
        let session = &self.session;
        let size = self.renderer.size();
        let events = self.screens.frame(size, dt, &|path| session.resolve(path));
        for error in self.screens.take_errors() {
            log(&format!("Toile : {error}"));
        }
        for event in &events {
            if let se_ui::FlowEvent::Action { action, screen, .. } = event {
                log(&format!("Toile : action « {action} » (écran {screen})"));
            }
        }
        for message in se_ui::orders::report(&events) {
            self.session.tell_scripts(message);
        }
        if let Some(saved) = self.screens.take_saved()
            && let Some(storage) = settings()
        {
            let _ = storage.set_item(SETTINGS_KEY, &saved);
        }
        self.sounds.borrow_mut().volume = self.screens.volume();
        self.gestures.borrow_mut().menu = self.screens.takes_input();
        let quit = events
            .iter()
            .any(|e| matches!(e, se_ui::FlowEvent::Action { action, .. } if action == "quit"));
        if quit && !self.quit {
            self.quit = true;
            self.leave();
        }
    }

    /// Chronomètre l'image ; à la fin, envoie le résultat au programme qui a ouvert la page.
    fn measure(&mut self, time: f64, playing: bool) {
        let (Some(bench), Some(window)) = (&mut self.bench, web_sys::window()) else {
            return;
        };
        let cpu = window.performance().map_or(0.0, |p| p.now() - time);
        let loading = self.renderer.report.loading > 0;
        let Some(result) = bench.frame(time, cpu, playing, loading) else {
            return;
        };
        let (width, height) = self.renderer.size();
        let text = serde_json::json!({
            "bench": result,
            "backend": self.renderer.backend,
            "adapter": self.renderer.adapter,
            "size": [width, height],
            "render": self.renderer.report,
        })
        .to_string();
        log(&format!("Toile : mesure {text}"));
        let _ = window
            .navigator()
            .send_beacon_with_opt_str("/mesure", Some(&text));
    }

    /// Bandeau du bas (état de la partie, touches au début) et messages du serveur.
    fn show_text(&mut self, entities: usize, dt: f32) {
        let playing = self.session.state() == &SessionState::Connected;
        if playing && !self.covered() {
            self.played += dt;
        }
        let mut text = match self.session.state() {
            _ if self.quit => {
                "Vous avez quitté la partie. Recharger la page pour y revenir.".to_owned()
            }
            _ if let Some(text) = self.friends.as_ref().and_then(Friends::text) => text,
            SessionState::Connecting => "Connexion au jeu…".to_owned(),
            SessionState::Disconnected(_) if !self.retry.gave_up(self.last) => {
                if self.session.token().is_some() {
                    "Connexion perdue, reprise de la partie…".to_owned()
                } else {
                    "Le serveur ne répond pas encore, nouvel essai…".to_owned()
                }
            }
            SessionState::Connected if self.renderer.lacks_3d() => {
                "Ce jeu est en 3D et ce navigateur ne sait pas l'afficher : vue simplifiée. \
                 Ouvrir la page avec une version récente de Chrome, Edge, Firefox ou Safari."
                    .to_owned()
            }
            SessionState::Connected if self.played < HELP_SECONDS => {
                "Flèches ou ZQSD pour bouger, Espace pour sauter, C pour s'accroupir, \
                 Entrée pour écrire aux autres. \
                 Sur un écran tactile : glisser un doigt pour marcher, toucher avec un second pour \
                 sauter."
                    .to_owned()
            }
            SessionState::Connected => String::new(),
            SessionState::Rejected(r) => format!("Entrée refusée : {r}"),
            SessionState::Disconnected(r) => {
                format!("Connexion perdue. Recharger la page pour reprendre la partie. ({r})")
            }
        };
        if self.debug {
            text = format!(
                "{} · {} · {entities} entité(s) · {text}",
                self.via, self.renderer.backend
            );
        }
        if self.covered() && self.renderer.cover.is_some() && !self.debug {
            // L'écran de chargement le dit déjà.
            text.clear();
        }
        if text != self.shown_text {
            set_hud(&text);
            self.shown_text = text;
        }
        let notes: Vec<&str> = self.session.notes().map(|n| n.text.as_str()).collect();
        set_messages(&notes.join("\n"));
    }

    /// La page se ferme ou se recharge : le serveur libère la place tout de suite, et la partie
    /// peut être reprise.
    fn leave(&mut self) {
        self.session.client.disconnect();
        let _ = self
            .transport
            .update(Duration::ZERO, &mut self.session.client);
        self.transport.disconnect();
        if let Some(friends) = &mut self.friends {
            friends.leave(now());
        }
    }
}

/// Laisse la page vivre `ms` millisecondes.
async fn pause(ms: i32) {
    let wait = js_sys::Promise::new(&mut |done, _| {
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(&done, ms);
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(wait).await;
}

/// Entre dans la partie d'un ami si l'adresse porte un code.
async fn join_friends(
    params: &web_sys::UrlSearchParams,
    secret: &str,
    name: &str,
) -> Result<Option<Friends>, JsValue> {
    let Some(code) = param(params, "code") else {
        return Ok(None);
    };
    let (relay, app) = (param(params, "relay"), param(params, "app"));
    let mut friends = Friends::join(
        &format!("?code={code}{secret}"),
        relay.as_deref(),
        app,
        name,
    )?;
    let mut said = String::new();
    loop {
        friends.turn(now());
        match friends.text() {
            None => return Ok(Some(friends)),
            Some(text) if matches!(friends.state(), GuestState::Failed(_)) => {
                return Err(text.into());
            }
            Some(text) if text != said => {
                set_hud(&text);
                said = text;
            }
            Some(_) => {}
        }
        pause(16).await;
    }
}

/// Durée d'affichage des touches au début d'une partie (s).
const HELP_SECONDS: f32 = 8.0;

async fn run() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("pas de fenêtre")?;
    let document = window.document().ok_or("pas de document")?;
    let params = web_sys::UrlSearchParams::new_with_str(&window.location().search()?)?;
    let canvas: web_sys::HtmlCanvasElement = document
        .get_element_by_id("toile")
        .ok_or("élément <canvas id=\"toile\"> introuvable")?
        .dyn_into()?;
    let webgl = param(&params, "backend").is_some_and(|b| b == "webgl");
    let assets = param(&params, "assets").unwrap_or_else(|| "assets/".to_owned());
    let renderer = Renderer::new(canvas, webgl, assets).await?;
    let name = param(&params, "name").unwrap_or_else(|| "Navigateur".to_owned());
    let secret = window.location().hash()?;
    let mut friends = join_friends(&params, &secret, &name).await?;
    let (transport, server_addr, via) = open_transport(&params, 0, friends.as_mut())?;
    log(&format!(
        "Toile : {via} vers {server_addr}, rendu {}",
        renderer.backend
    ));

    let keys = Rc::new(RefCell::new(HashSet::new()));
    let gestures = Rc::new(RefCell::new(Gestures::default()));
    for (event, down) in [("keydown", true), ("keyup", false)] {
        let (keys, gestures) = (keys.clone(), gestures.clone());
        let closure =
            Closure::<dyn FnMut(web_sys::KeyboardEvent)>::new(move |e: web_sys::KeyboardEvent| {
                let code = e.code();
                let mut gestures = gestures.borrow_mut();
                // Les raccourcis du navigateur (recharger, chercher…) restent à lui.
                let shortcut = e.ctrl_key() || e.meta_key() || e.alt_key();
                if code.starts_with("Arrow") || code == "Space" || (gestures.menu && !shortcut) {
                    e.prevent_default();
                }
                if down {
                    // AltGr écrit des lettres : il compte comme Ctrl + Alt.
                    if !shortcut || (e.ctrl_key() && e.alt_key()) {
                        gestures.pressed.push((code.clone(), e.key()));
                    }
                    keys.borrow_mut().insert(code);
                } else {
                    keys.borrow_mut().remove(&code);
                }
            });
        window.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    listen_chat(&gestures)?;

    // Fenêtre quittée touche enfoncée : le navigateur n'envoie jamais le relâchement.
    let held = keys.clone();
    let released = gestures.clone();
    let blur = Closure::<dyn FnMut()>::new(move || {
        held.borrow_mut().clear();
        released.borrow_mut().released = true;
    });
    window.add_event_listener_with_callback("blur", blur.as_ref().unchecked_ref())?;
    blur.forget();
    for event in ["pointerdown", "pointermove", "pointerup", "pointercancel"] {
        let gestures = gestures.clone();
        let closure =
            Closure::<dyn FnMut(web_sys::PointerEvent)>::new(move |e: web_sys::PointerEvent| {
                gestures.borrow_mut().pointers.push(Pointer {
                    kind: event,
                    id: e.pointer_id(),
                    at: glam::Vec2::new(e.client_x() as f32, e.client_y() as f32),
                    touch: e.pointer_type() == "touch",
                });
            });
        window.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())?;
        closure.forget();
    }
    let sounds = Rc::new(RefCell::new(Sounds::new(renderer.assets_base().to_owned())));
    for event in ["keydown", "pointerdown"] {
        let sounds = sounds.clone();
        let closure = Closure::<dyn FnMut()>::new(move || {
            if let Ok(mut sounds) = sounds.try_borrow_mut() {
                sounds.unlock();
            }
        });
        window.add_event_listener_with_callback(event, closure.as_ref().unchecked_ref())?;
        closure.forget();
    }

    // Même adresse de serveur : la partie laissée dans cet onglet reprend.
    let server = match &friends {
        Some(friends) => Some(friends.code()),
        None => ["wt", "ws"].iter().find_map(|key| param(&params, key)),
    };
    let token_key = format!("se-partie:{}:{name}", server.unwrap_or_default());
    let mut session = WebSession::new(name, via == "WebSocket");
    if let Some(token) = storage().and_then(|s| s.get_item(&token_key).ok().flatten()) {
        session.resume(token);
    }

    let title = document.title();
    let address = server_addr.to_string();
    let automatic = param(&params, "bench").is_some();
    let loading = LoadingPage::new(renderer.assets_base(), title, address, automatic)
        .map_err(|e| log(&format!("Toile : écran de chargement : {e}")))
        .ok();
    let app = Rc::new(RefCell::new(App {
        loading,
        session,
        transport,
        bench: param(&params, "bench")
            .and_then(|v| v.parse().ok())
            .map(Bench::new),
        debug: param(&params, "debug").is_some(),
        params,
        friends,
        retry: Retry::default(),
        attempt: None,
        renderer,
        keys,
        touch: Touch::default(),
        gestures,
        screens: Screens::new(
            settings()
                .and_then(|s| s.get_item(SETTINGS_KEY).ok().flatten())
                .as_deref(),
        ),
        quit: false,
        sounds,
        token_key,
        last: window.performance().map_or(0.0, |p| p.now()),
        via,
        frames: 0,
        played: 0.0,
        shown_text: String::new(),
    }));
    let app_net = app.clone();
    let app_leave = app.clone();
    let leave = Closure::<dyn FnMut()>::new(move || {
        if let Ok(mut app) = app_leave.try_borrow_mut() {
            app.leave();
        }
    });
    window.add_event_listener_with_callback("pagehide", leave.as_ref().unchecked_ref())?;
    leave.forget();
    // Boucle `requestAnimationFrame` : la fermeture se replanifie elle-même.
    let tick: Rc<RefCell<Option<FrameCallback>>> = Rc::new(RefCell::new(None));
    let again = tick.clone();
    *tick.borrow_mut() = Some(Closure::new(move |time: f64| {
        app.borrow_mut().frame(time);
        if let (Some(w), Some(cb)) = (web_sys::window(), again.borrow().as_ref()) {
            let _ = w.request_animation_frame(cb.as_ref().unchecked_ref());
        }
    }));
    if let Some(cb) = tick.borrow().as_ref() {
        window.request_animation_frame(cb.as_ref().unchecked_ref())?;
    }
    // Secours : le navigateur suspend `requestAnimationFrame` dans un onglet caché (et une
    // image peut être très lente). Sans paquets, le serveur coupe la connexion au bout de
    // quelques secondes ; ce minuteur fait tourner le réseau quand plus aucune image ne passe.
    let keep_alive = Closure::<dyn FnMut()>::new(move || {
        let Some(now) = web_sys::window()
            .and_then(|w| w.performance())
            .map(|p| p.now())
        else {
            return;
        };
        let Ok(mut app) = app_net.try_borrow_mut() else {
            return; // une image est en cours
        };
        if now - app.last > KEEP_ALIVE_AFTER_MS {
            app.step(now);
        }
    });
    window.set_interval_with_callback_and_timeout_and_arguments_0(
        keep_alive.as_ref().unchecked_ref(),
        KEEP_ALIVE_EVERY_MS,
    )?;
    keep_alive.forget();
    Ok(())
}
