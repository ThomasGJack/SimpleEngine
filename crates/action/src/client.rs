//! Côté joueur : l'effet d'un geste est affiché à l'image suivante, puis rejoint la décision du
//! serveur.
//!
//! [`ActionClient::apply`] s'appelle à chaque image **après** `NetClient::sync_world` : le
//! monde miroir porte alors l'état du serveur, et seules les actions en cours sont affichées
//! en avance dessus.

use std::collections::{BTreeMap, VecDeque};

use glam::{Quat, Vec2, Vec3};
use se_combat::{BodyAt, Health, Weapon, clip_seconds, eye_of, ray_body};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::query::With;
use se_ecs::world::World;
use se_ecs::{Animator, Model3d, PointLight, Sprite, Transform, Transform3d};
use se_gameplay::{Inventory, ItemStack};
use se_nav::NavDoor;
use se_net::{BodyPart, CombatEvent, NetClient, NetId};
use se_physics::{CollisionLayer, CollisionMask, Physics3d, QueryFilter3d, RayQuery3d};
use se_xr::{Held, HoldSlot, carry_position, may_fit_hand};
use serde::Serialize;

use crate::components::{Pickup, TargetKind, chest_of, nearest_target};
use crate::protocol::{
    ACTION_KIND, Action, ActionRequest, ActionResult, INVENTORY_KIND, InventoryMessage, RESULT_KIND,
};

/// Sans réponse après ce délai (s), l'action est abandonnée et l'affichage revient.
const TIMEOUT: f32 = 3.0;
/// Durée (s) de la lumière et du trait d'un tir.
const FLASH_SECONDS: f32 = 0.08;
/// Durée (s) de la marque de touche à l'écran.
const MARK_SECONDS: f32 = 0.35;
/// Vitesse (1/s) à laquelle un objet lâché rejoint sa position au serveur.
const SETTLE_RATE: f32 = 12.0;
/// Temps laissé à la main pour prendre l'objet (s) ; ensuite il est porté devant soi.
const HAND_SECONDS: f32 = 4.0;
/// Ticks laissés à `Held` pour arriver après l'accord du serveur : une comparaison des
/// composants (4 ticks), le regroupement des envois (4) et le trajet.
const HELD_TICKS: f64 = 12.0;

/// Effet local d'un tir (lumière, trait) : jamais envoyé, supprimé après quelques images.
#[derive(Component, Debug, Clone, Copy)]
struct ShotEffect {
    left: f32,
}

/// Porte affichée en avance sur le serveur.
#[derive(Debug, Clone, Copy)]
struct DoorPrediction {
    seq: u32,
    /// Position fermée.
    rest: [f32; 4],
    /// Ouverture affichée.
    shown: f32,
    /// Ouverture demandée ; `None` : suivre le serveur (refus, ou fin de l'avance).
    goal: Option<f32>,
    /// Tick de l'accord du serveur.
    accepted: Option<u32>,
}

/// Délai (s) laissé au serveur, après son accord, pour montrer l'objet dans nos bras.
const SHOWN_WITHIN: f64 = 1.0;

/// Objet dans les bras, ou qui vient d'être lâché.
#[derive(Debug, Clone, Copy)]
struct Carry {
    target: u32,
    seq: u32,
    accepted: Option<u32>,
    /// Lâché ici : l'objet y reste jusqu'à ce que le serveur l'y montre.
    dropped: Option<Vec3>,
    /// Le serveur l'a montré dans nos bras.
    shown: bool,
    /// Temps depuis le geste (s).
    age: f32,
}

/// Où en est un tir.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ShotState {
    /// Affiché, pas encore jugé.
    Predicted,
    /// Touche confirmée.
    Hit,
    /// Le serveur n'a pas touché.
    Missed(String),
}

/// Un tir du joueur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ShotView {
    /// Numéro.
    pub seq: u32,
    /// Départ (m).
    pub from: Vec3,
    /// Fin affichée (m).
    pub to: Vec3,
    /// Corps que la balle semble toucher chez le joueur : entité et partie.
    pub predicted: Option<(u32, BodyPart)>,
    /// État.
    pub state: ShotState,
    /// Résultat du serveur.
    pub event: Option<CombatEvent>,
    /// Secondes depuis le tir.
    pub age: f32,
    /// Délai de la confirmation (s).
    pub confirmed_after: Option<f32>,
}

