//! MMO : groupes et raids, classes (tank, soigneur, dégâts), donjons instanciés avec
//! menace, rencontres et boss, butin, hôtel des ventes avec dépôt et séquestre.
//!
//! Une instance isole ses monstres : seuls les membres de l'instance peuvent les frapper.
//! Les objets mis en vente sont retirés de l'inventaire et gardés par l'hôtel des ventes
//! (compté par l'audit de l'économie) jusqu'à la vente, l'annulation ou l'expiration.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use se_command::EntityId;
use se_core::FixedStep;
use se_ecs::Name;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::{MAX_COINS, Wallet, add_coins, note_destroyed, reward_coins};
use crate::inventory::{ItemStack, data, give, inventory};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx, staged};
use crate::{GameResult, GameplayError, GameplayRegistry, Rng, service};

/// Taille maximale d'un groupe.
pub const PARTY_MAX: usize = 5;
/// Taille maximale d'un raid.
pub const RAID_MAX: usize = 40;
/// Délai entre deux actions de combat d'un joueur (s).
pub const ACTION_COOLDOWN: f32 = 1.0;
/// Échecs (tous les membres à terre) avant la fermeture d'une instance.
pub const MAX_WIPES: u32 = 3;
/// Dépôt de mise en vente (pourcentage du prix, détruit).
pub const AUCTION_DEPOSIT_PERCENT: i64 = 5;

/// Classe de personnage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClassDef {
    /// Identifiant (`tank`, `soigneur`, `guerrier`…).
    pub id: String,
    /// Points de vie.
    pub health: f32,
    /// Dégâts par attaque.
    pub attack: f32,
    /// Soins par sort (0 = ne soigne pas).
    #[serde(default)]
    pub heal: f32,
    /// Peut provoquer (attirer les monstres).
    #[serde(default)]
    pub taunt: bool,
}

/// Monstre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MonsterDef {
    /// Identifiant.
    pub id: String,
    /// Points de vie.
    pub health: f32,
    /// Dégâts par coup.
    pub damage: f32,
    /// Secondes entre deux coups.
    #[serde(default = "two")]
    pub attack_every: f32,
    /// Frappe tous les membres à la fois (souffle de boss).
    #[serde(default)]
    pub cleave: bool,
    /// Butin (donné à un membre tiré au sort).
    #[serde(default)]
    pub drops: Vec<ItemStack>,
}

fn two() -> f32 {
    2.0
}

/// Rencontre d'un donjon.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EncounterDef {
    /// Nom.
    #[serde(default)]
    pub name: String,
    /// Monstres (un par entrée).
    pub monsters: Vec<String>,
}

/// Donjon instancié.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DungeonDef {
    /// Identifiant.
    pub id: String,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Membres minimum.
    #[serde(default = "one")]
    pub min_party: u32,
    /// Membres maximum.
    #[serde(default = "five")]
    pub max_party: u32,
    /// Rencontres, dans l'ordre (la dernière est le boss).
    pub encounters: Vec<EncounterDef>,
    /// Pièces créées pour chaque membre à la fin.
    #[serde(default)]
    pub reward_coins: i64,
}

fn one() -> u32 {
    1
}
fn five() -> u32 {
    5
}

/// Groupe ou raid (entité à part).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Party {
    /// Chef.
    pub leader: u64,
    /// Membres (chef compris).
    pub members: Vec<u64>,
    /// Raid (40) ou groupe (5).
    #[serde(default)]
    pub raid: bool,
}

impl GameComponent for Party {
    const NAME: &'static str = "Party";
}

/// Combattant (joueur).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Combatant {
    /// Classe.
    pub class: String,
    /// Points de vie.
    pub health: f32,
    /// Maximum.
    pub max_health: f32,
    /// Groupe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub party: Option<u64>,
    /// Instance de donjon en cours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<u64>,
    /// Secondes avant la prochaine action.
    #[serde(default)]
    pub cooldown: f32,
}

impl GameComponent for Combatant {
    const NAME: &'static str = "Combatant";
}

/// Monstre dans une instance.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Monster {
    /// Définition.
    pub kind: String,
    /// Instance.
    pub instance: u64,
    /// Points de vie.
    pub health: f32,
    /// Menace par joueur.
    #[serde(default)]
    pub threat: BTreeMap<u64, f32>,
    /// Secondes avant le prochain coup.
    #[serde(default)]
    pub timer: f32,
}

impl GameComponent for Monster {
    const NAME: &'static str = "Monster";
}

