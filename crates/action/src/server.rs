//! Côté serveur : vérifie chaque geste avec les positions du serveur, l'applique et répond.

use std::collections::{BTreeMap, VecDeque};

use se_combat::Health;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, MoveLock};
use se_gameplay::{Inventory, ItemStack, Tx, give};

use se_nav::NavDoor;
use se_net::{Bot, NetId, NetServer, Player};
use se_physics::{Physics3d, QueryFilter3d, RayQuery3d};
use se_xr::{Grabbable, Held, HoldSlot, USE_REACH, XrServer};
use serde::Serialize;

use crate::components::{Pickup, chest_of, position_of, target_distance};
use crate::protocol::{
    ACTION_KIND, Action, ActionRequest, ActionResult, INVENTORY_KIND, InventoryMessage, RESULT_KIND,
};

/// Actions récentes gardées pour les outils.
const RECENT: usize = 64;

/// Réglages.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct ActionConfig {
    /// Tolérance de portée (m) : le joueur a pu bouger entre son image et le serveur.
    pub reach_margin: f32,
    /// Au-delà de cette distance de plus que la portée (m), la demande est suspecte.
    pub suspicious_margin: f32,
    /// Gestes par seconde et par joueur, en moyenne et en rafale.
    pub per_second: f32,
}

impl Default for ActionConfig {
    fn default() -> Self {
        Self {
            reach_margin: 0.6,
            suspicious_margin: 2.5,
            per_second: 10.0,
        }
    }
}

/// Compteurs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub struct ActionStats {
    /// Demandes reçues.
    pub requests: u64,
    /// Acceptées.
    pub accepted: u64,
    /// Refusées.
    pub refused: u64,
    /// Demandes qu'un client honnête n'enverrait pas.
    pub suspicious: u64,
}

/// Une décision récente.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ActionRecord {
    /// Joueur.
    pub player: u32,
    /// Geste.
    pub action: Action,
    /// Décision.
    pub result: ActionResult,
}

/// Demande impossible pour un client honnête, à signaler à l'anti-triche.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Suspicion {
    /// Joueur.
    pub player: u32,
    /// Ce qu'il a demandé.
    pub detail: String,
}

/// Refus : la raison, et si un client honnête a pu l'envoyer.
struct Refusal {
    reason: String,
    suspicious: bool,
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self {
            reason,
            suspicious: false,
        }
    }
}

/// Validation des gestes des joueurs.
#[derive(Debug, Default)]
pub struct ActionServer {
    /// Réglages.
    pub config: ActionConfig,
    /// Gestes encore permis, et tick de la dernière demande, par joueur.
    budgets: BTreeMap<u32, (f32, u32)>,
    /// Dernier inventaire envoyé à chaque joueur.
    sent: BTreeMap<u32, Inventory>,
    stats: ActionStats,
    recent: VecDeque<ActionRecord>,
    suspicions: Vec<Suspicion>,
}

/// Qui pose le verrou de marche d'un joueur mort.
const DEAD_LOCK: &str = "dead";

impl ActionServer {
    /// Compteurs depuis le démarrage.
    #[must_use]
    pub fn stats(&self) -> ActionStats {
        self.stats
    }

    /// Dernières décisions, la plus récente en dernier.
    pub fn recent(&self) -> impl DoubleEndedIterator<Item = &ActionRecord> {
        self.recent.iter()
    }

    /// Demandes suspectes depuis le dernier appel.
    pub fn drain_suspicions(&mut self) -> Vec<Suspicion> {
        std::mem::take(&mut self.suspicions)
    }

    /// Traite les demandes reçues et répond à chacune. À appeler juste après
    /// `NetServer::receive` : la porte commence à bouger au tick qui suit.
    pub fn pump(
        &mut self,
        net: &mut NetServer,
        world: &mut World,
        registry: &ComponentRegistry,
        xr: &mut XrServer,
    ) {
        let messages = net.drain_extensions_of(ACTION_KIND);
        if messages.is_empty() {
            return;
        }
        let tick = net.tick();
        let rate = net.config().tick_rate.max(1.0) as f32;
        for m in messages {
            let request = match serde_json::from_value::<ActionRequest>(m.payload) {
                Ok(r) => r,
                Err(e) => {
                    self.suspect(m.net_id, format!("demande d'action illisible : {e}"));
                    continue;
                }
            };
            let result = self.resolve(world, registry, xr, m.net_id, request, tick, rate);
            // L'inventaire arrive avant la réponse : le joueur ne voit pas l'objet clignoter.
            self.send_inventories(net, world);
            if let Ok(value) = serde_json::to_value(&result) {
                net.send_extension(m.client_id, RESULT_KIND, value);
            }
        }
    }

