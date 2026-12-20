//! Tests du monde modifiable : construction (soutien, rotation, démolition), meubles,
//! creuser, planter, abattre, permissions (propriétaire, colocataires, clés), undo via
//! `CommandHistory`, photographie/rechargement.

#![allow(clippy::unwrap_used)]

use se_building::{
    Actor, BuildError, BuildRequest, GroundEditor, HeightGrid, ObjectKind, PieceKind, PlantStage,
    Rights, Tree, TreeState, WorldObjects, apply, install_engine, load_objects, plan,
    replay_ground_edits, snapshot,
};
use se_command::{CommandHistory, CommandSource};
use se_core::Engine;

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    install_engine(&mut engine).unwrap();
    engine
}

fn req(engine: &mut Engine, who: &Actor, r: BuildRequest) -> Result<u64, BuildError> {
    apply(&mut engine.world, &engine.registry, who, &r).map(|o| o.uid.unwrap_or(0))
}

fn place(kind: PieceKind, cell: [i32; 3], rotation: u8) -> BuildRequest {
    BuildRequest::Place {
        kind,
        cell,
        rotation,
    }
}

fn alice() -> Actor {
    Actor::Player("alice".into())
}

/// Parcelle (0,0)-(3,3) à alice.
fn with_parcel(engine: &mut Engine) -> u64 {
    req(
        engine,
        &Actor::System,
        BuildRequest::CreateProperty {
            name: "maison d'alice".into(),
            min: [0, 0],
            max: [3, 3],
            owner: Some("alice".into()),
        },
    )
    .unwrap()
}

#[test]
fn build_house_with_support_rules() {
    let mut e = engine();
    with_parcel(&mut e);
    let a = alice();
    // Mur sans fondation : refus lisible.
    let err = req(&mut e, &a, place(PieceKind::Wall, [0, 0, 0], 0)).unwrap_err();
    assert!(matches!(err, BuildError::Unsupported(_)), "{err}");
    assert!(err.to_string().contains("fondation"), "{err}");
    // Fondation hors niveau 0 refusée.
    assert!(req(&mut e, &a, place(PieceKind::Foundation, [0, 1, 0], 0)).is_err());
    let f = req(&mut e, &a, place(PieceKind::Foundation, [0, 0, 0], 0)).unwrap();
    // Murs sur les 4 côtés (rotation = côté), dont une porte et une fenêtre.
    req(&mut e, &a, place(PieceKind::Wall, [0, 0, 0], 0)).unwrap();
    let door = req(&mut e, &a, place(PieceKind::Door, [0, 0, 0], 1)).unwrap();
    req(&mut e, &a, place(PieceKind::Window, [0, 0, 0], 2)).unwrap();
    let w3 = req(&mut e, &a, place(PieceKind::Wall, [0, 0, 0], 3)).unwrap();
    // Même emplacement : occupé.
    let err = req(&mut e, &a, place(PieceKind::Wall, [0, 0, 0], 3)).unwrap_err();
    assert!(matches!(err, BuildError::Occupied(_)), "{err}");
    // Rotation invalide.
    assert!(matches!(
        req(&mut e, &a, place(PieceKind::Wall, [0, 0, 0], 4)),
        Err(BuildError::Invalid(_))
    ));
    // Toit au niveau 1 porté par les murs (la case (1, 1, 0) touche la porte côté est),
    // puis un toit en porte-à-faux d'une case.
    let roof = req(&mut e, &a, place(PieceKind::Roof, [0, 1, 0], 0)).unwrap();
    req(&mut e, &a, place(PieceKind::Roof, [1, 1, 0], 0)).unwrap();
    req(&mut e, &a, place(PieceKind::Roof, [2, 1, 0], 0)).unwrap();
    // Toit à 2 cases du dernier appui : refusé.
    let err = req(&mut e, &a, place(PieceKind::Roof, [3, 1, 0], 0)).unwrap_err();
    assert!(matches!(err, BuildError::Unsupported(_)), "{err}");
    // Démolir la fondation qui porte des murs : refusé avec la liste.
    let err = req(&mut e, &a, BuildRequest::Remove { uid: f }).unwrap_err();
    assert!(err.to_string().contains("repose"), "{err}");
    // Démolir un mur qui ne porte rien de seul : accepté (les autres murs portent le toit).
    req(&mut e, &a, BuildRequest::Remove { uid: w3 }).unwrap();
    let idx = e.world.resource::<WorldObjects>();
    assert!(idx.piece(w3).is_none());
    assert!(idx.piece(roof).is_some());
    assert_eq!(idx.piece(door).map(|p| p.kind), Some(PieceKind::Door));
}

