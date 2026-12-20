//! Life sim (façon Sims) : besoins, humeur (moyenne des besoins + humeurs passagères),
//! relations (amitié, amour), activités sur des objets, interactions sociales et autonomie.
//!
//! Les vitesses sont exprimées **par jour de jeu** (cycle [`DayCycle`], 20 min par défaut) :
//! changer la durée du jour ne change pas l'équilibre.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_command::EntityId;
use se_core::FixedStep;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::inventory::data;
use crate::service::{Args, ServiceDef, opt, req};
use crate::survival::{DayCycle, near};
use crate::tx::{GameComponent, Tx};
use crate::{GameData, GameEvent, GameResult, GameplayError, GameplayRegistry, Rng, service};

/// Noms des besoins, dans l'ordre d'affichage.
pub const NEEDS: [&str; 5] = ["hunger", "energy", "hygiene", "fun", "social"];

/// Pertes par jour de jeu (défaut) : faim, énergie, hygiène, distraction, social.
pub const DEFAULT_DECAY: [f32; 5] = [150.0, 110.0, 90.0, 130.0, 110.0];

/// Activité possible (dormir, manger, se doucher…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActivityDef {
    /// Identifiant.
    pub id: String,
    /// Durée en heures de jeu.
    pub hours: f32,
    /// Gain total de chaque besoin sur la durée (`hunger`, `energy`…).
    #[serde(default)]
    pub gains: BTreeMap<String, f32>,
    /// Objet nécessaire (activité listée dans un `LifeObject`) ; sinon faisable partout.
    #[serde(default)]
    pub needs_object: bool,
    /// Humeur passagère gagnée à la fin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moodlet: Option<String>,
}

/// Interaction sociale (discuter, plaisanter, flirter…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractionDef {
    /// Identifiant.
    pub id: String,
    /// Variation d'amitié (des deux côtés) si acceptée.
    #[serde(default)]
    pub friendship: f32,
    /// Variation d'amour si acceptée.
    #[serde(default)]
    pub romance: f32,
    /// Gains de besoins (des deux côtés) si acceptée.
    #[serde(default)]
    pub gains: BTreeMap<String, f32>,
    /// Amitié minimale pour être acceptée.
    #[serde(default = "min_friendship")]
    pub min_friendship: f32,
    /// Humeur minimale de la cible pour être acceptée.
    #[serde(default = "min_mood")]
    pub min_mood: f32,
    /// Humeur passagère donnée aux deux.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moodlet: Option<String>,
    /// Humeur passagère de l'initiateur en cas de refus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rejected_moodlet: Option<String>,
}

fn min_friendship() -> f32 {
    -100.0
}
fn min_mood() -> f32 {
    -100.0
}

/// Humeur passagère (« bien reposé », « vexé »…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoodletDef {
    /// Identifiant.
    pub id: String,
    /// Effet sur l'humeur (-100 à 100).
    pub value: f32,
    /// Durée en heures de jeu.
    pub hours: f32,
}

/// Besoins (0 à 100).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Needs {
    /// Valeur par besoin (`hunger`, `energy`, `hygiene`, `fun`, `social`).
    pub values: BTreeMap<String, f32>,
    /// Pertes par jour de jeu (par besoin ; défaut [`DEFAULT_DECAY`]).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub decay: BTreeMap<String, f32>,
    /// Secondes de jeu passées avec au moins un besoin à 0.
    #[serde(default)]
    pub neglect: f32,
}

impl Default for Needs {
    fn default() -> Self {
        Self {
            values: NEEDS.iter().map(|n| ((*n).to_owned(), 80.0)).collect(),
            decay: BTreeMap::new(),
            neglect: 0.0,
        }
    }
}

impl GameComponent for Needs {
    const NAME: &'static str = "Needs";
}

impl Needs {
    fn decay_of(&self, need: &str) -> f32 {
        self.decay.get(need).copied().unwrap_or_else(|| {
            NEEDS
                .iter()
                .position(|n| *n == need)
                .map_or(100.0, |i| DEFAULT_DECAY[i])
        })
    }
    fn add(&mut self, need: &str, delta: f32) {
        let v = self.values.entry(need.to_owned()).or_insert(50.0);
        *v = (*v + delta).clamp(0.0, 100.0);
    }
    /// Besoin le plus bas.
    #[must_use]
    pub fn lowest(&self) -> (String, f32) {
        self.values
            .iter()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map_or((String::new(), 100.0), |(k, v)| (k.clone(), *v))
    }
}

