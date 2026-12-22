//! Économie : porte-monnaie, échanges atomiques, boutiques à prix dynamiques, grand livre.
//!
//! Le grand livre ([`EconomyLedger`]) note tout objet et toute pièce qui apparaît ou disparaît.
//! L'audit ([`audit`]) vérifie qu'à tout instant « ce qui existe = créé − détruit », objet par
//! objet : une duplication (ou une perte) est détectée immédiatement.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use se_command::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::inventory::{ItemStack, check_items, data, inventory};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx};
use crate::{GameData, GameResult, GameplayError, service};

/// Porte-monnaie.
#[derive(Component, Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wallet {
    /// Pièces.
    pub coins: i64,
}

impl GameComponent for Wallet {
    const NAME: &'static str = "Wallet";
}

/// Plus grande somme qu'un porte-monnaie ou une caisse peut contenir (2^53 − 1) : au-delà,
/// Luau et JSON arrondiraient les montants. Un gain qui la dépasserait est refusé.
pub const MAX_COINS: i64 = 9_007_199_254_740_991;

const WALLET_HINT: &str = "ajouter {\"Wallet\": {\"coins\": 0}}";

/// Grand livre de l'économie (entité unique « EconomyLedger »).
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EconomyLedger {
    /// Objets apparus (récompenses, fabrication, récolte…).
    pub items_created: BTreeMap<String, u64>,
    /// Objets détruits (consommation, ingrédients…).
    pub items_destroyed: BTreeMap<String, u64>,
    /// Pièces créées.
    pub coins_created: u64,
    /// Pièces détruites.
    pub coins_destroyed: u64,
    /// Nombre d'échanges réussis.
    pub trades: u64,
}

impl GameComponent for EconomyLedger {
    const NAME: &'static str = "EconomyLedger";
}

fn ledger_update(tx: &mut Tx<'_>, f: impl FnOnce(&mut EconomyLedger)) {
    let id = tx.singleton::<EconomyLedger>();
    let mut ledger = tx
        .get::<EconomyLedger>(id)
        .ok()
        .flatten()
        .unwrap_or_default();
    f(&mut ledger);
    let _ = tx.set(id, ledger);
}

/// Note des objets et des pièces apparus.
pub fn note_created(tx: &mut Tx<'_>, stacks: &[ItemStack], coins: u64) {
    if stacks.is_empty() && coins == 0 {
        return;
    }
    ledger_update(tx, |l| {
        for s in stacks {
            *l.items_created.entry(s.item.clone()).or_insert(0) += u64::from(s.count);
        }
        l.coins_created = l.coins_created.saturating_add(coins);
    });
}

/// Note des objets et des pièces détruits.
pub fn note_destroyed(tx: &mut Tx<'_>, stacks: &[ItemStack], coins: u64) {
    if stacks.is_empty() && coins == 0 {
        return;
    }
    ledger_update(tx, |l| {
        for s in stacks {
            *l.items_destroyed.entry(s.item.clone()).or_insert(0) += u64::from(s.count);
        }
        l.coins_destroyed = l.coins_destroyed.saturating_add(coins);
    });
}

/// Porte-monnaie d'une entité.
///
/// # Errors
/// Entité ou porte-monnaie absent.
pub fn wallet(tx: &mut Tx<'_>, id: EntityId) -> GameResult<Wallet> {
    tx.require::<Wallet>(id, WALLET_HINT)
}

/// Ajoute (ou retire si négatif) des pièces sans création : à combiner dans une même action.
///
/// # Errors
/// Solde insuffisant, ou solde qui dépasserait [`MAX_COINS`].
pub fn add_coins(tx: &mut Tx<'_>, id: EntityId, delta: i64) -> GameResult<()> {
    if delta == 0 {
        return Ok(());
    }
    let mut w = wallet(tx, id)?;
    let after = w.coins.saturating_add(delta);
    if delta < 0 && after < 0 {
        return Err(GameplayError::refused(format!(
            "pas assez de pièces : l'entité {id} a {}, il en faut {}",
            w.coins,
            delta.unsigned_abs()
        )));
    }
    if delta > 0 && after > MAX_COINS {
        return Err(GameplayError::refused(format!(
            "gain refusé : l'entité {id} a {} pièces, {delta} de plus dépasserait la limite de {MAX_COINS}",
            w.coins
        )));
    }
    w.coins = after;
    tx.set(id, w)
}

