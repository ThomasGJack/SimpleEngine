//! Fonctions `lives.*` (Luau) et outils `lives_*` (MCP) : créer une ville ou un habitant,
//! signaler ce qui se passe, lire une vie.

use std::collections::BTreeMap;

use glam::Vec3;
use se_brain::talk::ecs::TalkNpc;
use se_brain::talk::recall::{EVENT_KINDS, EventKind};
use se_brain::talk::world::Persona;
use se_command::EntityId;
use se_ecs::{Name, Transform, Transform3d};
use se_senses::Senses;
use serde_json::{Value, json};

use super::memory::{
    Fact, LifeMemory, Via, clock, game_hours, name_of, position_of, recollections, report, teach,
};
use super::system::{AlertDef, LivesStats, clear_alert, raise_alert};
use super::town::{Part, TownOptions, plan_town};
use super::{
    AlertKind, Happening, Kin, LifePlace, PlaceKind, PlaceState, RESIDENT_BRAIN, Resident, Town,
};
use crate::life::Relationships;
use crate::npc::{Director, brain_npc};
use crate::service::{Args, ServiceDef, opt, req};
use crate::survival::DayCycle;
use crate::tx::{Tx, staged};
use crate::{GameResult, GameplayError, service};

/// Habitants créés au plus en un appel.
const TOWN_MAX: u64 = 5000;
/// Lignes rendues au plus par les listes.
const LIST_MAX: u64 = 200;

