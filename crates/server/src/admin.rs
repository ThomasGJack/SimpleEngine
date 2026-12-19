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

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use se_admin::web::{METRICS_TOOL, STATE_TOOL};
use se_admin::{
    AdminCommand, AdminConfig, AdminPermission, AdminWeb, AlertLevel, AlertSink, Metric,
    PlayerHistory, SanctionKind, Sanctions, admin_tool_defs, now_unix, render_metrics,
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
            Some(AdminWeb::start(config.clone(), port).context("console web d'admin")?)
        };
        let now = Instant::now();
        Ok(Self {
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
    #[must_use]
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
        "history_points": game.admin.history.snapshots(&v.name).len(),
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
                game.admin.history.record(&v.name, unix, tick, components);
            }
        }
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
                let reply = in_game_command(game, name, token, command);
                game.net.notify(*net_id, NoticeKind::Admin, &reply);
            }
            ServerEvent::Rejected {
                reason: se_net::RejectReason::Banned { .. },
                ..
            } => game.admin.counters.rejected_banned += 1,
            _ => {}
        }
    }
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
    let Some(snapshot) = game.admin.history.at_or_before(&v.name, at).cloned() else {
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
