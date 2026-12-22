//! Survie : besoins vitaux (faim, soif, santé, endurance), cycle jour/nuit, récolte de
//! ressources qui repoussent, cultures, chasse.

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use se_command::EntityId;
use se_core::FixedStep;
use se_ecs::{Environment, Name, Transform};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::note_destroyed;
use crate::inventory::{ItemStack, data, give, inventory};
use crate::progression::add_xp;
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx, staged};
use crate::{GameResult, GameplayError, GameplayRegistry, service};

/// Distance maximale pour récolter, planter ou frapper (m).
pub const REACH: f32 = 3.0;

/// Effets d'un objet consommé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConsumableDef {
    /// Objet.
    pub item: String,
    /// Faim rendue (0 à 100).
    #[serde(default)]
    pub hunger: f32,
    /// Soif rendue.
    #[serde(default)]
    pub thirst: f32,
    /// Santé rendue.
    #[serde(default)]
    pub health: f32,
    /// Endurance rendue.
    #[serde(default)]
    pub stamina: f32,
}

fn one() -> u32 {
    1
}
fn respawn_default() -> f32 {
    120.0
}

/// Ressource récoltable (arbre, rocher, source, buisson…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceNodeDef {
    /// Identifiant.
    pub id: String,
    /// Objet obtenu.
    pub item: String,
    /// Quantité par récolte.
    #[serde(default = "one")]
    pub count: u32,
    /// Récoltes avant épuisement.
    #[serde(default = "one")]
    pub charges: u32,
    /// Secondes avant de repousser une fois épuisé.
    #[serde(default = "respawn_default")]
    pub respawn: f32,
    /// Outil nécessaire dans l'inventaire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// Compétence entraînée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Expérience par récolte.
    #[serde(default)]
    pub xp: u64,
}

/// Culture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CropDef {
    /// Identifiant.
    pub id: String,
    /// Graine plantée (consommée).
    pub seed: String,
    /// Secondes de pousse (arrosée).
    pub grow_time: f32,
    /// Sans eau, la pousse va ce nombre de fois moins vite.
    #[serde(default = "dry_factor")]
    pub dry_slowdown: f32,
    /// Récolte.
    pub harvest: Vec<ItemStack>,
}

fn dry_factor() -> f32 {
    3.0
}

/// Animal ou monstre chassable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureDef {
    /// Identifiant (genre utilisé par les objectifs de quête `kill`).
    pub id: String,
    /// Points de vie.
    pub health: f32,
    /// Butin donné au chasseur.
    #[serde(default)]
    pub drops: Vec<ItemStack>,
    /// Compétence entraînée.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Expérience.
    #[serde(default)]
    pub xp: u64,
}

fn full() -> f32 {
    100.0
}
fn hunger_rate() -> f32 {
    100.0 / 1800.0
}
fn thirst_rate() -> f32 {
    100.0 / 1200.0
}

/// Besoins vitaux (0 à 100). Faim ou soif à 0 : la santé baisse ; santé à 0 : mort.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vitals {
    /// Santé.
    #[serde(default = "full")]
    pub health: f32,
    /// Satiété.
    #[serde(default = "full")]
    pub hunger: f32,
    /// Hydratation.
    #[serde(default = "full")]
    pub thirst: f32,
    /// Endurance.
    #[serde(default = "full")]
    pub stamina: f32,
    /// Satiété perdue par seconde (défaut : vide en 30 min).
    #[serde(default = "hunger_rate")]
    pub hunger_rate: f32,
    /// Hydratation perdue par seconde (défaut : vide en 20 min).
    #[serde(default = "thirst_rate")]
    pub thirst_rate: f32,
    /// Mort ?
    #[serde(default)]
    pub dead: bool,
}

impl Default for Vitals {
    fn default() -> Self {
        Self {
            health: 100.0,
            hunger: 100.0,
            thirst: 100.0,
            stamina: 100.0,
            hunger_rate: hunger_rate(),
            thirst_rate: thirst_rate(),
            dead: false,
        }
    }
}

impl GameComponent for Vitals {
    const NAME: &'static str = "Vitals";
}

