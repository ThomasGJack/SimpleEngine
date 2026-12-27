//! Côté serveur (autoritaire) : applique les poses VR reçues après validation, décide des
//! saisies, des dons et des téléportations, et fait suivre les objets tenus.

use std::collections::BTreeMap;

use glam::Vec3;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Transform, Transform3d};
use se_net::{ExtensionMessage, NetId, NetPose, NetServer};

use crate::grab::{
    ByHand, GIVE_REACH, Grabbable, Held, HoldSlot, USE_REACH, carry_position, nearest_within,
};
use crate::rig::{MAX_RIG_DISTANCE, RIG_MESSAGE_KIND, RigMessage, USE_MESSAGE_KIND, XrRig};
use crate::{Hand, PRESS_THRESHOLD};

/// Ce que le serveur a décidé pendant un tick (journal, tests, outils).
#[derive(Debug, Clone, PartialEq)]
pub enum XrEvent {
    /// Un joueur a pris un objet (`from` : joueur qui le tenait avant).
    Grabbed {
        /// Joueur.
        holder: u32,
        /// Objet (entité).
        object: Entity,
        /// Où il le tient.
        slot: HoldSlot,
        /// Ancien porteur.
        from: Option<u32>,
    },
    /// Un objet a été lâché.
    Released {
        /// Joueur.
        holder: u32,
        /// Objet.
        object: Entity,
    },
    /// Téléportation acceptée.
    Teleported {
        /// Joueur.
        player: u32,
        /// Départ.
        from: Vec3,
        /// Arrivée (devant le mur si le trajet en rencontre un).
        to: Vec3,
    },
    /// Message refusé (pose aberrante, téléportation trop loin…).
    Rejected {
        /// Joueur.
        player: u32,
        /// Raison lisible.
        reason: String,
    },
}

/// Identifiant du joueur d'une scène locale ([`XrServer::tick_local`]).
pub const LOCAL_PLAYER: u32 = 0;

/// État VR du serveur.
#[derive(Debug, Clone)]
pub struct XrServer {
    /// Portée maximale d'une téléportation (m).
    pub teleport_range: f32,
    /// Distance de téléportation regagnée par seconde, en multiples de la vitesse de marche :
    /// un client modifié qui se téléporte sans arrêt ne va pas plus vite que ça.
    pub teleport_recharge: f32,
    /// Distance de téléportation déjà dépensée, par joueur (m).
    spent: BTreeMap<u32, f32>,
    /// Poignées au tick précédent, par joueur.
    grips: BTreeMap<u32, [bool; 2]>,
    /// Décisions depuis le dernier `drain_events`.
    events: Vec<XrEvent>,
}

impl Default for XrServer {
    fn default() -> Self {
        Self {
            teleport_range: 12.0,
            teleport_recharge: 2.0,
            spent: BTreeMap::new(),
            grips: BTreeMap::new(),
            events: Vec::new(),
        }
    }
}

fn avatars(world: &mut World) -> BTreeMap<u32, Entity> {
    world
        .query::<(Entity, &NetId)>()
        .iter(world)
        .map(|(e, id)| (id.0, e))
        .collect()
}

fn grabbables(world: &mut World) -> Vec<(Vec3, f32, Entity)> {
    let mut list: Vec<(Vec3, f32, Entity)> = world
        .query::<(Entity, &Grabbable, &Transform3d)>()
        .iter(world)
        .map(|(e, g, t)| (t.translation, g.reach, e))
        .collect();
    list.sort_by_key(|(_, _, e)| *e);
    list
}

impl XrServer {
    /// Décisions prises depuis le dernier appel.
    pub fn drain_events(&mut self) -> Vec<XrEvent> {
        std::mem::take(&mut self.events)
    }

