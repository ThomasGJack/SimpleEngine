//! Ce qui s'est passé ([`Fact`], une seule fois dans la chronique [`Town`]) et ce que chacun
//! en sait ([`Known`]) : un témoin a vu l'auteur, la victime ignore parfois qui c'est, un
//! voisin le tient d'un autre. Un fait raconté ne se déforme pas : il devient moins sûr, et
//! finit par ne plus être répété.

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use glam::Vec3;
use se_brain::talk::recall::{EventKind, Recollection, Source, Who};
use se_command::{EntityId, Noise, Noises};
use se_ecs::{Name, Transform, Transform3d};
use se_script::Player;
use se_senses::{Body, Senses, Sight, look};
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::{Doing, LifePlace, Resident, Town, at_place};
use crate::GameResult;
use crate::life::Relationships;
use crate::survival::DayCycle;
use crate::tx::{GameComponent, Tx};

/// Faits gardés dans la chronique.
pub const MAX_FACTS: usize = 512;
/// Souvenirs gardés par habitant.
pub const MAX_KNOWN: usize = 32;
/// Personnes aperçues gardées par habitant.
pub const MAX_SIGHTINGS: usize = 6;
/// Certitude perdue à chaque bouche.
pub const TOLD_CERTAINTY: f32 = 0.9;
/// En dessous, on ne répète plus.
pub const LEAST_CERTAINTY: f32 = 0.3;
/// Niveau d'un cri (dB à 1 m).
const CRY_DB: f32 = 85.0;
/// Distance (m) au-delà de laquelle personne n'est témoin.
const WITNESS_RANGE: f32 = 60.0;

/// Ce qui s'est vraiment passé.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fact {
    /// Numéro croissant.
    pub id: u64,
    /// Genre.
    pub kind: EventKind,
    /// Auteur.
    #[serde(default)]
    pub who: Option<EntityId>,
    /// Son nom au moment des faits.
    #[serde(default)]
    pub who_name: String,
    /// Victime ou bénéficiaire.
    #[serde(default)]
    pub victim: Option<EntityId>,
    /// Son nom.
    #[serde(default)]
    pub victim_name: String,
    /// Objet (« un collier »), ou phrase pour `other`.
    #[serde(default)]
    pub what: String,
    /// Position.
    pub position: Vec3,
    /// Lieu de vie, s'il y en a un.
    #[serde(default)]
    pub place: Option<EntityId>,
    /// Nom du lieu, avec son article.
    #[serde(default)]
    pub place_name: String,
    /// Gravité (1 à 10) : ce qui est grave se raconte plus et s'oublie moins.
    pub gravity: f32,
    /// Heure de jeu depuis le jour 0.
    pub at: f64,
}

/// D'où l'habitant tient un fait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// Il l'a vécu.
    Lived,
    /// Il l'a vu.
    Seen,
    /// Il l'a entendu.
    Heard,
    /// Quelqu'un le lui a dit (nom, vide s'il est inconnu).
    Told(String),
}

/// Un fait connu d'un habitant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Known {
    /// Numéro du fait dans la chronique.
    pub fact: u64,
    /// D'où il le tient.
    pub via: Via,
    /// Sait-il qui l'a fait ?
    pub knows_who: bool,
    /// 0 à 1.
    pub certainty: f32,
    /// Appris à (heure de jeu depuis le jour 0).
    pub at: f64,
}

/// Quelqu'un aperçu ou un bruit entendu, par les sens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sighting {
    /// Qui, si c'est quelqu'un.
    #[serde(default)]
    pub who: Option<EntityId>,
    /// Son nom, ou le genre du bruit.
    pub name: String,
    /// Bruit et non personne.
    #[serde(default)]
    pub heard: bool,
    /// Où (« à la bijouterie »), vide si c'est nulle part.
    #[serde(default)]
    pub place: String,
    /// Heure de jeu depuis le jour 0.
    pub at: f64,
}