/// Tous les services de l'espace `lives`.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "lives",
            "town",
            Write,
            "Crée une ville vivante : maisons, commerces, école, places, refuge, et des familles qui y habitent, y travaillent et se connaissent (5000 habitants au plus). Même graine, même ville.",
            [
                opt("residents", "integer", "habitants (défaut 40)"),
                opt("x", "number", "centre X"),
                opt("y", "number", "hauteur du sol"),
                opt("z", "number", "centre Z"),
                opt("seed", "integer", "graine (défaut 1)"),
                opt("name", "string", "nom de la ville"),
                opt("buildings", "boolean", "murs et modèles 3D (défaut vrai)"),
                opt(
                    "ground",
                    "boolean",
                    "dalle de sol sous la ville (défaut vrai)"
                )
            ],
            s_town
        ),
        service!(
            "lives",
            "place",
            Write,
            "Fait d'une entité un lieu de vie, ou en crée un à (x, y, z) : `home`, `work`, `leisure` ou `shelter`.",
            [
                req("kind", "string", "home, work, leisure ou shelter"),
                req(
                    "name",
                    "string",
                    "nom avec son article, ex. « la bijouterie »"
                ),
                opt("entity", "integer", "ID d'une entité existante"),
                opt("x", "number", "position X"),
                opt("y", "number", "position Y"),
                opt("z", "number", "position Z"),
                opt("capacity", "integer", "lits ou postes (défaut 4)"),
                opt("job", "string", "métier exercé ici"),
                opt(
                    "open",
                    "number",
                    "heure d'ouverture (défaut 8 au travail, 0 ailleurs)"
                ),
                opt(
                    "close",
                    "number",
                    "heure de fermeture (défaut 18 au travail, 24 ailleurs)"
                ),
                opt("covered", "boolean", "à l'abri de la pluie (défaut vrai)")
            ],
            s_place
        ),
        service!(
            "lives",
            "settle",
            Write,
            "Fait d'une entité un habitant (sens, mémoire, relations, dialogue, cerveau `habitant`), ou change son logement, son travail ou son métier.",
            [
                req("entity", "integer", "ID"),
                opt("home", "integer", "ID du logement"),
                opt("work", "integer", "ID du lieu de travail"),
                opt(
                    "job",
                    "string",
                    "métier (défaut : celui du lieu de travail)"
                ),
                opt("brain", "string", "cerveau (défaut `habitant`)")
            ],
            s_settle
        ),
        service!(
            "lives",
            "tie",
            Write,
            "Relie deux habitants, dans les deux sens : `b` est l'ami, le conjoint, l'enfant, le parent ou la fratrie de `a`.",
            [
                req("a", "integer", "habitant"),
                req("b", "integer", "l'autre"),
                req("tie", "string", "ami, conjoint, enfant, parent ou fratrie")
            ],
            s_tie
        ),
        service!(
            "lives",
            "report",
            Write,
            "Signale ce qui vient de se passer (vol, aide, cadeau, mort…). Les habitants qui le voient s'en souviennent, en parlent autour d'eux et changent d'avis sur l'auteur.",
            [
                req(
                    "kind",
                    "string",
                    "theft, assault, murder, death, help, gift, fire, outage ou other"
                ),
                opt("who", "integer", "ID de l'auteur"),
                opt("victim", "integer", "ID de la victime ou du bénéficiaire"),
                opt(
                    "what",
                    "string",
                    "objet, ex. « un collier » ; pour other, la phrase"
                ),
                opt("x", "number", "position X (défaut : celle de l'auteur)"),
                opt("y", "number", "position Y"),
                opt("z", "number", "position Z"),
                opt("gravity", "number", "gravité de 1 à 10"),
                opt("secret", "boolean", "personne ne l'a vu (défaut faux)")
            ],
            s_report
        ),
        service!(
            "lives",
            "tell",
            Write,
            "Fait raconter un fait à un habitant par un autre (ou par un joueur).",
            [
                req("to", "integer", "ID de celui qui écoute"),
                req("fact", "integer", "numéro du fait"),
                opt("from", "integer", "ID de celui qui raconte")
            ],
            s_tell
        ),
        service!(
            "lives",
            "alert",
            Write,
            "Déclenche un incendie (`fire` : les habitants fuient, les lieux touchés brûlent) ou une panne (`outage` : les lieux touchés ferment).",
            [
                req("kind", "string", "fire ou outage"),
                opt("place", "integer", "ID d'un lieu touché (sinon x, y, z)"),
                opt("x", "number", "position X"),
                opt("y", "number", "position Y"),
                opt("z", "number", "position Z"),
                opt("radius", "number", "rayon en mètres (défaut 8)"),
                opt(
                    "hours",
                    "number",
                    "durée en heures de jeu (défaut : jusqu'à lives.end_alert)"
                )
            ],
            s_alert
        ),
        service!(
            "lives",
            "end_alert",
            Write,
            "Termine une alerte : le feu s'éteint et ceux qui ont perdu leur toit se relogent, ou le courant revient.",
            [req("alert", "integer", "numéro de l'alerte")],
            s_end_alert
        ),
        service!(
            "lives",
            "repair",
            Write,
            "Répare un lieu détruit : il rouvre.",
            [req("place", "integer", "ID du lieu")],
            s_repair
        ),
        service!(
            "lives",
            "status",
            Read,
            "Vie d'un habitant : logement, travail, proches, besoins, activité, opinions et souvenirs en clair.",
            [req("entity", "integer", "ID")],
            s_status
        ),
        service!(
            "lives",
            "overview",
            Read,
            "Vue d'ensemble : habitants par activité, sans-abri, lieux par état, alertes, derniers faits, activité du moteur.",
            [],
            s_overview
        ),
        service!(
            "lives",
            "facts",
            Read,
            "Chronique de la ville, du plus récent au plus ancien, avec le nombre d'habitants au courant.",
            [
                opt("kind", "string", "seulement ce genre de fait"),
                opt("limit", "integer", "nombre de faits (défaut 20)")
            ],
            s_facts
        ),
        service!(
            "lives",
            "who_knows",
            Read,
            "Qui est au courant d'un fait, d'où il le tient, et quelle part du voisinage.",
            [
                req("fact", "integer", "numéro du fait"),
                opt(
                    "radius",
                    "number",
                    "rayon du voisinage, en mètres (défaut 40)"
                ),
                opt("limit", "integer", "habitants listés (défaut 50)")
            ],
            s_who_knows
        ),
        service!(
            "lives",
            "reputation",
            Read,
            "Ce que la ville pense de quelqu'un : moyenne de -100 à 100, et combien l'apprécient ou s'en méfient.",
            [req("entity", "integer", "ID")],
            s_reputation
        ),
        service!(
            "lives",
            "recall",
            Read,
            "Phrases exactes qu'un habitant peut raconter à quelqu'un, la plus marquante d'abord.",
            [
                req("entity", "integer", "ID"),
                opt("listener", "integer", "ID de celui qui écoute"),
                opt("limit", "integer", "nombre de phrases (défaut 5)")
            ],
            s_recall
        ),
    ]
}