/// Fin d'un geste : confirmé, ou refusé avec la raison du serveur.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Outcome {
    /// Numéro.
    pub seq: u32,
    /// Geste.
    pub action: Action,
    /// Délai entre le geste et la réponse (s).
    pub after: f32,
    /// Raison du refus ; `None` : accepté.
    pub reason: Option<String>,
}

impl Outcome {
    /// `true` si le geste a été refusé pour une raison qui contient `text`.
    #[must_use]
    pub fn refused(&self, text: &str) -> bool {
        self.reason.as_ref().is_some_and(|r| r.contains(text))
    }
}

#[derive(Debug, Clone)]
struct PendingAction {
    seq: u32,
    action: Action,
    /// Objet attendu dans l'inventaire.
    stack: Option<ItemStack>,
    age: f32,
}

/// Actions du joueur local.
#[derive(Debug, Default)]
pub struct ActionClient {
    seq: u32,
    pending: Vec<PendingAction>,
    doors: BTreeMap<u32, DoorPrediction>,
    /// Objets ramassés : cachés jusqu'à la réponse.
    taken: BTreeMap<u32, u32>,
    carry: Option<Carry>,
    inventory: Option<Inventory>,
    shots: VecDeque<ShotView>,
    /// Temps avant le prochain tir permis (s).
    cooldown: f32,
    /// Tirs partis que les munitions du serveur ne comptent pas encore.
    ammo_used: u32,
    /// Dernières munitions reçues du serveur.
    ammo_seen: Option<u32>,
    outcomes: VecDeque<Outcome>,
    /// Fins de gestes pas encore relevées par [`Self::drain_refusals`].
    fresh: usize,
    /// Le modèle du joueur a des mains : ce qu'il porte suit sa main, décidée par le serveur.
    pub hands: bool,
}

impl ActionClient {
    /// Rien en cours.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Derniers gestes terminés, le plus récent en dernier.
    pub fn outcomes(&self) -> impl DoubleEndedIterator<Item = &Outcome> {
        self.outcomes.iter()
    }

    /// Refus depuis le dernier appel (à montrer au joueur).
    pub fn drain_refusals(&mut self) -> Vec<Outcome> {
        let skip = self.outcomes.len() - self.fresh.min(self.outcomes.len());
        self.fresh = 0;
        self.outcomes
            .iter()
            .skip(skip)
            .filter(|o| o.reason.is_some())
            .cloned()
            .collect()
    }

    fn finish(&mut self, pending: &PendingAction, reason: Option<String>) {
        self.outcomes.push_back(Outcome {
            seq: pending.seq,
            action: pending.action,
            after: pending.age,
            reason,
        });
        self.fresh += 1;
        while self.outcomes.len() > 32 {
            self.outcomes.pop_front();
        }
    }

    /// Derniers tirs, le plus récent en dernier.
    pub fn shots(&self) -> impl DoubleEndedIterator<Item = &ShotView> {
        self.shots.iter()
    }

    /// `true` si une touche vient d'être confirmée par le serveur (marque à l'écran).
    #[must_use]
    pub fn hit_mark(&self) -> bool {
        self.shots.back().is_some_and(|shot| {
            shot.state == ShotState::Hit
                && shot.age - shot.confirmed_after.unwrap_or_default() < MARK_SECONDS
        })
    }

    /// Inventaire à afficher : celui du serveur, plus les objets en train d'être ramassés.
    /// `None` tant que le serveur n'en a pas envoyé et que rien n'est ramassé.
    #[must_use]
    pub fn inventory(&self) -> Option<Inventory> {
        let mut shown = self.inventory.clone();
        for stack in self.pending.iter().filter_map(|p| p.stack.as_ref()) {
            // La taille des piles est vérifiée par le serveur ; l'affichage les laisse grandir.
            let _ = shown.get_or_insert_with(Inventory::default).add(
                &stack.item,
                stack.count,
                u32::MAX,
            );
        }
        shown
    }

    /// Entité portée par le joueur, geste en cours compris.
    #[must_use]
    pub fn carried(&self) -> Option<u32> {
        self.carry.filter(|c| c.dropped.is_none()).map(|c| c.target)
    }

