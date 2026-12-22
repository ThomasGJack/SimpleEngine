//! Commandes au hasard sur des objets attachés les uns aux autres (parents, enfants,
//! suppressions en cascade, lots) : une commande refusée ne change rien, tout annuler rend le
//! monde de départ, tout rétablir rend le monde d'arrivée.

#![allow(clippy::unwrap_used)]

use bevy_ecs::world::World;
use se_command::{Command, CommandHistory, CommandSource, EntityId, world_snapshot};
use se_ecs::ComponentRegistry;
use serde_json::{Value, json};

/// Tirages, et dimension du monde de l'essai.
struct Rng(u64, bool);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }

    fn coord(&mut self) -> f64 {
        self.below(2000) as f64 / 37.0 - 25.0
    }
}

fn transform(rng: &mut Rng) -> (&'static str, Value) {
    if rng.1 {
        let at = [rng.coord(), rng.coord(), rng.coord()];
        let turn = [rng.coord(), rng.coord(), rng.coord()];
        ("Transform3d", json!({"translation": at, "rotation": turn}))
    } else {
        let value = json!({"translation": [rng.coord(), rng.coord()], "rotation": rng.coord()});
        ("Transform", value)
    }
}

fn parent(rng: &mut Rng) -> Value {
    let id = 1 + rng.below(9);
    if rng.below(2) == 0 {
        json!({ "id": id })
    } else {
        json!({"id": id, "local": transform(rng).1})
    }
}

fn command(rng: &mut Rng, depth: u32) -> Command {
    let id = EntityId(1 + rng.below(9));
    match rng.below(if depth == 0 { 12 } else { 10 }) {
        0..=2 => {
            let mut components: se_ecs::SerializedComponents =
                [("Name".to_owned(), json!(format!("e{}", rng.below(100))))].into();
            // Parfois sans placement : un dossier, un objet logique.
            if rng.below(4) != 0 {
                let (name, value) = transform(rng);
                components.insert(name.to_owned(), value);
            }
            if rng.below(3) == 0 {
                components.insert("Parent".to_owned(), parent(rng));
            }
            Command::CreateEntity {
                id: Some(id),
                components,
                scene_order: (rng.below(2) == 0).then(|| rng.below(50)),
            }
        }
        3 => Command::DeleteEntity { id },
        4 | 5 => {
            let (name, value) = transform(rng);
            Command::SetComponent {
                id,
                name: name.to_owned(),
                value,
            }
        }
        6 | 7 => Command::SetComponent {
            id,
            name: "Parent".to_owned(),
            value: parent(rng),
        },
        8 => Command::RemoveComponent {
            id,
            name: "Parent".to_owned(),
        },
        9 => Command::RemoveComponent {
            id,
            name: if rng.below(2) == 0 {
                "Name".to_owned()
            } else {
                transform(rng).0.to_owned()
            },
        },
        _ => Command::Batch {
            label: "lot".to_owned(),
            commands: (0..1 + rng.below(5))
                .map(|_| command(rng, depth + 1))
                .collect(),
        },
    }
}

type State = std::collections::BTreeMap<EntityId, se_ecs::SerializedComponents>;

fn state(world: &mut World, registry: &ComponentRegistry) -> State {
    world_snapshot(world, registry).unwrap()
}

/// Entités qui diffèrent entre deux états.
fn compare(expected: &State, found: &State, what: &str) {
    if expected == found {
        return;
    }
    let mut lines = String::new();
    for id in 1..10 {
        let (a, b) = (expected.get(&EntityId(id)), found.get(&EntityId(id)));
        if a != b {
            let show = |s: Option<&se_ecs::SerializedComponents>| {
                s.map_or("absente".to_owned(), |c| serde_json::to_string(c).unwrap())
            };
            lines += &format!(
                "\nentité {id}\n  attendu {}\n  trouvé  {}",
                show(a),
                show(b)
            );
        }
    }
    panic!("{what}{lines}");
}

#[test]
fn undo_and_redo_are_exact_with_attached_objects() {
    let seeds = std::env::var("SE_GRAINE").map_or(0..400, |s| {
        let seed: u64 = s.parse().unwrap();
        seed..seed + 1
    });
    for seed in seeds {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed + 1), seed % 2 == 0);
        let mut world = World::new();
        let registry = ComponentRegistry::with_base_components();
        let mut history = CommandHistory::default();
        let mut states = vec![state(&mut world, &registry)];
        let mut done = Vec::new();
        for step in 0..60 {
            let next = command(&mut rng, 0);
            let result =
                history.execute(&mut world, &registry, CommandSource::Editor, next.clone());
            let now = state(&mut world, &registry);
            match result {
                Ok(_) => {
                    done.push(next);
                    states.push(now);
                }
                Err(e) => compare(
                    states.last().unwrap(),
                    &now,
                    &format!("graine {seed}, pas {step} : refusée ({e}) mais {next:?}"),
                ),
            }
        }
        for i in (0..done.len()).rev() {
            history
                .undo(&mut world, &registry, CommandSource::Editor)
                .unwrap_or_else(|e| panic!("graine {seed}, annuler {:?} : {e}", done[i]));
            let now = state(&mut world, &registry);
            compare(
                &states[i],
                &now,
                &format!("graine {seed}, annuler {:?}", done[i]),
            );
        }
        for i in 0..done.len() {
            history
                .redo(&mut world, &registry, CommandSource::Editor)
                .unwrap_or_else(|e| panic!("graine {seed}, rétablir {:?} : {e}", done[i]));
            let now = state(&mut world, &registry);
            compare(
                &states[i + 1],
                &now,
                &format!("graine {seed}, rétablir {:?}", done[i]),
            );
        }
    }
}

/// Un objet 2D rangé sous un parent 3D garde sa propre position : l'annulation d'un
/// déplacement doit la remettre.
#[test]
fn undoing_a_move_restores_a_flat_child_of_a_solid_parent() {
    let mut world = World::new();
    let registry = ComponentRegistry::with_base_components();
    let mut history = CommandHistory::default();
    let mut run = |command| {
        history
            .execute(&mut world, &registry, CommandSource::Editor, command)
            .unwrap();
    };
    let create = |id, components: Value| Command::CreateEntity {
        id: Some(EntityId(id)),
        components: serde_json::from_value(components).unwrap(),
        scene_order: None,
    };
    run(create(
        1,
        json!({"Transform3d": {"translation": [1, 2, 3]}}),
    ));
    run(create(
        2,
        json!({"Transform": {"translation": [4, 5]},
            "Parent": {"id": 1, "local": {"translation": [0, 0, 0]}}}),
    ));
    run(Command::SetComponent {
        id: EntityId(2),
        name: "Transform".to_owned(),
        value: json!({"translation": [9, 9]}),
    });
    history
        .undo(&mut world, &registry, CommandSource::Editor)
        .unwrap();
    let entity = &state(&mut world, &registry)[&EntityId(2)];
    assert_eq!(entity["Transform"]["translation"], json!([4.0, 5.0]));
}