fn one_of<T: serde::de::DeserializeOwned>(a: &Args<'_>, name: &str, all: &str) -> GameResult<T> {
    a.parse::<T>(name, all)
}

fn event_kind(text: &str) -> GameResult<EventKind> {
    EventKind::parse(text).ok_or_else(|| {
        let names: Vec<String> = EVENT_KINDS.iter().map(|k| k.name().to_owned()).collect();
        GameplayError::unknown("genre de fait", text, names.iter())
    })
}

/// Position donnée par `x`, `y`, `z`, si l'une au moins est présente.
fn position(a: &Args<'_>) -> GameResult<Option<Vec3>> {
    if ["x", "y", "z"].iter().all(|k| a.value(k).is_none()) {
        return Ok(None);
    }
    let get = |k| a.f64_or(k, 0.0).map(|v| v as f32);
    let p = Vec3::new(get("x")?, get("y")?, get("z")?);
    if p.is_finite() {
        Ok(Some(p))
    } else {
        Err(GameplayError::arg("x", "des nombres finis"))
    }
}

fn s_town(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let residents = a.u64_or("residents", 40)?;
    if residents == 0 || residents > TOWN_MAX {
        return Err(GameplayError::arg(
            "residents",
            &format!("un nombre de 1 à {TOWN_MAX}"),
        ));
    }
    let options = TownOptions {
        residents: residents as u32,
        center: position(a)?.unwrap_or_default(),
        seed: a.u64_or("seed", 1)?,
        buildings: a.bool_or("buildings", true)?,
        ground: a.bool_or("ground", true)?,
        name: a.opt_str("name")?.unwrap_or("Valbrume").to_owned(),
    };
    let mut plan = plan_town(&options);
    tx.singleton::<DayCycle>();
    tx.singleton::<Director>();
    let town_id = tx.singleton::<Town>();
    let mut town = tx.get::<Town>(town_id)?.unwrap_or_default();
    if town.name.is_empty() {
        town.name.clone_from(&options.name);
        tx.set(town_id, town)?;
    }
    let ids: Vec<EntityId> = plan.parts.iter().map(|_| tx.reserve()).collect();
    plan.link(&ids);
    let mut brains: BTreeMap<&str, crate::npc::Npc> = BTreeMap::new();
    let mut places: BTreeMap<&str, u32> = BTreeMap::new();
    let (first_place, first_resident) = (ids[0], ids[plan.places]);
    for (id, part) in ids.iter().zip(plan.parts) {
        let components = match part {
            Part::Wall(name, at, model, collider) => {
                vec![staged(name), staged(at), staged(model), staged(collider)]
            }
            Part::Place(name, at, place) => {
                *places.entry(kind_name(place.kind)).or_default() += 1;
                vec![staged(name), staged(at), staged(place)]
            }
            Part::Person(p) => {
                let npc = match brains.get(p.brain) {
                    Some(n) => n.clone(),
                    None => {
                        let n = brain_npc(tx, p.brain)?;
                        brains.insert(p.brain, n.clone());
                        n
                    }
                };
                let mut c = vec![
                    staged(p.name),
                    staged(p.at),
                    staged(npc),
                    staged(p.life),
                    staged(p.memory),
                    staged(p.relations),
                    staged(p.senses),
                    staged(p.talk),
                ];
                if let Some(m) = p.model {
                    c.push(staged(m));
                }
                c
            }
        };
        tx.create_as(*id, components);
    }
    Ok(json!({
        "town": town_id, "residents": plan.people, "places": places,
        "first_place": first_place, "first_resident": first_resident, "side": plan.side,
    }))
}