    /// Touche « use » : lâche l'objet porté, sinon agit sur l'objet le plus proche (porte,
    /// objet à ramasser ou à prendre). `None` s'il n'y a rien à portée.
    pub fn interact(&mut self, net: &mut NetClient, world: &mut World) -> Option<Action> {
        let action = self.next_action(net, world)?;
        self.perform(net, world, action).then_some(action)
    }

    /// Ce que ferait [`Self::interact`] maintenant ; `None` : rien à portée.
    pub fn next_action(&self, net: &NetClient, world: &mut World) -> Option<Action> {
        let player = net.player()?;
        let avatar = net.mirror_entity(player)?;
        Some(if self.holding(net, world, player).is_some() {
            Action::Drop {}
        } else {
            let target = nearest_target(world, chest_of(world, avatar)?, &|t| {
                !self.taken.contains_key(&t.net_id)
            })?;
            let id = target.net_id;
            match target.kind {
                TargetKind::Door { open, .. } => Action::Door {
                    target: id,
                    open: !self
                        .doors
                        .get(&id)
                        .and_then(|d| d.goal)
                        .map_or(open, |g| g > 0.5),
                },
                TargetKind::Pickup => Action::Take { target: id },
                TargetKind::Grab => Action::Grab { target: id },
            }
        })
    }

    fn holding(&self, net: &NetClient, world: &mut World, player: u32) -> Option<u32> {
        if let Some(carry) = &self.carry {
            return carry.dropped.is_none().then_some(carry.target);
        }
        let held: Vec<Entity> = world
            .query::<(Entity, &Held)>()
            .iter(world)
            .filter(|(_, h)| h.holder == player && h.slot == HoldSlot::Carry)
            .map(|(e, _)| e)
            .collect();
        net.entities()
            .keys()
            .copied()
            .find(|id| net.mirror_entity(*id).is_some_and(|e| held.contains(&e)))
    }

    /// Envoie `action` et prépare son affichage immédiat. `false` si le joueur n'est pas en
    /// jeu ou si l'objet n'est pas affiché.
    pub fn perform(&mut self, net: &mut NetClient, world: &mut World, action: Action) -> bool {
        let Some(player) = net.player() else {
            return false;
        };
        let entity = action.target().and_then(|t| net.mirror_entity(t));
        if action.target().is_some() && entity.is_none() {
            return false;
        }
        let seq = self.seq.wrapping_add(1);
        let Ok(value) = serde_json::to_value(ActionRequest { seq, action }) else {
            return false;
        };
        let held = self.holding(net, world, player);
        if !net.send_extension(ACTION_KIND, value) {
            return false;
        }
        self.seq = seq;
        let mut stack = None;
        match (action, entity) {
            (Action::Door { target, open }, Some(entity)) => {
                if let (Some(door), Some(t)) = (
                    world.get::<NavDoor>(entity),
                    world.get::<Transform3d>(entity),
                ) && !door.locked
                {
                    let rest = door.rest_of(t);
                    let shown = door.openness(t, rest);
                    let entry = self.doors.entry(target).or_insert(DoorPrediction {
                        seq,
                        rest,
                        shown,
                        goal: None,
                        accepted: None,
                    });
                    entry.seq = seq;
                    entry.goal = Some(if open { 1.0 } else { 0.0 });
                    entry.accepted = None;
                }
            }
            (Action::Take { target }, Some(entity)) => {
                if let Some(pickup) = world.get::<Pickup>(entity) {
                    self.taken.insert(target, seq);
                    stack = Some(ItemStack::new(pickup.item.clone(), pickup.count.max(1)));
                }
            }
            (Action::Grab { target }, Some(_)) => {
                self.carry = Some(Carry {
                    target,
                    seq,
                    accepted: None,
                    dropped: None,
                    shown: false,
                    age: 0.0,
                });
            }
            (Action::Drop {}, _) => {
                if let Some(target) = held {
                    let at = net
                        .mirror_entity(target)
                        .and_then(|e| world.get::<Transform3d>(e))
                        .map(|t| t.translation);
                    self.carry = at.map(|at| Carry {
                        target,
                        seq,
                        accepted: None,
                        dropped: Some(at),
                        shown: false,
                        age: 0.0,
                    });
                }
            }
            _ => {}
        }
        self.pending.push(PendingAction {
            seq,
            action,
            stack,
            age: 0.0,
        });
        true
    }