/// Instance de donjon.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DungeonInstance {
    /// Donjon.
    pub dungeon: String,
    /// Membres.
    pub members: Vec<u64>,
    /// Rencontre en cours (index).
    pub stage: usize,
    /// Monstres vivants.
    pub monsters: Vec<u64>,
    /// `running`, `completed` ou `failed`.
    pub state: String,
    /// Échecs.
    #[serde(default)]
    pub wipes: u32,
    /// Hasard du butin.
    pub rng: Rng,
}

impl GameComponent for DungeonInstance {
    const NAME: &'static str = "DungeonInstance";
}

/// Offre de l'hôtel des ventes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listing {
    /// Numéro.
    pub id: u64,
    /// Vendeur.
    pub seller: u64,
    /// Objet (gardé par l'hôtel).
    pub item: String,
    /// Quantité.
    pub count: u32,
    /// Prix d'achat immédiat (lot entier).
    pub price: i64,
    /// Tick d'expiration.
    pub expires: u64,
    /// Expirée sans place dans l'inventaire du vendeur (à récupérer : auction.cancel).
    #[serde(default)]
    pub expired: bool,
}

/// Hôtel des ventes (entité unique « AuctionHouse »).
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AuctionHouse {
    /// Prochain numéro.
    pub next_id: u64,
    /// Offres.
    pub listings: Vec<Listing>,
    /// Ventes conclues.
    pub sales: u64,
    /// Volume échangé (pièces).
    pub volume: i64,
}

impl GameComponent for AuctionHouse {
    const NAME: &'static str = "AuctionHouse";
}

/// Objets gardés par l'hôtel des ventes (pour l'audit).
pub fn hold_auctions(world: &mut World, items: &mut BTreeMap<String, i64>, _coins: &mut i64) {
    let mut q = world.query::<&AuctionHouse>();
    for ah in q.iter(world) {
        for l in &ah.listings {
            *items.entry(l.item.clone()).or_insert(0) += i64::from(l.count);
        }
    }
}

// --- Groupes -----------------------------------------------------------------------------

fn combatant(tx: &mut Tx<'_>, id: EntityId) -> GameResult<Combatant> {
    tx.require::<Combatant>(id, "mmo.set_class d'abord")
}

fn s_set_class(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    tx.check(id)?;
    let class = a.str("class")?;
    let data = data(tx);
    let def = data
        .classes
        .get(class)
        .ok_or_else(|| GameplayError::unknown("classe", class, data.classes.keys()))?;
    let mut c = tx.get::<Combatant>(id)?.unwrap_or(Combatant {
        class: String::new(),
        health: 0.0,
        max_health: 0.0,
        party: None,
        instance: None,
        cooldown: 0.0,
    });
    if c.instance.is_some() {
        return Err(GameplayError::refused(
            "impossible de changer de classe dans un donjon",
        ));
    }
    c.class = class.to_owned();
    c.max_health = def.health;
    c.health = def.health;
    tx.set(id, c)?;
    Ok(json!({ "entity": id.0, "class": class, "health": def.health }))
}

fn s_party_create(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let leader = a.id("leader")?;
    let mut c = combatant(tx, leader)?;
    if let Some(p) = c.party {
        return Err(GameplayError::refused(format!(
            "déjà dans le groupe {p} (party.leave)"
        )));
    }
    let raid = a.bool_or("raid", false)?;
    let pid = tx.create(vec![
        staged(Name(if raid { "raid".into() } else { "groupe".into() })),
        staged(Party {
            leader: leader.0,
            members: vec![leader.0],
            raid,
        }),
    ]);
    c.party = Some(pid.0);
    tx.set(leader, c)?;
    Ok(json!({ "party": pid.0, "raid": raid }))
}

fn s_party_join(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let pid = a.id("party")?;
    let mut c = combatant(tx, id)?;
    if let Some(p) = c.party {
        return Err(GameplayError::refused(format!(
            "déjà dans le groupe {p} (party.leave)"
        )));
    }
    let mut p = tx.require::<Party>(pid, "party.create")?;
    prune_party(tx, &mut p);
    let max = if p.raid { RAID_MAX } else { PARTY_MAX };
    if p.members.len() >= max {
        return Err(GameplayError::refused(format!(
            "{} complet ({max} membres){}",
            if p.raid { "raid" } else { "groupe" },
            if p.raid {
                ""
            } else {
                " : le chef peut le transformer en raid (party.create raid = true)"
            }
        )));
    }
    p.members.push(id.0);
    let n = p.members.len();
    tx.set(pid, p)?;
    c.party = Some(pid.0);
    tx.set(id, c)?;
    tx.emit("party_joined", json!({ "entity": id.0, "party": pid.0 }));
    Ok(json!({ "party": pid.0, "members": n }))
}