/// Mémoire durable d'un habitant.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LifeMemory {
    /// Faits connus.
    pub known: Vec<Known>,
    /// Gens et bruits remarqués.
    pub sightings: Vec<Sighting>,
}

impl GameComponent for LifeMemory {
    const NAME: &'static str = "LifeMemory";
}

impl LifeMemory {
    /// Ce qu'il sait d'un fait.
    #[must_use]
    pub fn about(&self, fact: u64) -> Option<&Known> {
        self.known.iter().find(|k| k.fact == fact)
    }

    /// Retient quelqu'un ou un bruit ; le même dans l'heure n'est compté qu'une fois.
    pub fn notice(&mut self, s: Sighting) {
        if let Some(old) = self
            .sightings
            .iter_mut()
            .find(|o| o.name == s.name && o.who == s.who && o.place == s.place && s.at - o.at < 1.0)
        {
            old.at = s.at;
            return;
        }
        self.sightings.push(s);
        if self.sightings.len() > MAX_SIGHTINGS {
            self.sightings.remove(0);
        }
    }
}

/// Effet d'un acte sur l'opinion qu'on a de son auteur.
pub(super) fn regard(kind: EventKind) -> f32 {
    match kind {
        EventKind::Theft => -35.0,
        EventKind::Assault => -45.0,
        EventKind::Murder => -80.0,
        EventKind::Help => 30.0,
        EventKind::Gift => 20.0,
        _ => 0.0,
    }
}

/// Gravité habituelle d'un genre de fait.
pub(super) fn usual_gravity(kind: EventKind) -> f32 {
    match kind {
        EventKind::Theft => 5.0,
        EventKind::Assault => 6.0,
        EventKind::Murder => 10.0,
        EventKind::Death | EventKind::Fire => 8.0,
        EventKind::Help => 4.0,
        EventKind::Gift | EventKind::Other => 3.0,
        EventKind::Outage => 2.0,
    }
}

/// Un habitant apprend un fait : souvenir, opinion, deuil. `true` s'il apprend quelque chose.
pub(super) fn absorb(
    me: EntityId,
    life: &mut Resident,
    memory: &mut LifeMemory,
    relations: &mut Relationships,
    fact: &Fact,
    news: Known,
) -> bool {
    let named_before = match memory.known.iter_mut().find(|k| k.fact == fact.id) {
        Some(k) if k.knows_who || !news.knows_who => return false,
        Some(k) => {
            // Il savait, sauf qui : ce qu'il a vécu lui-même reste à lui.
            k.knows_who = true;
            k.at = news.at;
            if k.via != Via::Lived {
                k.via = news.via;
            }
            k.certainty = k.certainty.max(news.certainty);
            true
        }
        None => {
            if memory.known.len() >= MAX_KNOWN {
                // Le vécu reste ; pour le reste, le plus ancien laisse sa place. Une rumeur plus
                // vieille que tout le reste n'entre pas : répétée, elle pèserait chaque fois sur
                // l'opinion comme une nouvelle.
                let rank = |k: &Known| (k.via == Via::Lived, k.fact);
                let oldest = memory.known.iter().enumerate().min_by_key(|(_, k)| rank(k));
                if let Some((i, old)) = oldest {
                    if rank(&news) < rank(old) {
                        return false;
                    }
                    memory.known.remove(i);
                }
            }
            memory.known.push(news.clone());
            false
        }
    };
    if news.knows_who
        && let Some(who) = fact.who
        && who != me
    {
        let close = fact.victim.is_some_and(|v| life.is_kin(v));
        let weight = if fact.victim == Some(me) {
            1.5
        } else if close {
            1.25
        } else {
            1.0
        };
        let change = regard(fact.kind) * news.certainty * weight;
        if change != 0.0 {
            let r = relations.with.entry(who.0).or_default();
            r.friendship = (r.friendship + change).clamp(-100.0, 100.0);
        }
    }
    if !named_before
        && matches!(fact.kind, EventKind::Death | EventKind::Murder)
        && let Some(v) = fact.victim
    {
        let days = if life.is_kin(v) {
            3.0
        } else if life.friends.contains(&v) {
            1.0
        } else {
            0.0
        };
        life.grief_until = life.grief_until.max(news.at + days * 24.0);
    }
    true
}