/// Humeur passagère active.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ActiveMoodlet {
    /// Définition.
    pub id: String,
    /// Effet.
    pub value: f32,
    /// Heures de jeu restantes.
    pub hours: f32,
}

/// Humeur (-100 à 100) = (moyenne des besoins − 50) × 2 + humeurs passagères.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Mood {
    /// Valeur.
    pub value: f32,
    /// Libellé (`furieux`, `triste`, `neutre`, `content`, `ravi`).
    pub label: String,
    /// Humeurs passagères.
    pub moodlets: Vec<ActiveMoodlet>,
}

impl GameComponent for Mood {
    const NAME: &'static str = "Mood";
}

fn mood_label(v: f32) -> &'static str {
    match v {
        v if v < -50.0 => "furieux",
        v if v < -10.0 => "triste",
        v if v < 20.0 => "neutre",
        v if v < 60.0 => "content",
        _ => "ravi",
    }
}

/// Lien avec un autre personnage.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Relation {
    /// Amitié (-100 à 100).
    pub friendship: f32,
    /// Amour (0 à 100).
    pub romance: f32,
    /// Interactions.
    pub interactions: u32,
}

/// Relations d'un personnage (par ID de l'autre).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Relationships {
    /// Liens.
    pub with: BTreeMap<u64, Relation>,
}

impl GameComponent for Relationships {
    const NAME: &'static str = "Relationships";
}

/// Activité en cours.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifeActivity {
    /// Activité.
    pub activity: String,
    /// Objet utilisé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<u64>,
    /// Heures de jeu restantes.
    pub hours_left: f32,
}

impl GameComponent for LifeActivity {
    const NAME: &'static str = "LifeActivity";
}

/// Objet utilisable (lit, frigo, douche, télé…).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LifeObject {
    /// Activités proposées.
    pub activities: Vec<String>,
    /// Utilisateurs simultanés.
    #[serde(default = "one")]
    pub capacity: u32,
    /// Utilisateurs actuels.
    #[serde(default)]
    pub users: Vec<u64>,
}

fn one() -> u32 {
    1
}

impl GameComponent for LifeObject {
    const NAME: &'static str = "LifeObject";
}

/// Le personnage décide seul quand il ne fait rien.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Autonomy {
    /// Activée ?
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

impl GameComponent for Autonomy {
    const NAME: &'static str = "Autonomy";
}

/// Hasard de l'autonomie (déterministe).
#[derive(Resource, Debug, Clone)]
pub struct LifeRng(pub Rng);

impl Default for LifeRng {
    fn default() -> Self {
        Self(Rng::new(52))
    }
}

fn day_length(world: &mut World) -> f32 {
    let mut q = world.query::<&DayCycle>();
    q.iter(world)
        .next()
        .map_or(1200.0, |c| c.day_length.max(1.0))
}

fn add_moodlet(data: &GameData, mood: &mut Mood, id: &str) {
    if let Some(def) = data.moodlets.get(id) {
        mood.moodlets.retain(|m| m.id != id);
        mood.moodlets.push(ActiveMoodlet {
            id: id.to_owned(),
            value: def.value,
            hours: def.hours,
        });
    }
}

