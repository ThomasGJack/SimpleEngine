//! Administration du serveur de jeu (phase 39) : branche `se_admin` sur [`GameServer`].
//!
//! Trois portes d'entrée, **un seul code** ([`call`]) :
//! - l'IA, par les outils MCP `admin_*` (langage naturel : « bannis le bot qui triche ») ;
//! - la console web d'admin (`se_admin::AdminWeb`, 127.0.0.1, jeton) ;
//! - le panneau d'admin en jeu (message réseau `admin`, commandes `/ban nom 2h raison`).
//!
//! Chaque action est journalisée (journal IA du MCP ou journal d'admin), les rollbacks
//! passent par des `Command::SetComponent` (annulables), les bans sont écrits dans
//! `sanctions.json` et déclenchent une alerte Discord.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use se_admin::web::{METRICS_TOOL, STATE_TOOL};
use se_admin::{
    AdminCommand, AdminConfig, AdminPermission, AdminWeb, AlertLevel, AlertSink, ChatModerator,
    ChatVerdict, CheatGuard, CheatKind, Metric, PlayerHistory, SanctionKind, Sanctions, Verdict,
    admin_tool_defs, now_unix, render_metrics,
};
use se_command::{Command, CommandHistory, CommandSource};
use se_mcp::ToolContent;
use se_net::{NoticeKind, ServerEvent, ViewerInfo};
use serde_json::{Map, Value, json};

use crate::GameServer;

/// Options d'administration de [`crate::ServerSetup`].
#[derive(Debug, Clone, Default)]
pub struct AdminSetup {
    /// Fichier `admin.toml` (absent = aucun administrateur, console web désactivée).
    pub config: Option<PathBuf>,
    /// Dossier des données d'admin (`sanctions.json`) ; `None` = en mémoire seulement.
    pub data_dir: Option<PathBuf>,
    /// Port de la console web (remplace celui d'`admin.toml` ; 0 = choisi par le système).
    pub web_port: Option<u16>,
    /// Adresse d'écoute de la console web (`None` = `127.0.0.1`).
    pub web_bind: Option<IpAddr>,
    /// Ne pas démarrer la console web.
    pub no_web: bool,
}

/// Compteurs (métriques Prometheus).
#[derive(Debug, Clone, Copy, Default)]
pub struct AdminCounters {
    /// Expulsions.
    pub kicks: u64,
    /// Bans prononcés.
    pub bans: u64,
    /// Mutes prononcés.
    pub mutes: u64,
    /// Rollbacks appliqués.
    pub rollbacks: u64,
    /// Annonces envoyées.
    pub announces: u64,
    /// Connexions refusées pour ban.
    pub rejected_banned: u64,
    /// Triches détectées (phase 41).
    pub cheats: u64,
    /// Bans automatiques de l'anti-triche.
    pub auto_bans: u64,
    /// Messages du chat refusés (insultes, spam, muet).
    pub chat_blocked: u64,
    /// Signalements reçus.
    pub reports: u64,
}

/// État d'administration du serveur.
pub struct ServerAdmin {
    /// Configuration (`admin.toml`).
    pub config: AdminConfig,
    /// Bans et mutes (partagés avec le filtre d'entrée du réseau).
    pub sanctions: Arc<Mutex<Sanctions>>,
    /// États passés des joueurs (rollback).
    pub history: PlayerHistory,
    /// Alertes (Discord).
    pub alerts: AlertSink,
    /// Console web, si elle est démarrée.
    pub web: Option<AdminWeb>,
    /// Commandes appliquées par l'administration (rollbacks) : journal + undo.
    pub commands: CommandHistory,
    /// Compteurs.
    pub counters: AdminCounters,
    /// Anti-triche (phase 41).
    pub guard: CheatGuard,
    /// Modération du chat et signalements (phase 41).
    pub moderation: ChatModerator,
    /// Dossier des données d'admin (exports RGPD), s'il y en a un.
    pub data_dir: Option<PathBuf>,
    started: Instant,
    last_guard: Instant,
    /// Vaisseau où se trouvait chaque joueur au dernier contrôle (phase 170).
    aboard: HashMap<String, Option<glam::DVec3>>,
    last_data: Instant,
    next_history: Instant,
    next_checks: Instant,
}

/// Verrouille les sanctions (un verrou empoisonné reste utilisable : les données sont
/// toujours cohérentes, chaque modification étant atomique).
pub fn lock(sanctions: &Mutex<Sanctions>) -> MutexGuard<'_, Sanctions> {
    sanctions
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl ServerAdmin {
    /// Lit `admin.toml` et `sanctions.json`, démarre la console web si des administrateurs
    /// sont configurés.
    ///
    /// # Errors
    /// Fichier invalide, port de la console pris.
    pub fn start(setup: &AdminSetup, server_name: &str) -> Result<Self> {
        let config = match &setup.config {
            Some(path) => AdminConfig::load_or_default(path)?,
            None => AdminConfig::default(),
        };
        let sanctions = match &setup.data_dir {
            Some(dir) => Sanctions::open(&dir.join("sanctions.json"))?,
            None => Sanctions::in_memory(),
        };
        let alerts = AlertSink::from_env(server_name, &config.discord.webhook_env);
        let port = setup.web_port.unwrap_or(config.web.port);
        let web = if setup.no_web
            || config.admins.is_empty()
            || (port == 0 && setup.web_port.is_none())
        {
            None
        } else {
            let bind = setup.web_bind.unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST));
            Some(AdminWeb::start_on(config.clone(), bind, port).context("console web d'admin")?)
        };
        let now = Instant::now();
        Ok(Self {
            guard: CheatGuard::new(config.anticheat.clone()),
            moderation: ChatModerator::new(config.moderation.clone()),
            data_dir: setup.data_dir.clone(),
            started: now,
            last_guard: now,
            aboard: HashMap::new(),
            last_data: now,
            history: PlayerHistory::new(config.history_keep),
            config,
            sanctions: Arc::new(Mutex::new(sanctions)),
            alerts,
            web,
            commands: CommandHistory::default(),
            counters: AdminCounters::default(),
            next_history: now,
            next_checks: now + Duration::from_secs(5),
        })
    }

    /// Filtre d'entrée du réseau : refuse les joueurs bannis (nom ou jeton).
    pub fn join_filter(&self) -> se_net::JoinFilter {
        let sanctions = Arc::clone(&self.sanctions);
        Box::new(move |name, token| {
            let now = now_unix();
            lock(&sanctions)
                .ban_of(name, token, now)
                .map(|s| s.message(now))
        })
    }
}