#[test]
fn furniture_inside_only() {
    let mut e = engine();
    with_parcel(&mut e);
    let a = alice();
    req(&mut e, &a, place(PieceKind::Foundation, [0, 0, 0], 0)).unwrap();
    let furn = |kind: &str, x: f32, z: f32| BuildRequest::PlaceFurniture {
        kind: kind.into(),
        position: [x, 0.0, z],
        rotation: 0.0,
        snap: true,
    };
    let bed = req(&mut e, &a, furn("bed", 1.5, 1.5)).unwrap();
    // Chevauchement.
    let err = req(&mut e, &a, furn("table", 1.5, 1.5)).unwrap_err();
    assert!(matches!(err, BuildError::Occupied(_)), "{err}");
    // Hors du sol construit.
    let err = req(&mut e, &a, furn("chair", 7.5, 7.5)).unwrap_err();
    assert!(err.to_string().contains("dépasse du sol"), "{err}");
    // Type inconnu : la liste des types existants.
    let err = req(&mut e, &a, furn("piano", 1.0, 1.0)).unwrap_err();
    assert!(err.to_string().contains("bed"), "{err}");
    req(&mut e, &a, BuildRequest::PickUpFurniture { uid: bed }).unwrap();
    assert_eq!(
        e.world
            .resource::<WorldObjects>()
            .count(ObjectKind::Furniture),
        0
    );
}