fn kind_name(k: PlaceKind) -> &'static str {
    match k {
        PlaceKind::Home => "home",
        PlaceKind::Work => "work",
        PlaceKind::Leisure => "leisure",
        PlaceKind::Shelter => "shelter",
    }
}

fn s_place(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind: PlaceKind = one_of(a, "kind", "home, work, leisure ou shelter")?;
    let name = a.str("name")?.trim().to_owned();
    if name.is_empty() {
        return Err(GameplayError::arg(
            "name",
            "un nom avec son article, ex. « la bijouterie »",
        ));
    }
    let (open, close) = if kind == PlaceKind::Work {
        (8.0, 18.0)
    } else {
        (0.0, 24.0)
    };
    let hours = [
        a.f64_or("open", open)? as f32,
        a.f64_or("close", close)? as f32,
    ];
    if hours.iter().any(|h| !(0.0..=24.0).contains(h)) {
        return Err(GameplayError::arg("open", "des heures entre 0 et 24"));
    }
    let place = LifePlace {
        kind,
        name: name.clone(),
        capacity: a.u64_or("capacity", 4)?.min(100_000) as u32,
        job: a.opt_str("job")?.unwrap_or_default().to_owned(),
        open: hours,
        covered: a.bool_or("covered", true)?,
        ..LifePlace::default()
    };
    let at = position(a)?.map(|p| Transform3d {
        translation: p,
        ..Transform3d::default()
    });
    let id = match a.opt_id("entity")? {
        Some(id) => {
            tx.check(id)?;
            if let Some(at) = at {
                tx.set(id, at)?;
            } else if tx.get::<Transform3d>(id)?.is_none() && tx.get::<Transform>(id)?.is_none() {
                return Err(GameplayError::arg(
                    "x",
                    "une position, car l'entité n'en a pas",
                ));
            }
            tx.set(id, place)?;
            id
        }
        None => {
            let at = at.ok_or_else(|| {
                GameplayError::arg(
                    "x",
                    "une position (x, z), ou `entity` pour une entité placée",
                )
            })?;
            tx.create(vec![staged(Name(name)), staged(at), staged(place)])
        }
    };
    tx.singleton::<Town>();
    Ok(json!({ "place": id, "kind": kind_name(kind) }))
}

/// Lieu existant du bon genre.
fn place_arg(tx: &mut Tx<'_>, id: EntityId, kind: PlaceKind) -> GameResult<LifePlace> {
    let place = tx.require::<LifePlace>(id, "lives.place")?;
    if place.kind == kind {
        Ok(place)
    } else {
        Err(GameplayError::refused(format!(
            "« {} » est un lieu de genre {}, pas {}",
            place.name,
            kind_name(place.kind),
            kind_name(kind)
        )))
    }
}

fn s_settle(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    if tx.get::<Transform3d>(id)?.is_none() && tx.get::<Transform>(id)?.is_none() {
        return Err(GameplayError::refused(format!(
            "l'entité {id} n'a pas de position : ajoutez-lui Transform3d (ou Transform en 2D)"
        )));
    }
    let new = tx.get::<Resident>(id)?.is_none();
    let mut life = tx.get::<Resident>(id)?.unwrap_or_default();
    if let Some(h) = a.opt_id("home")? {
        place_arg(tx, h, PlaceKind::Home)?;
        life.home = Some(h);
    }
    if let Some(w) = a.opt_id("work")? {
        life.job = place_arg(tx, w, PlaceKind::Work)?.job;
        life.work = Some(w);
    }
    if let Some(job) = a.opt_str("job")? {
        job.clone_into(&mut life.job);
    }
    let brain = a.opt_str("brain")?;
    if brain.is_some() || tx.get::<crate::npc::Npc>(id)?.is_none() {
        let npc = brain_npc(tx, brain.unwrap_or(RESIDENT_BRAIN))?;
        tx.set(id, npc)?;
    }
    tx.singleton::<DayCycle>();
    tx.singleton::<Director>();
    let town_id = tx.singleton::<Town>();
    let town = tx.get::<Town>(town_id)?.unwrap_or_default();
    if new {
        if tx.get::<LifeMemory>(id)?.is_none() {
            tx.set(id, LifeMemory::default())?;
        }
        if tx.get::<Relationships>(id)?.is_none() {
            tx.set(id, Relationships::default())?;
        }
        if tx.get::<Senses>(id)?.is_none() {
            tx.set(id, Senses::default())?;
        }
    }
    let name = tx.get::<Name>(id)?.map(|n| n.0).unwrap_or_default();
    match tx.get::<TalkNpc>(id)? {
        None => {
            let talk = TalkNpc {
                model: super::town::TALK_MODEL.into(),
                persona: Persona {
                    name,
                    role: life.job.clone(),
                    home: town.name,
                    max_tokens: 60,
                    ..Persona::default()
                },
                written: Vec::new(),
            };
            tx.set(id, talk)?;
        }
        Some(mut t) if !life.job.is_empty() && t.persona.role != life.job => {
            t.persona.role.clone_from(&life.job);
            tx.set(id, t)?;
        }
        Some(_) => {}
    }
    let out = json!({ "resident": id, "home": life.home, "work": life.work, "job": life.job });
    tx.set(id, life)?;
    Ok(out)
}

