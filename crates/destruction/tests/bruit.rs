//! Bruit de la casse : ce que l'on entend quand un objet se brise, sans script ni fichier.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_audio::contact::{ContactSound, WorldSound, WorldSoundKind, WorldSounds};
use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_destruction::{
    HitRequest, ObjectKind, ObjectRequest, hit, install_physics_with_destruction, object_command,
};
use se_ecs::{RealMaterial, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, Physics3dConfig};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_liquid::install_liquids(&mut e);
    install_physics_with_destruction(&mut e, Physics3dConfig::default());
    se_audio::contact::install_world_sounds(&mut e).unwrap();
    e.world.spawn((
        Transform3d::from_xyz(0.0, -0.5, 0.0),
        Collider3d::new(ColliderShape3d::Box {
            half_extents: glam::Vec3::new(50.0, 0.5, 50.0),
        }),
        RealMaterial {
            material: "concrete".into(),
            finish: "raw".into(),
            wet: false,
        },
    ));
    e
}

fn place(e: &mut Engine, request: ObjectRequest) -> EntityId {
    let registry = e.registry.clone();
    let plan = object_command(&mut e.world, &registry, request).unwrap();
    plan.command.apply_forward(&mut e.world, &registry).unwrap();
    plan.id
}

fn strike(e: &mut Engine, id: EntityId) {
    let request = HitRequest {
        id: Some(id),
        speed: Some(12.0),
        mass: Some(5.0),
        ..HitRequest::default()
    };
    assert_eq!(hit(&mut e.world, &request).unwrap()["breaks"], true);
}

/// Sons des `ticks` suivants.
fn listen(e: &mut Engine, ticks: u32) -> Vec<WorldSound> {
    let mut heard = Vec::new();
    for _ in 0..ticks {
        e.run_ticks(1);
        heard.extend_from_slice(e.world.resource::<WorldSounds>().this_tick());
    }
    heard
}

#[test]
fn a_window_shatters_then_its_shards_tinkle_on_the_floor() {
    let mut e = engine();
    let id = place(
        &mut e,
        ObjectRequest {
            kind: Some(ObjectKind::Pane),
            ..ObjectRequest::default()
        },
    );
    listen(&mut e, 5);
    strike(&mut e, id);
    let heard = listen(&mut e, 60);
    let breaks: Vec<_> = heard
        .iter()
        .filter(|s| s.kind == WorldSoundKind::Break)
        .collect();
    let first = breaks.first().expect("aucun bruit de casse");
    println!("{first:?}");
    assert_eq!(first.bodies[0].material, "glass");
    assert_eq!(first.source, Some(id));
    assert!(first.level > 80.0 && first.level < 130.0, "{first:?}");
    let burst = first.burst.unwrap();
    assert!(burst.pieces > 1 && burst.energy > 0.0);
    // L'éclat type est bien plus petit que la vitre, et de la même épaisseur.
    let [shard, whole] = first.bodies.clone().map(|b| b.outline);
    assert!(shard.volume() < 0.5 * whole.volume());
    // Chaque éclat qui tombe tinte à sa taille, pas comme une dalle de vingt mètres.
    let falls: Vec<_> = heard
        .iter()
        .filter(|s| s.kind == WorldSoundKind::Impact)
        .filter_map(|s| s.bodies.iter().find(|b| b.material == "glass"))
        .collect();
    assert!(falls.len() > 3, "{} éclats entendus", falls.len());
    assert!(falls.iter().all(|b| b.outline.volume() < whole.volume()));
    // Tous n'ont pas la même taille.
    assert!(falls.iter().any(|b| b.outline != falls[0].outline));
}

#[test]
fn a_muted_object_breaks_in_silence_and_a_repaired_one_is_whole_again() {
    let mut e = engine();
    let request = || ObjectRequest {
        kind: Some(ObjectKind::Pane),
        ..ObjectRequest::default()
    };
    let id = place(&mut e, request());
    let entity = entity_by_id(&mut e.world, id).unwrap();
    let whole = se_audio::contact::sounding_body(&e.world, entity).unwrap();
    e.world.entity_mut(entity).insert(ContactSound {
        volume: 0.0,
        ..ContactSound::default()
    });
    listen(&mut e, 2);
    strike(&mut e, id);
    assert!(listen(&mut e, 40).is_empty());
    e.world.entity_mut(entity).remove::<ContactSound>();
    place(
        &mut e,
        ObjectRequest {
            id: Some(id),
            repair: true,
            ..ObjectRequest::default()
        },
    );
    listen(&mut e, 2);
    let again = se_audio::contact::sounding_body(&e.world, entity).unwrap();
    assert_eq!(again, whole);
}
