//! Quêtes : objectifs (récolter, fabriquer, vaincre, parler, évènement, drapeau),
//! prérequis, embranchements exclusifs, récompenses.
//!
//! La progression vit dans le composant [`QuestLog`] ; [`quest_system`] la met à jour à partir
//! des évènements de gameplay ([`crate::GameEvents`]) et des inventaires.

use bevy_ecs::component::Component;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_command::EntityId;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::{note_created, note_destroyed, reward_coins};
use crate::events::{GameEvent, GameEvents};
use crate::inventory::{ItemStack, data, inventory};
use crate::progression::{SkillReq, add_xp, check_skill};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx};
use crate::{GameResult, GameplayError, GameplayRegistry, service};

/// Genre d'objectif.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectiveKind {
    /// Avoir `count` objets `target` dans l'inventaire.
    Collect,
    /// Fabriquer `count` fois la recette `target` (évènement `item_crafted`).
    Craft,
    /// Vaincre `count` ennemis de genre `target` (évènement `killed`, champs `killer`, `kind`).
    Kill,
    /// Atteindre le nœud de dialogue `target` (« dialogue/nœud »).
    Talk,
    /// Évènement de genre `target` dont le champ `entity` est le joueur.
    Event,
    /// Drapeau `target` posé (dialogue, script, `quest.set_flag`).
    Flag,
}

fn one() -> u32 {
    1
}

/// Objectif d'une quête.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ObjectiveDef {
    /// Identifiant dans la quête.
    pub id: String,
    /// Genre.
    pub kind: ObjectiveKind,
    /// Cible (objet, recette, ennemi, nœud, évènement, drapeau).
    pub target: String,
    /// Quantité.
    #[serde(default = "one")]
    pub count: u32,
    /// `collect` : les objets sont pris à la fin de la quête.
    #[serde(default)]
    pub consume: bool,
    /// Texte affiché.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// Expérience gagnée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct XpReward {
    /// Compétence.
    pub skill: String,
    /// Points.
    pub xp: u64,
}

/// Récompenses.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Reward {
    /// Objets.
    pub items: Vec<ItemStack>,
    /// Pièces.
    pub coins: i64,
    /// Expérience.
    pub xp: Vec<XpReward>,
    /// Drapeaux posés.
    pub flags: Vec<String>,
}

/// Définition d'une quête.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuestDef {
    /// Identifiant.
    pub id: String,
    /// Titre.
    #[serde(default)]
    pub name: String,
    /// Description.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// Quêtes à avoir terminées.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requires: Vec<String>,
    /// Quêtes incompatibles (embranchement) : ni actives ni terminées.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excludes: Vec<String>,
    /// Niveau minimal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<SkillReq>,
    /// Objectifs.
    #[serde(default)]
    pub objectives: Vec<ObjectiveDef>,
    /// Récompenses.
    #[serde(default)]
    pub rewards: Reward,
    /// Faut-il rendre la quête (`quest.turn_in` ou action de dialogue) ? Sinon elle se termine seule.
    #[serde(default)]
    pub turn_in: bool,
}

/// Quête en cours.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveQuest {
    /// Quête.
    pub quest: String,
    /// Progression par objectif (même ordre que la définition).
    pub progress: Vec<u32>,
}

/// Journal de quêtes d'une entité.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct QuestLog {
    /// En cours.
    pub active: Vec<ActiveQuest>,
    /// Terminées, dans l'ordre.
    pub done: Vec<String>,
    /// Abandonnées.
    pub abandoned: Vec<String>,
    /// Drapeaux (choix de dialogue, découvertes…).
    pub flags: Vec<String>,
}

impl GameComponent for QuestLog {
    const NAME: &'static str = "QuestLog";
}