fn s_tie(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let (x, y) = (a.id("a")?, a.id("b")?);
    if x == y {
        return Err(GameplayError::arg("b", "un autre habitant que `a`"));
    }
    let tie = a.str("tie")?;
    let back = match tie {
        "ami" | "conjoint" | "fratrie" => tie,
        "enfant" => "parent",
        "parent" => "enfant",
        other => {
            let known = ["ami", "conjoint", "enfant", "parent", "fratrie"].map(str::to_owned);
            return Err(GameplayError::unknown("lien", other, known.iter()));
        }
    };
    for (me, other, tie) in [(x, y, tie), (y, x, back)] {
        let mut life = tx.require::<Resident>(me, "lives.settle")?;
        let floor = if tie == "ami" {
            if !life.friends.contains(&other) {
                life.friends.push(other);
            }
            40.0
        } else {
            life.family.retain(|k| k.who != other);
            life.family.push(Kin {
                who: other,
                tie: tie.to_owned(),
            });
            70.0
        };
        tx.set(me, life)?;
        let mut r = tx.get::<Relationships>(me)?.unwrap_or_default();
        let link = r.with.entry(other.0).or_default();
        link.friendship = link.friendship.max(floor);
        tx.set(me, r)?;
    }
    Ok(json!({ "a": x, "b": y, "tie": tie }))
}

fn s_report(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let done = report(
        tx,
        &Happening {
            kind: event_kind(a.str("kind")?)?,
            who: a.opt_id("who")?,
            victim: a.opt_id("victim")?,
            what: a.opt_str("what")?.unwrap_or_default().trim().to_owned(),
            position: position(a)?,
            gravity: match a.value("gravity") {
                Some(_) => Some(a.f64_or("gravity", 5.0)? as f32),
                None => None,
            },
            secret: a.bool_or("secret", false)?,
        },
    )?;
    Ok(json!({ "fact": done.fact, "witnesses": done.witnesses }))
}

fn known_fact(town: &Town, id: u64) -> GameResult<Fact> {
    town.fact(id).cloned().ok_or_else(|| {
        let known: Vec<String> = town
            .facts
            .iter()
            .rev()
            .take(10)
            .map(|f| f.id.to_string())
            .collect();
        GameplayError::unknown("fait", &id.to_string(), known.iter())
    })
}

fn town_of(tx: &mut Tx<'_>) -> Town {
    let mut q = tx.world_mut().query::<&Town>();
    q.iter(tx.world()).next().cloned().unwrap_or_default()
}