/// Système à pas fixe : besoins, activités, humeur, puis autonomie (une décision par
/// seconde de jeu et par personnage libre).
pub fn life_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let day = day_length(world);
    let hours = dt * 24.0 / day;
    let data = world
        .get_resource::<GameData>()
        .cloned()
        .unwrap_or_default();
    let mut finished: Vec<(u64, Option<u64>)> = Vec::new();
    let mut q = world.query::<(&EntityId, &mut Needs, &mut Mood, Option<&mut LifeActivity>)>();
    for (id, mut needs, mut mood, act) in q.iter_mut(world) {
        let def = act.as_ref().and_then(|a| data.activities.get(&a.activity));
        for n in NEEDS {
            let gain = def
                .and_then(|d| d.gains.get(n))
                .map_or(0.0, |g| g / d_hours(def));
            let decay = needs.decay_of(n) / 24.0;
            needs.add(n, (gain - decay) * hours);
        }
        if needs.values.values().any(|v| *v <= 0.0) {
            needs.neglect += dt;
        }
        if let Some(mut a) = act {
            a.hours_left -= hours;
            if a.hours_left <= 0.0 {
                if let Some(m) = def.and_then(|d| d.moodlet.clone()) {
                    add_moodlet(&data, &mut mood, &m);
                }
                finished.push((id.0, a.object));
            }
        }
        for m in &mut mood.moodlets {
            m.hours -= hours;
        }
        mood.moodlets.retain(|m| m.hours > 0.0);
        let avg = needs.values.values().sum::<f32>() / needs.values.len().max(1) as f32;
        let bonus: f32 = mood.moodlets.iter().map(|m| m.value).sum();
        mood.value = ((avg - 50.0) * 2.0 + bonus).clamp(-100.0, 100.0);
        let label = mood_label(mood.value);
        if mood.label != label {
            label.clone_into(&mut mood.label);
        }
    }
    let mut events = Vec::new();
    for (who, object) in finished {
        if let Some(e) = crate::find_entity(world, EntityId(who)) {
            let act = world.entity_mut(e).take::<LifeActivity>();
            if let Some(a) = act {
                events.push(GameEvent {
                    seq: 0,
                    tick: 0,
                    kind: "activity_done".into(),
                    data: json!({ "entity": who, "activity": a.activity }),
                });
            }
        }
        if let Some(o) = object
            && let Some(e) = crate::find_entity(world, EntityId(o))
            && let Some(mut obj) = world.get_mut::<LifeObject>(e)
        {
            obj.users.retain(|u| *u != who);
        }
    }
    crate::publish(world, events);
    autonomy(world, dt);
}

fn d_hours(def: Option<&ActivityDef>) -> f32 {
    def.map_or(1.0, |d| d.hours.max(0.01))
}

fn autonomy(world: &mut World, dt: f32) {
    // Une décision par seconde : on répartit les personnages sur les 20 ticks.
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let slots = (1.0 / dt).round().max(1.0) as u64;
    let mut q = world.query::<(&EntityId, &Autonomy, Option<&LifeActivity>)>();
    let thinkers: Vec<EntityId> = q
        .iter(world)
        .filter(|(id, a, act)| a.enabled && act.is_none() && id.0 % slots == tick % slots)
        .map(|(id, _, _)| *id)
        .collect();
    if thinkers.is_empty() {
        return;
    }
    let registry = world
        .get_resource::<GameplayRegistry>()
        .map(|r| r.0.clone())
        .unwrap_or_default();
    let mut rng = world.remove_resource::<LifeRng>().unwrap_or_default();
    for id in thinkers {
        let mut tx = Tx::new(world, "autonomie");
        if decide(&mut tx, id, &mut rng.0).is_ok() {
            let _ = tx.finish().apply(world, &registry);
        }
    }
    world.insert_resource(rng);
}