    /// Un tick : lit les messages VR et « use » reçus, puis fait suivre les objets tenus.
    /// À appeler au pas fixe, après `NetServer::apply_inputs` et avant `NetServer::send`.
    pub fn tick(&mut self, net: &mut NetServer, world: &mut World) {
        let rigs = net.drain_extensions_of(RIG_MESSAGE_KIND);
        let uses = net.drain_extensions_of(USE_MESSAGE_KIND);
        let avatars = avatars(world);
        let config = net.config();
        let regained =
            config.player_speed * self.teleport_recharge / config.tick_rate.max(1.0) as f32;
        self.spent.retain(|_, spent| {
            *spent -= regained;
            *spent > 0.0
        });
        // Trajet à la hauteur du départ ; le serveur pose ensuite le joueur au sol.
        let path = |world: &World, from: Vec3, to: Vec3| {
            let pose = |p: Vec3| NetPose {
                transform: Transform::from_xy(p.x, -p.z),
                height: from.y,
                ..NetPose::default()
            };
            let end = net
                .walk_towards(world, pose(from), pose(to))
                .transform
                .translation;
            Vec3::new(end.x, to.y, -end.y)
        };
        // Dernier message de pose de chaque joueur (ordre d'arrivée).
        let mut latest: BTreeMap<u32, RigMessage> = BTreeMap::new();
        for m in rigs {
            match serde_json::from_value::<RigMessage>(m.payload.clone()) {
                Ok(rig) => {
                    if latest.get(&m.net_id).is_none_or(|old| rig.tick >= old.tick) {
                        latest.insert(m.net_id, rig);
                    }
                }
                Err(e) => self.reject(m.net_id, format!("pose VR illisible : {e}")),
            }
        }
        for (player, rig) in latest {
            if let Some(&avatar) = avatars.get(&player) {
                self.apply_rig(world, player, avatar, &rig, &path);
            }
        }
        for m in uses {
            self.apply_use(world, &avatars, &m);
        }
        self.follow(world, &avatars);
    }

    /// Un tick sans réseau : la scène locale est sa propre autorité. `avatar` porte le
    /// `Transform3d` du joueur ; saisies, lâchers et téléportation suivent les mêmes règles
    /// que sur un serveur.
    pub fn tick_local(&mut self, world: &mut World, avatar: Entity, rig: &RigMessage) {
        self.spent.clear();
        self.apply_rig(world, LOCAL_PLAYER, avatar, rig, &|_, _, to| to);
        self.follow(world, &BTreeMap::from([(LOCAL_PLAYER, avatar)]));
    }

    fn reject(&mut self, player: u32, reason: String) {
        self.events.push(XrEvent::Rejected { player, reason });
    }

    fn apply_rig(
        &mut self,
        world: &mut World,
        player: u32,
        avatar: Entity,
        rig: &RigMessage,
        path: &dyn Fn(&World, Vec3, Vec3) -> Vec3,
    ) {
        let Some(mut base) = world.get::<Transform3d>(avatar).copied() else {
            return;
        };
        let poses = [rig.head, rig.hands[0], rig.hands[1]];
        if let Some(bad) = poses
            .iter()
            .find(|p| !p.is_valid() || p.position.length() > MAX_RIG_DISTANCE)
        {
            self.reject(
                player,
                format!(
                    "pose VR refusée : {:?} à {:.1} m de l'avatar ({MAX_RIG_DISTANCE} m au plus)",
                    bad.position,
                    bad.position.length()
                ),
            );
            return;
        }
        if let Some(to) = rig.teleport {
            let from = base.translation;
            let flat = Vec3::new(to.x - from.x, 0.0, to.z - from.z);
            let spent = self.spent.get(&player).copied().unwrap_or_default();
            if to.is_finite() && flat.length() <= self.teleport_range - spent {
                let to = path(world, from, to);
                self.spent.insert(player, spent + flat.length());
                base.translation = to;
                world.entity_mut(avatar).insert(base);
                self.events.push(XrEvent::Teleported { player, from, to });
            } else {
                self.reject(
                    player,
                    format!(
                        "téléportation refusée : {:.1} m ({:.1} m au plus pour l'instant)",
                        flat.length(),
                        self.teleport_range - spent
                    ),
                );
            }
        }
        let world_pose = |p: crate::XrPose| crate::XrPose {
            position: base.translation + p.position,
            orientation: p.orientation,
        };
        let grips = [rig.grip[0] > PRESS_THRESHOLD, rig.grip[1] > PRESS_THRESHOLD];
        let state = XrRig {
            head: world_pose(rig.head),
            hands: [world_pose(rig.hands[0]), world_pose(rig.hands[1])],
            grips,
            tick: rig.tick,
        };
        world.entity_mut(avatar).insert(state);
        let before = self.grips.insert(player, grips).unwrap_or([false; 2]);
        for hand in Hand::BOTH {
            let i = hand.index();
            if grips[i] && !before[i] {
                self.grab_with_hand(world, player, hand, state.hands[i].position);
            } else if !grips[i] && before[i] {
                self.release(world, player, HoldSlot::Hand(hand));
            }
        }
    }