fn s_tell(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let to = a.id("to")?;
    tx.require::<Resident>(to, "lives.settle")?;
    let fact = known_fact(&town_of(tx), a.u64_or("fact", 0)?)?;
    let from = a.opt_id("from")?;
    let mut knows_who = true;
    if let Some(f) = from {
        tx.check(f)?;
        if let Some(m) = tx.get::<LifeMemory>(f)? {
            let Some(k) = m.about(fact.id) else {
                return Err(GameplayError::refused(format!(
                    "l'habitant {f} ne sait rien du fait {}",
                    fact.id
                )));
            };
            knows_who = k.knows_who;
        }
    }
    let teller = from.map(|f| name_of(tx.world_mut(), f)).unwrap_or_default();
    let learned = teach(tx, to, &fact, Via::Told(teller), knows_who)?;
    Ok(json!({ "fact": fact.id, "to": to, "learned": learned }))
}

fn s_alert(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind: AlertKind = one_of(a, "kind", "fire ou outage")?;
    let center = match a.opt_id("place")? {
        Some(id) => {
            tx.require::<LifePlace>(id, "lives.place")?;
            crate::find_entity(tx.world_mut(), id).and_then(|e| position_of(tx.world(), e))
        }
        None => position(a)?,
    };
    let center = center
        .ok_or_else(|| GameplayError::arg("place", "l'ID d'un lieu, ou une position (x, y, z)"))?;
    let radius = a.f64_or("radius", 8.0)? as f32;
    if !(radius > 0.0 && radius <= 10_000.0) {
        return Err(GameplayError::arg("radius", "un rayon entre 0 et 10 000 m"));
    }
    let hours = match a.value("hours") {
        Some(_) => Some(a.f64_or("hours", 1.0)?.max(0.0)),
        None => None,
    };
    let id = raise_alert(
        tx,
        &AlertDef {
            kind,
            position: center,
            radius,
            hours,
        },
    )?;
    let fact = town_of_pending(tx)?
        .alerts
        .iter()
        .find(|x| x.id == id)
        .map(|x| x.fact);
    Ok(json!({ "alert": id, "fact": fact }))
}

fn town_of_pending(tx: &mut Tx<'_>) -> GameResult<Town> {
    let id = tx.singleton::<Town>();
    Ok(tx.get::<Town>(id)?.unwrap_or_default())
}

fn s_end_alert(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.u64_or("alert", 0)?;
    clear_alert(tx, id)?;
    Ok(json!({ "alert": id }))
}

fn s_repair(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("place")?;
    let mut place = tx.require::<LifePlace>(id, "lives.place")?;
    if place.state == PlaceState::Burning {
        return Err(GameplayError::refused(format!(
            "« {} » est encore en feu : terminez d'abord l'alerte (lives.end_alert)",
            place.name
        )));
    }
    place.state = PlaceState::Open;
    let name = place.name.clone();
    tx.set(id, place)?;
    Ok(json!({ "place": id, "name": name }))
}

fn person(tx: &mut Tx<'_>, id: EntityId) -> Value {
    json!({ "id": id, "name": name_of(tx.world_mut(), id) })
}

fn place_json(tx: &mut Tx<'_>, id: Option<EntityId>) -> GameResult<Value> {
    let Some(id) = id else { return Ok(Value::Null) };
    if !tx.exists(id) {
        return Ok(Value::Null);
    }
    Ok(tx.get::<LifePlace>(id)?.map_or(
        Value::Null,
        |p| json!({ "id": id, "name": p.name, "state": p.state }),
    ))
}