/// Crée `coins` pièces pour une entité (salaire, récompense) : porte-monnaie ajouté s'il
/// manque, création notée au grand livre.
///
/// # Errors
/// Entité absente, solde qui dépasserait [`MAX_COINS`].
pub fn reward_coins(tx: &mut Tx<'_>, id: EntityId, coins: i64) -> GameResult<()> {
    if coins <= 0 {
        return Ok(());
    }
    if tx.get::<Wallet>(id)?.is_none() {
        tx.set(id, Wallet::default())?;
    }
    add_coins(tx, id, coins)?;
    note_created(tx, &[], coins.unsigned_abs());
    Ok(())
}

/// Article de boutique.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShopEntry {
    /// Objet.
    pub item: String,
    /// Stock actuel.
    #[serde(default)]
    pub stock: u32,
    /// Prix de base (0 = valeur de l'objet).
    #[serde(default)]
    pub price: i64,
    /// Stock visé : en dessous le prix monte, au-dessus il baisse (0 = stock de départ).
    #[serde(default)]
    pub target: u32,
}

fn default_buy_ratio() -> f64 {
    0.6
}

/// Boutique tenue par une entité (PNJ, distributeur…) : stock, caisse, prix dynamiques.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shop {
    /// Articles.
    pub entries: Vec<ShopEntry>,
    /// Caisse (pièces).
    #[serde(default)]
    pub coins: i64,
    /// Part du prix payée quand la boutique rachète (défaut 0,6).
    #[serde(default = "default_buy_ratio")]
    pub buy_ratio: f64,
}

impl GameComponent for Shop {
    const NAME: &'static str = "Shop";
}

impl ShopEntry {
    fn base(&self, data: &GameData) -> i64 {
        if self.price > 0 {
            self.price
        } else {
            data.items.get(&self.item).map_or(1, |d| d.value.max(1))
        }
    }

    /// Prix d'une unité au stock `stock` (offre et demande, entre ×0,5 et ×2).
    #[must_use]
    pub fn unit_price(&self, data: &GameData, stock: u32) -> i64 {
        let target = f64::from(self.target.max(1));
        let factor = (1.0 + 0.5 * (target - f64::from(stock)) / target).clamp(0.5, 2.0);
        ((self.base(data) as f64) * factor).ceil().max(1.0) as i64
    }
}

impl Shop {
    /// Coût d'achat de `count` unités (prix recalculé à chaque unité, plafonné à [`i64::MAX`]).
    #[must_use]
    pub fn buy_cost(&self, entry: &ShopEntry, data: &GameData, count: u32) -> i64 {
        (0..count)
            .map(|i| entry.unit_price(data, entry.stock.saturating_sub(i).saturating_sub(1)))
            .fold(0, i64::saturating_add)
    }

    /// Somme reçue en revendant `count` unités (plafonnée à [`i64::MAX`]).
    #[must_use]
    pub fn sell_gain(&self, entry: &ShopEntry, data: &GameData, count: u32) -> i64 {
        (0..count)
            .map(|i| {
                let stock = entry.stock.saturating_add(i).saturating_add(1);
                (entry.unit_price(data, stock) as f64 * self.buy_ratio).floor() as i64
            })
            .fold(0, i64::saturating_add)
    }
}

const SHOP_HINT: &str =
    "appeler shop.open avec un modèle de boutique (`template`) ou des articles (`entries`)";