    /// Un joueur mort lâche ce qu'il avait dans les bras : il ne peut plus le faire lui-même, et
    /// personne d'autre ne pourrait le prendre. À appeler à chaque tick.
    pub fn free_dead_hands(world: &mut World, xr: &mut XrServer) {
        let carriers: Vec<u32> = world
            .query::<&Held>()
            .iter(world)
            .filter(|h| h.slot == HoldSlot::Carry)
            .map(|h| h.holder)
            .collect();
        if carriers.is_empty() {
            return;
        }
        let dead: Vec<u32> = world
            .query::<(&NetId, &Health)>()
            .iter(world)
            .filter(|(id, health)| !health.alive() && carriers.contains(&id.0))
            .map(|(id, _)| id.0)
            .collect();
        for player in dead {
            xr.drop_carried(world, player);
        }
    }

    /// Un joueur mort ne marche plus, d'où que vienne sa mort (tir, foudre, chute, script). Il
    /// repart dès que sa vie remonte. À appeler à chaque tick, avant les entrées.
    pub fn hold_dead_players(world: &mut World) {
        let changes: Vec<(Entity, bool)> = world
            .query_filtered::<(Entity, &Health, Option<&MoveLock>), With<Player>>()
            .iter(world)
            .filter_map(|(e, health, lock)| match lock {
                None if !health.alive() => Some((e, true)),
                Some(lock) if health.alive() && lock.by == DEAD_LOCK => Some((e, false)),
                _ => None,
            })
            .collect();
        for (player, dead) in changes {
            let mut player = world.entity_mut(player);
            if dead {
                player.insert(MoveLock {
                    by: DEAD_LOCK.to_owned(),
                });
            } else {
                player.remove::<MoveLock>();
            }
        }
    }

    /// Envoie à chaque joueur son propre inventaire quand il a changé. Personne d'autre ne le
    /// reçoit.
    pub fn send_inventories(&mut self, net: &mut NetServer, world: &mut World) {
        let mut query =
            world.query_filtered::<(&NetId, &Player, &Inventory), se_ecs::query::Without<Bot>>();
        let mut present = 0;
        for (id, player, inventory) in query.iter(world) {
            present += 1;
            if self.sent.get(&id.0) == Some(inventory) {
                continue;
            }
            if let Ok(value) = serde_json::to_value(InventoryMessage::from(inventory)) {
                net.send_extension(player.client_id, INVENTORY_KIND, value);
            }
            self.sent.insert(id.0, inventory.clone());
        }
        if self.sent.len() > present {
            let ids: Vec<u32> = query.iter(world).map(|(id, ..)| id.0).collect();
            self.sent.retain(|id, _| ids.contains(id));
        }
    }

    /// Un joueur vient d'arriver ou de revenir : son inventaire lui est renvoyé, et ses
    /// limites repartent de zéro.
    pub fn forget(&mut self, player: u32) {
        self.sent.remove(&player);
        self.budgets.remove(&player);
    }

    /// Vérifie et applique une demande. `rate` : ticks par seconde.
    #[allow(clippy::too_many_arguments)]
    pub fn resolve(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        xr: &mut XrServer,
        player: u32,
        request: ActionRequest,
        tick: u32,
        rate: f32,
    ) -> ActionResult {
        self.stats.requests += 1;
        let outcome = self
            .spend(player, tick, rate)
            .and_then(|()| self.act(world, registry, xr, player, request.action));
        let result = ActionResult {
            seq: request.seq,
            accepted: outcome.is_ok(),
            tick,
            reason: match outcome {
                Ok(()) => {
                    self.stats.accepted += 1;
                    None
                }
                Err(refusal) => {
                    self.stats.refused += 1;
                    if refusal.suspicious {
                        self.suspect(player, refusal.reason.clone());
                    }
                    Some(refusal.reason)
                }
            },
        };
        self.recent.push_back(ActionRecord {
            player,
            action: request.action,
            result: result.clone(),
        });
        while self.recent.len() > RECENT {
            self.recent.pop_front();
        }
        result
    }

    /// Comme [`Self::resolve`], pour un essai demandé par un outil : mêmes vérifications, mais
    /// un refus n'est pas reproché au joueur, qui n'a rien demandé.
    #[allow(clippy::too_many_arguments)]
    pub fn rehearse(
        &mut self,
        world: &mut World,
        registry: &ComponentRegistry,
        xr: &mut XrServer,
        player: u32,
        action: Action,
        tick: u32,
        rate: f32,
    ) -> ActionResult {
        let (known, count) = (self.suspicions.len(), self.stats.suspicious);
        let budget = self.budgets.get(&player).copied();
        let request = ActionRequest { seq: 0, action };
        let result = self.resolve(world, registry, xr, player, request, tick, rate);
        self.suspicions.truncate(known);
        self.stats.suspicious = count;
        // Les essais n'entament pas la cadence du vrai joueur.
        match budget {
            Some(budget) => self.budgets.insert(player, budget),
            None => self.budgets.remove(&player),
        };
        result
    }