/// Choisit et lance l'action qui comble le mieux le besoin le plus bas.
fn decide(tx: &mut Tx<'_>, id: EntityId, rng: &mut Rng) -> GameResult<()> {
    let needs = tx.require::<Needs>(id, "")?;
    let (low, value) = needs.lowest();
    if value > 70.0 && !rng.chance(0.2) {
        return Ok(()); // tout va bien : flâner
    }
    let data = data(tx);
    if low == "social" || (value > 40.0 && rng.chance(0.15)) {
        let others: Vec<EntityId> = tx
            .ids_with::<Needs>()
            .into_iter()
            .filter(|o| *o != id)
            .collect();
        if others.is_empty() {
            return Ok(());
        }
        // On revoit surtout ses proches (les 5 meilleures relations), parfois un inconnu.
        let known = tx.get::<Relationships>(id)?.unwrap_or_default();
        let mut close: Vec<(&u64, &Relation)> = known
            .with
            .iter()
            .filter(|(o, r)| r.friendship > 0.0 && others.contains(&EntityId(**o)))
            .collect();
        close.sort_by(|a, b| b.1.friendship.total_cmp(&a.1.friendship).then(a.0.cmp(b.0)));
        close.truncate(5);
        let other = if !close.is_empty() && rng.chance(0.7) {
            EntityId(*close[rng.below(close.len() as u64) as usize].0)
        } else {
            others[rng.below(others.len() as u64) as usize]
        };
        if tx
            .get::<LifeActivity>(other)?
            .is_some_and(|a| a.activity == "dormir")
        {
            return Ok(());
        }
        let rel = tx
            .get::<Relationships>(id)?
            .unwrap_or_default()
            .with
            .get(&other.0)
            .cloned()
            .unwrap_or_default();
        let mood = tx.get::<Mood>(id)?.unwrap_or_default().value;
        // Les interactions possibles, de la plus intime à la plus banale.
        let mut options: Vec<&InteractionDef> = data
            .interactions
            .values()
            .filter(|i| i.friendship >= 0.0 && rel.friendship >= i.min_friendship)
            .collect();
        options.sort_by(|a, b| b.min_friendship.total_cmp(&a.min_friendship));
        let hostile = data.interactions.values().find(|i| i.friendship < 0.0);
        let pick = match hostile {
            // Les disputes : rares, plus fréquentes de mauvaise humeur.
            Some(h) if rng.chance(if mood < 0.0 { 0.3 } else { 0.03 }) => Some(h),
            _ => options
                .iter()
                .find(|_| rng.chance(0.5))
                .or(options.last())
                .copied(),
        };
        if let Some(i) = pick {
            let i = i.clone();
            interact(tx, id, other, &i)?;
        }
        return Ok(());
    }
    // Activités qui comblent ce besoin, de la plus efficace à la moins efficace : la première
    // faisable (objet libre) l'emporte.
    let mut acts: Vec<&ActivityDef> = data
        .activities
        .values()
        .filter(|a| a.gains.get(&low).copied().unwrap_or(0.0) > 0.0)
        .collect();
    acts.sort_by(|a, b| {
        let ga = a.gains.get(&low).copied().unwrap_or(0.0);
        let gb = b.gains.get(&low).copied().unwrap_or(0.0);
        gb.total_cmp(&ga).then_with(|| a.id.cmp(&b.id))
    });
    for act in acts {
        if !act.needs_object {
            let act = act.clone();
            return start(tx, id, &act, None);
        }
        for o in tx.ids_with::<LifeObject>() {
            if let Some(obj) = tx.get::<LifeObject>(o)?
                && obj.activities.contains(&act.id)
                && (obj.users.len() as u32) < obj.capacity
            {
                let act = act.clone();
                return start(tx, id, &act, Some(o));
            }
        }
    }
    Ok(()) // tout est occupé : réessayer plus tard
}

fn start(
    tx: &mut Tx<'_>,
    id: EntityId,
    act: &ActivityDef,
    object: Option<EntityId>,
) -> GameResult<()> {
    if let Some(o) = object {
        near(tx, id, o, "l'objet")?;
        let mut obj = tx.require::<LifeObject>(o, "life.make_object")?;
        if !obj.activities.contains(&act.id) {
            return Err(GameplayError::refused(format!(
                "l'objet {o} ne permet pas « {} » (il permet : {})",
                act.id,
                obj.activities.join(", ")
            )));
        }
        if obj.users.len() as u32 >= obj.capacity {
            return Err(GameplayError::refused(format!(
                "l'objet {o} est occupé ({:?})",
                obj.users
            )));
        }
        obj.users.push(id.0);
        tx.set(o, obj)?;
    } else if act.needs_object {
        return Err(GameplayError::refused(format!(
            "« {} » demande un objet (paramètre object ; voir life.objects)",
            act.id
        )));
    }
    tx.set(
        id,
        LifeActivity {
            activity: act.id.clone(),
            object: object.map(|o| o.0),
            hours_left: act.hours,
        },
    )?;
    tx.emit(
        "activity_started",
        json!({ "entity": id.0, "activity": act.id }),
    );
    Ok(())
}