    fn grab_with_hand(&mut self, world: &mut World, player: u32, hand: Hand, at: Vec3) {
        let candidates = grabbables(world);
        let Some(object) = nearest_within(at, 0.0, &candidates) else {
            return;
        };
        let slot = HoldSlot::Hand(hand);
        let from = world.get::<Held>(object).map(|h| h.holder);
        world.entity_mut(object).insert(Held {
            holder: player,
            slot,
        });
        self.events.push(XrEvent::Grabbed {
            holder: player,
            object,
            slot,
            from: from.filter(|f| *f != player),
        });
    }

    fn release(&mut self, world: &mut World, player: u32, slot: HoldSlot) {
        let held: Vec<Entity> = world
            .query::<(Entity, &Held)>()
            .iter(world)
            .filter(|(_, h)| h.holder == player && h.slot == slot)
            .map(|(e, _)| e)
            .collect();
        for object in held {
            world.entity_mut(object).remove::<Held>();
            self.events.push(XrEvent::Released {
                holder: player,
                object,
            });
        }
    }

    /// « use » d'un joueur PC : donner l'objet porté à une main VR tendue et serrée, sinon
    /// prendre l'objet le plus proche (posé, ou tendu par un joueur VR).
    fn apply_use(
        &mut self,
        world: &mut World,
        avatars: &BTreeMap<u32, Entity>,
        m: &ExtensionMessage,
    ) {
        let player = m.net_id;
        let Some(&avatar) = avatars.get(&player) else {
            return;
        };
        if self.give_or_drop(world, avatars, player).is_some() {
            return;
        }
        let Some(base) = world.get::<Transform3d>(avatar).copied() else {
            return;
        };
        let chest = base.translation + Vec3::Y * 1.0;
        let candidates = grabbables(world);
        if let Some(object) = nearest_within(chest, USE_REACH, &candidates) {
            self.carry(world, player, object);
        }
    }

    /// Objet porté devant lui par un joueur PC.
    #[must_use]
    pub fn carried(world: &mut World, player: u32) -> Option<Entity> {
        world
            .query::<(Entity, &Held)>()
            .iter(world)
            .find(|(_, h)| h.holder == player && h.slot == HoldSlot::Carry)
            .map(|(e, _)| e)
    }

    /// Met `object` dans les bras de `player` (portée déjà vérifiée par l'appelant).
    pub fn carry(&mut self, world: &mut World, player: u32, object: Entity) {
        let from = world.get::<Held>(object).map(|h| h.holder);
        world.entity_mut(object).insert(Held {
            holder: player,
            slot: HoldSlot::Carry,
        });
        self.events.push(XrEvent::Grabbed {
            holder: player,
            object,
            slot: HoldSlot::Carry,
            from: from.filter(|f| *f != player),
        });
    }

    /// Lâche ce que `player` a dans les bras, sans le donner à personne.
    pub fn drop_carried(&mut self, world: &mut World, player: u32) {
        self.release(world, player, HoldSlot::Carry);
    }