/// Échange atomique : `a` donne `a_items` + `a_coins`, `b` donne `b_items` + `b_coins`.
///
/// # Errors
/// Il manque un objet, de la place ou des pièces d'un côté : rien ne bouge.
pub fn exchange(
    tx: &mut Tx<'_>,
    a: EntityId,
    b: EntityId,
    a_items: &[ItemStack],
    a_coins: i64,
    b_items: &[ItemStack],
    b_coins: i64,
) -> GameResult<()> {
    if a == b {
        return Err(GameplayError::refused(
            "une entité ne peut pas échanger avec elle-même",
        ));
    }
    if !(0..=MAX_COINS).contains(&a_coins) || !(0..=MAX_COINS).contains(&b_coins) {
        return Err(GameplayError::refused(format!(
            "les montants échangés doivent être entre 0 et {MAX_COINS}"
        )));
    }
    let data = data(tx);
    check_items(&data, a_items)?;
    check_items(&data, b_items)?;
    let mut inv_a = inventory(tx, a)?;
    let mut inv_b = inventory(tx, b)?;
    inv_a.remove_all(a_items)?;
    inv_b.remove_all(b_items)?;
    inv_a.add_all(b_items, &data)?;
    inv_b.add_all(a_items, &data)?;
    tx.set(a, inv_a)?;
    tx.set(b, inv_b)?;
    add_coins(tx, a, b_coins - a_coins)?;
    add_coins(tx, b, a_coins - b_coins)?;
    ledger_update(tx, |l| l.trades += 1);
    Ok(())
}

/// Résultat d'un audit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct AuditReport {
    /// Objets présents dans le monde, par identifiant.
    pub items_held: BTreeMap<String, i64>,
    /// Pièces présentes.
    pub coins_held: i64,
    /// Écarts « présent − (créé − détruit) » non nuls (duplications si positifs).
    pub item_mismatches: BTreeMap<String, i64>,
    /// Écart sur les pièces.
    pub coin_mismatch: i64,
    /// Échanges réussis.
    pub trades: u64,
}

impl AuditReport {
    /// Vrai si aucun objet ni aucune pièce n'a été dupliqué ou perdu.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.item_mismatches.is_empty() && self.coin_mismatch == 0
    }
}

/// Où peuvent se trouver des objets et des pièces : inventaires, boutiques, fabrications…
pub type Holder = fn(&mut World, &mut BTreeMap<String, i64>, &mut i64);

fn hold_inventories(world: &mut World, items: &mut BTreeMap<String, i64>, coins: &mut i64) {
    let mut q = world.query::<&crate::inventory::Inventory>();
    for inv in q.iter(world) {
        for s in inv.slots.iter().flatten() {
            *items.entry(s.item.clone()).or_insert(0) += i64::from(s.count);
        }
    }
    let mut q = world.query::<&Wallet>();
    for w in q.iter(world) {
        *coins = coins.saturating_add(w.coins);
    }
    let mut q = world.query::<&Shop>();
    for shop in q.iter(world) {
        *coins = coins.saturating_add(shop.coins);
        for e in &shop.entries {
            *items.entry(e.item.clone()).or_insert(0) += i64::from(e.stock);
        }
    }
}

/// Tous les endroits où des objets peuvent se trouver.
#[must_use]
pub fn holders() -> Vec<Holder> {
    vec![hold_inventories, crate::mmo::hold_auctions]
}

/// Écart « présent − (créé − détruit) », calculé sans dépassement puis borné.
fn mismatch(held: i64, created: u64, destroyed: u64) -> i64 {
    let gap = i128::from(held) - i128::from(created) + i128::from(destroyed);
    i64::try_from(gap).unwrap_or(if gap > 0 { i64::MAX } else { i64::MIN })
}

