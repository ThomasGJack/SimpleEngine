//! Fabrication : recettes immédiates ou longues (file d'attente), postes de travail.

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use se_command::EntityId;
use se_core::FixedStep;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::{note_created, note_destroyed};
use crate::inventory::{data, inventory};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx};
use crate::{GameData, GameResult, GameplayError, GameplayRegistry, RecipeDef, service};

/// Distance maximale à un poste de travail (m).
pub const STATION_RANGE: f32 = 3.0;

/// Poste de travail (établi, four, forge…).
#[derive(Component, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraftingStation {
    /// Genre, comparé au champ `station` des recettes.
    pub kind: String,
}

impl GameComponent for CraftingStation {
    const NAME: &'static str = "CraftingStation";
}

/// Une fabrication en cours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CraftJob {
    /// Recette.
    pub recipe: String,
    /// Secondes restantes pour l'exemplaire en cours.
    pub remaining: f32,
    /// Exemplaires restants (dont celui en cours).
    pub times: u32,
}

/// File de fabrication d'une entité (les ingrédients sont déjà consommés).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crafting {
    /// Travaux, le premier est en cours.
    pub queue: Vec<CraftJob>,
}

impl GameComponent for Crafting {
    const NAME: &'static str = "Crafting";
}

fn scaled(stacks: &[crate::ItemStack], times: u32) -> GameResult<Vec<crate::ItemStack>> {
    stacks
        .iter()
        .map(|s| {
            let count = s.count.checked_mul(times).ok_or_else(|| {
                GameplayError::refused(format!(
                    "quantité trop grande : {times} × {} « {} » dépasse la limite de {}",
                    s.count,
                    s.item,
                    u32::MAX
                ))
            })?;
            Ok(crate::ItemStack::new(s.item.clone(), count))
        })
        .collect()
}

fn check_station(
    tx: &mut Tx<'_>,
    crafter: EntityId,
    recipe: &RecipeDef,
    station: Option<EntityId>,
) -> GameResult<()> {
    let Some(kind) = &recipe.station else {
        return Ok(());
    };
    let sid = station.ok_or_else(|| {
        GameplayError::refused(format!(
            "la recette « {} » demande un poste « {kind} » : passer son ID dans `station`",
            recipe.id
        ))
    })?;
    let st =
        tx.require::<CraftingStation>(sid, "ajouter {\"CraftingStation\": {\"kind\": \"…\"}}")?;
    if &st.kind != kind {
        return Err(GameplayError::refused(format!(
            "le poste {sid} est un « {} », la recette « {} » demande un « {kind} »",
            st.kind, recipe.id
        )));
    }
    let a = tx.get::<se_ecs::Transform>(crafter)?;
    let b = tx.get::<se_ecs::Transform>(sid)?;
    if let (Some(a), Some(b)) = (a, b) {
        let d = a.translation.distance(b.translation);
        if d > STATION_RANGE {
            return Err(GameplayError::refused(format!(
                "trop loin du poste « {kind} » : {d:.1} m (maximum {STATION_RANGE} m)"
            )));
        }
    }
    Ok(())
}

/// Lance `times` fabrications de `recipe` : ingrédients consommés tout de suite, produits
/// donnés tout de suite (durée nulle) ou à la fin de chaque exemplaire.
///
/// # Errors
/// Recette inconnue, ingrédients ou place manquants, poste absent ou trop loin.
pub fn start(
    tx: &mut Tx<'_>,
    crafter: EntityId,
    recipe_id: &str,
    times: u32,
    station: Option<EntityId>,
) -> GameResult<Value> {
    let data = data(tx);
    let recipe = data.recipe(recipe_id)?.clone();
    check_station(tx, crafter, &recipe, station)?;
    if let Some(need) = &recipe.skill {
        crate::progression::check_skill(tx, crafter, need)?;
    }
    let inputs = scaled(&recipe.inputs, times)?;
    let mut inv = inventory(tx, crafter)?;
    inv.remove_all(&inputs).map_err(|e| {
        GameplayError::refused(format!(
            "impossible de fabriquer « {recipe_id} » × {times} : {e}"
        ))
    })?;
    note_destroyed(tx, &inputs, 0);
    if recipe.duration <= 0.0 {
        let outputs = scaled(&recipe.outputs, times)?;
        inv.add_all(&outputs, &data)?;
        tx.set(crafter, inv)?;
        note_created(tx, &outputs, 0);
        grant_xp(tx, crafter, &recipe, times)?;
        tx.emit(
            "item_crafted",
            json!({ "entity": crafter.0, "recipe": recipe_id, "times": times, "outputs": outputs }),
        );
        return Ok(
            json!({ "recipe": recipe_id, "times": times, "done": true, "outputs": outputs }),
        );
    }
    tx.set(crafter, inv)?;
    let mut crafting = tx.get::<Crafting>(crafter)?.unwrap_or_default();
    crafting.queue.push(CraftJob {
        recipe: recipe_id.to_owned(),
        remaining: recipe.duration,
        times,
    });
    let queued = crafting.queue.len();
    tx.set(crafter, crafting)?;
    tx.emit(
        "craft_started",
        json!({ "entity": crafter.0, "recipe": recipe_id, "times": times }),
    );
    Ok(
        json!({ "recipe": recipe_id, "times": times, "done": false, "seconds": recipe.duration * times as f32, "queue": queued }),
    )
}

fn grant_xp(tx: &mut Tx<'_>, id: EntityId, recipe: &RecipeDef, times: u32) -> GameResult<()> {
    if let (Some(s), true) = (&recipe.skill, recipe.xp > 0) {
        let xp = u64::from(recipe.xp).saturating_mul(u64::from(times));
        crate::progression::add_xp(tx, id, &s.skill, xp)?;
    }
    Ok(())
}

