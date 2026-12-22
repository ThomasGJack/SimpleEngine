//! RP (jeu de rôle façon serveurs FiveM) : propriétés avec clés, téléphone (SMS, appels
//! d'urgence), centrale d'appels, police (amendes, prison) et médecins (réanimation).
//!
//! Les métiers autorisés sont ceux des données (`jobs`) : `policier` pour la police,
//! `medecin` pour les soins.

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use se_command::EntityId;
use se_core::FixedStep;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::{Wallet, add_coins, note_destroyed};
use crate::progression::Job;
use crate::service::{Args, ServiceDef, opt, req};
use crate::survival::{Vitals, alive, near};
use crate::tx::{GameComponent, Tx};
use crate::{GameResult, GameplayError, service};

/// Métier de la police.
pub const POLICE_JOB: &str = "policier";
/// Métier des soins.
pub const MEDIC_JOB: &str = "medecin";
/// Messages gardés par téléphone.
pub const INBOX_CAPACITY: usize = 50;
/// Longueur maximale d'un SMS (caractères).
pub const SMS_MAX: usize = 280;
/// Peine maximale (secondes de jeu).
pub const MAX_SENTENCE: f32 = 1800.0;
/// Appels terminés gardés par la centrale.
pub const CLOSED_CALLS_KEPT: usize = 100;

/// Bien immobilier (maison, garage, commerce).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Estate {
    /// Nom affiché.
    pub name: String,
    /// Prix demandé.
    pub price: i64,
    /// Propriétaire (aucun = la ville vend).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<u64>,
    /// À vendre ?
    #[serde(default = "yes")]
    pub for_sale: bool,
    /// Verrouillé ?
    #[serde(default)]
    pub locked: bool,
    /// Entités ayant un double des clés.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<u64>,
}

fn yes() -> bool {
    true
}

impl GameComponent for Estate {
    const NAME: &'static str = "Estate";
}

impl Estate {
    fn has_key(&self, id: EntityId) -> bool {
        self.owner == Some(id.0) || self.keys.contains(&id.0)
    }
}

/// Message reçu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PhoneMessage {
    /// Numéro de l'expéditeur.
    pub from: String,
    /// Texte.
    pub text: String,
    /// Tick de réception.
    pub tick: u64,
}

/// Téléphone.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Phone {
    /// Numéro (unique).
    pub number: String,
    /// Messages reçus (les plus anciens sont effacés au-delà de 50).
    #[serde(default)]
    pub inbox: Vec<PhoneMessage>,
}

impl GameComponent for Phone {
    const NAME: &'static str = "Phone";
}

/// Appel à la centrale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EmergencyCall {
    /// Numéro d'appel.
    pub id: u64,
    /// `police` ou `medic`.
    pub service: String,
    /// Appelant.
    pub caller: u64,
    /// Suspect signalé.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suspect: Option<u64>,
    /// Message.
    pub text: String,
    /// `open`, `accepted` ou `closed`.
    pub status: String,
    /// Agent qui a pris l'appel.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub responder: Option<u64>,
    /// Tick de l'appel.
    pub tick: u64,
}

/// Centrale des appels d'urgence (entité unique « Dispatch »).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dispatch {
    /// Prochain numéro d'appel.
    pub next_id: u64,
    /// Appels (ouverts, pris, puis les derniers terminés).
    pub calls: Vec<EmergencyCall>,
    /// Appels terminés au total.
    pub closed: u64,
}

impl GameComponent for Dispatch {
    const NAME: &'static str = "Dispatch";
}

/// Casier judiciaire et peine en cours.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CriminalRecord {
    /// Amendes payées (pièces).
    pub fines: i64,
    /// Arrestations.
    pub arrests: u32,
    /// Secondes de prison restantes.
    pub jailed_for: f32,
}

impl GameComponent for CriminalRecord {
    const NAME: &'static str = "CriminalRecord";
}

fn need_job(tx: &mut Tx<'_>, id: EntityId, job: &str) -> GameResult<()> {
    match tx.get::<Job>(id)? {
        Some(j) if j.job == job => Ok(()),
        Some(j) => Err(GameplayError::refused(format!(
            "l'entité {id} est « {} », il faut le métier « {job} » (job.join)",
            j.job
        ))),
        None => Err(GameplayError::refused(format!(
            "l'entité {id} n'a pas de métier, il faut « {job} » (job.join)"
        ))),
    }
}