/// Vérifie la conservation des objets et des pièces dans tout le monde.
pub fn audit(world: &mut World) -> AuditReport {
    let mut items = BTreeMap::new();
    let mut coins = 0i64;
    for h in holders() {
        h(world, &mut items, &mut coins);
    }
    let mut q = world.query::<&EconomyLedger>();
    let ledger = q.iter(world).next().cloned().unwrap_or_default();
    let mut mismatches = BTreeMap::new();
    let mut keys: Vec<String> = items.keys().cloned().collect();
    keys.extend(ledger.items_created.keys().cloned());
    keys.extend(ledger.items_destroyed.keys().cloned());
    keys.sort();
    keys.dedup();
    for k in keys {
        let held = items.get(&k).copied().unwrap_or(0);
        let gap = mismatch(
            held,
            ledger.items_created.get(&k).copied().unwrap_or(0),
            ledger.items_destroyed.get(&k).copied().unwrap_or(0),
        );
        if gap != 0 {
            mismatches.insert(k, gap);
        }
    }
    let coin_mismatch = mismatch(coins, ledger.coins_created, ledger.coins_destroyed);
    AuditReport {
        items_held: items,
        coins_held: coins,
        item_mismatches: mismatches,
        coin_mismatch,
        trades: ledger.trades,
    }
}

fn s_wallet_get(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    Ok(json!(wallet(tx, id)?.coins))
}

fn s_wallet_grant(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let coins = a.i64_or("coins", 0)?;
    if coins <= 0 {
        return Err(GameplayError::arg("coins", "entier > 0"));
    }
    reward_coins(tx, id, coins)?;
    tx.emit("coins_granted", json!({ "entity": id.0, "coins": coins }));
    Ok(json!({ "entity": id.0, "coins": wallet(tx, id)?.coins }))
}

fn s_wallet_burn(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let coins = a.i64_or("coins", 0)?;
    if coins <= 0 {
        return Err(GameplayError::arg("coins", "entier > 0"));
    }
    add_coins(tx, id, -coins)?;
    note_destroyed(tx, &[], coins as u64);
    Ok(json!({ "entity": id.0, "coins": wallet(tx, id)?.coins }))
}

fn s_wallet_pay(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let from = a.id("from")?;
    let to = a.id("to")?;
    let coins = a.i64_or("coins", 0)?;
    if coins <= 0 {
        return Err(GameplayError::arg("coins", "entier > 0"));
    }
    if from == to {
        return Err(GameplayError::refused(
            "payer et recevoir : deux entités différentes",
        ));
    }
    add_coins(tx, from, -coins)?;
    add_coins(tx, to, coins)?;
    tx.emit(
        "payment",
        json!({ "from": from.0, "to": to.0, "coins": coins }),
    );
    Ok(json!({ "from": from.0, "to": to.0, "coins": coins }))
}

fn s_exchange(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let ea = a.id("a")?;
    let eb = a.id("b")?;
    let ai = a.stacks("a_items")?;
    let bi = a.stacks("b_items")?;
    let ac = a.i64_or("a_coins", 0)?;
    let bc = a.i64_or("b_coins", 0)?;
    exchange(tx, ea, eb, &ai, ac, &bi, bc)?;
    tx.emit(
        "trade",
        json!({ "a": ea.0, "b": eb.0, "a_items": ai, "a_coins": ac, "b_items": bi, "b_coins": bc }),
    );
    Ok(json!({ "ok": true }))
}

fn s_shop_open(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let data = data(tx);
    let (mut entries, start_coins) = if let Some(t) = a.opt_str("template")? {
        let def = data
            .shops
            .get(t)
            .ok_or_else(|| GameplayError::unknown("modèle de boutique", t, data.shops.keys()))?;
        (def.entries.clone(), def.coins)
    } else {
        (
            a.parse::<Vec<ShopEntry>>(
                "entries",
                "liste d'articles [{item, stock, price}] ou `template`",
            )?,
            0,
        )
    };
    for e in &mut entries {
        data.item(&e.item)?;
        if e.target == 0 {
            e.target = e.stock.max(1);
        }
    }
    if tx.get::<Shop>(id)?.is_some() {
        return Err(GameplayError::refused(format!(
            "l'entité {id} tient déjà une boutique (shop.get pour la voir)"
        )));
    }
    let coins = a.i64_or("coins", start_coins)?.clamp(0, MAX_COINS);
    let stock: Vec<ItemStack> = entries
        .iter()
        .filter(|e| e.stock > 0)
        .map(|e| ItemStack::new(e.item.clone(), e.stock))
        .collect();
    let n = entries.len();
    tx.set(
        id,
        Shop {
            entries,
            coins,
            buy_ratio: a.f64_or("buy_ratio", default_buy_ratio())?.clamp(0.0, 1.0),
        },
    )?;
    // Le stock et la caisse de départ apparaissent dans le monde.
    note_created(tx, &stock, coins as u64);
    Ok(json!({ "entity": id.0, "entries": n, "coins": coins }))
}