/// Heure de jeu depuis le jour 0.
#[must_use]
pub(super) fn game_hours(c: &DayCycle) -> f64 {
    f64::from(c.day) * 24.0 + f64::from(c.hour())
}

pub(super) fn clock(world: &mut World) -> DayCycle {
    let mut q = world.query::<&DayCycle>();
    q.iter(world).next().cloned().unwrap_or_else(|| DayCycle {
        time: 600.0,
        ..DayCycle::default()
    })
}

/// Position d'une entité (2D : z = 0).
pub(super) fn position_of(world: &World, e: bevy_ecs::entity::Entity) -> Option<Vec3> {
    world
        .get::<Transform3d>(e)
        .map(|t| t.translation)
        .or_else(|| world.get::<Transform>(e).map(|t| t.translation.extend(0.0)))
}

/// Nom d'une personne : joueur, sinon nom de l'entité.
pub(super) fn name_of(world: &mut World, id: EntityId) -> String {
    let Some(e) = crate::find_entity(world, id) else {
        return String::new();
    };
    world
        .get::<Player>(e)
        .map(|p| p.name.clone())
        .filter(|n| !n.is_empty())
        .or_else(|| world.get::<Name>(e).map(|n| n.0.clone()))
        .unwrap_or_default()
}

/// Lieu de vie le plus proche, à moins de `range` mètres.
pub(super) fn place_near(world: &mut World, p: Vec3, range: f32) -> Option<(EntityId, String)> {
    let mut q = world.query::<(
        &EntityId,
        &LifePlace,
        Option<&Transform3d>,
        Option<&Transform>,
    )>();
    q.iter(world)
        .filter_map(|(id, l, d, f)| {
            let at = d
                .map(|t| t.translation)
                .or_else(|| f.map(|t| t.translation.extend(0.0)))?;
            Some((at.distance(p), *id, l))
        })
        .filter(|(d, _, _)| *d <= range)
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
        .map(|(_, id, l)| (id, l.name.clone()))
}

/// Un acte ou un évènement à signaler à la ville.
#[derive(Debug, Clone, PartialEq)]
pub struct Happening {
    /// Genre.
    pub kind: EventKind,
    /// Auteur.
    pub who: Option<EntityId>,
    /// Victime ou bénéficiaire.
    pub victim: Option<EntityId>,
    /// Objet, ou phrase pour `other`.
    pub what: String,
    /// Où ; par défaut près de l'auteur, sinon de la victime.
    pub position: Option<Vec3>,
    /// Gravité (1 à 10) ; par défaut selon le genre.
    pub gravity: Option<f32>,
    /// Personne ne l'a vu (la victime le sait quand même).
    pub secret: bool,
}

impl Happening {
    /// Évènement sans détail.
    #[must_use]
    pub fn new(kind: EventKind) -> Self {
        Self {
            kind,
            who: None,
            victim: None,
            what: String::new(),
            position: None,
            gravity: None,
            secret: false,
        }
    }
}

/// Résultat d'un signalement.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Reported {
    /// Numéro du fait.
    pub fact: u64,
    /// Habitants qui l'ont vu.
    pub witnesses: Vec<EntityId>,
}