    /// Arme du joueur local, munitions des tirs en attente déduites.
    #[must_use]
    pub fn weapon(&self, net: &NetClient, world: &World) -> Option<Weapon> {
        let avatar = net.mirror_entity(net.player()?)?;
        let mut weapon = *world.get::<Weapon>(avatar)?;
        weapon.ammo = weapon.ammo.saturating_sub(self.ammo_used);
        Some(weapon)
    }

    /// Tire vers `aim` (m, Y en haut ; en 2D : `(x, 0, −y)`), en général le point sous le
    /// viseur ([`aim_point`]). La lumière, le trait et l'impact apparaissent à l'image
    /// suivante ; la touche et les dégâts attendent le serveur.
    ///
    /// # Errors
    /// Pas en jeu, pas d'arme, arme pas prête ou vide.
    pub fn fire(
        &mut self,
        net: &mut NetClient,
        world: &mut World,
        aim: Vec3,
    ) -> Result<u32, String> {
        let avatar = net
            .player()
            .and_then(|p| net.mirror_entity(p))
            .ok_or("le joueur n'est pas en jeu")?;
        let weapon = self
            .weapon(net, world)
            .ok_or("le joueur n'a pas d'arme : lui ajouter le composant Weapon")?;
        if weapon.ammo == 0 {
            return Err("plus de munitions".to_owned());
        }
        if self.cooldown > 0.0 {
            return Err(format!("arme pas prête : encore {:.2} s", self.cooldown));
        }
        let from = muzzle(world, avatar).ok_or("le joueur n'a pas de position")?;
        let eye = eye_of(world, avatar);
        // Le point visé au-delà de la portée serait refusé : la balle s'arrête à la portée.
        let start = eye.unwrap_or(from);
        let aim = start + (aim - start).clamp_length_max(weapon.range * 0.999);
        let seq = match eye {
            Some(_) => net.fire_3d(aim),
            None => net.fire(Vec2::new(aim.x, -aim.z)),
        }
        .ok_or("le joueur n'est pas en jeu")?;
        self.cooldown = weapon.cooldown_ticks as f32 * net.step_seconds();
        self.ammo_used += 1;
        let (to, predicted) = match eye {
            Some(eye) => {
                let hit = trace(world, avatar, eye, aim - eye, weapon.range);
                let end = eye + (aim - eye).normalize_or_zero() * hit.distance;
                (end, hit.body)
            }
            None => (aim, None),
        };
        spawn_effects(world, from, to, eye.is_none());
        self.shots.push_back(ShotView {
            seq,
            from,
            to,
            predicted,
            state: ShotState::Predicted,
            event: None,
            age: 0.0,
            confirmed_after: None,
        });
        while self.shots.len() > 32 {
            self.shots.pop_front();
        }
        Ok(seq)
    }

    /// Une image : lit les réponses, puis place portes et objets en avance sur le serveur.
    pub fn apply(&mut self, net: &mut NetClient, world: &mut World, dt: f32) {
        self.receive(net);
        self.count_ammo(net, world);
        self.cooldown = (self.cooldown - dt).max(0.0);
        for shot in &mut self.shots {
            shot.age += dt;
        }
        let mut lost = Vec::new();
        self.pending.retain_mut(|p| {
            p.age += dt;
            if p.age > TIMEOUT {
                lost.push(p.clone());
            }
            p.age <= TIMEOUT
        });
        for p in lost {
            self.roll_back(p.seq);
            self.finish(&p, Some("pas de réponse du serveur".to_owned()));
        }
        self.apply_doors(net, world, dt);
        self.apply_taken(net, world);
        self.apply_carry(net, world, dt);
        let effects: Vec<(Entity, f32)> = world
            .query::<(Entity, &ShotEffect)>()
            .iter(world)
            .map(|(e, s)| (e, s.left - dt))
            .collect();
        for (entity, left) in effects {
            if left <= 0.0 {
                world.despawn(entity);
            } else {
                world.entity_mut(entity).insert(ShotEffect { left });
            }
        }
    }