fn s_party_leave(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let mut c = combatant(tx, id)?;
    let Some(pid) = c.party else {
        return Err(GameplayError::refused("pas dans un groupe"));
    };
    if c.instance.is_some() {
        return Err(GameplayError::refused(
            "quitter le donjon d'abord (dungeon.leave)",
        ));
    }
    let pid = EntityId(pid);
    let mut p = tx.require::<Party>(pid, "")?;
    p.members.retain(|m| *m != id.0);
    if p.members.is_empty() {
        tx.delete(pid)?;
    } else {
        if p.leader == id.0 {
            p.leader = p.members[0];
        }
        tx.set(pid, p)?;
    }
    c.party = None;
    tx.set(id, c)?;
    Ok(json!({ "entity": id.0, "left": pid.0 }))
}

fn s_party_get(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let pid = a.id("party")?;
    let p = tx.require::<Party>(pid, "party.create")?;
    Ok(serde_json::to_value(p).unwrap_or(Value::Null))
}

/// Retire du groupe les membres dont l'entité n'existe plus (joueurs déconnectés) : ils ne
/// gardent pas une place et n'empêchent pas d'entrer en donjon. Le chef parti est remplacé.
fn prune_party(tx: &mut Tx<'_>, p: &mut Party) {
    p.members.retain(|m| tx.exists(EntityId(*m)));
    if !p.members.contains(&p.leader)
        && let Some(first) = p.members.first()
    {
        p.leader = *first;
    }
}

// --- Donjons -----------------------------------------------------------------------------

fn spawn_stage(tx: &mut Tx<'_>, iid: EntityId, inst: &mut DungeonInstance) -> GameResult<()> {
    let data = data(tx);
    let def = data
        .dungeons
        .get(&inst.dungeon)
        .ok_or_else(|| GameplayError::unknown("donjon", &inst.dungeon, data.dungeons.keys()))?;
    let enc = &def.encounters[inst.stage];
    inst.monsters.clear();
    for m in &enc.monsters {
        let md = data
            .monsters
            .get(m)
            .ok_or_else(|| GameplayError::unknown("monstre", m, data.monsters.keys()))?;
        let id = tx.create(vec![
            staged(Name(m.clone())),
            staged(Monster {
                kind: m.clone(),
                instance: iid.0,
                health: md.health,
                threat: BTreeMap::new(),
                timer: md.attack_every,
            }),
        ]);
        inst.monsters.push(id.0);
    }
    Ok(())
}

fn s_enter(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let pid = a.id("party")?;
    let dungeon = a.str("dungeon")?;
    let data = data(tx);
    let def = data
        .dungeons
        .get(dungeon)
        .ok_or_else(|| GameplayError::unknown("donjon", dungeon, data.dungeons.keys()))?
        .clone();
    if def.encounters.is_empty() {
        return Err(GameplayError::refused(format!(
            "le donjon « {dungeon} » n'a aucune rencontre"
        )));
    }
    let mut p = tx.require::<Party>(pid, "party.create")?;
    let known = p.members.len();
    prune_party(tx, &mut p);
    if p.members.len() != known {
        tx.set(pid, p.clone())?;
    }
    let n = p.members.len() as u32;
    if n < def.min_party || n > def.max_party {
        return Err(GameplayError::refused(format!(
            "« {dungeon} » se fait à {} à {} joueurs, le groupe en compte {n}",
            def.min_party, def.max_party
        )));
    }
    for m in &p.members {
        let c = combatant(tx, EntityId(*m))?;
        if let Some(i) = c.instance {
            return Err(GameplayError::refused(format!(
                "le membre {m} est déjà dans l'instance {i}"
            )));
        }
    }
    let iid = tx.create(vec![staged(Name(format!("instance_{dungeon}")))]);
    let mut inst = DungeonInstance {
        dungeon: dungeon.to_owned(),
        members: p.members.clone(),
        stage: 0,
        monsters: Vec::new(),
        state: "running".into(),
        wipes: 0,
        rng: Rng::new(iid.0 ^ tx.tick()),
    };
    spawn_stage(tx, iid, &mut inst)?;
    for m in &p.members {
        let mut c = combatant(tx, EntityId(*m))?;
        c.instance = Some(iid.0);
        c.health = c.max_health;
        tx.set(EntityId(*m), c)?;
    }
    let monsters = inst.monsters.clone();
    tx.set(iid, inst)?;
    tx.emit(
        "dungeon_entered",
        json!({ "instance": iid.0, "dungeon": dungeon, "party": pid.0 }),
    );
    Ok(json!({ "instance": iid.0, "monsters": monsters }))
}