fn day_default() -> f32 {
    1200.0
}

/// Cycle jour/nuit (entité unique « DayCycle »). Quand la scène a un ciel ([`Environment`]),
/// son heure est celle du soleil : lire l'heure par [`DayCycle::now`].
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DayCycle {
    /// Jour (à partir de 0).
    #[serde(default)]
    pub day: u32,
    /// Secondes écoulées dans le jour.
    #[serde(default)]
    pub time: f32,
    /// Ce que l'arrondi de `time` a laissé de côté : un jour de 24 h réelles dure 24 h.
    #[serde(default, skip_serializing_if = "se_ecs::is_zero")]
    pub time_rest: f32,
    /// Durée d'un jour (s ; défaut 20 min).
    #[serde(default = "day_default")]
    pub day_length: f32,
    /// Soleil figé : secondes passées depuis le dernier changement de jour. L'heure ne bouge
    /// plus, mais les jours passent (sinon une alerte de deux heures ne finirait jamais).
    #[serde(default, skip_serializing_if = "se_ecs::is_zero")]
    pub waited: f32,
}

impl Default for DayCycle {
    fn default() -> Self {
        Self {
            day: 0,
            time: 0.0,
            time_rest: 0.0,
            day_length: day_default(),
            waited: 0.0,
        }
    }
}

impl GameComponent for DayCycle {
    const NAME: &'static str = "DayCycle";
}

impl DayCycle {
    /// Se cale sur l'heure du soleil ; passer minuit change de jour.
    fn follow(&mut self, sun: &Environment) {
        if sun.time_of_day + 12.0 < self.hour() {
            self.day += 1;
        }
        if sun.day_length > 0.0 {
            self.day_length = sun.day_length.max(1.0);
        }
        self.time = sun.time_of_day / 24.0 * self.day_length;
        self.time_rest = 0.0;
    }

    /// Heure du jeu : celle du soleil s'il y en a un, sinon celle du cycle de la scène.
    #[must_use]
    pub fn now(world: &mut World) -> Option<Self> {
        let mut cycle = world.query::<&Self>().iter(world).next().cloned();
        if let Some(sun) = world.query::<&Environment>().iter(world).next() {
            cycle.get_or_insert_default().follow(sun);
        }
        cycle
    }

    /// Heure (0 à 24).
    #[must_use]
    pub fn hour(&self) -> f32 {
        self.time / self.day_length.max(1.0) * 24.0
    }
    /// Vrai la nuit (20 h à 6 h).
    #[must_use]
    pub fn is_night(&self) -> bool {
        let h = self.hour();
        !(6.0..20.0).contains(&h)
    }
}

/// Ressource récoltable posée dans le monde.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourceNode {
    /// Définition (`nodes`).
    pub kind: String,
    /// Récoltes restantes.
    pub charges: u32,
    /// Secondes avant de repousser (si épuisé).
    #[serde(default)]
    pub regrow: f32,
}

impl GameComponent for ResourceNode {
    const NAME: &'static str = "ResourceNode";
}

/// Culture plantée.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Crop {
    /// Définition (`crops`).
    pub kind: String,
    /// Pousse (0 à 1).
    pub growth: f32,
    /// Secondes d'arrosage restantes.
    #[serde(default)]
    pub water: f32,
}

impl GameComponent for Crop {
    const NAME: &'static str = "Crop";
}

/// Créature chassable.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Creature {
    /// Définition (`creatures`).
    pub kind: String,
    /// Points de vie restants.
    pub health: f32,
}

impl GameComponent for Creature {
    const NAME: &'static str = "Creature";
}

/// Fait apparaître des créatures autour de son entité.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreatureSpawner {
    /// Créature.
    pub creature: String,
    /// Nombre maximal en vie.
    pub max: u32,
    /// Secondes entre deux apparitions.
    pub every: f32,
    /// Compte à rebours.
    #[serde(default)]
    pub timer: f32,
    /// Créatures nées ici et encore en vie.
    #[serde(default)]
    pub alive: Vec<u64>,
}

impl GameComponent for CreatureSpawner {
    const NAME: &'static str = "CreatureSpawner";
}

