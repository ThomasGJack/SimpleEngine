//! Phase 37 côté serveur : enregistrement auprès du serveur maître (liste de serveurs) et
//! outils MCP du lobby (`list_queue`, `set_max_slots`, `join_bots`, `whitelist_add`,
//! `whitelist_remove`, `whitelist_list`, `list_servers`, `server_register_status`).

use std::sync::Arc;
use std::time::Duration;

use se_lobby::{MasterClient, Registrar, ServerFilter, ServerInfo, UreqHttp};
use se_mcp::{Permission, ToolContent, ToolDef, ToolHints};
use se_net::PROTOCOL_VERSION;
use serde_json::{Map, Value, json};

use crate::GameServer;

/// Lignes de file renvoyées au plus par `list_queue`.
pub const MAX_QUEUE_ROWS: usize = 500;
/// Délai des requêtes `list_servers` (appel bloquant sur le fil du serveur).
pub const LIST_TIMEOUT: Duration = Duration::from_secs(3);

type Out = Result<(Vec<ToolContent>, String), String>;

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Ce que le serveur annonce au serveur maître.
#[must_use]
pub fn server_info(game: &GameServer) -> ServerInfo {
    let config = game.net.config();
    ServerInfo {
        name: config.name.clone(),
        port: game.net.local_addr().map_or(config.port, |a| a.port()),
        address: None,
        game: config.lobby.game.clone(),
        players: u32::try_from(game.net.occupied_slots()).unwrap_or(u32::MAX),
        max_players: u32::try_from(game.net.max_slots()).unwrap_or(u32::MAX),
        queue: u32::try_from(game.net.queue_len()).unwrap_or(u32::MAX),
        tags: config.lobby.tags.clone(),
        protocol_version: PROTOCOL_VERSION,
        password: config.lobby.password.is_some(),
        region: config.lobby.region.clone(),
        whitelist: game.net.whitelist().enabled,
        mods: game.mods.as_ref().map_or(0, |m| {
            u32::try_from(m.mods.list.mods.len()).unwrap_or(u32::MAX)
        }),
        mods_bytes: game.mods.as_ref().map_or(0, |m| m.mods.list.total_bytes),
        mods_url: game.mods.as_ref().map(|m| m.url.clone()),
    }
}

/// Démarre les battements de cœur vers `master` (`public_address` : `ip:port` annoncé si
/// le serveur est derrière une redirection de port).
///
/// # Errors
/// Fil impossible à créer.
pub fn start_registration(
    game: &mut GameServer,
    master: &str,
    public_address: Option<String>,
) -> Result<(), se_lobby::LobbyError> {
    let mut info = server_info(game);
    info.address = public_address;
    let interval = Duration::from_secs(game.net.config().lobby.heartbeat_secs.max(1));
    let client = MasterClient::new(master, Arc::new(UreqHttp::default()));
    game.registrar = Some(Registrar::start(client, info, interval)?);
    Ok(())
}

/// Met à jour les chiffres annoncés (appelé à chaque tick, très léger).
pub fn refresh_registration(game: &GameServer) {
    if let Some(registrar) = &game.registrar {
        let fresh = server_info(game);
        registrar.update(|info| {
            let address = info.address.take();
            *info = fresh;
            info.address = address;
        });
    }
}