type Out = Result<(Vec<ToolContent>, String), String>;

fn ok(value: Value, summary: String) -> Out {
    Ok((vec![ToolContent::Json(value)], summary))
}

fn str_arg<'a>(args: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    args.get(key).and_then(Value::as_str).map(str::trim)
}

/// `admin_connect_token` : jeton du mode sécurisé pour un joueur PC ou navigateur.
fn connect_token(game: &GameServer, args: &Map<String, Value>) -> Out {
    let transport = str_arg(args, "transport").unwrap_or("webtransport");
    let address = match str_arg(args, "address") {
        Some(a) => Some(a.parse::<std::net::SocketAddr>().map_err(|e| {
            format!("adresse « {a} » invalide ({e}) : attendu « ip:port », ex. 203.0.113.4:5002")
        })?),
        None => None,
    };
    let client_id = args
        .get("client_id")
        .and_then(Value::as_u64)
        .unwrap_or_else(se_net::random_client_id);
    let hex = |bytes: Vec<u8>| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let web = match transport {
        "udp" => None,
        "webtransport" => Some(se_net::WebTransportKind::WebTransport),
        "websocket" => Some(se_net::WebTransportKind::WebSocket),
        other => {
            return Err(format!(
                "transport « {other} » inconnu : webtransport, websocket ou udp"
            ));
        }
    };
    let token = match web {
        Some(kind) => game.net.issue_web_connect_token(client_id, kind, address),
        None => game.net.issue_connect_token(client_id),
    }
    .map_err(|e| e.to_string())?;
    let token = hex(token);
    let mut out = json!({
        "token": token,
        "client_id": client_id,
        "transport": transport,
        "expires_in_seconds": se_net::CONNECT_TOKEN_SECONDS,
    });
    if web.is_some() {
        let access = game.net.web_access();
        let mut query = match web {
            Some(se_net::WebTransportKind::WebSocket) => format!("ws_token={token}"),
            _ => format!("wt_token={token}"),
        };
        if web == Some(se_net::WebTransportKind::WebTransport)
            && let Some(cert) = &access.cert_hash
        {
            query.push_str(&format!("&cert={cert}"));
        }
        out["page_query"] = json!(query);
    }
    ok(
        out,
        format!("jeton {transport} émis pour le client {client_id}"),
    )
}

fn round1(v: f32) -> f64 {
    (f64::from(v) * 10.0).round() / 10.0
}