fn shop_view(shop: &Shop, data: &GameData) -> Value {
    let entries: Vec<Value> = shop
        .entries
        .iter()
        .map(|e| {
            json!({
                "item": e.item,
                "stock": e.stock,
                "buy_price": if e.stock > 0 { shop.buy_cost(e, data, 1) } else { 0 },
                "sell_price": shop.sell_gain(e, data, 1),
            })
        })
        .collect();
    json!({ "coins": shop.coins, "entries": entries })
}

fn s_shop_get(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("shop")?;
    let shop = tx.require::<Shop>(id, SHOP_HINT)?;
    Ok(shop_view(&shop, &data(tx)))
}

fn shop_entry(shop: &Shop, item: &str) -> GameResult<usize> {
    shop.entries
        .iter()
        .position(|e| e.item == item)
        .ok_or_else(|| {
            let names: Vec<String> = shop.entries.iter().map(|e| e.item.clone()).collect();
            GameplayError::unknown("article de boutique", item, names.iter())
        })
}

fn s_shop_buy(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let buyer = a.id("buyer")?;
    let sid = a.id("shop")?;
    let item = a.str("item")?;
    let count = a.count("count")?;
    let data = data(tx);
    let mut shop = tx.require::<Shop>(sid, SHOP_HINT)?;
    let i = shop_entry(&shop, item)?;
    let entry = shop.entries[i].clone();
    if entry.stock < count {
        return Err(GameplayError::refused(format!(
            "stock insuffisant : {} « {item} » en boutique, {count} demandé(s)",
            entry.stock
        )));
    }
    let cost = shop.buy_cost(&entry, &data, count);
    add_coins(tx, buyer, -cost)?;
    let mut inv = inventory(tx, buyer)?;
    inv.add(item, count, data.max_stack(item))?;
    tx.set(buyer, inv)?;
    shop.entries[i].stock -= count;
    shop.coins = shop
        .coins
        .checked_add(cost)
        .filter(|c| *c <= MAX_COINS)
        .ok_or_else(|| {
            GameplayError::refused(format!(
                "vente refusée : la caisse de la boutique {sid} dépasserait la limite de {MAX_COINS} pièces"
            ))
        })?;
    tx.set(sid, shop)?;
    tx.emit(
        "shop_buy",
        json!({ "buyer": buyer.0, "shop": sid.0, "item": item, "count": count, "cost": cost }),
    );
    Ok(json!({ "item": item, "count": count, "cost": cost }))
}

fn s_shop_sell(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let seller = a.id("seller")?;
    let sid = a.id("shop")?;
    let item = a.str("item")?;
    let count = a.count("count")?;
    let data = data(tx);
    let mut shop = tx.require::<Shop>(sid, SHOP_HINT)?;
    let i = shop_entry(&shop, item)?;
    // Vérifier l'inventaire d'abord : le prix se calcule unité par unité.
    let mut inv = inventory(tx, seller)?;
    inv.remove(item, count)?;
    let gain = shop.sell_gain(&shop.entries[i], &data, count);
    if shop.coins < gain {
        return Err(GameplayError::refused(format!(
            "la boutique n'a que {} pièces, il en faut {gain}",
            shop.coins
        )));
    }
    tx.set(seller, inv)?;
    add_coins(tx, seller, gain)?;
    let stock = shop.entries[i].stock;
    shop.entries[i].stock = stock.checked_add(count).ok_or_else(|| {
        GameplayError::refused(format!(
            "la boutique a déjà {stock} « {item} », {count} de plus dépasserait la limite de {}",
            u32::MAX
        ))
    })?;
    shop.coins -= gain;
    tx.set(sid, shop)?;
    tx.emit(
        "shop_sell",
        json!({ "seller": seller.0, "shop": sid.0, "item": item, "count": count, "gain": gain }),
    );
    Ok(json!({ "item": item, "count": count, "gain": gain }))
}