    /// L'objet porté passe à une main VR serrée et libre à portée, sinon il est lâché.
    /// `None` si `player` ne portait rien.
    pub fn give_or_drop(
        &mut self,
        world: &mut World,
        avatars: &BTreeMap<u32, Entity>,
        player: u32,
    ) -> Option<Entity> {
        let object = Self::carried(world, player)?;
        let at = world
            .get::<Transform3d>(object)
            .map_or(Vec3::ZERO, |t| t.translation);
        // Mains VR serrées et libres, à portée.
        let mut hands: Vec<(Vec3, f32, (u32, usize))> = Vec::new();
        for (other, entity) in avatars {
            if *other == player {
                continue;
            }
            if let Some(rig) = world.get::<XrRig>(*entity).copied() {
                for hand in Hand::BOTH {
                    if rig.grips[hand.index()] && !self.holds(world, *other, HoldSlot::Hand(hand)) {
                        hands.push((rig.hand(hand).position, GIVE_REACH, (*other, hand.index())));
                    }
                }
            }
        }
        if let Some((to, i)) = nearest_within(at, 0.0, &hands) {
            let slot = HoldSlot::Hand(Hand::BOTH[i]);
            world.entity_mut(object).insert(Held { holder: to, slot });
            self.events.push(XrEvent::Grabbed {
                holder: to,
                object,
                slot,
                from: Some(player),
            });
        } else {
            self.release(world, player, HoldSlot::Carry);
        }
        Some(object)
    }

    fn holds(&self, world: &mut World, player: u32, slot: HoldSlot) -> bool {
        world
            .query::<&Held>()
            .iter(world)
            .any(|h| h.holder == player && h.slot == slot)
    }

    /// Les objets tenus suivent la main ou l'avatar ; ceux d'un joueur parti tombent.
    fn follow(&mut self, world: &mut World, avatars: &BTreeMap<u32, Entity>) {
        let held: Vec<(Entity, Held)> = world
            .query::<(Entity, &Held)>()
            .iter(world)
            .map(|(e, h)| (e, *h))
            .collect();
        for (object, h) in held {
            if matches!(
                world.get::<ByHand>(object),
                Some(ByHand::Asked | ByHand::Taken)
            ) && avatars.contains_key(&h.holder)
            {
                continue;
            }
            let target = avatars.get(&h.holder).and_then(|&avatar| match h.slot {
                HoldSlot::Hand(hand) => world.get::<XrRig>(avatar).map(|r| r.hand(hand).position),
                HoldSlot::Carry => world
                    .get::<Transform3d>(avatar)
                    .map(|t| carry_position(t.translation, t.rotation.y)),
            });
            match target {
                Some(p) => {
                    let mut t = world
                        .get::<Transform3d>(object)
                        .copied()
                        .unwrap_or_default();
                    t.translation = p;
                    world.entity_mut(object).insert(t);
                }
                None => {
                    world.entity_mut(object).remove::<Held>();
                    self.events.push(XrEvent::Released {
                        holder: h.holder,
                        object,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn jump(x: f32) -> RigMessage {
        RigMessage {
            teleport: Some(Vec3::new(x, 0.0, 0.0)),
            ..RigMessage::default()
        }
    }

    #[test]
    fn teleports_share_a_distance_budget_and_stop_at_walls() {
        let mut world = World::new();
        let avatar = world.spawn(Transform3d::IDENTITY).id();
        let mut xr = XrServer::default();
        let x = |world: &World| world.get::<Transform3d>(avatar).unwrap().translation.x;
        // Un mur en x = 11 : le trajet s'arrête devant.
        let path = |_: &World, _: Vec3, to: Vec3| Vec3::new(to.x.min(11.0), to.y, to.z);
        xr.apply_rig(&mut world, 7, avatar, &jump(8.0), &path);
        assert_eq!(x(&world), 8.0);
        // Il reste 4 m : une deuxième téléportation de 5 m est refusée, une de 4 m passe.
        xr.apply_rig(&mut world, 7, avatar, &jump(13.0), &path);
        assert_eq!(x(&world), 8.0);
        xr.apply_rig(&mut world, 7, avatar, &jump(12.0), &path);
        assert_eq!(x(&world), 11.0);
        let events = xr.drain_events();
        assert!(
            matches!(&events[1], XrEvent::Rejected { reason, .. } if reason.contains("4.0 m")),
            "{events:?}"
        );
    }
}