/// Cherche un joueur en jeu : ID d'entité, nom exact (casse ignorée), puis morceau de nom
/// s'il n'y a qu'un candidat.
fn find(game: &GameServer, wanted: &str) -> Result<ViewerInfo, String> {
    let all = game.net.viewers_info();
    let wanted = wanted.trim();
    if let Ok(id) = wanted.parse::<u32>()
        && let Some(v) = all.iter().find(|v| v.net_id == id)
    {
        return Ok(v.clone());
    }
    if let Some(v) = all.iter().find(|v| v.name.eq_ignore_ascii_case(wanted)) {
        return Ok(v.clone());
    }
    let lower = wanted.to_lowercase();
    let partial: Vec<&ViewerInfo> = all
        .iter()
        .filter(|v| v.name.to_lowercase().contains(&lower))
        .collect();
    match partial.as_slice() {
        [one] => Ok((*one).clone()),
        [] => {
            let names: Vec<&str> = all.iter().take(20).map(|v| v.name.as_str()).collect();
            Err(format!(
                "joueur « {wanted} » introuvable ; en jeu ({}) : {}{}",
                all.len(),
                if names.is_empty() {
                    "personne".to_owned()
                } else {
                    names.join(", ")
                },
                if all.len() > 20 { ", …" } else { "" }
            ))
        }
        many => Err(format!(
            "« {wanted} » est ambigu : {} ; préciser le nom ou l'ID",
            many.iter()
                .take(10)
                .map(|v| format!("{} (ID {})", v.name, v.net_id))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn player_row(game: &GameServer, v: &ViewerInfo, now: i64) -> Value {
    let world = &game.engine.world;
    let position = world
        .get::<se_ecs::Transform>(v.entity)
        .map(|t| [round1(t.translation.x), round1(t.translation.y)])
        .or_else(|| {
            world
                .get::<se_ecs::Transform3d>(v.entity)
                .map(|t| [round1(t.translation.x), round1(-t.translation.z)])
        })
        .unwrap_or([0.0, 0.0]);
    let inventory = world.get::<se_script::Data>(v.entity).map(|d| {
        d.0.get("inventaire")
            .cloned()
            .unwrap_or_else(|| Value::Object(d.0.clone()))
    });
    let admin = lock(&game.admin.sanctions);
    json!({
        "name": v.name,
        "id": v.net_id,
        "bot": v.bot,
        "position": position,
        "inventory": inventory,
        "banned": admin.ban_of(&v.name, v.token.as_deref(), now).is_some(),
        "muted": admin.mute_of(&v.name, v.token.as_deref(), now).is_some(),
        "history_points": game.admin.history.count(&v.name),
    })
}

fn sanctions_rows(game: &GameServer, now: i64) -> Vec<Value> {
    lock(&game.admin.sanctions)
        .active(now)
        .into_iter()
        .map(|s| {
            json!({
                "id": s.id,
                "kind": s.kind,
                "player": s.player,
                "reason": s.reason,
                "by": s.by,
                "at": s.at,
                "until": s.until,
                "remaining": s.until.map(|u| se_admin::sanctions::human_duration(u - now)),
            })
        })
        .collect()
}

/// Enregistre l'état des joueurs (rollback) et vérifie les seuils d'alerte. Appelé par
/// [`GameServer::poll`].
pub fn maintain(game: &mut GameServer) {
    watch_actions(game);
    guard_pass(game);
    let now = Instant::now();
    if now >= game.admin.next_history {
        game.admin.next_history =
            now + Duration::from_secs(u64::from(game.admin.config.history_interval));
        let unix = now_unix();
        let tick = game.engine.tick_count();
        for v in game.net.viewers_info() {
            if let Ok(components) = game
                .engine
                .registry
                .serialize_entity(&game.engine.world, v.entity)
            {
                game.admin.history.record(&v.name, unix, tick, &components);
            }
        }
        let config = &game.admin.config;
        let kept = i64::from(config.history_interval)
            .saturating_mul(i64::try_from(config.history_keep).unwrap_or(i64::MAX));
        game.admin.history.forget_absent(unix.saturating_sub(kept));
    }
    if now >= game.admin.next_checks {
        game.admin.next_checks = now + Duration::from_secs(5);
        let unix = now_unix();
        lock(&game.admin.sanctions).expire(unix);
        let metrics = game.metrics();
        if metrics.ticks > 100 && metrics.tick_ms_avg > game.admin.config.tick_alert_ms {
            game.admin.alerts.raise(
                unix,
                AlertLevel::Warning,
                "tick_slow",
                "Serveur surchargé",
                &format!(
                    "tick moyen {:.1} ms (seuil {:.0} ms), {} joueurs, {} bots",
                    metrics.tick_ms_avg,
                    game.admin.config.tick_alert_ms,
                    metrics.players,
                    metrics.bots
                ),
            );
        }
    }
}

/// Traite les événements réseau qui concernent l'administration (commandes du panneau en
/// jeu, refus de bannis).
pub fn on_events(game: &mut GameServer, events: &[ServerEvent]) {
    for event in events {
        match event {
            ServerEvent::AdminCommand {
                net_id,
                name,
                token,
                command,
                ..
            } => {
                if game.admin.config.authenticate(token).is_none() {
                    let t = game.admin.started.elapsed().as_secs_f64();
                    let verdicts = game.admin.guard.observe_admin_failure(now_unix(), t, name);
                    handle_verdicts(game, verdicts);
                }
                let reply = in_game_command(game, name, token, command);
                game.net.notify(*net_id, NoticeKind::Admin, &reply);
            }
            ServerEvent::Chat {
                net_id, name, text, ..
            } => on_chat(game, *net_id, name, text),
            ServerEvent::Report {
                net_id,
                name,
                target,
                reason,
            } => {
                let now = now_unix();
                let report = match game.admin.moderation.report(now, name, target, reason) {
                    Ok(report) => report,
                    Err(wait) => {
                        game.net.notify(
                            *net_id,
                            NoticeKind::Info,
                            &format!("Trop de signalements : réessaie dans {wait} s."),
                        );
                        continue;
                    }
                };
                game.admin.counters.reports += 1;
                game.net.notify(
                    *net_id,
                    NoticeKind::Info,
                    &format!("Signalement n° {} envoyé, merci.", report.id),
                );
                game.admin.alerts.raise(
                    now,
                    AlertLevel::Info,
                    "report",
                    &format!("{name} signale {target}"),
                    &report.reason,
                );
            }
            ServerEvent::Suspicious { name, what, .. } => {
                let t = game.admin.started.elapsed().as_secs_f64();
                let verdicts = game
                    .admin
                    .guard
                    .observe_malformed(now_unix(), t, name, what);
                handle_verdicts(game, verdicts);
            }
            ServerEvent::PlayerJoined { name, .. } => game.admin.guard.reset_motion(name),
            ServerEvent::Rejected {
                reason: se_net::RejectReason::Banned { .. },
                ..
            } => game.admin.counters.rejected_banned += 1,
            _ => {}
        }
    }
}

/// Phase 141 : gestes impossibles relevés par la validation des actions.
fn watch_actions(game: &mut GameServer) {
    let suspicions = game.actions.drain_suspicions();
    if suspicions.is_empty() {
        return;
    }
    let t = game.admin.started.elapsed().as_secs_f64();
    let mut verdicts = Vec::new();
    for s in suspicions {
        if let Some(viewer) = game.net.viewer_info(s.player) {
            verdicts.extend(game.admin.guard.observe_impossible_action(
                now_unix(),
                t,
                &viewer.name,
                &s.detail,
            ));
        }
    }
    handle_verdicts(game, verdicts);
}

/// Position d'une entité dans le plan de jeu (X, Y en 2D ; X, −Z en 3D).
fn plane_position(game: &GameServer, entity: bevy_ecs::entity::Entity) -> Option<(f32, f32)> {
    let world = &game.engine.world;
    world
        .get::<se_ecs::Transform>(entity)
        .map(|t| (t.translation.x, t.translation.y))
        .or_else(|| {
            world
                .get::<se_ecs::Transform3d>(entity)
                .map(|t| (t.translation.x, -t.translation.z))
        })
}

/// Passe de l'anti-triche (phase 41) : déplacements toutes les 250 ms, inventaire, stats
/// et rafales d'entrées toutes les secondes.
fn guard_pass(game: &mut GameServer) {
    if !game.admin.guard.settings.enabled {
        return;
    }
    let dt = game.admin.last_guard.elapsed();
    if dt < Duration::from_millis(250) {
        return;
    }
    game.admin.last_guard = Instant::now();
    let now = now_unix();
    let t = game.admin.started.elapsed().as_secs_f64();
    let max_speed = game.net.config().player_speed;
    let viewers = game.net.viewers_info();
    let mut verdicts = Vec::new();
    for v in &viewers {
        let carried = game.net.take_carried(v.net_id);
        // Phase 30 : un joueur assis dans un véhicule est déplacé par la physique du
        // serveur (autoritaire), pas par ses entrées : sa vitesse n'est pas contrôlée, et
        // le suivi repart de zéro à la descente (pas de faux « téléport »). De même quand une
        // animation ou un script le conduit.
        let world = &game.engine.world;
        if world.get::<se_vehicle::Seated>(v.entity).is_some()
            || world.get::<se_ecs::MoveLock>(v.entity).is_some()
        {
            game.admin.guard.reset_motion(&v.name);
            continue;
        }
        // Phase 170 : monter à bord ou descendre est un déplacement voulu par le serveur.
        let cabin = world
            .get::<se_ecs::Transform3d>(v.entity)
            .and_then(|t| se_space::cabin::bay_around(t.position()));
        if game.admin.aboard.get(&v.name).copied().flatten() != cabin {
            game.admin.guard.reset_motion(&v.name);
        }
        game.admin.aboard.insert(v.name.clone(), cabin);
        if let Some(pos) = plane_position(game, v.entity) {
            let flat = world.get::<se_ecs::Transform>(v.entity).is_some();
            let up = if flat { carried.y } else { -carried.z };
            game.admin.guard.displace(&v.name, (carried.x, up));
            verdicts.extend(game.admin.guard.observe_motion(
                now,
                &v.name,
                pos,
                dt.as_secs_f32(),
                max_speed,
            ));
        }
    }
    if game.admin.last_data.elapsed() >= Duration::from_secs(1) {
        game.admin.last_data = Instant::now();
        for v in &viewers {
            let data = game
                .engine
                .world
                .get::<se_script::Data>(v.entity)
                .map(|d| d.0.clone());
            if let Some(data) = data {
                verdicts.extend(game.admin.guard.observe_data(now, t, &v.name, &data));
            }
        }
        for (_, name, packets) in game.net.take_input_counts() {
            verdicts.extend(game.admin.guard.observe_inputs(now, t, &name, packets));
        }
    }
    handle_verdicts(game, verdicts);
}

/// Suite donnée aux détections : alerte, puis ban automatique au-delà du seuil
/// d'avertissements (`[anticheat] ban_after`).
fn handle_verdicts(game: &mut GameServer, verdicts: Vec<Verdict>) {
    for verdict in verdicts {
        let d = &verdict.detection;
        game.admin.counters.cheats += 1;
        let now = now_unix();
        game.admin.alerts.raise(
            now,
            AlertLevel::Warning,
            &format!("cheat_{}_{}", d.kind.name(), d.player.to_lowercase()),
            &format!("Triche détectée : {} ({})", d.player, d.kind.name()),
            &format!("{} ; avertissement {}", d.detail, verdict.strikes),
        );
        if verdict.ban {
            let mut args = Map::new();
            args.insert("player".into(), json!(d.player));
            args.insert(
                "reason".into(),
                json!(format!(
                    "triche détectée ({}) : {}",
                    d.kind.name(),
                    d.detail
                )),
            );
            args.insert(
                "seconds".into(),
                json!(game.admin.guard.settings.auto_ban_seconds),
            );
            if call(game, "anticheat", "admin_ban", &args).is_ok() {
                game.admin.counters.auto_bans += 1;
            }
        }
    }
}

/// Message du chat d'un joueur : muet ? limite ? filtre ? puis diffusion (phase 41).
fn on_chat(game: &mut GameServer, net_id: u32, name: &str, text: &str) {
    let now = now_unix();
    let t = game.admin.started.elapsed().as_secs_f64();
    let token = game.net.viewer_info(net_id).and_then(|v| v.token);
    let muted = lock(&game.admin.sanctions)
        .mute_of(name, token.as_deref(), now)
        .map(|s| s.message(now));
    let record = game.admin.moderation.check(now, t, name, text, muted);
    let report = |game: &mut GameServer, kind: CheatKind, detail: String| {
        let verdict = game.admin.guard.report(now, name, kind, detail, 1.0, 0.0);
        handle_verdicts(game, verdict.into_iter().collect());
    };
    match record.verdict {
        ChatVerdict::Allowed | ChatVerdict::Review { .. } => {
            // Phase 36 : `se_chat` analyse la ligne (commandes, canaux, portée) et la route.
            game.net.queue_chat(net_id, &record.text);
        }
        ChatVerdict::RateLimited { retry_in } => {
            game.admin.counters.chat_blocked += 1;
            game.net.notify(
                net_id,
                NoticeKind::Info,
                &format!("Trop de messages : réessaie dans {retry_in} s."),
            );
            report(
                game,
                CheatKind::ChatSpam,
                format!("spam du chat (attente {retry_in} s)"),
            );
        }
        ChatVerdict::Blocked { reason } => {
            game.admin.counters.chat_blocked += 1;
            game.net.notify(
                net_id,
                NoticeKind::Info,
                &format!("Message refusé : {reason}."),
            );
            report(
                game,
                CheatKind::ToxicChat,
                format!("{reason} : « {} »", record.text),
            );
        }
        ChatVerdict::Muted { message } => {
            game.admin.counters.chat_blocked += 1;
            game.net.notify(net_id, NoticeKind::Mute, &message);
        }
    }
}

/// Droit d'accès (RGPD) : tout ce que le serveur garde sur un joueur, aussi écrit dans
/// `<données d'admin>/exports/`.
fn gdpr_export(game: &mut GameServer, player: &str, now: i64) -> Out {
    if player.trim().is_empty() {
        return Err("argument `player` manquant".to_owned());
    }
    let online = find(game, player).ok();
    let name = online
        .as_ref()
        .map_or_else(|| player.to_owned(), |v| v.name.clone());
    let live = online.as_ref().map(|v| {
        let components = game
            .engine
            .registry
            .serialize_entity(&game.engine.world, v.entity)
            .ok();
        json!({ "summary": player_row(game, v, now), "components": components })
    });
    let account = online
        .as_ref()
        .and_then(|v| v.token.clone())
        .and_then(|token| {
            let session = game.persistence.as_ref()?.read(&token)?;
            Some(json!({
                "name": session.name,
                "position": [session.position.x, session.position.y],
                "state": session.state,
            }))
        });
    let sanctions: Vec<Value> = lock(&game.admin.sanctions)
        .of_player(&name)
        .into_iter()
        .map(|s| json!({ "kind": s.kind, "reason": s.reason, "by": s.by, "at": s.at, "until": s.until }))
        .collect();
    let history: Vec<Value> = game
        .admin
        .history
        .snapshots(&name)
        .iter()
        .map(|s| json!({ "at": s.at, "components": s.components }))
        .collect();
    let (chat, reports) = game.admin.moderation.export(&name);
    let detections = game.admin.guard.detections(Some(&name));
    let export = json!({
        "version": 1,
        "player": name,
        "exported_at": now,
        "online": live,
        "account": account,
        "sanctions": sanctions,
        "history": history,
        "chat": chat,
        "reports": reports,
        "anticheat": detections,
    });
    let file = match &game.admin.data_dir {
        Some(dir) => {
            let dir = dir.join("exports");
            let safe: String = name
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let path = dir.join(format!("{safe}-{now}.json"));
            std::fs::create_dir_all(&dir)
                .and_then(|()| {
                    se_core::write_atomic(
                        &path,
                        serde_json::to_vec_pretty(&export).unwrap_or_default(),
                    )
                })
                .map_err(|e| format!("écriture de {} impossible : {e}", path.display()))?;
            Some(path.display().to_string())
        }
        None => None,
    };
    let summary = format!(
        "données de {name} : {} sanction(s), {} état(s), {} message(s), {} signalement(s), {} détection(s){}",
        sanctions.len(),
        history.len(),
        export["chat"].as_array().map_or(0, Vec::len),
        export["reports"].as_array().map_or(0, Vec::len),
        export["anticheat"].as_array().map_or(0, Vec::len),
        file.as_ref()
            .map(|f| format!(" ; écrit dans {f}"))
            .unwrap_or_default()
    );
    let mut value = export;
    value["file"] = json!(file);
    ok(value, summary)
}

/// Droit à l'effacement (RGPD) : compte en base, session, historique, messages,
/// détections ; les sanctions restent sous un pseudonyme (et par jeton).
fn gdpr_delete(
    game: &mut GameServer,
    actor: &str,
    player: &str,
    args: &Map<String, Value>,
    now: i64,
) -> Out {
    if player.trim().is_empty() {
        return Err("argument `player` manquant".to_owned());
    }
    let online = find(game, player).ok();
    let name = online
        .as_ref()
        .map_or_else(|| player.to_owned(), |v| v.name.clone());
    let token = online
        .as_ref()
        .and_then(|v| v.token.clone())
        .or_else(|| str_arg(args, "token").map(str::to_owned));
    let mut database = false;
    if let Some(token) = &token {
        game.net.forget_session(token);
        if let Some(p) = game.persistence.as_ref() {
            database = p
                .delete(token)
                .map_err(|e| format!("base de données : {e:#}"))?;
        }
    }
    if let Some(v) = &online {
        game.net.remove_viewer(
            &mut game.engine.world,
            v.net_id,
            NoticeKind::Kick,
            "Ton compte et tes données ont été supprimés.",
        );
    }
    let pseudonym = format!("compte-efface-{now}");
    let history = game.admin.history.count(&name);
    game.admin.history.forget(&name);
    game.admin.guard.forget(&name);
    let chat = game.admin.moderation.forget(&name, &pseudonym);
    let sanctions = lock(&game.admin.sanctions)
        .pseudonymize(&name, &pseudonym)
        .map_err(|e| e.to_string())?;
    game.admin.alerts.raise(
        now,
        AlertLevel::Info,
        "gdpr_delete",
        &format!("Compte effacé : {name}"),
        &format!("par {actor}"),
    );
    ok(
        json!({
            "player": name,
            "database": database,
            "token_known": token.is_some(),
            "history_removed": history,
            "chat_removed": chat,
            "sanctions_pseudonymized": sanctions,
            "pseudonym": pseudonym,
        }),
        format!(
            "{name} effacé : base {}, {history} état(s), {chat} message(s) ; {sanctions} sanction(s) gardée(s) sous « {pseudonym} »",
            if database {
                "supprimée"
            } else if token.is_some() {
                "sans compte"
            } else {
                "non trouvée (jeton inconnu : joueur hors ligne)"
            }
        ),
    )
}

/// Exécute une commande du panneau en jeu après vérification du jeton et du rôle.
/// Renvoie le texte affiché à l'administrateur.
pub fn in_game_command(game: &mut GameServer, player: &str, token: &str, line: &str) -> String {
    let Some(user) = game.admin.config.authenticate(token).cloned() else {
        return "jeton d'administrateur refusé".to_owned();
    };
    let command = match AdminCommand::parse(line) {
        Ok(c) => c,
        Err(e) => return e,
    };
    let Some(permission) = se_admin::permission_of(command.tool) else {
        return format!("outil « {} » inconnu", command.tool);
    };
    if !game.admin.config.allows(&user, permission) {
        return format!(
            "ton rôle « {} » ne permet pas {} (permission {})",
            user.role,
            command.tool,
            permission.name()
        );
    }
    let actor = format!("jeu:{} ({player})", user.name);
    let result = call(game, &actor, command.tool, &command.args);
    match result {
        Ok((_, summary)) => summary,
        Err(e) => format!("erreur : {e}"),
    }
}

/// Traite les requêtes de la console web en attente. Renvoie leur nombre.
pub fn pump_web(game: &mut GameServer) -> usize {
    let Some(web) = game.admin.web.take() else {
        return 0;
    };
    let mut handled = 0;
    while let Ok(request) = web.requests.try_recv() {
        handled += 1;
        let result = match request.tool.as_str() {
            STATE_TOOL => Ok(web_state(game, request.args.get("me").cloned())),
            METRICS_TOOL => Ok(Value::String(prometheus(game))),
            tool => {
                let actor = format!("web:{}", request.user);
                call(game, &actor, tool, &request.args).map(|(content, summary)| {
                    let value = content
                        .into_iter()
                        .find_map(|c| match c {
                            ToolContent::Json(v) => Some(v),
                            _ => None,
                        })
                        .unwrap_or(Value::Null);
                    json!({ "summary": summary, "result": value })
                })
            }
        };
        let _ = request.reply.send(result);
    }
    game.admin.web = Some(web);
    handled
}

fn web_state(game: &GameServer, me: Option<Value>) -> Value {
    let now = now_unix();
    let metrics = game.metrics();
    let players: Vec<Value> = game
        .net
        .viewers_info()
        .iter()
        .map(|v| player_row(game, v, now))
        .collect();
    json!({
        "me": me,
        "server": {
            "name": game.net.config().name,
            "protocol": se_net::PROTOCOL_VERSION,
            "players": metrics.players,
            "bots": metrics.bots,
            "entities": metrics.entities,
            "tick_ms_avg": metrics.tick_ms_avg,
            "tick_hz": metrics.tick_rate_measured,
            "kb_per_client_avg": metrics.kb_per_client_avg,
        },
        "players": players,
        "sanctions": sanctions_rows(game, now),
        "alerts": game.admin.alerts.recent(),
    })
}

/// Métriques Prometheus du serveur (console web `GET /metrics`, Grafana).
#[must_use]
pub fn prometheus(game: &GameServer) -> String {
    let m = game.metrics();
    let name = game.net.config().name.clone();
    let c = game.admin.counters;
    let sanctions = lock(&game.admin.sanctions);
    let now = now_unix();
    let active = sanctions.active(now);
    let bans = active
        .iter()
        .filter(|s| s.kind == SanctionKind::Ban)
        .count();
    let mutes = active.len() - bans;
    drop(sanctions);
    let g = |n, h, v: f64| Metric::gauge(n, h, v).label("server", name.clone());
    let k = |n, h, v: u64| Metric::counter(n, h, v as f64).label("server", name.clone());
    render_metrics(&[
        g("se_players", "Joueurs connectés", m.players as f64),
        g("se_bots", "Bots", m.bots as f64),
        g("se_entities", "Entités répliquées", m.entities as f64),
        g(
            "se_tick_ms_avg",
            "Durée moyenne d'un tick (ms)",
            m.tick_ms_avg,
        ),
        g(
            "se_tick_ms_max",
            "Durée maximale d'un tick (ms)",
            m.tick_ms_max,
        ),
        g(
            "se_tick_rate_hz",
            "Fréquence mesurée (Hz)",
            m.tick_rate_measured,
        ),
        g(
            "se_tick_rate_target_hz",
            "Fréquence visée (Hz)",
            m.tick_rate_target,
        ),
        g(
            "se_kb_per_client_avg",
            "Débit moyen par client (Ko/s)",
            m.kb_per_client_avg,
        ),
        g(
            "se_kb_per_client_max",
            "Débit maximal par client (Ko/s)",
            m.kb_per_client_max,
        ),
        g("se_bans_active", "Bans en cours", bans as f64),
        g("se_mutes_active", "Mutes en cours", mutes as f64),
        k("se_ticks_total", "Ticks exécutés", m.ticks),
        k(
            "se_tick_overruns_total",
            "Ticks trop longs",
            m.tick_overruns,
        ),
        k("se_kicks_total", "Expulsions", c.kicks),
        k("se_bans_total", "Bans prononcés", c.bans),
        k("se_mutes_total", "Mutes prononcés", c.mutes),
        k("se_rollbacks_total", "Rollbacks appliqués", c.rollbacks),
        k("se_announces_total", "Annonces", c.announces),
        k(
            "se_rejected_banned_total",
            "Connexions refusées (ban)",
            c.rejected_banned,
        ),
        k("se_cheats_detected_total", "Triches détectées", c.cheats),
        k(
            "se_auto_bans_total",
            "Bans automatiques (anti-triche)",
            c.auto_bans,
        ),
        k(
            "se_chat_blocked_total",
            "Messages du chat refusés",
            c.chat_blocked,
        ),
        k("se_reports_total", "Signalements de joueurs", c.reports),
    ])
}

/// Exécute un outil `admin_*` au nom de `actor` (`mcp:<client>`, `web:<admin>`,
/// `jeu:<admin>`). Les permissions ont été vérifiées par l'appelant.
///
/// # Errors
/// Message lisible : joueur introuvable, argument manquant, pas d'historique…
pub fn call(game: &mut GameServer, actor: &str, tool: &str, args: &Map<String, Value>) -> Out {
    let now = now_unix();
    match tool {
        "admin_find_player" => {
            let query = str_arg(args, "query").unwrap_or_default().to_lowercase();
            let near = args
                .get("near")
                .and_then(Value::as_array)
                .and_then(|a| Some((a.first()?.as_f64()?, a.get(1)?.as_f64()?)));
            let radius = args.get("radius").and_then(Value::as_f64).unwrap_or(20.0);
            let mut rows: Vec<Value> = game
                .net
                .viewers_info()
                .iter()
                .filter(|v| v.name.to_lowercase().contains(&query))
                .map(|v| player_row(game, v, now))
                .filter(|row| {
                    near.is_none_or(|(x, y)| {
                        let px = row["position"][0].as_f64().unwrap_or(f64::MAX);
                        let py = row["position"][1].as_f64().unwrap_or(f64::MAX);
                        (px - x).hypot(py - y) <= radius
                    })
                })
                .collect();
            let total = rows.len();
            rows.truncate(100);
            ok(
                json!({ "total": total, "players": rows }),
                format!("{total} joueur(s) trouvé(s)"),
            )
        }
        "admin_kick" => {
            let v = find(game, str_arg(args, "player").unwrap_or_default())?;
            let reason = str_arg(args, "reason")
                .filter(|r| !r.is_empty())
                .unwrap_or("expulsé par un administrateur");
            let message = format!("Tu as été expulsé : {reason}");
            game.net
                .remove_viewer(&mut game.engine.world, v.net_id, NoticeKind::Kick, &message);
            game.admin.counters.kicks += 1;
            ok(
                json!({ "kicked": v.name, "id": v.net_id, "bot": v.bot, "reason": reason }),
                format!("{} expulsé ({reason})", v.name),
            )
        }
        "admin_ban" | "admin_mute" => {
            let ban = tool == "admin_ban";
            let wanted = str_arg(args, "player").unwrap_or_default();
            let online = find(game, wanted);
            let (name, token, net_id) = match &online {
                Ok(v) => (v.name.clone(), v.token.clone(), Some(v.net_id)),
                // Hors ligne : sanction par nom exact (il ne pourra pas revenir).
                Err(_) if !wanted.is_empty() && wanted.parse::<u32>().is_err() => {
                    (wanted.to_owned(), None, None)
                }
                Err(e) => return Err(e.clone()),
            };
            let seconds = args
                .get("seconds")
                .and_then(Value::as_i64)
                .filter(|s| *s > 0);
            let reason = str_arg(args, "reason").unwrap_or_default();
            let kind = if ban {
                SanctionKind::Ban
            } else {
                SanctionKind::Mute
            };
            let sanction = lock(&game.admin.sanctions)
                .add(kind, &name, token, reason, actor, now, seconds)
                .map_err(|e| e.to_string())?;
            let message = sanction.message(now);
            if let Some(net_id) = net_id {
                if ban {
                    game.net.remove_viewer(
                        &mut game.engine.world,
                        net_id,
                        NoticeKind::Ban,
                        &message,
                    );
                } else {
                    game.net.notify(net_id, NoticeKind::Mute, &message);
                }
            }
            let duration = seconds.map_or_else(
                || "définitif".to_owned(),
                se_admin::sanctions::human_duration,
            );
            if ban {
                game.admin.counters.bans += 1;
                game.admin.alerts.cooldown = 0;
                game.admin.alerts.raise(
                    now,
                    AlertLevel::Info,
                    "ban",
                    &format!("{name} banni"),
                    &format!("{} ({duration}) par {actor}", sanction.reason),
                );
                game.admin.alerts.cooldown = 60;
            } else {
                game.admin.counters.mutes += 1;
            }
            let what = if ban { "banni" } else { "rendu muet" };
            ok(
                json!({ "sanction": sanction, "online": net_id.is_some(), "duration": duration }),
                format!("{name} {what} ({duration}) : {}", sanction.reason),
            )
        }
        "admin_unban" | "admin_unmute" => {
            let player = str_arg(args, "player").unwrap_or_default();
            let kind = if tool == "admin_unban" {
                SanctionKind::Ban
            } else {
                SanctionKind::Mute
            };
            let removed = lock(&game.admin.sanctions)
                .remove(kind, player)
                .map_err(|e| e.to_string())?;
            if !removed {
                let names: Vec<String> = lock(&game.admin.sanctions)
                    .active(now)
                    .into_iter()
                    .filter(|s| s.kind == kind)
                    .map(|s| s.player.clone())
                    .collect();
                return Err(format!(
                    "aucun {} pour « {player} » ; en cours : {}",
                    if kind == SanctionKind::Ban {
                        "ban"
                    } else {
                        "mute"
                    },
                    if names.is_empty() {
                        "aucun".to_owned()
                    } else {
                        names.join(", ")
                    }
                ));
            }
            if kind == SanctionKind::Mute
                && let Ok(v) = find(game, player)
            {
                game.net.notify(
                    v.net_id,
                    NoticeKind::Mute,
                    "Tu peux de nouveau écrire dans le chat.",
                );
            }
            ok(
                json!({ "player": player, "removed": true }),
                format!("sanction levée pour {player}"),
            )
        }
        "admin_rollback" => rollback(game, actor, args, now),
        "admin_player_history" => {
            let wanted = str_arg(args, "player").unwrap_or_default();
            let name = find(game, wanted).map_or_else(|_| wanted.to_owned(), |v| v.name);
            let full = args.get("full").and_then(Value::as_bool).unwrap_or(false);
            let snaps = game.admin.history.snapshots(&name);
            if snaps.is_empty() {
                return Err(format!(
                    "aucun état enregistré pour « {name} » (un état toutes les {} s pour les joueurs en jeu)",
                    game.admin.config.history_interval
                ));
            }
            let mut previous: Option<&se_admin::history::Components> = None;
            let rows: Vec<Value> = snaps
                .iter()
                .map(|s| {
                    let changed: Vec<&String> = s
                        .components
                        .iter()
                        .filter(|(k, v)| previous.is_none_or(|p| p.get(*k) != Some(*v)))
                        .map(|(k, _)| k)
                        .collect();
                    previous = Some(&s.components);
                    let mut row = json!({
                        "at": s.at,
                        "seconds_ago": now - s.at,
                        "tick": s.tick,
                        "changed": changed,
                    });
                    if full {
                        row["components"] = json!(s.components);
                    } else if let Some(data) = s.components.get("Data") {
                        row["Data"] = data.clone();
                    }
                    row
                })
                .collect();
            ok(
                json!({ "player": name, "states": rows }),
                format!("{} états pour {name}", snaps.len()),
            )
        }
        "admin_connect_token" => connect_token(game, args),
        "admin_announce" => {
            let message = str_arg(args, "message").unwrap_or_default();
            if message.is_empty() {
                return Err("argument « message » manquant".into());
            }
            let n = game.net.announce(message);
            game.admin.counters.announces += 1;
            ok(
                json!({ "recipients": n, "message": message }),
                format!("annonce envoyée à {n} joueur(s)"),
            )
        }
        "admin_sanctions" => {
            let rows = sanctions_rows(game, now);
            let n = rows.len();
            ok(
                json!({ "sanctions": rows }),
                format!("{n} sanction(s) en cours"),
            )
        }
        "admin_alerts" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let recent = game.admin.alerts.recent();
            let skip = recent.len().saturating_sub(limit);
            let rows: Vec<&se_admin::Alert> = recent.into_iter().skip(skip).collect();
            ok(
                json!({ "alerts": rows, "discord": game.admin.alerts.has_webhook() }),
                format!("{} alerte(s)", rows.len()),
            )
        }
        "anticheat_reports" => {
            let player = str_arg(args, "player").filter(|p| !p.is_empty());
            let kind = str_arg(args, "kind").filter(|k| !k.is_empty());
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
            let all: Vec<&se_admin::Detection> = game
                .admin
                .guard
                .detections(player)
                .into_iter()
                .filter(|d| kind.is_none_or(|k| d.kind.name() == k))
                .collect();
            let mut by_kind = std::collections::BTreeMap::<&str, u64>::new();
            for d in &all {
                *by_kind.entry(d.kind.name()).or_default() += 1;
            }
            let total = all.len();
            let rows: Vec<&se_admin::Detection> = all.into_iter().rev().take(limit).collect();
            ok(
                json!({
                    "total": total,
                    "by_kind": by_kind,
                    "auto_bans": game.admin.counters.auto_bans,
                    "detections": rows,
                }),
                format!("{total} détection(s), {} type(s)", by_kind.len()),
            )
        }
        "moderation_queue" => {
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(50) as usize;
            let queue = game.admin.moderation.queue();
            let total = queue.len();
            let rows: Vec<&se_admin::ChatRecord> = queue.into_iter().take(limit).collect();
            ok(
                json!({ "total": total, "messages": rows }),
                format!("{total} message(s) à examiner"),
            )
        }
        "moderation_decide" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or("argument `id` manquant (voir moderation_queue)")?;
            let action = str_arg(args, "action").unwrap_or_default();
            let reason = str_arg(args, "reason")
                .filter(|r| !r.is_empty())
                .unwrap_or("message contraire aux règles du chat")
                .to_owned();
            let Some(record) = game
                .admin
                .moderation
                .history_all()
                .into_iter()
                .find(|r| r.id == id)
                .cloned()
            else {
                let ids: Vec<String> = game
                    .admin
                    .moderation
                    .queue()
                    .iter()
                    .take(20)
                    .map(|r| r.id.to_string())
                    .collect();
                return Err(format!(
                    "message {id} introuvable ; en attente : {}",
                    if ids.is_empty() {
                        "aucun".to_owned()
                    } else {
                        ids.join(", ")
                    }
                ));
            };
            let player = record.player.clone();
            let summary = match action {
                "ignore" => format!("message {id} de {player} : rien à reprocher"),
                "warn" => {
                    if let Ok(v) = find(game, &player) {
                        game.net.notify(
                            v.net_id,
                            NoticeKind::Info,
                            &format!("Avertissement de la modération : {reason}"),
                        );
                    }
                    format!("{player} averti : {reason}")
                }
                "mute" | "ban" => {
                    let mut sub = Map::new();
                    sub.insert("player".into(), json!(player));
                    sub.insert("reason".into(), json!(reason));
                    let seconds = args.get("seconds").and_then(Value::as_i64);
                    match (action, seconds) {
                        ("mute", None) => {
                            sub.insert("seconds".into(), json!(600));
                        }
                        (_, Some(s)) => {
                            sub.insert("seconds".into(), json!(s));
                        }
                        _ => {}
                    }
                    let tool = if action == "mute" {
                        "admin_mute"
                    } else {
                        "admin_ban"
                    };
                    call(game, actor, tool, &sub)?.1
                }
                other => {
                    return Err(format!(
                        "action « {other} » inconnue ; actions : ignore, warn, mute, ban"
                    ));
                }
            };
            game.admin
                .moderation
                .decide(id, &format!("{action} par {actor} : {reason}"));
            ok(
                json!({ "id": id, "player": player, "action": action }),
                summary,
            )
        }
        "list_reports" => {
            let pending = args.get("pending").and_then(Value::as_bool).unwrap_or(true);
            let rows = game.admin.moderation.reports(pending);
            ok(
                json!({ "total": rows.len(), "reports": rows }),
                format!("{} signalement(s)", rows.len()),
            )
        }
        "resolve_report" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .ok_or("argument `id` manquant (voir list_reports)")?;
            let decision = str_arg(args, "decision").unwrap_or_default();
            let decision = format!("{decision} ({actor})");
            match game.admin.moderation.resolve_report(id, &decision) {
                Some(r) => ok(
                    json!({ "report": r }),
                    format!("signalement {id} clos : {decision}"),
                ),
                None => {
                    let ids: Vec<String> = game
                        .admin
                        .moderation
                        .reports(true)
                        .iter()
                        .map(|r| r.id.to_string())
                        .collect();
                    Err(format!(
                        "signalement {id} introuvable ; en attente : {}",
                        if ids.is_empty() {
                            "aucun".to_owned()
                        } else {
                            ids.join(", ")
                        }
                    ))
                }
            }
        }
        "gdpr_export_player" => gdpr_export(game, str_arg(args, "player").unwrap_or_default(), now),
        "gdpr_delete_player" => {
            if args.get("confirm").and_then(Value::as_bool) != Some(true) {
                return Err(
                    "effacement irréversible : relancer avec `confirm: true` après accord du joueur"
                        .to_owned(),
                );
            }
            gdpr_delete(
                game,
                actor,
                str_arg(args, "player").unwrap_or_default(),
                args,
                now,
            )
        }
        other => Err(format!(
            "outil d'administration « {other} » inconnu ; outils : {}",
            admin_tool_defs()
                .iter()
                .map(|d| d.name)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn rollback(game: &mut GameServer, actor: &str, args: &Map<String, Value>, now: i64) -> Out {
    let v = find(game, str_arg(args, "player").unwrap_or_default())?;
    let at = match (
        args.get("at").and_then(Value::as_i64),
        args.get("seconds_ago").and_then(Value::as_i64),
    ) {
        (Some(at), _) => at,
        (None, Some(ago)) => now - ago.max(0),
        (None, None) => {
            return Err("préciser « seconds_ago » (ex. 300) ou « at » (heure Unix)".into());
        }
    };
    let Some(snapshot) = game.admin.history.at_or_before(&v.name, at) else {
        let first = game
            .admin
            .history
            .snapshots(&v.name)
            .first()
            .map(|s| now - s.at);
        return Err(match first {
            Some(oldest) => format!(
                "pas d'état de {} aussi ancien ; le plus ancien date d'il y a {oldest} s",
                v.name
            ),
            None => format!("aucun état enregistré pour {}", v.name),
        });
    };
    se_command::assign_ids(&mut game.engine.world, &game.engine.registry);
    let id = se_command::id_of(&game.engine.world, v.entity)
        .ok_or_else(|| format!("{} n'a pas d'ID d'entité", v.name))?;
    let current = game
        .engine
        .registry
        .serialize_entity(&game.engine.world, v.entity)
        .map_err(|e| e.to_string())?;
    let changed: Vec<(String, Value)> = snapshot
        .components
        .iter()
        .filter(|(k, val)| current.get(*k) != Some(*val))
        .map(|(k, val)| (k.clone(), val.clone()))
        .collect();
    let names: Vec<String> = changed.iter().map(|(k, _)| k.clone()).collect();
    if !changed.is_empty() {
        let commands = changed
            .into_iter()
            .map(|(name, value)| Command::SetComponent { id, name, value })
            .collect();
        game.admin
            .commands
            .execute(
                &mut game.engine.world,
                &game.engine.registry,
                CommandSource::Mcp {
                    client: actor.to_owned(),
                    tool: "admin_rollback".to_owned(),
                },
                Command::Batch {
                    label: format!("rollback de {} ({actor})", v.name),
                    commands,
                },
            )
            .map_err(|e| e.to_string())?;
    }
    game.admin.counters.rollbacks += 1;
    let ago = now - snapshot.at;
    game.net.notify(
        v.net_id,
        NoticeKind::Info,
        &format!("Un administrateur a restauré ton état d'il y a {ago} s."),
    );
    ok(
        json!({
            "player": v.name,
            "restored_from": snapshot.at,
            "seconds_ago": ago,
            "components": names,
            "Data": snapshot.components.get("Data"),
        }),
        format!(
            "{} remis dans son état d'il y a {ago} s ({})",
            v.name,
            if names.is_empty() {
                "rien n'avait changé".to_owned()
            } else {
                names.join(", ")
            }
        ),
    )
}

/// Vérifie qu'un outil appelé par MCP est autorisé (le MCP a ses propres permissions
/// `read` / `run` ; aucun rôle d'admin n'est exigé de l'IA).
#[must_use]
pub fn is_admin_tool(tool: &str) -> bool {
    se_admin::is_admin_tool(tool)
}

/// Permission d'administration d'un outil (pour la doc et les tests).
#[must_use]
pub fn permission(tool: &str) -> Option<AdminPermission> {
    se_admin::permission_of(tool)
}

/// Dossier par défaut des données d'administration.
#[must_use]
pub fn default_data_dir(save_dir: &Path) -> PathBuf {
    save_dir.join("admin")
}