fn s_audit(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let report = audit(tx.world_mut());
    Ok(serde_json::to_value(&report).unwrap_or(Value::Null))
}

/// Services de l'économie.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "wallet",
            "get",
            Read,
            "Pièces d'une entité.",
            [req("entity", "integer", "ID de l'entité")],
            s_wallet_get
        ),
        service!(
            "wallet",
            "grant",
            Write,
            "Crée des pièces pour une entité (récompense, salaire ; porte-monnaie ajouté si absent). Noté au grand livre.",
            [
                req("entity", "integer", "ID de l'entité"),
                req("coins", "integer", "montant > 0")
            ],
            s_wallet_grant
        ),
        service!(
            "wallet",
            "burn",
            Write,
            "Détruit des pièces (taxe, amende, frais).",
            [
                req("entity", "integer", "ID de l'entité"),
                req("coins", "integer", "montant > 0")
            ],
            s_wallet_burn
        ),
        service!(
            "wallet",
            "pay",
            Write,
            "Paiement d'une entité à une autre, refusé si le solde est insuffisant.",
            [
                req("from", "integer", "ID du payeur"),
                req("to", "integer", "ID du bénéficiaire"),
                req("coins", "integer", "montant > 0")
            ],
            s_wallet_pay
        ),
        service!(
            "trade",
            "exchange",
            Write,
            "Échange atomique entre deux entités : a donne a_items + a_coins, b donne b_items + b_coins. Tout ou rien : jamais de duplication ni de perte.",
            [
                req("a", "integer", "ID de la première entité"),
                req("b", "integer", "ID de la seconde entité"),
                opt("a_items", "array", "objets donnés par a, [{item, count}]"),
                opt("a_coins", "integer", "pièces données par a"),
                opt("b_items", "array", "objets donnés par b"),
                opt("b_coins", "integer", "pièces données par b")
            ],
            s_exchange
        ),
        service!(
            "shop",
            "open",
            Write,
            "Ouvre une boutique tenue par une entité, depuis un modèle des données (`template`) ou une liste d'articles (`entries` : [{item, stock, price, target}]). Prix dynamiques : rare = cher.",
            [
                req("entity", "integer", "ID du marchand"),
                opt("template", "string", "modèle de boutique (data_shops)"),
                opt("entries", "array", "articles"),
                opt("coins", "integer", "caisse de départ"),
                opt(
                    "buy_ratio",
                    "number",
                    "part du prix payée au rachat (0 à 1, défaut 0,6)"
                )
            ],
            s_shop_open
        ),
        service!(
            "shop",
            "get",
            Read,
            "Articles d'une boutique avec stock, prix d'achat et de revente actuels, et caisse.",
            [req("shop", "integer", "ID du marchand")],
            s_shop_get
        ),
        service!(
            "shop",
            "buy",
            Write,
            "Achat à une boutique : pièces de l'acheteur → caisse, objets → inventaire de l'acheteur.",
            [
                req("buyer", "integer", "ID de l'acheteur"),
                req("shop", "integer", "ID du marchand"),
                req("item", "string", "objet"),
                opt("count", "integer", "quantité (défaut 1)")
            ],
            s_shop_buy
        ),
        service!(
            "shop",
            "sell",
            Write,
            "Revente à une boutique (au prix de rachat).",
            [
                req("seller", "integer", "ID du vendeur"),
                req("shop", "integer", "ID du marchand"),
                req("item", "string", "objet"),
                opt("count", "integer", "quantité (défaut 1)")
            ],
            s_shop_sell
        ),
        service!(
            "economy",
            "audit",
            Read,
            "Vérifie qu'aucun objet ni aucune pièce n'a été dupliqué ou perdu : compare ce qui existe (inventaires, boutiques, porte-monnaie…) au grand livre (créé − détruit).",
            [],
            s_audit
        ),
    ]
}