/// Inscrit ce qui vient de se passer dans la chronique, et dans la mémoire de ceux qui l'ont
/// vu (regard et obstacles de la phase 138) ou subi.
///
/// # Errors
/// Personne ou position introuvable.
pub fn report(tx: &mut Tx<'_>, h: &Happening) -> GameResult<Reported> {
    for id in [h.who, h.victim].into_iter().flatten() {
        tx.check(id)?;
    }
    let world = tx.world_mut();
    let author = h.who.and_then(|w| crate::find_entity(world, w));
    let target = h.victim.and_then(|v| crate::find_entity(world, v));
    let position = h
        .position
        .or_else(|| author.and_then(|e| position_of(world, e)))
        .or_else(|| target.and_then(|e| position_of(world, e)))
        .ok_or_else(|| {
            crate::GameplayError::arg("x", "une position (x, z), ou un auteur qui en a une")
        })?;
    let at = game_hours(&clock(world));
    let place = place_near(world, position, 8.0);
    let (who_name, victim_name) = (
        h.who.map(|w| name_of(world, w)).unwrap_or_default(),
        h.victim.map(|v| name_of(world, v)).unwrap_or_default(),
    );
    let mut fact = Fact {
        id: 0,
        kind: h.kind,
        who: h.who,
        who_name,
        victim: h.victim,
        victim_name,
        what: h.what.clone(),
        position,
        place: place.as_ref().map(|p| p.0),
        place_name: place.map(|p| p.1).unwrap_or_default(),
        gravity: h.gravity.unwrap_or(usual_gravity(h.kind)).clamp(1.0, 10.0),
        at,
    };
    // Qui l'a vu ?
    let mut near: Vec<(EntityId, bevy_ecs::entity::Entity, bool)> = Vec::new();
    if !h.secret {
        let mut q = world.query::<(
            &EntityId,
            bevy_ecs::entity::Entity,
            &Resident,
            Option<&Transform3d>,
            Option<&Transform>,
        )>();
        for (id, e, r, d, f) in q.iter(world) {
            let p = d
                .map(|t| t.translation)
                .or_else(|| f.map(|t| t.translation.extend(0.0)));
            if !r.dead
                && Some(*id) != h.who
                && Some(*id) != h.victim
                && p.is_some_and(|p| p.distance(position) <= WITNESS_RANGE)
            {
                near.push((*id, e, r.doing == Doing::Sleep));
            }
        }
        near.sort_unstable_by_key(|n| n.0);
    }
    let sees = |world: &World, watcher, whom: Option<bevy_ecs::entity::Entity>| {
        let (Some(eye), Some(body)) = (
            Body::of(world, watcher),
            whom.and_then(|w| Body::of(world, w)),
        ) else {
            return false;
        };
        let sight = world
            .get::<Senses>(watcher)
            .map_or_else(Sight::default, |s| s.sight);
        look(world, &sight, &eye, &body).visible > 0.0
    };
    let mut witnesses: Vec<(EntityId, bool)> = Vec::new();
    for (id, e, asleep) in near {
        if asleep {
            continue;
        }
        let who = sees(world, e, author);
        let open = author.is_none()
            && target.is_none()
            && world
                .get::<Transform3d>(e)
                .is_none_or(|t| t.translation.distance(position) <= 25.0);
        if who || sees(world, e, target) || open {
            witnesses.push((id, who));
        }
    }
    let victim_saw = match (target, h.kind) {
        // On voit qui frappe, qui aide et qui offre ; un voleur, seulement si on le regarde.
        (Some(v), EventKind::Theft) => !h.secret && sees(world, v, author),
        (Some(_), _) => true,
        _ => false,
    };
    if matches!(h.kind, EventKind::Assault | EventKind::Murder) && !h.secret {
        let flat = target
            .or(author)
            .is_some_and(|e| world.get::<Transform3d>(e).is_none());
        world
            .get_resource_or_insert_with(Noises::default)
            .push(Noise {
                position,
                loudness: CRY_DB,
                kind: "cry".into(),
                source: h.victim,
                flat,
            });
    }
    let town_id = tx.singleton::<Town>();
    let mut town = tx.get::<Town>(town_id)?.unwrap_or_default();
    town.last_id += 1;
    fact.id = town.last_id;
    town.facts.push(fact.clone());
    if town.facts.len() > MAX_FACTS {
        town.facts.remove(0);
    }
    tx.set(town_id, town)?;
    if let Some(v) = h.victim
        && matches!(h.kind, EventKind::Death | EventKind::Murder)
        && let Some(mut r) = tx.get::<Resident>(v)?
    {
        r.dead = true;
        tx.set(v, r)?;
    } else if let Some(v) = h.victim {
        teach(tx, v, &fact, Via::Lived, victim_saw && h.who.is_some())?;
    }
    if let Some(w) = h.who {
        teach(tx, w, &fact, Via::Lived, true)?;
    }
    for (id, who) in &witnesses {
        teach(tx, *id, &fact, Via::Seen, *who)?;
    }
    let ids: Vec<EntityId> = witnesses.iter().map(|w| w.0).collect();
    tx.emit(
        "lives_fact",
        json!({ "fact": fact.id, "kind": fact.kind, "who": fact.who, "victim": fact.victim,
            "what": fact.what, "place": fact.place_name, "witnesses": ids }),
    );
    Ok(Reported {
        fact: fact.id,
        witnesses: ids,
    })
}

