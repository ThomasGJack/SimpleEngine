//! Demandes du MCP, de Luau et de l'éditeur : créer, frapper, réparer, régler, annuler.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use se_command::{Command, CommandHistory, CommandSource, EntityId, entity_by_id};
use se_core::Engine;
use se_destruction::{
    HitRequest, ObjectKind, ObjectRequest, Plan, SettingsRequest, SoftKind, SoftRequest,
    describe_state, hit, install_physics_with_destruction, object_command, settings_command,
    soft_command,
};
use se_physics::{ColliderShape3d, Physics3dConfig};
use serde_json::{Value, json};

fn engine() -> Engine {
    let mut e = Engine::new(20.0).unwrap();
    se_physics::register_physics3d_components(&mut e.registry).unwrap();
    se_destruction::register_destruction_components(&mut e.registry).unwrap();
    se_liquid::install_liquids(&mut e);
    install_physics_with_destruction(&mut e, Physics3dConfig::default());
    run(
        &mut e,
        Command::CreateEntity {
            id: None,
            components: [
                (
                    "Transform3d".to_owned(),
                    json!({ "translation": [0, -0.5, 0] }),
                ),
                (
                    "Collider3d".to_owned(),
                    json!({ "shape": { "box": { "half_extents": [50, 0.5, 50] } } }),
                ),
            ]
            .into_iter()
            .collect(),
            scene_order: None,
        },
    );
    e
}

fn run(e: &mut Engine, command: Command) {
    let registry = e.registry.clone();
    command.apply_forward(&mut e.world, &registry).unwrap();
}

fn object(e: &mut Engine, request: ObjectRequest) -> Result<Plan, String> {
    let registry = e.registry.clone();
    object_command(&mut e.world, &registry, request)
}

fn soft(e: &mut Engine, request: SoftRequest) -> Result<Plan, String> {
    let registry = e.registry.clone();
    soft_command(&mut e.world, &registry, request)
}

fn whole(e: &mut Engine, id: EntityId) -> Value {
    let entity = entity_by_id(&mut e.world, id).unwrap();
    json!(e.registry.serialize_entity(&e.world, entity).unwrap())
}

#[test]
fn every_ready_made_object_holds_then_breaks_then_is_repaired() {
    for kind in [
        ObjectKind::Wall,
        ObjectKind::Pane,
        ObjectKind::Floor,
        ObjectKind::Crate,
        ObjectKind::Vase,
        ObjectKind::Block,
    ] {
        let mut e = engine();
        let plan = object(
            &mut e,
            ObjectRequest {
                kind: Some(kind),
                ..ObjectRequest::default()
            },
        )
        .unwrap();
        let id = plan.id;
        run(&mut e, plan.command);
        e.run_ticks(40);
        let state = describe_state(&mut e.world, Some(id));
        assert_eq!(
            state["broken"],
            json!([]),
            "{kind:?} cède tout seul : {state}"
        );
        assert_eq!(state["problems"], json!([]), "{kind:?} : {state}");
        let before = whole(&mut e, id);

        // Une pichenette ne fait rien, un boulet casse.
        let tap = HitRequest {
            id: Some(id),
            speed: Some(0.05),
            mass: Some(0.01),
            ..HitRequest::default()
        };
        assert_eq!(hit(&mut e.world, &tap).unwrap()["breaks"], json!(false));
        let shot = HitRequest {
            id: Some(id),
            speed: Some(60.0),
            mass: Some(200.0),
            ..HitRequest::default()
        };
        let answer = hit(&mut e.world, &shot).unwrap();
        assert_eq!(answer["breaks"], json!(true), "{kind:?} : {answer}");
        e.run_ticks(2);
        let state = describe_state(&mut e.world, Some(id));
        assert_eq!(state["broken"].as_array().unwrap().len(), 1, "{kind:?}");
        assert_eq!(state["breaks"].as_array().unwrap().len(), 1, "{kind:?}");

        let plan = object(
            &mut e,
            ObjectRequest {
                id: Some(id),
                repair: true,
                ..ObjectRequest::default()
            },
        )
        .unwrap();
        run(&mut e, plan.command);
        e.run_ticks(1);
        let after = whole(&mut e, id);
        for name in ["Model3d", "RealMaterial", "Material3d", "Breakable"] {
            let mut old = before[name].clone();
            if name == "Breakable" {
                old["pieces"] = after[name]["pieces"].clone();
            }
            assert_eq!(after[name], old, "{kind:?} : {name}");
        }
        let (a, b) = (&after["Collider3d"], &before["Collider3d"]);
        assert_eq!(a["shape"], b["shape"], "{kind:?}");
        assert_eq!(a["density"], b["density"], "{kind:?}");
        assert!(after.get("Rubble").is_none());
    }
}

