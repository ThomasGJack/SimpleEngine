//! Phase 138 : un tir accepté dépose un bruit que les PNJ entendent ; un tir refusé, non.
#![allow(clippy::unwrap_used)]

use bevy_ecs::prelude::World;
use glam::Vec2;
use se_combat::{Combat, CombatConfig, Health};
use se_command::{EntityId, Noises};
use se_ecs::Transform;
use se_net::{FireRequest, NetId};

#[test]
fn a_shot_is_heard_and_a_refused_one_is_not() {
    let mut world = World::new();
    world.spawn((
        EntityId(9),
        NetId(1),
        Transform::from_xy(3.0, 0.0),
        Health::full(100.0),
    ));
    let mut combat = Combat::new(CombatConfig::new(20.0));
    for tick in 1..=20 {
        combat.record(tick, &mut world);
    }
    let mut request = FireRequest {
        shooter: 1,
        client_id: 0,
        seq: 1,
        aim: Vec2::new(3.0, 5.0),
        aim_height: None,
        render_tick: 19.0,
        received_tick: 0,
    };
    combat.resolve(&mut world, &request, 20);
    // Même tick : refusé par la cadence, donc aucun bruit de plus.
    request.seq = 2;
    combat.resolve(&mut world, &request, 20);
    let noises = world.resource::<Noises>();
    let (_, heard) = noises.pending();
    assert_eq!(heard.len(), 1, "{heard:?}");
    assert_eq!(heard[0].kind, "shot");
    assert_eq!(heard[0].source, Some(EntityId(9)));
    assert_eq!(heard[0].position.x, 3.0);
    assert!(heard[0].loudness > 120.0);
}
