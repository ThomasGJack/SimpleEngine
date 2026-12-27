//! Ce qu'un joueur porte passe par ses mains (phase 201) : « prendre » et « lâcher » restent des
//! demandes au serveur, la main va chercher l'objet, se ferme dessus et le garde.

use glam::Vec3;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{EntityId, Model3d, Transform3d};
use se_hands::{Act, Hands, Order, liftable};
use se_net::NetId;
use se_xr::{ByHand, Held, HoldSlot, may_fit_hand};

/// L'objet est dans une main : elle le lâchera elle-même.
pub(crate) fn holds(world: &World, object: Entity) -> bool {
    world.get::<ByHand>(object) == Some(&ByHand::Taken)
}

/// Accorde les mains des avatars avec ce que les joueurs portent. À appeler à chaque tick, après
/// les demandes des joueurs.
pub(crate) fn follow(world: &mut World) {
    let mut carried: Vec<(Entity, EntityId, Option<u32>, Option<ByHand>)> = world
        .query::<(Entity, &EntityId, Option<&Held>, Option<&ByHand>)>()
        .iter(world)
        .filter(|(_, _, held, by)| by.is_some() || held.is_some_and(|h| h.slot == HoldSlot::Carry))
        .map(|(e, id, held, by)| {
            let holder = held.filter(|h| h.slot == HoldSlot::Carry);
            (e, *id, holder.map(|h| h.holder), by.copied())
        })
        .collect();
    if carried.is_empty() {
        return;
    }
    carried.sort_unstable_by_key(|c| c.1);
    for (object, id, holder, by) in carried {
        let avatar = holder.and_then(|h| avatar_of(world, h));
        let Some(avatar) = avatar else {
            // Lâché, donné à une main VR ou porteur parti : la main qui le tenait s'ouvre.
            let_go(world, id.0);
            world.entity_mut(object).remove::<ByHand>();
            continue;
        };
        match by {
            None => {
                let size = world
                    .get::<Transform3d>(object)
                    .map_or(Vec3::ONE, |t| t.scale);
                let able = (may_fit_hand(world.get::<Model3d>(object), size)
                    || liftable(world, avatar, object))
                    && world.get::<EntityId>(avatar).is_some()
                    && world.get::<Model3d>(avatar).is_some()
                    && se_anim::hand_place(world, avatar, true).is_some();
                let state = if able {
                    ask(world, avatar, id.0);
                    ByHand::Asked
                } else {
                    ByHand::Refused
                };
                world.entity_mut(object).insert(state);
            }
            Some(ByHand::Asked) => {
                let hands = world.get::<Hands>(avatar);
                if hands.is_some_and(|h| h.side_of(id.0).is_some()) {
                    world.entity_mut(object).insert(ByHand::Taken);
                } else if !hands.is_some_and(|h| h.wants(id.0)) {
                    // Trop gros, trop loin : porté devant soi.
                    world.entity_mut(object).insert(ByHand::Refused);
                }
            }
            Some(ByHand::Taken) => {
                let kept = world
                    .get::<Hands>(avatar)
                    .is_some_and(|h| h.side_of(id.0).is_some());
                if !kept {
                    // Il a glissé, ou un script l'a donné : le joueur ne le porte plus.
                    world.entity_mut(object).remove::<(ByHand, Held)>();
                }
            }
            Some(ByHand::Refused) => {}
        }
    }
}

fn avatar_of(world: &mut World, holder: u32) -> Option<Entity> {
    world
        .query::<(Entity, &NetId)>()
        .iter(world)
        .find(|(_, id)| id.0 == holder)
        .map(|(e, _)| e)
}

fn ask(world: &mut World, avatar: Entity, item: u64) {
    let mut hands = world.get::<Hands>(avatar).cloned().unwrap_or_default();
    hands.steady = true;
    hands.orders.push(Order {
        hand: None,
        act: Act::Take { item, grip: None },
    });
    world.entity_mut(avatar).insert(hands);
}

/// La main qui tient `item` le lâche ; celle qui allait le chercher y renonce.
fn let_go(world: &mut World, item: u64) {
    for mut hands in world.query::<&mut Hands>().iter_mut(world) {
        if let Some(side) = hands.side_of(item) {
            let known = |o: &Order| o.hand == Some(side) && o.act == Act::Drop;
            if !hands.orders.iter().any(known) {
                hands.orders.insert(
                    0,
                    Order {
                        hand: Some(side),
                        act: Act::Drop,
                    },
                );
            }
        } else if hands.wants(item) {
            hands.give_up(item);
        }
    }
}