pub(crate) fn near(tx: &mut Tx<'_>, a: EntityId, b: EntityId, what: &str) -> GameResult<()> {
    if let (Some(ta), Some(tb)) = (tx.get::<Transform>(a)?, tx.get::<Transform>(b)?) {
        let d = ta.translation.distance(tb.translation);
        if d > REACH {
            return Err(GameplayError::refused(format!(
                "trop loin de {what} {b} : {d:.1} m (maximum {REACH} m)"
            )));
        }
    }
    Ok(())
}

pub(crate) fn alive(tx: &mut Tx<'_>, id: EntityId) -> GameResult<()> {
    if tx.get::<Vitals>(id)?.is_some_and(|v| v.dead) {
        return Err(GameplayError::refused(format!(
            "l'entité {id} est morte (survival.revive)"
        )));
    }
    Ok(())
}

/// Système à pas fixe : temps, besoins vitaux, repousse, cultures, apparitions.
pub fn survival_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let sun = world.query::<&Environment>().iter(world).next().cloned();
    let mut q = world.query::<&mut DayCycle>();
    for mut c in q.iter_mut(world) {
        let c = &mut *c;
        if let Some(sun) = &sun {
            c.follow(sun);
            c.waited = if sun.day_length > 0.0 {
                0.0
            } else {
                c.waited + dt
            };
            if c.waited >= c.day_length {
                c.waited -= c.day_length;
                c.day += 1;
            }
            continue;
        }
        se_ecs::add_exact(&mut c.time, &mut c.time_rest, f64::from(dt));
        if c.time >= c.day_length {
            c.time -= c.day_length;
            c.day += 1;
        }
    }
    let mut deaths = Vec::new();
    let mut q = world.query::<(&EntityId, &mut Vitals)>();
    for (id, mut v) in q.iter_mut(world) {
        if v.dead {
            continue;
        }
        v.hunger = (v.hunger - v.hunger_rate * dt).max(0.0);
        v.thirst = (v.thirst - v.thirst_rate * dt).max(0.0);
        let starving = f32::from(u8::from(v.hunger <= 0.0)) + f32::from(u8::from(v.thirst <= 0.0));
        if starving > 0.0 {
            v.health -= starving * 0.5 * dt;
        } else if v.hunger > 50.0 && v.thirst > 50.0 {
            v.health = (v.health + 0.1 * dt).min(100.0);
        }
        v.stamina = (v.stamina + 2.0 * dt).min(100.0);
        if v.health <= 0.0 {
            v.health = 0.0;
            v.dead = true;
            deaths.push(id.0);
        }
    }
    let mut q = world.query::<&mut ResourceNode>();
    let data = world
        .get_resource::<crate::GameData>()
        .cloned()
        .unwrap_or_default();
    for mut n in q.iter_mut(world) {
        if n.charges == 0 {
            n.regrow -= dt;
            if n.regrow <= 0.0 {
                n.charges = data.nodes.get(&n.kind).map_or(1, |d| d.charges.max(1));
            }
        }
    }
    let mut q = world.query::<&mut Crop>();
    for mut c in q.iter_mut(world) {
        let Some(def) = data.crops.get(&c.kind) else {
            continue;
        };
        if c.growth < 1.0 {
            let speed = if c.water > 0.0 {
                1.0
            } else {
                1.0 / def.dry_slowdown.max(1.0)
            };
            c.growth = (c.growth + dt / def.grow_time.max(1.0) * speed).min(1.0);
            c.water = (c.water - dt).max(0.0);
        }
    }
    let mut events = Vec::new();
    for id in deaths {
        events.push(crate::GameEvent {
            seq: 0,
            tick: 0,
            kind: "died".into(),
            data: json!({ "entity": id }),
        });
    }
    crate::publish(world, events);
    spawn_creatures(world, dt);
}

