//! Inventaires : cases, piles, ajout / retrait atomiques.

use bevy_ecs::component::Component;
use se_command::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::{note_created, note_destroyed};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx};
use crate::{GameData, GameResult, GameplayError, service};

/// Une pile d'objets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemStack {
    /// Identifiant de l'objet.
    pub item: String,
    /// Quantité.
    pub count: u32,
}

impl ItemStack {
    /// Pile de `count` × `item`.
    pub fn new(item: impl Into<String>, count: u32) -> Self {
        Self {
            item: item.into(),
            count,
        }
    }
}

fn default_capacity() -> u32 {
    20
}

/// Inventaire d'une entité : `capacity` cases, chacune vide ou occupée par une pile.
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inventory {
    /// Nombre de cases.
    #[serde(default = "default_capacity")]
    pub capacity: u32,
    /// Cases (`null` = vide).
    #[serde(default)]
    pub slots: Vec<Option<ItemStack>>,
}

impl GameComponent for Inventory {
    const NAME: &'static str = "Inventory";
}

impl Default for Inventory {
    fn default() -> Self {
        Self::new(default_capacity())
    }
}

/// Indication donnée quand une entité n'a pas d'inventaire.
pub const INVENTORY_HINT: &str =
    "ajouter {\"Inventory\": {\"capacity\": 20}} ou appeler inventory.open";

impl Inventory {
    /// Inventaire vide de `capacity` cases.
    #[must_use]
    pub fn new(capacity: u32) -> Self {
        Self {
            capacity,
            slots: vec![None; capacity as usize],
        }
    }

    fn normalize(&mut self) {
        self.slots.resize(self.capacity as usize, None);
        for s in &mut self.slots {
            if s.as_ref().is_some_and(|st| st.count == 0) {
                *s = None;
            }
        }
    }

    /// Quantité totale de `item`.
    #[must_use]
    pub fn count(&self, item: &str) -> u64 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.item == item)
            .map(|s| u64::from(s.count))
            .sum()
    }

    /// Place disponible pour `item` (piles existantes + cases vides).
    #[must_use]
    pub fn room_for(&self, item: &str, max_stack: u32) -> u64 {
        let free = self.slots.iter().take(self.capacity as usize);
        let mut room = 0u64;
        for s in free {
            room += match s {
                None => u64::from(max_stack),
                Some(st) if st.item == item => u64::from(max_stack.saturating_sub(st.count)),
                Some(_) => 0,
            };
        }
        room + u64::from(self.capacity.saturating_sub(self.slots.len() as u32))
            * u64::from(max_stack)
    }

    /// Ajoute `count` × `item` (complète les piles puis remplit les cases vides).
    ///
    /// # Errors
    /// Pas assez de place : l'inventaire n'est pas modifié.
    pub fn add(&mut self, item: &str, count: u32, max_stack: u32) -> GameResult<()> {
        self.normalize();
        let room = self.room_for(item, max_stack);
        if room < u64::from(count) {
            return Err(GameplayError::refused(format!(
                "pas assez de place pour {count} × « {item} » : place pour {room} ({} cases, piles de {max_stack})",
                self.capacity
            )));
        }
        let mut left = count;
        for s in self.slots.iter_mut().flatten() {
            if left == 0 {
                break;
            }
            if s.item == item && s.count < max_stack {
                let n = left.min(max_stack - s.count);
                s.count += n;
                left -= n;
            }
        }
        for s in &mut self.slots {
            if left == 0 {
                break;
            }
            if s.is_none() {
                let n = left.min(max_stack);
                *s = Some(ItemStack::new(item, n));
                left -= n;
            }
        }
        Ok(())
    }

    /// Retire `count` × `item` (en commençant par les dernières cases).
    ///
    /// # Errors
    /// Pas assez d'objets : l'inventaire n'est pas modifié.
    pub fn remove(&mut self, item: &str, count: u32) -> GameResult<()> {
        self.normalize();
        let have = self.count(item);
        if have < u64::from(count) {
            return Err(GameplayError::refused(format!(
                "pas assez de « {item} » : {have} possédé(s), {count} demandé(s)"
            )));
        }
        let mut left = count;
        for s in self.slots.iter_mut().rev() {
            if left == 0 {
                break;
            }
            if let Some(st) = s
                && st.item == item
            {
                let n = left.min(st.count);
                st.count -= n;
                left -= n;
                if st.count == 0 {
                    *s = None;
                }
            }
        }
        Ok(())
    }

    /// Ajoute plusieurs piles, tout ou rien.
    ///
    /// # Errors
    /// Pas assez de place pour l'ensemble.
    pub fn add_all(&mut self, stacks: &[ItemStack], data: &GameData) -> GameResult<()> {
        let mut copy = self.clone();
        for s in stacks {
            copy.add(&s.item, s.count, data.max_stack(&s.item))?;
        }
        *self = copy;
        Ok(())
    }

    /// Retire plusieurs piles, tout ou rien.
    ///
    /// # Errors
    /// Il manque au moins un objet.
    pub fn remove_all(&mut self, stacks: &[ItemStack]) -> GameResult<()> {
        let mut copy = self.clone();
        for s in stacks {
            copy.remove(&s.item, s.count)?;
        }
        *self = copy;
        Ok(())
    }

    /// Total par objet.
    #[must_use]
    pub fn totals(&self) -> std::collections::BTreeMap<String, u64> {
        let mut out = std::collections::BTreeMap::new();
        for s in self.slots.iter().flatten() {
            *out.entry(s.item.clone()).or_insert(0) += u64::from(s.count);
        }
        out
    }

    /// Poids total (kg).
    #[must_use]
    pub fn weight(&self, data: &GameData) -> f32 {
        self.slots
            .iter()
            .flatten()
            .map(|s| data.items.get(&s.item).map_or(0.0, |d| d.weight) * s.count as f32)
            .sum()
    }
}