/// Interaction sociale entre `a` et `b` ; renvoie si elle a été acceptée.
///
/// # Errors
/// Personnage sans besoins.
pub fn interact(
    tx: &mut Tx<'_>,
    a: EntityId,
    b: EntityId,
    def: &InteractionDef,
) -> GameResult<bool> {
    if a == b {
        return Err(GameplayError::refused(
            "on ne peut pas interagir avec soi-même",
        ));
    }
    near(tx, a, b, "l'autre personnage")?;
    let data = data(tx);
    let mut ra = tx.get::<Relationships>(a)?.unwrap_or_default();
    let mut rb = tx.get::<Relationships>(b)?.unwrap_or_default();
    let mood_b = tx.require::<Mood>(b, "life.spawn")?;
    let rel = ra.with.get(&b.0).cloned().unwrap_or_default();
    let accepted = rel.friendship >= def.min_friendship && mood_b.value >= def.min_mood;
    let mut ma = tx.require::<Mood>(a, "life.spawn")?;
    let mut mb = mood_b;
    if accepted {
        for (r, other) in [(&mut ra, b.0), (&mut rb, a.0)] {
            let e = r.with.entry(other).or_default();
            e.friendship = (e.friendship + def.friendship).clamp(-100.0, 100.0);
            e.romance = (e.romance + def.romance).clamp(0.0, 100.0);
            e.interactions += 1;
        }
        for who in [a, b] {
            let mut n = tx.require::<Needs>(who, "life.spawn")?;
            for (need, g) in &def.gains {
                n.add(need, *g);
            }
            tx.set(who, n)?;
        }
        if let Some(m) = &def.moodlet {
            add_moodlet(&data, &mut ma, m);
            add_moodlet(&data, &mut mb, m);
        }
    } else {
        let e = ra.with.entry(b.0).or_default();
        e.friendship = (e.friendship - 2.0).max(-100.0);
        e.interactions += 1;
        if let Some(m) = &def.rejected_moodlet {
            add_moodlet(&data, &mut ma, m);
        }
    }
    tx.set(a, ra)?;
    tx.set(b, rb)?;
    tx.set(a, ma)?;
    tx.set(b, mb)?;
    tx.emit(
        "interaction",
        json!({ "from": a.0, "to": b.0, "kind": def.id, "accepted": accepted }),
    );
    Ok(accepted)
}

// --- Services --------------------------------------------------------------------------

fn s_spawn(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    tx.singleton::<DayCycle>();
    tx.set(id, Needs::default())?;
    tx.set(
        id,
        Mood {
            value: 60.0,
            label: "content".into(),
            moodlets: Vec::new(),
        },
    )?;
    if tx.get::<Relationships>(id)?.is_none() {
        tx.set(id, Relationships::default())?;
    }
    if a.bool_or("autonomy", true)? {
        tx.set(id, Autonomy { enabled: true })?;
    }
    Ok(json!({ "entity": id.0 }))
}

fn s_status(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let needs = tx.require::<Needs>(id, "life.spawn")?;
    let mood = tx.get::<Mood>(id)?.unwrap_or_default();
    let act = tx.get::<LifeActivity>(id)?;
    let rel = tx.get::<Relationships>(id)?.unwrap_or_default();
    Ok(
        json!({ "needs": needs.values, "mood": mood.value, "label": mood.label,
        "moodlets": mood.moodlets, "activity": act, "relations": rel.with.len() }),
    )
}

fn s_do(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let name = a.str("activity")?;
    tx.require::<Needs>(id, "life.spawn")?;
    let data = data(tx);
    let act = data
        .activities
        .get(name)
        .ok_or_else(|| GameplayError::unknown("activité", name, data.activities.keys()))?
        .clone();
    if let Some(cur) = tx.get::<LifeActivity>(id)? {
        return Err(GameplayError::refused(format!(
            "déjà occupé à « {} » (life.stop d'abord)",
            cur.activity
        )));
    }
    let object = a.opt_id("object")?;
    start(tx, id, &act, object)?;
    Ok(json!({ "entity": id.0, "activity": name, "hours": act.hours }))
}

fn s_stop(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let cur = tx.require::<LifeActivity>(id, "aucune activité en cours")?;
    tx.remove::<LifeActivity>(id)?;
    if let Some(o) = cur.object
        && let Some(mut obj) = tx.get::<LifeObject>(EntityId(o))?
    {
        obj.users.retain(|u| *u != id.0);
        tx.set(EntityId(o), obj)?;
    }
    Ok(json!({ "entity": id.0, "stopped": cur.activity }))
}

fn s_interact(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let from = a.id("entity")?;
    let to = a.id("target")?;
    let kind = a.str("interaction")?;
    let data = data(tx);
    let def = data
        .interactions
        .get(kind)
        .ok_or_else(|| GameplayError::unknown("interaction", kind, data.interactions.keys()))?
        .clone();
    let accepted = interact(tx, from, to, &def)?;
    let rel = tx
        .get::<Relationships>(from)?
        .unwrap_or_default()
        .with
        .get(&to.0)
        .cloned();
    Ok(json!({ "accepted": accepted, "relation": rel }))
}

fn s_relations(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let rel = tx.get::<Relationships>(id)?.unwrap_or_default();
    Ok(serde_json::to_value(rel.with).unwrap_or(Value::Null))
}