fn s_status(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let life = tx.require::<Resident>(id, "lives.settle")?;
    let memory = tx.get::<LifeMemory>(id)?.unwrap_or_default();
    let relations = tx.get::<Relationships>(id)?.unwrap_or_default();
    let now = game_hours(&clock(tx.world_mut()));
    let family: Vec<Value> = life
        .family
        .iter()
        .map(|k| {
            let mut p = person(tx, k.who);
            p["tie"] = json!(k.tie);
            p
        })
        .collect();
    let friends: Vec<Value> = life.friends.iter().map(|f| person(tx, *f)).collect();
    let mut opinions: Vec<(u64, f32)> = relations
        .with
        .iter()
        .map(|(k, r)| (*k, r.friendship))
        .collect();
    opinions.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()).then(a.0.cmp(&b.0)));
    opinions.truncate(10);
    let opinions: Vec<Value> = opinions
        .into_iter()
        .map(|(k, f)| {
            let mut p = person(tx, EntityId(k));
            p["opinion"] = json!(f);
            p
        })
        .collect();
    let told: Vec<String> = recollections(tx.world_mut(), id, None)
        .iter()
        .take(8)
        .map(|r| r.sentence())
        .collect();
    let position = crate::find_entity(tx.world_mut(), id)
        .and_then(|e| position_of(tx.world(), e))
        .map(|p| p.to_array());
    let me = person(tx, id);
    let (home, work, lost) = (
        place_json(tx, life.home)?,
        place_json(tx, life.work)?,
        place_json(tx, life.lost_home)?,
    );
    Ok(json!({
        "id": id, "name": me["name"], "job": life.job, "position": position,
        "home": home, "work": work, "lost_home": lost,
        "family": family, "friends": friends, "needs": life.needs,
        "doing": life.doing, "doing_text": if life.dead { "est mort" } else { life.doing.label() },
        "dead": life.dead, "grieving": life.grief_until > now,
        "opinions": opinions, "memories": told, "known_facts": memory.known,
    }))
}

fn s_overview(tx: &mut Tx<'_>, _: &Args<'_>) -> GameResult<Value> {
    let town = town_of(tx);
    let clock = clock(tx.world_mut());
    let stats = tx.resource::<LivesStats>().cloned().unwrap_or_default();
    let world = tx.world_mut();
    let mut doing: BTreeMap<String, u32> = BTreeMap::new();
    let (mut living, mut dead, mut homeless) = (0u32, 0u32, 0u32);
    let mut q = world.query::<&Resident>();
    for r in q.iter(world) {
        if r.dead {
            dead += 1;
            continue;
        }
        living += 1;
        homeless += u32::from(r.home.is_none());
        let key = serde_json::to_value(r.doing).unwrap_or_default();
        *doing
            .entry(key.as_str().unwrap_or("idle").to_owned())
            .or_default() += 1;
    }
    let mut places: BTreeMap<&str, u32> = BTreeMap::new();
    let mut damaged = Vec::new();
    let mut q = world.query::<(&EntityId, &LifePlace)>();
    for (id, p) in q.iter(world) {
        *places.entry(kind_name(p.kind)).or_default() += 1;
        if p.state != PlaceState::Open || p.dark {
            damaged.push((*id, p.name.clone(), p.state, p.dark));
        }
    }
    damaged.sort_by_key(|d| d.0);
    let damaged: Vec<Value> = damaged
        .into_iter()
        .take(LIST_MAX as usize)
        .map(|(id, name, state, dark)| json!({ "id": id, "name": name, "state": state, "dark": dark }))
        .collect();
    let latest: Vec<Value> = town.facts.iter().rev().take(5).map(fact_json).collect();
    Ok(json!({
        "town": town.name, "day": clock.day, "hour": clock.hour(),
        "residents": living, "dead": dead, "homeless": homeless, "doing": doing,
        "places": places, "damaged": damaged, "alerts": town.alerts,
        "facts": town.facts.len(), "latest": latest, "engine": stats,
    }))
}

fn fact_json(f: &Fact) -> Value {
    json!({
        "fact": f.id, "kind": f.kind, "who": f.who, "who_name": f.who_name,
        "victim": f.victim, "victim_name": f.victim_name, "what": f.what,
        "place": f.place, "place_name": f.place_name, "position": f.position,
        "gravity": f.gravity, "day": (f.at / 24.0).floor(), "hour": f.at.rem_euclid(24.0),
    })
}

fn s_facts(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind = a.opt_str("kind")?.map(event_kind).transpose()?;
    let limit = a.u64_or("limit", 20)?.min(LIST_MAX) as usize;
    let town = town_of(tx);
    let mut known: BTreeMap<u64, u32> = BTreeMap::new();
    let world = tx.world_mut();
    let mut q = world.query::<&LifeMemory>();
    for k in q.iter(world).flat_map(|m| &m.known) {
        *known.entry(k.fact).or_default() += 1;
    }
    let facts: Vec<Value> = town
        .facts
        .iter()
        .rev()
        .filter(|f| kind.is_none_or(|k| f.kind == k))
        .take(limit)
        .map(|f| {
            let mut j = fact_json(f);
            j["known_by"] = json!(known.get(&f.id).copied().unwrap_or(0));
            j
        })
        .collect();
    Ok(json!({ "facts": facts, "total": town.facts.len() }))
}

