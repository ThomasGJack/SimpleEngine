//! MCP du serveur de jeu : les outils du moteur (scène, scripts, logs…) plus quatre outils
//! propres au serveur. Tout est traité sur le fil du serveur, entre deux ticks.

use std::path::PathBuf;

use se_command::CommandHistory;
use se_mcp::{
    McpLog, McpRequest, McpServer, Permission, RunState, ToolContent, ToolContext, ToolDef,
    handle_request,
};
use serde_json::{Map, Value, json};

use crate::GameServer;

/// Nombre maximal de bots ajoutés par appel.
pub const MAX_BOTS_PER_CALL: u64 = 2000;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Outils propres au serveur.
#[must_use]
pub fn server_tool_defs() -> Vec<ToolDef> {
    let mut defs = vec![
        ToolDef {
            name: "list_players",
            description: "Liste les joueurs connectés et les bots : nom, ID d'entité, bot ou non, position (m), débit envoyé (octets/s), entités visibles (zone d'intérêt), RTT (ms, vrais joueurs). `bots: false` masque les bots ; 200 lignes au plus.",
            schema: object(json!({ "bots": { "type": "boolean" } }), &[]),
            permission: Permission::Read,
        },
        ToolDef {
            name: "server_metrics",
            description: "Mesures du serveur : fréquence visée et tenue, durée moyenne et maximale d'un tick (ms, sur les 100 derniers), joueurs, bots, entités, débit moyen et maximal par client (Ko/s), débit total. `within_targets` = tick moyen < 25 ms et < 20 Ko/s par client.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
        },
        ToolDef {
            name: "spawn_bots",
            description: "Ajoute `n` bots (joueurs simulés qui marchent au hasard dans la zone `bot_area` du .seserver). Chaque bot reçoit sa propre réplication (zone d'intérêt, delta, quantification) comme un vrai client : sert à tester la montée en charge. Attendre quelques secondes puis lire server_metrics.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": MAX_BOTS_PER_CALL } }),
                &["n"],
            ),
            permission: Permission::Run,
        },
        ToolDef {
            name: "spawn_builders",
            description: "Phase 29 : ajoute `n` bots bâtisseurs. Chacun reçoit une parcelle (3 × 3 cases de 3 m, propriétaire = le bot) et un arbre, puis construit sa maison action par action, validée par le serveur comme pour un joueur : fondations, murs, porte, fenêtres, étage, toit, escalier, meubles, semis, trou, arbre abattu, colocataire, porte verrouillée et clé donnée au voisin. Suivre l'avancement avec server_metrics (champ building) et building_list.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": MAX_BOTS_PER_CALL } }),
                &["n"],
            ),
            permission: Permission::Run,
        },
        ToolDef {
            name: "kick_bots",
            description: "Retire des bots : les `n` plus récents, ou tous si `n` est absent. Les vrais joueurs ne sont jamais touchés.",
            schema: object(json!({ "n": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Run,
        },
        ToolDef {
            name: "bot_goto",
            description: "Bot piloté par une IA (bot LLM) : envoie le bot `id` (ID donné par list_players) vers `target` [x, y] en mètres ; il y marche comme un joueur (même vitesse, même réplication) puis s'arrête. `target: null` le rend à la marche au hasard. Relire list_players pour voir où il en est.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "target": { "type": ["array", "null"], "items": { "type": "number" } }
                }),
                &["id"],
            ),
            permission: Permission::Run,
        },
    ];
    // Phase 39 : administration (kick, ban, mute, rollback, annonces…).
    defs.extend(se_admin::admin_tool_defs());
    // Phase 37 : file d'attente, liste blanche, liste de serveurs.
    defs.extend(crate::lobby::tool_defs());
    defs
}

/// Serveur MCP branché sur le serveur de jeu.
pub struct ServerMcp {
    /// Serveur MCP (HTTP 127.0.0.1 ou stdio).
    pub server: McpServer,
    /// Historique undo/redo des outils du moteur.
    pub history: CommandHistory,
    /// Lecture / pause (le serveur ne se met jamais en pause : informatif).
    pub run: RunState,
    /// Journal IA.
    pub log: McpLog,
    /// Dossier des assets.
    pub assets_root: PathBuf,
}

impl ServerMcp {
    /// Traite les appels en attente. Renvoie leur nombre.
    pub fn pump(&mut self, game: &mut GameServer) -> usize {
        let mut handled = 0;
        // Phase 42 : `find_tools` voit aussi les outils du serveur.
        if !game.engine.world.contains_resource::<se_mcp::AppTools>() {
            game.engine
                .world
                .insert_resource(se_mcp::AppTools(server_tool_defs()));
        }
        while let Ok(request) = self.server.requests.try_recv() {
            let line = format!("[mcp] {} → {}", request.client, request.tool);
            if server_tool_defs().iter().any(|d| d.name == request.tool) {
                self.handle_server_tool(game, request);
            } else {
                let mut ctx = ToolContext {
                    engine: &mut game.engine,
                    history: &mut self.history,
                    run: &mut self.run,
                    log: &mut self.log,
                    assets_root: &self.assets_root,
                    screenshot: None,
                    asset_server: None,
                };
                handle_request(&mut ctx, request);
            }
            if let Some(entry) = self.log.entries().last() {
                match &entry.result {
                    Ok(s) => println!("{line} : {s}"),
                    Err(e) => println!("{line} : erreur : {e}"),
                }
            }
            handled += 1;
        }
        handled
    }