fn spawn_creatures(world: &mut World, dt: f32) {
    let mut q = world.query::<(&EntityId, &mut CreatureSpawner)>();
    let mut due = Vec::new();
    for (id, mut s) in q.iter_mut(world) {
        s.timer -= dt;
        if s.timer <= 0.0 {
            s.timer = s.every.max(1.0);
            due.push(*id);
        }
    }
    if due.is_empty() {
        return;
    }
    let registry = world
        .get_resource::<GameplayRegistry>()
        .map(|r| r.0.clone())
        .unwrap_or_default();
    for id in due {
        let mut tx = Tx::new(world, "apparition");
        if spawn_one(&mut tx, id).is_ok() {
            let _ = tx.finish().apply(world, &registry);
        }
    }
}

fn spawn_one(tx: &mut Tx<'_>, spawner: EntityId) -> GameResult<()> {
    let mut s = tx.require::<CreatureSpawner>(spawner, "")?;
    let mut still = Vec::new();
    for a in &s.alive {
        if tx.exists(EntityId(*a)) {
            still.push(*a);
        }
    }
    s.alive = still;
    if s.alive.len() as u32 >= s.max {
        return tx.set(spawner, s);
    }
    let data = data(tx);
    let def = data
        .creatures
        .get(&s.creature)
        .ok_or_else(|| GameplayError::unknown("créature", &s.creature, data.creatures.keys()))?
        .clone();
    let mut comps = vec![
        staged(Name(format!("{}_{}", def.id, s.alive.len() + 1))),
        staged(Creature {
            kind: def.id.clone(),
            health: def.health,
        }),
    ];
    if let Some(t) = tx.get::<Transform>(spawner)? {
        let k = s.alive.len() as f32;
        let mut t2 = t;
        t2.translation.x += (k * 1.7).sin() * 2.0;
        t2.translation.y += (k * 1.7).cos() * 2.0;
        comps.push(staged(t2));
    }
    let id = tx.create(comps);
    s.alive.push(id.0);
    tx.set(spawner, s)?;
    tx.emit(
        "creature_spawned",
        json!({ "entity": id.0, "kind": def.id }),
    );
    Ok(())
}

fn s_status(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let v = tx.require::<Vitals>(
        id,
        "ajouter {\"Vitals\": {}} ou appeler survival.spawn_player",
    )?;
    Ok(serde_json::to_value(v).unwrap_or(Value::Null))
}

fn s_time(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    tx.singleton::<DayCycle>();
    let c = DayCycle::now(tx.world_mut()).unwrap_or_default();
    Ok(json!({ "day": c.day, "hour": c.hour(), "night": c.is_night(), "day_length": c.day_length }))
}

fn s_set_time(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = tx.singleton::<DayCycle>();
    let mut c = match DayCycle::now(tx.world_mut()) {
        Some(c) => c,
        None => tx.get::<DayCycle>(id)?.unwrap_or_default(),
    };
    if let Some(h) = a.value("hour").and_then(Value::as_f64) {
        c.time = (h as f32).rem_euclid(24.0) / 24.0 * c.day_length;
    }
    // Changer la durée du jour garde l'heure affichée.
    let old = c.day_length;
    c.day_length = a.f64_or("day_length", f64::from(old))?.max(10.0) as f32;
    if old > 0.0 {
        c.time = c.time / old * c.day_length;
    }
    tx.set(id, c.clone())?;
    // Le soleil suit : une seule heure dans le jeu.
    if let Some(sky) = tx.ids_with::<Environment>().first().copied()
        && let Some(mut sun) = tx.get::<Environment>(sky)?
    {
        sun.time_of_day = c.hour().rem_euclid(24.0);
        sun.time_rest = 0.0;
        if a.value("day_length").is_some() {
            sun.day_length = c.day_length;
        }
        tx.set(sky, sun)?;
    }
    Ok(json!({ "day": c.day, "hour": c.hour() }))
}

fn s_eat(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let item = a.str("item")?;
    alive(tx, id)?;
    let data = data(tx);
    let food = data
        .consumables
        .get(item)
        .ok_or_else(|| GameplayError::unknown("consommable", item, data.consumables.keys()))?;
    let mut v = tx.require::<Vitals>(id, "ajouter {\"Vitals\": {}}")?;
    let mut inv = inventory(tx, id)?;
    inv.remove(item, 1)?;
    tx.set(id, inv)?;
    note_destroyed(tx, &[ItemStack::new(item, 1)], 0);
    v.hunger = (v.hunger + food.hunger).clamp(0.0, 100.0);
    v.thirst = (v.thirst + food.thirst).clamp(0.0, 100.0);
    v.health = (v.health + food.health).clamp(0.0, 100.0);
    v.stamina = (v.stamina + food.stamina).clamp(0.0, 100.0);
    tx.set(id, v.clone())?;
    tx.emit("consumed", json!({ "entity": id.0, "item": item }));
    Ok(serde_json::to_value(v).unwrap_or(Value::Null))
}