/// Données de jeu (définitions), ou des données vides.
pub(crate) fn data(tx: &Tx<'_>) -> GameData {
    tx.resource::<GameData>().cloned().unwrap_or_default()
}

pub(crate) fn check_items(data: &GameData, stacks: &[ItemStack]) -> GameResult<()> {
    for s in stacks {
        data.item(&s.item)?;
    }
    Ok(())
}

/// Inventaire d'une entité (erreur lisible s'il manque).
///
/// # Errors
/// Entité ou inventaire absent.
pub fn inventory(tx: &mut Tx<'_>, id: EntityId) -> GameResult<Inventory> {
    let mut inv = tx.require::<Inventory>(id, INVENTORY_HINT)?;
    inv.normalize();
    Ok(inv)
}

/// Fait apparaître des objets dans un inventaire (noté au grand livre).
///
/// # Errors
/// Objet inconnu, pas de place.
pub fn give(tx: &mut Tx<'_>, id: EntityId, stacks: &[ItemStack]) -> GameResult<()> {
    let data = data(tx);
    check_items(&data, stacks)?;
    let mut inv = inventory(tx, id)?;
    inv.add_all(stacks, &data)?;
    tx.set(id, inv)?;
    note_created(tx, stacks, 0);
    Ok(())
}

/// Détruit des objets d'un inventaire (noté au grand livre).
///
/// # Errors
/// Pas assez d'objets.
pub fn take(tx: &mut Tx<'_>, id: EntityId, stacks: &[ItemStack]) -> GameResult<()> {
    let mut inv = inventory(tx, id)?;
    inv.remove_all(stacks)?;
    tx.set(id, inv)?;
    note_destroyed(tx, stacks, 0);
    Ok(())
}

/// Déplace des objets d'un inventaire à un autre, tout ou rien (rien n'est créé ni détruit).
///
/// # Errors
/// Pas assez d'objets chez `from`, pas assez de place chez `to`.
pub fn transfer(
    tx: &mut Tx<'_>,
    from: EntityId,
    to: EntityId,
    stacks: &[ItemStack],
) -> GameResult<()> {
    if from == to || stacks.is_empty() {
        return Ok(());
    }
    let data = data(tx);
    let mut a = inventory(tx, from)?;
    a.remove_all(stacks)?;
    let mut b = inventory(tx, to)?;
    b.add_all(stacks, &data)?;
    tx.set(from, a)?;
    tx.set(to, b)?;
    Ok(())
}

fn one(args: &Args<'_>) -> GameResult<Vec<ItemStack>> {
    let item = args.str("item")?;
    Ok(vec![ItemStack::new(item, args.count("count")?)])
}

fn s_open(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let capacity = u32::try_from(a.u64_or("capacity", 20)?.clamp(1, 500)).unwrap_or(20);
    let inv = match tx.get::<Inventory>(id)? {
        Some(mut inv) => {
            let kept: Vec<Option<ItemStack>> =
                inv.slots.iter().flatten().cloned().map(Some).collect();
            if capacity < kept.len() as u32 {
                return Err(GameplayError::refused(format!(
                    "capacité {capacity} trop petite : {} cases occupées",
                    kept.len()
                )));
            }
            inv.slots = kept;
            inv.capacity = capacity;
            inv.normalize();
            inv
        }
        None => Inventory::new(capacity),
    };
    tx.set(id, inv)?;
    Ok(json!({ "entity": id.0, "capacity": capacity }))
}

fn s_get(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let inv = inventory(tx, id)?;
    let data = data(tx);
    let used = inv.slots.iter().flatten().count();
    Ok(json!({
        "entity": id.0,
        "capacity": inv.capacity,
        "used": used,
        "weight": inv.weight(&data),
        "slots": inv.slots,
        "totals": inv.totals(),
    }))
}

fn s_count(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let inv = inventory(tx, id)?;
    Ok(json!(inv.count(a.str("item")?)))
}