fn not_jailed(tx: &mut Tx<'_>, id: EntityId) -> GameResult<()> {
    if let Some(r) = tx.get::<CriminalRecord>(id)?
        && r.jailed_for > 0.0
    {
        return Err(GameplayError::refused(format!(
            "l'entité {id} est en prison encore {:.0} s",
            r.jailed_for
        )));
    }
    Ok(())
}

fn number_of(id: EntityId) -> String {
    format!("555-{:04}", id.0)
}

fn find_number(tx: &mut Tx<'_>, number: &str) -> GameResult<EntityId> {
    for id in tx.ids_with::<Phone>() {
        if tx.get::<Phone>(id)?.is_some_and(|p| p.number == number) {
            return Ok(id);
        }
    }
    Err(GameplayError::refused(format!(
        "numéro « {number} » non attribué (format 555-0042, voir phone.get)"
    )))
}

fn deliver(tx: &mut Tx<'_>, to: EntityId, from: &str, text: &str) -> GameResult<()> {
    let mut p = tx.require::<Phone>(to, "phone.give")?;
    let tick = tx.tick();
    p.inbox.push(PhoneMessage {
        from: from.to_owned(),
        text: text.to_owned(),
        tick,
    });
    if p.inbox.len() > INBOX_CAPACITY {
        let extra = p.inbox.len() - INBOX_CAPACITY;
        p.inbox.drain(..extra);
    }
    tx.set(to, p)
}

/// Système à pas fixe : purge des peines de prison.
pub fn rp_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut released = Vec::new();
    let mut q = world.query::<(&EntityId, &mut CriminalRecord)>();
    for (id, mut r) in q.iter_mut(world) {
        if r.jailed_for > 0.0 {
            r.jailed_for -= dt;
            if r.jailed_for <= 0.0 {
                r.jailed_for = 0.0;
                released.push(id.0);
            }
        }
    }
    if released.is_empty() {
        return;
    }
    let events = released
        .into_iter()
        .map(|id| crate::GameEvent {
            seq: 0,
            tick: 0,
            kind: "released".into(),
            data: json!({ "entity": id }),
        })
        .collect();
    crate::publish(world, events);
}

// --- Propriétés -------------------------------------------------------------------------

fn s_prop_create(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let price = a.i64_or("price", 1000)?;
    if price < 0 {
        return Err(GameplayError::arg("price", "un prix positif ou nul"));
    }
    let name = a.opt_str("name")?.unwrap_or("propriété").to_owned();
    tx.set(
        id,
        Estate {
            name,
            price,
            owner: None,
            for_sale: true,
            locked: true,
            keys: Vec::new(),
        },
    )?;
    Ok(json!({ "estate": id.0, "price": price }))
}

fn s_prop_get(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("estate")?;
    let p = tx.require::<Estate>(id, "estate.create")?;
    Ok(serde_json::to_value(p).unwrap_or(Value::Null))
}

fn s_prop_buy(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let buyer = a.id("buyer")?;
    let pid = a.id("estate")?;
    not_jailed(tx, buyer)?;
    let mut p = tx.require::<Estate>(pid, "estate.create")?;
    if !p.for_sale {
        return Err(GameplayError::refused(format!(
            "« {} » n'est pas à vendre",
            p.name
        )));
    }
    if p.owner == Some(buyer.0) {
        return Err(GameplayError::refused("déjà propriétaire"));
    }
    if p.price < 0 {
        return Err(GameplayError::refused(format!(
            "« {} » a un prix négatif ({}) : le corriger avec estate.sell",
            p.name, p.price
        )));
    }
    add_coins(tx, buyer, -p.price)?;
    match p.owner {
        Some(seller) => {
            let seller = EntityId(seller);
            if tx.get::<Wallet>(seller)?.is_none() {
                tx.set(seller, Wallet::default())?;
            }
            add_coins(tx, seller, p.price)?;
        }
        // La ville encaisse : les pièces sortent de l'économie.
        None => note_destroyed(tx, &[], p.price as u64),
    }
    let seller = p.owner;
    p.owner = Some(buyer.0);
    p.for_sale = false;
    p.keys.clear();
    p.locked = true;
    let price = p.price;
    tx.set(pid, p)?;
    tx.emit(
        "estate_bought",
        json!({ "estate": pid.0, "buyer": buyer.0, "seller": seller, "price": price }),
    );
    Ok(json!({ "estate": pid.0, "price": price }))
}