fn ready(tx: &mut Tx<'_>, id: EntityId) -> GameResult<(Combatant, EntityId)> {
    let c = combatant(tx, id)?;
    let Some(iid) = c.instance else {
        return Err(GameplayError::refused(format!(
            "l'entité {id} n'est dans aucun donjon"
        )));
    };
    if c.health <= 0.0 {
        return Err(GameplayError::refused(format!("l'entité {id} est à terre")));
    }
    if c.cooldown > 0.0 {
        return Err(GameplayError::refused(format!(
            "action en recharge ({:.1} s)",
            c.cooldown
        )));
    }
    Ok((c, EntityId(iid)))
}

fn same_instance_monster(tx: &mut Tx<'_>, iid: EntityId, target: EntityId) -> GameResult<Monster> {
    let m = tx.require::<Monster>(target, "pas un monstre")?;
    if m.instance != iid.0 {
        return Err(GameplayError::refused(format!(
            "le monstre {target} est dans une autre instance ({}) : chaque groupe a son donjon",
            m.instance
        )));
    }
    Ok(m)
}

fn s_attack(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let target = a.id("target")?;
    let (mut c, iid) = ready(tx, id)?;
    let mut m = same_instance_monster(tx, iid, target)?;
    let data = data(tx);
    let class = data.classes.get(&c.class).cloned();
    let dmg = class.as_ref().map_or(5.0, |k| k.attack);
    m.health -= dmg;
    *m.threat.entry(id.0).or_insert(0.0) += dmg;
    c.cooldown = ACTION_COOLDOWN;
    tx.set(id, c)?;
    if m.health > 0.0 {
        let left = m.health;
        tx.set(target, m)?;
        return Ok(json!({ "target": target.0, "health": left, "killed": false }));
    }
    let kind = m.kind.clone();
    tx.delete(target)?;
    let mut inst = tx.require::<DungeonInstance>(iid, "")?;
    inst.monsters.retain(|x| *x != target.0);
    // Butin : un membre vivant tiré au sort.
    if let Some(md) = data.monsters.get(&kind)
        && !md.drops.is_empty()
    {
        let draw = inst.rng.below(inst.members.len() as u64) as usize;
        let winner = EntityId(inst.members.get(draw).copied().unwrap_or(id.0));
        if tx.attempt(|tx| give(tx, winner, &md.drops)).is_ok() {
            tx.emit(
                "loot",
                json!({ "entity": winner.0, "items": md.drops, "from": kind }),
            );
        }
    }
    tx.emit(
        "killed",
        json!({ "killer": id.0, "kind": kind, "target": target.0 }),
    );
    if inst.monsters.is_empty() {
        advance(tx, iid, &mut inst)?;
    }
    tx.set(iid, inst)?;
    Ok(json!({ "target": target.0, "killed": true }))
}

fn advance(tx: &mut Tx<'_>, iid: EntityId, inst: &mut DungeonInstance) -> GameResult<()> {
    let data = data(tx);
    let def = data.dungeons.get(&inst.dungeon).cloned();
    let last = def
        .as_ref()
        .map_or(0, |d| d.encounters.len().saturating_sub(1));
    // Entre deux rencontres, tout le monde se relève.
    for m in inst.members.clone() {
        // Membre parti (déconnecté) : les autres continuent.
        let Ok(mut c) = combatant(tx, EntityId(m)) else {
            continue;
        };
        c.health = c.health.max(c.max_health * 0.5);
        tx.set(EntityId(m), c)?;
    }
    tx.emit(
        "encounter_cleared",
        json!({ "instance": iid.0, "stage": inst.stage }),
    );
    if inst.stage >= last {
        inst.state = "completed".into();
        let coins = def.map_or(0, |d| d.reward_coins);
        for m in inst.members.clone() {
            let id = EntityId(m);
            // Un membre parti ou au porte-monnaie plein ne bloque pas la fin du donjon.
            if tx.attempt(|tx| reward_coins(tx, id, coins)).is_err() {
                tx.emit("reward_refused", json!({ "entity": m, "coins": coins }));
            }
        }
        tx.emit(
            "dungeon_completed",
            json!({ "instance": iid.0, "dungeon": inst.dungeon, "members": inst.members }),
        );
        return Ok(());
    }
    inst.stage += 1;
    spawn_stage(tx, iid, inst)
}