fn s_has(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let inv = inventory(tx, id)?;
    let stacks = a.stacks("items")?;
    Ok(json!(
        stacks
            .iter()
            .all(|s| inv.count(&s.item) >= u64::from(s.count))
    ))
}

fn s_give(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let stacks = one(a)?;
    give(tx, id, &stacks)?;
    tx.emit("item_given", json!({ "entity": id.0, "items": stacks }));
    Ok(json!({ "entity": id.0, "given": stacks }))
}

fn s_take(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let stacks = one(a)?;
    take(tx, id, &stacks)?;
    tx.emit("item_taken", json!({ "entity": id.0, "items": stacks }));
    Ok(json!({ "entity": id.0, "taken": stacks }))
}

fn s_transfer(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let from = a.id("from")?;
    let to = a.id("to")?;
    let stacks = one(a)?;
    transfer(tx, from, to, &stacks)?;
    tx.emit(
        "item_transferred",
        json!({ "from": from.0, "to": to.0, "items": stacks }),
    );
    Ok(json!({ "from": from.0, "to": to.0, "moved": stacks }))
}

fn s_move(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let mut inv = inventory(tx, id)?;
    let n = inv.capacity as u64;
    let from = a.u64_or("from_slot", u64::MAX)?;
    let to = a.u64_or("to_slot", u64::MAX)?;
    if from >= n || to >= n {
        return Err(GameplayError::refused(format!(
            "cases {from} → {to} invalides : cases numérotées de 0 à {}",
            n.saturating_sub(1)
        )));
    }
    let (f, t) = (from as usize, to as usize);
    let data = data(tx);
    match (inv.slots[f].clone(), inv.slots[t].clone()) {
        (Some(src), Some(mut dst)) if src.item == dst.item && f != t => {
            let max = data.max_stack(&src.item);
            let moved = src.count.min(max.saturating_sub(dst.count));
            dst.count += moved;
            let left = src.count - moved;
            inv.slots[t] = Some(dst);
            inv.slots[f] = (left > 0).then(|| ItemStack::new(src.item, left));
        }
        _ => inv.slots.swap(f, t),
    }
    tx.set(id, inv)?;
    Ok(json!({ "entity": id.0, "from_slot": from, "to_slot": to }))
}

/// Services de l'inventaire.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "inventory",
            "open",
            Write,
            "Donne (ou redimensionne) l'inventaire d'une entité : `capacity` cases (défaut 20).",
            [
                req("entity", "integer", "ID de l'entité"),
                opt("capacity", "integer", "nombre de cases (1 à 500)")
            ],
            s_open
        ),
        service!(
            "inventory",
            "get",
            Read,
            "Contenu d'un inventaire : cases (null = vide), total par objet, poids.",
            [req("entity", "integer", "ID de l'entité")],
            s_get
        ),
        service!(
            "inventory",
            "count",
            Read,
            "Quantité d'un objet dans un inventaire.",
            [
                req("entity", "integer", "ID de l'entité"),
                req("item", "string", "identifiant de l'objet")
            ],
            s_count
        ),
        service!(
            "inventory",
            "has",
            Read,
            "Vrai si l'inventaire contient tous les objets listés.",
            [
                req("entity", "integer", "ID de l'entité"),
                req("items", "array", "[{item, count}]")
            ],
            s_has
        ),
        service!(
            "inventory",
            "give",
            Write,
            "Fait apparaître des objets dans un inventaire (récompense, butin, admin). Refusé s'il manque de la place. Noté au grand livre de l'économie.",
            [
                req("entity", "integer", "ID de l'entité"),
                req("item", "string", "identifiant de l'objet"),
                opt("count", "integer", "quantité (défaut 1)")
            ],
            s_give
        ),
        service!(
            "inventory",
            "take",
            Write,
            "Détruit des objets d'un inventaire (consommation, quête). Refusé s'il n'y en a pas assez.",
            [
                req("entity", "integer", "ID de l'entité"),
                req("item", "string", "identifiant de l'objet"),
                opt("count", "integer", "quantité (défaut 1)")
            ],
            s_take
        ),
        service!(
            "inventory",
            "transfer",
            Write,
            "Déplace des objets d'un inventaire à un autre (coffre, don), tout ou rien.",
            [
                req("from", "integer", "ID de l'entité qui donne"),
                req("to", "integer", "ID de l'entité qui reçoit"),
                req("item", "string", "identifiant de l'objet"),
                opt("count", "integer", "quantité (défaut 1)")
            ],
            s_transfer
        ),
        service!(
            "inventory",
            "move",
            Write,
            "Déplace une pile d'une case à une autre (échange, ou fusion si même objet). Cases numérotées à partir de 0.",
            [
                req("entity", "integer", "ID de l'entité"),
                req("from_slot", "integer", "case de départ"),
                req("to_slot", "integer", "case d'arrivée")
            ],
            s_move
        ),
    ]
}