fn s_who_knows(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let fact = known_fact(&town_of(tx), a.u64_or("fact", 0)?)?;
    let radius = a.f64_or("radius", 40.0)?.max(0.0) as f32;
    let limit = a.u64_or("limit", 50)?.min(LIST_MAX) as usize;
    let world = tx.world_mut();
    // Le voisinage est fait de ceux qui habitent près du lieu du fait.
    let mut q = world.query::<(
        &EntityId,
        &LifePlace,
        Option<&Transform3d>,
        Option<&Transform>,
    )>();
    let near_homes: Vec<EntityId> = q
        .iter(world)
        .filter(|(_, l, d, f)| {
            let at = d
                .map(|t| t.translation)
                .or_else(|| f.map(|t| t.translation.extend(0.0)));
            l.kind == PlaceKind::Home && at.is_some_and(|p| p.distance(fact.position) <= radius)
        })
        .map(|(id, ..)| *id)
        .collect();
    let mut q = world.query::<(&EntityId, &Resident, &LifeMemory, Option<&Name>)>();
    let (mut residents, mut neighbours, mut close) = (0u32, 0u32, 0u32);
    let mut sources: BTreeMap<&str, u32> = BTreeMap::new();
    let mut list = Vec::new();
    for (id, r, m, name) in q.iter(world) {
        if r.dead {
            continue;
        }
        residents += 1;
        let next_door = r.home.is_some_and(|h| near_homes.contains(&h));
        neighbours += u32::from(next_door);
        if let Some(k) = m.about(fact.id) {
            close += u32::from(next_door);
            *sources
                .entry(match k.via {
                    Via::Lived => "lived",
                    Via::Seen => "seen",
                    Via::Heard => "heard",
                    Via::Told(_) => "told",
                })
                .or_default() += 1;
            list.push((
                k.at,
                json!({ "id": id, "name": name.map(|n| &n.0), "via": k.via,
                    "knows_who": k.knows_who, "certainty": k.certainty }),
            ));
        }
    }
    list.sort_by(|a, b| a.0.total_cmp(&b.0));
    let known_by = list.len();
    let list: Vec<Value> = list.into_iter().take(limit).map(|l| l.1).collect();
    Ok(json!({
        "fact": fact_json(&fact), "residents": residents, "known_by": known_by,
        "neighbours": neighbours, "neighbours_aware": close, "sources": sources, "who": list,
    }))
}

fn s_reputation(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    let name = name_of(tx.world_mut(), id);
    let world = tx.world_mut();
    let mut q = world.query::<(&Resident, &Relationships)>();
    let (mut sum, mut n, mut like, mut wary) = (0.0f64, 0u32, 0u32, 0u32);
    for (_, r) in q.iter(world).filter(|(r, _)| !r.dead) {
        if let Some(x) = r.with.get(&id.0) {
            sum += f64::from(x.friendship);
            n += 1;
            like += u32::from(x.friendship >= 30.0);
            wary += u32::from(x.friendship <= -30.0);
        }
    }
    Ok(json!({
        "entity": id, "name": name, "known_by": n, "liked_by": like, "distrusted_by": wary,
        "average": if n == 0 { 0.0 } else { sum / f64::from(n) },
    }))
}

fn s_recall(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.require::<Resident>(id, "lives.settle")?;
    let listener = a.opt_id("listener")?;
    if let Some(l) = listener {
        tx.check(l)?;
    }
    let limit = a.u64_or("limit", 5)?.min(LIST_MAX) as usize;
    let out: Vec<Value> = recollections(tx.world_mut(), id, listener)
        .iter()
        .take(limit)
        .map(|r| json!({ "kind": r.kind, "sentence": r.sentence(), "days_ago": r.days_ago }))
        .collect();
    Ok(json!({ "entity": id, "memories": out }))
}