fn owned(tx: &mut Tx<'_>, who: EntityId, pid: EntityId) -> GameResult<Estate> {
    let p = tx.require::<Estate>(pid, "estate.create")?;
    if p.owner != Some(who.0) {
        return Err(GameplayError::refused(format!(
            "l'entité {who} n'est pas propriétaire de « {} » (propriétaire : {:?})",
            p.name, p.owner
        )));
    }
    Ok(p)
}

fn s_prop_sell(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let who = a.id("owner")?;
    let pid = a.id("estate")?;
    let mut p = owned(tx, who, pid)?;
    p.price = a.i64_or("price", p.price)?.max(0);
    p.for_sale = a.bool_or("for_sale", true)?;
    let out = json!({ "estate": pid.0, "price": p.price, "for_sale": p.for_sale });
    tx.set(pid, p)?;
    Ok(out)
}

fn s_prop_lock(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let who = a.id("entity")?;
    let pid = a.id("estate")?;
    let mut p = tx.require::<Estate>(pid, "estate.create")?;
    if !p.has_key(who) {
        return Err(GameplayError::refused(format!(
            "l'entité {who} n'a pas la clé de « {} »",
            p.name
        )));
    }
    near(tx, who, pid, "la propriété")?;
    p.locked = a.bool_or("locked", true)?;
    let locked = p.locked;
    tx.set(pid, p)?;
    Ok(json!({ "estate": pid.0, "locked": locked }))
}

fn s_prop_key(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let who = a.id("owner")?;
    let pid = a.id("estate")?;
    let to = a.id("to")?;
    tx.check(to)?;
    let mut p = owned(tx, who, pid)?;
    let give = a.bool_or("give", true)?;
    p.keys.retain(|k| *k != to.0);
    if give {
        p.keys.push(to.0);
    }
    let keys = p.keys.clone();
    tx.set(pid, p)?;
    Ok(json!({ "estate": pid.0, "keys": keys }))
}

fn s_prop_enter(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let who = a.id("entity")?;
    let pid = a.id("estate")?;
    not_jailed(tx, who)?;
    near(tx, who, pid, "la propriété")?;
    let p = tx.require::<Estate>(pid, "estate.create")?;
    let forced = a.bool_or("force", false)?;
    if p.locked && !p.has_key(who) {
        if !forced {
            return Err(GameplayError::refused(format!(
                "« {} » est fermée à clé",
                p.name
            )));
        }
        // Seule la police entre de force (perquisition).
        need_job(tx, who, POLICE_JOB)?;
        tx.emit(
            "estate_raided",
            json!({ "estate": pid.0, "officer": who.0 }),
        );
    }
    tx.emit(
        "estate_entered",
        json!({ "estate": pid.0, "entity": who.0 }),
    );
    Ok(json!({ "estate": pid.0, "entered": true, "forced": forced && p.locked && !p.has_key(who) }))
}

fn s_prop_list(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let owner = a.opt_id("owner")?;
    let for_sale = a.value("for_sale").and_then(Value::as_bool);
    let mut out = Vec::new();
    for id in tx.ids_with::<Estate>() {
        let Some(p) = tx.get::<Estate>(id)? else {
            continue;
        };
        if owner.is_some_and(|o| p.owner != Some(o.0)) || for_sale.is_some_and(|f| p.for_sale != f)
        {
            continue;
        }
        out.push(json!({ "estate": id.0, "name": p.name, "price": p.price, "owner": p.owner, "for_sale": p.for_sale }));
    }
    Ok(Value::Array(out))
}

// --- Téléphone --------------------------------------------------------------------------

fn s_phone_give(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    if let Some(p) = tx.get::<Phone>(id)? {
        return Ok(json!({ "number": p.number }));
    }
    let number = number_of(id);
    tx.set(
        id,
        Phone {
            number: number.clone(),
            inbox: Vec::new(),
        },
    )?;
    Ok(json!({ "number": number }))
}