    /// Signale un geste impossible jugé ailleurs (un tir, par `se_combat`).
    pub fn report(&mut self, player: u32, detail: String) {
        self.suspect(player, detail);
    }

    fn suspect(&mut self, player: u32, detail: String) {
        self.stats.suspicious += 1;
        self.suspicions.push(Suspicion { player, detail });
    }

    /// Cadence : `per_second` gestes par seconde, autant d'avance au plus.
    fn spend(&mut self, player: u32, tick: u32, rate: f32) -> Result<(), Refusal> {
        let max = self.config.per_second.max(1.0);
        let (left, last) = self.budgets.entry(player).or_insert((max, tick));
        *left = (*left + tick.saturating_sub(*last) as f32 * max / rate.max(1.0)).min(max);
        *last = tick;
        if *left < 1.0 {
            return Err(Refusal {
                reason: format!("trop de gestes : {max:.0} par seconde au plus"),
                suspicious: true,
            });
        }
        *left -= 1.0;
        Ok(())
    }

    fn act(
        &self,
        world: &mut World,
        registry: &ComponentRegistry,
        xr: &mut XrServer,
        player: u32,
        action: Action,
    ) -> Result<(), Refusal> {
        let avatar = entity_of(world, player)
            .ok_or_else(|| format!("joueur {player} introuvable sur le serveur"))?;
        if world.get::<Health>(avatar).is_some_and(|h| !h.alive()) {
            return Err("un joueur mort ne peut rien faire".to_owned().into());
        }
        match action {
            Action::Door { target, open } => {
                let entity = find::<NavDoor>(world, target, "porte")?;
                self.reach(world, avatar, entity, USE_REACH, "porte", target)?;
                let mut door = world
                    .get_mut::<NavDoor>(entity)
                    .ok_or_else(|| format!("porte {target} introuvable"))?;
                if door.locked {
                    return Err(format!("la porte {target} est verrouillée").into());
                }
                door.set_open(open);
                Ok(())
            }
            Action::Take { target } => {
                if entity_of(world, target).is_some_and(|e| {
                    world.get::<Pickup>(e).is_none() && world.get::<Grabbable>(e).is_some()
                }) {
                    return Err(format!(
                        "l'objet {target} se porte dans les bras, il ne se ramasse pas : action « grab »"
                    )
                    .into());
                }
                let entity = find::<Pickup>(world, target, "objet à ramasser")?;
                let Some(pickup) = world.get::<Pickup>(entity).cloned() else {
                    return Err(format!("objet {target} introuvable").into());
                };
                self.reach(world, avatar, entity, pickup.reach, "objet", target)?;
                if let Some(holder) = carrier(world, entity).filter(|h| *h != player) {
                    return Err(already_carried(target, holder).into());
                }
                take(world, registry, avatar, entity, &pickup).map_err(Refusal::from)
            }
            Action::Grab { target } => {
                let entity = find::<Grabbable>(world, target, "objet à saisir")?;
                let reach = USE_REACH + world.get::<Grabbable>(entity).map_or(0.0, |g| g.reach);
                self.reach(world, avatar, entity, reach, "objet", target)?;
                if XrServer::carried(world, player).is_some() {
                    return Err("les bras sont déjà pris : lâcher l'objet d'abord"
                        .to_owned()
                        .into());
                }
                if let Some(holder) = carrier(world, entity) {
                    return Err(already_carried(target, holder).into());
                }
                xr.carry(world, player, entity);
                Ok(())
            }
            Action::Drop {} => {
                let avatars: BTreeMap<u32, Entity> = world
                    .query_filtered::<(Entity, &NetId), With<Player>>()
                    .iter(world)
                    .map(|(e, id)| (id.0, e))
                    .collect();
                xr.give_or_drop(world, &avatars, player)
                    .map(|_| ())
                    .ok_or_else(|| "aucun objet dans les bras".to_owned().into())
            }
        }
    }