fn s_heal(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let target = a.id("target")?;
    let (mut c, iid) = ready(tx, id)?;
    let data = data(tx);
    let amount = data.classes.get(&c.class).map_or(0.0, |k| k.heal);
    if amount <= 0.0 {
        return Err(GameplayError::refused(format!(
            "la classe « {} » ne soigne pas",
            c.class
        )));
    }
    let mut t = if target == id {
        c.clone()
    } else {
        combatant(tx, target)?
    };
    if t.instance != Some(iid.0) {
        return Err(GameplayError::refused(format!(
            "l'entité {target} n'est pas dans le même donjon"
        )));
    }
    if t.health <= 0.0 {
        return Err(GameplayError::refused(format!(
            "l'entité {target} est à terre : elle se relèvera après la rencontre"
        )));
    }
    t.health = (t.health + amount).min(t.max_health);
    let hp = t.health;
    c.cooldown = ACTION_COOLDOWN;
    if target == id {
        c.health = hp;
        tx.set(id, c)?;
    } else {
        tx.set(target, t)?;
        tx.set(id, c)?;
    }
    // Les soins attirent un peu l'attention des monstres.
    let inst = tx.require::<DungeonInstance>(iid, "")?;
    for mid in inst.monsters {
        if let Some(mut m) = tx.get::<Monster>(EntityId(mid))? {
            *m.threat.entry(id.0).or_insert(0.0) += amount * 0.5;
            tx.set(EntityId(mid), m)?;
        }
    }
    Ok(json!({ "target": target.0, "health": hp }))
}

fn s_taunt(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let target = a.id("target")?;
    let (mut c, iid) = ready(tx, id)?;
    let data = data(tx);
    if !data.classes.get(&c.class).is_some_and(|k| k.taunt) {
        return Err(GameplayError::refused(format!(
            "la classe « {} » ne peut pas provoquer",
            c.class
        )));
    }
    let mut m = same_instance_monster(tx, iid, target)?;
    let top = m.threat.values().copied().fold(0.0f32, f32::max);
    m.threat.insert(id.0, top + 100.0);
    tx.set(target, m)?;
    c.cooldown = ACTION_COOLDOWN;
    tx.set(id, c)?;
    Ok(json!({ "target": target.0, "taunted": true }))
}

fn s_status(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let iid = a.id("instance")?;
    let inst = tx.require::<DungeonInstance>(iid, "dungeon.enter")?;
    let mut monsters = Vec::new();
    for m in &inst.monsters {
        if let Some(mo) = tx.get::<Monster>(EntityId(*m))? {
            monsters.push(json!({ "id": m, "kind": mo.kind, "health": mo.health }));
        }
    }
    let mut members = Vec::new();
    for m in &inst.members {
        if let Some(c) = tx.get::<Combatant>(EntityId(*m))? {
            members.push(
                json!({ "id": m, "class": c.class, "health": c.health, "max": c.max_health }),
            );
        }
    }
    Ok(
        json!({ "dungeon": inst.dungeon, "state": inst.state, "stage": inst.stage, "wipes": inst.wipes,
        "monsters": monsters, "members": members }),
    )
}

fn s_leave(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let mut c = combatant(tx, id)?;
    let Some(iid) = c.instance else {
        return Err(GameplayError::refused("pas dans un donjon"));
    };
    let iid = EntityId(iid);
    c.instance = None;
    c.health = c.max_health;
    tx.set(id, c)?;
    if let Some(mut inst) = tx.get::<DungeonInstance>(iid)? {
        inst.members.retain(|m| *m != id.0);
        if inst.members.is_empty() {
            // Dernier sorti : l'instance et ses monstres disparaissent.
            for m in inst.monsters {
                if tx.exists(EntityId(m)) {
                    tx.delete(EntityId(m))?;
                }
            }
            tx.delete(iid)?;
        } else {
            tx.set(iid, inst)?;
        }
    }
    Ok(json!({ "entity": id.0, "left": iid.0 }))
}

/// Système à pas fixe : recharges, coups des monstres (sur la plus grosse menace), échecs,
/// expiration des ventes.
pub fn mmo_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut q = world.query::<&mut Combatant>();
    for mut c in q.iter_mut(world) {
        if c.cooldown > 0.0 {
            c.cooldown = (c.cooldown - dt).max(0.0);
        }
    }
    let mut due: Vec<EntityId> = Vec::new();
    let mut q = world.query::<(&EntityId, &mut Monster)>();
    for (id, mut m) in q.iter_mut(world) {
        m.timer -= dt;
        if m.timer <= 0.0 {
            due.push(*id);
        }
    }
    let tick = world.get_resource::<se_core::Tick>().map_or(0, |t| t.0);
    let expiring = tick.is_multiple_of(20) && {
        let mut q = world.query::<&AuctionHouse>();
        q.iter(world)
            .any(|ah| ah.listings.iter().any(|l| !l.expired && l.expires <= tick))
    };
    if due.is_empty() && !expiring {
        return;
    }
    let registry = world
        .get_resource::<GameplayRegistry>()
        .map(|r| r.0.clone())
        .unwrap_or_default();
    for id in due {
        let mut tx = Tx::new(world, "monstre");
        if monster_turn(&mut tx, id).is_ok() {
            let _ = tx.finish().apply(world, &registry);
        }
    }
    if expiring {
        let mut tx = Tx::new(world, "expiration des ventes");
        if expire(&mut tx, tick).is_ok() {
            let _ = tx.finish().apply(world, &registry);
        }
    }
}