fn s_phone_get(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let p = tx.require::<Phone>(id, "phone.give")?;
    let last = a.u64_or("last", 10)? as usize;
    let skip = p.inbox.len().saturating_sub(last);
    Ok(json!({ "number": p.number, "messages": p.inbox.len(), "inbox": &p.inbox[skip..] }))
}

fn s_phone_sms(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let from = a.id("entity")?;
    let to_number = a.str("to")?;
    let text = a.str("text")?;
    if text.is_empty() || text.chars().count() > SMS_MAX {
        return Err(GameplayError::arg(
            "text",
            &format!("1 à {SMS_MAX} caractères"),
        ));
    }
    let me = tx.require::<Phone>(from, "phone.give")?;
    let to = find_number(tx, to_number)?;
    deliver(tx, to, &me.number, text)?;
    tx.emit("sms", json!({ "from": from.0, "to": to.0 }));
    Ok(json!({ "to": to.0, "delivered": true }))
}

fn s_phone_emergency(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let caller = a.id("entity")?;
    let svc = a.str("service")?;
    if svc != "police" && svc != "medic" {
        return Err(GameplayError::arg("service", "« police » ou « medic »"));
    }
    tx.require::<Phone>(caller, "phone.give")?;
    let suspect = a.opt_id("suspect")?;
    if let Some(s) = suspect {
        tx.check(s)?;
    }
    let text = a
        .opt_str("text")?
        .unwrap_or("")
        .chars()
        .take(SMS_MAX)
        .collect::<String>();
    let did = tx.singleton::<Dispatch>();
    let mut d = tx.get::<Dispatch>(did)?.unwrap_or_default();
    d.next_id += 1;
    let id = d.next_id;
    let tick = tx.tick();
    d.calls.push(EmergencyCall {
        id,
        service: svc.to_owned(),
        caller: caller.0,
        suspect: suspect.map(|s| s.0),
        text,
        status: "open".into(),
        responder: None,
        tick,
    });
    tx.set(did, d)?;
    tx.emit(
        "emergency_call",
        json!({ "call": id, "service": svc, "caller": caller.0 }),
    );
    Ok(json!({ "call": id }))
}

// --- Centrale ---------------------------------------------------------------------------

fn job_for(service: &str) -> &'static str {
    if service == "police" {
        POLICE_JOB
    } else {
        MEDIC_JOB
    }
}

fn s_dispatch_list(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let svc = a.opt_str("service")?;
    let status = a.opt_str("status")?.unwrap_or("open");
    let did = tx.singleton::<Dispatch>();
    let d = tx.get::<Dispatch>(did)?.unwrap_or_default();
    let calls: Vec<&EmergencyCall> = d
        .calls
        .iter()
        .filter(|c| svc.is_none_or(|s| c.service == s) && (status == "all" || c.status == status))
        .collect();
    Ok(json!({ "calls": calls, "closed_total": d.closed }))
}

fn call_mut(d: &mut Dispatch, id: u64) -> GameResult<&mut EmergencyCall> {
    let known: Vec<String> = d.calls.iter().map(|c| c.id.to_string()).collect();
    d.calls
        .iter_mut()
        .find(|c| c.id == id)
        .ok_or_else(|| GameplayError::unknown("appel", &id.to_string(), known.iter()))
}

fn s_dispatch_accept(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let who = a.id("responder")?;
    let call = a.u64_or("call", 0)?;
    let did = tx.singleton::<Dispatch>();
    let mut d = tx.get::<Dispatch>(did)?.unwrap_or_default();
    let c = call_mut(&mut d, call)?;
    let job = job_for(&c.service);
    if c.status != "open" {
        return Err(GameplayError::refused(format!(
            "appel {call} déjà « {} » (agent {:?})",
            c.status, c.responder
        )));
    }
    c.status = "accepted".into();
    c.responder = Some(who.0);
    let out = serde_json::to_value(&*c).unwrap_or(Value::Null);
    need_job(tx, who, job)?;
    tx.set(did, d)?;
    Ok(out)
}