/// Combien de fois l'entité peut fabriquer chaque recette avec son inventaire.
pub fn craftable(data: &GameData, inv: &crate::Inventory) -> Vec<(String, u64)> {
    data.recipes
        .values()
        .map(|r| {
            let n = r
                .inputs
                .iter()
                .map(|s| inv.count(&s.item) / u64::from(s.count.max(1)))
                .min()
                .unwrap_or(u64::MAX);
            (r.id.clone(), n)
        })
        .collect()
}

/// Système à pas fixe : avance les fabrications longues et livre les produits.
///
/// Le temps est décompté directement ; une transaction n'est ouverte qu'à la fin d'un
/// exemplaire. Un produit qui ne rentre pas (inventaire plein) est retenté chaque seconde.
pub fn craft_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let mut ready: Vec<EntityId> = Vec::new();
    let mut q = world.query::<(&EntityId, &mut Crafting)>();
    for (id, mut c) in q.iter_mut(world) {
        let Some(job) = c.queue.first() else { continue };
        if job.remaining > 0.0 {
            if let Some(job) = c.queue.first_mut() {
                job.remaining -= dt;
                if job.remaining <= 0.0 {
                    ready.push(*id);
                }
            }
        } else if tick.is_multiple_of(20) {
            ready.push(*id);
        }
    }
    if ready.is_empty() {
        return;
    }
    let registry = world
        .get_resource::<GameplayRegistry>()
        .map(|r| r.0.clone())
        .unwrap_or_default();
    for id in ready {
        let mut tx = Tx::new(world, "fabrication");
        if deliver(&mut tx, id).is_ok() {
            let _ = tx.finish().apply(world, &registry);
        }
    }
}

fn deliver(tx: &mut Tx<'_>, id: EntityId) -> GameResult<()> {
    let mut c = tx.require::<Crafting>(id, "")?;
    let data = data(tx);
    let Some(job) = c.queue.first_mut() else {
        return Ok(());
    };
    let recipe = data.recipe(&job.recipe)?.clone();
    let mut inv = inventory(tx, id)?;
    if inv.add_all(&recipe.outputs, &data).is_err() {
        // Pas de place : le travail reste prêt, retenté plus tard.
        job.remaining = 0.0;
        return tx.set(id, c);
    }
    tx.set(id, inv)?;
    note_created(tx, &recipe.outputs, 0);
    grant_xp(tx, id, &recipe, 1)?;
    tx.emit(
        "item_crafted",
        json!({ "entity": id.0, "recipe": recipe.id, "times": 1, "outputs": recipe.outputs }),
    );
    job.times = job.times.saturating_sub(1);
    if job.times == 0 {
        c.queue.remove(0);
    } else {
        job.remaining = recipe.duration;
    }
    tx.set(id, c)
}

fn s_recipes(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let data = data(tx);
    let counts = match a.opt_id("entity")? {
        Some(id) => Some(craftable(&data, &inventory(tx, id)?)),
        None => None,
    };
    let list: Vec<Value> = data
        .recipes
        .values()
        .map(|r| {
            let mut v = serde_json::to_value(r).unwrap_or(Value::Null);
            if let Some(c) = &counts
                && let Some((_, n)) = c.iter().find(|(id, _)| id == &r.id)
            {
                v["craftable"] = json!(n);
            }
            v
        })
        .collect();
    Ok(json!(list))
}

fn s_start(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let recipe = a.str("recipe")?;
    let times = a.count("times")?;
    let station = a.opt_id("station")?;
    start(tx, id, recipe, times, station)
}

fn s_queue(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let c = tx.get::<Crafting>(id)?.unwrap_or_default();
    Ok(serde_json::to_value(&c.queue).unwrap_or(Value::Null))
}

fn s_cancel(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let mut c = tx.get::<Crafting>(id)?.unwrap_or_default();
    let data = data(tx);
    let mut refund = Vec::new();
    for job in &c.queue {
        let r = data.recipe(&job.recipe)?;
        refund.extend(scaled(&r.inputs, job.times)?);
    }
    let mut inv = inventory(tx, id)?;
    inv.add_all(&refund, &data)?;
    tx.set(id, inv)?;
    note_created(tx, &refund, 0);
    let n = c.queue.len();
    c.queue.clear();
    tx.set(id, c)?;
    Ok(json!({ "cancelled": n, "refunded": refund }))
}

/// Services de fabrication.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "craft",
            "recipes",
            Read,
            "Recettes connues (ingrédients, produits, durée, poste) ; avec `entity`, ajoute `craftable` = combien de fois son inventaire permet de la fabriquer.",
            [opt("entity", "integer", "ID de l'artisan")],
            s_recipes
        ),
        service!(
            "craft",
            "start",
            Write,
            "Fabrique une recette `times` fois : ingrédients consommés tout de suite, produits livrés tout de suite (durée 0) ou au fil du temps (file d'attente). Une recette à poste demande `station` (ID d'une entité CraftingStation à 3 m au plus).",
            [
                req("entity", "integer", "ID de l'artisan"),
                req("recipe", "string", "identifiant de la recette"),
                opt("times", "integer", "nombre d'exemplaires (défaut 1)"),
                opt("station", "integer", "ID du poste de travail")
            ],
            s_start
        ),
        service!(
            "craft",
            "queue",
            Read,
            "Fabrications en cours d'une entité.",
            [req("entity", "integer", "ID de l'artisan")],
            s_queue
        ),
        service!(
            "craft",
            "cancel",
            Write,
            "Annule toutes les fabrications en cours et rend les ingrédients.",
            [req("entity", "integer", "ID de l'artisan")],
            s_cancel
        ),
    ]
}
