//! Phase 34 : outils MCP du sharding (`list_shards`, `shard_metrics`, `create_instance`,
//! `close_instance`, `transfer_player`, `set_layer`), servis par chaque shard.
//!
//! Sans cluster (serveur seul), seuls `set_layer` et `shard_metrics` / `list_shards`
//! (qui le disent) répondent ; les autres expliquent comment lancer un cluster.

use glam::Vec2;
use se_ecs::entity::Entity;
use se_mcp::{Permission, ToolContent, ToolDef, ToolHints};
use se_net::{Layer, NetId};
use se_shard::{Ghost, ShardNode};
use serde_json::{Map, Value, json};

use crate::GameServer;

type Out = Result<(Vec<ToolContent>, String), String>;

const NOT_SHARDED: &str = "ce serveur n'est pas dans un cluster : lancer `server --cluster monde.secluster` (zones réparties sur plusieurs serveurs)";

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils du sharding.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "list_shards",
            description: "Liste les shards du cluster (zones de la carte .secluster et instances) : nom, type, rectangle (zones), adresse UDP, joueurs, bots, fantômes, tick moyen/max (ms), transferts reçus/envoyés, âge de l'information (s).",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "shard_metrics",
            description: "Mesures du shard qui répond : transferts reçus/envoyés (dont vrais joueurs), transferts reportés, fantômes créés/retirés/actuels, octets envoyés aux autres shards, marges (hystérésis, fantômes).",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "create_instance",
            description: "Crée un serveur d'instance (donjon, intérieur…) : shard dédié avec sa propre scène (`scene`, chemin .sescene, optionnel), son port UDP et sa plage d'identifiants. Y envoyer des joueurs avec transfer_player ; il se ferme seul quand il est vide depuis instances.idle_close_secs.",
            schema: object(
                json!({
                    "name": { "type": "string", "description": "lettres, chiffres, _ et -" },
                    "scene": { "type": "string" }
                }),
                &["name"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "close_instance",
            description: "Ferme une instance. Si elle a encore des occupants, `return_to` (nom de zone) est obligatoire : ils y sont renvoyés (transfert invisible) avant la fermeture.",
            schema: object(
                json!({ "name": { "type": "string" }, "return_to": { "type": "string" } }),
                &["name"],
            ),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "transfer_player",
            description: "Envoie un joueur ou un bot de ce shard vers un autre shard (zone ou instance) : le client change de serveur sans écran de chargement. `position` [x, y] optionnelle (défaut : position actuelle si elle est dans la zone visée, sinon son point d'apparition ; origine pour une instance).",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "shard": { "type": "string" },
                    "position": { "type": "array", "items": { "type": "number" }, "minItems": 2, "maxItems": 2 }
                }),
                &["id", "shard"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET.online(),
        },
        ToolDef {
            name: "set_layer",
            description: "Change la couche d'une entité répliquée (joueur, bot, objet) : deux entités de couches différentes ne se voient pas (intérieur, phase de quête). 0 = monde commun. Renvoie l'ancienne couche.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "layer": { "type": "integer", "description": "Nouvelle couche ; 0 : monde commun", "minimum": 0 }
                }),
                &["id", "layer"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
    ]
}

/// `true` si `tool` est un outil du sharding.
#[must_use]
pub fn handles(tool: &str) -> bool {
    defs().iter().any(|d| d.name == tool)
}

fn shard(game: &mut GameServer) -> Result<&mut ShardNode, String> {
    game.shard.as_mut().ok_or_else(|| NOT_SHARDED.to_owned())
}

fn arg_str<'a>(args: &'a Map<String, Value>, name: &str) -> Result<&'a str, String> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("argument « {name} » manquant (texte attendu)"))
}

fn arg_u64(args: &Map<String, Value>, name: &str) -> Result<u64, String> {
    match args.get(name) {
        None => Err(format!("argument « {name} » manquant (entier attendu)")),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| format!("argument « {name} » invalide : {v} (entier ≥ 0 attendu)")),
    }
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