#[test]
fn one_undo_removes_or_restores_everything() {
    let mut e = engine();
    let registry = e.registry.clone();
    let mut history = CommandHistory::default();
    let plan = object(&mut e, ObjectRequest::default()).unwrap();
    let id = plan.id;
    history
        .execute(&mut e.world, &registry, CommandSource::Editor, plan.command)
        .unwrap();
    let before = whole(&mut e, id);
    let plan = object(
        &mut e,
        ObjectRequest {
            id: Some(id),
            material: Some("verre".into()),
            pieces: Some(50),
            ..ObjectRequest::default()
        },
    )
    .unwrap();
    history
        .execute(&mut e.world, &registry, CommandSource::Editor, plan.command)
        .unwrap();
    assert_eq!(whole(&mut e, id)["Breakable"]["pieces"], json!(50));
    history
        .undo(&mut e.world, &registry, CommandSource::Editor)
        .unwrap();
    assert_eq!(whole(&mut e, id), before);
    history
        .undo(&mut e.world, &registry, CommandSource::Editor)
        .unwrap();
    assert!(entity_by_id(&mut e.world, id).is_err());
}

#[test]
fn a_crate_becomes_soft_and_the_settings_stay_unique() {
    let mut e = engine();
    let plan = object(
        &mut e,
        ObjectRequest {
            kind: Some(ObjectKind::Crate),
            position: Some([0.0, 1.0, 0.0]),
            ..ObjectRequest::default()
        },
    )
    .unwrap();
    let id = plan.id;
    run(&mut e, plan.command);
    let refused = soft(
        &mut e,
        SoftRequest {
            id: Some(id),
            ..SoftRequest::default()
        },
    );
    assert!(refused.unwrap_err().contains("trop rigide"));
    let plan = soft(
        &mut e,
        SoftRequest {
            id: Some(id),
            material: Some("flexible_foam_very_light".into()),
            young: Some(0.05),
            ..SoftRequest::default()
        },
    )
    .unwrap();
    run(&mut e, plan.command);
    e.run_ticks(100);
    let state = describe_state(&mut e.world, Some(id));
    let line = &state["soft"][0];
    // Même taille qu'avant : le collider portait l'échelle.
    assert!(
        (line["size"][0].as_f64().unwrap() - 0.8).abs() < 0.02,
        "{state}"
    );
    assert!((line["volume_percent"].as_f64().unwrap() - 100.0).abs() < 3.0);

    for max in [100, 200] {
        let plan = settings_command(
            &mut e.world,
            SettingsRequest {
                max_debris: Some(max),
                ..SettingsRequest::default()
            },
        )
        .unwrap();
        run(&mut e, plan.command);
    }
    let mut query = e.world.query::<&se_destruction::DestructionSettings>();
    let all: Vec<u32> = query.iter(&e.world).map(|s| s.max_debris).collect();
    assert_eq!(all, [200]);
}