    /// Portée et mur entre le joueur et l'objet, avec les positions du serveur.
    fn reach(
        &self,
        world: &World,
        avatar: Entity,
        entity: Entity,
        reach: f32,
        what: &str,
        target: u32,
    ) -> Result<(), Refusal> {
        let from =
            chest_of(world, avatar).ok_or_else(|| "le joueur n'a pas de position".to_owned())?;
        let distance = target_distance(world, entity, from)
            .ok_or_else(|| format!("{what} {target} sans position"))?;
        let max = reach + self.config.reach_margin;
        if !distance.is_finite() || distance > max {
            return Err(Refusal {
                reason: format!("{what} {target} hors de portée : {distance:.1} m ({reach:.1} m)"),
                suspicious: distance > max + self.config.suspicious_margin,
            });
        }
        if let Some(wall) = wall_between(world, avatar, entity, from) {
            return Err(format!("{what} {target} derrière {wall}").into());
        }
        Ok(())
    }
}

/// Décor fixe entre le joueur et l'objet (le battant d'une porte et l'objet lui-même ne
/// comptent pas).
fn wall_between(world: &World, avatar: Entity, entity: Entity, from: glam::Vec3) -> Option<String> {
    let physics = world.get_resource::<Physics3d>()?;
    let to = match (
        world.get::<NavDoor>(entity),
        world.get::<se_ecs::Transform3d>(entity),
    ) {
        (Some(door), Some(t)) => {
            let rest = door.rest_of(t);
            glam::Vec3::new(
                rest[0],
                from.y
                    .max(rest[1] - door.half_extents.y)
                    .min(rest[1] + door.half_extents.y),
                rest[2],
            )
        }
        _ => position_of(world, entity)?,
    };
    let dir = to - from;
    let ray = RayQuery3d {
        origin: from,
        dir: dir.normalize_or_zero(),
        // Un objet posé contre un mur ou à moitié dans le sol reste atteignable.
        max_distance: dir.length() - 0.3,
    };
    if ray.max_distance <= 0.0 {
        return None;
    }
    let filter = QueryFilter3d {
        fixed_only: true,
        exclude: Some(avatar),
        ..QueryFilter3d::default()
    };
    let hit = physics.cast_ray_where(&ray, &filter, &|e| e != entity)?;
    Some(match world.get::<se_ecs::Name>(hit.entity) {
        Some(name) => format!("« {} »", name.0),
        None => "un mur".to_owned(),
    })
}

/// Joueur qui a l'objet dans les bras.
fn carrier(world: &World, entity: Entity) -> Option<u32> {
    let held = world.get::<Held>(entity)?;
    (held.slot == HoldSlot::Carry).then_some(held.holder)
}

fn already_carried(target: u32, holder: u32) -> String {
    format!("l'objet {target} est déjà porté par le joueur {holder}")
}

/// Met l'objet dans l'inventaire du joueur (créé s'il n'en a pas) et le retire du monde.
fn take(
    world: &mut World,
    registry: &ComponentRegistry,
    avatar: Entity,
    entity: Entity,
    pickup: &Pickup,
) -> Result<(), String> {
    let lost = || "entité disparue".to_owned();
    let player = se_ecs::ensure_id(world, avatar).ok_or_else(lost)?;
    let object = se_ecs::ensure_id(world, entity).ok_or_else(lost)?;
    if world.get::<Inventory>(avatar).is_none() {
        world.entity_mut(avatar).insert(Inventory::default());
    }
    let mut tx = Tx::new(world, "ramasser");
    give(
        &mut tx,
        player,
        &[ItemStack::new(pickup.item.clone(), pickup.count.max(1))],
    )
    .map_err(|e| e.to_string())?;
    tx.delete(object).map_err(|e| e.to_string())?;
    tx.emit(
        "picked_up",
        serde_json::json!({"entity": player.0, "item": pickup.item, "count": pickup.count}),
    );
    tx.finish()
        .apply(world, registry)
        .map_err(|e| e.to_string())
}

fn entity_of(world: &mut World, net_id: u32) -> Option<Entity> {
    world
        .query::<(Entity, &NetId)>()
        .iter(world)
        .find(|(_, id)| id.0 == net_id)
        .map(|(e, _)| e)
}

/// Entité `net_id` qui porte `C`, ou une erreur qui liste celles qui existent.
fn find<C: se_ecs::component::Component>(
    world: &mut World,
    net_id: u32,
    what: &str,
) -> Result<Entity, String> {
    let mut query = world.query_filtered::<(Entity, &NetId), With<C>>();
    let mut ids = Vec::new();
    for (entity, id) in query.iter(world) {
        if id.0 == net_id {
            return Ok(entity);
        }
        ids.push(id.0);
    }
    ids.sort_unstable();
    let more = ids.len().saturating_sub(12);
    ids.truncate(12);
    Err(format!(
        "{what} {net_id} introuvable ; existants : {ids:?}{}",
        if more > 0 {
            format!(" et {more} autres")
        } else {
            String::new()
        }
    ))
}