fn monster_turn(tx: &mut Tx<'_>, id: EntityId) -> GameResult<()> {
    let mut m = tx.require::<Monster>(id, "")?;
    let data = data(tx);
    let def = data
        .monsters
        .get(&m.kind)
        .ok_or_else(|| GameplayError::unknown("monstre", &m.kind, data.monsters.keys()))?
        .clone();
    m.timer = def.attack_every.max(0.1);
    let iid = EntityId(m.instance);
    let Some(mut inst) = tx.get::<DungeonInstance>(iid)? else {
        return tx.set(id, m);
    };
    if inst.state != "running" {
        return tx.set(id, m);
    }
    let mut alive = Vec::new();
    for mem in &inst.members {
        // Un membre parti (déconnecté) ne compte plus parmi les vivants.
        if tx
            .get::<Combatant>(EntityId(*mem))
            .ok()
            .flatten()
            .is_some_and(|c| c.health > 0.0)
        {
            alive.push(*mem);
        }
    }
    // Personne n'a encore attaqué : le monstre attend.
    let targets: Vec<u64> = if def.cleave {
        if m.threat.is_empty() {
            Vec::new()
        } else {
            alive.clone()
        }
    } else {
        m.threat
            .iter()
            .filter(|(p, _)| alive.contains(p))
            .max_by(|a, b| a.1.total_cmp(b.1).then(b.0.cmp(a.0)))
            .map(|(p, _)| vec![*p])
            .unwrap_or_default()
    };
    tx.set(id, m)?;
    for t in targets {
        let mut c = combatant(tx, EntityId(t))?;
        c.health = (c.health - def.damage).max(0.0);
        if c.health <= 0.0 {
            tx.emit(
                "player_down",
                json!({ "entity": t, "by": def.id, "instance": iid.0 }),
            );
            alive.retain(|x| *x != t);
        }
        tx.set(EntityId(t), c)?;
    }
    if alive.is_empty() {
        wipe(tx, iid, &mut inst)?;
        tx.set(iid, inst)?;
    }
    Ok(())
}

fn wipe(tx: &mut Tx<'_>, iid: EntityId, inst: &mut DungeonInstance) -> GameResult<()> {
    inst.wipes += 1;
    tx.emit("wipe", json!({ "instance": iid.0, "wipes": inst.wipes }));
    for m in inst.monsters.clone() {
        if tx.exists(EntityId(m)) {
            tx.delete(EntityId(m))?;
        }
    }
    for mem in inst.members.clone() {
        let Ok(mut c) = combatant(tx, EntityId(mem)) else {
            continue;
        };
        c.health = c.max_health;
        tx.set(EntityId(mem), c)?;
    }
    if inst.wipes >= MAX_WIPES {
        inst.state = "failed".into();
        inst.monsters.clear();
        tx.emit("dungeon_failed", json!({ "instance": iid.0 }));
        return Ok(());
    }
    // La rencontre recommence à zéro.
    spawn_stage(tx, iid, inst)
}

// --- Hôtel des ventes --------------------------------------------------------------------

fn s_ah_list(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let seller = a.id("seller")?;
    let item = a.str("item")?;
    let count = a.count("count")?;
    let price = a.i64_or("price", 0)?;
    if price <= 0 {
        return Err(GameplayError::arg("price", "un prix positif (lot entier)"));
    }
    let hours = a.f64_or("hours", 24.0)?.clamp(0.01, 168.0);
    if price > MAX_COINS {
        return Err(GameplayError::arg(
            "price",
            &format!("un prix d'au plus {MAX_COINS} pièces"),
        ));
    }
    let deposit = (price * AUCTION_DEPOSIT_PERCENT / 100).max(1);
    let mut inv = inventory(tx, seller)?;
    inv.remove(item, count)?;
    tx.set(seller, inv)?;
    add_coins(tx, seller, -deposit)?;
    note_destroyed(tx, &[], deposit as u64);
    let hid = tx.singleton::<AuctionHouse>();
    let mut ah = tx.get::<AuctionHouse>(hid)?.unwrap_or_default();
    ah.next_id += 1;
    let id = ah.next_id;
    let expires = tx.tick() + (hours * 3600.0 * 20.0) as u64;
    ah.listings.push(Listing {
        id,
        seller: seller.0,
        item: item.to_owned(),
        count,
        price,
        expires,
        expired: false,
    });
    tx.set(hid, ah)?;
    tx.emit(
        "auction_listed",
        json!({ "listing": id, "seller": seller.0, "item": item, "count": count, "price": price }),
    );
    Ok(json!({ "listing": id, "deposit": deposit }))
}