#[test]
fn mistakes_are_explained() {
    let mut e = engine();
    let mut fail = |r: ObjectRequest| object(&mut e, r).unwrap_err();
    let steel = fail(ObjectRequest {
        material: Some("steel".into()),
        ..ObjectRequest::default()
    });
    assert!(steel.contains("steel") || steel.contains("cier"), "{steel}");
    let size = fail(ObjectRequest {
        size: Some([0.0, 1.0, 1.0]),
        ..ObjectRequest::default()
    });
    assert!(size.contains("size"), "{size}");
    let missing = fail(ObjectRequest {
        id: Some(EntityId(999)),
        ..ObjectRequest::default()
    });
    assert!(missing.contains("999"), "{missing}");
}

#[test]
fn a_soft_cylinder_keeps_its_shape_when_resized() {
    let mut e = engine();
    let plan = soft(
        &mut e,
        SoftRequest {
            shape: Some(SoftKind::Cylinder),
            size: Some([0.6, 0.4, 0.6]),
            material: Some("mousse".to_owned()),
            position: Some([0.0, 1.0, 0.0]),
            ..SoftRequest::default()
        },
    )
    .unwrap();
    let id = plan.id;
    run(&mut e, plan.command);
    e.run_ticks(100);
    let plan = soft(
        &mut e,
        SoftRequest {
            id: Some(id),
            size: Some([0.8, 0.4, 0.8]),
            ..SoftRequest::default()
        },
    )
    .unwrap();
    run(&mut e, plan.command);
    let entity = entity_by_id(&mut e.world, id).unwrap();
    let body = e.world.get::<se_destruction::SoftBody>(entity).unwrap();
    assert!(
        matches!(body.shape, ColliderShape3d::Cylinder { radius, half_height }
            if (radius - 0.4).abs() < 1e-5 && (half_height - 0.2).abs() < 1e-5),
        "{:?}",
        body.shape
    );
}

#[test]
fn a_hollow_crate_carries_two_others() {
    let mut e = engine();
    let ids: Vec<EntityId> = (0..3)
        .map(|k| {
            let plan = object(
                &mut e,
                ObjectRequest {
                    kind: Some(ObjectKind::Crate),
                    position: Some(
                        serde_json::from_value(json!([0.0, 0.8 * f64::from(k), 0.0])).unwrap(),
                    ),
                    ..ObjectRequest::default()
                },
            )
            .unwrap();
            run(&mut e, plan.command);
            plan.id
        })
        .collect();
    e.run_ticks(60);
    for id in &ids {
        let state = whole(&mut e, *id);
        assert!(state.get("Breakable").is_some(), "{state}");
        let entity = entity_by_id(&mut e.world, *id).unwrap();
        let mass = e.world.resource::<se_physics::Physics3d>().mass_of(entity);
        // Six planches de 2 cm : une trentaine de kilos, pas 200.
        assert!(mass.is_some_and(|m| (20.0..45.0).contains(&m)), "{mass:?}");
    }
}

#[test]
fn an_object_struck_again_and_again_is_announced_once() {
    let mut e = engine();
    e.world.insert_resource(se_command::Signals::default());
    let plan = object(
        &mut e,
        ObjectRequest {
            kind: Some(ObjectKind::Wall),
            ..ObjectRequest::default()
        },
    )
    .unwrap();
    run(&mut e, plan.command);
    let strike = |e: &mut Engine| {
        for _ in 0..4 {
            hit(
                &mut e.world,
                &HitRequest {
                    id: Some(plan.id),
                    speed: Some(30.0),
                    mass: Some(200.0),
                    ..HitRequest::default()
                },
            )
            .unwrap();
            e.run_ticks(2);
        }
        e.world.resource::<se_command::Signals>().last_seq()
    };
    assert_eq!(strike(&mut e), 1);
    // Réparé, il peut casser de nouveau.
    let repair = object(
        &mut e,
        ObjectRequest {
            id: Some(plan.id),
            repair: true,
            ..ObjectRequest::default()
        },
    )
    .unwrap();
    run(&mut e, repair.command);
    e.run_ticks(2);
    assert_eq!(strike(&mut e), 2);
}