/// Fait apprendre un fait à une personne (sans effet si elle n'est pas un habitant).
pub(super) fn teach(
    tx: &mut Tx<'_>,
    id: EntityId,
    fact: &Fact,
    via: Via,
    knows_who: bool,
) -> GameResult<bool> {
    let Some(mut life) = tx.get::<Resident>(id)? else {
        return Ok(false);
    };
    let mut memory = tx.get::<LifeMemory>(id)?.unwrap_or_default();
    let mut relations = tx.get::<Relationships>(id)?.unwrap_or_default();
    let day = tx.singleton::<DayCycle>();
    let now = game_hours(&tx.get::<DayCycle>(day)?.unwrap_or_default());
    let certainty = match via {
        Via::Told(_) => TOLD_CERTAINTY,
        Via::Heard => 0.8,
        _ => 1.0,
    };
    // Un témoin va prévenir la victime qui ignore le coupable.
    if via == Via::Seen
        && knows_who
        && let Some(v) = fact.victim
        && v != id
        && matches!(fact.kind, EventKind::Theft)
    {
        life.errand = Some(v);
    }
    let learned = absorb(
        id,
        &mut life,
        &mut memory,
        &mut relations,
        fact,
        Known {
            fact: fact.id,
            via,
            knows_who,
            certainty,
            at: now,
        },
    );
    if learned {
        tx.set(id, life)?;
        tx.set(id, memory)?;
        tx.set(id, relations)?;
    }
    Ok(learned)
}