    fn handle_server_tool(&mut self, game: &mut GameServer, request: McpRequest) {
        let McpRequest {
            client,
            tool,
            args,
            reply,
        } = request;
        let result = if crate::admin::is_admin_tool(&tool) {
            crate::admin::call(game, &format!("mcp:{client}"), &tool, &args)
        } else {
            call(game, &tool, &args)
        };
        let logged = match &result {
            Ok((_, summary)) => Ok(summary.clone()),
            Err(e) => Err(e.clone()),
        };
        self.log.push(&client, &tool, Value::Object(args), logged);
        let _ = reply.send(result.map(|(content, _)| content));
    }
}

type Out = Result<(Vec<ToolContent>, String), String>;

fn arg_count(args: &Map<String, Value>, required: bool) -> Result<Option<u64>, String> {
    match args.get("n") {
        None if !required => Ok(None),
        None => Err("argument « n » manquant (entier ≥ 1 attendu)".to_owned()),
        Some(v) => v
            .as_u64()
            .filter(|n| *n >= 1)
            .map(Some)
            .ok_or_else(|| format!("argument « n » invalide : {v} (entier ≥ 1 attendu)")),
    }
}

/// Exécute un outil du serveur (aussi utilisé par les tests, sans HTTP).
///
/// # Errors
/// Message lisible : outil inconnu, argument manquant ou invalide.
pub fn call(game: &mut GameServer, tool: &str, args: &Map<String, Value>) -> Out {
    match tool {
        "bot_goto" => {
            let id = args
                .get("id")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("argument « id » manquant : ID du bot (list_players)")?;
            #[allow(clippy::cast_possible_truncation)]
            let target = match args.get("target") {
                None | Some(Value::Null) => None,
                Some(Value::Array(a)) if a.len() == 2 => Some(glam::Vec2::new(
                    a[0].as_f64().ok_or("target[0] doit être un nombre")? as f32,
                    a[1].as_f64().ok_or("target[1] doit être un nombre")? as f32,
                )),
                Some(_) => return Err("« target » doit être [x, y] (mètres) ou null".into()),
            };
            let name = game.net.set_bot_goal(id, target)?;
            let summary = match target {
                Some(t) => format!(
                    "{name} (bot {id}) va vers [{}, {}]",
                    round1(t.x),
                    round1(t.y)
                ),
                None => format!("{name} (bot {id}) rendu à la marche au hasard"),
            };
            Ok((vec![ToolContent::Text(summary.clone())], summary))
        }
        "list_players" => {
            let with_bots = args.get("bots").and_then(Value::as_bool).unwrap_or(true);
            let stats = game.net.viewer_stats(&game.engine.world);
            let total = stats.len();
            let rows: Vec<Value> = stats
                .into_iter()
                .filter(|s| with_bots || !s.bot)
                .take(200)
                .map(|s| {
                    json!({
                        "name": s.name,
                        "id": s.net_id,
                        "bot": s.bot,
                        "client_id": s.client_id,
                        "position": [round1(s.position.x), round1(s.position.y)],
                        "bytes_per_sec": s.bytes_per_sec,
                        "measured_bytes_per_sec": s.measured_bytes_per_sec.map(|b| b.round()),
                        "visible": s.visible,
                        "rtt_ms": s.rtt_ms.map(round1),
                        "goal": game.net.bot_goal(s.net_id).map(|g| [round1(g.x), round1(g.y)]),
                    })
                })
                .collect();
            let summary = format!(
                "{} joueurs, {} bots",
                game.net.player_count(),
                game.net.bot_count()
            );
            let value = json!({ "total": total, "shown": rows.len(), "players": rows });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "server_metrics" => {
            let metrics = game.metrics();
            let summary = format!(
                "tick moyen {:.2} ms, {:.2} Ko/s par client, {} bots",
                metrics.tick_ms_avg, metrics.kb_per_client_avg, metrics.bots
            );
            let value = serde_json::to_value(&metrics).map_err(|e| e.to_string())?;
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "spawn_bots" => {
            let n = arg_count(args, true)?.unwrap_or(1);
            if n > MAX_BOTS_PER_CALL {
                return Err(format!(
                    "n = {n} trop grand : {MAX_BOTS_PER_CALL} bots au plus par appel (appeler plusieurs fois)"
                ));
            }
            let ids = game.net.spawn_bots(&mut game.engine.world, n as usize);
            let summary = format!(
                "{} bots ajoutés ({} au total)",
                ids.len(),
                game.net.bot_count()
            );
            let value = json!({
                "added": ids.len(),
                "bots": game.net.bot_count(),
                "first_id": ids.first(),
                "last_id": ids.last(),
            });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "spawn_builders" => {
            let n = arg_count(args, true)?.unwrap_or(1);
            if n > MAX_BOTS_PER_CALL {
                return Err(format!(
                    "n = {n} trop grand : {MAX_BOTS_PER_CALL} bots au plus par appel (appeler plusieurs fois)"
                ));
            }
            let added = game
                .building
                .spawn_builders(&mut game.engine, n as usize)
                .map_err(|e| format!("{e:#}"))?;
            let total = game.building.builders.len();
            let summary = format!("{added} bots bâtisseurs ajoutés ({total} au total)");
            let value = json!({ "added": added, "builders": total });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "kick_bots" => {
            let n = arg_count(args, false)?;
            let removed = game
                .net
                .kick_bots(&mut game.engine.world, n.map(|n| n as usize));
            let summary = format!("{removed} bots retirés ({} restants)", game.net.bot_count());
            let value = json!({ "removed": removed, "bots": game.net.bot_count() });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        other if crate::lobby::is_tool(other) => crate::lobby::call(game, other, args),
        other => Err(format!(
            "outil serveur « {other} » inconnu ; outils : {}",
            server_tool_defs()
                .iter()
                .map(|d| d.name)
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn round1(v: impl Into<f64>) -> f64 {
    (v.into() * 10.0).round() / 10.0
}