#[test]
fn dig_and_replay_on_height_grid() {
    let mut e = engine();
    let a = alice();
    // Hors parcelle : creuser est permis.
    req(
        &mut e,
        &a,
        BuildRequest::Dig {
            x: 20.0,
            z: 20.0,
            radius: 2.0,
            depth: 1.0,
        },
    )
    .unwrap();
    let mut grid = HeightGrid::flat([0.0, 0.0], 0.5, 81, 81, 0.0);
    assert_eq!(replay_ground_edits(&mut e.world, &mut grid), 1);
    assert!((grid.ground_height(20.0, 20.0) + 1.0).abs() < 1e-3);
    assert!(grid.ground_height(30.0, 30.0).abs() < 1e-6);
    // Trop profond : refus lisible.
    let err = req(
        &mut e,
        &a,
        BuildRequest::Dig {
            x: 20.0,
            z: 20.0,
            radius: 2.0,
            depth: 9.0,
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("profondeur"), "{err}");
}

#[test]
fn plants_grow_deterministically_and_harvest() {
    let mut e = engine();
    let a = alice();
    let p = req(
        &mut e,
        &a,
        BuildRequest::Plant {
            species: "radis".into(),
            x: 30.0,
            z: 30.0,
        },
    )
    .unwrap();
    let err = req(&mut e, &a, BuildRequest::Harvest { uid: p }).unwrap_err();
    assert!(err.to_string().contains("graine"), "{err}");
    e.run_ticks(240);
    let entity = e.world.resource::<WorldObjects>().entity(p).unwrap();
    assert_eq!(
        e.world.get::<se_building::Plant>(entity).unwrap().stage,
        PlantStage::Mature
    );
    req(&mut e, &a, BuildRequest::Harvest { uid: p }).unwrap();
    assert_eq!(
        e.world.resource::<WorldObjects>().count(ObjectKind::Plant),
        0
    );
}

#[test]
fn chop_tree_to_stump_then_regrow() {
    let mut e = engine();
    let t = req(
        &mut e,
        &Actor::System,
        BuildRequest::SpawnTree {
            species: "bouleau".into(),
            x: 40.0,
            z: 40.0,
        },
    )
    .unwrap();
    let a = alice();
    req(&mut e, &a, BuildRequest::Chop { uid: t }).unwrap();
    req(&mut e, &a, BuildRequest::Chop { uid: t }).unwrap();
    let entity = e.world.resource::<WorldObjects>().entity(t).unwrap();
    assert_eq!(e.world.get::<Tree>(entity).unwrap().state, TreeState::Stump);
    let err = req(&mut e, &a, BuildRequest::Chop { uid: t }).unwrap_err();
    assert!(err.to_string().contains("souche"), "{err}");
    e.run_ticks(3_000);
    let tree = e.world.get::<Tree>(entity).unwrap();
    assert_eq!(tree.state, TreeState::Standing);
    assert_eq!(tree.hp, tree.max_hp);
}

#[test]
fn permissions_owner_roommates_keys() {
    let mut e = engine();
    let prop = with_parcel(&mut e);
    let a = alice();
    let bob = Actor::Player("bob".into());
    let carol = Actor::Player("carol".into());
    // Hors parcelle : un joueur ne construit pas.
    let err = req(&mut e, &bob, place(PieceKind::Foundation, [10, 0, 10], 0)).unwrap_err();
    assert!(matches!(err, BuildError::Denied(_)), "{err}");
    // Chez alice : refus qui nomme la propriétaire.
    let err = req(&mut e, &bob, place(PieceKind::Foundation, [0, 0, 0], 0)).unwrap_err();
    assert!(err.to_string().contains("alice"), "{err}");
    // bob ne peut pas s'ajouter lui-même.
    assert!(
        req(
            &mut e,
            &bob,
            BuildRequest::AddRoommate {
                property: prop,
                name: "bob".into(),
                rights: Rights::ALL,
            },
        )
        .is_err()
    );
    // alice l'ajoute avec le droit de meubler seulement.
    req(
        &mut e,
        &a,
        BuildRequest::AddRoommate {
            property: prop,
            name: "bob".into(),
            rights: Rights {
                build: false,
                furnish: true,
                open: true,
            },
        },
    )
    .unwrap();
    assert!(req(&mut e, &bob, place(PieceKind::Foundation, [0, 0, 0], 0)).is_err());
    req(&mut e, &a, place(PieceKind::Foundation, [0, 0, 0], 0)).unwrap();
    req(
        &mut e,
        &bob,
        BuildRequest::PlaceFurniture {
            kind: "chair".into(),
            position: [1.0, 0.0, 1.0],
            rotation: 90.0,
            snap: true,
        },
    )
    .unwrap();
    // Porte verrouillée : carol n'ouvre pas, puis reçoit une clé.
    let door = req(&mut e, &a, place(PieceKind::Door, [0, 0, 0], 0)).unwrap();
    req(
        &mut e,
        &a,
        BuildRequest::LockDoor {
            uid: door,
            locked: true,
        },
    )
    .unwrap();
    let err = req(&mut e, &carol, BuildRequest::ToggleDoor { uid: door }).unwrap_err();
    assert!(err.to_string().contains("clé"), "{err}");
    // bob (colocataire) ne donne pas de clé : seule la propriétaire.
    assert!(
        req(
            &mut e,
            &bob,
            BuildRequest::GiveKey {
                door,
                to: "carol".into()
            }
        )
        .is_err()
    );
    let key = req(
        &mut e,
        &a,
        BuildRequest::GiveKey {
            door,
            to: "carol".into(),
        },
    )
    .unwrap();
    req(&mut e, &carol, BuildRequest::ToggleDoor { uid: door }).unwrap();
    req(&mut e, &a, BuildRequest::RevokeKey { key }).unwrap();
    assert!(req(&mut e, &carol, BuildRequest::ToggleDoor { uid: door }).is_err());
}

#[test]
fn undo_through_command_history() {
    let mut e = engine();
    with_parcel(&mut e);
    let a = alice();
    let mut history = CommandHistory::default();
    let source = || CommandSource::Mcp {
        client: "test".into(),
        tool: "build_place".into(),
    };
    let planned = plan(
        &mut e.world,
        &a,
        &place(PieceKind::Foundation, [1, 0, 1], 0),
    )
    .unwrap();
    history
        .execute(&mut e.world, &e.registry, source(), planned.command.clone())
        .unwrap();
    se_building::after_command(&mut e.world, &planned);
    assert_eq!(
        e.world.resource::<WorldObjects>().count(ObjectKind::Piece),
        1
    );
    history.undo(&mut e.world, &e.registry, source()).unwrap();
    se_building::sync(&mut e.world);
    assert_eq!(
        e.world.resource::<WorldObjects>().count(ObjectKind::Piece),
        0
    );
    history.redo(&mut e.world, &e.registry, source()).unwrap();
    se_building::sync(&mut e.world);
    assert_eq!(
        e.world.resource::<WorldObjects>().count(ObjectKind::Piece),
        1
    );
}

#[test]
fn snapshot_reloads_identically() {
    let mut e = engine();
    with_parcel(&mut e);
    let a = alice();
    req(&mut e, &a, place(PieceKind::Foundation, [0, 0, 0], 0)).unwrap();
    req(&mut e, &a, place(PieceKind::Wall, [0, 0, 0], 1)).unwrap();
    req(
        &mut e,
        &a,
        BuildRequest::Plant {
            species: "ble".into(),
            x: 7.0,
            z: 7.0,
        },
    )
    .unwrap();
    e.run_ticks(10);
    let before = snapshot(&mut e.world, &e.registry);
    let mut fresh = engine();
    let report = load_objects(&mut fresh.world, &fresh.registry, before.clone());
    assert!(report.errors.is_empty(), "{:?}", report.errors);
    let after = snapshot(&mut fresh.world, &fresh.registry);
    assert_eq!(before, after);
    // Le prochain uid continue après les objets rechargés.
    let next = req(&mut fresh, &a, place(PieceKind::Foundation, [1, 0, 0], 0)).unwrap();
    assert!(before.iter().all(|o| o.uid < next));
}

#[test]
fn cube_asset_is_up_to_date() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../assets")
        .join(se_building::CUBE_MODEL);
    let expected = se_building::cube_glb();
    if std::env::var("SE_BLESS").is_ok() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &expected).unwrap();
    }
    let actual = std::fs::read(&path).unwrap_or_default();
    assert!(
        actual == expected,
        "{} n'est pas à jour : relancer avec SE_BLESS=1",
        path.display()
    );
    // Le .glb se charge avec le chargeur du moteur.
    se_render::ModelData::from_glb_bytes(&expected, "cube.glb").unwrap();
}