fn s_gather(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let nid = a.id("node")?;
    alive(tx, id)?;
    near(tx, id, nid, "la ressource")?;
    let mut node = tx.require::<ResourceNode>(nid, "pas une ressource récoltable")?;
    let data = data(tx);
    let def = data
        .nodes
        .get(&node.kind)
        .ok_or_else(|| GameplayError::unknown("ressource", &node.kind, data.nodes.keys()))?
        .clone();
    if node.charges == 0 {
        return Err(GameplayError::refused(format!(
            "ressource épuisée, elle repousse dans {:.0} s",
            node.regrow
        )));
    }
    if let Some(tool) = &def.tool
        && inventory(tx, id)?.count(tool) == 0
    {
        return Err(GameplayError::refused(format!(
            "il faut un outil « {tool} » pour récolter « {} »",
            def.id
        )));
    }
    let got = [ItemStack::new(def.item.clone(), def.count)];
    give(tx, id, &got)?;
    node.charges -= 1;
    if node.charges == 0 {
        node.regrow = def.respawn;
    }
    tx.set(nid, node)?;
    if let (Some(skill), true) = (&def.skill, def.xp > 0) {
        add_xp(tx, id, skill, def.xp)?;
    }
    tx.emit("gathered", json!({ "entity": id.0, "node": nid.0, "kind": def.id, "item": def.item, "count": def.count }));
    Ok(json!({ "item": def.item, "count": def.count }))
}

fn s_plant(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let crop = a.str("crop")?;
    alive(tx, id)?;
    let data = data(tx);
    let def = data
        .crops
        .get(crop)
        .ok_or_else(|| GameplayError::unknown("culture", crop, data.crops.keys()))?
        .clone();
    let mut inv = inventory(tx, id)?;
    inv.remove(&def.seed, 1)?;
    tx.set(id, inv)?;
    note_destroyed(tx, &[ItemStack::new(def.seed.clone(), 1)], 0);
    let mut comps = vec![
        staged(Name(format!("champ_{crop}"))),
        staged(Crop {
            kind: crop.to_owned(),
            growth: 0.0,
            water: 0.0,
        }),
    ];
    if let Some(t) = tx.get::<Transform>(id)? {
        comps.push(staged(t));
    }
    let cid = tx.create(comps);
    tx.emit(
        "planted",
        json!({ "entity": id.0, "crop": cid.0, "kind": crop }),
    );
    Ok(json!({ "crop": cid.0 }))
}

fn s_water(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let cid = a.id("crop")?;
    near(tx, id, cid, "la culture")?;
    let mut c = tx.require::<Crop>(cid, "pas une culture")?;
    let mut inv = inventory(tx, id)?;
    inv.remove("eau", 1)?;
    tx.set(id, inv)?;
    note_destroyed(tx, &[ItemStack::new("eau", 1)], 0);
    c.water += 600.0;
    tx.set(cid, c)?;
    Ok(json!({ "crop": cid.0, "watered": true }))
}

fn s_harvest(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let cid = a.id("crop")?;
    near(tx, id, cid, "la culture")?;
    let c = tx.require::<Crop>(cid, "pas une culture")?;
    if c.growth < 1.0 {
        return Err(GameplayError::refused(format!(
            "pas encore mûr : {:.0} %",
            c.growth * 100.0
        )));
    }
    let data = data(tx);
    let def = data
        .crops
        .get(&c.kind)
        .ok_or_else(|| GameplayError::unknown("culture", &c.kind, data.crops.keys()))?
        .clone();
    give(tx, id, &def.harvest)?;
    tx.delete(cid)?;
    tx.emit(
        "harvested",
        json!({ "entity": id.0, "kind": def.id, "items": def.harvest }),
    );
    Ok(json!({ "harvest": def.harvest }))
}