    /// Résultats de combat déjà lus par l'appelant : confirme ou infirme les tirs affichés.
    pub fn on_combat(&mut self, player: Option<u32>, events: &[CombatEvent]) {
        for event in events.iter().filter(|e| Some(e.shooter) == player) {
            let Some(shot) = self
                .shots
                .iter_mut()
                .rev()
                .find(|s| s.seq == event.seq && s.event.is_none())
            else {
                continue;
            };
            shot.confirmed_after = Some(shot.age);
            shot.state = if event.hit {
                ShotState::Hit
            } else {
                ShotState::Missed(event.reason.clone().unwrap_or_default())
            };
            shot.event = Some(event.clone());
        }
    }

    /// Retire des tirs partis ceux que le serveur a comptés.
    fn count_ammo(&mut self, net: &NetClient, world: &World) {
        let ammo = net
            .player()
            .and_then(|p| net.mirror_entity(p))
            .and_then(|e| world.get::<Weapon>(e))
            .map(|w| w.ammo);
        if let (Some(before), Some(now)) = (self.ammo_seen, ammo) {
            self.ammo_used = self.ammo_used.saturating_sub(before.saturating_sub(now));
        }
        self.ammo_seen = ammo;
        // Tir refusé : le serveur ne l'a pas compté, le compte repart de sa valeur.
        if self.shots.iter().all(|s| {
            s.confirmed_after
                .map_or(s.age > TIMEOUT, |c| s.age - c > 0.5)
        }) {
            self.ammo_used = 0;
        }
    }

    fn receive(&mut self, net: &mut NetClient) {
        for payload in net.drain_extensions_of(INVENTORY_KIND) {
            if let Ok(message) = serde_json::from_value::<InventoryMessage>(payload) {
                self.inventory = Some(message.into_inventory());
            }
        }
        let events = net.drain_combat_events();
        self.on_combat(net.player(), &events);
        for payload in net.drain_extensions_of(RESULT_KIND) {
            let Ok(result) = serde_json::from_value::<ActionResult>(payload) else {
                continue;
            };
            let Some(i) = self.pending.iter().position(|p| p.seq == result.seq) else {
                continue;
            };
            let pending = self.pending.remove(i);
            if result.accepted {
                for door in self.doors.values_mut().filter(|d| d.seq == result.seq) {
                    door.accepted = Some(result.tick);
                }
                if let Some(carry) = self.carry.as_mut().filter(|c| c.seq == result.seq) {
                    carry.accepted = Some(result.tick);
                }
                self.finish(&pending, None);
            } else {
                self.roll_back(result.seq);
                self.finish(&pending, Some(result.reason.unwrap_or_default()));
            }
        }
    }

    fn roll_back(&mut self, seq: u32) {
        for door in self.doors.values_mut().filter(|d| d.seq == seq) {
            door.goal = None;
        }
        self.taken.retain(|_, s| *s != seq);
        if self.carry.is_some_and(|c| c.seq == seq) {
            self.carry = None;
        }
    }

    fn apply_doors(&mut self, net: &NetClient, world: &mut World, dt: f32) {
        let now = net.display_tick();
        let step = f64::from(net.step_seconds().max(1e-3));
        self.doors.retain(|id, d| {
            let Some(entity) = net.mirror_entity(*id) else {
                return false;
            };
            let (Some(door), Some(mut t)) = (
                world.get::<NavDoor>(entity).copied(),
                world.get::<Transform3d>(entity).copied(),
            ) else {
                return false;
            };
            // `t` vient d'être écrit par `sync_world` : le battant tel que le serveur le montre.
            let server = door.openness(&t, d.rest);
            // Le serveur a eu le temps d'aller au bout du geste : son état fait foi.
            if let (Some(tick), Some(now)) = (d.accepted, now)
                && now > f64::from(tick) + f64::from(door.open_seconds) / step + 2.0
            {
                d.goal = None;
            }
            let goal = d.goal.unwrap_or(server);
            let max = dt / door.open_seconds.max(0.01);
            d.shown += (goal - d.shown).clamp(-max, max);
            if d.goal.is_none() && (d.shown - server).abs() < 1e-3 {
                return false;
            }
            door.place(&mut t, d.rest, d.shown);
            world.entity_mut(entity).insert(t);
            true
        });
    }

    fn apply_taken(&mut self, net: &NetClient, world: &mut World) {
        // Accepté : l'entité disparaît du serveur, l'objet reste caché jusque-là.
        self.taken.retain(|id, _| net.mirror_entity(*id).is_some());
        for entity in self.taken.keys().filter_map(|id| net.mirror_entity(*id)) {
            if let Some(mut t) = world.get_mut::<Transform3d>(entity) {
                t.scale = Vec3::ZERO;
            } else if let Some(mut t) = world.get_mut::<Transform>(entity) {
                t.scale = Vec2::ZERO;
            }
        }
    }

