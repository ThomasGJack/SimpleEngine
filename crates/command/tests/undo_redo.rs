//! Validation phase 3 : 50 commandes aléatoires puis 50 undo → état initial identique.

#![allow(clippy::unwrap_used)]

use bevy_ecs::world::World;
use se_command::{
    Command, CommandHistory, CommandSource, EntityId, JournalAction, assign_ids, existing_ids,
    world_snapshot,
};
use se_core::{load_scene_str, scene_to_string};
use se_ecs::ComponentRegistry;
use serde_json::json;

/// Générateur pseudo-aléatoire déterministe (xorshift64), sans dépendance.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn coord(&mut self) -> f64 {
        (self.below(2001) as f64 - 1000.0) / 10.0
    }
}

const INITIAL: &str = r#"{
  "version": 1,
  "entities": [
    { "components": { "Name": "sol", "Transform": { "translation": [0, 0] } } },
    { "components": { "Name": "arbre", "Sprite": { "image": "arbre.png" }, "Transform": { "translation": [3, 1] } } },
    { "components": { "Transform": { "translation": [-2, 5], "rotation": 1.5 } } }
  ]
}"#;

fn random_command(rng: &mut Rng, world: &mut World) -> Command {
    let ids = existing_ids(world);
    let pick = |rng: &mut Rng| ids[rng.below(ids.len() as u64) as usize];
    let choice = if ids.is_empty() { 0 } else { rng.below(6) };
    match choice {
        0 => Command::CreateEntity {
            id: None,
            components: [
                ("Name".to_owned(), json!(format!("e{}", rng.below(1000)))),
                (
                    "Transform".to_owned(),
                    json!({"translation": [rng.coord(), rng.coord()]}),
                ),
            ]
            .into_iter()
            .collect(),
            scene_order: None,
        },
        1 => Command::DeleteEntity { id: pick(rng) },
        2 | 3 => Command::SetComponent {
            id: pick(rng),
            name: "Transform".to_owned(),
            value: json!({"translation": [rng.coord(), rng.coord()], "rotation": rng.coord() / 10.0}),
        },
        4 => Command::SetComponent {
            id: pick(rng),
            name: "Sprite".to_owned(),
            value: json!({"image": format!("img{}.png", rng.below(5)), "size": [2, 2]}),
        },
        _ => Command::RemoveComponent {
            id: pick(rng),
            name: ["Name", "Sprite", "Transform"][rng.below(3) as usize].to_owned(),
        },
    }
}

fn setup() -> (World, ComponentRegistry) {
    let registry = ComponentRegistry::with_base_components();
    let mut world = World::new();
    load_scene_str(&mut world, &registry, INITIAL, "initiale").unwrap();
    assign_ids(&mut world, &registry);
    (world, registry)
}

#[test]
fn fifty_random_commands_then_fifty_undo_restore_initial_state() {
    for seed in [0x5EED_u64, 42, 7_777_777] {
        let (mut world, registry) = setup();
        let initial = world_snapshot(&mut world, &registry).unwrap();
        let initial_scene = scene_to_string(&mut world, &registry).unwrap();
        let mut history = CommandHistory::default();
        let mut rng = Rng(seed);

        let mut executed = 0;
        while executed < 50 {
            let command = random_command(&mut rng, &mut world);
            // Retirer un composant absent échoue : c'est voulu, on retire au hasard.
            if history
                .execute(&mut world, &registry, CommandSource::Engine, command)
                .is_ok()
            {
                executed += 1;
            }
        }
        let after = world_snapshot(&mut world, &registry).unwrap();
        assert_ne!(after, initial, "les commandes ont modifié le monde");
        assert_eq!(history.undo_len(), 50);

        for _ in 0..50 {
            history
                .undo(&mut world, &registry, CommandSource::Editor)
                .unwrap();
        }
        assert_eq!(world_snapshot(&mut world, &registry).unwrap(), initial);
        // La scène sauvegardée est identique, ordre des entités compris.
        assert_eq!(
            scene_to_string(&mut world, &registry).unwrap(),
            initial_scene
        );

        // Et tout rétablir redonne l'état final.
        for _ in 0..50 {
            history
                .redo(&mut world, &registry, CommandSource::Editor)
                .unwrap();
        }
        assert_eq!(world_snapshot(&mut world, &registry).unwrap(), after);
        assert!(
            history
                .undo(&mut world, &registry, CommandSource::Editor)
                .is_ok()
        );
    }
}