fn s_dispatch_close(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let who = a.id("responder")?;
    let call = a.u64_or("call", 0)?;
    let did = tx.singleton::<Dispatch>();
    let mut d = tx.get::<Dispatch>(did)?.unwrap_or_default();
    let c = call_mut(&mut d, call)?;
    if c.responder != Some(who.0) {
        return Err(GameplayError::refused(format!(
            "l'appel {call} est pris par {:?}, pas par {who}",
            c.responder
        )));
    }
    c.status = "closed".into();
    d.closed += 1;
    // Ne garder que les derniers appels terminés.
    let closed: Vec<u64> = d
        .calls
        .iter()
        .filter(|c| c.status == "closed")
        .map(|c| c.id)
        .collect();
    if closed.len() > CLOSED_CALLS_KEPT {
        let drop = &closed[..closed.len() - CLOSED_CALLS_KEPT];
        d.calls.retain(|c| !drop.contains(&c.id));
    }
    tx.set(did, d)?;
    tx.emit("call_closed", json!({ "call": call, "responder": who.0 }));
    Ok(json!({ "call": call, "closed": true }))
}

// --- Police et soins --------------------------------------------------------------------

fn s_police_fine(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let officer = a.id("officer")?;
    let target = a.id("target")?;
    let amount = a.i64_or("amount", 50)?;
    if amount <= 0 {
        return Err(GameplayError::arg("amount", "un montant positif"));
    }
    need_job(tx, officer, POLICE_JOB)?;
    if officer == target {
        return Err(GameplayError::refused(
            "un agent ne peut pas se verbaliser lui-même",
        ));
    }
    near(tx, officer, target, "la personne")?;
    add_coins(tx, target, -amount)?;
    note_destroyed(tx, &[], amount as u64);
    let mut r = tx.get::<CriminalRecord>(target)?.unwrap_or_default();
    r.fines = r.fines.saturating_add(amount);
    tx.set(target, r)?;
    let reason = a.opt_str("reason")?.unwrap_or("").to_owned();
    tx.emit(
        "fined",
        json!({ "officer": officer.0, "target": target.0, "amount": amount, "reason": reason }),
    );
    Ok(json!({ "target": target.0, "amount": amount }))
}

fn s_police_arrest(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let officer = a.id("officer")?;
    let target = a.id("target")?;
    need_job(tx, officer, POLICE_JOB)?;
    if officer == target {
        return Err(GameplayError::refused(
            "un agent ne peut pas s'arrêter lui-même",
        ));
    }
    near(tx, officer, target, "la personne")?;
    let secs = a.f64_or("seconds", 120.0)? as f32;
    if !(1.0..=MAX_SENTENCE).contains(&secs) {
        return Err(GameplayError::arg(
            "seconds",
            &format!("1 à {MAX_SENTENCE} secondes"),
        ));
    }
    let mut r = tx.get::<CriminalRecord>(target)?.unwrap_or_default();
    if r.jailed_for > 0.0 {
        return Err(GameplayError::refused(format!(
            "l'entité {target} est déjà en prison"
        )));
    }
    r.arrests = r.arrests.saturating_add(1);
    r.jailed_for = secs;
    tx.set(target, r)?;
    tx.emit(
        "arrested",
        json!({ "officer": officer.0, "target": target.0, "seconds": secs }),
    );
    Ok(json!({ "target": target.0, "jailed_for": secs }))
}

fn s_police_release(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let officer = a.id("officer")?;
    let target = a.id("target")?;
    need_job(tx, officer, POLICE_JOB)?;
    let mut r = tx.require::<CriminalRecord>(target, "pas de casier")?;
    r.jailed_for = 0.0;
    tx.set(target, r)?;
    tx.emit("released", json!({ "entity": target.0 }));
    Ok(json!({ "target": target.0, "released": true }))
}

fn s_police_record(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let r = tx.get::<CriminalRecord>(id)?.unwrap_or_default();
    Ok(serde_json::to_value(r).unwrap_or(Value::Null))
}

