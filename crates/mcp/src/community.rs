//! Outils MCP de la phase 62 : boutique (`store_*`), annuaire de serveurs, modération et
//! actualités.
//!
//! - Les fichiers (`store.sestore`, `moderation.json`, `news.json`, relatifs aux assets)
//!   sont écrits par `Command::WriteFile` : annulables avec `undo` et journalisés.
//! - Soldes et inventaires sont des composants ECS (`Wallet`, `Inventory`) modifiés par
//!   des commandes du serveur autoritaire.
//! - Aucun paiement réel : les produits `real_money` sont refusés (accord de Thomas requis).

use se_command::{Command, EntityId};
use se_community::{
    Ban, DirectoryClient, MODERATION_FILE, ModerationList, NEWS_FILE, NewsFeed, ReportStatus,
    unix_now,
};
use se_store::{
    PurchaseOrder, RealMoneyGate, STORE_EXTENSION, StoreCatalog, StoreItem, plan_grant,
    plan_purchase, register_store_components,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::{Permission, ToolContent, ToolContext, ToolDef};

/// Catalogue par défaut (relatif aux assets).
const DEFAULT_STORE: &str = "store.sestore";

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Run, Scenes, Scripts};
    let file = json!({ "type": "string", "description": "Catalogue .sestore relatif aux assets (défaut store.sestore)" });
    vec![
        ToolDef {
            name: "store_list_items",
            description: "Liste la boutique en jeu : monnaie virtuelle, catégories, objets (prix, offres limitées, produits en argent réel). Les paiements en argent réel sont désactivés (real_money_enabled = false).",
            schema: object(json!({ "file": file }), &[]),
            permission: Read,
        },
        ToolDef {
            name: "store_add_item",
            description: "Ajoute ou remplace un objet de la boutique (fichier .sestore créé s'il manque, annulable). item = {id, name, category, price, description?, icon?, limited?: {from?, until? (secondes Unix), max_per_player?}, real_money?: {sku, price_cents, currency}}. Un produit real_money reste invendable tant que Thomas n'a pas activé les paiements réels. Remplacer un objet existant demande confirm: true.",
            schema: object(
                json!({ "file": file, "item": { "type": "object" }, "currency": { "type": "object", "description": "{id, name} : change la monnaie virtuelle" }, "confirm": { "type": "boolean" } }),
                &["item"],
            ),
            permission: Scripts,
        },
        ToolDef {
            name: "store_grant_currency",
            description: "Crédite (amount > 0) ou débite (amount < 0) la monnaie virtuelle d'une entité (composant Wallet). Décision du serveur, annulable avec undo.",
            schema: object(
                json!({ "id": { "type": "integer" }, "amount": { "type": "integer" } }),
                &["id", "amount"],
            ),
            permission: Scenes,
        },
        ToolDef {
            name: "store_purchase",
            description: "Achat en monnaie virtuelle par une entité, décidé par le serveur : vérifie le solde (« solde 30, prix 50 »), les offres limitées et la limite par joueur, puis débite Wallet et ajoute à Inventory en une commande annulable.",
            schema: object(
                json!({ "id": { "type": "integer" }, "item": { "type": "string" }, "quantity": { "type": "integer", "minimum": 1 }, "file": file }),
                &["id", "item"],
            ),
            permission: Scenes,
        },
        ToolDef {
            name: "list_servers",
            description: "Liste les serveurs de jeu vivants d'un annuaire (nom, adresse, joueurs, places, version, étiquettes), comme le navigateur de serveurs du launcher.",
            schema: object(
                json!({ "url": { "type": "string", "description": "ex. http://127.0.0.1:7880" } }),
                &["url"],
            ),
            permission: Read,
        },
        ToolDef {
            name: "ban_player",
            description: "Bannit un joueur (par nom) dans moderation.json : le serveur relit le fichier à chaud, expulse le joueur s'il est connecté et refuse ses connexions avec la raison. minutes absent = définitif. Remplacer un bannissement existant demande confirm: true. Annulable.",
            schema: object(
                json!({ "player": { "type": "string" }, "reason": { "type": "string" }, "minutes": { "type": "integer", "minimum": 1 }, "file": { "type": "string" }, "confirm": { "type": "boolean" } }),
                &["player", "reason"],
            ),
            permission: Run,
        },
        ToolDef {
            name: "unban_player",
            description: "Lève le bannissement d'un joueur (moderation.json). Annulable.",
            schema: object(
                json!({ "player": { "type": "string" }, "file": { "type": "string" } }),
                &["player"],
            ),
            permission: Run,
        },
        ToolDef {
            name: "list_reports",
            description: "Liste les signalements de joueurs et les bannissements (moderation.json). status filtre : open, actioned, dismissed.",
            schema: object(
                json!({ "status": { "type": "string" }, "file": { "type": "string" } }),
                &[],
            ),
            permission: Read,
        },
        ToolDef {
            name: "resolve_report",
            description: "Change l'état d'un signalement : actioned (sanction prise) ou dismissed (classé). Annulable.",
            schema: object(
                json!({ "id": { "type": "integer" }, "status": { "type": "string", "enum": ["open", "actioned", "dismissed"] }, "file": { "type": "string" } }),
                &["id", "status"],
            ),
            permission: Run,
        },
        ToolDef {
            name: "post_news",
            description: "Publie une actualité en tête du fil (news.json) affiché par le launcher. Annulable.",
            schema: object(
                json!({ "title": { "type": "string" }, "body": { "type": "string" }, "tags": { "type": "array", "items": { "type": "string" } }, "file": { "type": "string" } }),
                &["title", "body"],
            ),
            permission: Scripts,
        },
    ]
}