fn s_make_object(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    let list: Vec<String> = a.parse("activities", "liste d'activités, ex. [\"dormir\"]")?;
    let data = data(tx);
    for act in &list {
        if !data.activities.contains_key(act) {
            return Err(GameplayError::unknown(
                "activité",
                act,
                data.activities.keys(),
            ));
        }
    }
    let capacity = u32::try_from(a.u64_or("capacity", 1)?.max(1)).unwrap_or(1);
    tx.set(
        id,
        LifeObject {
            activities: list.clone(),
            capacity,
            users: Vec::new(),
        },
    )?;
    Ok(json!({ "entity": id.0, "activities": list, "capacity": capacity }))
}

fn s_moodlet(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let m = a.str("moodlet")?;
    let data = data(tx);
    if !data.moodlets.contains_key(m) {
        return Err(GameplayError::unknown("humeur", m, data.moodlets.keys()));
    }
    let mut mood = tx.require::<Mood>(id, "life.spawn")?;
    add_moodlet(&data, &mut mood, m);
    tx.set(id, mood)?;
    Ok(json!({ "entity": id.0, "moodlet": m }))
}

fn s_autonomy(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let enabled = a.bool_or("enabled", true)?;
    tx.set(id, Autonomy { enabled })?;
    Ok(json!({ "entity": id.0, "autonomy": enabled }))
}

fn s_defs(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    let d = data(tx);
    Ok(json!({
        "activities": d.activities.values().collect::<Vec<_>>(),
        "interactions": d.interactions.values().collect::<Vec<_>>(),
        "moodlets": d.moodlets.values().collect::<Vec<_>>(),
    }))
}

/// Services de la life sim.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "life",
            "spawn",
            Write,
            "Fait d'une entité un personnage : besoins (faim, énergie, hygiène, distraction, social à 80), humeur, relations ; autonome par défaut.",
            [
                req("entity", "integer", "ID"),
                opt("autonomy", "boolean", "décide seul (défaut vrai)")
            ],
            s_spawn
        ),
        service!(
            "life",
            "status",
            Read,
            "Besoins, humeur (-100 à 100, libellé), humeurs passagères, activité en cours, nombre de relations.",
            [req("entity", "integer", "ID")],
            s_status
        ),
        service!(
            "life",
            "definitions",
            Read,
            "Activités, interactions et humeurs passagères définies (données `activities`, `interactions`, `moodlets`).",
            [],
            s_defs
        ),
        service!(
            "life",
            "do",
            Write,
            "Lance une activité (dormir, manger…) ; certaines demandent un objet (`object`) libre à 3 m.",
            [
                req("entity", "integer", "personnage"),
                req("activity", "string", "activité"),
                opt("object", "integer", "objet utilisé")
            ],
            s_do
        ),
        service!(
            "life",
            "stop",
            Write,
            "Interrompt l'activité en cours (libère l'objet).",
            [req("entity", "integer", "personnage")],
            s_stop
        ),
        service!(
            "life",
            "interact",
            Write,
            "Interaction sociale (discuter, plaisanter, flirter, se disputer…) : acceptée selon l'amitié et l'humeur de la cible ; change amitié, amour, besoins, humeurs.",
            [
                req("entity", "integer", "initiateur"),
                req("target", "integer", "cible"),
                req("interaction", "string", "interaction")
            ],
            s_interact
        ),
        service!(
            "life",
            "relations",
            Read,
            "Relations d'un personnage : amitié (-100 à 100), amour (0 à 100), nombre d'interactions, par ID.",
            [req("entity", "integer", "personnage")],
            s_relations
        ),
        service!(
            "life",
            "make_object",
            Write,
            "Fait d'une entité un objet utilisable (lit, frigo, douche…) pour des activités, avec une capacité.",
            [
                req("entity", "integer", "ID"),
                req("activities", "array", "activités proposées"),
                opt("capacity", "integer", "utilisateurs simultanés (défaut 1)")
            ],
            s_make_object
        ),
        service!(
            "life",
            "add_moodlet",
            Write,
            "Donne une humeur passagère définie dans les données.",
            [
                req("entity", "integer", "personnage"),
                req("moodlet", "string", "humeur passagère")
            ],
            s_moodlet
        ),
        service!(
            "life",
            "set_autonomy",
            Write,
            "Active ou coupe l'autonomie d'un personnage.",
            [
                req("entity", "integer", "personnage"),
                opt("enabled", "boolean", "défaut vrai")
            ],
            s_autonomy
        ),
    ]
}