#[test]
fn journal_records_source_command_and_result() {
    let (mut world, registry) = setup();
    let mut history = CommandHistory::default();
    let mcp = CommandSource::Mcp {
        client: "claude-code".into(),
        tool: "delete_entity".into(),
    };
    history
        .execute(
            &mut world,
            &registry,
            mcp.clone(),
            Command::DeleteEntity { id: EntityId(2) },
        )
        .unwrap();
    let err = history
        .execute(
            &mut world,
            &registry,
            mcp.clone(),
            Command::DeleteEntity { id: EntityId(42) },
        )
        .unwrap_err();
    assert_eq!(
        err.to_string(),
        "entité 42 introuvable ; IDs existants : 1, 3"
    );
    history
        .undo(&mut world, &registry, CommandSource::Editor)
        .unwrap();

    let entries: Vec<_> = history.journal.entries().collect();
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].source, mcp);
    assert_eq!(entries[0].result, Ok("entité 2 supprimée".into()));
    assert!(entries[1].result.is_err());
    assert_eq!(entries[2].action, JournalAction::Undo);
    assert_eq!(entries[2].source, CommandSource::Editor);
    // Le journal se sérialise en JSON lisible (MCP get_logs, éditeur).
    let line = serde_json::to_string(entries[0]).unwrap();
    assert!(line.contains(r#""type":"delete_entity""#), "{line}");
    assert!(line.contains(r#""client":"claude-code""#), "{line}");
}

#[test]
fn failed_batch_leaves_world_untouched() {
    let (mut world, registry) = setup();
    let before = world_snapshot(&mut world, &registry).unwrap();
    let mut history = CommandHistory::default();
    let err = history
        .execute(
            &mut world,
            &registry,
            CommandSource::Engine,
            Command::Batch {
                label: "test".into(),
                commands: vec![
                    Command::DeleteEntity { id: EntityId(1) },
                    Command::SetComponent {
                        id: EntityId(2),
                        name: "Vie".into(),
                        value: json!(3),
                    },
                ],
            },
        )
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("commande n° 2") && err.contains("Vie"),
        "{err}"
    );
    assert_eq!(world_snapshot(&mut world, &registry).unwrap(), before);
    assert_eq!(history.undo_len(), 0);
}

#[test]
fn commands_are_json() {
    let cmd: Command = serde_json::from_value(json!({
        "type": "set_component", "id": 3, "name": "Name", "value": "x"
    }))
    .unwrap();
    assert_eq!(cmd.kind(), "set_component");
    let err = serde_json::from_value::<Command>(json!({"type": "explode"}))
        .unwrap_err()
        .to_string();
    assert!(err.contains("create_entity"), "{err}");
}

#[test]
fn revision_counts_only_successful_changes() {
    let (mut world, registry) = setup();
    let mut history = CommandHistory::default();
    assert_eq!(history.revision(), 0);
    let create = Command::CreateEntity {
        id: None,
        components: [("Name".to_owned(), json!("nouvelle"))]
            .into_iter()
            .collect(),
        scene_order: None,
    };
    history
        .execute(&mut world, &registry, CommandSource::Editor, create)
        .unwrap();
    assert_eq!(history.revision(), 1);
    // Une commande refusée ne modifie pas le monde : la révision ne bouge pas.
    let bad = Command::DeleteEntity {
        id: EntityId(9_999),
    };
    assert!(
        history
            .execute(&mut world, &registry, CommandSource::Editor, bad)
            .is_err()
    );
    assert_eq!(history.revision(), 1);
    history
        .undo(&mut world, &registry, CommandSource::Editor)
        .unwrap();
    history
        .redo(&mut world, &registry, CommandSource::Editor)
        .unwrap();
    assert_eq!(history.revision(), 3);
    // `clear` (scène rouverte) garde le compteur : l'éditeur compare des valeurs.
    history.clear();
    assert_eq!(history.revision(), 3);
}

/// Un sprite est un lot de fichiers : sa retouche ne rend pas la scène « non enregistrée » et
/// survit à la fin de la simulation. Si un fichier est bloqué, l'annulation peut être refaite.
#[test]
fn a_file_batch_can_be_undone_again_after_a_disk_error() {
    let dir = std::env::temp_dir().join(format!("se_cmd_bloque_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.png"), dir.join("b.png"));
    let registry = ComponentRegistry::with_base_components();
    let mut world = World::new();
    let mut history = CommandHistory::default();
    let write = |text: &str| Command::Batch {
        label: "sprite".into(),
        commands: [&a, &b]
            .map(|p| Command::WriteFile {
                path: p.to_string_lossy().into_owned(),
                contents: Some(text.into()),
            })
            .into(),
    };
    let mut run = |history: &mut CommandHistory, text| {
        let command = write(text);
        history
            .execute(&mut world, &registry, CommandSource::Editor, command)
            .unwrap();
    };
    run(&mut history, "un");
    let (state, stacks) = (history.state(), history.stacks());
    run(&mut history, "deux");
    assert_eq!(history.state(), state, "la scène n'a pas changé");
    history.restore_stacks(stacks);
    assert_eq!(history.undo_len(), 2, "le sprite retouché reste annulable");

    // Un dossier à la place du fichier : l'écriture échoue, tout reste comme avant.
    let undo = |history: &mut CommandHistory| {
        history.undo(&mut World::new(), &registry, CommandSource::Editor)
    };
    let block = |file: &std::path::Path| {
        std::fs::remove_file(file).unwrap();
        std::fs::create_dir(file).unwrap();
    };
    block(&a);
    let e = undo(&mut history).unwrap_err().to_string();
    assert!(e.contains("réessayer"), "{e}");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "deux");
    std::fs::remove_dir(&a).unwrap();
    std::fs::write(&a, "deux").unwrap();
    undo(&mut history).unwrap();
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "un");
    assert_eq!(std::fs::read_to_string(&b).unwrap(), "un");

    // Bloqué pour de bon : au second échec, les commandes d'avant redeviennent accessibles.
    block(&a);
    assert!(undo(&mut history).is_err());
    assert_eq!(history.undo_len(), 1);
    assert!(undo(&mut history).is_err());
    assert_eq!(history.undo_len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