fn s_attack(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let target = a.id("target")?;
    alive(tx, id)?;
    near(tx, id, target, "la cible")?;
    let mut c = tx.require::<Creature>(target, "pas une créature")?;
    let mut v = tx.get::<Vitals>(id)?;
    if let Some(v) = &mut v {
        if v.stamina < 10.0 {
            return Err(GameplayError::refused(
                "trop épuisé pour frapper (endurance < 10)",
            ));
        }
        v.stamina -= 10.0;
    }
    if let Some(v) = v {
        tx.set(id, v)?;
    }
    let inv = tx.get::<crate::Inventory>(id)?;
    let armed = inv.is_some_and(|i| i.count("hache") > 0 || i.count("arc") > 0);
    let damage = a.f64_or("damage", if armed { 25.0 } else { 10.0 })? as f32;
    c.health -= damage;
    if c.health > 0.0 {
        let left = c.health;
        tx.set(target, c)?;
        return Ok(json!({ "target": target.0, "health": left, "killed": false }));
    }
    let data = data(tx);
    let def = data.creatures.get(&c.kind).cloned();
    tx.delete(target)?;
    let mut drops = Vec::new();
    if let Some(def) = &def {
        // Inventaire plein : la créature meurt quand même, son butin est perdu.
        if !def.drops.is_empty() && tx.get::<crate::Inventory>(id)?.is_some() {
            if tx.attempt(|tx| give(tx, id, &def.drops)).is_ok() {
                drops.clone_from(&def.drops);
            } else {
                tx.emit(
                    "loot_lost",
                    json!({ "entity": id.0, "items": def.drops, "reason": "inventaire plein" }),
                );
            }
        }
        if let (Some(skill), true) = (&def.skill, def.xp > 0) {
            add_xp(tx, id, skill, def.xp)?;
        }
    }
    tx.emit(
        "killed",
        json!({ "killer": id.0, "kind": c.kind, "target": target.0 }),
    );
    Ok(json!({ "target": target.0, "killed": true, "drops": drops }))
}

fn s_place(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind = a.str("kind")?;
    let what = a.str("what")?;
    let x = a.f64_or("x", 0.0)? as f32;
    let y = a.f64_or("y", 0.0)? as f32;
    let data = data(tx);
    let t = Transform {
        translation: glam::Vec2::new(x, y),
        rotation: 0.0,
        scale: glam::Vec2::ONE,
    };
    let comps = match what {
        "node" => {
            let d = data
                .nodes
                .get(kind)
                .ok_or_else(|| GameplayError::unknown("ressource", kind, data.nodes.keys()))?;
            vec![
                staged(Name(kind.to_owned())),
                staged(ResourceNode {
                    kind: kind.to_owned(),
                    charges: d.charges.max(1),
                    regrow: 0.0,
                }),
                staged(t),
            ]
        }
        "spawner" => {
            data.creatures
                .get(kind)
                .ok_or_else(|| GameplayError::unknown("créature", kind, data.creatures.keys()))?;
            vec![
                staged(Name(format!("terrier_{kind}"))),
                staged(CreatureSpawner {
                    creature: kind.to_owned(),
                    max: u32::try_from(a.u64_or("max", 3)?).unwrap_or(3),
                    every: a.f64_or("every", 60.0)? as f32,
                    timer: 0.0,
                    alive: Vec::new(),
                }),
                staged(t),
            ]
        }
        other => {
            return Err(GameplayError::arg(
                "what",
                &format!("« node » ou « spawner » (reçu « {other} »)"),
            ));
        }
    };
    tx.singleton::<DayCycle>();
    let id = tx.create(comps);
    Ok(json!({ "entity": id.0 }))
}

fn s_spawn_player(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    // Le monde a besoin d'un cycle jour/nuit dès qu'il y a un survivant.
    tx.singleton::<DayCycle>();
    tx.set(id, Vitals::default())?;
    if tx.get::<crate::Inventory>(id)?.is_none() {
        tx.set(id, crate::Inventory::new(20))?;
    }
    Ok(json!({ "entity": id.0 }))
}