    fn apply_carry(&mut self, net: &NetClient, world: &mut World, dt: f32) {
        let Some(player) = net.player() else {
            return;
        };
        // Objet pris autrement (échange avec un joueur VR) : porté sans retard lui aussi.
        if self.carry.is_none()
            && let Some(target) = self.holding(net, world, player)
        {
            self.carry = Some(Carry {
                target,
                seq: 0,
                accepted: Some(0),
                dropped: None,
                shown: true,
                age: 0.0,
            });
        }
        let Some(carry) = self.carry.as_mut() else {
            return;
        };
        let (Some(object), Some(avatar)) =
            (net.mirror_entity(carry.target), net.mirror_entity(player))
        else {
            self.carry = None;
            return;
        };
        let mine = world
            .get::<Held>(object)
            .is_some_and(|h| h.holder == player && h.slot == HoldSlot::Carry);
        // Les positions montrent l'effet de l'accord en deux ticks ; `Held`, un composant,
        // n'est comparé que de temps en temps et peut arriver plus tard.
        let wait = if carry.dropped.is_some() {
            2.0
        } else {
            HELD_TICKS
        };
        let settled = carry
            .accepted
            .zip(net.display_tick())
            .is_some_and(|(tick, now)| now > f64::from(tick) + wait);
        let Some(mut t) = world.get::<Transform3d>(object).copied() else {
            self.carry = None;
            return;
        };
        carry.age += dt;
        let by_hand = self.hands && may_fit_hand(world.get::<Model3d>(object), t.scale);
        if by_hand && carry.dropped.is_some() {
            // La main s'ouvre et l'objet tombe : le serveur le montre.
            self.carry = None;
            return;
        }
        if let Some(at) = carry.dropped {
            if settled {
                // Le serveur montre l'objet là où il l'a lâché : on le rejoint sans saut.
                let next = at.lerp(t.translation, (SETTLE_RATE * dt).min(1.0));
                if next.distance(t.translation) < 0.01 {
                    self.carry = None;
                    return;
                }
                carry.dropped = Some(next);
                t.translation = next;
            } else {
                t.translation = at;
            }
        } else {
            carry.shown |= mine;
            // Accord reçu mais objet pas encore montré dans nos bras : le composant est en route
            // sur une connexion lente. Le reposer un instant le ferait sauter en arrière.
            let late = carry
                .accepted
                .zip(net.display_tick())
                .is_some_and(|(tick, now)| now > f64::from(tick) + SHOWN_WITHIN * net.tick_rate());
            if settled && !mine && (carry.shown || late) {
                // Donné, volé ou lâché par le serveur.
                self.carry = None;
                return;
            }
            if by_hand && (carry.age < HAND_SECONDS || se_ecs::parent_of(world, object).is_some()) {
                return;
            }
            let Some(base) = world.get::<Transform3d>(avatar) else {
                return;
            };
            t.translation = carry_position(base.translation, base.rotation.y);
        }
        world.entity_mut(object).insert(t);
    }
}

/// Ce que rencontre un rayon dans le monde affiché.
struct Trace {
    distance: f32,
    /// Corps touché : identifiant réseau et partie.
    body: Option<(u32, BodyPart)>,
}