fn s_medic_revive(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let medic = a.id("medic")?;
    let target = a.id("target")?;
    need_job(tx, medic, MEDIC_JOB)?;
    alive(tx, medic)?;
    near(tx, medic, target, "le patient")?;
    let mut v = tx.require::<Vitals>(target, "pas de besoins vitaux (survival.spawn_player)")?;
    if !v.dead {
        return Err(GameplayError::refused(format!(
            "l'entité {target} n'est pas inconsciente (medic.heal pour soigner)"
        )));
    }
    v.dead = false;
    v.health = 60.0;
    v.hunger = v.hunger.max(30.0);
    v.thirst = v.thirst.max(30.0);
    tx.set(target, v)?;
    // Facture payée au médecin si le patient en a les moyens (transfert, rien n'est créé).
    let fee = a.i64_or("fee", 20)?.max(0);
    let paid = if fee > 0 && tx.get::<Wallet>(target)?.is_some_and(|w| w.coins >= fee) {
        add_coins(tx, target, -fee)?;
        if tx.get::<Wallet>(medic)?.is_none() {
            tx.set(medic, Wallet::default())?;
        }
        add_coins(tx, medic, fee)?;
        fee
    } else {
        0
    };
    tx.emit(
        "revived",
        json!({ "medic": medic.0, "target": target.0, "fee": paid }),
    );
    Ok(json!({ "target": target.0, "revived": true, "fee": paid }))
}

fn s_medic_heal(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let medic = a.id("medic")?;
    let target = a.id("target")?;
    need_job(tx, medic, MEDIC_JOB)?;
    alive(tx, medic)?;
    near(tx, medic, target, "le patient")?;
    let mut v = tx.require::<Vitals>(target, "pas de besoins vitaux")?;
    if v.dead {
        return Err(GameplayError::refused(
            "patient inconscient : medic.revive d'abord",
        ));
    }
    let amount = a.f64_or("amount", 30.0)?;
    if amount <= 0.0 {
        return Err(GameplayError::arg("amount", "un soin positif"));
    }
    v.health = (v.health + amount as f32).clamp(0.0, 100.0);
    let health = v.health;
    tx.set(target, v)?;
    Ok(json!({ "target": target.0, "health": health }))
}