fn s_revive(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let mut v = tx.require::<Vitals>(id, "pas de besoins vitaux")?;
    v.dead = false;
    v.health = 50.0;
    v.hunger = v.hunger.max(30.0);
    v.thirst = v.thirst.max(30.0);
    tx.set(id, v)?;
    Ok(json!({ "entity": id.0, "revived": true }))
}

/// Services de survie.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "survival",
            "spawn_player",
            Write,
            "Donne des besoins vitaux (santé, faim, soif, endurance à 100) et un inventaire à une entité.",
            [req("entity", "integer", "ID du joueur")],
            s_spawn_player
        ),
        service!(
            "survival",
            "status",
            Read,
            "Besoins vitaux d'une entité (0 à 100) et si elle est morte.",
            [req("entity", "integer", "ID de l'entité")],
            s_status
        ),
        service!(
            "survival",
            "time",
            Read,
            "Jour, heure (0 à 24), nuit ou non, durée d'un jour.",
            [],
            s_time
        ),
        service!(
            "survival",
            "set_time",
            Write,
            "Règle l'heure (`hour`, 0 à 24) et/ou la durée d'un jour en secondes (`day_length`).",
            [
                opt("hour", "number", "heure"),
                opt("day_length", "number", "durée d'un jour (s)")
            ],
            s_set_time
        ),
        service!(
            "survival",
            "eat",
            Write,
            "Mange ou boit un objet consommable (section `consumables` des données) : faim, soif, santé, endurance rendues.",
            [
                req("entity", "integer", "ID du joueur"),
                req("item", "string", "objet")
            ],
            s_eat
        ),
        service!(
            "survival",
            "gather",
            Write,
            "Récolte une ressource (arbre, rocher, source…) à 3 m au plus ; outil éventuellement requis ; la ressource repousse.",
            [
                req("entity", "integer", "ID du joueur"),
                req("node", "integer", "ID de la ressource")
            ],
            s_gather
        ),
        service!(
            "survival",
            "plant",
            Write,
            "Plante une culture (consomme sa graine) à la position du joueur ; renvoie l'ID du champ.",
            [
                req("entity", "integer", "ID du joueur"),
                req("crop", "string", "culture")
            ],
            s_plant
        ),
        service!(
            "survival",
            "water",
            Write,
            "Arrose une culture (consomme 1 eau) : elle pousse à pleine vitesse 10 min.",
            [
                req("entity", "integer", "ID du joueur"),
                req("crop", "integer", "ID du champ")
            ],
            s_water
        ),
        service!(
            "survival",
            "harvest",
            Write,
            "Récolte une culture mûre (le champ disparaît).",
            [
                req("entity", "integer", "ID du joueur"),
                req("crop", "integer", "ID du champ")
            ],
            s_harvest
        ),
        service!(
            "survival",
            "attack",
            Write,
            "Frappe une créature (10 dégâts à mains nues, 25 avec une hache ou un arc ; coûte 10 d'endurance). À 0 PV : butin, XP, évènement `killed` (objectifs de quête).",
            [
                req("entity", "integer", "ID du chasseur"),
                req("target", "integer", "ID de la créature"),
                opt("damage", "number", "dégâts imposés")
            ],
            s_attack
        ),
        service!(
            "survival",
            "place",
            Write,
            "Pose dans le monde une ressource récoltable (`what` = node, `kind` = définition) ou un terrier de créatures (`what` = spawner, `max`, `every` s).",
            [
                req("what", "string", "node ou spawner"),
                req("kind", "string", "définition"),
                opt("x", "number", "position X (m)"),
                opt("y", "number", "position Y (m)"),
                opt("max", "integer", "spawner : nombre maximal"),
                opt(
                    "every",
                    "number",
                    "spawner : secondes entre deux apparitions"
                )
            ],
            s_place
        ),
        service!(
            "survival",
            "revive",
            Write,
            "Ranime une entité morte (santé 50).",
            [req("entity", "integer", "ID de l'entité")],
            s_revive
        ),
    ]
}
