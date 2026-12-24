//! Outils MCP de la phase 62 : boutique (`store_*`) et actualités du launcher (`post_news`).
//!
//! - Les fichiers (`store.sestore`, `news.json`, relatifs aux assets) sont écrits par
//!   `Command::WriteFile` : annulables avec `undo` et journalisés.
//! - Un achat débite le porte-monnaie et remplit l'inventaire du gameplay (`Wallet`,
//!   `Inventory`, phase 48) en une commande annulable ; créditer des pièces passe par l'outil
//!   du gameplay `wallet_grant`. Liste de serveurs : `list_servers` (phase 37) ; modération :
//!   outils `admin_*` et `list_reports` (phase 39).
//! - Aucun paiement réel : les produits `real_money` sont refusés (accord de Thomas requis).

use se_command::{Command, EntityId};
use se_community::{NEWS_FILE, NewsFeed, unix_now};
use se_store::{
    PurchaseOrder, RealMoneyGate, STORE_EXTENSION, StoreCatalog, StoreItem, plan_purchase,
};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, arg_str, confirmed, json_text, safe_path};
use crate::{Permission, ToolContent, ToolContext, ToolDef, ToolHints};

/// Catalogue par défaut (relatif aux assets).
const DEFAULT_STORE: &str = "store.sestore";

fn object(properties: Value, required: &[&str]) -> Value {
    json!({ "type": "object", "properties": properties, "required": required })
}

/// Définitions des outils de ce module.
#[must_use]
pub fn defs() -> Vec<ToolDef> {
    use Permission::{Read, Scenes, Scripts};
    let file = json!({ "type": "string", "description": "Catalogue .sestore relatif aux assets (défaut store.sestore)" });
    vec![
        ToolDef {
            name: "store_list_items",
            description: "Liste la boutique en jeu : monnaie virtuelle, catégories, objets (prix, offres limitées, produits en argent réel). Les paiements en argent réel sont désactivés (real_money_enabled = false).",
            schema: object(json!({ "file": file }), &[]),
            permission: Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "store_add_item",
            description: "Ajoute ou remplace un objet de la boutique (fichier .sestore créé s'il manque, annulable). item = {id, name, category, price, description?, icon?, limited?: {from?, until? (secondes Unix), max_per_player?}, real_money?: {sku, price_cents, currency}}. Un produit real_money reste invendable tant que Thomas n'a pas activé les paiements réels. Remplacer un objet existant demande confirm: true.",
            schema: object(
                json!({ "file": file, "item": { "type": "object" }, "currency": { "type": "object", "description": "{id, name} : change la monnaie virtuelle" }, "confirm": { "type": "boolean" } }),
                &["item"],
            ),
            permission: Scripts,
            hints: ToolHints::OVERWRITE,
        },
        ToolDef {
            name: "store_purchase",
            description: "Achat en monnaie virtuelle par une entité, décidé par le serveur : vérifie le solde (« solde 30, prix 50 »), les offres limitées et la limite par joueur, puis débite le porte-monnaie du gameplay (Wallet.coins) et ajoute l'objet du gameplay de même id à Inventory, en une commande annulable notée au grand livre (audit exact).",
            schema: object(
                json!({ "id": { "type": "integer" }, "item": { "type": "string" }, "quantity": { "type": "integer", "minimum": 1 }, "file": file }),
                &["id", "item"],
            ),
            permission: Scenes,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "post_news",
            description: "Publie une actualité en tête du fil (news.json) affiché par le launcher. Annulable.",
            schema: object(
                json!({ "title": { "type": "string" }, "body": { "type": "string" }, "tags": { "type": "array", "items": { "type": "string" } }, "file": { "type": "string" } }),
                &["title", "body"],
            ),
            permission: Scripts,
            hints: ToolHints::CHANGE,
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
            "store_purchase" => self.store_purchase(client, args),
            "post_news" => self.post_news(client, args),
            _ => return None,
        })
    }

    fn store_catalog(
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

    fn community_write_file(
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
        let (path, catalog) = self.store_catalog(args)?;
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
        let (path, mut catalog) = self.store_catalog(args)?;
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
        self.community_write_file(client, "store_add_item", &path, catalog.to_json())?;
        let verb = if exists { "remplacé" } else { "ajouté" };
        let summary = format!(
            "objet « {id} » {verb} dans « {} » ({} objets)",
            path.display(),
            catalog.items.len()
        );
        reply(&json!({ "item": id, "replaced": exists }), summary)
    }

    fn store_purchase(&mut self, client: &str, args: &Map<String, Value>) -> Out {
        let (_, catalog) = self.store_catalog(args)?;
        let quantity = match args.get("quantity") {
            None | Some(Value::Null) => 1,
            Some(v) => v
                .as_u64()
                .and_then(|q| u32::try_from(q).ok())
                .ok_or("argument « quantity » invalide (entier ≥ 1)")?,
        };
        let order = PurchaseOrder::new(arg_entity(args)?, arg_str(args, "item")?, quantity);
        let (command, events, receipt) =
            plan_purchase(&mut self.engine.world, &catalog, &order).map_err(|e| e.to_string())?;
        self.execute(client, "store_purchase", command)?;
        se_gameplay::publish(&mut self.engine.world, events);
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
        self.community_write_file(client, "post_news", &path, text)?;
        let summary = format!("actualité n° {id} publiée ({} au total)", feed.items.len());
        reply(
            &json!({ "id": id, "file": path.display().to_string() }),
            summary,
        )
    }
}