fn s_ah_search(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let item = a.opt_str("item")?;
    let max_price = a.value("max_price").and_then(Value::as_i64);
    let limit = a.u64_or("limit", 20)? as usize;
    let hid = tx.singleton::<AuctionHouse>();
    let ah = tx.get::<AuctionHouse>(hid)?.unwrap_or_default();
    let mut found: Vec<&Listing> = ah
        .listings
        .iter()
        .filter(|l| {
            !l.expired && item.is_none_or(|i| l.item == i) && max_price.is_none_or(|p| l.price <= p)
        })
        .collect();
    // Le moins cher à l'unité d'abord.
    found.sort_by(|x, y| {
        (i128::from(x.price) * i128::from(y.count))
            .cmp(&(i128::from(y.price) * i128::from(x.count)))
            .then(x.id.cmp(&y.id))
    });
    found.truncate(limit);
    Ok(json!({ "listings": found, "total": ah.listings.len(), "sales": ah.sales }))
}

fn take_listing(tx: &mut Tx<'_>, id: u64) -> GameResult<(EntityId, AuctionHouse, Listing)> {
    let hid = tx.singleton::<AuctionHouse>();
    let mut ah = tx.get::<AuctionHouse>(hid)?.unwrap_or_default();
    let pos = ah.listings.iter().position(|l| l.id == id).ok_or_else(|| {
        let known: Vec<String> = ah
            .listings
            .iter()
            .take(30)
            .map(|l| l.id.to_string())
            .collect();
        GameplayError::unknown("offre", &id.to_string(), known.iter())
    })?;
    let l = ah.listings.remove(pos);
    Ok((hid, ah, l))
}

/// Sort les objets du séquestre vers un inventaire (ils existaient déjà : rien n'est créé).
fn release(tx: &mut Tx<'_>, to: EntityId, l: &Listing) -> GameResult<()> {
    let d = data(tx);
    let mut inv = inventory(tx, to)?;
    inv.add_all(&[ItemStack::new(l.item.clone(), l.count)], &d)?;
    tx.set(to, inv)
}

fn s_ah_buy(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let buyer = a.id("buyer")?;
    let id = a.u64_or("listing", 0)?;
    let (hid, mut ah, l) = take_listing(tx, id)?;
    if l.expired {
        return Err(GameplayError::refused(format!("l'offre {id} a expiré")));
    }
    if l.seller == buyer.0 {
        return Err(GameplayError::refused(
            "on ne peut pas acheter sa propre offre (auction.cancel)",
        ));
    }
    add_coins(tx, buyer, -l.price)?;
    let seller = EntityId(l.seller);
    if tx.get::<Wallet>(seller)?.is_none() {
        tx.set(seller, Wallet::default())?;
    }
    add_coins(tx, seller, l.price)?;
    release(tx, buyer, &l)?;
    ah.sales += 1;
    ah.volume = ah.volume.saturating_add(l.price);
    tx.set(hid, ah)?;
    tx.emit("auction_sold", json!({ "listing": id, "buyer": buyer.0, "seller": l.seller, "item": l.item, "count": l.count, "price": l.price }));
    Ok(json!({ "listing": id, "item": l.item, "count": l.count, "price": l.price }))
}

fn s_ah_cancel(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let seller = a.id("seller")?;
    let id = a.u64_or("listing", 0)?;
    let (hid, ah, l) = take_listing(tx, id)?;
    if l.seller != seller.0 {
        return Err(GameplayError::refused(format!(
            "l'offre {id} appartient à {}",
            l.seller
        )));
    }
    release(tx, seller, &l)?;
    tx.set(hid, ah)?;
    Ok(json!({ "listing": id, "returned": l.count }))
}

fn expire(tx: &mut Tx<'_>, tick: u64) -> GameResult<()> {
    let hid = tx.singleton::<AuctionHouse>();
    let mut ah = tx.get::<AuctionHouse>(hid)?.unwrap_or_default();
    let mut keep = Vec::new();
    for mut l in std::mem::take(&mut ah.listings) {
        if l.expired || l.expires > tick {
            keep.push(l);
            continue;
        }
        let stacks = [ItemStack::new(l.item.clone(), l.count)];
        // Retour au vendeur ; sans place, l'offre reste à récupérer.
        // (ou sans vendeur : un joueur parti ne bloque pas les offres des autres).
        let d = data(tx);
        let returned = tx.attempt(|tx| {
            let mut inv = inventory(tx, EntityId(l.seller))?;
            inv.add_all(&stacks, &d)?;
            tx.set(EntityId(l.seller), inv)
        });
        if returned.is_ok() {
            tx.emit(
                "auction_expired",
                json!({ "listing": l.id, "seller": l.seller }),
            );
        } else {
            l.expired = true;
            keep.push(l);
        }
    }
    ah.listings = keep;
    tx.set(hid, ah)
}