fn opt_file<'a>(args: &'a Map<String, Value>, default: &'a str) -> &'a str {
    args.get("file").and_then(Value::as_str).unwrap_or(default)
}

fn arg_entity(args: &Map<String, Value>) -> Result<EntityId, String> {
    args.get("id")
        .and_then(Value::as_u64)
        .filter(|id| *id >= 1)
        .map(EntityId)
        .ok_or_else(|| "argument « id » manquant ou invalide (entier ≥ 1 attendu)".to_owned())
}

fn reply(value: &Value, summary: String) -> Out {
    Ok((
        vec![json_text(value), ToolContent::Text(summary.clone())],
        summary,
    ))
}

impl ToolContext<'_> {
    /// Outils de la phase 62 ; `None` si `tool` n'en fait pas partie.
    pub(crate) fn call_community(
        &mut self,
        client: &str,
        tool: &str,
        args: &Map<String, Value>,
    ) -> Option<Out> {
        Some(match tool {
            "store_list_items" => self.store_list(args),
            "store_add_item" => self.store_add(client, args),
            "store_grant_currency" => self.store_grant(client, args),
            "store_purchase" => self.store_purchase(client, args),
            "list_servers" => list_servers(args),
            "ban_player" => self.ban_player(client, args),
            "unban_player" => self.unban_player(client, args),
            "list_reports" => self.list_reports(args),
            "resolve_report" => self.resolve_report(client, args),
            "post_news" => self.post_news(client, args),
            _ => return None,
        })
    }

    fn catalog(
        &self,
        args: &Map<String, Value>,
    ) -> Result<(std::path::PathBuf, StoreCatalog), String> {
        let path = safe_path(
            self.assets_root,
            opt_file(args, DEFAULT_STORE),
            STORE_EXTENSION,
        )?;
        let catalog = StoreCatalog::load_or_default(&path).map_err(|e| e.to_string())?;
        Ok((path, catalog))
    }

    fn write_file(
        &mut self,
        client: &str,
        tool: &str,
        path: &std::path::Path,
        text: String,
    ) -> Result<(), String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| format!("dossier « {} » : {e}", dir.display()))?;
        }
        self.execute(
            client,
            tool,
            Command::WriteFile {
                path: path.display().to_string(),
                contents: Some(text.into_bytes()),
            },
        )
        .map(|_| ())
    }

    fn store_list(&mut self, args: &Map<String, Value>) -> Out {
        let (path, catalog) = self.catalog(args)?;
        let value = json!({
            "file": path.display().to_string(),
            "currency": catalog.currency,
            "categories": catalog.categories(),
            "items": catalog.items,
            "real_money_enabled": RealMoneyGate.enabled(),
        });
        let summary = format!("{} objet(s) en boutique", catalog.items.len());
        reply(&value, summary)
    }

    fn store_add(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (path, mut catalog) = self.catalog(args)?;
        let item: StoreItem = serde_json::from_value(args.get("item").cloned().unwrap_or_default())
            .map_err(|e| {
                format!(
                    "argument « item » invalide : {e} ; champs : id, name, category, price, description, icon, limited, real_money"
                )
            })?;
        if let Some(c) = args.get("currency") {
            catalog.currency = serde_json::from_value(c.clone()).map_err(|e| {
                format!("argument « currency » invalide : {e} ; attendu {{id, name}}")
            })?;
        }
        let exists = catalog.items.iter().any(|i| i.id == item.id);
        if exists && !confirmed(args) {
            return Err(format!(
                "confirmation requise : l'objet « {} » existe déjà et sera remplacé. Rappelez store_add_item avec \"confirm\": true",
                item.id
            ));
        }
        let id = item.id.clone();
        catalog.upsert(item).map_err(|e| e.to_string())?;
        self.write_file(client, "store_add_item", &path, catalog.to_json())?;
        let verb = if exists { "remplacé" } else { "ajouté" };
        let summary = format!(
            "objet « {id} » {verb} dans « {} » ({} objets)",
            path.display(),
            catalog.items.len()
        );
        reply(&json!({ "item": id, "replaced": exists }), summary)
    }

    fn ensure_store_components(&mut self) -> Result<(), String> {
        register_store_components(&mut self.engine.registry).map_err(|e| e.to_string())
    }

    fn store_grant(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.ensure_store_components()?;
        let id = arg_entity(args)?;
        let amount = args
            .get("amount")
            .and_then(Value::as_i64)
            .ok_or("argument « amount » manquant (entier, négatif pour débiter)")?;
        let (command, balance) =
            plan_grant(&mut self.engine.world, id, amount).map_err(|e| e.to_string())?;
        self.execute(client, "store_grant_currency", command)?;
        let summary = format!("entité {} : solde {balance} ({amount:+})", id.0);
        reply(&json!({ "id": id.0, "balance": balance }), summary)
    }

    fn store_purchase(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        self.ensure_store_components()?;
        let (_, catalog) = self.catalog(args)?;
        let quantity = match args.get("quantity") {
            None | Some(Value::Null) => 1,
            Some(v) => v
                .as_u64()
                .and_then(|q| u32::try_from(q).ok())
                .ok_or("argument « quantity » invalide (entier ≥ 1)")?,
        };
        let order = PurchaseOrder::new(arg_entity(args)?, arg_str(args, "item")?, quantity);
        let (command, receipt) =
            plan_purchase(&mut self.engine.world, &catalog, &order).map_err(|e| e.to_string())?;
        self.execute(client, "store_purchase", command)?;
        let summary = format!(
            "entité {} a acheté {} × « {} » pour {} {} (solde {} → {})",
            receipt.entity,
            receipt.quantity,
            receipt.item,
            receipt.price,
            catalog.currency.name,
            receipt.balance_before,
            receipt.balance_after
        );
        reply(&serde_json::to_value(&receipt).unwrap_or_default(), summary)
    }

    fn moderation(
        &self,
        args: &Map<String, Value>,
    ) -> Result<(std::path::PathBuf, ModerationList), String> {
        let path = safe_path(self.assets_root, opt_file(args, MODERATION_FILE), "json")?;
        let list = ModerationList::load(&path).map_err(|e| e.to_string())?;
        Ok((path, list))
    }

    fn save_moderation(
        &mut self,
        client: &str,
        tool: &str,
        path: &std::path::Path,
        list: &ModerationList,
    ) -> Result<(), String> {
        let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())? + "\n";
        self.write_file(client, tool, path, text)
    }

    fn ban_player(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (path, mut list) = self.moderation(args)?;
        let player = arg_str(args, "player")?.trim().to_owned();
        if player.is_empty() {
            return Err("argument « player » vide".into());
        }
        let reason = arg_str(args, "reason")?.to_owned();
        let now = unix_now();
        if list.active_ban(&player, now).is_some() && !confirmed(args) {
            return Err(format!(
                "confirmation requise : « {player} » est déjà banni ; rappelez ban_player avec \"confirm\": true pour remplacer"
            ));
        }
        let until = args
            .get("minutes")
            .and_then(Value::as_u64)
            .map(|m| now + m.saturating_mul(60));
        list.ban(Ban {
            player: player.clone(),
            reason: reason.clone(),
            by: format!("ia:{client}"),
            at: now,
            until,
        });
        self.save_moderation(client, "ban_player", &path, &list)?;
        let summary = match until {
            Some(u) => format!("« {player} » banni jusqu'à {u} : {reason}"),
            None => format!("« {player} » banni définitivement : {reason}"),
        };
        reply(
            &json!({ "player": player, "until": until, "file": path.display().to_string() }),
            summary,
        )
    }

    fn unban_player(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (path, mut list) = self.moderation(args)?;
        let player = arg_str(args, "player")?;
        if !list.unban(player) {
            let banned: Vec<&str> = list.bans.iter().map(|b| b.player.as_str()).collect();
            return Err(format!(
                "« {player} » n'est pas banni ; joueurs bannis : {}",
                if banned.is_empty() {
                    "aucun".into()
                } else {
                    banned.join(", ")
                }
            ));
        }
        self.save_moderation(client, "unban_player", &path, &list)?;
        let summary = format!("bannissement de « {player} » levé");
        reply(&json!({ "player": player }), summary)
    }

    fn list_reports(&mut self, args: &Map<String, Value>) -> Out {
        let (_, list) = self.moderation(args)?;
        let filter = args.get("status").and_then(Value::as_str);
        let reports: Vec<_> = list
            .reports
            .iter()
            .filter(|r| {
                filter.is_none_or(|f| serde_json::to_value(r.status).ok() == Some(Value::from(f)))
            })
            .collect();
        let summary = format!(
            "{} signalement(s), {} bannissement(s)",
            reports.len(),
            list.bans.len()
        );
        reply(&json!({ "reports": reports, "bans": list.bans }), summary)
    }

    fn resolve_report(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (path, mut list) = self.moderation(args)?;
        let id = args
            .get("id")
            .and_then(Value::as_u64)
            .ok_or("argument « id » manquant (entier)")?;
        let status: ReportStatus = serde_json::from_value(Value::from(arg_str(args, "status")?))
            .map_err(|_| {
                "argument « status » invalide ; valeurs : open, actioned, dismissed".to_owned()
            })?;
        list.set_report_status(id, status)
            .map_err(|e| e.to_string())?;
        self.save_moderation(client, "resolve_report", &path, &list)?;
        let summary = format!("signalement {id} : {}", arg_str(args, "status")?);
        reply(&json!({ "id": id }), summary)
    }

    fn post_news(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let path = safe_path(self.assets_root, opt_file(args, NEWS_FILE), "json")?;
        let mut feed = NewsFeed::load(&path).map_err(|e| e.to_string())?;
        let tags: Vec<String> = match args.get("tags") {
            None | Some(Value::Null) => Vec::new(),
            Some(v) => serde_json::from_value(v.clone())
                .map_err(|_| "argument « tags » : liste de textes attendue".to_owned())?,
        };
        let id = feed
            .post(
                arg_str(args, "title")?,
                arg_str(args, "body")?,
                tags,
                unix_now(),
            )
            .map_err(|e| e.to_string())?;
        let text = serde_json::to_string_pretty(&feed).map_err(|e| e.to_string())? + "\n";
        self.write_file(client, "post_news", &path, text)?;
        let summary = format!("actualité n° {id} publiée ({} au total)", feed.items.len());
        reply(
            &json!({ "id": id, "file": path.display().to_string() }),
            summary,
        )
    }
}

fn list_servers(args: &Map<String, Value>) -> Out {
    let url = arg_str(args, "url")?;
    let listing = DirectoryClient::new(url)
        .servers()
        .map_err(|e| e.to_string())?;
    let players: u32 = listing.servers.iter().map(|s| s.players).sum();
    let summary = format!(
        "{} serveur(s), {players} joueur(s) en ligne",
        listing.servers.len()
    );
    reply(&serde_json::to_value(&listing).unwrap_or_default(), summary)
}