/// Même trajectoire que celle du serveur, sur ce que le joueur voit : corps à leur position et
/// dans leur pose affichées, décor du monde physique miroir.
fn trace(world: &mut World, avatar: Entity, origin: Vec3, dir: Vec3, range: f32) -> Trace {
    let ray = RayQuery3d {
        origin,
        dir,
        max_distance: range,
    };
    let bodies: Vec<(Entity, Option<u32>, Transform3d)> = world
        .query_filtered::<(Entity, Option<&NetId>, &Transform3d), With<Health>>()
        .iter(world)
        .filter(|(e, ..)| *e != avatar)
        .map(|(e, id, t)| (e, id.map(|id| id.0), *t))
        .collect();
    let mut hit = Trace {
        distance: range,
        body: None,
    };
    for (entity, id, t) in &bodies {
        let at = BodyAt {
            position: t.translation,
            yaw: t.rotation.y,
            clip: None,
            back: 0.0,
        };
        if let Some((distance, part)) = ray_body(world, *entity, &at, &ray)
            && distance < hit.distance
        {
            hit = Trace {
                distance,
                body: id.map(|id| (id, part)),
            };
        }
    }
    let filter = QueryFilter3d {
        layers: CollisionMask::ALL.without(CollisionLayer::Projectile),
        fixed_only: false,
        exclude: Some(avatar),
        ..QueryFilter3d::default()
    };
    if let Some(physics) = world.get_resource::<Physics3d>()
        && let Some(wall) = physics.cast_ray_where(
            &RayQuery3d {
                max_distance: hit.distance,
                ..ray
            },
            &filter,
            &|e| !bodies.iter().any(|(b, ..)| *b == e),
        )
    {
        hit = Trace {
            distance: wall.distance,
            body: None,
        };
    }
    hit
}

/// Point du monde sous le viseur : premier corps ou décor sur le rayon de la caméra, ou le
/// point à `range` mètres s'il n'y a rien.
pub fn aim_point(
    net: &NetClient,
    world: &mut World,
    camera: Vec3,
    dir: Vec3,
    range: f32,
) -> Option<Vec3> {
    let avatar = net.mirror_entity(net.player()?)?;
    let dir = dir.normalize_or_zero();
    Some(camera + dir * trace(world, avatar, camera, dir, range).distance)
}

/// Met les animations en boucle des entités du serveur à l'heure du tick affiché : tous les
/// joueurs, et le serveur quand il juge un tir, voient la même jambe devant.
pub fn sync_clips(net: &NetClient, world: &mut World) {
    let Some(tick) = net.display_tick() else {
        return;
    };
    let rate = f64::from(net.step_seconds().max(1e-3)).recip();
    let mut query = world.query::<(&NetId, &mut Animator)>();
    for (id, mut animator) in query.iter_mut(world) {
        if animator.looping {
            animator.time = clip_seconds(id.0, tick, rate) * animator.speed;
        }
    }
}

/// Départ affiché de la balle : devant le haut du corps en 3D, au centre en 2D.
fn muzzle(world: &World, avatar: Entity) -> Option<Vec3> {
    if let Some(t) = world.get::<Transform3d>(avatar) {
        let forward = Quat::from_rotation_y(t.rotation.y.to_radians()) * Vec3::NEG_Z;
        return Some(t.translation + Vec3::Y * 1.45 + forward * 0.45);
    }
    let t = world.get::<Transform>(avatar)?;
    Some(Vec3::new(t.translation.x, 0.0, -t.translation.y))
}

/// Lumière au départ, trait de la balle : quelques centièmes de seconde.
fn spawn_effects(world: &mut World, from: Vec3, to: Vec3, flat: bool) {
    let effect = ShotEffect {
        left: FLASH_SECONDS,
    };
    let path = to - from;
    let length = path.length();
    if length < 1e-3 {
        return;
    }
    if flat {
        let mut sprite = Sprite::new("@white");
        sprite.size = Vec2::new(length, 0.05);
        sprite.color = [1.0, 0.85, 0.4, 0.9];
        let middle = (from + to) * 0.5;
        world.spawn((
            effect,
            sprite,
            Transform {
                translation: Vec2::new(middle.x, -middle.z),
                rotation: (-path.z).atan2(path.x),
                ..Transform::default()
            },
        ));
        return;
    }
    world.spawn((
        effect,
        PointLight {
            color: [1.0, 0.75, 0.4],
            intensity: 12.0,
            range: 6.0,
            shadows: false,
            ..PointLight::default()
        },
        Transform3d {
            translation: from,
            ..Transform3d::IDENTITY
        },
    ));
    let dir = path / length;
    let yaw = (-dir.x).atan2(-dir.z).to_degrees();
    let pitch = dir.y.clamp(-1.0, 1.0).asin().to_degrees();
    let mut tracer = Model3d::new("@cube");
    tracer.tint = [1.0, 0.85, 0.45, 1.0];
    world.spawn((
        effect,
        tracer,
        Transform3d {
            translation: (from + to) * 0.5,
            rotation: Vec3::new(pitch, yaw, 0.0),
            scale: Vec3::new(0.012, 0.012, length),
            ..Transform3d::IDENTITY
        },
    ));
}