/// Services RP.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "estate",
            "create",
            Write,
            "Fait d'une entité une propriété à vendre par la ville (fermée à clé).",
            [
                req("entity", "integer", "ID de l'entité (maison, garage…)"),
                opt("price", "integer", "prix (défaut 1000)"),
                opt("name", "string", "nom affiché")
            ],
            s_prop_create
        ),
        service!(
            "estate",
            "get",
            Read,
            "État d'une propriété : propriétaire, prix, à vendre, verrou, clés.",
            [req("estate", "integer", "ID de la propriété")],
            s_prop_get
        ),
        service!(
            "estate",
            "list",
            Read,
            "Propriétés, filtrées par propriétaire et/ou mise en vente.",
            [
                opt("owner", "integer", "propriétaire"),
                opt("for_sale", "boolean", "à vendre ?")
            ],
            s_prop_list
        ),
        service!(
            "estate",
            "buy",
            Write,
            "Achète une propriété à vendre : le prix va au vendeur (ou sort de l'économie si la ville vend) ; les anciennes clés sont annulées.",
            [
                req("buyer", "integer", "acheteur"),
                req("estate", "integer", "propriété")
            ],
            s_prop_buy
        ),
        service!(
            "estate",
            "sell",
            Write,
            "Met en vente (ou retire de la vente) sa propriété, au prix voulu.",
            [
                req("owner", "integer", "propriétaire"),
                req("estate", "integer", "propriété"),
                opt("price", "integer", "prix"),
                opt("for_sale", "boolean", "à vendre (défaut vrai)")
            ],
            s_prop_sell
        ),
        service!(
            "estate",
            "lock",
            Write,
            "Verrouille (ou déverrouille avec locked = false) ; il faut la clé et être à 3 m.",
            [
                req("entity", "integer", "qui"),
                req("estate", "integer", "propriété"),
                opt("locked", "boolean", "défaut vrai")
            ],
            s_prop_lock
        ),
        service!(
            "estate",
            "give_key",
            Write,
            "Donne (ou reprend avec give = false) un double des clés.",
            [
                req("owner", "integer", "propriétaire"),
                req("estate", "integer", "propriété"),
                req("to", "integer", "bénéficiaire"),
                opt("give", "boolean", "défaut vrai")
            ],
            s_prop_key
        ),
        service!(
            "estate",
            "enter",
            Write,
            "Entre dans une propriété (clé nécessaire si fermée ; force = true : perquisition, police seulement).",
            [
                req("entity", "integer", "qui"),
                req("estate", "integer", "propriété"),
                opt("force", "boolean", "entrer de force")
            ],
            s_prop_enter
        ),
        service!(
            "phone",
            "give",
            Write,
            "Donne un téléphone (numéro 555-XXXX) ; renvoie le numéro.",
            [req("entity", "integer", "ID")],
            s_phone_give
        ),
        service!(
            "phone",
            "get",
            Read,
            "Numéro et derniers messages reçus.",
            [
                req("entity", "integer", "ID"),
                opt("last", "integer", "nombre de messages (défaut 10)")
            ],
            s_phone_get
        ),
        service!(
            "phone",
            "sms",
            Write,
            "Envoie un SMS (280 caractères au plus) à un numéro.",
            [
                req("entity", "integer", "expéditeur"),
                req("to", "string", "numéro du destinataire"),
                req("text", "string", "message")
            ],
            s_phone_sms
        ),
        service!(
            "phone",
            "emergency",
            Write,
            "Appelle les secours (service = police ou medic), avec un suspect éventuel : l'appel arrive à la centrale.",
            [
                req("entity", "integer", "appelant"),
                req("service", "string", "police ou medic"),
                opt("suspect", "integer", "suspect signalé"),
                opt("text", "string", "message")
            ],
            s_phone_emergency
        ),
        service!(
            "dispatch",
            "list",
            Read,
            "Appels de la centrale (status = open par défaut, accepted, closed ou all).",
            [
                opt("service", "string", "police ou medic"),
                opt("status", "string", "open, accepted, closed, all")
            ],
            s_dispatch_list
        ),
        service!(
            "dispatch",
            "accept",
            Write,
            "Prend un appel ouvert (policier pour police, médecin pour medic).",
            [
                req("responder", "integer", "agent"),
                req("call", "integer", "numéro d'appel")
            ],
            s_dispatch_accept
        ),
        service!(
            "dispatch",
            "close",
            Write,
            "Termine un appel qu'on a pris.",
            [
                req("responder", "integer", "agent"),
                req("call", "integer", "numéro d'appel")
            ],
            s_dispatch_close
        ),
        service!(
            "police",
            "fine",
            Write,
            "Amende (policier, à 3 m) : les pièces sortent de l'économie, notée au casier.",
            [
                req("officer", "integer", "policier"),
                req("target", "integer", "personne"),
                opt("amount", "integer", "montant (défaut 50)"),
                opt("reason", "string", "motif")
            ],
            s_police_fine
        ),
        service!(
            "police",
            "arrest",
            Write,
            "Met en prison (policier, à 3 m) pour `seconds` (1 à 1800) : plus d'achat ni d'entrée dans une propriété.",
            [
                req("officer", "integer", "policier"),
                req("target", "integer", "personne"),
                opt("seconds", "number", "durée (défaut 120)")
            ],
            s_police_arrest
        ),
        service!(
            "police",
            "release",
            Write,
            "Libère une personne.",
            [
                req("officer", "integer", "policier"),
                req("target", "integer", "personne")
            ],
            s_police_release
        ),
        service!(
            "police",
            "record",
            Read,
            "Casier : amendes, arrestations, prison restante.",
            [req("entity", "integer", "personne")],
            s_police_record
        ),
        service!(
            "medic",
            "revive",
            Write,
            "Réanime une personne inconsciente (médecin, à 3 m) ; facture `fee` (défaut 20) payée au médecin si possible.",
            [
                req("medic", "integer", "médecin"),
                req("target", "integer", "patient"),
                opt("fee", "integer", "facture")
            ],
            s_medic_revive
        ),
        service!(
            "medic",
            "heal",
            Write,
            "Soigne (médecin, à 3 m) : santé + amount (défaut 30).",
            [
                req("medic", "integer", "médecin"),
                req("target", "integer", "patient"),
                opt("amount", "number", "soin")
            ],
            s_medic_heal
        ),
    ]
}
