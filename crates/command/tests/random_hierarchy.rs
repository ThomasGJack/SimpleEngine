//! Commandes au hasard sur des objets attachés les uns aux autres (parents, enfants,
//! suppressions en cascade, lots) : une commande refusée ne change rien, tout annuler rend le
//! monde de départ, tout rétablir rend le monde d'arrivée.

#![allow(clippy::unwrap_used)]

use bevy_ecs::world::World;
use se_command::{Command, CommandHistory, CommandSource, EntityId, world_snapshot};
use se_ecs::ComponentRegistry;
use serde_json::{Value, json};

/// Tirages, et dimension du monde de l'essai.
/// Graine, puis dimension des places : 3D, 2D ou (`None`) les deux mélangées, même sur un objet.
struct Rng(u64, Option<bool>);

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

fn dimension(seed: u64) -> Option<bool> {
    (seed % 3 != 2).then_some(seed.is_multiple_of(2))
}

fn transform(rng: &mut Rng) -> (&'static str, Value) {
    if rng.1.unwrap_or_else(|| rng.below(2) == 0) {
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
            // Parfois sans place : un dossier, un objet logique.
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
            name: ["Name", "Transform", "Transform3d"][rng.below(3) as usize].to_owned(),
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
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed + 1), dimension(seed));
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

/// Après une annulation, un enfant se déplace comme avant.
#[test]
fn a_child_still_moves_after_an_undo() {
    let mut world = World::new();
    let registry = ComponentRegistry::with_base_components();
    let mut history = CommandHistory::default();
    for (id, at) in [(1, [1, 2, 3]), (2, [4, 5, 6])] {
        let components = json!({"Transform3d": {"translation": at}});
        Command::CreateEntity {
            id: Some(EntityId(id)),
            components: serde_json::from_value(components).unwrap(),
            scene_order: None,
        }
        .apply(&mut world, &registry)
        .unwrap();
    }
    let mut run = |world: &mut World, undo: bool, name: &str, value: Option<Value>| {
        let (id, name) = (EntityId(2), name.to_owned());
        let command = match value {
            Some(value) => Command::SetComponent { id, name, value },
            None => Command::RemoveComponent { id, name },
        };
        history
            .execute(world, &registry, CommandSource::Editor, command)
            .unwrap();
        if undo {
            history
                .undo(world, &registry, CommandSource::Editor)
                .unwrap();
        }
    };
    run(&mut world, false, "Parent", Some(json!({"id": 1})));
    run(&mut world, true, "Transform3d", None);
    let there = json!({"translation": [9, 9, 9]});
    run(&mut world, false, "Transform3d", Some(there));
    let entity = &state(&mut world, &registry)[&EntityId(2)];
    assert_eq!(entity["Transform3d"]["translation"], json!([9.0, 9.0, 9.0]));
}

/// Écart entre deux valeurs, à un arrondi près.
fn near(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| near(v, w)))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(v, w)| near(v, w))
        }
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 1e-2 * x.abs().max(1.0)
        }
        _ => a == b,
    }
}

/// Une commande ne dépend que de ce qui s'enregistre : sur la scène et sur une copie fraîche,
/// elle donne le même résultat, annulation comprise. Sans cela, deux éditeurs d'une même
/// session finiraient avec des scènes différentes.
#[test]
fn commands_do_the_same_on_a_fresh_copy() {
    let seeds = std::env::var("SE_GRAINE").map_or(0..400, |s| {
        let seed: u64 = s.parse().unwrap();
        seed..seed + 1
    });
    let registry = ComponentRegistry::with_base_components();
    for seed in seeds {
        // Sans rotation : les angles d'Euler ont plusieurs écritures.
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15 ^ (seed + 1), dimension(seed));
        let mut world = World::new();
        let mut inverses: Vec<Command> = Vec::new();
        for step in 0..80 {
            let undo = !inverses.is_empty() && rng.below(4) == 0;
            let next = if undo {
                inverses.remove(rng.below(inverses.len() as u64) as usize)
            } else {
                without_rotation(command(&mut rng, 0))
            };
            let before = state(&mut world, &registry);
            let mut copy = World::new();
            let entities =
                se_ecs::parents_first(before.clone().into_iter().collect::<Vec<_>>(), |(id, c)| {
                    (Some(id.0), se_ecs::parent_id(c))
                });
            for (id, components) in entities {
                Command::CreateEntity {
                    id: Some(id),
                    components,
                    scene_order: None,
                }
                .apply(&mut copy, &registry)
                .unwrap_or_else(|e| panic!("graine {seed}, pas {step} : copie impossible : {e}"));
            }
            let what = format!("graine {seed}, pas {step} : {next:?}");
            let same = |a: &State, b: &State, when: &str| {
                if !near(&json!(a), &json!(b)) {
                    compare(a, b, &format!("{when}, {what}"));
                }
            };
            same(&before, &state(&mut copy, &registry), "copie");
            let here = next.clone().apply(&mut world, &registry);
            let there = next.apply(&mut copy, &registry);
            assert_eq!(here.is_ok(), there.is_ok(), "{what}");
            let after = state(&mut world, &registry);
            same(&after, &state(&mut copy, &registry), "après");
            if let (Ok((_, inverse)), Ok((_, other))) = (here, there) {
                other.apply(&mut copy, &registry).unwrap();
                same(&before, &state(&mut copy, &registry), "annulée");
                inverses.push(inverse);
            }
        }
    }
}

fn without_rotation(command: Command) -> Command {
    fn walk(value: &mut Value) {
        match value {
            Value::Object(map) => {
                map.remove("rotation");
                map.values_mut().for_each(walk);
            }
            Value::Array(list) => list.iter_mut().for_each(walk),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(command).unwrap();
    walk(&mut value);
    serde_json::from_value(value).unwrap()
}