/// Services MMO.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "mmo",
            "set_class",
            Write,
            "Donne une classe (données `classes` : points de vie, dégâts, soins, provocation) ; hors donjon.",
            [
                req("entity", "integer", "joueur"),
                req("class", "string", "classe")
            ],
            s_set_class
        ),
        service!(
            "party",
            "create",
            Write,
            "Crée un groupe (5) ou un raid (40, raid = true) dont l'entité est le chef.",
            [
                req("leader", "integer", "chef"),
                opt("raid", "boolean", "raid de 40")
            ],
            s_party_create
        ),
        service!(
            "party",
            "join",
            Write,
            "Rejoint un groupe ou un raid.",
            [
                req("entity", "integer", "joueur"),
                req("party", "integer", "groupe")
            ],
            s_party_join
        ),
        service!(
            "party",
            "leave",
            Write,
            "Quitte son groupe (hors donjon) ; un groupe vide disparaît.",
            [req("entity", "integer", "joueur")],
            s_party_leave
        ),
        service!(
            "party",
            "get",
            Read,
            "Chef, membres, raid ou groupe.",
            [req("party", "integer", "groupe")],
            s_party_get
        ),
        service!(
            "dungeon",
            "enter",
            Write,
            "Le groupe entre dans une nouvelle instance du donjon (taille du groupe vérifiée) ; renvoie l'instance et les monstres de la 1re rencontre.",
            [
                req("party", "integer", "groupe"),
                req("dungeon", "string", "donjon (données `dungeons`)")
            ],
            s_enter
        ),
        service!(
            "dungeon",
            "status",
            Read,
            "État d'une instance : rencontre, monstres (PV), membres (PV), échecs, running/completed/failed.",
            [req("instance", "integer", "instance")],
            s_status
        ),
        service!(
            "dungeon",
            "leave",
            Write,
            "Quitte le donjon ; le dernier sorti ferme l'instance.",
            [req("entity", "integer", "joueur")],
            s_leave
        ),
        service!(
            "mmo",
            "attack",
            Write,
            "Frappe un monstre de son instance (recharge 1 s, menace = dégâts) ; à 0 PV : butin à un membre au hasard, rencontre suivante, récompense à la fin.",
            [
                req("entity", "integer", "joueur"),
                req("target", "integer", "monstre")
            ],
            s_attack
        ),
        service!(
            "mmo",
            "heal",
            Write,
            "Soigne un membre de son instance (classes qui soignent ; recharge 1 s).",
            [
                req("entity", "integer", "soigneur"),
                req("target", "integer", "membre")
            ],
            s_heal
        ),
        service!(
            "mmo",
            "taunt",
            Write,
            "Provoque un monstre : il frappe ce joueur (classes qui provoquent).",
            [
                req("entity", "integer", "tank"),
                req("target", "integer", "monstre")
            ],
            s_taunt
        ),
        service!(
            "auction",
            "list",
            Write,
            "Met en vente un lot à l'hôtel des ventes (objets gardés, dépôt de 5 % détruit, durée `hours`, 24 par défaut).",
            [
                req("seller", "integer", "vendeur"),
                req("item", "string", "objet"),
                req("count", "integer", "quantité"),
                req("price", "integer", "prix du lot"),
                opt("hours", "number", "durée (heures de jeu réelles)")
            ],
            s_ah_list
        ),
        service!(
            "auction",
            "search",
            Read,
            "Offres en cours, les moins chères à l'unité d'abord.",
            [
                opt("item", "string", "objet"),
                opt("max_price", "integer", "prix maximal"),
                opt("limit", "integer", "nombre (défaut 20)")
            ],
            s_ah_search
        ),
        service!(
            "auction",
            "buy",
            Write,
            "Achète une offre : pièces au vendeur, objets à l'acheteur, tout ou rien.",
            [
                req("buyer", "integer", "acheteur"),
                req("listing", "integer", "offre")
            ],
            s_ah_buy
        ),
        service!(
            "auction",
            "cancel",
            Write,
            "Retire son offre (ou récupère une offre expirée) : les objets reviennent, le dépôt est perdu.",
            [
                req("seller", "integer", "vendeur"),
                req("listing", "integer", "offre")
            ],
            s_ah_cancel
        ),
    ]
}
