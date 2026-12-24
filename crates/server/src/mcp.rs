//! MCP du serveur de jeu : les outils du moteur (scène, scripts, logs…) plus les outils
//! propres au serveur (phase 9 : joueurs, mesures, bots ; phase 35 : bande passante, combat). Tout est traité sur le fil du serveur, entre deux ticks.

use std::path::PathBuf;

use se_command::CommandHistory;
use se_mcp::{
    McpLog, McpRequest, McpServer, Permission, RunState, ToolContent, ToolContext, ToolDef,
    ToolHints, handle_request,
};
use serde_json::{Map, Value, json};

use crate::GameServer;

/// Nombre maximal de bots ajoutés par appel.
pub const MAX_BOTS_PER_CALL: u64 = 2000;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Outils qui répondent quand leur essai est fini, sans arrêter le serveur.
const DEFERRED: [&str; 2] = ["action_probe", "net_probe"];

/// Outils propres au serveur.
#[must_use]
pub fn server_tool_defs() -> Vec<ToolDef> {
    let mut defs = vec![
        ToolDef {
            name: "list_players",
            description: "Liste les joueurs connectés et les bots : nom, ID réseau (`id`), ID d'entité stable (`entity_id`, pour set_component et les outils anim_*), bot ou non, position (m), débit envoyé (octets/s), entités visibles (zone d'intérêt), RTT (ms, vrais joueurs). `bots: false` masque les bots ; 200 lignes au plus.",
            schema: object(json!({ "bots": { "type": "boolean" } }), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "server_metrics",
            description: "Mesures du serveur : fréquence visée et tenue, durée moyenne et maximale d'un tick (ms, sur les 100 derniers), joueurs, bots, entités, débit moyen et maximal par client (Ko/s), débit total. `within_targets` = tick moyen < 25 ms et < 20 Ko/s par client.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "spawn_bots",
            description: "Ajoute `n` bots (joueurs simulés qui marchent au hasard dans la zone `bot_area` du .seserver). Chaque bot reçoit sa propre réplication (zone d'intérêt, delta, quantification) comme un vrai client : sert à tester la montée en charge. Attendre quelques secondes puis lire server_metrics.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": MAX_BOTS_PER_CALL } }),
                &["n"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "spawn_builders",
            description: "Phase 29 : ajoute `n` bots bâtisseurs. Chacun reçoit une parcelle (3 × 3 cases de 3 m, propriétaire = le bot) et un arbre, puis construit sa maison action par action, validée par le serveur comme pour un joueur : fondations, murs, porte, fenêtres, étage, toit, escalier, meubles, semis, trou, arbre abattu, colocataire, porte verrouillée et clé donnée au voisin. Suivre l'avancement avec server_metrics (champ building) et building_list.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": MAX_BOTS_PER_CALL } }),
                &["n"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "kick_bots",
            description: "Retire des bots : les `n` plus récents, ou tous si `n` est absent. Les vrais joueurs ne sont jamais touchés.",
            schema: object(json!({ "n": { "type": "integer", "minimum": 1 } }), &[]),
            permission: Permission::Run,
            hints: ToolHints::DESTROY,
        },
        ToolDef {
            name: "bandwidth_report",
            description: "Bande passante par client sur la dernière seconde (phases 35 et 100) : octets/s envoyés (après zstd, surcoût UDP compris) et avant compression, taux de compression, entités mises à jour par seconde, octets par entité, budget (octets/s), apparitions en attente ; phase 100 : part instantanés / messages fiables, mises à jour par couche d'intérêt (near = proche, visible, audible, peripheral = derrière et silencieux), octets économisés par le delta par champ des instantanés et par les correctifs de composants (`patch`), mises à jour retenues pour regroupement, facteur de congestion (1 = budget entier, baisse quand le client perd des paquets) et pertes mesurées. Moyenne / max / budget global, mode (`optimized` ou `legacy` phase 9). `bots: false` masque les bots ; trié du plus servi au moins servi, `limit` lignes (défaut 20).",
            schema: object(
                json!({ "bots": { "type": "boolean" }, "limit": { "type": "integer", "minimum": 1, "maximum": 500 } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_bandwidth_budget",
            description: "Change le budget d'envoi (octets/s, 2000 à 1000000) d'un joueur / bot (`id` = ID d'entité) ou de tous et des suivants (sans `id`). Quand le budget est atteint, les entités les plus importantes passent d'abord (joueurs > PNJ > décor, proches, beaucoup bougé, pas envoyées depuis longtemps). Lire bandwidth_report quelques secondes après.",
            schema: object(
                json!({ "bytes_per_sec": { "type": "integer", "minimum": 2000, "maximum": 1000000 }, "id": { "type": "integer", "minimum": 1 } }),
                &["bytes_per_sec"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "combat_stats",
            description: "Statistiques du combat validé par le serveur (phase 35) : tirs, touches, ratés, bloqués (ligne de vue), refus par raison (cooldown = cadence trichée, out_of_range = portée, bad_tick = rembobinage au-delà du plafond, no_ammo…), morts, rembobinage moyen / max (ms), plafond de rembobinage, et les `last` derniers tirs (défaut 10) avec la partie du corps touchée, la position rembobinée de la cible et sa position actuelle.",
            schema: object(
                json!({ "last": { "type": "integer", "minimum": 0, "maximum": 256 } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "combat_fire",
            description: "Fait tirer l'entité `shooter` (ID réseau d'un joueur, d'un bot ou d'un PNJ : `id` dans list_players) vers le point `aim` (m ; [x, y] dans un monde 2D, [x, y, z] dans un monde 3D), comme si le tireur voyait le monde `rewind_ms` ms dans le passé (défaut 0 ; plafond : `max_rewind_ms` de combat_stats). Passe par la même validation que les vrais clients (cadence, munitions, portée, ligne de vue, cible vivante) : sert à tester le combat. Dans un monde 3D, la partie touchée (`part` : head, torso, arms, legs) multiplie les dégâts selon `parts` de l'arme ; combat_body donne où viser. Renvoie le résultat (touché, cible, partie, dégâts, santé restante ou raison du refus).",
            schema: object(
                json!({
                    "shooter": { "type": "integer", "minimum": 1 },
                    "aim": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 3 },
                    "rewind_ms": { "type": "number", "minimum": 0 }
                }),
                &["shooter", "aim"],
            ),
            permission: Permission::Run,
            hints: ToolHints::DESTROY,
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
            hints: ToolHints::SET,
        },
    ];
    // Phase 141 : portes, objets, corps touchable, essai à latence donnée.
    defs.extend(crate::actions::tool_defs());
    defs.extend(crate::smoothing::tool_defs());
    defs.extend(crate::walking::tool_defs());
    // Phase 142 : ce que les joueurs gardent.
    defs.extend(crate::player_state::tool_defs());
    defs.extend(crate::endurance::tool_defs());
    // Phase 39 : administration (kick, ban, mute, rollback, annonces…).
    defs.extend(se_admin::admin_tool_defs());
    // Phase 34 : sharding.
    defs.extend(crate::shard_tools::defs());
    // Phase 37 : file d'attente, liste blanche, liste de serveurs.
    defs.extend(crate::lobby::tool_defs());
    // Phase 36 : chat et voix.
    defs.extend(crate::social::social_tool_defs());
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
        let finished = [
            crate::actions::advance_probe(game),
            crate::smoothing::advance_probe(game),
        ];
        for answer in finished.into_iter().flatten() {
            say!(
                "[mcp] {} → {} : fini",
                answer.request.client,
                answer.request.tool
            );
            self.answer(answer.request, answer.result);
        }
        while let Ok(request) = self.server.requests.try_recv() {
            let line = format!("[mcp] {} → {}", request.client, request.tool);
            if let Some(def) = server_tool_defs()
                .into_iter()
                .find(|d| d.name == request.tool)
            {
                let probe = DEFERRED.contains(&request.tool.as_str());
                self.handle_server_tool(game, &def, request);
                if probe {
                    say!("{line} : essai demandé");
                    handled += 1;
                    continue;
                }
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
                    Ok(s) => say!("{line} : {s}"),
                    Err(e) => say!("{line} : erreur : {e}"),
                }
            }
            handled += 1;
        }
        handled
    }

    fn handle_server_tool(&mut self, game: &mut GameServer, def: &ToolDef, request: McpRequest) {
        if let Err(e) = se_mcp::check_bounds(&def.schema, &request.args) {
            self.answer(request, Err(e));
            return;
        }
        // Répond quand l'essai est fini, sans arrêter le serveur.
        if DEFERRED.contains(&request.tool.as_str()) {
            let refused = if request.tool == "net_probe" {
                crate::smoothing::start_probe(game, request)
            } else {
                crate::actions::start_probe(game, request)
            };
            if let Some(refused) = refused {
                self.answer(refused.request, refused.result);
            }
            return;
        }
        let result = if crate::admin::is_admin_tool(&request.tool) {
            let who = format!("mcp:{}", request.client);
            crate::admin::call(game, &who, &request.tool, &request.args)
        } else {
            call(game, &request.tool, &request.args)
        };
        self.answer(request, result);
    }

    /// Note l'appel dans le journal et envoie la réponse.
    fn answer(&mut self, request: McpRequest, result: Out) {
        let logged = match &result {
            Ok((_, summary)) => Ok(summary.clone()),
            Err(e) => Err(e.clone()),
        };
        self.log.push(
            &request.client,
            &request.tool,
            Value::Object(request.args),
            logged,
        );
        let _ = request.reply.send(result.map(|(content, _)| content));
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
    if let Some(out) = crate::social::call(game, tool, args) {
        return out;
    }
    if let Some(out) = crate::endurance::call(tool, args) {
        return out;
    }
    if let Some(out) = crate::player_state::call(game, tool, args) {
        return out;
    }
    if let Some(out) = crate::walking::call(game, tool, args) {
        return out;
    }
    if let Some(out) = crate::smoothing::call(game, tool, args) {
        return out;
    }
    if let Some(out) = crate::actions::call(game, tool, args) {
        return out;
    }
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
            // ID stable (`EntityId`) de chaque avatar, pour les outils de scène (phase 31).
            se_command::assign_ids(&mut game.engine.world, &game.engine.registry);
            let mut ids = game
                .engine
                .world
                .query::<(&se_net::NetId, &se_command::EntityId)>();
            let entity_ids: std::collections::HashMap<u32, u64> = ids
                .iter(&game.engine.world)
                .map(|(n, e)| (n.0, e.0))
                .collect();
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
                        "entity_id": entity_ids.get(&s.net_id),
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
        "bandwidth_report" => bandwidth_report(game, args),
        "set_bandwidth_budget" => {
            let bytes = args
                .get("bytes_per_sec")
                .and_then(Value::as_u64)
                .ok_or("argument « bytes_per_sec » manquant (entier de 2000 à 1000000 attendu)")?;
            let id = match args.get("id") {
                None => None,
                Some(v) => Some(
                    v.as_u64()
                        .and_then(|n| u32::try_from(n).ok())
                        .ok_or_else(|| format!("argument « id » invalide : {v}"))?,
                ),
            };
            let bytes = u32::try_from(bytes).unwrap_or(u32::MAX);
            let touched = game
                .net
                .set_client_budget(bytes, id)
                .map_err(|e| e.to_string())?;
            let summary = format!("budget {bytes} o/s pour {touched} client(s)");
            let value = json!({ "bytes_per_sec": bytes, "clients": touched, "id": id });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "combat_stats" => {
            let last = args.get("last").and_then(Value::as_u64).unwrap_or(10) as usize;
            let stats = game.combat.stats();
            let shots: Vec<&se_combat::ShotRecord> = game.combat.recent_shots().collect();
            let recent = &shots[shots.len().saturating_sub(last)..];
            let summary = format!(
                "{} tirs, {} touches, {} refus",
                stats.shots,
                stats.hits,
                stats.refused.values().sum::<u64>()
            );
            let value = json!({
                "stats": stats,
                "max_rewind_allowed_ms": game.combat.config.max_rewind_ms,
                "recent": recent,
            });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "combat_fire" => {
            let shooter = args
                .get("shooter")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok())
                .ok_or("argument « shooter » manquant (ID d'entité attendu)")?;
            let aim: Vec<f32> = args
                .get("aim")
                .and_then(Value::as_array)
                .and_then(|a| a.iter().map(|v| v.as_f64().map(|f| f as f32)).collect())
                .unwrap_or_default();
            // Un point du monde 3D [x, y, z] devient le plan du réseau (x, −z) et sa hauteur.
            let (aim, aim_height) = match aim[..] {
                [x, y] => ([x, y], None),
                [x, y, z] => ([x, -z], Some(y)),
                _ => {
                    return Err(
                        "argument « aim » invalide : [x, y] (monde 2D) ou [x, y, z] \
                                (monde 3D) en mètres attendu"
                            .into(),
                    );
                }
            };
            let rewind_ms = args.get("rewind_ms").and_then(Value::as_f64).unwrap_or(0.0);
            let now = game.net.tick();
            let request = se_net::FireRequest {
                shooter,
                client_id: 0,
                seq: 0,
                aim: aim.into(),
                aim_height,
                render_tick: f64::from(now) - rewind_ms * game.combat.config.tick_rate / 1000.0,
                received_tick: now,
            };
            let event = game.combat.resolve(&mut game.engine.world, &request, now);
            game.net.send_combat_event(&event);
            let summary = if event.hit {
                format!("touché : entité {:?}", event.target)
            } else {
                format!("raté : {}", event.reason.clone().unwrap_or_default())
            };
            let value = serde_json::to_value(&event).map_err(|e| e.to_string())?;
            Ok((vec![ToolContent::Json(value)], summary))
        }
        other if crate::shard_tools::handles(other) => crate::shard_tools::call(game, other, args),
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

fn bandwidth_report(game: &GameServer, args: &Map<String, Value>) -> Out {
    let with_bots = args.get("bots").and_then(Value::as_bool).unwrap_or(true);
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(20) as usize;
    let mut stats = game.net.viewer_stats(&game.engine.world);
    stats.sort_by_key(|s| std::cmp::Reverse(s.bandwidth.bytes_per_sec));
    let n = stats.len().max(1) as f64;
    let avg = |f: &dyn Fn(&se_net::ViewerStats) -> f64| stats.iter().map(f).sum::<f64>() / n;
    let avg_bytes = avg(&|s| s.bandwidth.bytes_per_sec as f64);
    let avg_raw = avg(&|s| s.bandwidth.raw_bytes_per_sec as f64);
    let max_bytes = stats.first().map_or(0, |s| s.bandwidth.bytes_per_sec);
    let rows: Vec<Value> = stats
        .iter()
        .filter(|s| with_bots || !s.bot)
        .take(limit)
        .map(|s| {
            json!({
                "name": s.name,
                "id": s.net_id,
                "bot": s.bot,
                "budget_bytes_per_sec": s.budget_bytes_per_sec,
                "visible": s.visible,
                "pending_spawns": s.pending_spawns,
                "bandwidth": s.bandwidth,
                "detail": detail_json(&s.detail),
                "congestion_factor": round2(f64::from(s.congestion_factor)),
                "packet_loss": s.packet_loss.map(round2),
            })
        })
        .collect();
    let mode = if game.net.legacy_replication() {
        "legacy"
    } else {
        "optimized"
    };
    let summary = format!(
        "{:.2} Ko/s par client en moyenne ({mode}), {} clients",
        avg_bytes / 1000.0,
        stats.len()
    );
    let value = json!({
        "mode": mode,
        "clients": stats.len(),
        "kb_per_client_avg": round2(avg_bytes / 1000.0),
        "kb_per_client_max": round2(max_bytes as f64 / 1000.0),
        "raw_kb_per_client_avg": round2(avg_raw / 1000.0),
        "compression_ratio": if avg_bytes > 0.0 { round2(avg_raw / avg_bytes) } else { 1.0 },
        "entity_updates_per_sec_avg": round1(avg(&|s| s.bandwidth.entity_updates_per_sec as f64)),
        "bytes_per_entity_avg": round2(avg(&|s| s.bandwidth.bytes_per_entity)),
        "default_budget_bytes_per_sec": game.net.config().client_budget_bytes_per_sec,
        "field_delta_saved_kb_avg": round2(avg(&|s| s.detail.field_delta_saved_bytes_per_sec as f64) / 1000.0),
        "patch_saved_kb_avg": round2(avg(&|s| s.detail.patch_saved_bytes_per_sec as f64) / 1000.0),
        "layer_updates_per_sec_avg": se_net::InterestLayer::ALL
            .iter()
            .map(|l| (l.name().to_owned(), json!(round1(avg(&|s| s.detail.layer_updates_per_sec[l.index()] as f64)))))
            .collect::<Map<String, Value>>(),
        "shown": rows.len(),
        "per_client": rows,
    });
    Ok((vec![ToolContent::Json(value)], summary))
}

/// Détail phase 100 d'un client, couches nommées.
fn detail_json(d: &se_net::DetailSummary) -> Value {
    let layers: Map<String, Value> = se_net::InterestLayer::ALL
        .iter()
        .map(|l| {
            (
                l.name().to_owned(),
                json!(d.layer_updates_per_sec[l.index()]),
            )
        })
        .collect();
    json!({
        "snapshot_bytes_per_sec": d.snapshot_bytes_per_sec,
        "reliable_bytes_per_sec": d.reliable_bytes_per_sec,
        "layer_updates_per_sec": layers,
        "field_delta_saved_bytes_per_sec": d.field_delta_saved_bytes_per_sec,
        "patch_saved_bytes_per_sec": d.patch_saved_bytes_per_sec,
        "held_updates_per_sec": d.held_updates_per_sec,
        "reliable_messages_per_sec": d.reliable_messages_per_sec,
    })
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn round1(v: impl Into<f64>) -> f64 {
    (v.into() * 10.0).round() / 10.0
}