/// Souvenirs qu'un habitant peut raconter à `listener`, le plus marquant d'abord : ce qu'il
/// a vécu ou appris, puis les gens et les bruits qu'il a remarqués.
#[must_use]
pub fn recollections(
    world: &mut World,
    npc: EntityId,
    listener: Option<EntityId>,
) -> Vec<Recollection> {
    let now = game_hours(&clock(world));
    let listener_name = listener.map(|l| name_of(world, l)).unwrap_or_default();
    let Some(e) = crate::find_entity(world, npc) else {
        return Vec::new();
    };
    let (Some(life), Some(memory)) = (
        world.get::<Resident>(e).cloned(),
        world.get::<LifeMemory>(e).cloned(),
    ) else {
        return Vec::new();
    };
    let mut q = world.query::<&Town>();
    let Some(town) = q.iter(world).next() else {
        return Vec::new();
    };
    let days_ago = |at: f64| ((now / 24.0).floor() - (at / 24.0).floor()).max(0.0) as u32;
    let hour = |at: f64| at.rem_euclid(24.0) as u32;
    // Un joueur revenu après un redémarrage a un autre numéro : on le reconnaît à son nom.
    let person = |id: Option<EntityId>, name: &str| match id {
        Some(i) if i == npc => Who::Me,
        Some(i) if Some(i) == listener => Who::You,
        None if !name.is_empty() && name == listener_name => Who::You,
        _ if !name.is_empty() => Who::Named(name.to_owned()),
        _ => Who::Unknown,
    };
    let mut told: Vec<(f64, Recollection)> = Vec::new();
    for k in &memory.known {
        let Some(f) = town.fact(k.fact) else {
            continue;
        };
        // On ne se vante pas d'un crime.
        if f.who == Some(npc) && regard(f.kind) < 0.0 {
            continue;
        }
        let mine = f.victim == Some(npc) || (f.kind == EventKind::Fire && k.via == Via::Lived);
        let close = f.victim.is_some_and(|v| life.is_kin(v));
        let age = ((now - f.at) / 24.0).max(0.0);
        let weight = f64::from(f.gravity * k.certainty) / (1.0 + age * 0.5)
            + if mine { 6.0 } else { 0.0 }
            + if close { 3.0 } else { 0.0 };
        let who = if k.knows_who {
            person(f.who, &f.who_name)
        } else {
            Who::Unknown
        };
        let victim = if mine {
            Who::Me
        } else {
            person(f.victim, &f.victim_name)
        };
        let lost_home = f.kind == EventKind::Fire && mine;
        told.push((
            weight,
            Recollection {
                kind: f.kind,
                days_ago: days_ago(f.at),
                hour: hour(f.at),
                who,
                victim,
                what: f.what.clone(),
                place: if lost_home {
                    String::new()
                } else {
                    at_place(&f.place_name)
                },
                source: match &k.via {
                    Via::Lived => Source::Lived,
                    Via::Seen => Source::Seen,
                    Via::Heard => Source::Heard,
                    Via::Told(n) => Source::Told(n.clone()),
                },
            },
        ));
    }
    told.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut out: Vec<Recollection> = told.into_iter().map(|t| t.1).collect();
    for s in memory.sightings.iter().rev() {
        let what = if s.heard {
            format!("j'ai entendu {}", noise_words(&s.name))
        } else if s.who.is_some() && s.who == listener {
            "je t'ai vu".to_owned()
        } else {
            format!("j'ai vu {}", s.name)
        };
        let day = days_ago(s.at);
        if out
            .iter()
            .any(|r| r.what == what && r.place == s.place && r.days_ago == day)
        {
            continue;
        }
        out.push(Recollection {
            kind: EventKind::Other,
            days_ago: day,
            hour: hour(s.at),
            who: Who::Unknown,
            victim: Who::Unknown,
            what,
            place: s.place.clone(),
            source: Source::Lived,
        });
    }
    out
}

fn noise_words(kind: &str) -> &'static str {
    match kind {
        "shot" => "un coup de feu",
        "cry" => "un cri",
        "impact" => "un choc",
        "break" => "quelque chose qui casse",
        _ => "un bruit",
    }
}

/// Ce que la mini IA de dialogue doit savoir avant de répondre : souvenirs, et humeur envers
/// celui qui parle.
#[must_use]
pub fn conversation(
    world: &mut World,
    npc: EntityId,
    listener: EntityId,
) -> se_brain::talk::ecs::TalkContext {
    let memories = recollections(world, npc, Some(listener));
    let friendship = crate::find_entity(world, npc)
        .and_then(|e| world.get::<Relationships>(e))
        .and_then(|r| r.with.get(&listener.0))
        .map(|r| r.friendship);
    // Pas encore d'opinion : ce qu'il sait de lui en tient lieu.
    let opinion = friendship.unwrap_or_else(|| {
        memories
            .iter()
            .filter(|m| m.who == Who::You)
            .map(|m| regard(m.kind))
            .sum()
    });
    se_brain::talk::ecs::TalkContext {
        memories,
        attitude: (opinion <= -30.0).then(|| "méfiant".to_owned()),
    }
}