impl QuestLog {
    /// Vrai si la quête est terminée.
    #[must_use]
    pub fn is_done(&self, quest: &str) -> bool {
        self.done.iter().any(|q| q == quest)
    }
    /// Vrai si la quête est en cours.
    #[must_use]
    pub fn is_active(&self, quest: &str) -> bool {
        self.active.iter().any(|q| q.quest == quest)
    }
    /// Vrai si le drapeau est posé.
    #[must_use]
    pub fn has_flag(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
    fn set_flag(&mut self, flag: &str) {
        if !self.has_flag(flag) {
            self.flags.push(flag.to_owned());
        }
    }
}

/// Journal de quêtes (vide s'il manque).
///
/// # Errors
/// Entité absente.
pub fn quest_log(tx: &mut Tx<'_>, id: EntityId) -> GameResult<QuestLog> {
    Ok(tx.get::<QuestLog>(id)?.unwrap_or_default())
}

/// Pourquoi une quête ne peut pas être acceptée (`Ok` si elle peut l'être).
///
/// # Errors
/// Raison lisible.
pub fn check_available(tx: &mut Tx<'_>, id: EntityId, quest: &str) -> GameResult<()> {
    let data = data(tx);
    let def = data.quest(quest)?.clone();
    let log = quest_log(tx, id)?;
    if log.is_active(quest) {
        return Err(GameplayError::refused(format!(
            "quête « {quest} » déjà en cours"
        )));
    }
    if log.is_done(quest) {
        return Err(GameplayError::refused(format!(
            "quête « {quest} » déjà terminée"
        )));
    }
    let missing: Vec<&String> = def.requires.iter().filter(|r| !log.is_done(r)).collect();
    if !missing.is_empty() {
        return Err(GameplayError::refused(format!(
            "quête « {quest} » : terminer d'abord {}",
            missing
                .iter()
                .map(|s| format!("« {s} »"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    if let Some(x) = def
        .excludes
        .iter()
        .find(|x| log.is_done(x) || log.is_active(x))
    {
        return Err(GameplayError::refused(format!(
            "quête « {quest} » fermée : l'embranchement « {x} » a été choisi"
        )));
    }
    if let Some(need) = &def.skill {
        check_skill(tx, id, need)?;
    }
    Ok(())
}

/// Accepte une quête.
///
/// # Errors
/// Quête inconnue ou indisponible.
pub fn accept(tx: &mut Tx<'_>, id: EntityId, quest: &str) -> GameResult<()> {
    tx.check(id)?;
    check_available(tx, id, quest)?;
    let n = data(tx).quest(quest)?.objectives.len();
    let mut log = quest_log(tx, id)?;
    log.active.push(ActiveQuest {
        quest: quest.to_owned(),
        progress: vec![0; n],
    });
    tx.set(id, log)?;
    tx.emit("quest_accepted", json!({ "entity": id.0, "quest": quest }));
    refresh(tx, id, &[])?;
    Ok(())
}

fn event_entity(e: &GameEvent, field: &str) -> Option<u64> {
    e.data.get(field).and_then(Value::as_u64)
}

/// Met à jour la progression d'une entité avec des évènements, puis termine les quêtes
/// complètes qui n'ont pas besoin d'être rendues.
///
/// # Errors
/// Entité absente.
pub fn refresh(tx: &mut Tx<'_>, id: EntityId, events: &[GameEvent]) -> GameResult<bool> {
    let Some(mut log) = tx.get::<QuestLog>(id)? else {
        return Ok(false);
    };
    if log.active.is_empty() {
        return Ok(false);
    }
    let data = data(tx);
    let inv = tx.get::<crate::Inventory>(id)?;
    let before = log.clone();
    let flags = log.flags.clone();
    for aq in &mut log.active {
        let Ok(def) = data.quest(&aq.quest) else {
            continue;
        };
        aq.progress.resize(def.objectives.len(), 0);
        for (i, o) in def.objectives.iter().enumerate() {
            let p = &mut aq.progress[i];
            match o.kind {
                ObjectiveKind::Collect => {
                    let have = inv.as_ref().map_or(0, |inv| inv.count(&o.target));
                    *p = u32::try_from(have.min(u64::from(o.count))).unwrap_or(o.count);
                }
                ObjectiveKind::Flag => *p = u32::from(flags.iter().any(|f| f == &o.target)),
                _ => {
                    for e in events {
                        let n = match o.kind {
                            ObjectiveKind::Craft
                                if e.kind == "item_crafted"
                                    && event_entity(e, "entity") == Some(id.0)
                                    && e.data.get("recipe").and_then(Value::as_str)
                                        == Some(&o.target) =>
                            {
                                e.data.get("times").and_then(Value::as_u64).unwrap_or(1)
                            }
                            ObjectiveKind::Kill
                                if e.kind == "killed"
                                    && event_entity(e, "killer") == Some(id.0)
                                    && e.data.get("kind").and_then(Value::as_str)
                                        == Some(&o.target) =>
                            {
                                1
                            }
                            ObjectiveKind::Talk
                                if e.kind == "dialogue_node"
                                    && event_entity(e, "entity") == Some(id.0)
                                    && e.data.get("target").and_then(Value::as_str)
                                        == Some(&o.target) =>
                            {
                                1
                            }
                            ObjectiveKind::Event
                                if e.kind == o.target
                                    && event_entity(e, "entity") == Some(id.0) =>
                            {
                                1
                            }
                            _ => 0,
                        };
                        *p = (*p)
                            .saturating_add(u32::try_from(n).unwrap_or(u32::MAX))
                            .min(o.count);
                    }
                }
            }
        }
    }
    let changed = log != before;
    if changed {
        tx.set(id, log.clone())?;
    }
    let ready: Vec<String> = log
        .active
        .iter()
        .filter(|aq| {
            data.quest(&aq.quest).is_ok_and(|d| {
                !d.turn_in
                    && d.objectives
                        .iter()
                        .zip(&aq.progress)
                        .all(|(o, p)| *p >= o.count)
            })
        })
        .map(|aq| aq.quest.clone())
        .collect();
    for q in ready {
        // Récompense qui ne rentre pas (inventaire plein…) : la progression est gardée et la
        // quête est retentée au prochain passage.
        let _ = tx.attempt(|tx| complete(tx, id, &q));
    }
    Ok(changed)
}

/// Termine une quête dont tous les objectifs sont atteints : objets consommés, récompenses.
///
/// # Errors
/// Quête pas en cours ou objectifs incomplets, pas de place pour les récompenses.
pub fn complete(tx: &mut Tx<'_>, id: EntityId, quest: &str) -> GameResult<Value> {
    let data = data(tx);
    let def = data.quest(quest)?.clone();
    let log = quest_log(tx, id)?;
    let pos = log
        .active
        .iter()
        .position(|a| a.quest == quest)
        .ok_or_else(|| GameplayError::refused(format!("quête « {quest} » pas en cours")))?;
    let aq = log.active[pos].clone();
    let missing: Vec<String> = def
        .objectives
        .iter()
        .zip(&aq.progress)
        .filter(|(o, p)| **p < o.count)
        .map(|(o, p)| format!("{} ({p}/{})", o.id, o.count))
        .collect();
    if !missing.is_empty() {
        return Err(GameplayError::refused(format!(
            "quête « {quest} » pas finie : {}",
            missing.join(", ")
        )));
    }
    let consumed: Vec<ItemStack> = def
        .objectives
        .iter()
        .filter(|o| o.kind == ObjectiveKind::Collect && o.consume)
        .map(|o| ItemStack::new(o.target.clone(), o.count))
        .collect();
    let r = &def.rewards;
    if !consumed.is_empty() || !r.items.is_empty() {
        let mut inv = inventory(tx, id)?;
        inv.remove_all(&consumed)?;
        inv.add_all(&r.items, &data)?;
        tx.set(id, inv)?;
        note_destroyed(tx, &consumed, 0);
        note_created(tx, &r.items, 0);
    }
    if r.coins > 0 {
        reward_coins(tx, id, r.coins)?;
    }
    for x in &r.xp {
        add_xp(tx, id, &x.skill, x.xp)?;
    }
    let mut log = quest_log(tx, id)?;
    log.active.retain(|a| a.quest != quest);
    log.done.push(quest.to_owned());
    for f in &r.flags {
        log.set_flag(f);
    }
    tx.set(id, log)?;
    tx.emit("quest_completed", json!({ "entity": id.0, "quest": quest }));
    Ok(json!({ "quest": quest, "rewards": r }))
}

/// Pose un drapeau.
///
/// # Errors
/// Entité absente.
pub fn set_flag(tx: &mut Tx<'_>, id: EntityId, flag: &str) -> GameResult<()> {
    let mut log = quest_log(tx, id)?;
    log.set_flag(flag);
    tx.set(id, log)?;
    tx.emit("flag_set", json!({ "entity": id.0, "flag": flag }));
    Ok(())
}

/// Dernier évènement déjà vu par [`quest_system`].
#[derive(Resource, Debug, Default)]
pub struct QuestCursor(pub u64);

/// Système à pas fixe : progression des quêtes (évènements à chaque tick, inventaires et
/// drapeaux toutes les 10 ticks).
pub fn quest_system(world: &mut World) {
    let cursor = world.get_resource::<QuestCursor>().map_or(0, |c| c.0);
    let (events, last): (Vec<GameEvent>, u64) = match world.get_resource::<GameEvents>() {
        Some(ev) => (ev.since(cursor).cloned().collect(), ev.last_seq()),
        None => (Vec::new(), cursor),
    };
    world.insert_resource(QuestCursor(last));
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let mut q = world.query::<(&EntityId, &QuestLog)>();
    let mut targets: Vec<EntityId> = q
        .iter(world)
        .filter(|(_, l)| !l.active.is_empty())
        .map(|(id, _)| *id)
        .collect();
    if targets.is_empty() {
        return;
    }
    if !tick.is_multiple_of(10) {
        let mentioned: Vec<u64> = events
            .iter()
            .flat_map(|e| {
                ["entity", "killer"]
                    .into_iter()
                    .filter_map(|f| event_entity(e, f))
            })
            .collect();
        targets.retain(|id| mentioned.contains(&id.0));
    }
    let registry = world
        .get_resource::<GameplayRegistry>()
        .map(|r| r.0.clone())
        .unwrap_or_default();
    for id in targets {
        let mut tx = Tx::new(world, "quêtes");
        if refresh(&mut tx, id, &events).is_ok() {
            let _ = tx.finish().apply(world, &registry);
        }
    }
}

fn status(tx: &mut Tx<'_>, id: EntityId) -> GameResult<Value> {
    let data = data(tx);
    let log = quest_log(tx, id)?;
    let active: Vec<Value> = log
        .active
        .iter()
        .map(|aq| {
            let objectives: Vec<Value> = data.quest(&aq.quest).map_or(Vec::new(), |d| {
                d.objectives
                    .iter()
                    .zip(&aq.progress)
                    .map(|(o, p)| json!({ "id": o.id, "kind": o.kind, "target": o.target, "progress": p, "count": o.count, "description": o.description }))
                    .collect()
            });
            json!({ "quest": aq.quest, "objectives": objectives })
        })
        .collect();
    let mut available = Vec::new();
    for q in data.quests.keys() {
        if check_available(tx, id, q).is_ok() {
            available.push(q.clone());
        }
    }
    Ok(json!({ "active": active, "done": log.done, "available": available, "flags": log.flags }))
}

fn s_list(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let data = data(tx);
    Ok(serde_json::to_value(data.quests.values().collect::<Vec<_>>()).unwrap_or(Value::Null))
}

fn s_status(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    status(tx, a.id("entity")?)
}

fn s_accept(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let quest = a.str("quest")?;
    accept(tx, id, quest)?;
    status(tx, id)
}

fn s_abandon(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let quest = a.str("quest")?;
    let mut log = quest_log(tx, id)?;
    if !log.is_active(quest) {
        return Err(GameplayError::refused(format!(
            "quête « {quest} » pas en cours"
        )));
    }
    log.active.retain(|q| q.quest != quest);
    log.abandoned.push(quest.to_owned());
    tx.set(id, log)?;
    Ok(json!({ "abandoned": quest }))
}

fn s_turn_in(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    complete(tx, id, a.str("quest")?)
}

fn s_progress(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let quest = a.str("quest")?;
    let objective = a.str("objective")?;
    let amount = a.count("amount")?;
    let data = data(tx);
    let def = data.quest(quest)?;
    let i = def
        .objectives
        .iter()
        .position(|o| o.id == objective)
        .ok_or_else(|| {
            let ids: Vec<String> = def.objectives.iter().map(|o| o.id.clone()).collect();
            GameplayError::unknown("objectif", objective, ids.iter())
        })?;
    let max = def.objectives[i].count;
    let mut log = quest_log(tx, id)?;
    let aq = log
        .active
        .iter_mut()
        .find(|q| q.quest == quest)
        .ok_or_else(|| GameplayError::refused(format!("quête « {quest} » pas en cours")))?;
    aq.progress.resize(def.objectives.len(), 0);
    aq.progress[i] = aq.progress[i].saturating_add(amount).min(max);
    tx.set(id, log)?;
    refresh(tx, id, &[])?;
    status(tx, id)
}

fn s_flag(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let flag = a.str("flag")?;
    set_flag(tx, id, flag)?;
    refresh(tx, id, &[])?;
    Ok(json!({ "flag": flag }))
}

/// Services des quêtes.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "quest",
            "list",
            Read,
            "Quêtes définies (objectifs, prérequis, embranchements, récompenses).",
            [],
            s_list
        ),
        service!(
            "quest",
            "status",
            Read,
            "Journal d'une entité : quêtes en cours avec progression par objectif, terminées, disponibles, drapeaux.",
            [req("entity", "integer", "ID du joueur")],
            s_status
        ),
        service!(
            "quest",
            "accept",
            Write,
            "Accepte une quête disponible (prérequis terminés, aucun embranchement exclu choisi, niveau suffisant).",
            [
                req("entity", "integer", "ID du joueur"),
                req("quest", "string", "quête")
            ],
            s_accept
        ),
        service!(
            "quest",
            "abandon",
            Write,
            "Abandonne une quête en cours.",
            [
                req("entity", "integer", "ID du joueur"),
                req("quest", "string", "quête")
            ],
            s_abandon
        ),
        service!(
            "quest",
            "turn_in",
            Write,
            "Rend une quête dont les objectifs sont atteints (quêtes `turn_in`) : objets consommés, récompenses données.",
            [
                req("entity", "integer", "ID du joueur"),
                req("quest", "string", "quête")
            ],
            s_turn_in
        ),
        service!(
            "quest",
            "progress",
            Write,
            "Fait avancer un objectif à la main (scripts : zone atteinte, énigme résolue…).",
            [
                req("entity", "integer", "ID du joueur"),
                req("quest", "string", "quête"),
                req("objective", "string", "objectif"),
                opt("amount", "integer", "quantité (défaut 1)")
            ],
            s_progress
        ),
        service!(
            "quest",
            "set_flag",
            Write,
            "Pose un drapeau sur le joueur (objectifs `flag`, conditions de dialogue).",
            [
                req("entity", "integer", "ID du joueur"),
                req("flag", "string", "drapeau")
            ],
            s_flag
        ),
    ]
}