/// Exécute un outil du sharding.
///
/// # Errors
/// Message lisible : argument manquant, shard ou joueur inconnu, serveur hors cluster.
pub fn call(game: &mut GameServer, tool: &str, args: &Map<String, Value>) -> Out {
    match tool {
        "list_shards" => {
            let node = game.shard.as_ref().ok_or_else(|| NOT_SHARDED.to_owned())?;
            let map = node.map();
            let rows: Vec<Value> =
                node.cluster_status(&game.net)
                    .into_iter()
                    .map(|(s, age)| {
                        let rect = map.zones.iter().find(|z| z.name == s.name).map(
                            |z| json!({ "min": [z.min.x, z.min.y], "max": [z.max.x, z.max.y] }),
                        );
                        json!({
                            "name": s.name,
                            "kind": s.kind,
                            "rect": rect,
                            "addr": s.addr.map(|a| a.to_string()),
                            "players": s.players,
                            "bots": s.bots,
                            "ghosts": s.ghosts,
                            "tick_ms_avg": round1(s.tick_ms_avg),
                            "tick_ms_max": round1(s.tick_ms_max),
                            "transfers_in": s.transfers_in,
                            "transfers_out": s.transfers_out,
                            "age_s": round1(age),
                        })
                    })
                    .collect();
            let summary = format!("{} shards (vu depuis « {} »)", rows.len(), node.name());
            let value = json!({
                "answered_by": node.name(),
                "handoff_margin": map.handoff_margin,
                "ghost_margin": map.ghost_margin,
                "shards": rows,
            });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "shard_metrics" => {
            let node = game.shard.as_ref().ok_or_else(|| NOT_SHARDED.to_owned())?;
            let status = node.status(&game.net);
            let stats = node.stats();
            let summary = format!(
                "« {} » : {} transferts reçus, {} envoyés, {} fantômes, tick {:.2} ms",
                status.name,
                stats.transfers_in,
                stats.transfers_out,
                status.ghosts,
                status.tick_ms_avg
            );
            let value = json!({
                "status": status,
                "stats": stats,
                "link_bytes": node.link_bytes(),
                "net_id_base": node.net_id_base(),
                "handoff_margin": node.map().handoff_margin,
                "ghost_margin": node.map().ghost_margin,
            });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "create_instance" => {
            let name = arg_str(args, "name")?.to_owned();
            let scene = args
                .get("scene")
                .and_then(Value::as_str)
                .map(std::path::PathBuf::from);
            let info = shard(game)?
                .create_instance(&name, scene)
                .map_err(|e| e.to_string())?;
            let summary = format!("instance « {} » ouverte sur UDP {}", info.name, info.addr);
            let value = serde_json::to_value(&info).map_err(|e| e.to_string())?;
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "close_instance" => {
            let name = arg_str(args, "name")?.to_owned();
            let return_to = args.get("return_to").and_then(Value::as_str);
            shard(game)?
                .close_instance(&name, return_to)
                .map_err(|e| e.to_string())?;
            let summary = format!("fermeture de l'instance « {name} » demandée");
            let value = json!({ "closing": name, "return_to": return_to });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "transfer_player" => {
            let id = u32::try_from(arg_u64(args, "id")?).map_err(|e| e.to_string())?;
            let to = arg_str(args, "shard")?.to_owned();
            let position = match args.get("position") {
                None => None,
                Some(v) => {
                    let xy: Vec<f64> = v
                        .as_array()
                        .map(|a| a.iter().filter_map(Value::as_f64).collect())
                        .unwrap_or_default();
                    if xy.len() != 2 {
                        return Err(format!(
                            "argument « position » invalide : {v} ([x, y] attendu)"
                        ));
                    }
                    Some(Vec2::new(xy[0] as f32, xy[1] as f32))
                }
            };
            let GameServer {
                engine, net, shard, ..
            } = game;
            let node = shard.as_mut().ok_or_else(|| NOT_SHARDED.to_owned())?;
            let report = node
                .transfer(net, &mut engine.world, &engine.registry, id, &to, position)
                .map_err(|e| e.to_string())?;
            let summary = format!("{} ({id}) : {} → {}", report.name, report.from, report.to);
            let value = serde_json::to_value(&report).map_err(|e| e.to_string())?;
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "set_layer" => {
            let id = u32::try_from(arg_u64(args, "id")?).map_err(|e| e.to_string())?;
            let layer = u32::try_from(arg_u64(args, "layer")?).map_err(|e| e.to_string())?;
            let world = &mut game.engine.world;
            let mut query = world.query::<(Entity, &NetId, Option<&Layer>, Option<&Ghost>)>();
            let mut found = None;
            let mut ids = Vec::new();
            for (entity, net_id, current, ghost) in query.iter(world) {
                if net_id.0 == id {
                    found = Some((
                        entity,
                        current.map_or(0, |l| l.0),
                        ghost.map(|g| g.owner.clone()),
                    ));
                } else if ids.len() < 20 {
                    ids.push(net_id.0);
                }
            }
            let Some((entity, previous, ghost)) = found else {
                ids.sort_unstable();
                return Err(format!(
                    "aucune entité répliquée n° {id} sur ce serveur ; identifiants existants (20 premiers) : {ids:?}"
                ));
            };
            if let Some(owner) = ghost {
                return Err(format!(
                    "l'entité {id} est un fantôme possédé par le shard « {owner} » : appeler set_layer sur ce shard"
                ));
            }
            if layer == 0 {
                world.entity_mut(entity).remove::<Layer>();
            } else {
                world.entity_mut(entity).insert(Layer(layer));
            }
            let summary = format!("entité {id} : couche {previous} → {layer}");
            let value = json!({ "id": id, "previous": previous, "layer": layer });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        other => Err(format!(
            "outil de sharding « {other} » inconnu ; outils : list_shards, shard_metrics, create_instance, close_instance, transfer_player, set_layer"
        )),
    }
}