/// Outils MCP du lobby.
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    vec![
        ToolDef {
            name: "list_queue",
            description: "File d'attente du serveur (quand toutes les places sont prises) : places, places occupées, capacité de la file, puis chaque personne dans l'ordre d'entrée (position 1 = prochaine), nom, compte, prioritaire, numéro d'arrivée, ticks d'attente. 500 lignes au plus.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "set_max_slots",
            description: "Change le nombre de places de jeu. Si des places s'ouvrent, la file d'attente entre aussitôt dans l'ordre ; si on en retire, personne n'est expulsé (les suivants attendent).",
            schema: object(
                json!({ "slots": { "type": "integer", "description": "Joueurs admis en même temps", "minimum": 1, "maximum": 4096 } }),
                &["slots"],
            ),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "join_bots",
            description: "Fait arriver `n` bots par l'entrée normale (contrairement à spawn_bots) : place libre → en jeu, sinon file d'attente, file pleine → refusé. Sert à tester la file : ex. set_max_slots 1000 puis join_bots 1200 → 200 en file ; kick_bots libère des places.",
            schema: object(
                json!({ "n": { "type": "integer", "minimum": 1, "maximum": 5000 } }),
                &["n"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "whitelist_add",
            description: "Ajoute un compte à la liste blanche (format fournisseur:id, ex. steam:76561198000000000, discord:80351110224678912, dev:alice) et active la liste. Enregistré dans le fichier `[lobby] whitelist` du .seserver s'il est configuré.",
            schema: object(json!({ "account": { "type": "string" } }), &["account"]),
            permission: Permission::Run,
            hints: ToolHints::SET,
        },
        ToolDef {
            name: "whitelist_remove",
            description: "Retire un compte de la liste blanche (les joueurs déjà en jeu restent connectés).",
            schema: object(json!({ "account": { "type": "string" } }), &["account"]),
            permission: Permission::Run,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "whitelist_list",
            description: "Liste blanche : active ou non, fichier, comptes autorisés.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "list_servers",
            description: "Interroge le serveur maître (liste de serveurs) avec des filtres : name (sous-chaîne), game, min_players, max_players, free_slots, not_full, not_empty, tags (tous), protocol_version (`compatible: true` = celle de ce serveur), password (true/false), region, limit. `master` : URL, sinon celle du .seserver. HTTP seulement sans la feature https.",
            schema: object(
                json!({
                    "master": { "type": "string" },
                    "name": { "type": "string" },
                    "game": { "type": "string" },
                    "min_players": { "type": "integer", "minimum": 0 },
                    "max_players": { "type": "integer", "minimum": 0 },
                    "free_slots": { "type": "integer", "minimum": 0 },
                    "not_full": { "type": "boolean" },
                    "not_empty": { "type": "boolean" },
                    "tags": { "type": "array", "items": { "type": "string" } },
                    "compatible": { "type": "boolean" },
                    "password": { "type": "boolean" },
                    "region": { "type": "string" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 1000 }
                }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ.online(),
        },
        ToolDef {
            name: "server_register_status",
            description: "État de l'enregistrement de ce serveur auprès du serveur maître : URL, enregistré ou non, adresse retenue, battements réussis / ratés, dernière erreur, âge du dernier battement, et ce qui est annoncé.",
            schema: object(json!({}), &[]),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Vrai si `tool` est un outil du lobby.
#[must_use]
pub fn is_tool(tool: &str) -> bool {
    tool_defs().iter().any(|d| d.name == tool)
}

fn arg_u64(args: &Map<String, Value>, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .map(Some)
            .ok_or_else(|| format!("argument « {key} » invalide : {v} (entier ≥ 0 attendu)")),
    }
}

fn arg_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    args.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("argument « {key} » manquant (texte attendu)"))
}

fn json_out(value: Value, summary: String) -> Out {
    Ok((vec![ToolContent::Json(value)], summary))
}

/// Filtre de `list_servers` à partir des arguments MCP.
///
/// # Errors
/// Argument invalide.
pub fn filter_from_args(args: &Map<String, Value>) -> Result<ServerFilter, String> {
    let text = |k: &str| args.get(k).and_then(Value::as_str).map(str::to_owned);
    let flag = |k: &str| args.get(k).and_then(Value::as_bool);
    let small = |k: &str| -> Result<Option<u32>, String> {
        arg_u64(args, k)?
            .map(|v| u32::try_from(v).map_err(|_| format!("argument « {k} » trop grand")))
            .transpose()
    };
    let mut filter = ServerFilter {
        name: text("name"),
        game: text("game"),
        min_players: small("min_players")?,
        max_players: small("max_players")?,
        free_slots: small("free_slots")?,
        not_empty: flag("not_empty").unwrap_or(false),
        tags: args
            .get("tags")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        protocol_version: flag("compatible")
            .unwrap_or(false)
            .then_some(PROTOCOL_VERSION),
        password: flag("password"),
        region: text("region"),
        limit: arg_u64(args, "limit")?.map(|v| v as usize),
    };
    if flag("not_full") == Some(true) {
        filter.free_slots = Some(filter.free_slots.unwrap_or(0).max(1));
    }
    Ok(filter)
}

/// Exécute un outil du lobby.
///
/// # Errors
/// Message lisible.
pub fn call(game: &mut GameServer, tool: &str, args: &Map<String, Value>) -> Out {
    match tool {
        "list_queue" => {
            let rows = game.net.queue_rows();
            let value = json!({
                "slots": game.net.max_slots(),
                "occupied": game.net.occupied_slots(),
                "queue_len": rows.len(),
                "queue_capacity": game.net.queue_capacity(),
                "admitted_total": game.net.admissions().len(),
                "queue": rows.iter().take(MAX_QUEUE_ROWS).collect::<Vec<_>>(),
            });
            let summary = format!(
                "{}/{} places, {} en file",
                game.net.occupied_slots(),
                game.net.max_slots(),
                rows.len()
            );
            json_out(value, summary)
        }
        "set_max_slots" => {
            let slots = arg_u64(args, "slots")?
                .filter(|s| (1..=4096).contains(s))
                .ok_or("argument « slots » manquant ou hors limites (1 à 4096)")?;
            let before = game.net.max_slots();
            game.net.set_max_slots(slots as usize);
            json_out(
                json!({ "before": before, "slots": slots, "queue_len": game.net.queue_len() }),
                format!("places : {before} → {slots} (la file avance au prochain tick)"),
            )
        }
        "join_bots" => {
            let n = arg_u64(args, "n")?
                .filter(|n| (1..=5000).contains(n))
                .ok_or("argument « n » manquant ou hors limites (1 à 5000)")?;
            let report = game.net.join_bots(&mut game.engine.world, n as usize);
            let summary = format!(
                "{} entrés, {} en file, {} refusés",
                report.admitted.len(),
                report.queued,
                report.refused
            );
            let value = json!({
                "admitted": report.admitted.len(),
                "queued": report.queued,
                "refused": report.refused,
                "queue_len": game.net.queue_len(),
                "occupied": game.net.occupied_slots(),
            });
            json_out(value, summary)
        }
        "whitelist_add" | "whitelist_remove" => {
            let account = arg_str(args, "account")?;
            let changed = if tool == "whitelist_add" {
                game.net.whitelist_add(account)
            } else {
                game.net.whitelist_remove(account)
            }
            .map_err(|e| e.to_string())?;
            let wl = game.net.whitelist();
            let verb = if tool == "whitelist_add" {
                if changed {
                    "ajouté"
                } else {
                    "déjà présent"
                }
            } else if changed {
                "retiré"
            } else {
                "absent de la liste"
            };
            json_out(
                json!({ "account": account, "changed": changed, "enabled": wl.enabled, "count": wl.len() }),
                format!("{account} {verb} ({} comptes)", wl.len()),
            )
        }
        "whitelist_list" => {
            let wl = game.net.whitelist();
            let accounts: Vec<String> = wl.accounts().map(ToString::to_string).collect();
            json_out(
                json!({
                    "enabled": wl.enabled,
                    "file": wl.path().map(|p| p.display().to_string()),
                    "accounts": accounts,
                }),
                format!(
                    "liste blanche {} : {} comptes",
                    if wl.enabled { "active" } else { "inactive" },
                    wl.len()
                ),
            )
        }
        "list_servers" => {
            let master = args
                .get("master")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .or_else(|| game.net.config().lobby.master.clone())
                .ok_or("aucun serveur maître : passe « master » (ex. http://127.0.0.1:7800) ou mets `master` dans la section [lobby] du .seserver")?;
            let filter = filter_from_args(args)?;
            let client = MasterClient::new(master, Arc::new(UreqHttp::new(LIST_TIMEOUT)));
            let list = client.list(&filter).map_err(|e| e.to_string())?;
            let summary = format!(
                "{} serveurs sur {} correspondent ({} affichés)",
                list.matched,
                list.total,
                list.servers.len()
            );
            let value = serde_json::to_value(&list).map_err(|e| e.to_string())?;
            json_out(value, summary)
        }
        "server_register_status" => match &game.registrar {
            None => json_out(
                json!({ "registered": false, "master": null, "announced": server_info(game) }),
                "pas d'enregistrement : lancer le serveur avec --master URL ou [lobby] master"
                    .into(),
            ),
            Some(r) => {
                let status = r.status();
                let summary = if status.registered {
                    format!(
                        "enregistré auprès de {} comme {}",
                        status.master,
                        status.address.as_deref().unwrap_or("?")
                    )
                } else {
                    format!(
                        "non enregistré auprès de {} : {}",
                        status.master,
                        status
                            .last_error
                            .as_deref()
                            .unwrap_or("premier battement en cours")
                    )
                };
                json_out(json!({ "status": status, "announced": r.info() }), summary)
            }
        },
        other => Err(format!("outil du lobby « {other} » inconnu")),
    }
}
